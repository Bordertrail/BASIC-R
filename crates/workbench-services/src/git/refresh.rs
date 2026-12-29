//! A workspace revision has one status result and one lazy branch list.
//! Never use these snapshots to authorize a mutation. Each writer still
//! revalidates its own preconditions against the live worktree.
use super::*;
use std::sync::{Arc, OnceLock};
type Cached<T> = OnceLock<Result<T>>;

#[derive(Default)]
pub struct Refresh {
    reader: file::ReadToken,
    status: Cached<Option<Arc<Repository>>>,
    branches: Cached<Arc<Vec<Branch>>>,
    folder: PathBuf,
    root: PathBuf,
}
impl Refresh {
    pub fn new(root: &Path, folder: &Path) -> Self {
        Self {
            root: root.into(),
            folder: folder.into(),
            ..Default::default()
        }
    }
    pub fn matches(&self, root: &Path, folder: &Path) -> bool {
        self.root == root && self.folder == folder && !self.discarded()
    }
    pub fn discard(&self) {
        self.reader.cancel()
    }
    pub fn discarded(&self) -> bool {
        self.reader.cancelled()
    }
    fn load<T: Clone>(&self, slot: &Cached<T>, loader: impl FnOnce() -> Result<T>) -> Result<T> {
        if self.discarded() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let result = slot.get_or_init(loader);
        if self.discarded() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        result.as_ref().cloned().map_err(Issue::copy_error)
    }
    pub fn status(&self) -> Result<Option<Arc<Repository>>> {
        self.load(&self.status, || {
            Repository::in_project_with(&self.root, &self.folder, Some(&self.reader))
                .map(|r| r.map(Arc::new))
        })
    }
    pub fn remotes(&self) -> Result<Vec<String>> {
        self.status()?
            .ok_or_else(stale)?
            .remotes_with(Some(&self.reader))
    }
    pub fn tags(&self) -> Result<Vec<String>> {
        self.status()?
            .ok_or_else(stale)?
            .tags_with(Some(&self.reader))
    }
    pub fn upstream(&self) -> Result<Option<sync::Upstream>> {
        self.status()?
            .ok_or_else(stale)?
            .upstream_with(Some(&self.reader))
    }
    pub fn branches(&self) -> Result<Arc<Vec<Branch>>> {
        let status = self.status()?;
        self.load(&self.branches, || {
            Ok(Arc::new(match status {
                Some(repo) => repo.branches_with(Some(&self.reader))?,
                None => Vec::new(),
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simultaneous_consumers_share_status_and_lazy_branches() -> Result<()> {
        let tmp = super::super::tests::project();
        let root = tmp.path().canonicalize()?;
        git(&root, &["commit", "--allow-empty", "-qm", "Initial"])?;
        git(&root, &["branch", "topic"])?;
        let snapshot = Refresh::new(&root, Path::new(""));
        std::thread::scope(|s| -> Result<()> {
            let other = s.spawn(|| snapshot.status());
            let local = snapshot.status()?.unwrap();
            assert!(Arc::ptr_eq(&local, &other.join().unwrap()?.unwrap()));
            assert_eq!(local.status.branch.as_deref(), Some("main"));
            assert!(snapshot.branches.get().is_none());
            let other = s.spawn(|| snapshot.branches());
            let branches = snapshot.branches()?;
            assert!(Arc::ptr_eq(&branches, &other.join().unwrap()?));
            assert_eq!(
                branches.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
                ["main", "topic"]
            );
            Ok(())
        })
    }
    #[test]
    fn discard_interrupts_repository_and_detail_reads_on_blocked_config() -> Result<()> {
        use std::{
            ffi::CString,
            fs,
            os::unix::fs::OpenOptionsExt,
            time::{Duration, Instant},
        };
        for operation in [
            "status",
            "branches",
            "remotes",
            "tags",
            "upstream",
            "worktrees",
            "linked-status",
            "round-capture",
            "round-compare",
            "round-detail",
        ] {
            let tmp = super::super::tests::project();
            let root = tmp.path().canonicalize()?;
            git(&root, &["commit", "--allow-empty", "-qm", "Test"])?;
            let refresh = Arc::new(Refresh::new(&root, Path::new("")));
            if operation != "status" {
                assert!(refresh.status()?.is_some());
            }
            let baseline = if matches!(operation, "round-compare" | "round-detail") {
                Some(round::Baseline::capture(&root, Path::new(""))?)
            } else {
                None
            };
            // An include in the private repo blocks an actual Git child.
            // Closing the local writer remains an escape if cancellation fails.
            let config = root.join(".git/config");
            let original = fs::read(&config)?;
            let path = root.join(".git/read-gate");
            let fifo = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
            let writer = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)?;
            fs::OpenOptions::new()
                .append(true)
                .open(&config)?
                .write_all(b"\n[include]\n\tpath = read-gate\n")?;
            let requester = refresh.clone();
            let read = std::thread::spawn(move || match operation {
                "round-capture" => {
                    round::Baseline::capture_with(&requester.root, Path::new(""), &requester.reader)
                        .map(|_| ())
                }
                "round-compare" => baseline
                    .unwrap()
                    .changes_with(&requester.reader)
                    .map(|_| ()),
                "round-detail" => baseline
                    .unwrap()
                    .detail_with(
                        &round::Entry {
                            path: "pending.txt".into(),
                            kind: 'A',
                        },
                        &requester.reader,
                    )
                    .map(|_| ()),
                "branches" => requester.branches().map(|_| ()),
                "remotes" => requester.remotes().map(|_| ()),
                "tags" => requester.tags().map(|_| ()),
                "upstream" => requester.upstream().map(|_| ()),
                "worktrees" | "linked-status" => {
                    let repo = requester.status()?.unwrap();
                    if operation == "worktrees" {
                        repo.worktrees_with(&requester.reader).map(|_| ())
                    } else {
                        let tree = Worktree {
                            directory: repo.root.clone(),
                            branch: repo.status.branch.clone(),
                            oid: repo.status.oid.clone(),
                            locked: false,
                            bare: false,
                            prunable: false,
                            available: true,
                        };
                        repo.worktree_status_with(&tree, &requester.reader)
                            .map(|_| ())
                    }
                }
                _ => requester.status().map(|_| ()),
            });
            std::thread::sleep(Duration::from_millis(150));
            assert!(!read.is_finished(), "Git did not block ({operation})");
            let start = Instant::now();
            refresh.discard();
            while !read.is_finished() && start.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(5));
            }
            let elapsed = start.elapsed();
            fs::write(&config, original)?;
            drop(writer);
            assert_eq!(
                read.join().unwrap().unwrap_err().kind(),
                std::io::ErrorKind::Interrupted
            );
            eprintln!("Discard Git operation={operation} elapsed={elapsed:?}");
            assert!(elapsed < Duration::from_secs(3));
            assert!(!refresh.matches(&root, Path::new("")));
            assert!(refresh.branches().is_err());
            let next = Refresh::new(&root, Path::new(""));
            assert_eq!(next.branches()?[0].name, "main");
        }
        Ok(())
    }
    #[test]
    fn discarded_results_are_never_published_or_reused() {
        let first = Refresh::default();
        let second = Refresh::default();
        let (start, ready) = std::sync::mpsc::channel();
        let (finish, release) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            let worker = s.spawn(|| {
                first.load(&first.status, move || {
                    start.send(()).unwrap();
                    release.recv().unwrap();
                    Ok(None)
                })
            });
            ready.recv().unwrap();
            first.discard();
            finish.send(()).unwrap();
            assert_eq!(
                worker.join().unwrap().unwrap_err().kind(),
                std::io::ErrorKind::Interrupted
            );
        });
        assert!(first.status().is_err());
        second.load(&second.status, || Ok(None)).unwrap();
        first.discard();
        assert!(second.status().unwrap().is_none());
        second.discard();
        assert!(second.status().is_err());
        assert!(
            Refresh::default()
                .load(&Cached::default(), || Ok(3))
                .is_ok()
        );
    }
}
