use super::*;
use ghostty_host::{ChildShell, titles};
use splits::restore::RetainedDeck;
use std::{collections::BTreeMap, time::Instant};

type Handle = WindowHandle<Workbench>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Close {
    Tab,
    Others,
    Right,
    Window,
    Launch,
    All,
}
impl Close {
    pub(super) fn tabs(scope: page_close::Scope, n: usize) -> Self {
        match scope {
            page_close::Scope::Single if n == 1 => Self::Window,
            page_close::Scope::Single => Self::Tab,
            page_close::Scope::Others => Self::Others,
            page_close::Scope::Right => Self::Right,
        }
    }
}

// New Window and New Tab have a different redo from a closed tab. Keep
// inherited shell settings only. Never replay a script, paste, or CLI argv.
struct Recipe {
    engine: Engine,
    root: PathBuf,
    parent: Option<Handle>,
    options: Option<ChildShell>,
    fullscreen: bool,
}

pub(crate) struct Closed {
    pub(super) deck: RetainedDeck,
    placement: Option<titles::TabHistory>,
    content_size: Size<Pixels>,
    pub(super) color: u8,
    pub(super) bounds: Bounds<Pixels>,
    engine: Engine,
    root: PathBuf,
    id: WindowId,
    order: Vec<WindowId>,
    selected: bool,
}
impl Closed {
    fn capture(s: &mut Workbench, w: &mut Window, cx: &mut Context<Workbench>) -> Option<Self> {
        if s.mode != Mode::Ordinary || titles::quick_host(w) {
            return None;
        }
        // The undo entry owns only the visible tree. A split that was already
        // closed belongs to the former window's separate undo manager.
        let shell = s.shells.first()?;
        let mut deck = shell.retain_for_undo()?;
        let origins = shell
            .leaves()
            .map(|p| (p.view_identity(), p.view.focus_handle(cx)))
            .collect();
        deck.keep_finds(s.take_page_finds(origins, w, cx));
        // GPUI creates a window from the content rectangle, but reports the
        // outer frame. A transient extra title bar of rows resets Ghostty's
        // selection as soon as AppKit restores the frame.
        let bounds = w.window_bounds().get_bounds();
        let content_size = if w.is_fullscreen() || ghostty_host::fullscreen::blocks_tabs(w) {
            bounds.size
        } else {
            w.viewport_size()
        };
        Some(Self {
            deck,
            placement: None,
            content_size,
            engine: s.engine.clone(),
            root: s.session.root.clone(),
            id: w.window_handle().window_id(),
            order: Workbench::group_ids(false, w, cx),
            bounds,
            color: titles::restored_color(w, 0),
            selected: titles::selected_terminal(w),
        })
    }
}

enum Step {
    New(Handle, Recipe),
    Launch(Handle),
    Recreate(Recipe),
    Closed(Close, Vec<Closed>, Option<WindowId>),
    CloseAgain(Close, Vec<Handle>, Option<WindowId>),
}
impl Step {
    fn label(&self) -> &'static std::ffi::CStr {
        // BASIC localizes the prefix and keeps NSUndoManager's action name.
        match self {
            Self::New(_, recipe) | Self::Recreate(recipe) if recipe.parent.is_some() => c"New Tab",
            Self::Launch(_) if !language::english_enabled() => c"新建窗口",
            Self::New(..) | Self::Recreate(_) | Self::Launch(_) => c"New Window",
            Self::Closed(kind, ..) | Self::CloseAgain(kind, ..) => match kind {
                Close::Tab => c"Close Tab",
                Close::Others => c"Close Other Tabs",
                Close::Right => c"Close Tabs to the Right",
                Close::Window => c"Close Window",
                Close::Launch if !language::english_enabled() => c"新建窗口",
                Close::Launch => c"New Window",
                Close::All => c"Close All Windows",
            },
        }
    }
    fn valid(&self, windows: &[Handle]) -> bool {
        match self {
            Self::New(h, _) | Self::Launch(h) => windows.contains(h),
            Self::Recreate(_) => true,
            Self::Closed(_, tabs, _) => tabs.iter().any(|t| t.deck.available()),
            Self::CloseAgain(_, tabs, _) => tabs.iter().all(|h| windows.contains(h)),
        }
    }
}

