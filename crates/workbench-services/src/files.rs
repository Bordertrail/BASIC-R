//! Read only visible directories, preserving opaque macOS file names.
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::{self, Error, ErrorKind, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

pub mod operations;
pub mod recovery;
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

/// Immutable disk snapshot shared by the editor, watcher and preview bridge.
/// A large allocation in macOS malloc's free list can stay resident even
/// after the last window releases it. Anonymous pages go back on last drop.
/// Never map the actual file: an external truncate must not affect a snapshot.
#[derive(Debug)]
pub struct FileBytes(Storage);

#[derive(Debug)]
enum Storage {
    Heap(Vec<u8>),
    Pages(memmap2::Mmap),
}

impl From<Vec<u8>> for FileBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Storage::Heap(bytes))
    }
}

impl FileBytes {
    pub fn as_slice(&self) -> &[u8] {
        match &self.0 {
            Storage::Heap(bytes) => bytes,
            Storage::Pages(bytes) => bytes,
        }
    }
}

impl std::ops::Deref for FileBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl PartialEq for FileBytes {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[derive(Debug, Clone)]
pub struct Document {
    pub path: PathBuf,
    pub bytes: Arc<FileBytes>,
    identity: (u64, u64),
    pub text: String,
    // Used for a constant-time dirty check before comparing actual bytes.
    pub utf16_len: usize,
    pub bom: bool,
    pub crlf: bool,
    // Only the file viewer may open binary data. Editor, search, Git and
    // refactoring callers keep using the strict text-only read path.
    pub viewer: Option<Arc<crate::preview::Viewer>>,
}

/// Identity and immutable on-disk contents, without a second String, preview
/// or syntax tree. A watcher is a hint, never authorization to overwrite.
pub struct Baseline {
    path: PathBuf,
    identity: (u64, u64),
    bytes: Arc<FileBytes>,
}

impl Baseline {
    pub fn is_current(&self, doc: &Document) -> bool {
        self.path == doc.path
            && self.identity == doc.identity
            && Arc::ptr_eq(&self.bytes, &doc.bytes)
    }

    /// Recheck after the new watch is armed. The common unchanged case
    /// needs only one bounded scratch buffer, even for a 32 MiB preview.
    pub fn recheck(&self, root: &Path) -> io::Result<Option<Document>> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW_ANY)
            .open(checked(root, &self.path)?)?;
        let meta = file.metadata()?;
        if meta.is_file()
            && (meta.dev(), meta.ino()) == self.identity
            && meta.len() == self.bytes.len() as u64
        {
            let mut buf = [0u8; 64 * 1024];
            for chunk in self.bytes.chunks(buf.len()) {
                let next = &mut buf[..chunk.len()];
                if file.read_exact(next).is_err() || next != chunk {
                    return Document::open_for_view(root, &self.path).map(Some);
                }
            }
            if file.read(&mut buf[..1])? == 0 {
                return Ok(None);
            }
        }
        Document::open_for_view(root, &self.path).map(Some)
    }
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

fn too_large(limit: usize) -> Error {
    Error::other(if limit == MAX_TEXT {
        "编辑器仅支持不超过 2 MiB 的文件"
    } else {
        "预览仅支持不超过 32 MiB 的文件"
    })
}

fn open_bounded(path: PathBuf, limit: usize) -> io::Result<(fs::File, fs::Metadata)> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW_ANY)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(Error::other("仅支持普通文件"));
    }
    if metadata.len() > limit as u64 {
        return Err(too_large(limit));
    }
    Ok((file, metadata))
}

fn read_into(
    file: fs::File,
    metadata: &fs::Metadata,
    bytes: &mut Vec<u8>,
    limit: usize,
) -> io::Result<()> {
    bytes.clear();
    bytes.reserve(metadata.len() as usize + 1);
    file.take(limit as u64 + 1).read_to_end(bytes)?;
    if bytes.len() > limit {
        return Err(too_large(limit));
    }
    Ok(())
}

fn read_regular(path: PathBuf, bytes: &mut Vec<u8>) -> io::Result<fs::Metadata> {
    let (file, metadata) = open_bounded(path, MAX_TEXT)?;
    read_into(file, &metadata, bytes, MAX_TEXT)?;
    Ok(metadata)
}

