use super::*;
use std::{os::unix::fs::OpenOptionsExt, path::Component, time::SystemTime};
#[derive(Default)]
pub struct Artifacts {
    pub items: Vec<Artifact>,
    pub limited: bool,
}
pub struct Artifact {
    pub path: PathBuf,
    pub directory: bool,
    pub modified: Option<SystemTime>,
}
const MAX: usize = 128;

// Keep explicit paths and SwiftPM aliases relative to their owning module.
// A leading "./" is common in generated manifests and SwiftPM link targets.
fn relative(path: &Path) -> Option<PathBuf> {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => (),
            Component::Normal(name) if !name.eq_ignore_ascii_case(".git") => result.push(name),
            _ => return None,
        }
    }
    Some(result)
}

fn product_metadata(path: &Path) -> Option<fs::Metadata> {
    // Do not follow a replaced ancestor or block on a FIFO at publication time.
    let meta = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_EVTONLY | libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(path)
        .ok()?
        .metadata()
        .ok()?;
    (meta.is_file() || meta.is_dir()).then_some(meta)
}
struct Scanner<'a> {
    root: &'a Path,
    cancelled: &'a dyn Fn() -> bool,
    paths: BTreeSet<PathBuf>,
}
enum Product {
    Explicit,
    Folder,
    Listed { requires_execute: bool },
}
impl Product {
    fn accepts(&self, path: &Path, meta: &fs::Metadata) -> bool {
        match self {
            Self::Explicit => true,
            Self::Folder => meta.is_dir(),
            // Match FileManager.skipsHiddenFiles and URL.isExecutableKey.
            // Unix execute bits for another user do not grant us access.
            Self::Listed { requires_execute } => {
                if !meta.is_file() || meta.st_flags() & libc::UF_HIDDEN != 0 {
                    return false;
                }
                !requires_execute || can_execute(path)
            }
        }
    }
}
impl Scanner<'_> {
    fn add(&mut self, file: PathBuf, product: Product) {
        if (self.cancelled)() || self.paths.len() >= MAX {
            return;
        }
        let Ok(path) = file.strip_prefix(self.root) else {
            return;
        };
        if path.as_os_str().is_empty()
            || self.paths.contains(path)
            || path.iter().any(|c| c.eq_ignore_ascii_case(".git"))
            || checked(self.root, path).is_err()
        {
            return;
        }
        if product_metadata(&file).is_some_and(|meta| product.accepts(&file, &meta)) {
            self.paths.insert(path.into());
        }
    }
    fn collect(&mut self, dir: &Path, exts: &[&str], executables: bool) {
        if (self.cancelled)()
            || self.paths.len() >= MAX
            || !dir
                .canonicalize()
                .is_ok_and(|d| d == dir && d.starts_with(self.root))
        {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if (self.cancelled)() || self.paths.len() >= MAX {
                break;
            }
            let path = entry.path();
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if exts.contains(&ext.as_str()) || executables && ext.is_empty() {
                self.add(
                    path,
                    Product::Listed {
                        requires_execute: ext.is_empty(),
                    },
                );
            }
        }
    }
    fn outputs(&mut self, d: &Path, names: &[&str]) {
        for path in names {
            self.add(d.join(path), Product::Folder);
        }
    }
    fn scan(&mut self, m: Listing) -> bool {
        let d = &m.dir;
        // Preserve the source scan order before applying the 128-entry cap.
        // A later Cargo directory can otherwise crowd out a frontend build.
        if m.has("pom.xml") {
            self.collect(&d.join("target"), &["jar", "war", "ear"], false);
        }
        if m.has("package.json") {
            self.outputs(d, &["dist", "build", "out", ".output", ".next/standalone"]);
        }
        if m.any(&["build.gradle", "build.gradle.kts"]) {
            self.collect(&d.join("build/libs"), &["jar", "war", "ear"], false);
            self.collect(&d.join("build/distributions"), &["zip", "tar", "gz"], false);
            self.outputs(d, &["build/outputs/apk", "build/outputs/bundle"]);
        }
        for mode in ["release", "debug"] {
            if m.has("Cargo.toml") {
                self.collect(
                    &d.join("target").join(mode),
                    &["rlib", "a", "dylib", "so", "exe", "wasm"],
                    true,
                );
            }
            if m.has("Package.swift") {
                let base = d.join(".build");
                if !product_metadata(&base).is_some_and(|meta| meta.is_dir()) {
                    continue;
                }
                let path = base.join(mode);
                let target = match path.read_link() {
                    Ok(to) => {
                        let Some(relative) = relative(&to).filter(|p| !p.as_os_str().is_empty())
                        else {
                            continue;
                        };
                        base.join(relative)
                    }
                    Err(_) => path,
                };
                self.collect(&target, &["dylib", "a"], true);
            }
        }
        if m.has("go.mod") {
            self.outputs(d, &["bin"]);
            self.collect(d, &[], true);
        }
        if m.any(&[
            "pyproject.toml",
            "requirements.txt",
            "setup.py",
            "Pipfile",
            "composer.json",
        ]) {
            self.outputs(d, &["dist"]);
        }
        if m.has("pubspec.yaml") {
            self.outputs(
                d,
                &[
                    "build/web",
                    "build/macos/Build/Products",
                    "build/ios/iphoneos",
                ],
            );
            self.collect(&d.join("build/ios/ipa"), &["ipa"], false);
            self.collect(&d.join("build/app/outputs/flutter-apk"), &["apk"], false);
            self.outputs(d, &["build/app/outputs/bundle"]);
        }
        if m.suffix(".sln") || m.suffix(".slnx") || m.suffix(".csproj") {
            self.outputs(d, &["bin/Release", "bin/Debug"]);
            self.collect(&d.join("bin"), &["nupkg"], false);
        }
        if m.suffix(".xcodeproj") {
            self.outputs(d, &["build/Build/Products"]);
        }
        if m.any(&["Makefile", "CMakeLists.txt"]) {
            self.outputs(
                d,
                &[
                    "build",
                    "bin",
                    "out",
                    "cmake-build-debug",
                    "cmake-build-release",
                ],
            );
            self.collect(d, &["a", "so", "dylib"], true);
        }
        if m.has("Gemfile") || m.suffix(".gemspec") {
            self.collect(d, &["gem"], false);
            self.outputs(d, &["pkg", "public/assets"]);
        }
        self.paths.len() < MAX
    }
}
impl Artifacts {
    pub fn scan(root: &Path, tasks: &[Task]) -> Self {
        Self::scan_until(root, tasks, || false).unwrap_or_default()
    }
    pub fn scan_until(root: &Path, tasks: &[Task], cancelled: impl Fn() -> bool) -> Option<Self> {
        let mut scanner = Scanner {
            cancelled: &cancelled,
            root,
            paths: BTreeSet::new(),
        };
        let mut extra = vec![];
        for t in tasks {
            if scanner.paths.len() >= MAX {
                break;
            }
            if cancelled() {
                return None;
            }
            let Ok(dir) = t.directory_in(root) else {
                continue;
            };
            if dir.strip_prefix(root).ok().and_then(relative).is_none() {
                continue;
            }
            for path in t.artifacts.iter().flatten().take(MAX) {
                if !path.is_empty()
                    && let Some(p) = relative(Path::new(path))
                {
                    scanner.add(dir.join(p), Product::Explicit);
                }
            }
            extra.push(dir);
        }
        let limited = scanner.paths.len() >= MAX
            || walk_until(Scope::Tasks, root, extra.into_iter(), &cancelled, |m| {
                scanner.scan(m)
            })
            || scanner.paths.len() >= MAX;
        if cancelled() {
            return None;
        }
        let mut items: Vec<_> = scanner
            .paths
            .into_iter()
            .filter_map(|path| {
                let meta = product_metadata(&root.join(&path))?;
                Some(Artifact {
                    directory: meta.is_dir(),
                    modified: meta.modified().ok(),
                    path,
                })
            })
            .collect();
        objc2::rc::autoreleasepool(|_| {
            items.sort_by_cached_key(|item| crate::collation::Name::path(&item.path))
        });
        (!cancelled()).then_some(Self { items, limited })
    }
}