struct Entry {
    step: Step,
    at: Instant,
    timeout: Duration,
}
impl Entry {
    fn valid(&self, now: Instant, windows: &[Handle]) -> bool {
        now.saturating_duration_since(self.at) < self.timeout && self.step.valid(windows)
    }
}

#[derive(Default)]
struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    pending: Option<Entry>,
    restoring: bool,
    latest_edit: Option<Instant>,
}
impl Global for History {}
impl History {
    fn reinstate(&mut self, entry: Entry) {
        if entry.at.elapsed() < entry.timeout {
            let at = self.undo.partition_point(|e| e.at < entry.at);
            self.undo.insert(at, entry);
        }
    }
    fn branch(&mut self) {
        self.redo.clear();
        self.latest_edit = Some(Instant::now());
    }
    fn local(&self, when: Option<Instant>, redo: bool) -> bool {
        when.is_some() && when >= self.latest(redo) && (!redo || when >= self.latest_edit)
    }
    fn publish(&self) {
        if self.pending.is_some() || self.restoring {
            titles::history_names(None, None);
        } else {
            titles::history_names(
                self.undo.last().map(|e| e.step.label()),
                self.redo.last().map(|e| e.step.label()),
            );
        }
    }
    fn latest(&self, redo: bool) -> Option<Instant> {
        let list = if redo { &self.redo } else { &self.undo };
        list.last().map(|entry| entry.at)
    }
    fn stack(&mut self, redo: bool) -> &mut Vec<Entry> {
        if redo { &mut self.redo } else { &mut self.undo }
    }
    fn prune(&mut self, now: Instant, windows: &[Handle]) {
        self.undo.retain(|e| e.valid(now, windows));
        self.redo.retain(|e| e.valid(now, windows));
        // An in-flight confirmation must never turn into an ordinary close
        // retaining a PTY just because its time limit expired mid-dialog.
        if self
            .pending
            .as_ref()
            .is_some_and(|e| !e.step.valid(windows))
        {
            self.pending = None;
        }
    }
}

fn prune(cx: &mut App) {
    if !cx.has_global::<History>() {
        return;
    }
    let handles = projects::all_windows(cx);
    let state = cx.global_mut::<History>();
    state.prune(Instant::now(), &handles);
    state.publish();
}

fn schedule(step: Step, redo: bool, fresh: bool, cx: &mut App) {
    let timeout = Duration::from_millis(ghostty_host::status::undo_timeout_ms());
    if timeout.is_zero() {
        return;
    }
    if !cx.has_global::<History>() {
        cx.set_global(History::default());
        cx.on_window_closed(|cx, _| cx.defer(prune)).detach();
        cx.on_app_quit(|cx| {
            cx.set_global(History::default());
            async {}
        })
        .detach();
    }
    let state = cx.global_mut::<History>();
    if fresh {
        titles::branch_window_history();
        state.branch();
    }
    state.stack(redo).push(Entry {
        step,
        at: Instant::now(),
        timeout,
    });
    state.publish();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(timeout).await;
        cx.update(prune);
    })
    .detach();
}

fn native_parent(h: Handle, cx: &mut App) -> Option<isize> {
    h.update(cx, |s, w, _| {
        (s.mode == Mode::Ordinary && s.modal.is_none() && !titles::quick_host(w))
            .then(|| titles::parent(w))
            .flatten()
    })
    .ok()
    .flatten()
}

pub(super) fn opened(
    root: PathBuf,
    engine: Engine,
    w: &Window,
    parent: Option<isize>,
    options: Option<ChildShell>,
    fullscreen: bool,
    cx: &mut App,
) {
    let Some(handle) = w.window_handle().downcast::<Workbench>() else {
        return;
    };
    // Resolve the old NSWindow number only after GPUI returns the parent.
    // Store a typed handle so a recycled number cannot target another window.
    cx.defer(move |cx| {
        let parent = parent.and_then(|id| {
            projects::all_windows(cx)
                .into_iter()
                .find(|&h| h != handle && native_parent(h, cx) == Some(id))
        });
        let recipe = Recipe {
            root,
            engine,
            parent,
            options,
            fullscreen,
        };
        schedule(Step::New(handle, recipe), false, true, cx);
    });
}

