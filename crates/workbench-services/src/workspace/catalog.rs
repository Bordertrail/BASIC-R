//! The recency list belongs to the application. Per-window layout writers must
//! never reorder it by finishing in a different order from foreground events.
use super::{Path, PathBuf, RECENT_LIMIT, Store, io};
use std::{sync::mpsc, thread};

#[derive(Debug)]
enum Change {
    Activated(PathBuf),
    Closed(PathBuf),
    Forget(PathBuf),
    Restored,
    Quit(Vec<PathBuf>),
    Reviewed(Vec<PathBuf>),
}

impl Change {
    fn update_recent(&self, recent: &mut Vec<PathBuf>) {
        match self {
            Self::Activated(path) => {
                recent.retain(|p| p != path);
                recent.push(path.clone());
                if recent.len() > RECENT_LIMIT {
                    recent.remove(0);
                }
            }
            Self::Closed(path) | Self::Forget(path) => recent.retain(|p| p != path),
            Self::Reviewed(roots) => {
                // A complete review is an explicit quit. Put projects closed
                // during the review back in their original activation order.
                for root in roots {
                    Self::Activated(root.clone()).update_recent(recent);
                }
            }
            Self::Quit(_) | Self::Restored => {}
        }
    }
}

struct Event {
    change: Change,
    windows: Option<Vec<PathBuf>>,
}
fn save(store: &Store, changes: &[Event]) -> io::Result<()> {
    // Read fresh under the Store lock. Keep unrelated changes, including
    // other launches, unsaved layout flushes and pending settings writes.
    store.update(|index| {
        for Event { change, windows } in changes {
            if let Some(open) = windows {
                index.open_projects = Some(open.clone());
            }
            change.update_recent(&mut index.recent);
            match change {
                Change::Forget(path) => {
                    for open in [&mut index.open_projects, &mut index.at_quit]
                        .into_iter()
                        .flatten()
                    {
                        open.retain(|p| p != path);
                    }
                }
                Change::Quit(paths) | Change::Reviewed(paths) => {
                    index.at_quit = Some(paths.clone());
                    index.open_projects = None;
                }
                _ => {}
            }
        }
    })
}

struct Worker {
    tx: mpsc::Sender<Event>,
    failures: mpsc::Receiver<String>,
    task: thread::JoinHandle<()>,
}

/// The pre-review order belongs to this quit attempt alone. Dropping a
/// cancelled review leaves the catalog and the crash checkpoint live.
pub struct Review(Vec<PathBuf>);

pub struct Catalog {
    // Ordered by activation. The most recently used window is last.
    live: Vec<(u64, PathBuf)>,
    recent: Vec<PathBuf>,
    last: Option<PathBuf>,
    worker: Option<Worker>,
    restoring: bool,
}

