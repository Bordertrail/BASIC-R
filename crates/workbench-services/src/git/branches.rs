use super::*;
use std::os::unix::fs::MetadataExt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub remote: bool,
    pub upstream: Option<String>,
    pub oid: String,
}
impl Branch {
    pub fn reference(&self) -> String {
        format!(
            "refs/{}/{}",
            if self.remote { "remotes" } else { "heads" },
            self.name
        )
    }
    pub fn checkout(&self, all: &[Branch]) -> Self {
        if !self.remote {
            return self.clone();
        }
        let target = self.reference();
        let short = self
            .name
            .split_once('/')
            .map(|(_, name)| name)
            .unwrap_or_default();
        let mut matches = all
            .iter()
            .filter(|b| !b.remote && b.upstream.as_ref() == Some(&target));
        if let Some(same) = matches.clone().find(|b| b.name == short) {
            return same.clone();
        }
        if let Some(only) = matches.next()
            && matches.next().is_none()
        {
            return only.clone();
        }
        self.clone()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Existing(Branch),
    New(String, Branch),
    NewAtHead(String),
    Merge(Branch, Branch),
}
impl Destination {
    pub fn name(&self) -> &str {
        match self {
            Self::New(name, _) | Self::NewAtHead(name) => name,
            Self::Existing(b) | Self::Merge(_, b) => &b.name,
        }
    }
}
pub enum Preparation {
    Clean,
    Stash,
    Commit(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub destination: Destination,
    pub status: Status,
    snapshot: Vec<u8>,
    stamps: Vec<Stamp>,
    root: PathBuf,
}
pub(super) type Stamp = Option<(u64, u64, i64, i64)>;
impl Switch {
    pub fn can_commit(&self) -> bool {
        self.status.paths_complete()
    }
    pub fn can_stash(&self) -> bool {
        self.status.oid.is_some()
    }
}
impl Repository {
    pub(super) fn stamps(&self, status: &Status) -> Result<Vec<Stamp>> {
        self.stamps_with(status, None)
    }
    pub(super) fn stamps_with(
        &self,
        status: &Status,
        token: Option<&file::ReadToken>,
    ) -> Result<Vec<Stamp>> {
        status
            .changes
            .iter()
            .map(|change| {
                if let Some(t) = token {
                    t.check()?;
                }
                match self.root.join(&change.path).symlink_metadata() {
                    Ok(m) => Ok(Some((m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(e) => Err(e),
                }
            })
            .collect()
    }

    pub fn branches(&self) -> Result<Vec<Branch>> {
        self.branches_with(None)
    }
    pub(super) fn branches_with(&self, token: Option<&file::ReadToken>) -> Result<Vec<Branch>> {
        let data = value(read_git(
            &self.root,
            &[
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname)%00%(symref)%00%(upstream)%00%(objectname)",
                "refs/heads",
                "refs/remotes",
            ],
            token,
        )?)?;
        let mut branches = vec![];
        for line in data.lines() {
            if let Some(t) = token {
                t.check()?;
            }
            let parts = line.split('\0').collect::<Vec<_>>();
            let [reference, "", upstream, oid] = parts.as_slice() else {
                continue;
            };
            let remote = reference.starts_with("refs/remotes/");
            let Some(name) = reference.strip_prefix(if remote {
                "refs/remotes/"
            } else {
                "refs/heads/"
            }) else {
                continue;
            };
            if !remote && name == "-" {
                continue;
            }
            branches.push(Branch {
                name: name.into(),
                remote,
                upstream: (!upstream.is_empty()).then(|| upstream.to_string()),
                oid: oid.to_string(),
            });
        }
        Ok(branches)
    }
    pub fn remotes(&self) -> Result<Vec<String>> {
        self.remotes_with(None)
    }
    pub(super) fn remotes_with(&self, token: Option<&file::ReadToken>) -> Result<Vec<String>> {
        Ok(value(read_git(&self.root, &["remote"], token)?)
            .map_err(|_| Issue::RemoteEncoding.error())?
            .lines()
            .map(String::from)
            .collect())
    }
    pub fn fetch(&self, remote: &str) -> Result<()> {
        if !self.remotes()?.iter().any(|r| r == remote) {
            return Err(stale());
        }
        git(&self.root, &["fetch", "--", remote]).map(|_| ())
    }
    pub fn validate_branch(&self, name: &str) -> Result<()> {
        if name.is_empty()
            || name.starts_with('-')
            || name.chars().any(char::is_control)
            || value(git(&self.root, &["check-ref-format", "--branch", name])?)? != name
        {
            return Err(Issue::InvalidBranch.error());
        }
        Ok(())
    }
    fn verify_target(
        &self,
        target: &Destination,
        original: Option<&str>,
        prepared: Option<&str>,
    ) -> Result<()> {
        let branches = self.branches()?;
        let check = |b: &Branch| -> Result<()> {
            let actual = branches
                .iter()
                .find(|c| c.reference() == b.reference())
                .ok_or_else(|| Issue::SwitchChanged.error())?;
            let expected = if !b.remote && Some(b.name.as_str()) == original {
                prepared.unwrap_or(&b.oid)
            } else {
                &b.oid
            };
            if actual.oid != expected || actual.upstream != b.upstream {
                return Err(Issue::SwitchChanged.error());
            }
            Ok(())
        };
        match target {
            Destination::Existing(b) => check(b),
            Destination::New(name, _) | Destination::NewAtHead(name) => {
                self.validate_branch(name)?;
                if branches.iter().any(|b| !b.remote && b.name == *name) {
                    return Err(Issue::BranchExists.error());
                }
                if let Destination::New(_, base) = target {
                    check(base)?;
                }
                Ok(())
            }
            Destination::Merge(source, to) => {
                if to.remote || source.reference() == to.reference() {
                    return Err(Issue::SwitchChanged.error());
                }
                check(source)?;
                check(to)
            }
        }
    }
    pub(super) fn switching_state(&self) -> Result<(Status, Vec<u8>)> {
        let bytes = git(
            &self.root,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
                "--no-ahead-behind",
                "--ignore-submodules=none",
            ],
        )?;
        let status = Status::parse(&bytes)?;
        if status.conflicts() > 0 || self.operation()?.is_some() {
            return Err(Issue::SwitchBusy.error());
        }
        Ok((status, bytes))
    }
    pub fn review_switch(&self, destination: Destination) -> Result<Switch> {
        let (status, snapshot) = self.switching_state()?;
        if status.branch != self.status.branch || status.oid != self.status.oid {
            return Err(Issue::SwitchChanged.error());
        }
        self.verify_target(&destination, None, None)?;
        let stamps = self.stamps(&status)?;
        Ok(Switch {
            destination,
            status,
            snapshot,
            stamps,
            root: self.root.clone(),
        })
    }
    pub fn switch(&self, review: &Switch, preparation: Preparation) -> Result<()> {
        if self.review_switch(review.destination.clone())? != *review {
            return Err(Issue::SwitchChanged.error());
        }
        let original = &review.status;
        let clean = original.is_clean();
        let target = &review.destination;
        let committed = matches!(preparation, Preparation::Commit(_));
        let saved: Option<fn(std::sync::Arc<Error>) -> Issue> = match preparation {
            Preparation::Clean if clean => None,
            Preparation::Clean => return Err(Issue::SwitchReview.error()),
            Preparation::Stash => {
                if clean || !review.can_stash() {
                    return Err(Issue::SwitchStashUnavailable.error());
                }
                self.stash_switch(target)
                    .map_err(|e| Issue::StashFailed(e.into()).error())?;
                Some(Issue::StashSaved)
            }
            Preparation::Commit(message) => {
                if clean || !review.can_commit() {
                    return Err(Issue::SwitchCommitUnavailable.error());
                }
                let message = crate::collation::trim(&message);
                if message.is_empty() || message.contains('\0') {
                    return Err(Issue::SwitchCommitMessage.error());
                }
                self.commit_switch(original, message)
                    .map_err(|e| Issue::CommitFailed(e.into()).error())?;
                Some(Issue::CommitSaved)
            }
        };
        let now = self
            .checkout_reviewed(original, target, committed)
            .map_err(|e| match saved {
                Some(saved) => saved(e.into()).error(),
                None => e,
            })?;
        if let Destination::Merge(source, to) = target {
            let (current, _) = self.switching_state()?;
            if !current.is_clean() || current.branch.as_ref() != Some(&to.name) {
                return Err(Issue::SwitchChanged.error());
            }
            self.verify_target(target, original.branch.as_deref(), now.oid.as_deref())?;
            git(
                &self.root,
                &[
                    "merge",
                    "--no-overwrite-ignore",
                    "--no-autostash",
                    "--no-edit",
                    "--",
                    &source.reference(),
                ],
            )?;
        }
        Ok(())
    }

    fn stash_switch(&self, target: &Destination) -> Result<()> {
        // Read only the stash tip. A long or non-UTF-8 reflog must not
        // prevent switching after Git has saved the working tree.
        let tip = || {
            run(
                &self.root,
                &["rev-parse", "--quiet", "--verify", "refs/stash"],
                None,
                &[0, 1],
            )
        };
        let before = tip()?;
        self.save_stash(&format!("Ghostty branch switch to {}", target.name()), true)?;
        let after = tip()?;
        if before == after || after.is_empty() {
            return Err(Issue::SwitchStashMissing.error());
        }

        Ok(())
    }
    fn commit_switch(&self, original: &Status, message: &str) -> Result<()> {
        let unstaged = original
            .changes
            .iter()
            .filter(|c| c.unstaged())
            .cloned()
            .collect::<Vec<_>>();
        if !unstaged.is_empty() {
            self.batch_stage(&unstaged, false)?;
        }
        let fresh = self.ensure_current()?;
        let paths = original
            .changes
            .iter()
            .flat_map(|c| c.paths(true))
            .collect::<std::collections::HashSet<_>>();
        if !fresh.status.paths_complete()
            || fresh
                .status
                .changes
                .iter()
                .any(|c| !c.staged() || c.paths(true).iter().any(|p| !paths.contains(p)))
        {
            return Err(Issue::SwitchChanged.error());
        }

        fresh.commit(message)
    }
    fn checkout_reviewed(
        &self,
        original: &Status,
        target: &Destination,
        committed: bool,
    ) -> Result<Status> {
        let (now, _) = self.switching_state()?;
        if now.branch != original.branch {
            return Err(Issue::SwitchChanged.error());
        }
        if committed && (now.oid.is_none() || now.oid == original.oid) {
            return Err(Issue::SwitchCommitUnavailable.error());
        }
        if !committed && now.oid != original.oid {
            return Err(Issue::SwitchChanged.error());
        }
        if !now.is_clean() {
            return Err(Issue::SwitchPending.error());
        }
        self.verify_target(target, original.branch.as_deref(), now.oid.as_deref())?;
        let mut args = vec![
            "switch",
            "--no-guess",
            "--no-overwrite-ignore",
            "--no-recurse-submodules",
        ];
        let reference;
        match target {
            Destination::Existing(b) if b.remote => {
                reference = b.reference();
                args.extend(["--track", "--", &reference]);
            }
            Destination::Existing(b) | Destination::Merge(_, b) => args.extend(["--", &b.name]),
            Destination::NewAtHead(name) => args.extend(["-c", name]),
            Destination::New(name, base) => {
                reference = base.reference();
                args.extend(["--no-track", "-c", name, "--", &reference]);
            }
        }
        if !matches!(target,Destination::Merge(_,to) if Some(&to.name)==now.branch.as_ref()) {
            git(&self.root, &args)?;
        }
        Ok(now)
    }
}
