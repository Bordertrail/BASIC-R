use super::*;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    header_end: usize,
    body: Range<usize>,
}
impl Preview {
    pub fn hunks(&self) -> Vec<Hunk> {
        if self.truncated
            || self.change.untracked
            || self.change.conflict
            || self.change.submodule
            || self.change.original.is_some()
            || self.raw != self.text.as_bytes()
        {
            return vec![];
        }
        let mut starts = vec![];
        let mut offset = 0;
        let mut files = 0;
        for line in self.text.split_inclusive('\n') {
            if line.starts_with("diff --git ") {
                files += 1
            }
            if [
                "new file mode",
                "deleted file mode",
                "rename ",
                "copy ",
                "old mode",
                "new mode",
            ]
            .iter()
            .any(|tag| line.starts_with(tag))
            {
                return vec![];
            }
            if line.starts_with("@@ ") {
                starts.push(offset)
            }
            offset += line.len();
        }
        if files != 1 || starts.is_empty() {
            return vec![];
        }
        starts.push(offset);
        starts
            .windows(2)
            .map(|pair| Hunk {
                header_end: starts[0],
                body: pair[0]..pair[1],
            })
            .collect()
    }
    pub fn excerpt(&self, index: Option<usize>) -> &str {
        if let Some(i) = index
            && let Some(hunk) = self.hunks().get(i)
        {
            &self.text[hunk.body.clone()]
        } else {
            &self.text
        }
    }
    pub(super) fn patch(&self, index: usize) -> Result<Vec<u8>> {
        let hunks = self.hunks();
        let hunk = hunks.get(index).ok_or_else(stale)?;
        Ok(self.patch_bytes(hunk))
    }
    pub(super) fn matching_patch(&self, patch: &[u8]) -> Option<usize> {
        self.hunks()
            .iter()
            .position(|hunk| self.patch_bytes(hunk) == patch)
    }
    fn patch_bytes(&self, hunk: &Hunk) -> Vec<u8> {
        let mut out = self.raw[..hunk.header_end].to_vec();
        out.extend(&self.raw[hunk.body.clone()]);
        if !out.ends_with(b"\n") {
            out.push(b'\n')
        }
        out
    }
}
impl Repository {
    pub fn stage_hunk(&self, preview: &Preview, index: usize) -> Result<()> {
        let fresh = self.ensure_current()?;
        if fresh.preview(&preview.change, preview.staged)? != *preview {
            return Err(stale());
        }
        let patch = preview.patch(index)?;
        let mut args = vec!["apply", "--cached", "--whitespace=nowarn"];
        if preview.staged {
            args.push("--reverse")
        }
        args.push("-");
        run(&self.root, &args, Some(&patch), &[0])?;
        Ok(())
    }
    pub fn commit(&self, message: &str) -> Result<()> {
        let message = crate::collation::trim(message);
        if message.is_empty() || message.contains('\0') {
            return Err(Error::other("请输入提交信息"));
        }
        let now = self.ensure_current()?;
        if !self.status.paths_complete() || !now.status.paths_complete() {
            return Err(stale());
        }
        if !now.status.changes.iter().any(Change::staged)
            || now.status.changes.iter().any(|c| c.conflict)
        {
            return Err(Error::other("请先解决冲突并暂存变更"));
        }
        if self.index != now.index {
            return Err(stale());
        }
        run(
            &self.root,
            &["commit", "--file", "-"],
            Some(message.as_bytes()),
            &[0],
        )?;
        Ok(())
    }
}