fn pending_for(h: WindowId, cx: &mut App) -> Option<Entry> {
    let state = cx.try_global::<History>()?;
    if matches!(&state.pending,Some(Entry{step:Step::New(target,_)|Step::Launch(target),..}) if target.window_id()==h)
    {
        cx.global_mut::<History>().pending.take()
    } else {
        None
    }
}
pub(crate) fn cancel_pending(w: &Window, cx: &mut App) {
    let id = w.window_handle().window_id();
    if !cx
        .try_global::<History>()
        .is_some_and(|s| s.pending.is_some())
    {
        return;
    }
    // Confirm also dismisses the sheet. Wait for its validation before
    // treating that dismissal as a cancellation.
    cx.defer(move |cx| {
        if let Some(entry) = pending_for(id, cx) {
            let state = cx.global_mut::<History>();
            state.reinstate(entry);
            state.publish();
        }
    });
}

// Accept a confirmed undo of New Window/Tab before dismissing the sheet.
// Unlike Close Window, this releases the process now and redoes a fresh shell.
pub(super) fn confirmed(s: &mut Workbench, w: &mut Window, cx: &mut Context<Workbench>) -> bool {
    let Some(entry) = pending_for(w.window_handle().window_id(), cx) else {
        return false;
    };
    match entry.step {
        Step::New(_, recipe) => schedule(Step::Recreate(recipe), true, false, cx),
        Step::Launch(_) => {
            let Some(tab) = Closed::capture(s, w, cx) else {
                return false;
            };
            schedule(
                Step::Closed(Close::Launch, vec![tab], None),
                true,
                false,
                cx,
            );
        }
        _ => return false,
    }
    true
}

// ProjectWorkspaceLauncher builds its window with only the primary surface.
// New Window redo restores that terminal tree, without the editor, services,
// or the extra Shell that was temporarily restored by Undo Close Tab.
pub(super) fn park_launch(s: &mut Workbench, w: &Window, cx: &mut App) -> bool {
    let Some(deck) = s.launch_surface().and_then(Deck::retain_launch) else {
        return false;
    };
    let Some(placement) = s.take_launch_placement(w) else {
        if let Some(shell) = s.launch_surface() {
            for pane in shell.leaves() {
                pane.set_parked(false);
            }
        }
        return false;
    };
    let bounds = w
        .display(cx)
        .or_else(|| cx.primary_display())
        .map(|d| d.visible_bounds())
        .unwrap_or_else(|| w.window_bounds().get_bounds());
    let id = w.window_handle().window_id();
    let tab = Closed {
        deck,
        placement: Some(placement),
        content_size: bounds.size,
        color: 0,
        bounds,
        engine: s.engine.clone(),
        root: s.session.root.clone(),
        id,
        order: vec![id],
        selected: true,
    };
    schedule(
        Step::Closed(Close::Launch, vec![tab], None),
        true,
        false,
        cx,
    );
    true
}

pub(super) fn capture(
    s: &mut Workbench,
    w: &mut Window,
    cx: &mut Context<Workbench>,
    peers: &[Handle],
    include_self: bool,
    kind: Close,
    focus: Option<WindowId>,
) {
    if ghostty_host::status::undo_timeout_ms() == 0 {
        return;
    }
    let mut tabs = Vec::new();
    if include_self && let Some(tab) = Closed::capture(s, w, cx) {
        tabs.push(tab);
    }
    for h in peers {
        if let Ok(Some(tab)) = h.update(cx, Closed::capture) {
            tabs.push(tab);
        }
    }
    if !tabs.is_empty() {
        schedule(Step::Closed(kind, tabs, focus), false, true, cx);
    }
}
impl Workbench {
    pub(crate) fn remember_terminal_close(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::Ordinary || titles::quick_host(w) {
            return;
        }
        let kind = Close::tabs(
            page_close::Scope::Single,
            Self::group_ids(false, w, cx).len(),
        );
        capture(self, w, cx, &[], true, kind, None);
    }
}

