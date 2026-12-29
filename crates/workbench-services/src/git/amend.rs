use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct Amend {
    root: PathBuf,
    pub branch: String,
    pub head: String,
    tree: String,
    pub message: String,
    pub diff: String,
    pub truncated: bool,
    pub staged: bool,
}

fn published() -> Error {
    Issue::AmendPublished.error()
}
fn uncertain() -> Error {
    Issue::AmendUnverified.error()
}
fn input(lines: impl IntoIterator<Item = String>) -> Vec<u8> {
    let mut out = Vec::new();
    for line in lines {
        out.extend(line.as_bytes());
        out.push(b'\n');
    }
    out
}
use super::refs::valid_oid as oid;
impl Repository {
    fn amend_current(&self) -> Result<Self> {
        self.ensure_current()
            .map_err(|e| match Issue::from_error(&e) {
                Some(Issue::Stale) => Issue::AmendChanged.error(),
                _ => e,
            })
    }
    fn idle(&self) -> Result<()> {
        if self.operation()?.is_some() {
            return Err(Issue::AmendBusy.error());
        }
        Ok(())
    }
    fn index_tree(&self) -> Result<String> {
        value(git(&self.root, &["write-tree"])?)
    }
    pub fn review_amend(&self) -> Result<Amend> {
        if !self.status.paths_complete() || !self.amend_current()?.status.paths_complete() {
            return Err(Issue::AmendChanged.error());
        }
        self.idle()?;
        let branch = self
            .status
            .branch
            .clone()
            .ok_or_else(|| Issue::AmendNoCommit.error())?;
        let head = self
            .status
            .oid
            .clone()
            .ok_or_else(|| Issue::AmendNoCommit.error())?;
        let original = value(git(
            &self.root,
            &["rev-parse", "--verify", &format!("{head}^{{tree}}")],
        )?)?;
        let tree = self.index_tree()?;
        let message = line_value(
            git(
                &self.root,
                &[
                    "show",
                    "-s",
                    "--no-show-signature",
                    "--no-notes",
                    "--encoding=UTF-8",
                    "--format=%B",
                    &head,
                ],
            )?,
            Issue::AmendEncoding,
        )?;
        let raw = execute(
            &self.root,
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--full-index",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--no-relative",
                "--ignore-submodules=none",
                &original,
                &tree,
                "--",
            ],
            None,
            &[0],
            None,
            PREVIEW,
        )?;
        let diff = file::FileDiff::from_bytes(&raw);
        self.amend_current()?;
        Ok(Amend {
            root: self.root.clone(),
            branch,
            head,
            staged: original != tree,
            tree,
            message,
            diff: diff.text,
            truncated: diff.truncated,
        })
    }
    fn ensure_amend(&self, review: &Amend, include: bool) -> Result<()> {
        if self.root != review.root
            || self.status.branch.as_ref() != Some(&review.branch)
            || self.status.oid.as_ref() != Some(&review.head)
        {
            return Err(Issue::AmendChanged.error());
        }
        if !self.status.paths_complete() || !self.amend_current()?.status.paths_complete() {
            return Err(Issue::AmendChanged.error());
        }
        self.idle()?;
        if include && self.index_tree()? != review.tree {
            return Err(Issue::AmendChanged.error());
        }
        Ok(())
    }
    fn endpoints(&self) -> Result<BTreeSet<String>> {
        let mut urls = BTreeSet::new();
        for name in self.remotes()? {
            for push in [false, true] {
                urls.extend(self.remote_urls(&name, push).map_err(|_| uncertain())?);
            }
        }
        Ok(urls)
    }
    fn objects(&self, objects: &BTreeSet<String>, peel: bool) -> Result<BTreeSet<String>> {
        if objects.is_empty() {
            return Ok(BTreeSet::new());
        }
        let queries = input(objects.iter().map(|id| {
            if peel {
                format!("{id}^{{commit}}")
            } else {
                id.clone()
            }
        }));
        let output = value(run(
            &self.root,
            &[
                "--no-replace-objects",
                "cat-file",
                "--batch-check=%(objectname) %(objecttype)",
            ],
            Some(&queries),
            &[0],
        )?)?;
        let mut known = BTreeSet::new();
        if output.lines().count() != objects.len() {
            return Err(uncertain());
        }
        for row in output.lines() {
            let (id, kind) = row.split_once(' ').ok_or_else(uncertain)?;
            if kind == "missing" {
                continue;
            }
            if !oid(id) || (peel && kind != "commit") {
                return Err(uncertain());
            }
            known.insert(id.to_owned());
        }
        Ok(known)
    }
    fn check_endpoint(&self, head: &str, url: &str) -> Result<()> {
        let advertised = value(
            git(
                &self.root,
                &["ls-remote", "--refs", "--heads", "--tags", "--", url],
            )
            .map_err(|_| uncertain())?,
        )?;
        let mut refs = vec![];
        for line in advertised.lines() {
            let (id, name) = line.split_once('\t').ok_or_else(uncertain)?;
            if !oid(id)
                || !(name.starts_with("refs/heads/") || name.starts_with("refs/tags/"))
                || name.contains([':', '*'])
            {
                return Err(uncertain());
            }
            if id == head {
                return Err(published());
            }
            refs.push((id, name));
        }
        let objects = refs
            .iter()
            .map(|(id, _)| id.to_string())
            .collect::<BTreeSet<_>>();
        let known = self.objects(&objects, false)?;
        if known != objects {
            let missing = input(
                refs.iter()
                    .filter(|(id, _)| !known.contains(*id))
                    .map(|(_, name)| name.to_string()),
            );
            run(
                &self.root,
                &[
                    "fetch",
                    "--no-tags",
                    "--no-prune",
                    "--no-auto-maintenance",
                    "--no-write-fetch-head",
                    "--no-recurse-submodules",
                    "--refmap=",
                    "--stdin",
                    "--",
                    url,
                ],
                Some(&missing),
                &[0],
            )
            .map_err(|_| uncertain())?;
            if self.objects(&objects, false)? != objects {
                return Err(uncertain());
            }
        }
        let commits = self.objects(&objects, true)?;
        if !commits.is_empty() {
            let excluded = input(commits.iter().map(|id| format!("^{id}")));
            if run(
                &self.root,
                &[
                    "--no-replace-objects",
                    "rev-list",
                    "--max-count=1",
                    "--stdin",
                    head,
                    "--",
                ],
                Some(&excluded),
                &[0],
            )?
            .is_empty()
            {
                return Err(published());
            }
        }
        Ok(())
    }
    pub fn check_publication(&self, review: &Amend) -> Result<usize> {
        self.ensure_amend(review, false)?;
        if !git(
            &self.root,
            &[
                "--no-replace-objects",
                "for-each-ref",
                "--count=1",
                "--contains",
                &review.head,
                "refs/remotes/",
            ],
        )?
        .is_empty()
        {
            return Err(published());
        }
        let urls = self.endpoints()?;
        if !urls.is_empty()
            && value(git(&self.root, &["rev-parse", "--is-shallow-repository"])?)? == "true"
        {
            return Err(Issue::AmendShallow.error());
        }
        for url in &urls {
            self.check_endpoint(&review.head, url)?;
        }
        if urls != self.endpoints()? {
            return Err(Issue::AmendChanged.error());
        }
        Ok(urls.len())
    }
    pub fn amend(&self, review: &Amend, message: &str, include: bool) -> Result<()> {
        if crate::collation::trim(message).is_empty()
            || message.contains('\0')
            || message == review.message && !(include && review.staged)
        {
            return Err(Issue::AmendUnchanged.error());
        }
        self.ensure_amend(review, include)?;
        self.check_publication(review)?;
        self.ensure_amend(review, include)?;
        let mut args = vec!["commit", "--amend", "--cleanup=verbatim"];
        if !include {
            args.push("--only")
        }
        if message == review.message {
            args.push("--no-edit");
            git(&self.root, &args)?;
        } else {
            args.extend(["--file", "-"]);
            let mut bytes = message.as_bytes().to_vec();
            if !bytes.ends_with(b"\n") {
                bytes.push(b'\n')
            }
            run(&self.root, &args, Some(&bytes), &[0])?;
        }
        Ok(())
    }
}