#[test]
fn artifact_folder_and_task_boundaries() -> std::io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let five = Path::new("一/二/三/四/五");
    let six = five.join("六");
    for path in [five, &six] {
        let module = root.join(path);
        fs::create_dir_all(module.join("dist"))?;
        fs::write(module.join("package.json"), "{}")?;
        fs::write(module.join("explicit.zip"), [])?;
    }
    let scan = Artifacts::scan(&root, &[]);
    assert_eq!(scan.items.len(), 1);
    assert_eq!(scan.items[0].path, five.join("dist"));
    assert!(!scan.limited);
    let task = Task {
        name: "构建".into(),
        command: "echo build".into(),
        directory: Some(six.to_str().unwrap().into()),
        artifacts: Some(vec![
            "./explicit.zip".into(),
            "explicit.zip".into(),
            "../explicit.zip".into(),
        ]),
    };
    let scan = Artifacts::scan(&root, &[task.clone(), task]);
    assert!(!scan.limited);
    assert_eq!(
        scan.items
            .into_iter()
            .map(|a| a.path)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            five.join("dist"),
            six.join("dist"),
            six.join("explicit.zip")
        ])
    );
    // A full folder queue indicates truncation even before a product exists.
    let wide = tempfile::tempdir()?;
    let base = wide.path().canonicalize()?;
    for i in 0..598 {
        fs::create_dir(base.join(format!("module-{i}")))?;
    }
    assert!(!Artifacts::scan(&base, &[]).limited);
    fs::create_dir(base.join("module-598"))?;
    let full = Artifacts::scan(&base, &[]);
    assert!(full.items.is_empty() && full.limited);
    Ok(())
}