fn repeat_close(kind: Close, handles: Vec<Handle>, focus: Option<WindowId>, cx: &mut App) {
    // Redo is immediate in BASIC. Only touch the exact ordinary windows we
    // restored. A later project, quick terminal or unrelated tab stays live.
    if handles.iter().any(|h| {
        !h.update(cx, |s, w, _| {
            s.mode == Mode::Ordinary && s.modal.is_none() && !titles::quick_host(w)
        })
        .unwrap_or(false)
    }) {
        return;
    }
    let mut tabs = Vec::new();
    for h in &handles {
        if let Ok(Some(t)) = h.update(cx, Closed::capture) {
            tabs.push(t);
        }
    }
    if !tabs.is_empty() {
        schedule(Step::Closed(kind, tabs, focus), false, false, cx);
    }
    for h in handles {
        let _ = h.update(cx, |s, w, cx| s.close_authorized(w, cx));
    }
}

async fn restore(
    kind: Close,
    mut tabs: Vec<Closed>,
    focus: Option<WindowId>,
    edit: Option<Instant>,
    at: Instant,
    timeout: Duration,
    cx: &mut AsyncApp,
) {
    // AppKit finishes closing on the next run loop turn. Never detach a
    // GPUI view by hand or start a replacement process while waiting.
    for _ in 0..120 {
        if tabs.iter().all(|t| t.deck.ready()) || at.elapsed() >= timeout {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(16))
            .await;
    }
    tabs.retain_mut(|t| t.deck.reap());
    if tabs.iter().any(|t| !t.deck.ready()) {
        // A transitioning native window can still own an attachment. Keep
        // the whole action retryable for its original lifespan.
        cx.update(|cx| {
            let history = cx.global_mut::<History>();
            let entry = Entry {
                step: Step::Closed(kind, tabs, focus),
                at,
                timeout,
            };
            if kind == Close::Launch {
                history.redo.push(entry);
            } else {
                history.reinstate(entry);
            }
        });
        log::warn!("无法重新连接已关闭的终端");
        return;
    }
    tabs.sort_by_key(|t| {
        (
            t.order.first().copied(),
            t.order.iter().position(|&id| id == t.id),
        )
    });
    let mut handles = BTreeMap::new();
    let mut chosen = BTreeMap::new();
    let mut restored = Vec::new();
    for mut tab in tabs {
        let id = tab.id;
        let order = tab.order.clone();
        let index = order.iter().position(|&i| i == id).unwrap_or_default();
        let group = order[0];
        let selected = tab.selected;
        let bounds = tab.bounds;
        let session = Session::open(Some(tab.root.clone()), PathBuf::new(), None)
            .or_else(|_| Session::open(std::env::home_dir(), PathBuf::from("/"), None));
        let Ok(session) = session else {
            continue;
        };
        if let Some(history) = &mut tab.placement
            && !history.redo_launch(id)
        {
            continue;
        }
        let engine = tab.engine.clone();
        let initial_bounds = Bounds::new(bounds.origin, tab.content_size);
        let pending = cx.update(|cx| {
            open(
                session,
                Some(Initial::Reopen(
                    std::rc::Rc::new(tab.deck),
                    tab.color,
                    initial_bounds,
                )),
                engine,
                None,
                cx,
            )
        });
        let Ok(h) = pending.await else {
            continue;
        };
        let joined = cx.update(|cx| {
            if let Some(history) = tab.placement
                && cx.global::<History>().latest_edit == edit
            {
                let _ = h.update(cx, |_, w, _| history.attach(w));
            }
            let all = projects::all_windows(cx);
            let parent = order.iter().find_map(|old| {
                let handle = handles
                    .get(old)
                    .copied()
                    .or_else(|| all.iter().find(|h| h.window_id() == *old).copied())?;
                native_parent(handle, cx)
            });
            if let Some(number) = parent {
                let _ = h.update(cx, |_, w, _| titles::rejoin(w, number, index));
            }
            parent.is_some()
        });
        if selected || kind == Close::Tab || !chosen.contains_key(&group) {
            chosen.insert(group, (h, bounds, joined));
        }
        handles.insert(id, h);
        restored.push(h);
    }
    cx.update(|cx| {
        for (_, (h, bounds, joined)) in chosen {
            let _ = h.update(cx, |_, w, _| {
                if joined && matches!(kind, Close::Tab | Close::Others | Close::Right) {
                    w.activate_window();
                } else {
                    titles::finish_restore(w, bounds, None);
                }
            });
        }
        if let Some(id) = focus
            && let Some(h) = projects::all_windows(cx)
                .into_iter()
                .find(|h| h.window_id() == id)
        {
            let _ = h.update(cx, |_, w, _| w.activate_window());
        }
        if !restored.is_empty() && cx.global::<History>().latest_edit == edit {
            if kind == Close::Launch {
                schedule(Step::Launch(restored[0]), false, false, cx);
            } else {
                schedule(Step::CloseAgain(kind, restored, focus), true, false, cx);
            }
        }
    });
}

