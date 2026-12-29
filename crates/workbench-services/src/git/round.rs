//! A round pins the initial commit and overlays the original working versions
//! of dirty paths. It does not create refs, commits, stashes or index entries.
use super::file::ReadToken;
use super::*;
use crate::files::{MAX_TEXT, checked};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    time::SystemTime,
};
const MAX_PATHS: usize = 4096;
const PATH_BYTES: usize = 4 * 1024 * 1024;
const BUDGET: usize = 32 * 1024 * 1024;
pub struct Baseline {
    pub root: PathBuf,
    pub started: SystemTime,
    // A different checkout can occupy the same URL after a move. Never
    // compare the old working snapshots against that unrelated directory.
    directory: (u64, u64),
    head: Option<String>,
    dirty: BTreeMap<String, Version>,
}
#[derive(Clone)]
pub struct Entry {
    pub path: String,
    pub kind: char,
}
pub struct Detail {
    pub diff: String,
    pub truncated: bool,
    pub summary: Option<Summary>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Summary {
    Matches,
    Unavailable,
    Binary,
    NoHunks,
}
impl Summary {
    pub fn text(self, english: bool) -> &'static str {
        let (zh, en) = match self {
            Self::Matches => (
                "此文件现在与基线一致。",
                "This file now matches the baseline.",
            ),
            Self::Unavailable => (
                "文件已改变。受文件类型、大小或快照上限限制，无法显示文本差异。",
                "File changed. A text diff is unavailable for this file type, size or snapshot limit.",
            ),
            Self::Binary => ("二进制文件已改变。", "Binary file changed."),
            Self::NoHunks => (
                "文件内容或权限已变化，没有可显示的文本改动块。",
                "File content or permissions changed. There are no text hunks to show.",
            ),
        };
        if english { en } else { zh }
    }
}
#[derive(PartialEq)]
enum Fingerprint {
    Absent,
    Link(PathBuf),
    Other,
    File([u8; 32], bool),
}
struct Version {
    stamp: Fingerprint,
    bytes: Option<Vec<u8>>,
}
fn too_many() -> Error {
    Issue::RoundPaths.error()
}
fn invalid() -> Error {
    Issue::RoundEncoding.error()
}
fn changed() -> Error {
    Issue::RoundFile.error()
}

