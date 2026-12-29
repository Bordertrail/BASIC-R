use super::*;
use crate::{files::Document, modules::Suggestions};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    io::Write,
};
#[derive(Clone)]
pub struct Review {
    folder: ProjectFolder,
    root: PathBuf,
    original: Option<Document>,
    existing: Commands,
    pub missing: Vec<String>,
    pub choices: [Vec<(String, String)>; 2],
    pub modules: BTreeMap<String, Vec<Task>>,
    module_order: Vec<String>,
    pub selected: BTreeSet<String>,
    pub urls: [String; 2],
    preferred: [String; 2],
    /// None selects the unique applicable suggestion, zero leaves the role empty.
    pub selection: [Option<usize>; 2],
}
fn folder(t: &Task) -> String {
    let relative = Path::new(t.directory.as_deref().unwrap_or("."));
    let clean = relative
        .components()
        .filter(|c| *c != Component::CurDir)
        .collect::<PathBuf>();
    if clean.as_os_str().is_empty() {
        ".".into()
    } else {
        clean.display().to_string()
    }
}
fn missing_tools(all: &Suggestions) -> Vec<String> {
    let mut paths: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|d| d.is_absolute())
        .collect();
    paths.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        paths.extend([home.join(".cargo/bin"), home.join("go/bin")])
    }
    all.tools
        .iter()
        .filter(|name| {
            !paths
                .iter()
                .any(|dir| crate::modules::executable(&dir.join(name)))
        })
        .cloned()
        .collect()
}
impl Review {
    pub fn prepare(root: &Path) -> io::Result<Self> {
        let project = ProjectFolder::capture(root)?;
        crate::files::checked(root, Path::new(""))?;
        let (_, original) = preferred(|name| match root.join(name).symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_BYTES as u64 => {
                Document::read(root, Path::new(name)).map(Some)
            }
            Ok(_) => Err(invalid("项目配置必须为不超过 64 KiB 的普通文件")),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        });
        let original = original?;
        let existing = original
            .as_ref()
            .map(|d| Commands::parse(&d.bytes, false))
            .transpose()?
            .unwrap_or_default();
        let all = Suggestions::workspace(root);
        let missing = missing_tools(&all);
        let choices = [all.frontend, all.backend].map(|commands| {
            commands
                .into_iter()
                .map(|cmd| (all.paths[&cmd].clone(), cmd))
                .collect()
        });
        let mut modules = BTreeMap::<String, Vec<Task>>::new();
        let mut module_order = Vec::new();
        let mut counts = BTreeMap::new();
        let mut invocations = HashSet::new();
        let mut names = HashSet::new();
        for task in &existing.tasks {
            let directory = task_key(&folder(task));
            invocations.insert((directory.clone(), task_key(single_line_trim(&task.command))));
            names.insert((directory, task_key(&task.name)));
        }
        for task in all.raw_tasks {
            let dir = folder(&task);
            let directory = task_key(&dir);
            let key = task_key(&task.name);
            if invocations.contains(&(directory.clone(), task_key(single_line_trim(&task.command))))
                || names.contains(&(directory, key.clone()))
            {
                continue;
            }
            *counts.entry(key).or_insert(0) += 1;
            let rows = modules.entry(dir.clone()).or_default();
            if rows.is_empty() {
                module_order.push(dir);
            }
            rows.push(task)
        }
        let selected = modules
            .iter()
            .filter(|(_, tasks)| tasks.iter().all(|t| counts[&task_key(&t.name)] == 1))
            .map(|(k, _)| k.clone())
            .collect();
        let endpoints = existing.endpoints.clone().unwrap_or_default();
        let urls = [
            endpoints.frontend.unwrap_or_default(),
            endpoints.backend.unwrap_or_default(),
        ];
        project.verify(root)?;
        Ok(Self {
            folder: project,
            root: root.into(),
            original,
            existing,
            missing,
            choices,
            modules,
            module_order,
            selected,
            urls,
            preferred: Default::default(),
            selection: [None, None],
        })
    }
    /// Preserve discovery's breadth-first, Finder-natural order for the
    /// sheet, hit testing and saved task rows.
    pub fn ordered_modules(&self) -> impl Iterator<Item = (&String, &[Task])> {
        self.module_order
            .iter()
            .map(|dir| (dir, self.modules[dir].as_slice()))
    }
    pub fn toggle_module(&mut self, index: usize) {
        if let Some(dir) = self.module_order.get(index)
            && !self.selected.remove(dir)
        {
            self.selected.insert(dir.clone());
        }
    }
    pub fn prefer(&mut self, preferred: [String; 2]) -> io::Result<()> {
        self.preferred = validate_pair(&preferred)?;
        // Both entry points pass their pre-filled local-only launch command.
        // Upgrade only an exact generated default, never an edited command.
        if !self.keeps(0)
            && let Some((_, command)) = self.choices[0].iter().find(|(dir, command)| {
                !dir.is_empty()
                    && command.strip_suffix(" --host 0.0.0.0").is_some_and(|base| {
                        base.strip_suffix(" --").unwrap_or(base) == self.preferred[0]
                    })
            })
        {
            self.preferred[0] = command.clone();
        }
        for (options, cmd) in self.choices.iter_mut().zip(&self.preferred) {
            options.retain(|(path, _)| !path.is_empty());
            if !cmd.is_empty() && !options.iter().any(|(_, s)| s == cmd) {
                // Detected folders are always "." or a nonempty relative path.
                options.insert(0, (String::new(), cmd.clone()));
            }
        }
        self.selection = [None, None];
        Ok(())
    }
    pub fn exists(&self) -> bool {
        self.original
            .as_ref()
            .is_some_and(|doc| doc.path == Path::new(FILENAME))
    }
    pub fn uses_file(&self, path: &Path) -> bool {
        path == Path::new(FILENAME) || self.original.as_ref().is_some_and(|doc| doc.path == path)
    }
    pub fn keeps(&self, i: usize) -> bool {
        if i == 0 {
            self.existing.frontend.is_some()
        } else {
            self.existing.backend.is_some()
        }
    }
    pub fn suggested(&self, i: usize) -> Option<&str> {
        let options = &self.choices[i];
        if let Some(index) = self.selection[i] {
            return options.get(index.checked_sub(1)?).map(|v| v.1.as_str());
        }
        self.automatic(i)
    }
    pub fn has_additions(&self) -> bool {
        let endpoints = self.existing.endpoints.as_ref();
        (self.original.is_some()
            && !self.exists()
            && (self.keeps(0) || self.keeps(1) || !self.existing.tasks.is_empty()))
            || !self.selected.is_empty()
            || (0..2).any(|i| !self.keeps(i) && self.suggested(i).is_some())
            || [
                endpoints.and_then(|v| v.frontend.as_deref()),
                endpoints.and_then(|v| v.backend.as_deref()),
            ]
            .into_iter()
            .zip(&self.urls)
            .any(|(old, new)| old.unwrap_or_default() != new.trim())
    }
    pub fn automatic(&self, i: usize) -> Option<&str> {
        if !self.preferred[i].is_empty() {
            return Some(&self.preferred[i]);
        }
        let options = &self.choices[i];
        for group in [
            self.selected
                .iter()
                .map(|dir| task_key(dir))
                .collect::<BTreeSet<_>>(),
            self.existing
                .tasks
                .iter()
                .map(|task| task_key(&folder(task)))
                .collect::<BTreeSet<_>>(),
        ] {
            let mut iter = options.iter().filter(|v| group.contains(&task_key(&v.0)));
            if let Some(first) = iter.next() {
                return iter.next().is_none().then_some(first.1.as_str());
            }
        }
        (options.len() == 1).then(|| options[0].1.as_str())
    }
    pub fn write(&self) -> io::Result<Commands> {
        self.folder.verify(&self.root)?;
        let mut fields: Value = match &self.original {
            Some(d) => serde_json::from_str(&d.text)?,
            None => json!({}),
        };
        let Some(obj) = fields.as_object_mut() else {
            return Err(invalid("配置必须是 JSON 对象"));
        };
        let mut changed = false;
        for (i, key) in ["frontend", "backend"].into_iter().enumerate() {
            if !self.keeps(i)
                && let Some(command) = self.suggested(i)
            {
                obj.insert(key.into(), json!(command));
                changed = true;
            }
            let url = self.urls[i].trim();
            if obj
                .get("serviceURLs")
                .and_then(|o| o.get(key))
                .and_then(Value::as_str)
                .unwrap_or_default()
                != url
            {
                let urls = obj.entry("serviceURLs").or_insert_with(|| json!({}));
                if urls.is_null() {
                    *urls = json!({})
                }
                let map = urls
                    .as_object_mut()
                    .ok_or_else(|| invalid("服务地址格式错误"))?;
                if url.is_empty() {
                    map.remove(key);
                } else {
                    endpoint(url)?;
                    map.insert(key.into(), json!(url));
                }
                if map.is_empty() {
                    obj.remove("serviceURLs");
                }
                changed = true;
            }
        }
        let tasks = self
            .ordered_modules()
            .filter(|(dir, _)| self.selected.contains(*dir))
            .flat_map(|(_, rows)| rows)
            .collect::<Vec<_>>();
        if self.existing.tasks.len() + tasks.len() > MAX_TASKS {
            return Err(invalid("最多允许 64 个名称唯一且命令为单行的任务"));
        }
        let mut names = self
            .existing
            .tasks
            .iter()
            .map(|t| task_key(&t.name))
            .collect::<HashSet<_>>();
        let mut counts = BTreeMap::new();
        for task in &tasks {
            *counts.entry(task_key(&task.name)).or_insert(0) += 1;
        }
        for t in &tasks {
            let key = task_key(&t.name);
            let base = if names.contains(&key) || counts[&key] > 1 {
                format!("{} ({})", t.name, folder(t))
            } else {
                t.name.clone()
            };
            let mut name = base.clone();
            let mut suffix = 2;
            while !names.insert(task_key(&name)) {
                name = format!("{base} · {suffix}");
                suffix += 1
            }
            let mut row = json!(t);
            row["name"] = json!(name);
            let rows = obj.entry("tasks").or_insert_with(|| json!([]));
            if rows.is_null() {
                *rows = json!([]);
            }
            rows.as_array_mut()
                .ok_or_else(|| invalid("任务格式错误"))?
                .push(row);
            changed = true;
        }
        if !changed {
            let original = self
                .original
                .as_ref()
                .ok_or_else(|| invalid("没有配置变更"))?;
            let current = Document::read(&self.root, &original.path)?;
            if !original.same_baseline(&current) {
                return Err(invalid("配置已在磁盘上更改，请关闭预览并重新生成"));
            }
            let commands = Commands::decode(&current.bytes)?;
            if !self.exists() {
                self.create(&current.bytes)?;
            }
            return Ok(commands);
        }
        let mut text = serde_json::to_string_pretty(&fields)?;
        text.push('\n');
        let commands = Commands::decode(text.as_bytes())?;
        self.folder.verify(&self.root)?;
        crate::files::checked(&self.root, Path::new(""))?;
        if let Some(doc) = &self.original {
            let extra = usize::from(doc.bom) * 3 + usize::from(doc.crlf) * text.lines().count();
            if text.len() + extra > MAX_BYTES {
                return Err(invalid("项目配置超过 64 KiB"));
            }
            if self.exists() {
                doc.save(&self.root, &text)?;
            } else {
                self.create(&doc.encode(&text)?)?;
            }
        } else {
            self.create(text.as_bytes())?;
        }
        Ok(commands)
    }

    fn create(&self, bytes: &[u8]) -> io::Result<()> {
        self.folder.verify(&self.root)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.root)?;
        temp.write_all(bytes)?;
        temp.as_file().sync_all()?;
        self.folder.verify(&self.root)?;
        if let Some(source) = &self.original
            && !source.same_baseline(&Document::read(&self.root, &source.path)?)
        {
            return Err(invalid("配置已在磁盘上更改，请关闭预览并重新生成"));
        }
        temp.persist_noclobber(self.root.join(FILENAME))
            .map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn legacy_review_only_creates_a_new_file_on_confirmation() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let old = root.join(LEGACY_FILENAME);
        let new = root.join(FILENAME);
        let raw = "\u{feff}{\"backend\":\"mvn test\",\"note\":\"保留\",\"tasks\":[{\"name\":\"包\",\"command\":\"make\"}]}\r\n";
        fs::write(&old, raw)?;
        let review = Review::prepare(&root)?;
        assert!(review.has_additions() && !review.exists());
        assert!(review.uses_file(Path::new(LEGACY_FILENAME)));
        assert!(review.uses_file(Path::new(FILENAME)));
        assert!(!new.exists());
        let saved = review.write()?;
        assert_eq!(saved.tasks[0].name, "包");
        assert_eq!(fs::read(&new)?, raw.as_bytes());
        assert_eq!(fs::read(&old)?, raw.as_bytes());
        let mut primary = Review::prepare(&root)?;
        assert!(primary.exists() && !primary.uses_file(Path::new(LEGACY_FILENAME)));
        primary.urls[1] = "http://localhost:8080".into();
        primary.write()?;
        assert_eq!(fs::read(&old)?, raw.as_bytes());
        assert!(fs::read_to_string(new)?.contains("8080"));
        Ok(())
    }

    #[test]
    fn legacy_merge_detects_both_source_changes_and_new_destinations() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let old = root.join(LEGACY_FILENAME);
        let new = root.join(FILENAME);
        let raw = r#"{"frontend":"pnpm run dev","other":42}"#;
        fs::write(&old, raw)?;
        let mut stale = Review::prepare(&root)?;
        stale.urls[0] = "http://localhost:5173".into();
        fs::write(&old, r#"{"frontend":"different"}"#)?;
        assert!(stale.write().is_err() && !new.exists());
        fs::write(&old, raw)?;
        let mut fresh = Review::prepare(&root)?;
        fresh.urls[0] = "http://localhost:5173".into();
        fs::write(&new, "concurrent")?;
        assert!(fresh.write().is_err());
        assert_eq!(fs::read_to_string(&new)?, "concurrent");
        fs::remove_file(&new)?;
        fresh.write()?;
        let v: Value = serde_json::from_slice(&fs::read(new)?)?;
        assert_eq!(v["frontend"], "pnpm run dev");
        assert_eq!(v["other"], 42);
        assert_eq!(v["serviceURLs"]["frontend"], "http://localhost:5173");
        assert_eq!(fs::read_to_string(old)?, raw);
        Ok(())
    }
    #[test]
    fn review_never_writes_to_a_replaced_project() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let parent = temp.path().canonicalize()?;
        let root = parent.join("同名项目");
        let moved = parent.join("原项目");
        fs::create_dir(&root)?;
        let mut form = Review::prepare(&root)?;
        form.prefer(["echo frontend".into(), String::new()])?;
        fs::rename(&root, &moved)?;
        assert!(form.write().is_err());
        fs::create_dir(&root)?;
        assert_eq!(
            form.write().unwrap_err().to_string(),
            "项目文件夹已不可用。"
        );
        assert!(!moved.join(FILENAME).exists() && !root.join(FILENAME).exists());
        fs::remove_dir(&root)?;
        std::os::unix::fs::symlink(&moved, &root)?;
        assert!(form.write().is_err());
        fs::remove_file(&root)?;
        fs::rename(&moved, &root)?;
        assert_eq!(form.write()?.frontend.as_deref(), Some("echo frontend"));
        Ok(())
    }

    #[test]
    fn review_offers_late_modules_but_never_writes_more_than_64_tasks() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        for index in 1..=33 {
            let dir = root.join(format!("lib{index}"));
            fs::create_dir(&dir)?;
            fs::write(
                dir.join("package.json"),
                r#"{"scripts":{"build":"touch BUILT","test":"touch TESTED"}}"#,
            )?;
        }
        let defaults = Suggestions::scan(&root).defaults();
        assert_eq!(defaults.tasks.len(), MAX_TASKS);
        assert!(
            defaults
                .tasks
                .iter()
                .all(|t| t.directory.as_deref() != Some("lib33"))
        );
        let mut review = Review::prepare(&root)?;
        assert_eq!(review.modules.len(), 33);
        assert_eq!(review.ordered_modules().nth(1).unwrap().0, "lib2");
        assert_eq!(review.ordered_modules().nth(9).unwrap().0, "lib10");
        assert!(review.selected.is_empty());
        review.selected.extend(review.modules.keys().cloned());
        assert!(review.write().is_err());
        assert!(!root.join(FILENAME).exists());
        review.selected.clear();
        review.toggle_module(1);
        assert!(review.selected.contains("lib2"));
        review.toggle_module(1);
        review.toggle_module(33);
        assert!(review.selected.is_empty());
        review.toggle_module(32);
        let commands = review.write()?;
        assert_eq!(commands.tasks.len(), 2);
        assert!(
            commands
                .tasks
                .iter()
                .all(|t| t.directory.as_deref() == Some("lib33"))
        );
        let mut next = Review::prepare(&root)?;
        assert_eq!(next.modules.len(), 32);
        next.selected.extend(next.modules.keys().cloned());
        let original = fs::read(root.join(FILENAME))?;
        assert!(next.write().is_err());
        assert_eq!(fs::read(root.join(FILENAME))?, original);
        next.selected.remove("lib1");
        let final_tasks = next.write()?.tasks;
        assert_eq!(final_tasks.len(), MAX_TASKS);
        assert_eq!(final_tasks[0].directory.as_deref(), Some("lib33"));
        assert_eq!(final_tasks[2].directory.as_deref(), Some("lib2"));
        assert_eq!(final_tasks[18].directory.as_deref(), Some("lib10"));
        assert!(!root.join("lib33/BUILT").exists());
        assert!(!root.join("lib33/TESTED").exists());
        Ok(())
    }

    #[test]
    fn canonical_task_directory_deduplicates_and_selects_its_service() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        for dir in ["Café", "other"] {
            fs::create_dir(root.join(dir))?;
            fs::write(
                root.join(dir).join("package.json"),
                r#"{"dependencies":{"vite":"1"},"scripts":{"dev":"echo start","build":"echo build"}}"#,
            )?;
        }
        fs::write(
            root.join(FILENAME),
            r#"{"tasks":[{"name":"custom","directory":"./Cafe\u0301","command":" npm run build "}]}"#,
        )?;
        let mut review = Review::prepare(&root)?;
        assert_eq!(review.modules.len(), 1);
        assert!(review.modules.contains_key("other"));
        review.selected.clear();
        assert!(task_key(review.automatic(0).unwrap()).contains("./Café"));
        Ok(())
    }

    #[test]
    fn bom_and_crlf_are_preserved_and_counted_at_install() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let path = root.join(FILENAME);
        let raw = |padding: usize| {
            format!(
                "\u{feff}{{\"backend\":\"serve\",\"info\":\"{}\"}}\r\n",
                "x".repeat(padding)
            )
        };
        fs::write(&path, raw(0))?;
        let url = "http://[::1]:8080/api";
        let mut review = Review::prepare(&root)?;
        assert_eq!(
            Commands::read(&root)?.unwrap().backend.as_deref(),
            Some("serve")
        );
        review.urls[1] = url.into();
        let saved = review.write()?;
        assert_eq!(Commands::read(&root)?, Some(saved));
        let doc = Document::read(&root, Path::new(FILENAME))?;
        assert!(doc.bom && doc.crlf);
        for overflow in [0, 1] {
            let before = raw(MAX_BYTES - doc.bytes.len() + overflow);
            fs::write(&path, &before)?;
            let mut review = Review::prepare(&root)?;
            review.urls[1] = url.into();
            if overflow == 0 {
                review.write()?;
                assert_eq!(fs::metadata(&path)?.len(), MAX_BYTES as u64);
                assert!(Commands::read(&root)?.is_some());
            } else {
                assert!(review.write().is_err());
                assert_eq!(fs::read(&path)?, before.as_bytes());
            }
        }
        Ok(())
    }

    #[test]
    fn service_only_null_fields_allow_adding_tasks_and_urls_without_replacing_unknown_keys()
    -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let config = root.join(FILENAME);
        fs::write(
            &config,
            r#"{"frontend":"echo start","tasks":null,"serviceURLs":{"frontend":"","backend":null,"custom":42},"owner":"keep"}"#,
        )?;
        fs::write(
            root.join("package.json"),
            r#"{"scripts":{"build":"touch built"}}"#,
        )?;
        let initial = Commands::read(&root)?.unwrap();
        assert!(initial.tasks.is_empty() && initial.endpoints.is_none());
        let mut review = Review::prepare(&root)?;
        assert!(review.selected.contains(".") && review.keeps(0));
        review.urls[0] = "http://localhost:5190/index".into();
        let saved = review.write()?;
        assert_eq!(saved.pair(), ["echo start", ""]);
        assert_eq!(saved.tasks.len(), 1);
        assert_eq!(saved.tasks[0].command, "npm run build");
        assert_eq!(
            saved.endpoints.as_ref().unwrap().frontend.as_deref(),
            Some("http://localhost:5190/index")
        );
        assert_eq!(Commands::read(&root)?, Some(saved));
        let raw: Value = serde_json::from_slice(&fs::read(config)?)?;
        assert_eq!(raw["serviceURLs"]["custom"], 42);
        assert_eq!(raw["owner"], "keep");
        assert!(!root.join("built").exists());
        Ok(())
    }
    #[test]
    fn merge_preserves_fields_and_rejects_stale_writes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join(FILENAME);
        for dir in ["客户端", "web"] {
            fs::create_dir(root.join(dir)).unwrap();
            fs::write(
                root.join(dir).join("package.json"),
                r#"{"dependencies":{"vite":"1"},"scripts":{"dev":"start","build":"build"}}"#,
            )
            .unwrap();
        }
        let mut new = Review::prepare(&root).unwrap();
        assert!(new.selected.is_empty() && new.suggested(0).is_none());
        new.selected.insert("web".into());
        assert!(new.suggested(0).unwrap().contains("./web"));
        let saved = new.write().unwrap();
        assert!(new.write().is_err());
        assert_eq!(saved.tasks.len(), 1);
        let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        data["other"] = json!(["自定义"]);
        data["tasks"][0]["custom"] = json!(true);
        fs::write(&path, data.to_string()).unwrap();
        let mut next = Review::prepare(&root).unwrap();
        assert!(next.keeps(0) && next.selected.contains("客户端"));
        next.urls[0] = "https://example.invalid".into();
        assert!(next.write().is_err());
        next.urls[0] = "http://127.0.0.1:5173".into();
        let merged = next.write().unwrap();
        assert_eq!(merged.frontend, saved.frontend);
        assert_eq!(merged.tasks.len(), 2);
        let merged: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(merged["tasks"][0]["custom"], true);
        assert_eq!(merged["other"], data["other"]);
        let mut stale = Review::prepare(&root).unwrap();
        stale.urls[0].clear();
        fs::write(&path, "{}").unwrap();
        assert!(stale.write().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
        assert!(Review::prepare(&root).is_ok());
    }
}

