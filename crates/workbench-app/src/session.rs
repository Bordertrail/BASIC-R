use std::time::{Duration, Instant};
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};
use workbench_services::codex::{History, Observation};
use workbench_services::files::{Baseline, recovery::Slot};
use workbench_services::workspace::{BrowserState, Store, TerminalTab, ViewState};

pub(super) struct SessionProbe {
    pub tab: usize,
    pub process: [u64; 3],
    pub directory: PathBuf,
    pub footer: Option<String>,
}
impl SessionProbe {
    pub fn accepts(&self, observed: &Self, id: &str) -> bool {
        self.tab == observed.tab
            && self.process == observed.process
            && self.directory == observed.directory
            && self.footer.as_deref().is_none_or(|visible| visible == id)
            && observed
                .footer
                .as_deref()
                .is_none_or(|visible| visible == id)
    }
}

/// Key by stable tab ids. Reordering between capture and delivery is normal.
pub(super) fn identify_sessions(
    probes: &[SessionProbe],
    budget: Duration,
) -> std::collections::HashMap<usize, String> {
    let Some(history) = History::configured() else {
        return Default::default();
    };
    let observations: Vec<_> = probes
        .iter()
        .map(|p| Observation {
            cwd: &p.directory,
            process: p.process,
            visible: p.footer.as_deref(),
        })
        .collect();
    let ids = history.identify_batch(&observations, Some(Instant::now() + budget));
    probes
        .iter()
        .zip(ids)
        .filter_map(|(p, id)| Some((p.tab, id?)))
        .collect()
}

/// Apply a single observation batch after retired sessions have been
/// released. A live or closing tab must never win a tie by iteration order.
pub(super) fn update_saved_ids(
    tabs: &mut [TerminalTab],
    probes: &[SessionProbe],
    mut lookup: impl FnMut(&SessionProbe) -> Option<String>,
) -> bool {
    let mut matches = Vec::new();
    let mut counts = std::collections::HashMap::new();
    let reserved = tabs
        .iter()
        .filter_map(|t| t.session.as_deref())
        .collect::<std::collections::HashSet<_>>();
    for p in probes {
        let Some(i) = tabs.iter().position(|t| {
            t.codex && t.session.is_none() && t.id == p.tab && t.directory == p.directory
        }) else {
            continue;
        };
        let Some(id) = lookup(p).and_then(|v| workbench_services::codex::normalize(&v)) else {
            continue;
        };
        if reserved.contains(id.as_str()) || p.footer.as_ref().is_some_and(|visible| visible != &id)
        {
            continue;
        }
        *counts.entry(id.clone()).or_insert(0usize) += 1;
        matches.push((i, id));
    }
    let mut changed = false;
    for (i, id) in matches {
        if counts[&id] == 1 {
            tabs[i].session = Some(id);
            changed = true;
        }
    }
    changed
}

pub struct Startup {
    pub commands: [String; 2],
    pub folder: workbench_services::configuration::ProjectFolder,
}

pub struct Session {
    pub root: PathBuf,
    pub state: ViewState,
    pub browser: BrowserState,
    pub notice: String,
    pub primary: Primary,
    // One-shot commands from the picker. Never serialize or replay on restoration.
    pub start_services: Option<Startup>,
    pub settings: Option<Store>,
    known: bool,
    // prepare() normalizes the in-memory launch plan before a window exists.
    // It is not a disk checkpoint until the window actually saves its layout.
    pending_launch_layout: bool,
    writer: Option<Writer>,
}

#[derive(Default)]
struct Pending {
    layout: Option<ViewState>,
    browser: Option<(BrowserState, Vec<SessionProbe>)>,
    opened: bool,
    edits: Vec<Edit>,
}

struct Edit {
    slot: Arc<Slot>,
    content: Option<(Baseline, String)>,
    retired: Vec<Arc<Slot>>,
}

