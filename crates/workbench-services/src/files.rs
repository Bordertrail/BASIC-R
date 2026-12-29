//! Read only visible directories, preserving opaque macOS file names.
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::{self, Error, ErrorKind, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
};

pub mod operations;
mod save;
pub use save::SaveRecovery;
pub mod selection;
pub const MAX_TEXT: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Row {
    pub path: PathBuf,
    pub depth: usize,
    pub folder: bool,
    pub expanded: bool,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    identity: (u64, u64),
    pub text: String,
    pub bom: bool,
    pub crlf: bool,
    // Only the file viewer may open binary data. Editor, search, Git and
    // refactoring callers keep using the strict text-only read path.
    pub viewer: Option<std::sync::Arc<crate::preview::Viewer>>,
}

fn project_path(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    if !root.is_absolute()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(Error::new(ErrorKind::InvalidInput, "无效的项目相对路径"));
    }
    let path = if relative.as_os_str().is_empty() {
        root.to_owned()
    } else {
        root.join(relative)
    };
    Ok(path)
}

pub(crate) fn checked(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let path = project_path(root, relative)?;
    if path.canonicalize()? != path {
        return Err(Error::other("路径包含符号链接或已移出项目"));
    }
    Ok(path)
}

/// Recover a missing selection without silently crossing a permission or link boundary.
pub fn surviving_directory(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    for ancestor in relative.ancestors() {
        match checked(root, ancestor).and_then(fs::metadata) {
            Ok(meta) if meta.is_dir() => return Ok(ancestor.to_owned()),
            Ok(_) => continue,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    Err(Error::new(ErrorKind::NotFound, "项目目录已不存在"))
}

fn read_regular(path: PathBuf, bytes: &mut Vec<u8>) -> io::Result<fs::Metadata> {
    read_bounded(path, bytes, MAX_TEXT)
}
fn read_bounded(path: PathBuf, bytes: &mut Vec<u8>, limit: usize) -> io::Result<fs::Metadata> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW_ANY)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(Error::other("仅支持普通文件"));
    }
    let too_large = || {
        Error::other(if limit == MAX_TEXT {
            "编辑器仅支持不超过 2 MiB 的文件"
        } else {
            "预览仅支持不超过 32 MiB 的文件"
        })
    };
    if metadata.len() > limit as u64 {
        return Err(too_large());
    }
    bytes.clear();
    bytes.reserve(metadata.len() as usize + 1);
    file.take(limit as u64 + 1).read_to_end(bytes)?;
    if bytes.len() > limit {
        return Err(too_large());
    }
    Ok(metadata)
}
fn decode_text(bytes: &[u8]) -> io::Result<&str> {
    let utf8 = || Error::new(ErrorKind::InvalidData, "编辑器仅支持 UTF-8 文本文件");
    if bytes.contains(&0) {
        return Err(utf8());
    }
    std::str::from_utf8(bytes).map_err(|_| utf8())
}
/// The walk emits exact names from checked directories. For these paths,
/// open with O_NOFOLLOW_ANY rejects links at every component in one syscall,
/// including a directory swapped after enumeration. Recent items still need
/// canonical spelling checks. Reuse one bounded buffer across the walk.
pub(crate) fn search_text<'a>(
    root: &Path,
    relative: &Path,
    recent: bool,
    bytes: &'a mut Vec<u8>,
) -> io::Result<&'a str> {
    let path = if recent {
        checked(root, relative)?
    } else {
        project_path(root, relative)?
    };
    read_regular(path, bytes)?;
    decode_text(bytes)
}
impl Document {
    pub fn identity(&self) -> (u64, u64) {
        self.identity
    }
    pub fn read(root: &Path, relative: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        let metadata = read_regular(checked(root, relative)?, &mut bytes)?;
        Self::from_text(relative, metadata, bytes)
    }