fn invoke(redo: bool, cx: &mut App) {
    prune(cx);
    let state = cx.global_mut::<History>();
    if state.restoring || state.pending.is_some() {
        return;
    }
    let Some(entry) = state.stack(redo).pop() else {
        return;
    };
    match entry.step {
        Step::New(target, _) | Step::Launch(target) => {
            let tab = matches!(&entry.step,Step::New(_,r) if r.parent.is_some());
            let launch = matches!(&entry.step, Step::Launch(_));
            state.pending = Some(entry);
            state.publish();
            let requested = target
                .update(cx, |s, w, cx| {
                    if s.mode != Mode::Ordinary || s.modal.is_some() || titles::quick_host(w) {
                        return false;
                    }
                    w.activate_window();
                    // If the restored window has since joined a group, leave
                    // its siblings untouched. A standalone window follows the
                    // usual running-process check, not the tab close sheet.
                    if tab || (launch && Workbench::group_ids(false, w, cx).len() > 1) {
                        s.request_native_tabs(page_close::Scope::Single, w, cx);
                    } else {
                        s.request_close(false, w, cx);
                    }
                    true
                })
                .unwrap_or(false);
            if !requested {
                let state = cx.global_mut::<History>();
                if let Some(entry) = state.pending.take() {
                    state.undo.push(entry);
                }
                state.publish();
            }
        }
        Step::CloseAgain(kind, handles, focus) => repeat_close(kind, handles, focus, cx),
        Step::Closed(kind, tabs, focus) => {
            let edit = state.latest_edit;
            state.restoring = true;
            state.publish();
            cx.spawn(async move |cx| {
                restore(kind, tabs, focus, edit, entry.at, entry.timeout, cx).await;
                cx.update(|cx| {
                    let state = cx.global_mut::<History>();
                    state.restoring = false;
                    state.publish();
                });
            })
            .detach();
        }
        Step::Recreate(recipe) => {
            let Ok(session) = Session::open(Some(recipe.root.clone()), PathBuf::new(), None) else {
                return;
            };
            let parent = if let Some(h) = recipe.parent
                && projects::all_windows(cx).contains(&h)
            {
                let result = h
                    .update(cx, |s, w, _| {
                        if s.mode != Mode::Ordinary || s.modal.is_some() || !allow_tab(w) {
                            return None;
                        }
                        titles::parent(w)
                    })
                    .ok()
                    .flatten();
                if result.is_none() {
                    let state = cx.global_mut::<History>();
                    state.redo.push(Entry {
                        step: Step::Recreate(recipe),
                        at: entry.at,
                        timeout: entry.timeout,
                    });
                    state.publish();
                    return;
                }
                result
            } else {
                None
            };
            let pending = open_window(
                session,
                Some(Initial::Untracked(recipe.options.clone())),
                recipe.engine.clone(),
                parent,
                recipe.fullscreen,
                cx,
            );
            cx.global_mut::<History>().restoring = true;
            cx.global::<History>().publish();
            cx.spawn(async move |cx| {
                let result = pending.await;
                cx.update(|cx| {
                    cx.global_mut::<History>().restoring = false;
                    cx.global::<History>().publish();
                    if let Ok(target) = result {
                        schedule(Step::New(target, recipe), false, false, cx);
                    }
                });
            })
            .detach();
        }
    }
}
pub(crate) fn dispatch(redo: bool, cx: &mut App) -> bool {
    if let Some(history) = cx.try_global::<History>() {
        if history.restoring || history.pending.is_some() {
            return true;
        }
        if !(if redo { &history.redo } else { &history.undo }).is_empty() {
            // Defer so the target may be the very same window as the caller.
            cx.defer(move |cx| invoke(redo, cx));
            return true;
        }
    }
    false
}

