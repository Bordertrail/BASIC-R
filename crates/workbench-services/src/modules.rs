//! Passive module discovery shared by build suggestions and output inspection.
mod artifacts;
mod detect;
use crate::{configuration::Task, files::checked};
pub use artifacts::{Artifact, Artifacts};
pub use detect::Suggestions;
#[cfg(test)]
use std::os::unix::fs::PermissionsExt;
use std::{
    collections::{BTreeSet, HashSet},
    ffi::CString,
    fs,
    os::macos::fs::MetadataExt,
    path::{Path, PathBuf},
};

// FileManager.isExecutableFile checks access for the current user. Testing
// all three execute bits also accepts files only other users may execute.
fn can_execute(path: &Path) -> bool {
    CString::new(path.as_os_str().as_encoded_bytes())
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 })
}
pub(crate) fn executable(path: &Path) -> bool {
    path.is_file() && can_execute(path)
}

const IGNORED: &[&str] = &[
    "build",
    "dist",
    "docs",
    "node_modules",
    "public",
    "target",
    "test",
    "tests",
    "vendor",
    "venv",
    "__pycache__",
    "Pods",
    "DerivedData",
    "coverage",
    "out",
    "obj",
    "cmake-build-debug",
    "cmake-build-release",
];
const MARKERS: &[&str] = &[
    "package.json",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "Cargo.toml",
    "go.mod",
    "pyproject.toml",
    "requirements.txt",
    "setup.py",
    "Pipfile",
    "manage.py",
    "main.py",
    "app.py",
    "pubspec.yaml",
    "Package.swift",
    "CMakeLists.txt",
    "Makefile",
    "composer.json",
    "artisan",
    "Gemfile",
    "Rakefile",
    "config.ru",
    "index.php",
    "phpunit.xml",
    "phpunit.xml.dist",
];
/// The workspace picker includes regular directories even when the module
/// scanner ignores their names. Consult Finder for package and hidden flags.
pub fn project_directories(parent: &Path) -> Vec<PathBuf> {
    use objc2_foundation::{
        NSArray, NSDirectoryEnumerationOptions as Options, NSFileManager, NSNumber, NSURL,
        NSURLIsDirectoryKey, NSURLIsPackageKey, NSURLIsSymbolicLinkKey,
    };
    objc2::rc::autoreleasepool(|_| {
        let Some(directory) = NSURL::from_directory_path(parent) else {
            return Vec::new();
        };
        // Foundation exports these immutable resource keys on every supported macOS.
        let [folder, link, package] = unsafe {
            [
                NSURLIsDirectoryKey,
                NSURLIsSymbolicLinkKey,
                NSURLIsPackageKey,
            ]
        };
        let keys = NSArray::from_slice(&[folder, link, package]);
        let Ok(children) = NSFileManager::defaultManager()
            .contentsOfDirectoryAtURL_includingPropertiesForKeys_options_error(
                &directory,
                Some(&keys),
                Options::SkipsHiddenFiles | Options::SkipsPackageDescendants,
            )
        else {
            return Vec::new();
        };
        let mut dirs: Vec<_> = children
            .iter()
            .filter_map(|url| {
                let info = url.resourceValuesForKeys_error(&keys).ok()?;
                let flag = |key| {
                    Some(
                        info.objectForKey(key)?
                            .downcast_ref::<NSNumber>()?
                            .boolValue(),
                    )
                };
                if !flag(folder)? || flag(link)? || flag(package)? {
                    return None;
                }
                let path = url.to_file_path()?;
                Some(parent.join(path.file_name()?))
            })
            .collect();
        dirs.sort_by_cached_key(|p| crate::collation::Name::leaf(p));
        dirs
    })
}

fn visible(entry: &fs::DirEntry) -> bool {
    entry
        .metadata()
        .is_ok_and(|m| m.st_flags() & libc::UF_HIDDEN == 0)
}
fn child_directory(name: &str, ext: &str) -> bool {
    !IGNORED.contains(&name)
        && !matches!(
            ext,
            "app" | "framework" | "bundle" | "xcworkspace" | "xcframework" | "xcodeproj"
        )
}

