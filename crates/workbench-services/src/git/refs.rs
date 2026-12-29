use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub object: String,
    pub target: String,
    pub kind: String,
    pub subject: String,
    pub annotation: String,
}
#[derive(Clone, PartialEq, Eq)]
pub struct TagPush {
    pub tag: Tag,
    pub remote: String,
    pub existing: Option<String>,
    endpoints: Vec<String>,
}
impl TagPush {
    pub fn destination_count(&self) -> usize {
        self.endpoints.len()
    }
}
fn tag_value(bytes: Vec<u8>) -> Result<String> {
    line_value(bytes, Issue::TagEncoding)
}
fn annotation(tag: &str) -> String {
    let Some((_, body)) = tag.trim_end_matches('\n').split_once("\n\n") else {
        return String::new();
    };
    for kind in ["PGP SIGNATURE", "SSH SIGNATURE", "SIGNED MESSAGE", "CMS"] {
        if body.ends_with(&format!("-----END {kind}-----"))
            && let Some((note, _)) = body.rsplit_once(&format!("\n-----BEGIN {kind}-----"))
        {
            return crate::collation::trim(note).into();
        }
    }
    crate::collation::trim(body).into()
}
pub(super) fn valid_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
// Only ls-remote's explicit "no match" status means the destination is
// absent. An unreadable successful reply must never authorize creation.
fn remote_object(status: i32, response: &[u8], reference: &str) -> Result<Option<String>> {
    if status == 2 {
        return Ok(None);
    }
    response
        .split(|b| *b == b'\n')
        .filter_map(|row| std::str::from_utf8(row).ok()?.split_once('\t'))
        .find(|(_, name)| *name == reference)
        .filter(|(id, _)| valid_oid(id))
        .map(|(id, _)| Some(id.to_owned()))
        .ok_or_else(|| Issue::NoDestination.error())
}

#[test]
fn remote_reference_requires_exact_response_or_no_match_status() {
    let name = "refs/tags/版本";
    assert_eq!(remote_object(2, b"", name).unwrap(), None);
    for raw in [&b""[..], b"invalid\trefs/tags/other", b"\xff"] {
        assert!(matches!(
            Issue::from_error(&remote_object(0, raw, name).unwrap_err()),
            Some(Issue::NoDestination)
        ));
    }
    for size in [40, 64] {
        let oid = "b".repeat(size);
        let other = format!("{oid}\trefs/tags/{name}\n");
        assert!(remote_object(0, other.as_bytes(), name).is_err());
        let malformed = format!("{}\t{name}\n", "x".repeat(size));
        assert!(remote_object(0, malformed.as_bytes(), name).is_err());
        let good = format!("{other}{oid}\t{name}\n");
        assert_eq!(
            remote_object(0, good.as_bytes(), name).unwrap().as_deref(),
            Some(oid.as_str())
        );
    }
}