impl Edit {
    fn flush(self) -> io::Result<()> {
        if let Some((original, text)) = self.content {
            self.slot.write(&original, &text)?;
        } else {
            self.slot.clear()?;
        }
        for old in self.retired {
            old.clear()?;
        }
        Ok(())
    }
}
struct Destination {
    path: PathBuf,
    store: Store,
    pending: Mutex<Option<Pending>>,
    errors: mpsc::SyncSender<String>,
}

impl Destination {
    fn flush(&self) {
        let Some(mut batch) = self.pending.lock().unwrap().take() else {
            return;
        };
        for edit in batch.edits {
            if let Err(e) = edit.flush() {
                let _ = self.errors.try_send(format!("编辑恢复记录未更新：{e}"));
            }
        }
        if batch.layout.is_none() && batch.browser.is_none() && !batch.opened {
            return;
        }
        if let Some((state, probes)) = &mut batch.browser
            && !probes.is_empty()
        {
            let ids = identify_sessions(probes, Duration::from_millis(300));
            update_saved_ids(&mut state.terminals, probes, |p| ids.get(&p.tab).cloned());
        }
        if let Err(e) = self.store.save_session(
            &self.path,
            batch.layout,
            batch.browser.map(|(state, _)| state),
            batch.opened,
        ) {
            log::warn!("workspace state: {e}");
            let _ = self.errors.try_send(format!("工作区记录未保存：{e}"));
        }
    }
}

struct Wake {
    target: Arc<Destination>,
    due: Instant,
}

struct Writer {
    target: Option<Arc<Destination>>,
    tx: Sender<Wake>,
    errors: Receiver<String>,
}

impl Writer {
    fn new(path: PathBuf, store: Store) -> io::Result<Self> {
        // One serial worker across all windows. There is at most one queued
        // wake per live destination. The queue carries no layout snapshots.
        static WRITER: Mutex<Option<Sender<Wake>>> = Mutex::new(None);
        let mut sender = WRITER.lock().unwrap();
        let tx = if let Some(tx) = sender.as_ref() {
            tx.clone()
        } else {
            let (tx, rx) = mpsc::channel::<Wake>();
            thread::Builder::new()
                .name("workspace-state".into())
                .spawn(move || {
                    for Wake { target, due } in rx {
                        // Delay from enqueue time. Simultaneous window changes
                        // share a debounce interval, even after a slow disk sync.
                        if Arc::strong_count(&target) > 1
                            && let Some(delay) = due.checked_duration_since(Instant::now())
                        {
                            thread::sleep(delay);
                        }
                        target.flush();
                    }
                })?;
            *sender = Some(tx.clone());
            tx
        };
        let (errors_tx, errors) = mpsc::sync_channel(1);
        let target = Arc::new(Destination {
            path,
            store,
            pending: Mutex::new(None),
            errors: errors_tx,
        });
        Ok(Self {
            target: Some(target),
            tx,
            errors,
        })
    }
    fn submit(&self, apply: impl FnOnce(&mut Pending)) {
        let Some(target) = self.target.as_ref() else {
            return;
        };
        let mut batch = target.pending.lock().unwrap();
        let notify = batch.is_none();
        apply(batch.get_or_insert_default());
        if notify
            && self
                .tx
                .send(Wake {
                    target: target.clone(),
                    due: Instant::now() + Duration::from_millis(12),
                })
                .is_err()
        {
            let _ = target.errors.try_send("工作区记录写入线程已停止".into());
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Only our own queued/in-flight flush holds the error sender now.
        // Disconnect is a per-window barrier, including shutdown probes.
        self.target.take();
        while self.errors.recv().is_ok() {}
    }
}

impl Session {
    pub fn editor_slot(&self, path: &std::path::Path) -> Option<Arc<Slot>> {
        self.writer.as_ref()?;
        Some(Arc::new(
            self.settings.as_ref()?.editor_slot(&self.root, path).ok()?,
        ))
    }