impl Workbench {
    pub(crate) fn split_edited(&self, w: &Window, cx: &mut App) {
        if self.mode == Mode::Ordinary && !titles::quick_host(w) && cx.has_global::<History>() {
            titles::branch_window_history();
            let state = cx.global_mut::<History>();
            state.branch();
            state.publish();
        }
    }
    fn split_precedes_window(&self, redo: bool, cx: &App) -> bool {
        let when = self.shells[0].undo_timestamp(redo);
        cx.try_global::<History>()
            .map_or(when.is_some(), |h| h.local(when, redo))
    }
    pub(super) fn sync_undo_menu(&self, w: &Window, cx: &App) {
        let active = |redo| self.split_precedes_window(redo, cx);
        titles::history_splits(w, active(false), active(true));
    }
    pub(crate) fn undo_terminal(
        &mut self,
        redo: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mode != Mode::Ordinary || titles::quick_host(w) {
            return (!redo && self.undo_restored_window(w, cx))
                || (redo && self.redo_restored_tab(w, cx))
                || self.undo_move(redo, w, cx);
        }
        if self.modal.is_some() {
            return false;
        }
        if self.split_precedes_window(redo, cx) && self.undo_move(redo, w, cx) {
            return true;
        }
        dispatch(redo, cx)
    }
}

#[::core::prelude::v1::test]
fn undo_and_redo_expire_individually_and_respect_the_latest_split_edit() {
    let now = Instant::now();
    let prior = now - Duration::from_secs(2);
    let later = now + Duration::from_secs(1);
    // These entries have no window dependency. The live-window path is
    // exercised separately by the PTY integration fixture.
    let entry = |at| Entry {
        step: Step::CloseAgain(Close::Window, vec![], None),
        at,
        timeout: Duration::from_secs(5),
    };
    let mut history = History {
        undo: vec![entry(prior), entry(now)],
        redo: vec![entry(prior)],
        ..Default::default()
    };
    assert!(!history.local(Some(prior), false));
    assert!(history.local(Some(later), false));
    assert!(history.local(Some(now), true));
    history.prune(now + Duration::from_secs(3), &[]);
    assert_eq!(history.undo.len(), 1);
    assert!(history.redo.is_empty());
    history.redo.push(entry(now));
    history.branch();
    assert!(history.redo.is_empty());
    assert!(!history.local(Some(prior), true));
    assert!(!history.local(None, false));
    history.prune(now + Duration::from_secs(5), &[]);
    assert!(history.undo.is_empty());
}

#[::core::prelude::v1::test]
fn last_tab_is_a_window_and_group_actions_have_distinct_menu_names() {
    use page_close::Scope;
    for (scope, n, label) in [
        (Scope::Single, 1, c"Close Window"),
        (Scope::Single, 2, c"Close Tab"),
        (Scope::Others, 2, c"Close Other Tabs"),
        (Scope::Right, 3, c"Close Tabs to the Right"),
    ] {
        let kind = Close::tabs(scope, n);
        assert_eq!(Step::Closed(kind, vec![], None).label(), label);
        assert_eq!(Step::CloseAgain(kind, vec![], None).label(), label);
    }
}
