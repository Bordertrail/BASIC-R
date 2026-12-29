use super::*;
use std::os::unix::fs::MetadataExt;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Operation {
    name: &'static str,
    pub(super) marker: (u64, u64, i64, i64),
    files: Vec<branches::Stamp>,
    unmerged: Vec<u8>,
}
impl Repository {
    pub fn active_operation(&self) -> Option<&'static str> {
        self.in_progress.as_ref().map(|op| op.name)
    }
    pub(super) fn operation(&self) -> Result<Option<&'static str>> {
        Ok(self.operation_marker(None)?.map(|(op, _)| op))
    }
    pub(super) fn operation_snapshot(
        &self,
        token: Option<&file::ReadToken>,
    ) -> Result<Option<Operation>> {
        let Some((name, m)) = self.operation_marker(token)? else {
            return Ok(None);
        };
        Ok(Some(Operation {
            name,
            marker: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
            files: self.stamps_with(&self.status, token)?,
            unmerged: read_git(&self.root, &["ls-files", "-u", "-z"], token)?,
        }))
    }
    pub fn finish_operation(&self, abort: bool) -> Result<()> {
        let op = self.active_operation().ok_or_else(stale)?;
        let now = self.ensure_current()?;
        if self.in_progress != now.in_progress
            || self.status != now.status
            || self.index != now.index
        {
            return Err(stale());
        }
        if !now.status.paths_complete() {
            return Err(stale());
        }
        if !abort && now.status.conflicts() > 0 {
            return Err(Error::other("请先解决冲突并暂存更改"));
        }
        git(
            &self.root,
            &[op, if abort { "--abort" } else { "--continue" }],
        )?;
        Ok(())
    }
    fn operation_marker(
        &self,
        token: Option<&file::ReadToken>,
    ) -> Result<Option<(&'static str, std::fs::Metadata)>> {
        let dir = PathBuf::from(value(read_git(
            &self.root,
            &["rev-parse", "--absolute-git-dir"],
            token,
        )?)?);
        for (marker, op) in [
            ("rebase-apply/applying", "am"),
            ("rebase-merge", "rebase"),
            ("rebase-apply", "rebase"),
            ("MERGE_HEAD", "merge"),
            ("CHERRY_PICK_HEAD", "cherry-pick"),
            ("REVERT_HEAD", "revert"),
        ] {
            if dir.join(marker).try_exists()? {
                return Ok(Some((op, dir.join(marker).symlink_metadata()?)));
            }
        }
        Ok(None)
    }
}