impl Repository {
    fn require_branch(&self, branch: &Branch) -> Result<()> {
        self.require_branch_with(branch, None)
    }
    fn require_branch_with(&self, branch: &Branch, token: Option<&file::ReadToken>) -> Result<()> {
        if !self.branches_with(token)?.contains(branch) {
            return Err(stale());
        }
        Ok(())
    }
    pub fn merge_detached(&self, branch: &Branch) -> Result<()> {
        let (now, _) = self.switching_state()?;
        if now.branch.is_some()
            || now.oid.is_none()
            || now.oid != self.status.oid
            || !now.paths_complete()
            || !self.status.paths_complete()
            || now.changes != self.status.changes
        {
            return Err(stale());
        }
        self.require_branch(branch)?;
        git(
            &self.root,
            &[
                "merge",
                "--no-overwrite-ignore",
                "--no-autostash",
                "--no-edit",
                "--",
                &branch.reference(),
            ],
        )?;
        Ok(())
    }
    pub fn new_branch(&self, name: &str) -> Result<()> {
        self.validate_branch(name)?;
        self.ensure_current()?;
        git(&self.root, &["branch", "--", name])?;
        Ok(())
    }
    pub fn rename_branch(&self, branch: &Branch, name: &str) -> Result<()> {
        if branch.remote {
            return Err(stale());
        }
        self.ensure_current()?;
        self.validate_branch(name)?;
        self.require_branch(branch)?;
        git(&self.root, &["branch", "-m", "--", &branch.name, name])?;
        Ok(())
    }
    pub fn delete_branch(&self, branch: &Branch) -> Result<()> {
        if branch.remote || self.status.branch.as_ref() == Some(&branch.name) {
            return Err(stale());
        }
        self.ensure_current()?;
        self.require_branch(branch)?;
        git(&self.root, &["branch", "-d", "--", &branch.name])?;
        Ok(())
    }
    pub fn set_upstream(&self, branch: &Branch, upstream: &Branch) -> Result<()> {
        if branch.remote || !upstream.remote {
            return Err(stale());
        }
        self.ensure_current()?;
        self.require_branch(branch)?;
        self.require_branch(upstream)?;
        git(
            &self.root,
            &[
                "branch",
                &format!("--set-upstream-to={}", upstream.reference()),
                "--",
                &branch.name,
            ],
        )?;
        Ok(())
    }
    pub fn compare_branch(
        &self,
        branch: &Branch,
        path: Option<&str>,
    ) -> Result<(Vec<String>, file::FileDiff)> {
        self.compare_branch_with(branch, path, None)
    }
    pub fn compare_branch_with(
        &self,
        branch: &Branch,
        path: Option<&str>,
        token: Option<&file::ReadToken>,
    ) -> Result<(Vec<String>, file::FileDiff)> {
        let head = self.status.oid.as_deref().ok_or_else(stale)?;
        self.require_branch_with(branch, token)?;
        let names = display_paths(&read_git(
            &self.root,
            &["diff", "--name-only", "-z", head, &branch.oid, "--"],
            token,
        )?);
        let mut args = vec![
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            head,
            &branch.oid,
            "--",
        ];
        args.extend(path.filter(|p| names.iter().any(|name| name == p)));
        let raw = execute(&self.root, &args, None, &[0], token, PREVIEW)?;
        Ok((names, file::FileDiff::from_bytes(&raw)))
    }
    pub fn tags(&self) -> Result<Vec<String>> {
        self.tags_with(None)
    }
    pub(super) fn tags_with(&self, token: Option<&file::ReadToken>) -> Result<Vec<String>> {
        Ok(value(read_git(
            &self.root,
            &[
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname:strip=2)",
                "refs/tags/",
            ],
            token,
        )?)?
        .lines()
        .map(str::to_owned)
        .collect())
    }
    pub fn create_tag(&self, name: &str, commit: Option<&str>, message: &str) -> Result<()> {
        if name.starts_with('-') || commit.is_some_and(|id| !valid_oid(id)) {
            return Err(Error::other("标签名或提交 ID 无效"));
        }
        git(
            &self.root,
            &["check-ref-format", &format!("refs/tags/{name}")],
        )?;
        self.ensure_current()?;
        let mut args = vec!["tag"];
        let message = crate::collation::trim(message);
        if !message.is_empty() {
            args.extend(["--annotate", "--message", message])
        }
        args.extend(["--", name]);
        args.extend(commit);
        git(&self.root, &args)?;
        Ok(())
    }
    pub fn tag(&self, name: &str) -> Result<Tag> {
        self.tag_with(name, None)
    }
    pub fn tag_with(&self, name: &str, token: Option<&file::ReadToken>) -> Result<Tag> {
        let read = |args: &[&str]| read_git(&self.root, args, token);
        let reference = format!("refs/tags/{name}");
        read(&["check-ref-format", &reference])?;
        let object = tag_value(read(&["rev-parse", "--verify", &reference])?)?;
        let target = tag_value(read(&["rev-parse", "--verify", &format!("{object}^{{}}")])?)?;
        let kind = tag_value(read(&["cat-file", "-t", &target])?)?;
        let subject = if kind == "commit" {
            tag_value(read(&[
                "show",
                "-s",
                "--no-show-signature",
                "--format=%s",
                &target,
            ])?)?
        } else {
            String::new()
        };
        let annotation = if object == target {
            String::new()
        } else {
            annotation(&tag_value(read(&["cat-file", "tag", &object])?)?)
        };
        Ok(Tag {
            name: name.into(),
            object,
            target,
            kind,
            subject,
            annotation,
        })
    }
    pub fn delete_tag(&self, tag: &Tag) -> Result<()> {
        self.require_tag(tag)?;
        git(
            &self.root,
            &[
                "update-ref",
                "-d",
                &format!("refs/tags/{}", tag.name),
                &tag.object,
            ],
        )?;
        Ok(())
    }
    pub(super) fn remote_urls(&self, remote: &str, push: bool) -> Result<Vec<String>> {
        if !self.remotes()?.iter().any(|r| r == remote) {
            return Err(stale());
        }
        let mut args = vec!["remote", "get-url"];
        if push {
            args.push("--push")
        }
        args.extend(["--all", "--", remote]);
        let urls = value(git(&self.root, &args)?)?
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if urls.is_empty()
            || urls
                .iter()
                .any(|url| url.is_empty() || url.chars().any(char::is_control))
        {
            return Err(Issue::NoDestination.error());
        }
        Ok(urls)
    }
    pub(super) fn remote_tip(&self, urls: &[String], reference: &str) -> Result<Option<String>> {
        let mut tips = std::collections::BTreeSet::new();
        for url in urls {
            let (response, status) = execute_with(
                &self.root,
                &["ls-remote", "--exit-code", "--refs", "--", url, reference],
                None,
                &[0, 2],
                None,
                |stdout| read(stdout, LIMIT),
                Vec::as_slice,
            )?;
            let tip = remote_object(status, &response, reference)?;
            tips.insert(tip);
        }
        if tips.len() != 1 {
            return Err(Issue::DifferentEndpoints.error());
        }
        Ok(tips.pop_first().unwrap())
    }
    fn require_tag(&self, tag: &Tag) -> Result<()> {
        let current = git(
            &self.root,
            &["rev-parse", "--verify", &format!("refs/tags/{}", tag.name)],
        )
        .and_then(tag_value);
        if current.as_ref().ok() != Some(&tag.object) {
            return Err(Issue::LocalTagChanged.error());
        }
        Ok(())
    }
    pub fn preview_tag_push(&self, tag: &Tag, remote: &str) -> Result<TagPush> {
        self.require_tag(tag)?;
        let endpoints = self.remote_urls(remote, true)?;
        let existing = self.remote_tip(&endpoints, &format!("refs/tags/{}", tag.name))?;
        Ok(TagPush {
            tag: tag.clone(),
            remote: remote.into(),
            existing,
            endpoints,
        })
    }
    pub fn push_tag(&self, preview: &TagPush) -> Result<()> {
        self.require_tag(&preview.tag)?;
        if preview.existing.is_some()
            || self.remote_urls(&preview.remote, true)? != preview.endpoints
            || self
                .remote_tip(
                    &preview.endpoints,
                    &format!("refs/tags/{}", preview.tag.name),
                )?
                .is_some()
        {
            return Err(Issue::TagDestination.error());
        }
        self.require_tag(&preview.tag)?;
        let spec = format!("{}:refs/tags/{}", preview.tag.object, preview.tag.name);
        git(
            &self.root,
            &[
                "-c",
                "push.followTags=false",
                "push",
                "--",
                &preview.remote,
                &spec,
            ],
        )?;
        Ok(())
    }
}