    pub fn checkpoint_edit(
        &self,
        slot: Arc<Slot>,
        content: Option<(Baseline, String)>,
        retired: Option<Arc<Slot>>,
    ) {
        if let Some(writer) = &self.writer {
            writer.submit(move |batch| {
                // A save, discard or another edit may race a queued write.
                // Keep only the last request for this document, in order.
                if let Some(old) = batch.edits.iter_mut().find(|e| Arc::ptr_eq(&e.slot, &slot)) {
                    old.content = content;
                    old.retired.extend(retired);
                } else {
                    batch.edits.push(Edit {
                        slot,
                        content,
                        retired: retired.into_iter().collect(),
                    });
                }
            });
        }
    }

    pub fn open(
        explicit: Option<PathBuf>,
        fallback: PathBuf,
        store: Option<Store>,
    ) -> io::Result<Self> {
        let mut notice = String::new();
        let snapshot = store.as_ref().and_then(|s| match s.snapshot() {
            Ok(snapshot) => Some(snapshot),
            Err(e) => {
                notice = format!("无法读取布局，保留原始记录：{e}");
                None
            }
        });
        let candidate = explicit
            .or_else(|| snapshot.as_ref().and_then(|s| s.last_available()))
            .unwrap_or(fallback);
        let root = candidate.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "请选择项目目录",
            ));
        }
        let mut session = Self {
            root,
            state: ViewState::default(),
            browser: BrowserState {
                service: Some(0),
                ..Default::default()
            },
            notice,
            writer: None,
            primary: Primary::Saved,
            start_services: None,
            settings: store.clone(),
            known: false,
            pending_launch_layout: false,
        };
        if let (Some(store), Some(snapshot)) = (store, snapshot) {
            let (state, browser, known) = snapshot.take_project(&session.root);
            // The previous format persisted terminal-only mode. Reopen
            // the last visible Files/Git panel at its saved ratio.
            session.state = ViewState {
                collapsed: false,
                ..state
            };
            session.known = known;
            if let Some(browser) = browser {
                session.browser = browser;
            }
            session.writer = Some(Writer::new(session.root.clone(), store)?);
        }
        Ok(session)
    }

    pub fn save_browser(&mut self, state: BrowserState) {
        if self.pending_launch_layout || self.browser != state {
            self.pending_launch_layout = false;
            if let Some(tx) = self.writer.as_ref() {
                tx.submit(|batch| batch.browser = Some((state.clone(), vec![])));
            }
            self.browser = state;
        }
    }

    pub fn save_closing_tabs(
        &mut self,
        tabs: Vec<TerminalTab>,
        selected: usize,
        probes: Vec<SessionProbe>,
    ) {
        if let Some(tx) = self.writer.as_ref()
            && (self.pending_launch_layout
                || !probes.is_empty()
                || tabs != self.browser.terminals
                || selected != self.browser.terminal)
        {
            self.pending_launch_layout = false;
            self.browser.terminals = tabs;
            self.browser.terminal = selected;
            tx.submit(|batch| batch.browser = Some((self.browser.clone(), probes)));
        }
    }

    // When there is no application-level catalog, only register a session
    // once a window has actually been constructed for it.
    pub fn record_opened(&self) {
        if let Some(tx) = self.writer.as_ref() {
            tx.submit(|batch| batch.opened = true);
        }
    }

    pub fn save(&mut self, state: ViewState) {
        if self.state != state {
            self.state = state;
            if let Some(tx) = self.writer.as_ref() {
                tx.submit(|batch| batch.layout = Some(state));
            }
        }
    }

    pub fn error(&self) -> Option<String> {
        self.writer.as_ref()?.errors.try_recv().ok()
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Primary {
    #[default]
    Saved,
    New,
    Last,
}

impl Session {
    pub fn prepare(mut self, interactive: bool, resume: Option<bool>) -> Self {
        if interactive {
            let history = workbench_services::codex::History::configured();
            let before = self.browser.terminals.clone();
            let selected = self.browser.terminal;
            self.primary = plan(
                &mut self.browser,
                &self.root,
                resume.unwrap_or(self.known),
                |path, skip| history.as_ref()?.latest(path, skip),
            );
            self.pending_launch_layout |=
                before != self.browser.terminals || selected != self.browser.terminal;
        }
        self
    }
}

fn plan(
    browser: &mut BrowserState,
    root: &std::path::Path,
    resume: bool,
    latest: impl Fn(&std::path::Path, &[String]) -> Option<String>,
) -> Primary {
    use workbench_services::workspace::TerminalTab;
    if !resume {
        browser.terminals.clear();
        browser.terminal = 0;
    }
    if browser.terminals.is_empty() {
        let session = if resume { latest(root, &[]) } else { None };
        let launch = if !resume {
            Primary::New
        } else if session.is_none() {
            Primary::Last
        } else {
            Primary::Saved
        };
        browser.terminals.push(TerminalTab {
            directory: root.to_owned(),
            codex: true,
            session,
            ..Default::default()
        });
        return launch;
    }
    let mut reserved = Vec::new();
    let mut seen = std::collections::HashSet::new();
    browser.terminals.retain(|t| seen.insert(t.id));
    for t in &mut browser.terminals {
        if !t.directory.is_dir() {
            // A saved exact session is independent of the directory fallback.
            // Keep it reserved so another unassigned tab cannot claim it.
            t.directory = root.to_owned();
        }
        t.session = t
            .session
            .as_deref()
            .and_then(workbench_services::codex::normalize)
            .filter(|id| !reserved.contains(id));
        if let Some(id) = t.session.as_ref() {
            reserved.push(id.clone())
        }
    }
    let mut missing = browser
        .terminals
        .iter_mut()
        .filter(|t| t.codex && t.session.is_none());
    if let Some(primary) = missing.next()
        && primary.id == 0
        && missing.next().is_none()
    {
        primary.session = latest(&primary.directory, &reserved).filter(|id| !reserved.contains(id));
    }
    Primary::Saved
}

#[test]
fn primary_session_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut state = BrowserState::default();
    let a = "fdd5e587-9a23-4dad-97be-5ff593ba6454";
    let b = "b1343981-0ce0-42df-8bbd-d316a9809a7d";
    assert_eq!(plan(&mut state, root, true, |_, _| None), Primary::Last);
    let mut other = state.terminals[0].clone();
    other.id = 1;
    state.terminals.push(other);
    assert_eq!(
        plan(&mut state, root, true, |_, _| panic!("ambiguous")),
        Primary::Saved
    );
    state.terminals[1].session = Some(a.to_uppercase());
    plan(&mut state, root, true, |dir, skip| {
        assert_eq!(dir, root);
        assert_eq!(skip, &[a]);
        Some(b.to_owned())
    });
    assert_eq!(state.terminals[0].session.as_deref(), Some(b));
    assert_eq!(
        plan(&mut state, root, false, |_, _| panic!("new")),
        Primary::New
    );
    assert_eq!(state.terminals.len(), 1);
    assert!(state.terminals[0].session.is_none());
    state.terminals[0].codex = false;
    plan(&mut state, root, true, |_, _| panic!("saved shell"));
    assert!(!state.terminals[0].codex)
}
#[test]
fn unavailable_directory_keeps_exact_session_reserved() {
    let root = tempfile::tempdir().unwrap();
    let id = "fdd5e587-9a23-4dad-97be-5ff593ba6454";
    let mut state = BrowserState::default();
    plan(&mut state, root.path(), false, |_, _| unreachable!());
    let mut other = state.terminals[0].clone();
    other.directory = root.path().join("已移动");
    other.id = 1;
    other.session = Some(id.to_uppercase());
    state.terminals.push(other);
    plan(&mut state, root.path(), true, |path, blocked| {
        assert_eq!(path, root.path());
        assert_eq!(blocked, &[id]);
        Some(id.into())
    });
    assert!(state.terminals[0].session.is_none());
    assert_eq!(state.terminals[1].directory, root.path());
    assert_eq!(state.terminals[1].session.as_deref(), Some(id));
    state.terminals.remove(0);
    state.terminals[0].id = 0;
    plan(&mut state, root.path(), true, |_, _| {
        panic!("must keep exact ID")
    });
    assert_eq!(state.terminals[0].session.as_deref(), Some(id));
}
#[cfg(test)]
mod tests {
    use super::*;
    use workbench_core::Layout;

