use std::{
    io::{Error, Result},
    path::{Component, Path},
};
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub branch: Option<String>,
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub changes: Vec<Change>,
    // A repository can contain names that cannot be represented in an
    // AppKit string. Keep their status and raw identity for revalidation,
    // but never turn a lossy display name into a pathspec.
    undisplayable: Vec<u8>,
    omitted: [usize; 4],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub original: Option<String>,
    pub index: u8,
    pub worktree: u8,
    pub untracked: bool,
    pub conflict: bool,
    pub submodule: bool,
}
impl Change {
    pub fn tree_mark(&self) -> Option<char> {
        if self.conflict {
            return Some('U');
        }
        if self.untracked {
            return Some('?');
        }
        if self.worktree == b'D' {
            return Some('D');
        }
        [self.index, self.worktree]
            .into_iter()
            .find(|m| b"ACDMRT".contains(m))
            .map(char::from)
    }
    pub fn staged(&self) -> bool {
        !self.untracked && !self.conflict && self.index != b'.'
    }
    pub fn unstaged(&self) -> bool {
        self.untracked || self.conflict || self.worktree != b'.'
    }
    pub fn paths(&self, staged: bool) -> Vec<&str> {
        let mut paths = vec![self.path.as_str()];
        if (staged || self.worktree == b'R')
            && let Some(old) = &self.original
        {
            paths.push(old)
        }
        paths
    }
}
fn invalid() -> Error {
    Error::other("无法解析 Git 状态，请刷新后重试")
}
pub(super) fn path(value: &str) -> Result<String> {
    if value.is_empty()
        || !Path::new(value)
            .components()
            .all(|c| matches!(c,Component::Normal(name) if !name.eq_ignore_ascii_case(".git")))
    {
        return Err(invalid());
    }
    Ok(value.into())
}
impl Status {
    pub fn paths_complete(&self) -> bool {
        self.undisplayable.is_empty()
    }
    pub fn is_clean(&self) -> bool {
        self.changes.is_empty() && self.paths_complete()
    }
    pub fn conflicts(&self) -> usize {
        self.omitted[3] + self.changes.iter().filter(|c| c.conflict).count()
    }
    /// Staged, modified, untracked, conflicts. A change can be both staged
    /// and modified. Each unmerged entry is counted as one conflict only.
    pub fn counts(&self) -> [usize; 4] {
        let mut totals = self.omitted;
        for c in &self.changes {
            Self::count(&mut totals, c.index, c.worktree, c.untracked, c.conflict);
        }
        totals
    }
    fn count(totals: &mut [usize; 4], index: u8, worktree: u8, untracked: bool, conflict: bool) {
        if conflict {
            totals[3] += 1;
        } else if untracked {
            totals[2] += 1;
        } else {
            totals[0] += usize::from(index != b'.');
            totals[1] += usize::from(worktree != b'.');
        }
    }
    pub(super) fn parse(data: &[u8]) -> Result<Self> {
        let mut records = data.strip_suffix(&[0]).unwrap_or(data).split(|b| *b == 0);
        let mut status = Self::default();
        if data.is_empty() {
            return Ok(status);
        }
        while let Some(record) = records.next() {
            if let Some(header) = record.strip_prefix(b"# ") {
                let header = std::str::from_utf8(header).map_err(|_| invalid())?;
                let (key, value) = header.split_once(' ').ok_or_else(invalid)?;
                match key {
                    "branch.head" if value != "(detached)" => status.branch = Some(value.into()),
                    "branch.oid" if value != "(initial)" => status.oid = Some(value.into()),
                    "branch.upstream" => status.upstream = Some(value.into()),
                    "branch.ab" => {
                        if value == "+? -?" {
                            continue;
                        }
                        let (ahead, behind) = value.split_once(" -").ok_or_else(invalid)?;
                        status.ahead = ahead.parse().map_err(|_| invalid())?;
                        status.behind = behind.parse().map_err(|_| invalid())?;
                    }
                    _ => {}
                }
                continue;
            }
            let kind = *record.first().ok_or_else(invalid)?;
            let n = match kind {
                b'1' => 8,
                b'2' => 9,
                b'u' => 10,
                b'?' => 1,
                b'!' => continue,
                _ => return Err(invalid()),
            };
            // Porcelain v2 has at most ten fields before the path. Keep
            // borrowed slices on the stack and leave spaces in names intact.
            let mut fields = [&[][..]; 11];
            for (i, value) in record.splitn(n + 1, |b| *b == b' ').enumerate() {
                fields[i] = value;
            }
            let name = fields[n];
            let xy = if kind == b'?' {
                b"??".as_slice()
            } else {
                fields[1]
            };
            if xy.len() != 2 || fields[0].len() != 1 || name.is_empty() {
                return Err(invalid());
            }
            let before = if kind == b'2' {
                Some(records.next().ok_or_else(invalid)?)
            } else {
                None
            };
            let (Ok(name), Ok(before)) = (
                std::str::from_utf8(name),
                before.map(std::str::from_utf8).transpose(),
            ) else {
                Self::count(
                    &mut status.omitted,
                    xy[0],
                    xy[1],
                    kind == b'?',
                    kind == b'u',
                );
                for field in std::iter::once(record).chain(before) {
                    status.undisplayable.extend_from_slice(field);
                    status.undisplayable.push(0);
                }
                continue;
            };
            let name = path(name)?;
            let original = before.map(path).transpose()?;
            status.changes.push(Change {
                path: name,
                original,
                index: xy[0],
                worktree: xy[1],
                untracked: kind == b'?',
                conflict: kind == b'u',
                // A removed or uninitialised checkout can have N... even when
                // one of the unmerged index entries is a gitlink.
                submodule: n > 1 && fields[2].starts_with(b"S")
                    || kind == b'u' && fields[3..6].contains(&b"160000".as_slice()),
            });
        }
        Ok(status)
    }
}