impl Catalog {
    pub fn new(store: Store) -> io::Result<Self> {
        let recent = store.recent()?;
        let (tx, rx) = mpsc::channel();
        let (err, failures) = mpsc::channel();
        let task = thread::Builder::new()
            .name("workspace-catalog".into())
            .spawn(move || {
                while let Ok(next) = rx.recv() {
                    let changes: Vec<_> = std::iter::once(next)
                        .chain(rx.try_iter().take(127))
                        .collect();
                    if let Err(error) = save(&store, &changes) {
                        let _ = err.send(error.to_string());
                    }
                }
            })?;
        Ok(Self {
            live: Vec::new(),
            recent,
            last: None,
            worker: Some(Worker { tx, failures, task }),
            restoring: false,
        })
    }
    pub fn recent(&self) -> &[PathBuf] {
        &self.recent
    }
    pub fn error(&self) -> Option<String> {
        self.worker.as_ref()?.failures.try_recv().ok()
    }
    /// Do not replace a complete recovery list with the first successfully
    /// created window if the app is interrupted during restoration.
    pub fn begin_restore(&mut self) {
        if self.live.is_empty() {
            self.restoring = true;
        }
    }
    pub fn end_restore(&mut self) {
        if std::mem::take(&mut self.restoring) && (!self.live.is_empty() || self.last.is_some()) {
            self.enqueue(Change::Restored);
        }
    }
    fn window_order(&self) -> Vec<PathBuf> {
        let mut seen = std::collections::BTreeSet::new();
        let mut open: Vec<_> = self
            .live
            .iter()
            .rev()
            .filter(|(_, p)| seen.insert(p))
            .map(|(_, p)| p.clone())
            .collect();
        open.reverse();
        if open.is_empty() {
            open.extend(self.last.clone());
        }
        open
    }
    fn enqueue(&mut self, change: Change) {
        if let Some(worker) = &self.worker {
            let windows = (!self.restoring
                && !matches!(
                    change,
                    Change::Quit(_) | Change::Reviewed(_) | Change::Forget(_)
                ))
            .then(|| self.window_order());
            change.update_recent(&mut self.recent);
            let _ = worker.tx.send(Event { change, windows });
        }
    }
    /// Paths are taken strictly from canonical, successfully opened sessions.
    /// Do not resolve a replacement symlink if a project was moved meanwhile.
    pub fn opened(&mut self, id: u64, root: &Path) {
        if self.worker.is_none()
            || !root.is_absolute()
            || root.as_os_str().as_encoded_bytes().contains(&0)
        {
            return;
        }
        if self.live.iter().any(|(key, _)| *key == id) {
            self.activated(id);
            return;
        }
        self.live.push((id, root.into()));
        // The recent entry may already be last when reopening a project
        // after a clean quit. Its presence says nothing about live windows.
        self.enqueue(Change::Activated(root.into()));
    }
    pub fn activated(&mut self, id: u64) {
        if self.worker.is_none() {
            return;
        }
        let Some(index) = self.live.iter().position(|(key, _)| *key == id) else {
            return;
        };
        if index + 1 == self.live.len() && self.recent.last() == Some(&self.live[index].1) {
            return;
        }
        let entry = self.live.remove(index);
        let change = Change::Activated(entry.1.clone());
        self.live.push(entry);
        self.enqueue(change);
    }
    pub fn closed(&mut self, id: u64) {
        self.close_window(id, true);
    }
    pub fn reviewed_close(&mut self, id: u64) {
        self.close_window(id, false);
    }
    fn close_window(&mut self, id: u64, remember_last: bool) {
        if self.worker.is_none() {
            return;
        }
        let Some(index) = self.live.iter().position(|(key, _)| *key == id) else {
            return;
        };
        let (_, root) = self.live.remove(index);
        if self.live.iter().any(|(_, p)| p == &root) {
            self.enqueue(Change::Restored);
            return;
        }
        self.last = remember_last.then(|| root.clone());
        self.enqueue(Change::Closed(root));
    }
    pub fn forget(&mut self, root: &Path) -> bool {
        if self.worker.is_none()
            || self.live.iter().any(|(_, p)| p == root)
            || !self.recent.iter().any(|p| p == root)
        {
            return false;
        }
        self.enqueue(Change::Forget(root.to_path_buf()));
        true
    }
    pub fn begin_review(&self, front: Option<&Path>) -> Review {
        let mut open = self.window_order();
        if let Some(front) = front
            && let Some(i) = open.iter().position(|p| p == front)
        {
            let focused = open.remove(i);
            open.push(focused);
        }
        Review(open)
    }
    pub fn finish_review(&mut self, review: Review) -> io::Result<()> {
        if !self.restoring {
            self.enqueue(Change::Reviewed(review.0));
        }
        self.drain()
    }
    /// Explicit quits preserve live projects. Normal closes remove just the
    /// closed item and keep the last directory for a windowless quit.
    pub fn finish(&mut self, front: Option<&Path>) -> io::Result<()> {
        if self.worker.is_none() {
            return Ok(());
        }
        if let Some(front) = front
            && let Some((key, _)) = self.live.iter().find(|(_, p)| p == front)
        {
            self.activated(*key);
        }
        if !self.restoring {
            self.enqueue(Change::Quit(self.window_order()));
        }
        self.drain()
    }
    fn drain(&mut self) -> io::Result<()> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        drop(worker.tx);
        worker
            .task
            .join()
            .map_err(|_| io::Error::other("工作区记录线程已退出"))?;
        if let Some(error) = worker.failures.try_iter().last() {
            return Err(io::Error::other(error));
        }
        Ok(())
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        // On an abnormal shutdown flush completed events without inventing a
        // successful quit snapshot.
        let _ = self.drain();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{BrowserState, ViewState};
    use std::fs::{self};
    use std::os::unix::fs::symlink;

    fn projects(dir: &Path, count: usize) -> io::Result<(Store, Vec<PathBuf>)> {
        let base = dir.canonicalize()?;
        let paths = (0..count)
            .map(|n| base.join(format!("测试 {n}")))
            .collect::<Vec<_>>();
        for path in &paths {
            fs::create_dir(path)?;
        }
        Ok((Store::new(base.join("prefs")), paths))
    }