    #[test]
    fn occupied_rename_destination_preserves_both_drafts() -> io::Result<()> {
        use std::{fs, path::Path};
        use workbench_services::files::Document;

        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let store = Store::new(base.join("state"));
        let root = base.join("项目");
        fs::create_dir(&root)?;
        let old = Path::new("原名.txt");
        let new = Path::new("新名.txt");
        fs::write(root.join(old), "磁盘内容")?;
        let previous = Arc::new(store.editor_slot(&root, old)?);
        previous.write(&Document::read(&root, old)?.baseline(), "原窗口😀")?;
        fs::rename(root.join(old), root.join(new))?;
        let disk = Document::read(&root, new)?;
        let other = store.editor_slot(&root, new)?;
        other.write(&disk.baseline(), "另一窗口")?;
        let edit = Edit {
            slot: Arc::new(store.editor_slot(&root, new)?),
            content: Some((disk.baseline(), "后续输入".into())),
            retired: vec![previous],
        };
        assert!(edit.flush().is_err());
        drop(other);
        let before = store.editor_slot(&root, old)?;
        let saved = before.recover(&Document::read(&root, old))?.unwrap();
        assert!(saved.conflict);
        assert_eq!(saved.text, "原窗口😀");
        let after = store.editor_slot(&root, new)?;
        assert_eq!(after.recover(&Ok(disk))?.unwrap().text, "另一窗口");
        assert!(!root.join(old).exists());
        assert_eq!(fs::read_to_string(root.join(new))?, "磁盘内容");
        Ok(())
    }