fn read_snapshot(
    mut file: fs::File,
    metadata: &fs::Metadata,
    limit: usize,
) -> io::Result<FileBytes> {
    if metadata.len() > MAX_TEXT as u64 {
        let mut pages = memmap2::MmapMut::map_anon(metadata.len() as usize)?;
        file.read_exact(&mut pages)?;
        if file.read(&mut [0])? != 0 {
            return Err(Error::other("文件在读取期间发生变化，请重新加载"));
        }
        return Ok(FileBytes(Storage::Pages(pages.make_read_only()?)));
    }
    let mut bytes = Vec::new();
    read_into(file, metadata, &mut bytes, limit)?;
    Ok(bytes.into())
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
    pub fn baseline(&self) -> Baseline {
        Baseline {
            path: self.path.clone(),
            identity: self.identity,
            bytes: self.bytes.clone(),
        }
    }
    pub fn identity(&self) -> (u64, u64) {
        self.identity
    }
    pub fn read(root: &Path, relative: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        let metadata = read_regular(checked(root, relative)?, &mut bytes)?;
        Self::from_text(relative, metadata, bytes.into())
    }

    pub fn open_for_view(root: &Path, relative: &Path) -> io::Result<Self> {
        use crate::preview::{Format, Viewer};
        let Some(kind @ (Format::Image | Format::Excel | Format::Csv)) = Format::detect(relative)
        else {
            return Self::read(root, relative);
        };
        const MAX_PREVIEW: usize = 32 * 1024 * 1024;
        let (file, metadata) = open_bounded(checked(root, relative)?, MAX_PREVIEW)?;
        let bytes = read_snapshot(file, &metadata, MAX_PREVIEW)?;
        if kind == Format::Csv && bytes.len() <= MAX_TEXT && decode_text(&bytes).is_ok() {
            return Self::from_text(relative, metadata, bytes);
        }
        let bytes = Arc::new(bytes);
        let viewer = Viewer::from_shared(kind, bytes.clone())?;
        Ok(Self {
            path: relative.to_owned(),
            identity: (metadata.dev(), metadata.ino()),
            bytes,
            text: String::new(),
            utf16_len: 0,
            bom: false,
            crlf: false,
            viewer: Some(Arc::new(viewer)),
        })
    }

    fn from_text(relative: &Path, metadata: fs::Metadata, bytes: FileBytes) -> io::Result<Self> {
        Self::from_snapshot(relative, (metadata.dev(), metadata.ino()), bytes)
    }

    fn from_snapshot(relative: &Path, identity: (u64, u64), bytes: FileBytes) -> io::Result<Self> {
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
            bytes: Arc::new(bytes),
            identity,
            utf16_len: if text.is_ascii() {
                text.len()
            } else {
                text.encode_utf16().count()
            },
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
    let mut items = unsorted_entries(root, relative, depth, || false)?;
    // Stack pops the alphabetically first directory first.
    objc2::rc::autoreleasepool(|_| {
        items.sort_by_cached_key(|item| {
            std::cmp::Reverse((!item.folder, crate::collation::Name::leaf(&item.path)))
        })
    });
    Ok(items)
}
pub(crate) fn unsorted_entries(
    root: &Path,
    relative: &Path,
    depth: usize,
    cancel: impl Fn() -> bool,
) -> io::Result<Vec<Row>> {
    let mut items = Vec::new();
    for entry in fs::read_dir(checked(root, relative)?)? {
        if cancel() {
            return Err(ErrorKind::Interrupted.into());
        }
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
    let crate::git::file::FileDiff { text, truncated } =
        crate::git::file::FileDiff::from_bytes(&bytes);
    Ok(ReviewDiff {
        text,
        changed,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn preview_pages_are_private_even_after_truncate_replace_and_unlink() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let path = Path::new("快照.csv");
        let file = root.join(path);
        let bytes = vec![b'x'; MAX_TEXT + 123];
        fs::write(&file, &bytes)?;
        let doc = Document::open_for_view(&root, path)?;
        assert!(matches!(doc.bytes.0, Storage::Pages(_)));
        let snapshot = doc.bytes.clone();
        let weak = Arc::downgrade(&snapshot);
        let baseline = doc.baseline();
        drop(doc);
        fs::write(
            &file, b"a,b
",
        )?;
        assert_eq!(snapshot.as_slice(), bytes);
        let text = baseline.recheck(&root)?.unwrap();
        assert_eq!(
            text.text,
            "a,b
"
        );
        assert!(text.viewer.is_none() && matches!(text.bytes.0, Storage::Heap(_)));
        fs::write(
            root.join("next"),
            b"c,d
",
        )?;
        fs::rename(root.join("next"), &file)?;
        fs::remove_file(&file)?;
        assert_eq!(snapshot.as_slice(), bytes);
        drop(snapshot);
        drop(baseline);
        assert!(weak.upgrade().is_none());
        Ok(())
    }

    #[test]
    fn preview_rejects_a_length_change_between_open_and_read() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().canonicalize()?.join("data");
        for updated in [0, MAX_TEXT + 2] {
            fs::File::create(&file)?.set_len((MAX_TEXT + 1) as u64)?;
            let (input, meta) = open_bounded(file.clone(), MAX_TEXT + 2)?;
            OpenOptions::new()
                .write(true)
                .open(&file)?
                .set_len(updated as u64)?;
            assert!(read_snapshot(input, &meta, MAX_TEXT + 2).is_err());
        }
        Ok(())
    }

    #[test]
    fn recheck_streams_unchanged_baselines_and_detects_replacement() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let path = Path::new("同名.csv");
        let file = root.join(path);
        let mut bytes = vec![b'x'; MAX_TEXT + 1];
        fs::write(&file, &bytes)?;
        let doc = Document::open_for_view(&root, path)?;
        let baseline = doc.baseline();
        assert!(doc.viewer.is_some() && baseline.is_current(&doc));
        assert!(baseline.recheck(&root)?.is_none());
        *bytes.last_mut().unwrap() = b'y';
        fs::write(&file, &bytes)?;
        let changed = baseline.recheck(&root)?.unwrap();
        assert!(!baseline.is_current(&changed));
        assert_eq!(changed.bytes.as_slice(), bytes);
        fs::write(root.join("swap"), &bytes)?;
        fs::rename(root.join("swap"), &file)?;
        let replaced = changed.baseline().recheck(&root)?.unwrap();
        assert_ne!(replaced.identity(), changed.identity());
        fs::remove_file(&file)?;
        assert!(baseline.recheck(&root).is_err());
        fs::write(root.join("other"), &bytes)?;
        symlink("other", &file)?;
        assert!(baseline.recheck(&root).is_err());
        Ok(())
    }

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
        assert_eq!(doc.bytes.as_slice(), contents.as_bytes());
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