#[test]
fn module_order_precedes_the_artifact_limit() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let target = root.join("target/release");
    fs::create_dir_all(&target)?;
    fs::write(root.join("Cargo.toml"), "")?;
    fs::write(root.join("package.json"), "{}")?;
    fs::write(root.join("pom.xml"), "<project/>")?;
    fs::create_dir(root.join("dist"))?;
    fs::create_dir(root.join(".output"))?;
    fs::write(root.join("target/app.jar"), "")?;
    for i in 0..MAX {
        fs::write(target.join(format!("lib{i}.rlib")), "")?;
    }
    let artifacts = Artifacts::scan(&root, &[]);
    assert!(artifacts.limited);
    assert_eq!(artifacts.items.len(), MAX);
    for name in ["dist", ".output", "target/app.jar"] {
        assert!(
            artifacts
                .items
                .iter()
                .any(|item| item.path == Path::new(name)),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn listed_products_respect_finder_visibility_and_access_but_explicit_paths_are_kept()
-> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    fs::write(root.join("Cargo.toml"), "")?;
    let dir = root.join("target/release");
    fs::create_dir_all(&dir)?;
    for (name, mode) in [
        ("可执行", 0o700),
        ("others", 0o645),
        ("hidden.dylib", 0o644),
        ("visible.a", 0o644),
    ] {
        let file = dir.join(name);
        fs::write(&file, "fixture")?;
        fs::set_permissions(&file, fs::Permissions::from_mode(mode))?;
    }
    let hidden = CString::new(dir.join("hidden.dylib").as_os_str().as_encoded_bytes()).unwrap();
    if unsafe { libc::chflags(hidden.as_ptr(), libc::UF_HIDDEN) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let scan = |tasks: &[Task]| {
        Artifacts::scan(&root, tasks)
            .items
            .into_iter()
            .map(|v| v.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<BTreeSet<_>>()
    };
    let mut expected = BTreeSet::from(["可执行".to_owned(), "visible.a".to_owned()]);
    if unsafe { libc::getuid() } == 0 {
        expected.insert("others".into());
    }
    assert_eq!(scan(&[]), expected);
    let task: Task = serde_json::from_str(
        r#"{"name":"Artifacts","command":"cargo build","artifacts":["target/release/hidden.dylib","target/release/others"]}"#,
    )?;
    expected.extend(["hidden.dylib".to_owned(), "others".to_owned()]);
    assert_eq!(scan(&[task]), expected);
    Ok(())
}

#[test]
fn scoped_artifacts_with_nested_projects() -> std::io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    for path in [
        "apps/web/package.json",
        "apps/web/dist/index.html",
        "apps/api/pom.xml",
        "apps/api/target/api.jar",
        "apps/api/target/classes/Example.class",
        "apps/api/release/result.zip",
        "apps/web/node_modules/library/package.json",
        "apps/web/node_modules/library/dist/index.html",
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, [])?;
    }
    std::os::unix::fs::symlink(root.parent().unwrap(), root.join("apps/api/linked"))?;
    let task: Task = serde_json::from_str(
        r#"{"name":"Package","command":"mvn package","directory":"apps/api","artifacts":["target/api.jar","release/result.zip","../web","linked"]}"#,
    )?;
    let result = Artifacts::scan(&root, &[task]);
    assert!(!result.limited);
    assert_eq!(
        result
            .items
            .iter()
            .map(|v| v.path.to_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "apps/api/release/result.zip",
            "apps/api/target/api.jar",
            "apps/web/dist"
        ]
    );
    Ok(())
}

#[test]
fn artifact_paths_use_natural_order_and_allow_cancellation() -> std::io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    fs::write(root.join("pom.xml"), [])?;
    fs::create_dir(root.join("target"))?;
    for n in [10, 2, 1] {
        fs::write(root.join(format!("target/项目{n}.jar")), [])?;
    }
    let checks = std::cell::Cell::new(0);
    assert!(
        Artifacts::scan_until(&root, &[], || {
            checks.set(checks.get() + 1);
            checks.get() > 3
        })
        .is_none()
    );
    let found = Artifacts::scan(&root, &[]);
    assert_eq!(found.items[1].path, Path::new("target/项目2.jar"));
    assert_eq!(found.items.len(), 3);
    Ok(())
}