    #[test]
    fn direct_open_accepts_recent_or_saved_but_not_unrelated_projects() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let store = Store::new(base.join("preferences"));
        let root = base.join("项目");
        std::fs::create_dir(&root)?;
        let known = || -> io::Result<bool> {
            Ok(Session::open(Some(root.clone()), base.clone(), Some(store.clone()))?.known)
        };
        store.record(&base)?;
        assert!(!known()?);
        store.record(&root)?;
        assert!(known()?);
        store.forget(&root)?;
        assert!(!known()?);
        store.save_browser(&root, BrowserState::default())?;
        assert!(known()?);
        Ok(())
    }
    #[test]
    fn live_and_closing_probes_reject_stale_results_and_allow_reordering() {
        let ids = [
            "11234567-89ab-cdef-0123-456789abcdef",
            "21234567-89ab-cdef-0123-456789abcdef",
        ];
        let dir = PathBuf::from("/项目");
        let mut tabs = [1, 0].map(|id| TerminalTab {
            id,
            directory: dir.clone(),
            codex: true,
            session: None,
            note: None,
        });
        let probe = |tab: usize| SessionProbe {
            tab,
            directory: dir.clone(),
            process: [tab as u64 + 101, 40, 9],
            footer: Some(ids[tab].to_string()),
        };
        let query = [probe(0), probe(1)];
        let mut now = [probe(1), probe(0)];
        let lookup = |current: &SessionProbe| {
            let matched = &query[current.tab];
            let id = ids[current.tab];
            matched.accepts(current, id).then(|| id.to_string())
        };
        now[0].process[2] += 1;
        now[1].directory.push("新目录");
        assert!(!query[0].accepts(&now[1], ids[0]));
        assert!(!update_saved_ids(&mut tabs, &now, lookup));
        now[0] = probe(1);
        now[0].footer = Some(ids[0].into());
        now[1] = probe(0);
        now[1].tab = 1;
        assert!(!update_saved_ids(&mut tabs, &now, lookup));
        now = [probe(1), probe(0)];
        now[1].footer = None;
        assert!(update_saved_ids(&mut tabs, &now, lookup));
        assert!(!update_saved_ids(&mut tabs, &now, |_| panic!(
            "reserved tab queried"
        )));
        for t in &tabs {
            assert_eq!(t.session.as_deref(), Some(ids[t.id]));
        }
        for t in &mut tabs {
            t.session = None;
        }
        now[0].footer = None;
        assert!(!update_saved_ids(&mut tabs, &now, |_| Some(ids[0].into())));
        assert!(tabs.iter().all(|t| t.session.is_none()));
        assert!(update_saved_ids(&mut tabs, &now, |p| Some(
            ids[1 - p.tab].into()
        )));
        assert!(
            tabs.iter()
                .all(|t| t.session.as_deref() == Some(ids[1 - t.id]))
        );
    }
    #[test]
    fn closing_ids_require_matching_tab_and_unique_evidence() {
        let root = PathBuf::from("/tmp/项目");
        let id = |n| format!("b562d52c-c441-48be-820d-{n:012}");
        let mut snapshot = BrowserState {
            terminal: 9,
            terminals: [9, 4, 0, 3, 5, 6, 7, 8, 2, 11]
                .into_iter()
                .map(|n| TerminalTab {
                    id: n,
                    directory: root.clone(),
                    codex: n != 6,
                    session: (n == 0).then(|| id(0)),
                    note: None,
                })
                .collect(),
            ..Default::default()
        };
        let jobs: Vec<_> = [2, 4, 3, 9, 6, 7, 8, 5, 10, 11]
            .into_iter()
            .map(|n| SessionProbe {
                tab: n,
                directory: if n == 4 {
                    root.join("已移动")
                } else {
                    root.clone()
                },
                process: [n as u64 + 123, 4, 5],
                footer: match n {
                    8 => Some(id(1)),
                    9 => Some(id(9)),
                    _ => None,
                },
            })
            .collect();
        update_saved_ids(&mut snapshot.terminals, &jobs, |job| match job.tab {
            3 | 5 => Some(id(3)), // Ambiguous evidence across two tabs.
            2 => None,            // Expired deadline.
            7 => Some(id(0)),     // Reserved even though the tab was reordered.
            11 => Some("invalid".into()),
            4 | 6 | 10 => panic!("no metadata query for absent or mismatched tabs"),
            n => Some(id(n)),
        });
        for tab in &snapshot.terminals {
            assert_eq!(tab.session, matches!(tab.id, 0 | 9).then(|| id(tab.id)));
        }
        assert_eq!(snapshot.terminal, 9);
    }
    #[test]
    fn closing_before_the_first_turn_persists_the_normalized_launch_layout() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let store = Store::new(root.join("独立状态"));
        let id = "316fd32c-62a8-47ed-b81b-c0d69f9ef233";
        let old = BrowserState {
            terminals: vec![TerminalTab {
                id: 7,
                directory: root.join("已移除"),
                codex: true,
                session: Some(id.to_uppercase()),
                note: None,
            }],
            terminal: 7,
            ..Default::default()
        };
        for early in [false, true] {
            store.save_browser(&root, old.clone())?;
            let mut s = Session::open(Some(root.clone()), PathBuf::new(), Some(store.clone()))?
                .prepare(true, None);
            assert_eq!(s.browser.terminals[0].directory, root);
            assert_eq!(s.browser.terminals[0].session.as_deref(), Some(id));
            assert_eq!(store.browser(&root)?, old);
            let expected = s.browser.clone();
            if early {
                s.save_closing_tabs(expected.terminals.clone(), 7, vec![]);
            } else {
                s.save_browser(expected.clone());
            }
            assert!(!s.pending_launch_layout);
            drop(s);
            assert_eq!(store.browser(&root)?, expected);
        }
        Ok(())
    }
    #[test]
    fn eight_projects_close_during_a_burst_without_losing_last_changes() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let store = Store::new(base.join("state"));
        let mut sessions = Vec::new();
        for n in 0..8 {
            let root = base.join(format!("project{n}"));
            std::fs::create_dir(&root)?;
            let s = Session::open(Some(root), base.clone(), Some(store.clone()))?;
            s.record_opened();
            sessions.push(s);
        }
        for i in 0..500 {
            for (n, s) in sessions.iter_mut().enumerate() {
                s.save(ViewState {
                    collapsed: i % 2 != 0,
                    ..Default::default()
                });
                s.save_browser(BrowserState {
                    opened: Some(format!("{n}-{i}.rs").into()),
                    ..Default::default()
                });
            }
        }
        // Simulate a second window writing an unrelated field.
        store.save_background(Some(0x123456))?;
        let expected = sessions
            .iter()
            .map(|s| (s.root.clone(), s.browser.clone()))
            .collect::<Vec<_>>();
        drop(sessions);
        assert_eq!(store.background()?, Some(0x123456));
        assert_eq!(store.recent()?.len(), 8);
        for (path, expected) in expected {
            let (layout, restored, known) = store.snapshot()?.take_project(&path);
            assert!(layout.collapsed && known);
            assert_eq!(restored, Some(expected));
        }
        Ok(())
    }
    #[test]
    fn final_layout_survives_pending_browser_restore_and_writer_coalescing() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let store = Store::new(root.join("independent-state"));
        let original = BrowserState {
            opened: Some("原文件.md".into()),
            start: Some(14),
            end: Some(20),
            ..Default::default()
        };
        store.save_browser(&root, original.clone())?;
        let tabs = vec![
            TerminalTab {
                id: 8,
                directory: root.clone(),
                codex: true,
                session: Some("316fd32c-62a8-47ed-b81b-c0d69f9ef233".into()),
                note: None,
            },
            TerminalTab {
                directory: root.clone(),
                ..Default::default()
            },
        ];
        {
            let mut session =
                Session::open(Some(root.clone()), PathBuf::new(), Some(store.clone()))?;
            let mut next = original.clone();
            for n in 0..16 {
                next.scroll_y = Some(n as f64);
                session.save_browser(next.clone());
            }
            session.save_closing_tabs(tabs.clone(), 8, vec![]);
        }
        let restored = store.saved_browser(&root)?.unwrap();
        assert_eq!(restored.terminal, 8);
        assert_eq!(restored.terminals, tabs);
        assert_eq!(restored.opened, original.opened);
        assert_eq!(
            (restored.start, restored.end, restored.scroll_y),
            (Some(14), Some(20), Some(15.))
        );
        Ok(())
    }
    #[test]
    fn terminal_only_is_temporary_for_both_project_panes() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().canonicalize()?;
        let store = Store::new(base.join("prefs"));
        for git_visible in [false, true] {
            store.save(
                &base,
                ViewState {
                    layout: Layout::restored(0.4, 0.58),
                    collapsed: true,
                },
            )?;
            store.save_browser(
                &base,
                BrowserState {
                    git_visible,
                    ..Default::default()
                },
            )?;
            let session = Session::open(Some(base.clone()), base.clone(), Some(store.clone()))?;
            assert!(!session.state.collapsed);
            assert_eq!(session.state.layout, Layout::restored(0.4, 0.58));
            assert_eq!(session.browser.git_visible, git_visible);
        }
        Ok(())
    }

    #[test]
    fn restart_restores_last_gesture_and_explicit_project_wins() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().canonicalize()?;
        let one = base.join("项目 一");
        let two = base.join("项目 二");
        std::fs::create_dir(&one)?;
        std::fs::create_dir(&two)?;
        let open = |arg| Session::open(arg, base.clone(), Some(Store::new(base.join("state"))));
        let mut s = open(Some(one.clone()))?;
        s.record_opened();
        for n in 1..=50 {
            s.save(ViewState {
                layout: Layout::restored(n as f32 / 100., 0.7),
                collapsed: n % 2 == 0,
            });
        }
        let final_state = ViewState {
            collapsed: false,
            ..s.state
        };
        drop(s);
        let resumed = open(None)?;
        assert_eq!(resumed.root, one);
        assert_eq!(resumed.state, final_state);
        drop(resumed);
        let other = open(Some(two.clone()))?;
        assert_eq!(other.state, ViewState::default());
        other.record_opened();
        drop(other);
        assert_eq!(open(None)?.root, two);
        Ok(())
    }
}
