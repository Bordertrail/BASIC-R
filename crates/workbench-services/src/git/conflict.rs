use super::*;
use crate::files::Document;
use sha2::{Digest, Sha256};
use std::{
    fs,
    ops::Range,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub text: Option<String>,
    pub truncated: bool,
}
#[derive(Debug, PartialEq, Eq)]
enum Working {
    Missing,
    File(u64, u64, u32, [u8; 32]),
    Link(PathBuf),
    Submodule(u64, u64, Option<Box<Checkout>>),
}
#[derive(Debug, PartialEq, Eq)]
struct Checkout {
    status: Status,
    index: [u8; 32],
    stamps: Vec<branches::Stamp>,
}
fn checkout(path: &Path) -> Result<Option<Box<Checkout>>> {
    // An uninitialised submodule may be just an empty directory. Don't
    // accidentally discover the superproject by searching its parents.
    match path.join(".git").symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(m) if !m.is_file() && !m.is_dir() => return Err(stale()),
        Ok(_) => {}
    }
    let repo = Repository::open(path)?
        .filter(|repo| repo.root == path)
        .ok_or_else(stale)?;
    Ok(Some(Box::new(Checkout {
        stamps: repo.stamps(&repo.status)?,
        status: repo.status,
        index: repo.index,
    })))
}
fn working(root: &Path, path: &str, submodule: bool) -> Result<Working> {
    let file = root.join(path);
    let mut parent = file.parent().ok_or_else(stale)?;
    // A superproject can contain a gitlink below a directory that has
    // never been checked out. Verify the nearest existing ancestor; do
    // not walk past a dangling symlink.
    if submodule {
        while !parent.try_exists()? {
            if parent.is_symlink() {
                return Err(stale());
            }
            parent = parent.parent().ok_or_else(stale)?;
        }
    }
    if parent.canonicalize()? != parent {
        return Err(stale());
    }
    let m = match file.symlink_metadata() {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Working::Missing),
        Err(e) => return Err(e),
    };
    if m.is_symlink() {
        return Ok(Working::Link(fs::read_link(file)?));
    }
    if submodule && m.is_dir() {
        return Ok(Working::Submodule(m.dev(), m.ino(), checkout(&file)?));
    }
    if !m.is_file() {
        return Err(Issue::ConflictNotEditable.error());
    }
    let mut f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(file)?;
    let m = f.metadata()?;
    if !m.is_file() {
        return Err(stale());
    }
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    // Hash the whole file, including the portion outside the editable preview.
    let mut remaining = m.len();
    while remaining > 0 {
        let n = remaining.min(buffer.len() as u64) as usize;
        f.read_exact(&mut buffer[..n])?;
        digest.update(&buffer[..n]);
        remaining -= n as u64;
    }
    let current = f.metadata()?;
    if (m.len(), m.ctime(), m.ctime_nsec())
        != (current.len(), current.ctime(), current.ctime_nsec())
    {
        return Err(stale());
    }
    Ok(Working::File(
        m.dev(),
        m.ino(),
        m.mode(),
        digest.finalize().into(),
    ))
}
#[derive(Debug)]
pub struct Conflict {
    pub path: String,
    pub document: Option<Document>,
    pub versions: [Option<Version>; 3],
    pub size: usize,
    root: PathBuf,
    branch: Option<String>,
    head: Option<String>,
    index: Vec<u8>,
    working: Working,
    submodule: bool,
    operation: branches::Stamp,
}
impl Conflict {
    pub fn is_submodule(&self) -> bool {
        self.submodule
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Ours,
    Theirs,
    Both,
}
pub enum Resolution {
    Edit(String),
    Ours,
    Theirs,
    Delete,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Block {
    pub range: Range<usize>,
    ours: Range<usize>,
    theirs: Range<usize>,
}
impl Block {
    pub fn replacement(&self, text: &str, choice: Choice) -> String {
        match choice {
            Choice::Ours => text[self.ours.clone()].into(),
            Choice::Theirs => text[self.theirs.clone()].into(),
            Choice::Both => format!("{}{}", &text[self.ours.clone()], &text[self.theirs.clone()]),
        }
    }
}
pub fn blocks(text: &str, size: usize) -> (Vec<Block>, bool) {
    let mut blocks = vec![];
    let mut remaining = false;
    let (mut at, mut start, mut base, mut divider) = (0, None, None, None);
    // NSString enumerates lines including CR, CRLF, NEL and the Unicode
    // line/paragraph separators. Retain the exact original byte ranges.
    let breaks = ['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'];
    let mut lines = text.split_inclusive(breaks).peekable();
    while let Some(raw) = lines.next() {
        let mut end = at + raw.len();
        if raw.ends_with('\r') && lines.next_if_eq(&"\n").is_some() {
            end += 1;
        }
        let line = raw.trim_end_matches(breaks).as_bytes();
        if let Some(&c @ (b'<' | b'|' | b'=' | b'>')) = line.first()
            && line.iter().take_while(|b| **b == c).count() == size
            && matches!(line.get(size), None | Some(b' ' | b'\t'))
        {
            remaining |= c != b'=';
            match c {
                b'<' => {
                    start = Some((at, end));
                    base = None;
                    divider = None;
                }
                b'|' if start.is_some() && divider.is_none() => base = Some(at),
                b'=' if start.is_some() && divider.is_none() => divider = Some((at, end)),
                b'>' => {
                    if let (Some((from, ours)), Some((until, theirs))) = (start.take(), divider) {
                        blocks.push(Block {
                            range: from..end,
                            ours: ours..base.unwrap_or(until),
                            theirs: theirs..at,
                        })
                    }
                }
                _ => {}
            }
        }
        at = end;
    }
    (blocks, remaining)
}
#[derive(Clone, Copy)]
struct Entry<'a> {
    mode: &'a str,
    id: &'a str,
}
fn entries<'a>(path: &str, index: &'a [u8]) -> Result<[Option<Entry<'a>>; 3]> {
    if index.is_empty() || index.last() != Some(&0) {
        return Err(stale());
    }
    let mut result = [None; 3];
    for entry in index[..index.len() - 1].split(|b| *b == 0) {
        let (info, file) = std::str::from_utf8(entry)
            .map_err(Error::other)?
            .split_once('\t')
            .ok_or_else(stale)?;
        let mut parts = info.split(' ');
        let mode = parts
            .next()
            .filter(|m| matches!(*m, "100644" | "100755" | "120000" | "160000"))
            .ok_or_else(stale)?;
        let id = parts
            .next()
            .filter(|s| refs::valid_oid(s))
            .ok_or_else(stale)?;
        let stage = match parts.next() {
            Some("1") => 0,
            Some("2") => 1,
            Some("3") => 2,
            _ => return Err(stale()),
        };
        if file != path || parts.next().is_some() || result[stage].is_some() {
            return Err(stale());
        }
        result[stage] = Some(Entry { mode, id });
    }
    Ok(result)
}
impl Repository {
    fn unmerged(&self, path: &str, token: Option<&file::ReadToken>) -> Result<Vec<u8>> {
        read_git(
            &self.root,
            &["ls-files", "--unmerged", "-z", "--", path],
            token,
        )
    }
    fn marker_size(&self, path: &str) -> Result<usize> {
        let bytes = git(
            &self.root,
            &["check-attr", "-z", "conflict-marker-size", "--", path],
        )?;
        Ok(bytes
            .split(|b| *b == 0)
            .nth(2)
            .and_then(|v| std::str::from_utf8(v).ok()?.parse().ok())
            .filter(|n| *n > 0)
            .unwrap_or(7))
    }
    pub(super) fn preview_versions(
        &self,
        path: &str,
        token: Option<&file::ReadToken>,
    ) -> Result<[Option<Version>; 2]> {
        let [_, ours, theirs] =
            self.index_versions(&entries(path, &self.unmerged(path, token)?)?, true, token)?;
        Ok([ours, theirs])
    }
    fn index_versions(
        &self,
        entries: &[Option<Entry<'_>>; 3],
        pair: bool,
        token: Option<&file::ReadToken>,
    ) -> Result<[Option<Version>; 3]> {
        let mut versions = [None, None, None];
        for (stage, entry) in entries.iter().enumerate() {
            let Some(Entry { mode, id }) = *entry else {
                continue;
            };
            if pair && stage == 0 {
                continue;
            }
            if mode == "160000" {
                // The target commit belongs to the child object database.
                // Render the same line as a Git submodule patch even when
                // the checkout or the commit is not locally available.
                versions[stage] = Some(Version {
                    text: Some(format!("Subproject commit {id}\n")),
                    truncated: false,
                });
                continue;
            }
            // The workbench tests the entire blob for NUL; the resolution
            // editor follows Git's 8000-byte heuristic. Retain only a prefix.
            let ((bytes, binary), _) = execute_with(
                &self.root,
                &["cat-file", "blob", id],
                None,
                &[0],
                token,
                move |mut pipe| {
                    let mut bytes = Vec::new();
                    let mut buf = [0; 32 * 1024];
                    let mut binary = false;
                    loop {
                        let n = pipe.read(&mut buf)?;
                        if n == 0 {
                            break;
                        }
                        binary |= pair && buf[..n].contains(&0);
                        let keep = n.min(PREVIEW + 1 - bytes.len());
                        bytes.extend_from_slice(&buf[..keep]);
                    }
                    binary |= bytes.iter().take(8000).any(|b| *b == 0);
                    Ok((bytes, binary))
                },
                |out| &out.0,
            )?;
            let display = (!binary).then(|| file::FileDiff::from_bytes(&bytes));
            versions[stage] = Some(Version {
                truncated: display
                    .as_ref()
                    .map_or(bytes.len() > PREVIEW, |v| v.truncated),
                text: display.map(|v| v.text),
            });
        }
        Ok(versions)
    }
    pub fn conflict(&self, path: &str) -> Result<Conflict> {
        let now = self.ensure_current()?;
        if !now
            .status
            .changes
            .iter()
            .any(|v| v.path == path && v.conflict)
        {
            return Err(Issue::ConflictChanged.error());
        }
        let index = self.unmerged(path, None)?;
        let stages = entries(path, &index)?;
        let submodule = stages.iter().flatten().any(|v| v.mode == "160000");
        let versions = self.index_versions(&stages, false, None)?;
        let working = working(&self.root, path, submodule)?;
        let document = if submodule {
            None
        } else {
            Document::read(&self.root, Path::new(path)).ok()
        };
        Ok(Conflict {
            path: path.into(),
            document,
            versions,
            size: self.marker_size(path)?,
            root: self.root.clone(),
            branch: self.status.branch.clone(),
            head: self.status.oid.clone(),
            index,
            working,
            submodule,
            operation: now.in_progress.as_ref().map(|op| op.marker),
        })
    }
    pub fn resolve(&self, c: &Conflict, resolution: Resolution) -> Result<()> {
        let now = self.ensure_current()?;
        let path = &c.path;
        if self.root != c.root
            || now.status.branch != c.branch
            || now.status.oid != c.head
            || now.in_progress.as_ref().map(|op| op.marker) != c.operation
            || !now
                .status
                .changes
                .iter()
                .any(|v| v.conflict && v.path == *path)
            || self.marker_size(path)? != c.size
            || working(&self.root, path, c.submodule)? != c.working
            || self.unmerged(path, None)? != c.index
        {
            return Err(Issue::ConflictChanged.error());
        }
        if c.submodule {
            // Never checkout, add or rm a child worktree. Staging its current
            // HEAD could silently discard the user's selection. Write just
            // the reviewed entry, with a literal NUL-terminated path.
            let [_, ours, theirs] = entries(path, &c.index)?;
            let record = match resolution {
                Resolution::Ours | Resolution::Theirs => {
                    let side = if matches!(resolution, Resolution::Ours) {
                        ours
                    } else {
                        theirs
                    }
                    .ok_or_else(|| Issue::ConflictAbsent.error())?;
                    format!("{} {}\t{path}\0", side.mode, side.id)
                }
                Resolution::Delete if ours.is_none() || theirs.is_none() => {
                    let len = ours.or(theirs).ok_or_else(stale)?.id.len();
                    format!("0 {}\t{path}\0", "0".repeat(len))
                }
                Resolution::Edit(_) => return Err(Issue::ConflictNotEditable.error()),
                _ => return Err(Issue::ConflictAbsent.error()),
            };
            run(
                &self.root,
                &["update-index", "-z", "--index-info"],
                Some(record.as_bytes()),
                &[0],
            )?;
            return Ok(());
        }
        match resolution {
            Resolution::Edit(text) => {
                let doc = c
                    .document
                    .as_ref()
                    .ok_or_else(|| Issue::ConflictNotEditable.error())?;
                if blocks(&text, c.size).1 {
                    return Err(Issue::ConflictMarkers.error());
                }
                if doc.text != text {
                    doc.save(&self.root, &text)?;
                }
            }
            Resolution::Delete if c.versions[1].is_none() || c.versions[2].is_none() => {
                git(&self.root, &["rm", "--", path])?;
                return Ok(());
            }
            Resolution::Ours if c.versions[1].is_some() => {
                git(&self.root, &["checkout", "--ours", "--", path])?;
            }
            Resolution::Theirs if c.versions[2].is_some() => {
                git(&self.root, &["checkout", "--theirs", "--", path])?;
            }
            _ => return Err(Issue::ConflictAbsent.error()),
        }
        if self.unmerged(path, None)? != c.index {
            return Err(Issue::ConflictChanged.error());
        }
        git(&self.root, &["add", "-A", "--", path])?;
        Ok(())
    }
}
