//! A file drop plans all edits before showing the confirmation sheet.
use super::*;
use regex::Regex;
use std::{collections::BTreeMap, sync::LazyLock};
mod java;
mod links;

type Identity = (u64, u64, u64, i64, i64, i64, i64);
fn target_folder(root: &Path, folder: &Path) -> io::Result<(u64, u64)> {
    let directory = checked(root, folder)?.symlink_metadata()?;
    if !directory.is_dir() || folder.iter().any(|p| p.eq_ignore_ascii_case(".git")) {
        return Err(Error::other("无效的目标目录"));
    }
    Ok((directory.dev(), directory.ino()))
}
fn occupied(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn identity(root: &Path, path: &Path) -> io::Result<Identity> {
    let m = operations::source(root, path)?.symlink_metadata()?;
    if !m.is_file() {
        return Err(Error::other("仅支持拖动普通文件"));
    }
    Ok((
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    ))
}
fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
fn stem(path: &Path) -> &str {
    path.file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
}
fn replace(text: &str, edits: BTreeMap<(usize, usize), String>) -> String {
    let mut boundary = text.len();
    let mut result = text.to_owned();
    for ((start, end), value) in edits.into_iter().rev() {
        if end <= boundary {
            result.replace_range(start..end, &value);
            boundary = start
        }
    }
    result
}
fn mentions(root: &Path, path: &Path, name: &str) -> io::Result<bool> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(checked(root, path)?)?;
    if !file.metadata()?.is_file() {
        return Ok(false);
    }
    let mut buffer = vec![0; 65536 + name.len()];
    let mut tail = 0;
    loop {
        let count = file.read(&mut buffer[tail..])?;
        if count == 0 {
            return Ok(false);
        }
        let total = count + tail;
        if buffer[..total]
            .windows(name.len())
            .any(|v| v == name.as_bytes())
        {
            return Ok(true);
        }
        tail = total.min(name.len() - 1);
        buffer.copy_within(total - tail..total, 0);
    }
}
pub struct Plan {
    root: PathBuf,
    source: PathBuf,
    destination: PathBuf,
    original: Identity,
    folder_id: (u64, u64),
    edits: Vec<(Document, String)>,
}
impl Plan {
    pub fn prepare(root: &Path, path: &Path, folder: &Path) -> io::Result<Self> {
        let original = identity(root, path)?;
        let folder_id = target_folder(root, folder)?;
        if stem(path).is_empty() || path.parent() == Some(folder) {
            return Err(Error::other("无效的目标目录"));
        }
        let destination = folder.join(path.file_name().unwrap());
        if occupied(&root.join(&destination))? {
            return Err(ErrorKind::AlreadyExists.into());
        }
        let mut plan = Self {
            root: root.into(),
            source: path.into(),
            destination,
            original,
            folder_id,
            edits: vec![],
        };
        let java = if path.extension().is_some_and(|v| v == "java") {
            let Some(rules) =
                java::Java::new(root, &Document::read(root, path)?, &plan.destination)?
            else {
                return Ok(plan);
            };
            Some(rules)
        } else {
            None
        };
        let mut total = 0;
        let mut scan = |file: &Path| -> io::Result<()> {
            let ext = extension(file);
            let moving = path == file;
            let supported = if java.is_some() {
                ext == "java"
            } else {
                links::supported(&ext)
            };
            if !supported || (!moving && !mentions(root, file, stem(path))?) {
                return Ok(());
            }
            let doc = Document::read(root, file)?;
            let replacement = match &java {
                Some(rules) => rules.rewrite(root, &doc, moving)?,
                None => links::rewrite(root, path, &plan.destination, &doc),
            };
            if replacement != doc.text {
                total += doc.bytes.len() + replacement.len();
                if total > 16 * 1024 * 1024 {
                    return Err(Error::other("引用修改合计超过 16 MiB"));
                }
                plan.edits.push((doc, replacement));
            }
            Ok(())
        };
        scan(path)?;
        let mut pending = entries(root, Path::new(""), 0)?;
        while let Some(row) = pending.pop() {
            let name = row.path.file_name().unwrap().to_string_lossy();
            if name.starts_with('.') || row.path == path {
                continue;
            }
            if row.folder {
                if !matches!(
                    name.as_ref(),
                    "target"
                        | "build"
                        | "dist"
                        | "out"
                        | "vendor"
                        | "Pods"
                        | "DerivedData"
                        | "coverage"
                        | "__pycache__"
                ) && !matches!(
                    extension(&row.path).as_str(),
                    "app" | "bundle" | "framework" | "xcodeproj" | "xcworkspace"
                ) {
                    pending.extend(entries(root, &row.path, 0)?);
                }
            } else {
                scan(&row.path)?
            }
        }
        if identity(root, path)? != original || target_folder(root, folder)? != folder_id {
            return Err(Error::other("移动源已变化"));
        }
        Ok(plan)
    }
    pub fn source(&self) -> &Path {
        &self.source
    }
    pub fn destination(&self) -> &Path {
        &self.destination
    }
    pub fn affected(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.edits.iter().map(|(d, _)| d.path.as_path())
    }
    pub fn apply(self) -> io::Result<PathBuf> {
        let root = &self.root;
        let changed = || Error::other("磁盘内容已变化，已取消移动");
        let folder = self.destination.parent().ok_or_else(changed)?;
        if identity(root, &self.source)? != self.original
            || target_folder(root, folder)? != self.folder_id
            || occupied(&root.join(&self.destination))?
        {
            return Err(changed());
        }
        for (original, _) in &self.edits {
            if !original.same_baseline(&Document::read(root, &original.path)?) {
                return Err(changed());
            }
        }
        let mut written = vec![];
        let result = (|| {
            let mut expected = self.original;
            for (original, text) in &self.edits {
                let saved = original.save(root, text)?;
                written.push((saved, &original.text));
                if original.path == self.source {
                    expected = identity(root, &self.source)?;
                }
            }
            for (saved, _) in &written {
                if !saved.same_baseline(&Document::read(root, &saved.path)?) {
                    return Err(changed());
                }
            }
            if identity(root, &self.source)? != expected
                || target_folder(root, folder)? != self.folder_id
            {
                return Err(changed());
            }
            operations::move_reviewed(
                root,
                &self.source,
                root,
                folder,
                self.destination
                    .file_name()
                    .unwrap()
                    .to_str()
                    .ok_or_else(changed)?,
                Some((expected.0, expected.1)),
                Some(self.folder_id),
            )
        })();
        result.map_err(|error| {
            let mut failures = vec![];
            for (saved, old) in written.into_iter().rev() {
                if saved.save(root, old).is_err() {
                    failures.push(saved.path.display().to_string())
                }
            }
            if failures.is_empty() {
                error
            } else {
                Error::other(format!("{error}，无法回滚的文件有 {}", failures.join("，")))
            }
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn fixture(files: &[(&str, &str)]) -> io::Result<(tempfile::TempDir, PathBuf)> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        fs::create_dir_all(root.join("app/model"))?;
        for (path, text) in files {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, text)?;
        }
        Ok((temp, root))
    }
    #[test]
    fn relative_paths_and_collision() -> io::Result<()> {
        let (_dir, r) = fixture(&[
            ("lib/a.ts", "import './b';"),
            ("lib/b.ts", "export {}"),
            ("main.vue", "import a from './lib/a'"),
            ("dist/app.js", "import './lib/a.ts'"),
        ])?;
        let plan = || Plan::prepare(&r, Path::new("lib/a.ts"), Path::new("app/model"));
        let p = plan()?;
        assert_eq!(p.affected().len(), 2);
        fs::write(r.join("main.vue"), "import a from './lib/a' // updated")?;
        assert!(p.apply().is_err());
        let p = plan()?;
        let moved = p.apply()?;
        assert_eq!(fs::read_to_string(r.join(moved))?, "import '../../lib/b';");
        assert_eq!(
            fs::read_to_string(r.join("main.vue"))?,
            "import a from './app/model/a' // updated"
        );
        Ok(())
    }
    #[test]
    fn java_peers_and_shadowed_wildcard() -> io::Result<()> {
        let (_dir, r) = fixture(&[
            (
                "app/a/User.java",
                "\u{feff}package app.a;\r\nclass User { Group g; }\r\n",
            ),
            ("app/a/Group.java", "package app.a; class Group { User u; }"),
            (
                "web/View.java",
                "package web; import app.a.*; class View { User u; }",
            ),
            ("other/User.java", "package other; class User {}"),
            (
                "other/Peer.java",
                "package other; import app.a.*; class Peer { User u; }",
            ),
            (
                "web/More.java",
                "package web; // app.a.User\nclass More { app.a.User u; }",
            ),
        ])?;
        let p = Plan::prepare(&r, Path::new("app/a/User.java"), Path::new("app/model"))?;
        assert_eq!(p.affected().len(), 4);
        let dest = p.apply()?;
        let user = fs::read_to_string(r.join(dest))?;
        assert!(
            user.starts_with("\u{feff}package app.model;\r\n")
                && user.contains("import app.a.Group;")
        );
        assert!(
            fs::read_to_string(r.join("web/More.java"))?
                .contains("// app.a.User\nclass More { app.model.User")
        );
        assert!(fs::read_to_string(r.join("app/a/Group.java"))?.contains("import app.model.User;"));
        Ok(())
    }
    #[test]
    fn failed_later_write_rolls_back() -> io::Result<()> {
        let original = "package app.x; class User {}";
        let prefix = "package api; import app.x.User; class Other {} //";
        let large = format!("{prefix}{}", " ".repeat(MAX_TEXT - prefix.len()));
        let (_dir, r) = fixture(&[("app/x/User.java", original), ("api/Other.java", &large)])?;
        let p = Plan::prepare(&r, Path::new("app/x/User.java"), Path::new("app/model"))?;
        assert_eq!(p.affected().len(), 2);
        assert!(p.apply().is_err());
        assert_eq!(fs::read_to_string(r.join("app/x/User.java"))?, original);
        assert!(!r.join("app/model/User.java").exists());
        Ok(())
    }
}

#[cfg(test)]
mod parity {
    use super::tests::fixture;
    use super::*;
    fn prepare(root: &Path, source: &str) -> io::Result<Plan> {
        Plan::prepare(root, Path::new(source), Path::new("app/model"))
    }
    #[test]
    fn java_static_import_comments_and_strings() -> io::Result<()> {
        let unrelated = "package unrelated; import xyz.User; class Other { User user; }";
        let (_dir, r) = fixture(&[
            (
                "app/entity/User.java",
                "package app.entity;\npublic class User { public static int ID; Group group; }",
            ),
            (
                "app/entity/Group.java",
                "package app.entity;\npublic class Group { User user; }",
            ),
            (
                "app/web/Api.java",
                "package app.web;\nimport app.entity.User;\nimport static app.entity.User.ID;\nclass Api { User u; }",
            ),
            ("app/web/Other.java", unrelated),
            (
                "app/web/View.java",
                "package app.web;\nimport app.entity.*;\nclass View { User u; }",
            ),
            (
                "app/web/More.java",
                "package app.web;\n// app.entity.User\nclass More { app.entity.User u; String s = \"app.entity.User\"; }",
            ),
        ])?;
        let plan = prepare(&r, "app/entity/User.java")?;
        assert_eq!(plan.affected().len(), 5);
        let file = plan.apply()?;
        let read = |path: &str| fs::read_to_string(r.join(path));
        let content = fs::read_to_string(r.join(file))?;
        assert!(
            content.contains("package app.model;") && content.contains("import app.entity.Group;")
        );
        for path in ["app/entity/Group.java", "app/web/View.java"] {
            assert!(read(path)?.contains("import app.model.User;"))
        }
        assert!(
            read("app/web/Api.java")?
                .contains("import app.model.User;\nimport static app.model.User.ID;")
        );
        assert_eq!(read("app/web/Other.java")?, unrelated);
        assert!(read("app/web/More.java")?.contains(
            "// app.entity.User\nclass More { app.model.User u; String s = \"app.entity.User\";"
        ));
        Ok(())
    }
    #[test]
    fn collision_and_link_edit_never_overwritten() -> io::Result<()> {
        let (_dir, r) = fixture(&[("one.md", "[link](two.md)"), ("two.md", "text")])?;
        let plan = prepare(&r, "two.md")?;
        assert_eq!(plan.affected().len(), 1);
        let dest = r.join(&plan.destination);
        let link = r.join("one.md");
        fs::write(&dest, "keep")?;
        assert!(plan.apply().is_err());
        assert_eq!(fs::read_to_string(&link)?, "[link](two.md)");
        assert_eq!(fs::read_to_string(&dest)?, "keep");
        fs::remove_file(&dest)?;
        let plan = prepare(&r, "two.md")?;
        fs::write(&link, "changed")?;
        assert!(plan.apply().is_err());
        assert_eq!(fs::read_to_string(&link)?, "changed");
        let plan = prepare(&r, "two.md")?;
        assert_eq!(plan.affected().len(), 0);
        plan.apply()?;
        assert_eq!(fs::read_to_string(&dest)?, "text");
        Ok(())
    }
    #[test]
    fn replaced_folder_or_dangling_target_cannot_receive_move() -> io::Result<()> {
        let (_dir, r) = fixture(&[("one.md", "[x](two.md)"), ("two.md", "keep")])?;
        let plan = prepare(&r, "two.md")?;
        let folder = r.join("app/model");
        fs::rename(&folder, r.join("app/parked"))?;
        fs::create_dir(&folder)?;
        assert!(plan.apply().is_err());
        let plan = prepare(&r, "two.md")?;
        let target = folder.join("two.md");
        std::os::unix::fs::symlink("missing", &target)?;
        assert!(prepare(&r, "two.md").is_err());
        assert!(plan.apply().is_err());
        assert_eq!(fs::read_link(target)?, Path::new("missing"));
        assert_eq!(fs::read_to_string(r.join("one.md"))?, "[x](two.md)");
        assert_eq!(fs::read_to_string(r.join("two.md"))?, "keep");
        Ok(())
    }
    #[test]
    fn scan_checks_java_snapshot_and_case_sensitive_extensions() -> io::Result<()> {
        let (_dir, r) = fixture(&[
            ("app/a/User.java", "package app.a; class User { Group x; }"),
            ("app/a/Group.JAVA", "package app.a; class Group {}"),
            ("lib/a.TS", "export {}"),
            ("main.js", "import './lib/a'"),
        ])?;
        let path = Path::new("app/a/User.java");
        let original = Document::read(&r, path)?;
        let rules = java::Java::new(&r, &original, Path::new("app/model/User.java"))?.unwrap();
        assert_eq!(
            rules.rewrite(&r, &original, true)?,
            "package app.model; class User { Group x; }"
        );
        fs::write(r.join(path), "package app.a; class User { Group y; }")?;
        assert!(rules.rewrite(&r, &Document::read(&r, path)?, true).is_err());
        assert_eq!(prepare(&r, "lib/a.TS")?.affected().len(), 0);
        Ok(())
    }
    #[test]
    fn mentions_handles_split_utf8_and_absent_names() -> io::Result<()> {
        let needle = "菜单🦀";
        let text = format!("{}{}", "z".repeat(65_536 + needle.len() - 1), needle);
        let (_dir, r) = fixture(&[("content.md", &text)])?;
        assert!(mentions(&r, Path::new("content.md"), needle)?);
        assert!(!mentions(&r, Path::new("content.md"), "菜单😀")?);
        Ok(())
    }
    #[test]
    fn byte_exact_java_move() -> io::Result<()> {
        let source = "\u{feff}package app.entity;\r\npublic class User {}\r\n";
        let (_dir, r) = fixture(&[("app/entity/User.java", source)])?;
        let dest = prepare(&r, "app/entity/User.java")?.apply()?;
        assert_eq!(
            fs::read(r.join(dest))?,
            source.replace("app.entity", "app.model").as_bytes()
        );
        Ok(())
    }
    #[test]
    fn unrelated_oversized_file_and_changed_source() -> io::Result<()> {
        let (_dir, r) = fixture(&[("asset.txt", "old"), ("large.js", &"x".repeat(2_100_000))])?;
        let plan = prepare(&r, "asset.txt")?;
        assert_eq!(plan.affected().len(), 0);
        fs::write(r.join("asset.txt"), "edited externally")?;
        assert!(plan.apply().is_err());
        assert_eq!(
            fs::read_to_string(r.join("asset.txt"))?,
            "edited externally"
        );
        Ok(())
    }
}