#[test]
fn launch_commands_are_local_until_reviewed() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let store = crate::workspace::Store::new(root.join(".settings"));
    let custom = ["  echo test > ran  ".into(), String::new()];
    assert!(
        store
            .save_project_commands(
                &root,
                ["echo bad\nnext".into(), String::new()],
                Default::default()
            )
            .is_err()
    );
    store.save_project_commands(&root, custom.clone(), Default::default())?;
    let commands = Commands::detected(&root, Some(&store), &Suggestions::scan(&root))?;
    assert_eq!(commands.frontend.as_deref(), Some("echo test > ran"));
    assert!(Commands::read(&root)?.is_none());
    let mut form = Review::prepare(&root)?;
    assert!(!form.has_additions());
    form.prefer(custom)?;
    assert_eq!(form.selection[0], None);
    assert!(form.has_additions());
    form.selection[0] = Some(0);
    assert!(!form.has_additions());
    form.urls[1] = " http://localhost:5000 ".into();
    assert!(form.has_additions());
    form.urls[1].clear();
    form.selection[0] = None;
    assert_eq!(form.suggested(0), commands.frontend.as_deref());
    form.write()?;
    assert_eq!(Commands::read(&root)?, Some(commands));
    store.save_project_commands(&root, Default::default(), Default::default())?;
    assert!(store.project_commands(&root)?.is_none());
    assert!(!root.join("ran").exists());
    Ok(())
}

#[test]
fn urls_only_preserve_commands_and_unknown_properties() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let path = root.join(FILENAME);
    std::fs::write(
        &path,
        r#"{"frontend":"npm run dev","backend":"mvn spring-boot:run","note":"keep"}"#,
    )?;
    let mut review = Review::prepare(&root)?;
    review.urls = [
        "http://localhost:5173/app".into(),
        "http://[::1]:8080".into(),
    ];
    let after = review.write()?;
    assert_eq!(after.pair(), ["npm run dev", "mvn spring-boot:run"]);
    let urls = after.endpoints.unwrap();
    assert_eq!(endpoint(&urls.frontend.unwrap())?.port(), Some(5173));
    assert_eq!(endpoint(&urls.backend.unwrap())?.port(), Some(8080));
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(path)?)?["note"],
        "keep"
    );
    assert_eq!(
        endpoint("https://127.0.0.1")?.port_or_known_default(),
        Some(443)
    );
    for url in [
        "http://localhost.example:5173",
        "http://user@localhost:5173",
        "ftp://localhost",
    ] {
        assert!(endpoint(url).is_err())
    }
    Ok(())
}