    pub fn open_for_view(root: &Path, relative: &Path) -> io::Result<Self> {
        use crate::preview::{Format, Viewer};
        let Some(kind @ (Format::Image | Format::Excel | Format::Csv)) = Format::detect(relative)
        else {
            return Self::read(root, relative);
        };
        let mut bytes = Vec::new();
        let metadata = read_bounded(checked(root, relative)?, &mut bytes, 32 * 1024 * 1024)?;
        if kind == Format::Csv && bytes.len() <= MAX_TEXT && decode_text(&bytes).is_ok() {
            return Self::from_text(relative, metadata, bytes);
        }
        let viewer = Viewer::from_bytes(kind, &bytes)?;
        Ok(Self {
            path: relative.to_owned(),
            identity: (metadata.dev(), metadata.ino()),
            bytes,
            text: String::new(),
            bom: false,
            crlf: false,
            viewer: Some(std::sync::Arc::new(viewer)),
        })
    }

    fn from_text(relative: &Path, metadata: fs::Metadata, bytes: Vec<u8>) -> io::Result<Self> {
        let raw = decode_text(&bytes)?;
        let bom = raw.starts_with('\u{feff}');
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let crlf = raw.contains("\r\n")
            && raw
                .match_indices('\n')
                .all(|(i, _)| i > 0 && raw.as_bytes()[i - 1] == b'\r');
        let text = if crlf {
            raw.replace("\r\n", "\n")
        } else {
            raw.to_owned()
        };
        Ok(Self {
            bytes,
            identity: (metadata.dev(), metadata.ino()),
            text,
            bom,
            crlf,
            path: relative.to_owned(),
            viewer: None,
        })
    }
}

pub fn tree(root: &Path, expanded: &BTreeSet<PathBuf>) -> io::Result<Vec<Row>> {
    refresh_tree(root, &mut expanded.clone())
}
pub fn refresh_tree(root: &Path, expanded: &mut BTreeSet<PathBuf>) -> io::Result<Vec<Row>> {
    rebuild(root, expanded, &[], None)
}

pub fn refresh_changed(
    root: &Path,
    expanded: &mut BTreeSet<PathBuf>,
    previous: &[Row],
    changes: &crate::watch::Changes,
) -> io::Result<Vec<Row>> {
    rebuild(root, expanded, previous, changes.directories())
}

fn rebuild(
    root: &Path,
    expanded: &mut BTreeSet<PathBuf>,
    previous: &[Row],
    affected: Option<BTreeSet<&Path>>,
) -> io::Result<Vec<Row>> {
    let mut cached = std::collections::HashMap::<&Path, Vec<Row>>::new();
    if let Some(dirs) = affected {
        for row in previous.iter().rev() {
            if row.expanded && !dirs.contains(row.path.as_path()) {
                cached.entry(&row.path).or_default();
            }
            if let Some(parent) = row.path.parent()
                && !dirs.contains(parent)
            {
                let mut copy = row.clone();
                copy.expanded = false;
                cached.entry(parent).or_default().push(copy);
            }
        }
    }
    let mut listing = |dir: &Path, depth| match cached.remove(dir) {
        Some(rows) => Ok(rows),
        None => entries(root, dir, depth),
    };
    let mut rows = Vec::new();
    let mut pending = listing(Path::new(""), 0)?;
    // Keep expansion choices inside a collapsed subtree. Forget a removed
    // folder and its descendants once its parent has been enumerated.
    let mut listed = BTreeSet::from([PathBuf::new()]);
    let mut folders = BTreeSet::new();
    while let Some(mut row) = pending.pop() {
        if row.folder {
            folders.insert(row.path.clone());
        }
        if row.folder && expanded.contains(&row.path) {
            match listing(&row.path, row.depth + 1) {
                Ok(children) => {
                    pending.extend(children);
                    listed.insert(row.path.clone());
                    row.expanded = true;
                }
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    folders.remove(&row.path);
                    continue;
                }
                Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                    folders.remove(&row.path);
                }
                Err(e) => return Err(e),
            }
        }
        rows.push(row);
    }
    expanded.retain(|path| {
        !path.as_os_str().is_empty()
            && path.ancestors().all(|ancestor| {
                !ancestor.parent().is_some_and(|p| listed.contains(p)) || folders.contains(ancestor)
            })
    });
    Ok(rows)
}