impl Change {
    /// Compare the open document with Git's precomposed spelling without
    /// changing the bytes passed to a file operation.
    pub fn affects_document(&self, relative: &Path) -> bool {
        self.paths(false).into_iter().any(|path| {
            Path::new(path) == relative
                || relative.to_str().is_some_and(|s| {
                    !(s.is_ascii() && path.is_ascii())
                        && crate::collation::display_key(path) == crate::collation::display_key(s)
                })
        })
    }
    pub fn restorable(&self) -> bool {
        self.unstaged() && !self.untracked && !self.conflict && !self.submodule
    }
}
impl Repository {
    pub fn batch_stage(&self, changes: &[Change], staged: bool) -> Result<()> {
        let now = self.ensure_current()?;
        if changes.is_empty() || now.index != self.index {
            return Err(stale());
        }
        let mut paths = std::collections::BTreeSet::new();
        for c in changes {
            if c.conflict
                || !self.status.changes.contains(c)
                || !now.status.changes.contains(c)
                || if staged { !c.staged() } else { !c.unstaged() }
            {
                return Err(stale());
            }
            paths.extend(c.paths(staged));
        }
        let mut args = if !staged {
            vec!["add", "-A"]
        } else if self.status.oid.is_some() {
            vec!["restore", "--staged"]
        } else {
            vec!["rm", "--cached", "-f", "--ignore-unmatch"]
        };
        args.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        let mut input = Vec::new();
        for path in paths {
            input.extend(path.as_bytes());
            input.push(0);
        }
        run(&self.root, &args, Some(&input), &[0])?;
        Ok(())
    }
    pub fn ignore(&self, changes: &[Change]) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let mut paths = std::collections::BTreeSet::new();
        for change in changes {
            if !change.untracked || !self.status.changes.contains(change) {
                return Err(stale());
            }
            if change.path.contains(['\r', '\n']) {
                return Err(Issue::IgnoreNewline(change.path.clone()).error());
            }
            paths.insert(change.path.as_str());
        }
        let now = self.ensure_current()?;
        let untracked = now
            .status
            .changes
            .iter()
            .filter(|c| c.untracked)
            .map(|c| c.path.as_str())
            .collect::<std::collections::HashSet<_>>();
        let mut input = Vec::new();
        for path in &paths {
            // check-ignore rejects pathspec magic even with --stdin.
            input.extend_from_slice(b"./");
            input.extend_from_slice(path.as_bytes());
            input.push(0);
        }
        let matches = run(
            &self.root,
            &["check-ignore", "-v", "-z", "--non-matching", "--stdin"],
            Some(&input),
            &[0, 1],
        )?;
        let mut fields = matches.split(|b| *b == 0);
        let mut additions = String::new();
        for path in paths {
            let source = fields.next().ok_or_else(stale)?;
            let _line = fields.next().ok_or_else(stale)?;
            let pattern = fields.next().ok_or_else(stale)?;
            if fields.next().and_then(|p| p.strip_prefix(b"./")) != Some(path.as_bytes()) {
                return Err(stale());
            }
            if !untracked.contains(path) {
                if !pattern.is_empty() && !pattern.starts_with(b"!") {
                    continue;
                }
                return Err(Issue::IgnoreTracked(path.to_string()).error());
            }
            if pattern.starts_with(b"!")
                && !source.starts_with(b"/")
                && source.ends_with(b"/.gitignore")
            {
                return Err(Issue::IgnoreNested {
                    path: path.to_string(),
                    source: String::from_utf8_lossy(source).into_owned(),
                }
                .error());
            }
            additions.push('/');
            for c in path.chars() {
                if "\\*?[]#! ".contains(c) {
                    additions.push('\\')
                }
                additions.push(c);
            }
            additions.push('\n');
        }
        if fields.next() != Some(&b""[..]) || fields.next().is_some() {
            return Err(stale());
        }
        if additions.is_empty() {
            return Ok(());
        }
        let path = Path::new(".gitignore");
        let full = self.root.join(path);
        if full.symlink_metadata().is_ok() {
            let original = crate::files::Document::read(&self.root, path)?;
            let mut text = original.text.clone();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&additions);
            original.save(&self.root, &text)?;
        } else {
            let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
            file.write_all(additions.as_bytes())?;
            file.as_file().sync_all()?;
            file.persist_noclobber(full).map_err(|e| e.error)?;
        }
        Ok(())
    }
}