#[test]
fn swift_relative_alias_and_explicit_products_reject_special_files_and_retargeted_parent()
-> std::io::Result<()> {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir()?;
    let parent = temp.path().canonicalize()?;
    let root = parent.join("项目");
    let outside = parent.join("outside");
    fs::create_dir_all(&outside)?;
    fs::write(outside.join("bundle.zip"), "external")?;
    fs::create_dir_all(root.join(".build/arm64/release"))?;
    fs::create_dir_all(root.join(".Git"))?;
    fs::create_dir_all(root.join("发布"))?;
    fs::write(root.join("Package.swift"), "")?;
    fs::write(root.join(".build/arm64/release/libExample.dylib"), "")?;
    fs::write(root.join(".Git/config"), "excluded")?;
    fs::write(root.join("发布/bundle.zip"), "")?;
    symlink("./arm64/release", root.join(".build/release"))?;
    symlink(&outside, root.join(".build/debug"))?;
    let fifo = std::ffi::CString::new(root.join("pipe").as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let task: Task = serde_json::from_str(
        r#"{"name":"打包","command":"echo package","artifacts":["./发布/./bundle.zip","发布/bundle.zip",".Git/config","pipe","../outside/bundle.zip"]}"#,
    )?;
    let found = Artifacts::scan(&root, std::slice::from_ref(&task));
    assert_eq!(
        found
            .items
            .into_iter()
            .map(|a| a.path)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            PathBuf::from(".build/arm64/release/libExample.dylib"),
            PathBuf::from("发布/bundle.zip")
        ])
    );
    fs::rename(root.join("发布"), root.join("旧版"))?;
    symlink(&outside, root.join("发布"))?;
    assert!(product_metadata(&root.join("发布/bundle.zip")).is_none());
    let found = Artifacts::scan(&root, &[task]);
    assert_eq!(found.items.len(), 1);
    assert_eq!(
        found.items[0].path,
        Path::new(".build/arm64/release/libExample.dylib")
    );
    Ok(())
}