pub(crate) fn entries(root: &Path, relative: &Path, depth: usize) -> io::Result<Vec<Row>> {
    let mut items = Vec::new();
    for entry in fs::read_dir(checked(root, relative)?)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let folder = kind.is_dir();
        if !folder && !kind.is_file() {
            continue;
        }
        let name = entry.file_name();
        if folder && (name == ".git" || name == "node_modules") {
            continue;
        }
        items.push(Row {
            path: relative.join(name),
            folder,
            depth,
            expanded: false,
        });
    }
    // Stack pops the alphabetically first directory first.
    objc2::rc::autoreleasepool(|_| {
        items.sort_by_cached_key(|item| {
            std::cmp::Reverse((!item.folder, crate::collation::Name::leaf(&item.path)))
        })
    });
    Ok(items)
}

#[derive(Debug, Default)]
pub struct ReviewDiff {
    pub text: String,
    pub changed: bool,
    pub truncated: bool,
}

/// Compare snapshots in a private, non-repository directory. The patch is
/// display-only, never used as input for a save.
pub fn review(root: &Path, baseline: &Document, text: &str) -> io::Result<ReviewDiff> {
    use crate::git::PREVIEW;
    use std::{os::unix::fs::PermissionsExt, process::Stdio};
    if text.contains('\0') || text.len() > MAX_TEXT {
        return Err(Error::other("无法比较此编辑内容"));
    }
    let current = Document::read(root, &baseline.path)?;
    let changed = !baseline.same_baseline(&current);
    if current.text == text {
        return Ok(ReviewDiff {
            changed,
            ..Default::default()
        });
    }
    let temp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    fs::write(temp.path().join("On Disk"), &current.text)?;
    fs::write(temp.path().join("Editor"), text)?;
    let mut child = std::process::Command::new("/usr/bin/git")
        .current_dir(temp.path())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "core.quotePath=false",
            "diff",
            "--no-relative",
            "--no-index",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--text",
            "--",
            "On Disk",
            "Editor",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut bytes = Vec::new();
    let read = (|| -> io::Result<()> {
        let mut stdout = child.stdout.take().expect("piped stdout");
        stdout
            .by_ref()
            .take(PREVIEW as u64 + 1)
            .read_to_end(&mut bytes)?;
        io::copy(&mut stdout, &mut io::sink())?;
        Ok(())
    })();
    let status = child.wait()?;
    read?;
    if !matches!(status.code(), Some(0 | 1)) {
        return Err(Error::other("Git 无法比较磁盘与编辑内容"));
    }
    let truncated = bytes.len() > PREVIEW;
    bytes.truncate(PREVIEW);
    Ok(ReviewDiff {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        changed,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn targeted_refresh_reuses_unaffected_listing_until_rescan() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let mut expanded = BTreeSet::from([PathBuf::from("a"), PathBuf::from("b")]);
        for dir in &expanded {
            fs::create_dir(root.join(dir))?;
        }
        let before = tree(&root, &expanded)?;
        for name in ["a/10", "a/2", "b/unreported"] {
            fs::write(root.join(name), "")?;
        }
        let mut changes = crate::watch::Changes::default();
        changes.record(Path::new("a/10"));
        let rows = refresh_changed(&root, &mut expanded, &before, &changes)?;
        assert_eq!(
            rows.iter()
                .map(|r| r.path.to_str().unwrap())
                .collect::<Vec<_>>(),
            ["a", "a/2", "a/10", "b"]
        );
        changes.rescan();
        let all = refresh_changed(&root, &mut expanded, &rows, &changes)?;
        assert_eq!(all.last().unwrap().path, Path::new("b/unreported"));
        Ok(())
    }

    #[test]
    fn recover_moved_selection_without_following_links() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let folder = Path::new("库/模块/源");
        fs::create_dir_all(root.join(folder))?;
        assert_eq!(surviving_directory(&root, folder)?, folder);
        fs::rename(root.join("库/模块"), root.join("另一个模块"))?;
        assert_eq!(surviving_directory(&root, folder)?, Path::new("库"));
        std::os::unix::fs::symlink(root.join("另一个模块"), root.join("库/模块"))?;
        assert!(surviving_directory(&root, folder).is_err());
        assert!(surviving_directory(&root, Path::new("../")).is_err());
        fs::rename(root.join("库"), root.join("旧库"))?;
        assert_eq!(surviving_directory(&root, folder)?, Path::new(""));
        Ok(())
    }

    #[test]
    fn collapsed_children_survive_but_deleted_directories_are_forgotten() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let config = root.join("src/config");
        fs::create_dir_all(&config)?;
        fs::write(config.join(".env"), "key=value")?;
        let mut expanded = BTreeSet::from([PathBuf::from("src/config")]);
        assert_eq!(refresh_tree(&root, &mut expanded)?.len(), 1);
        expanded.insert("src".into());
        let rows = refresh_tree(&root, &mut expanded)?;
        assert_eq!(selection::visible(&rows, ".ENV"), vec![0, 1, 2]);
        fs::rename(config.join(".env"), config.join(".env.example"))?;
        assert_eq!(
            refresh_tree(&root, &mut expanded)?[2].path,
            Path::new("src/config/.env.example")
        );
        fs::rename(&config, temp.path().join("moved"))?;
        refresh_tree(&root, &mut expanded)?;
        assert_eq!(expanded, BTreeSet::from(["src".into()]));
        fs::create_dir(&config)?;
        fs::write(config.join(".env"), "NEW")?;
        let rows = refresh_tree(&root, &mut expanded)?;
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter()
                .any(|r| r.path == Path::new("src/config") && !r.expanded)
        );
        Ok(())
    }

    #[test]
    fn actual_tree_sorts_chinese_folders_and_leaf_numbers_on_refresh() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        for name in ["项目10", "项目2", ".配置", ".git", "node_modules"] {
            fs::create_dir(root.join(name))?;
        }
        for name in ["a.txt", ".env", "项目2/日志10.txt", "项目2/日志2.txt"] {
            fs::write(root.join(name), "")?;
        }
        let mut expanded = BTreeSet::from(["项目2".into()]);
        let before = refresh_tree(&root, &mut expanded)?;
        let locate =
            |rows: &[Row], name: &str| rows.iter().position(|r| r.path == Path::new(name)).unwrap();
        assert_eq!(before.len(), 7);
        assert!(locate(&before, "项目2") < locate(&before, "项目10"));
        assert!(locate(&before, "项目2/日志2.txt") < locate(&before, "项目2/日志10.txt"));
        for folder in ["项目2", "项目10", ".配置"] {
            for file in ["a.txt", ".env"] {
                assert!(locate(&before, folder) < locate(&before, file));
            }
        }
        fs::write(root.join("项目2/日志3.txt"), "")?;
        let after = refresh_tree(&root, &mut expanded)?;
        let position = locate(&after, "项目2/日志3.txt");
        assert_eq!(position, locate(&after, "项目2/日志2.txt") + 1);
        assert_eq!(position + 1, locate(&after, "项目2/日志10.txt"));
        Ok(())
    }

    #[test]
    fn tree_only_visits_expanded_directories() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        for name in ["src/内部", "node_modules", ".git"] {
            fs::create_dir_all(root.join(name))?;
        }
        fs::write(root.join("src/内部/file.rs"), "")?;
        fs::write(root.join(".env"), "")?;
        symlink(root.join("src"), root.join("link"))?;
        let rows = tree(&root, &BTreeSet::new())?;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].path, Path::new("src"));
        let rows = tree(&root, &BTreeSet::from(["src".into(), "src/内部".into()]))?;
        assert_eq!(rows.len(), 4);
        assert!(rows[0].expanded && rows[1].expanded);
        assert_eq!(rows[2].depth, 2);
        assert_eq!(rows[3].path, Path::new(".env"));
        Ok(())
    }

    #[test]
    fn text_preserves_disk_bytes_and_mixed_endings() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let file = Path::new("中文 文件.md");
        let contents = "\u{feff}😀\r\ne\u{301}\r\n";
        fs::write(root.join(file), contents)?;
        let doc = Document::read(&root, file)?;
        assert_eq!(doc.bytes, contents.as_bytes());
        assert!(doc.bom && doc.crlf);
        assert_eq!(doc.text, "😀\ne\u{301}\n");
        fs::write(root.join(file), "a\r\nb\n")?;
        let doc = Document::read(&root, file)?;
        assert_eq!(doc.text, "a\r\nb\n");
        assert!(!doc.crlf && !doc.bom);
        Ok(())
    }

    #[test]
    fn review_compares_current_disk_without_writing() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = Path::new("编辑.txt");
        fs::write(root.join(path), "before")?;
        let doc = Document::read(&root, path)?;
        fs::write(root.join(path), "external")?;
        let patch = review(&root, &doc, "draft")?;
        assert!(
            patch.changed
                && !patch.truncated
                && patch.text.contains("-external")
                && patch.text.contains("+draft")
        );
        let same = review(&root, &doc, "external")?;
        assert!(same.changed && same.text.is_empty() && !same.truncated);
        assert_eq!(fs::read(root.join(path))?, b"external");
        Ok(())
    }
    #[test]
    fn review_limit_never_shortens_the_saved_draft() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = Path::new("large");
        fs::write(root.join(path), "before")?;
        let doc = Document::read(&root, path)?;
        let draft = "draft line\n".repeat(30_000);
        let patch = review(&root, &doc, &draft)?;
        assert!(!patch.changed && patch.truncated);
        assert_eq!(patch.text.len(), 180_000);
        assert_eq!(doc.save(&root, &draft)?.text, draft);
        assert_eq!(fs::read_to_string(root.join(path))?, draft);
        Ok(())
    }
    #[test]
    fn refuses_links_binary_invalid_and_oversize() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let file = Path::new("file");
        fs::write(root.join(file), vec![b'x'; MAX_TEXT])?;
        assert_eq!(Document::read(&root, file)?.text.len(), MAX_TEXT);
        symlink(root.join(file), root.join("alias"))?;
        symlink(&root, root.join("loop"))?;
        for invalid in ["alias", "loop/file", "../file", "/tmp", ""] {
            assert!(Document::read(&root, Path::new(invalid)).is_err());
        }
        for data in [vec![0], vec![0xff], vec![b'x'; MAX_TEXT + 1]] {
            fs::write(root.join(file), data)?;
            assert!(Document::read(&root, file).is_err());
        }
        Ok(())
    }
}
pub mod relocate;

#[cfg(test)]
mod parity;

#[test]
fn search_rejects_links_swapped_after_listing() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir()?;
    let base = tmp.path().canonicalize()?;
    let root = base.join("project");
    fs::create_dir_all(root.join("src"))?;
    fs::write(root.join("src/item"), "first")?;
    fs::write(base.join("item"), "outside")?;
    let file = entries(&root, Path::new("src"), 0)?.pop().unwrap().path;
    let mut bytes = vec![];
    assert_eq!(search_text(&root, &file, false, &mut bytes)?, "first");
    fs::rename(root.join("src"), root.join("old"))?;
    symlink(&base, root.join("src"))?;
    symlink(base.join("item"), root.join("alias"))?;
    for name in [
        &*file,
        Path::new("alias"),
        Path::new("../item"),
        &base.join("item"),
    ] {
        for recent in [true, false] {
            assert!(search_text(&root, name, recent, &mut bytes).is_err());
        }
    }
    Ok(())
}
