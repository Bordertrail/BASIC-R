//! Nonblocking macOS vnode notifications for the open document and visible directories.
use std::{
    collections::BTreeSet,
    fs::{File, OpenOptions},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::fs::OpenOptionsExt,
    },
    path::{Path, PathBuf},
};

/// Relative paths from the project stream. Open files in excluded folders
/// still have their own vnode subscription.
pub fn relevant(path: &Path) -> bool {
    let mut git = false;
    for part in path.iter() {
        let name = part.to_str();
        if matches!(
            name,
            Some("node_modules" | "target" | "build" | "dist" | ".gradle" | ".next" | ".idea")
        ) {
            return false;
        }
        if git && !matches!(name, Some("HEAD" | "index" | "refs" | "packed-refs")) {
            return false;
        }
        git = name == Some(".git");
    }
    true
}

// The file-name picker also searches generated folders (target, dist,
// etc.). Track those names without forcing the tree/Git to repaint for
// every compiler write. Keep the same exclusions as files::entries.
#[derive(Clone, Default)]
pub struct Names {
    full: bool,
    paths: BTreeSet<PathBuf>,
}
impl Names {
    pub fn paths(&self) -> Option<&BTreeSet<PathBuf>> {
        (!self.full).then_some(&self.paths)
    }
    pub fn is_empty(&self) -> bool {
        !self.full && self.paths.is_empty()
    }
    pub fn rescan(&mut self) {
        self.full = true;
        self.paths.clear();
    }
    pub fn merge(&mut self, other: Self) {
        if other.full {
            self.rescan();
        } else if !self.full {
            self.paths.extend(other.paths);
            if self.paths.len() > 512 {
                self.rescan();
            }
        }
    }
    fn record(&mut self, path: &Path) {
        if self.full
            || path
                .parent()
                .is_some_and(|dir| dir.iter().any(|p| p == ".git" || p == "node_modules"))
        {
            return;
        }
        self.paths.insert(path.to_path_buf());
        if self.paths.len() > 512 || path.as_os_str().is_empty() {
            self.rescan();
        }
    }
}

#[derive(Default)]
pub struct Changes {
    full: bool,
    paths: BTreeSet<PathBuf>,
    names: Names,
}

impl Changes {
    /// No subsequent entry can narrow either invalidation in this batch.
    pub fn needs_full_scan(&self) -> bool {
        self.full && self.names.full
    }

    pub fn record(&mut self, path: &Path) {
        self.names.record(path);
        if !self.full && relevant(path) {
            self.paths.insert(path.to_owned());
            if self.paths.len() > 512 {
                self.rescan();
            }
        }
    }

    pub fn rescan(&mut self) {
        self.names.rescan();
        self.rescan_tree();
    }
    pub fn rescan_tree(&mut self) {
        self.full = true;
        self.paths.clear();
    }

    pub fn names(&self) -> &Names {
        &self.names
    }
    pub fn take_names(&mut self) -> Names {
        std::mem::take(&mut self.names)
    }
    pub fn merge(&mut self, newer: Self) {
        self.names.merge(newer.names);
        if newer.full {
            self.rescan_tree();
        } else if !self.full {
            self.paths.extend(newer.paths);
            if self.paths.len() > 512 {
                self.rescan();
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.full && self.paths.is_empty()
    }

    pub fn affects(&self, file: &Path) -> bool {
        self.full || file.ancestors().any(|p| self.paths.contains(p))
    }

    pub fn directories(&self) -> Option<BTreeSet<&Path>> {
        (!self.full).then(|| {
            self.paths
                .iter()
                .flat_map(|p| [Some(p.as_path()), p.parent()])
                .flatten()
                .collect()
        })
    }
}

pub struct Watch {
    queue: OwnedFd,
    files: Vec<File>,
}

impl Watch {
    pub fn new() -> io::Result<Self> {
        // SAFETY: kqueue returns one new owned descriptor on success.
        let fd = unsafe { libc::kqueue() };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let queue = unsafe { OwnedFd::from_raw_fd(fd) };
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            queue,
            files: Vec::new(),
        })
    }