    #[test]
    fn review_abort_accept_and_interruption_keep_distinct_restoration_orders() -> io::Result<()> {
        for outcome in ["cancel", "accept", "interrupted", "cancel-no-projects"] {
            let dir = tempfile::tempdir()?;
            let (store, p) = projects(dir.path(), 4)?;
            store.record_at_quit(&p[3..])?;
            let mut catalog = Catalog::new(store.clone())?;
            for (index, root) in p[..3].iter().enumerate() {
                catalog.opened(index as u64, root);
            }
            let review = catalog.begin_review(Some(&p[1]));
            catalog.reviewed_close(1);
            // GPUI delivers the regular callback as well.
            catalog.closed(1);
            catalog.activated(0);
            let remaining = [p[2].clone(), p[0].clone()];
            assert_eq!(catalog.recent(), remaining);
            match outcome {
                "accept" => {
                    catalog.reviewed_close(0);
                    catalog.finish_review(review)?;
                    catalog.closed(2);
                    catalog.finish(None)?;
                    let expected = [p[0].clone(), p[2].clone(), p[1].clone()];
                    assert_eq!(store.restore()?, expected);
                    assert_eq!(store.recent()?, expected);
                }
                "interrupted" => {
                    drop(catalog);
                    assert_eq!(store.restore()?, remaining);
                    assert_eq!(store.open_at_quit()?, p[3..]);
                }
                "cancel-no-projects" => {
                    catalog.reviewed_close(0);
                    catalog.reviewed_close(2);
                    catalog.finish(None)?;
                    assert!(store.restore()?.is_empty());
                    assert!(store.recent()?.is_empty());
                }
                _ => {
                    catalog.finish(None)?;
                    assert_eq!(store.restore()?, remaining);
                    assert_eq!(store.recent()?, remaining);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn activation_order_survives_delayed_layout_writes() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (store, p) = projects(dir.path(), 4)?;
        let mut catalog = Catalog::new(store.clone())?;
        for (i, root) in p.iter().enumerate() {
            catalog.opened(i as u64, root);
        }
        let second = store.clone();
        let file = p[3].clone();
        let layout = thread::spawn(move || -> io::Result<()> {
            for n in 0..12 {
                second.save(&file, ViewState::default())?;
                second.save_browser(
                    &file,
                    BrowserState {
                        opened: Some(format!("文档 {n}.md").into()),
                        ..Default::default()
                    },
                )?;
            }
            Ok(())
        });
        for _ in 0..200 {
            for id in [1, 3, 0, 1, 1, 2, 2, 97] {
                catalog.activated(id);
            }
        }
        catalog.finish(Some(&p[0]))?;
        layout.join().unwrap()?;
        let ordered = [p[3].clone(), p[1].clone(), p[2].clone(), p[0].clone()];
        assert_eq!(store.restore()?, ordered);
        assert_eq!(store.recent()?, ordered);
        assert_eq!(
            store.saved_browser(&p[3])?.unwrap().opened,
            Some("文档 11.md".into())
        );
        // Window teardown following explicit application quit must not forget roots.
        for id in 0..4 {
            catalog.closed(id);
        }
        catalog.finish(None)?;
        assert_eq!(store.restore()?, ordered);
        Ok(())
    }
    #[test]
    fn abnormal_end_keeps_live_order_separate_from_last_clean_quit() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let (store, p) = projects(tmp.path(), 13)?;
        store.record_at_quit(&p[12..])?;
        {
            let mut app = Catalog::new(store.clone())?;
            for (i, path) in p.iter().take(12).enumerate() {
                app.opened(i as u64, path);
            }
            app.closed(3);
            app.activated(1);
            app.activated(0);
            app.closed(7);
            app.opened(14, &p[2]);
            app.closed(14);
        }
        let order = [2, 4, 5, 6, 8, 9, 10, 11, 1, 0].map(|i| p[i].clone());
        assert_eq!(store.restore()?, order);
        assert_eq!(store.previous_windows()?, order);
        assert_eq!(store.open_at_quit()?, p[12..]);
        assert_eq!(store.recent()?.len(), RECENT_LIMIT);
        // A second interruption while recreating windows must not shrink the set.
        let mut interrupted = Catalog::new(store.clone())?;
        interrupted.begin_restore();
        interrupted.opened(21, &order[0]);
        interrupted.finish(None)?;
        assert_eq!(store.restore()?, order);
        assert_eq!(store.open_at_quit()?, p[12..]);
        {
            let mut resumed = Catalog::new(store.clone())?;
            resumed.begin_restore();
            resumed.opened(23, &p[0]);
            resumed.opened(24, &p[1]);
            resumed.end_restore();
        }
        assert_eq!(store.restore()?, p[..2]);
        store.forget(&p[0])?;
        assert_eq!(store.restore()?, p[1..2]);
        store.record_at_quit(&[])?;
        assert!(store.restore()?.is_empty());
        assert!(store.read()?.open_projects.is_none());
        Ok(())
    }
    #[test]
    fn normal_quit_clears_checkpoint_and_crash_skips_replaced_symlinks() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let (store, p) = projects(tmp.path(), 3)?;
        store.record(&p[0])?;
        store.record_at_quit(&p[2..])?;
        {
            let mut app = Catalog::new(store.clone())?;
            app.opened(1, &p[0]);
            app.opened(2, &p[1]);
        }
        fs::rename(&p[1], tmp.path().join("parked"))?;
        symlink(&p[2], &p[1])?;
        assert_eq!(store.restore()?, p[..1]);
        assert_eq!(store.previous_windows()?, p[..1]);
        let mut app = Catalog::new(store.clone())?;
        app.opened(1, &p[0]);
        app.closed(1);
        app.finish(None)?;
        assert!(store.read()?.open_projects.is_none());
        assert_eq!(store.open_at_quit()?, p[..1]);
        assert!(store.recent()?.contains(&p[1]));
        Ok(())
    }
    #[test]
    fn recent_limit_does_not_truncate_live_windows() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (store, p) = projects(dir.path(), 12)?;
        let mut catalog = Catalog::new(store.clone())?;
        for (id, root) in p.iter().enumerate() {
            catalog.opened(id as u64, root);
        }
        assert_eq!(catalog.recent(), &p[4..]);
        catalog.activated(1);
        let mut expected = p.clone();
        let active = expected.remove(1);
        expected.push(active);
        assert_eq!(catalog.recent(), &expected[4..]);
        catalog.finish(None)?;
        assert_eq!(store.restore()?, expected);
        assert_eq!(store.recent()?, &expected[4..]);
        Ok(())
    }
    #[test]
    fn closed_projects_are_forgotten_without_losing_browser_state() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (store, p) = projects(dir.path(), 3)?;
        store.record(&p[2])?;
        let document = BrowserState {
            opened: Some("已打开.txt".into()),
            ..Default::default()
        };
        store.save_browser(&p[0], document.clone())?;
        let mut catalog = Catalog::new(store.clone())?;
        catalog.opened(1, &p[0]);
        catalog.opened(2, &p[1]);
        assert!(!catalog.forget(&p[0]));
        assert!(catalog.forget(&p[2]));
        assert!(!catalog.forget(&p[2]));
        catalog.closed(1);
        assert_eq!(catalog.recent(), &p[1..2]);
        catalog.opened(3, &p[0]);
        catalog.closed(1); // an old callback, after the same path reopened
        catalog.closed(2);
        assert_eq!(catalog.recent(), &p[0..1]);
        catalog.closed(3);
        catalog.finish(None)?;
        assert!(store.recent()?.is_empty());
        assert_eq!(store.restore()?, &p[0..1]);
        assert_eq!(store.saved_browser(&p[0])?, Some(document));
        Ok(())
    }
    #[test]
    fn replacement_symlink_is_never_entered_into_the_catalog() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (store, p) = projects(dir.path(), 3)?;
        let mut catalog = Catalog::new(store.clone())?;
        catalog.opened(1, &p[0]);
        catalog.opened(2, &p[1]);
        fs::rename(&p[0], dir.path().join("moved"))?;
        symlink(&p[2], &p[0])?;
        catalog.activated(1);
        catalog.finish(None)?;
        assert_eq!(store.restore()?, &p[1..2]);
        assert!(!store.recent()?.contains(&p[2]));
        Ok(())
    }
    #[test]
    fn missing_ordinary_and_repeated_close_events_are_harmless() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (store, p) = projects(dir.path(), 1)?;
        let mut catalog = Catalog::new(store.clone())?;
        catalog.opened(7, Path::new("../relative"));
        catalog.closed(1);
        catalog.activated(2);
        assert!(catalog.recent().is_empty());
        catalog.opened(1, &p[0]);
        catalog.opened(1, &p[0]);
        catalog.opened(2, &p[0]);
        catalog.closed(2);
        catalog.closed(2);
        assert_eq!(catalog.recent(), p);
        catalog.finish(None)?;
        assert_eq!(store.open_at_quit()?, p);
        Ok(())
    }
}
