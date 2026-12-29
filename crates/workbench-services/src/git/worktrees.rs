use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub directory: PathBuf,
    pub branch: Option<String>,
    pub oid: Option<String>,
    pub locked: bool,
    pub prunable: bool,
    pub bare: bool,
    pub available: bool,
}
impl Worktree {
    pub fn label(&self) -> &str {
        self.branch.as_deref().unwrap_or(if self.bare {
            "裸仓库"
        } else {
            "分离的 HEAD"
        })
    }
}
impl Repository {
    pub fn worktrees(&self) -> Result<Vec<Worktree>> {
        self.worktrees_with(&file::ReadToken::default())
    }
    pub fn worktrees_with(&self, token: &file::ReadToken) -> Result<Vec<Worktree>> {
        let bytes = read_git(
            &self.root,
            &["worktree", "list", "--porcelain", "-z"],
            Some(token),
        )?;
        Self::parse_worktrees(&bytes, token)
    }
    fn parse_worktrees(bytes: &[u8], token: &file::ReadToken) -> Result<Vec<Worktree>> {
        let mut result = Vec::new();
        let mut fields = bytes.split(|b| *b == 0);
        while let Some(first) = fields.next() {
            if first.is_empty() {
                continue;
            }
            let Some(path) = first.strip_prefix(b"worktree ") else {
                return Err(stale());
            };
            token.check()?;
            let fields = fields.by_ref().take_while(|v| !v.is_empty());
            // An unrepresentable path is never mapped to a replacement name.
            // Always consume its fields so the next worktree stays aligned.
            let Ok(path) = std::str::from_utf8(path) else {
                fields.for_each(drop);
                continue;
            };
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err(stale());
            }
            let canonical = path.canonicalize().ok();
            let mut tree = Worktree {
                directory: canonical.clone().unwrap_or(path),
                branch: None,
                oid: None,
                locked: false,
                prunable: false,
                bare: false,
                available: false,
            };
            for field in fields {
                if std::str::from_utf8(field).is_err() {
                    continue;
                }
                let name = field.split(|v| *v == b' ').next().unwrap_or_default();
                match name {
                    b"HEAD" => {
                        tree.oid = field
                            .strip_prefix(b"HEAD ")
                            .and_then(|v| std::str::from_utf8(v).ok())
                            .map(str::to_owned);
                    }
                    b"branch" => {
                        tree.branch = field
                            .strip_prefix(b"branch ")
                            .and_then(|v| std::str::from_utf8(v).ok())
                            .map(|name| {
                                name.strip_prefix("refs/heads/").unwrap_or(name).to_owned()
                            });
                    }
                    b"bare" => tree.bare = true,
                    b"locked" => tree.locked = true,
                    b"prunable" => tree.prunable = true,
                    _ => {}
                }
            }
            tree.available =
                !tree.bare && !tree.prunable && canonical.is_some() && tree.directory.is_dir();
            result.push(tree);
        }
        Ok(result)
    }
    pub fn worktree_status(&self, tree: &Worktree) -> Result<Status> {
        self.worktree_status_with(tree, &file::ReadToken::default())
    }
    /// Recheck membership, the common Git directory and the working directory.
    /// Never open an unrelated repository that replaced a cached worktree.
    pub fn validate_worktree(&self, tree: &Worktree, token: &file::ReadToken) -> Result<()> {
        if !tree.available || !self.worktrees_with(token)?.contains(tree) {
            return Err(stale());
        }
        let common = |root: &Path| -> Result<PathBuf> {
            PathBuf::from(value(read_git(
                root,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                Some(token),
            )?)?)
            .canonicalize()
        };
        if common(&self.root)? != common(&tree.directory)?
            || PathBuf::from(value(read_git(
                &tree.directory,
                &["rev-parse", "--show-toplevel"],
                Some(token),
            )?)?)
            .canonicalize()?
                != tree.directory
            || tree.directory.canonicalize()? != tree.directory
        {
            return Err(stale());
        }
        token.check()
    }
    pub fn worktree_status_with(&self, tree: &Worktree, token: &file::ReadToken) -> Result<Status> {
        self.validate_worktree(tree, token)?;
        Status::parse(&read_git(
            &tree.directory,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=normal",
            ],
            Some(token),
        )?)
    }
}

#[test]
fn worktree_records_skip_an_unrepresentable_path_without_losing_the_next_entry() {
    let data=b"worktree /bad-\xff\0HEAD ignored\0branch refs/heads/wrong\0locked\0\0worktree /other\0HEAD 123\0branch refs/custom/topic\0prunable reason\norigin\0\0worktree /bare\0bare\0\0";
    let trees = Repository::parse_worktrees(data, &file::ReadToken::default()).unwrap();
    assert_eq!(trees.len(), 2);
    assert!(trees[0].prunable && !trees[0].available && !trees[0].locked);
    assert_eq!(trees[0].branch.as_deref(), Some("refs/custom/topic"));
    assert_eq!(trees[0].oid.as_deref(), Some("123"));
    assert!(trees[1].bare && !trees[1].available && trees[1].oid.is_none());
}

#[test]
fn worktree_rejects_a_foreign_repository_replacing_a_linked_checkout() -> Result<()> {
    let temp = super::tests::project();
    let root = temp.path();
    git(root, &["commit", "--allow-empty", "-qm", "base"])?;
    let repository = Repository::open(root)?.unwrap();
    let container = tempfile::tempdir()?;
    let linked = container.path().join("关联 副本");
    git(
        root,
        &["worktree", "add", "-b", "side", linked.to_str().unwrap()],
    )?;
    let trees = repository.worktrees()?;
    let path = linked.canonicalize()?;
    let tree = trees.iter().find(|t| t.directory == path).unwrap();
    assert!(tree.available && tree.branch.as_deref() == Some("side"));
    let token = file::ReadToken::default();
    repository.validate_worktree(tree, &token)?;
    let untracked = path.join("新建");
    std::fs::create_dir(&untracked)?;
    for n in 0..5 {
        std::fs::write(untracked.join(n.to_string()), "preserve")?;
    }
    assert_eq!(repository.worktree_status(tree)?.counts(), [0, 0, 1, 0]);
    let moved = container.path().join("仍保留");
    std::fs::rename(&linked, &moved)?;
    git(
        root,
        &["init", "-q", "-b", "side", linked.to_str().unwrap()],
    )?;
    std::fs::write(linked.join("different"), "independent")?;
    assert!(repository.validate_worktree(tree, &token).is_err());
    assert!(repository.worktree_status(tree).is_err());
    assert_eq!(std::fs::read(moved.join("新建/4"))?, b"preserve");
    assert_eq!(std::fs::read(linked.join("different"))?, b"independent");
    token.cancel();
    assert_eq!(
        repository.worktrees_with(&token).unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    Ok(())
}