    pub fn add(&mut self, path: &Path) -> io::Result<()> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_EVTONLY | libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
            .open(path)?;
        let event = libc::kevent64_s {
            ident: file.as_raw_fd() as u64,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: libc::NOTE_WRITE
                | libc::NOTE_DELETE
                | libc::NOTE_RENAME
                | libc::NOTE_REVOKE
                | libc::NOTE_ATTRIB,
            data: 0,
            udata: 0,
            ext: [0; 2],
        };
        // SAFETY: kevent consumes the change synchronously. File ownership
        // is retained until the watch is replaced, including across renames.
        let result = unsafe {
            libc::kevent64(
                self.queue.as_raw_fd(),
                &event,
                1,
                std::ptr::null_mut(),
                0,
                0,
                std::ptr::null(),
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        self.files.push(file);
        Ok(())
    }

    pub fn changed(&self) -> io::Result<bool> {
        const BATCH: usize = 64;
        let mut output = std::mem::MaybeUninit::<[libc::kevent64_s; BATCH]>::uninit();
        // Any event already invalidates this watch. Drain a bounded burst
        // together to avoid repeating the same refresh on subsequent UI ticks.
        // SAFETY: no changes, room for BATCH events, never read unfilled slots.
        let result = unsafe {
            libc::kevent64(
                self.queue.as_raw_fd(),
                std::ptr::null(),
                0,
                output.as_mut_ptr().cast(),
                BATCH as i32,
                libc::KEVENT_FLAG_IMMEDIATE,
                std::ptr::null(),
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(result != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_paths_and_ancestor_impact() {
        let mut events = Changes::default();
        events.record(Path::new("a/b"));
        assert!(events.affects(Path::new("a/b/c")));
        assert!(!events.affects(Path::new("a/bb/c")));
        assert_eq!(events.directories().unwrap().len(), 2);
        for n in 0..512 {
            events.record(Path::new(&n.to_string()));
        }
        assert!(events.affects(Path::new("elsewhere")));
        assert!(events.directories().is_none());
    }

    #[test]
    fn nested_project_events() {
        for path in [
            "",
            "深/层/源码.rs",
            "x/.git",
            ".git/HEAD",
            "lib/.git/refs/heads/a",
            ".git/index",
            ".git/packed-refs",
        ] {
            assert!(relevant(Path::new(path)), "{path}");
        }
        for path in [
            "lib/.git/logs/HEAD",
            ".git/index.lock",
            "target/a",
            "app/node_modules/a",
            ".next/build",
        ] {
            assert!(!relevant(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn idle_drains_preserve_open_file_watch_and_coalesce_writes() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().canonicalize()?.join("状态😀.md");
        std::fs::write(&path, "start")?;
        let mut watch = Watch::new()?;
        watch.add(&path)?;
        for i in 0..3 {
            for _ in 0..128 {
                assert!(!watch.changed()?);
            }
            std::fs::write(&path, format!("edit {i}"))?;
            std::fs::write(&path, "final")?;
            assert!(watch.changed()?);
            assert!(!watch.changed()?);
        }
        std::fs::remove_file(path)?;
        assert!(watch.changed()?);
        Ok(())
    }

    #[test]
    fn multiple_watched_paths_only_invalidate_once_per_burst() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let mut watch = Watch::new()?;
        for index in 0..32 {
            let path = root.join(index.to_string());
            std::fs::write(&path, "first")?;
            watch.add(&path)?;
            std::fs::write(&path, "second")?;
        }
        assert!(watch.changed()?);
        assert!(!watch.changed()?);
        std::fs::write(root.join("0"), "third")?;
        assert!(watch.changed()?);
        Ok(())
    }

    #[test]
    fn observes_write_and_atomic_replacement() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().canonicalize()?;
        let path = dir.join("中文");
        std::fs::write(&path, "first")?;
        let mut watch = Watch::new()?;
        watch.add(&dir)?;
        watch.add(&path)?;
        assert!(!watch.changed()?);
        std::fs::write(&path, "second")?;
        assert!(watch.changed()?);
        while watch.changed()? {}
        std::fs::write(dir.join("new"), "third")?;
        std::fs::rename(dir.join("new"), &path)?;
        assert!(watch.changed()?);
        Ok(())
    }
}