struct Listing {
    dir: PathBuf,
    names: BTreeSet<String>,
}
impl Listing {
    fn has(&self, name: &str) -> bool {
        self.names.contains(name)
    }
    fn any(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.has(n))
    }
    fn suffix(&self, suffix: &str) -> bool {
        self.names.iter().any(|f| f.ends_with(suffix))
    }
}
#[derive(Clone, Copy)]
enum Scope {
    Services,
    Tasks,
}
impl Scope {
    fn bounds(self) -> (usize, usize) {
        match self {
            Self::Services => (3, 250),
            Self::Tasks => (5, 600),
        }
    }
}
fn walk(
    scope: Scope,
    root: &Path,
    extra: impl Iterator<Item = PathBuf>,
    visit: impl FnMut(Listing) -> bool,
) -> bool {
    walk_until(scope, root, extra, &|| false, visit)
}
fn walk_until(
    scope: Scope,
    root: &Path,
    extra: impl Iterator<Item = PathBuf>,
    cancelled: &dyn Fn() -> bool,
    mut visit: impl FnMut(Listing) -> bool,
) -> bool {
    let (depth, limit) = scope.bounds();
    let mut queue = vec![root.to_owned()];
    let mut seen = HashSet::from([root.to_owned()]);
    for dir in extra {
        if queue.len() < limit && seen.insert(dir.clone()) {
            queue.push(dir);
        }
    }
    let mut index = 0;
    while index < queue.len() && !cancelled() {
        let dir = queue[index].clone();
        index += 1;
        let Ok(relative) = dir.strip_prefix(root) else {
            continue;
        };
        if checked(root, relative).is_err() {
            continue;
        }
        let descend = relative.components().count() < depth;
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut names = BTreeSet::new();
        let mut children = Vec::new();
        for entry in entries.flatten() {
            if cancelled() {
                return false;
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name.starts_with('.') || name.chars().any(char::is_control) {
                continue;
            }
            let ext = name.rsplit_once('.').map_or("", |v| v.1);
            let marker = MARKERS.contains(&name.as_str())
                || matches!(ext, "sln" | "slnx" | "csproj" | "xcodeproj" | "gemspec");
            if !marker && (!descend || queue.len() + children.len() >= limit) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            // FileManager.skipsHiddenFiles also excludes items marked hidden
            // in Finder. Only fetch flags for candidate markers and folders.
            if !(marker || kind.is_dir()) || !visible(&entry) {
                continue;
            }
            if marker
                && names.len() < 128
                && (kind.is_file() || (kind.is_dir() && ext == "xcodeproj"))
            {
                names.insert(name);
            } else if descend
                && kind.is_dir()
                && queue.len() + children.len() < limit
                && child_directory(&name, ext)
                && seen.insert(entry.path())
            {
                children.push(entry.path());
            }
        }
        objc2::rc::autoreleasepool(|_| {
            children.sort_by_cached_key(|path| crate::collation::Name::leaf(path))
        });
        queue.extend(children);
        if !names.is_empty() && !visit(Listing { dir, names }) {
            break;
        }
    }
    queue.len() >= limit
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn manifest_decode_matches_swift_for_bom_invalid_maps_and_ancestor_manager()
    -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let child = root.join("web");
        fs::create_dir(&child)?;
        let manifest = child.join("package.json");
        let valid = r#"{"scripts":{"dev":"touch STARTED","build":"touch BUILT"},"devDependencies":{"vite":"1"}}"#;
        fs::write(
            root.join("package.json"),
            "\u{feff}{\"packageManager\":\"pnpm@9\"}",
        )?;
        fs::write(&manifest, format!("\u{feff}{valid}"))?;
        let suggestions = Suggestions::scan(&root);
        assert_eq!(suggestions.frontend, ["cd ./web && pnpm run dev"]);
        assert_eq!(suggestions.tasks[0].command, "pnpm run build");
        for invalid in [
            r#"{"scripts":{"dev":"touch STARTED","build":false}}"#,
            r#"{"scripts":{"dev":"touch STARTED"},"dependencies":{"vue":42}}"#,
            r#"{"scripts":{"dev":"touch STARTED"},"packageManager":["pnpm"]}"#,
        ] {
            fs::write(&manifest, invalid)?;
            let invalid = Suggestions::scan(&root);
            assert!(
                invalid.frontend.is_empty()
                    && invalid.backend.is_empty()
                    && invalid.tasks.is_empty()
            );
        }
        fs::write(&manifest, valid)?;
        fs::write(
            root.join("package.json"),
            r#"{"packageManager":"pnpm@9","scripts":{"other":1}}"#,
        )?;
        fs::write(root.join("yarn.lock"), "")?;
        assert_eq!(
            Suggestions::services(&root).frontend,
            ["cd ./web && yarn run dev"]
        );
        assert!(!child.join("STARTED").exists() && !child.join("BUILT").exists());
        Ok(())
    }
    #[test]
    fn picker_uses_finder_visibility_and_numeric_order() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        for name in [
            "应用10",
            "应用2",
            "hidden",
            ".files",
            "产品.app",
            "插件.bundle",
            "配置.xcodeproj",
        ] {
            fs::create_dir(root.join(name))?;
        }
        let hidden = CString::new(root.join("hidden").as_os_str().as_encoded_bytes())?;
        if unsafe { libc::chflags(hidden.as_ptr(), libc::UF_HIDDEN) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        std::os::unix::fs::symlink(root.join("应用2"), root.join("alias"))?;
        fs::write(root.join("文本"), "")?;
        let mut list = project_directories(&root);
        // macOS may classify a suffix differently if another application
        // registered it. Match Finder on this host, never infer from its name.
        objc2::rc::autoreleasepool(|_| {
            use objc2_foundation::{NSArray, NSNumber, NSURL, NSURLIsPackageKey};
            let key = unsafe { NSURLIsPackageKey };
            for name in ["插件.bundle", "配置.xcodeproj"] {
                let path = root.join(name);
                let url = NSURL::from_directory_path(&path).unwrap();
                let resource = url
                    .resourceValuesForKeys_error(&NSArray::from_slice(&[key]))
                    .unwrap();
                let is_package = resource
                    .objectForKey(key)
                    .unwrap()
                    .downcast::<NSNumber>()
                    .unwrap()
                    .boolValue();
                assert_eq!(list.contains(&path), !is_package);
                list.retain(|p| p != &path);
            }
        });
        assert_eq!(list, [root.join("应用2"), root.join("应用10")]);
        assert!(project_directories(&root.join("missing")).is_empty());
        Ok(())
    }

    #[test]
    fn finder_hidden_modules_and_markers_are_not_auto_detected() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        for name in ["visible", "hidden", "marker"] {
            let dir = root.join(name);
            fs::create_dir_all(dir.join("dist"))?;
            fs::write(
                dir.join("package.json"),
                r#"{"dependencies":{"vite":"1"},"scripts":{"dev":"touch STARTED","build":"touch BUILT"}}"#,
            )?;
        }
        for file in ["hidden", "marker/package.json"] {
            let path = CString::new(root.join(file).as_os_str().as_encoded_bytes()).unwrap();
            if unsafe { libc::chflags(path.as_ptr(), libc::UF_HIDDEN) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        let suggestions = Suggestions::scan(&root);
        assert_eq!(suggestions.tasks.len(), 1);
        assert_eq!(suggestions.tasks[0].directory.as_deref(), Some("visible"));
        assert_eq!(
            Suggestions::services(&root).frontend,
            ["cd ./visible && npm run dev"]
        );
        let products = Artifacts::scan(&root, &[]);
        assert_eq!(products.items.len(), 1);
        assert_eq!(products.items[0].path, Path::new("visible/dist"));
        Ok(())
    }

    #[test]
    fn wrapper_execution_checks_the_current_users_access() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        fs::write(root.join("build.gradle"), "application")?;
        let script = root.join("gradlew");
        fs::write(&script, "touch STARTED")?;
        for (mode, expected) in [(0o645, "/bin/sh ./gradlew run"), (0o700, "./gradlew run")] {
            if mode == 0o645 && unsafe { libc::getuid() } == 0 {
                continue;
            }
            fs::set_permissions(&script, fs::Permissions::from_mode(mode))?;
            assert_eq!(Suggestions::services(&root).backend, [expected]);
            assert_eq!(
                Suggestions::scan(&root).tasks[0].command,
                expected.replace(" run", " build")
            );
        }
        assert!(!root.join("STARTED").exists());
        Ok(())
    }
    #[test]
    fn passive_workspaces_and_ambiguous_services() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::write(root.join("pnpm-lock.yaml"), "").unwrap();
        let manifest = r#"{"dependencies":{"vite":"1"},"scripts":{"dev":"touch STARTED","build":"touch BUILT","test":"echo Error: no test specified"}}"#;
        let module = root.join("前'端");
        fs::create_dir(&module).unwrap();
        fs::write(module.join("package.json"), manifest).unwrap();
        let settings = Suggestions::scan(&root).defaults();
        assert_eq!(
            settings.frontend.as_deref(),
            Some(r#"cd './前'"'"'端' && pnpm run dev"#)
        );
        assert_eq!(settings.tasks.len(), 1);
        assert_eq!(settings.tasks[0].directory_in(&root).unwrap(), module);
        assert_eq!(settings.tasks[0].command, "pnpm run build");
        for path in ["web", "node_modules/example", "build/old"] {
            fs::create_dir_all(root.join(path)).unwrap();
            fs::write(root.join(path).join("package.json"), manifest).unwrap();
        }
        symlink(&module, root.join("third")).unwrap();
        let all = Suggestions::scan(&root);
        assert_eq!(all.frontend.len(), 2);
        assert_eq!(all.tasks.len(), 2);
        assert_ne!(all.tasks[0].name, all.tasks[1].name);
        assert!(all.defaults().frontend.is_none());
        assert!(!module.join("STARTED").exists() && !module.join("BUILT").exists());
    }
    #[test]
    fn java_wrapper_and_artifacts_are_scoped() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.join("service");
        fs::create_dir_all(dir.join("target")).unwrap();
        fs::write(root.join("mvnw"), "").unwrap();
        fs::write(dir.join("pom.xml"),"<project><properties><java.version>21</java.version></properties><build><plugins><plugin><artifactId>spring-boot-maven-plugin</artifactId></plugin></plugins></build></project>").unwrap();
        let mut cfg = Suggestions::scan(&root).defaults();
        let start = cfg.backend.unwrap();
        assert!(start.contains("-v 21") && start.contains("/bin/sh ../mvnw spring-boot:run"));
        fs::write(dir.join("target/server.jar"), "").unwrap();
        fs::write(dir.join("release.zip"), "").unwrap();
        symlink(dir.join("release.zip"), dir.join("target/link.jar")).unwrap();
        cfg.tasks[0].artifacts = Some(
            ["../mvnw", "release.zip", "target/server.jar", "."]
                .map(String::from)
                .into(),
        );
        let files = Artifacts::scan(&root, &cfg.tasks);
        assert!(files.items.iter().all(|v| v.modified.is_some()));
        assert!(
            files
                .items
                .iter()
                .any(|v| v.path == Path::new("service/release.zip"))
        );
        assert!(
            files
                .items
                .iter()
                .any(|v| v.path == Path::new("service/target/server.jar"))
        );
        assert!(
            !files
                .items
                .iter()
                .any(|v| v.path.ends_with("link.jar") || v.path.ends_with("mvnw"))
        );
        for i in 0..130 {
            fs::write(dir.join(format!("target/{i}.jar")), "").unwrap()
        }
        let files = Artifacts::scan(&root, &cfg.tasks);
        assert!(files.limited);
        assert_eq!(files.items.len(), 128);
    }
}

#[cfg(test)]
mod parity;
