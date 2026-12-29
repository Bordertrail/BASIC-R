use super::*;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    pub remote: String,
    pub source: String,
    pub tracking: String,
}
#[derive(Clone)]
pub struct CommitRange {
    pub entries: Vec<Revision>,
    pub total: usize,
    tip: String,
    base: Option<String>,
}
#[derive(Clone)]
pub struct Push {
    pub remote: String,
    pub destination: String,
    pub branch: String,
    pub local: String,
    pub previous: Option<String>,
    pub fast_forward: bool,
    pub commits: CommitRange,
    endpoints: Vec<String>,
    upstream: Option<Upstream>,
    tracking: Option<String>,
}
fn capture<'a>(name: &'a str, pattern: &str) -> Option<&'a str> {
    if let Some((prefix, suffix)) = pattern.split_once('*') {
        name.strip_prefix(prefix)?.strip_suffix(suffix)
    } else {
        (name == pattern).then_some("")
    }
}
impl Repository {
    pub fn upstream(&self) -> Result<Option<Upstream>> {
        self.upstream_with(None)
    }
    pub(super) fn upstream_with(
        &self,
        token: Option<&file::ReadToken>,
    ) -> Result<Option<Upstream>> {
        let Some(branch) = &self.status.branch else {
            return Ok(None);
        };
        let reference = format!("refs/heads/{branch}");
        let row = value(read_git(
            &self.root,
            &[
                "for-each-ref",
                "--count=1",
                "--format=%(refname)%00%(upstream:remotename)%00%(upstream:remoteref)%00%(upstream)",
                &reference,
            ],
            token,
        )?)?;
        let fields = row.split('\0').collect::<Vec<_>>();
        Ok(match fields.as_slice() {
            [name, remote, source, tracking]
                if *name == reference
                    && !remote.is_empty()
                    && source.starts_with("refs/heads/")
                    && tracking.starts_with("refs/") =>
            {
                Some(Upstream {
                    remote: remote.to_string(),
                    source: source.to_string(),
                    tracking: tracking.to_string(),
                })
            }
            _ => None,
        })
    }
    fn check_upstream(&self, upstream: &Upstream) -> Result<()> {
        self.ensure_current()?;
        if self.upstream()?.as_ref() != Some(upstream) {
            return Err(stale());
        }
        Ok(())
    }
    pub fn pull(&self, upstream: &Upstream) -> Result<()> {
        self.check_upstream(upstream)?;
        if self.operation()?.is_some() {
            return Err(Error::other("请先完成当前 Git 操作"));
        }
        if upstream.remote != "." {
            self.fetch(&upstream.remote)?;
        }
        self.check_upstream(upstream)?;
        git(
            &self.root,
            &[
                "merge",
                "--ff-only",
                "--no-overwrite-ignore",
                "--no-autostash",
                "--no-edit",
                "--",
                &upstream.tracking,
            ],
        )?;
        Ok(())
    }
    fn commit_range(&self, tip: &str, base: Option<&str>, limit: usize) -> Result<CommitRange> {
        if !refs::valid_oid(tip) || base.is_some_and(|s| !refs::valid_oid(s)) {
            return Err(stale());
        }
        let excluding = base.map(|s| format!("^{s}"));
        let mut bounds = vec![tip];
        bounds.extend(excluding.as_deref());
        bounds.push("--");
        let mut count = vec!["rev-list", "--count"];
        count.extend(&bounds);
        let total = value(git(&self.root, &count)?)?
            .parse()
            .map_err(Error::other)?;
        let max = format!("--max-count={limit}");
        let mut args = vec![
            "log",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "-z",
            &max,
            "--format=%H%x00%an%x00%aI%x00%s",
        ];
        args.extend(bounds);
        let data = git(&self.root, &args)?;
        let text = String::from_utf8_lossy(&data);
        let mut fields = text.split_terminator('\0');
        let mut entries = Vec::new();
        while let Some(id) = fields.next() {
            if !refs::valid_oid(id) {
                return Err(stale());
            }
            entries.push(Revision {
                id: id.into(),
                author: fields.next().ok_or_else(stale)?.into(),
                date: fields.next().ok_or_else(stale)?.into(),
                subject: fields.next().ok_or_else(stale)?.into(),
                ..Default::default()
            });
        }
        Ok(CommitRange {
            entries,
            total,
            tip: tip.into(),
            base: base.map(String::from),
        })
    }
    pub fn more_commits(&self, range: &CommitRange) -> Result<CommitRange> {
        self.commit_range(&range.tip, range.base.as_deref(), range.entries.len() + 120)
    }
    pub fn compare_commits(&self, branch: &Branch) -> Result<[CommitRange; 2]> {
        self.ensure_current()?;
        if !self.branches()?.contains(branch) {
            return Err(stale());
        }
        let head = self.status.oid.as_deref().ok_or_else(stale)?;
        Ok([
            self.commit_range(&branch.oid, Some(head), 120)?,
            self.commit_range(head, Some(&branch.oid), 120)?,
        ])
    }
    pub fn sync_commits(&self, upstream: &Upstream, incoming: bool) -> Result<CommitRange> {
        self.check_upstream(upstream)?;
        let local = self.status.oid.as_deref().ok_or_else(stale)?;
        let remote = value(git(
            &self.root,
            &[
                "rev-parse",
                "--verify",
                &format!("{}^{{commit}}", upstream.tracking),
            ],
        )?)?;
        if incoming {
            self.commit_range(&remote, Some(local), 120)
        } else {
            self.commit_range(local, Some(&remote), 120)
        }
    }
    fn tracking(&self, remote: &str, destination: &str) -> Result<String> {
        let rules = self.config_values(&format!("remote.{remote}.fetch"), false)?;
        let missing = || Issue::NoTracking.error();
        if rules.iter().any(|rule| {
            rule.strip_prefix('^')
                .and_then(|pattern| capture(destination, pattern))
                .is_some()
        }) {
            return Err(missing());
        }
        for rule in &rules {
            if let Some((pattern, target)) = rule.strip_prefix('+').unwrap_or(rule).split_once(':')
                && target.starts_with("refs/")
                && let Some(name) = capture(destination, pattern)
            {
                let reference = target.replace('*', name);
                git(&self.root, &["check-ref-format", &reference])?;
                return Ok(reference);
            }
        }
        Err(missing())
    }
    pub fn preview_push(&self, remote: &str) -> Result<Push> {
        self.ensure_current()?;
        let local = self.status.oid.clone().ok_or_else(stale)?;
        let branch = self.status.branch.clone().ok_or_else(stale)?;
        let upstream = self.upstream()?;
        let destination = upstream
            .as_ref()
            .filter(|u| u.remote == remote)
            .map(|u| u.source.clone())
            .unwrap_or_else(|| format!("refs/heads/{branch}"));
        git(&self.root, &["check-ref-format", &destination])?;
        let endpoints = self.remote_urls(remote, true)?;
        let previous = self.remote_tip(&endpoints, &destination)?;
        let mut fast_forward = true;
        if let Some(id) = previous.as_deref() {
            if git(&self.root, &["cat-file", "-e", &format!("{id}^{{commit}}")]).is_err() {
                git(
                    &self.root,
                    &[
                        "fetch",
                        "--no-tags",
                        "--no-write-fetch-head",
                        "--",
                        &endpoints[0],
                        &destination,
                    ],
                )?;
                if self.remote_tip(&endpoints, &destination)? != previous {
                    return Err(Issue::DestinationChanged.error());
                }
            }
            // A non-ancestor (exit 1) still has a useful review to show.
            let (_, code) = execute_with(
                &self.root,
                &["merge-base", "--is-ancestor", id, &local],
                None,
                &[0, 1],
                None,
                |stdout| read(stdout, 12_000),
                Vec::as_slice,
            )?;
            fast_forward = code == 0;
        }
        let tracking = if upstream.is_none() {
            Some(self.tracking(remote, &destination)?)
        } else {
            None
        };
        let commits = self.commit_range(&local, previous.as_deref(), 120)?;
        Ok(Push {
            remote: remote.into(),
            destination,
            local,
            branch,
            previous,
            fast_forward,
            commits,
            endpoints,
            tracking,
            upstream,
        })
    }
    pub fn push_reviewed(&self, p: &Push) -> Result<()> {
        if !p.fast_forward {
            return Err(Issue::Diverged.error());
        }
        self.ensure_current()?;
        if self.status.branch.as_ref() != Some(&p.branch)
            || self.status.oid.as_ref() != Some(&p.local)
        {
            return Err(Issue::LocalChanged.error());
        }
        if self.upstream()? != p.upstream
            || self.remote_urls(&p.remote, true)? != p.endpoints
            || self.remote_tip(&p.endpoints, &p.destination)? != p.previous
        {
            return Err(Issue::DestinationChanged.error());
        }
        if let Some(tracking) = &p.tracking
            && self.tracking(&p.remote, &p.destination)? != *tracking
        {
            return Err(Issue::DestinationChanged.error());
        }
        self.ensure_current()?;
        git(
            &self.root,
            &[
                "-c",
                "push.followTags=false",
                "push",
                "--",
                &p.remote,
                &format!("{}:{}", p.local, p.destination),
            ],
        )?;
        if let Some(tracking) = &p.tracking {
            git(
                &self.root,
                &[
                    "branch",
                    &format!("--set-upstream-to={tracking}"),
                    "--",
                    &p.branch,
                ],
            )
            .map_err(|e| Issue::UpstreamFailed(e.to_string()).error())?;
        }
        Ok(())
    }
}

impl Push {
    pub fn can_push(&self) -> bool {
        self.fast_forward && (self.commits.total > 0 || self.tracking.is_some())
    }
    pub fn destinations(&self) -> usize {
        self.endpoints.len()
    }
}