fn round_path(raw: &str) -> Result<String> {
    if raw
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == ".." || part.contains('\0'))
    {
        return Err(invalid());
    }
    super::status::path(raw).map_err(|_| invalid())
}
fn bounded(dir: &Path, args: &[&str], token: &ReadToken) -> Result<Vec<u8>> {
    let data = execute(dir, args, None, &[0], Some(token), PATH_BYTES)?;
    if data.len() > PATH_BYTES {
        return Err(too_many());
    }
    std::str::from_utf8(&data).map_err(|_| invalid())?;
    Ok(data)
}
fn status(dir: &Path, token: &ReadToken) -> Result<Vec<u8>> {
    bounded(
        dir,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--no-ahead-behind",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ],
        token,
    )
}
fn parse_status(bytes: &[u8]) -> Result<Status> {
    let mut s = Status::parse(bytes).map_err(|_| invalid())?;
    if !s.paths_complete() {
        return Err(invalid());
    }
    for entry in &mut s.changes {
        // Even --untracked-files=all emits "? repo/" for a nested checkout.
        // Drop exactly the porcelain directory marker here. Never loosen
        // validation for a user-supplied path or follow a trailing symlink.
        if entry.untracked && entry.path.ends_with('/') {
            entry.path.pop();
        }
    }
    Ok(s)
}
fn directory_id(path: &Path) -> Result<(u64, u64)> {
    let m = path.symlink_metadata()?;
    if !m.is_dir() {
        return Err(Issue::RepositoryMoved.error());
    }
    Ok((m.dev(), m.ino()))
}
fn top(dir: &Path, token: &ReadToken) -> Result<PathBuf> {
    let bytes = read_git(dir, &["rev-parse", "--show-toplevel"], Some(token)).map_err(|e| {
        if e.to_string().contains("not a git repository") {
            Issue::RoundRepository.error()
        } else {
            e
        }
    })?;
    let p = value(bytes).map_err(|_| invalid())?;
    if p.is_empty() {
        return Err(Issue::RoundRepository.error());
    }
    Ok(PathBuf::from(p))
}
impl Version {
    fn simple(stamp: Fingerprint) -> Self {
        Self { stamp, bytes: None }
    }
    fn exists(&self) -> bool {
        self.stamp != Fingerprint::Absent
    }
    fn read(root: &Path, name: &str, budget: usize, token: &ReadToken) -> Result<Self> {
        token.check()?;
        let relative = Path::new(name);
        let missing = || Self::simple(Fingerprint::Absent);
        if checked(root, relative.parent().ok_or_else(invalid)?).is_err() {
            return Ok(missing());
        }
        let path = root.join(relative);
        let meta = match path.symlink_metadata() {
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(missing());
            }
            other => other?,
        };
        if meta.is_dir() {
            return Ok(missing());
        }
        if meta.is_symlink() {
            return Ok(Self::simple(Fingerprint::Link(fs::read_link(path)?)));
        }
        if !meta.is_file() {
            return Ok(Self::simple(Fingerprint::Other));
        }
        let mut f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
            .open(&path)
            .map_err(|_| changed())?;
        let same = |m: fs::Metadata| {
            m.is_file()
                && m.dev() == meta.dev()
                && m.ino() == meta.ino()
                && m.len() == meta.len()
                && m.ctime() == meta.ctime()
                && m.ctime_nsec() == meta.ctime_nsec()
                && m.mode() == meta.mode()
        };
        if !same(f.metadata()?) {
            return Err(changed());
        }
        let mut hash = Sha256::new();
        let mut bytes = (meta.len() <= budget as u64).then(Vec::new);
        let mut buffer = [0u8; 65536];
        let mut total = 0;
        loop {
            token.check()?;
            let n = f.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > meta.len() {
                return Err(changed());
            }
            hash.update(&buffer[..n]);
            if let Some(data) = &mut bytes {
                data.extend_from_slice(&buffer[..n])
            }
        }
        if total != meta.len()
            || !same(f.metadata()?)
            || !same(path.symlink_metadata().map_err(|_| changed())?)
        {
            return Err(changed());
        }
        Ok(Self {
            stamp: Fingerprint::File(hash.finalize().into(), meta.mode() & 0o111 != 0),
            bytes,
        })
    }
}
impl Baseline {
    pub fn capture(workspace: &Path, folder: &Path) -> Result<Self> {
        Self::capture_with(workspace, folder, &ReadToken::default())
    }
    pub fn capture_with(workspace: &Path, folder: &Path, token: &ReadToken) -> Result<Self> {
        token.check()?;
        let dir = checked(workspace, folder).map_err(|e| {
            if e.kind() == std::io::ErrorKind::Other {
                Issue::RoundRepository.error()
            } else {
                e
            }
        })?;
        let root = top(&dir, token)?.canonicalize()?;
        if !root.starts_with(workspace) || !dir.starts_with(&root) {
            return Err(Issue::RoundRepository.error());
        }
        let directory = directory_id(&root)?;
        let before = status(&root, token)?;
        let parsed = parse_status(&before)?;
        let mut dirty = BTreeMap::new();
        let mut budget = BUDGET;
        let mut paths = std::collections::BTreeSet::new();
        for change in parsed.changes {
            token.check()?;
            for path in std::iter::once(change.path).chain(change.original) {
                paths.insert(round_path(&path)?);
                if paths.len() > MAX_PATHS {
                    return Err(too_many());
                }
            }
        }
        for path in paths {
            let version = Version::read(&root, &path, budget.min(MAX_TEXT), token)?;
            budget -= version.bytes.as_ref().map_or(0, Vec::len);
            dirty.insert(path, version);
        }
        if before != status(&root, token)? || directory_id(&root)? != directory {
            return Err(Issue::RoundCapture.error());
        }
        Ok(Self {
            root,
            started: SystemTime::now(),
            directory,
            dirty,
            head: parsed.oid,
        })
    }
    fn verify_root(&self, token: &ReadToken) -> Result<()> {
        token.check()?;
        if self.root.canonicalize()? != self.root
            || directory_id(&self.root)? != self.directory
            || top(&self.root, token)? != self.root
        {
            return Err(Issue::RepositoryMoved.error());
        }
        Ok(())
    }
    pub fn changes(&self) -> Result<Vec<Entry>> {
        self.changes_with(&ReadToken::default())
    }
    pub fn changes_with(&self, token: &ReadToken) -> Result<Vec<Entry>> {
        self.verify_root(token)?;
        let current = parse_status(&status(&self.root, token)?)?;
        let data = match &self.head {
            Some(head) => bounded(
                &self.root,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--name-status",
                    "-z",
                    "--no-renames",
                    "--ignore-submodules=all",
                    head,
                    "--",
                ],
                token,
            )?,
            None => bounded(&self.root, &["ls-files", "--cached", "-z"], token)?,
        };
        let text = String::from_utf8(data).map_err(|_| invalid())?;
        let mut fields = text.split_terminator('\0');
        let mut paths = BTreeMap::new();
        while let Some(field) = fields.next() {
            let (name, kind) = if self.head.is_some() {
                (
                    fields.next().ok_or_else(stale)?,
                    match field {
                        "A" => 'A',
                        "D" => 'D',
                        _ => 'M',
                    },
                )
            } else {
                (field, 'A')
            };
            token.check()?;
            paths.insert(round_path(name)?, kind);
            if paths.len() > MAX_PATHS {
                return Err(too_many());
            }
        }
        for c in current.changes.into_iter().filter(|c| c.untracked) {
            paths.entry(round_path(&c.path)?).or_insert('A');
            if paths.len() > MAX_PATHS {
                return Err(too_many());
            }
        }
        for path in self.dirty.keys() {
            paths.entry(path.clone()).or_insert('M');
        }
        if paths.len() > MAX_PATHS {
            return Err(too_many());
        }
        let mut result = vec![];
        for (path, mut kind) in paths {
            token.check()?;
            if let Some(before) = self.dirty.get(&path) {
                let after = Version::read(&self.root, &path, 0, token)?;
                if before.stamp == after.stamp {
                    continue;
                }
                kind = if !before.exists() {
                    'A'
                } else if after.exists() {
                    'M'
                } else {
                    'D'
                };
            } else if kind == 'D'
                && let Some(head) = &self.head
                && checked(&self.root, Path::new(&path)).is_ok_and(|p| p.is_file())
            {
                if read_git(
                    &self.root,
                    &["hash-object", "--no-filters", "--", &path],
                    Some(token),
                )? == read_git(
                    &self.root,
                    &["rev-parse", "--verify", &format!("{head}:{path}")],
                    Some(token),
                )? {
                    continue;
                }
                kind = 'M'
            }
            result.push(Entry { path, kind })
        }
        result.sort_by_cached_key(|v| crate::collation::Name::new(&v.path));
        token.check()?;
        Ok(result)
    }
    pub fn detail(&self, item: &Entry) -> Result<Detail> {
        self.detail_with(item, &ReadToken::default())
    }
    pub fn detail_with(&self, item: &Entry, token: &ReadToken) -> Result<Detail> {
        self.verify_root(token)?;
        let path = round_path(&item.path)?;
        let summary = |s| {
            Ok(Detail {
                diff: String::new(),
                truncated: false,
                summary: Some(s),
            })
        };
        let mut base = Version::simple(Fingerprint::Absent);
        if let Some(head) = &self.head
            && !self.dirty.contains_key(&path)
            && item.kind != 'A'
        {
            let data = execute(
                &self.root,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-color",
                    "--no-renames",
                    head,
                    "--",
                    &path,
                ],
                None,
                &[0],
                Some(token),
                PREVIEW,
            )?;
            let file::FileDiff {
                text: diff,
                truncated,
            } = file::FileDiff::from_bytes(&data);
            if item.kind != 'M'
                || !diff
                    .lines()
                    .nth(1)
                    .is_some_and(|s| s.starts_with("deleted file mode"))
            {
                if diff.is_empty() {
                    return summary(Summary::Matches);
                }
                return Ok(Detail {
                    diff,
                    truncated,
                    summary: None,
                });
            }
            let spec = format!("{head}:{path}");
            let data = execute(
                &self.root,
                &["cat-file", "blob", &spec],
                None,
                &[0],
                Some(token),
                MAX_TEXT,
            )?;
            base = if data.len() <= MAX_TEXT {
                Version {
                    stamp: Fingerprint::File(Sha256::digest(&data).into(), false),
                    bytes: Some(data),
                }
            } else {
                Version::simple(Fingerprint::Other)
            };
        }
        let before = self.dirty.get(&path).unwrap_or(&base);
        let after = Version::read(&self.root, &path, MAX_TEXT, token)?;
        if before.stamp == after.stamp {
            return summary(Summary::Matches);
        }
        let dir = tempfile::tempdir()?;
        let mut files = ["/dev/null"; 2];
        let mut labels = ["/dev/null".to_owned(), "/dev/null".to_owned()];
        for (i, (name, v)) in [("a", before), ("b", &after)].into_iter().enumerate() {
            if v.exists() {
                let Some(data) = &v.bytes else {
                    return summary(Summary::Unavailable);
                };
                fs::write(dir.path().join(name), data)?;
                files[i] = name;
                labels[i] = format!("{name}/{path}");
            }
        }
        let data = execute(
            dir.path(),
            &[
                "diff",
                "--no-index",
                "--no-color",
                "--no-textconv",
                "--no-ext-diff",
                "--",
                files[0],
                files[1],
            ],
            None,
            &[0, 1],
            Some(token),
            PREVIEW,
        )?;
        let file::FileDiff { text, truncated } = file::FileDiff::from_bytes(&data);
        let Some(pos) = text.find("\n@@ ") else {
            return summary(if text.contains("Binary files") {
                Summary::Binary
            } else {
                Summary::NoHunks
            });
        };
        let mut diff = format!("--- {:?}\n+++ {:?}{}", labels[0], labels[1], &text[pos..]);
        let truncated = truncated || diff.len() > PREVIEW;
        diff.truncate(diff.floor_char_boundary(PREVIEW));
        Ok(Detail {
            diff,
            truncated,
            summary: None,
        })
    }
}
