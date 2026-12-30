//! Route application quits through the editor, then through the same process
//! review for projects, native terminal tabs and the hidden quick terminal.
use super::*;
use ghostty_host::titles::{self, EditChoice};
use std::{cell::Cell, collections::BTreeMap, time::Instant};
use workbench_services::workspace::{catalog::Review, ordinary::Group};

pub(crate) fn system_probe(mode: Mode) -> bool {
    cfg!(debug_assertions)
        && ((mode == Mode::Windows
            && std::env::var("WB_CATALOG_TEST").is_ok_and(|k| k.starts_with("quit-")))
            || (mode == Mode::EditTest && std::env::var_os("WB_STRIP_TEST").is_some()))
}

// applicationShouldTerminate can arrive while GPUI has borrowed the app.
// Keep the synchronous decision independent of GPUI. The normal action
// listener drains the pending flag on its next tick.
thread_local! {
    static OPEN: Cell<usize> = const { Cell::new(0) };
    static PENDING: Cell<bool> = const { Cell::new(false) };
    static AUTHORIZED: Cell<bool> = const { Cell::new(false) };
}
pub(crate) fn watch_termination() -> bool {
    gpui_platform_macos::MacPlatform::set_termination_guard(|| {
        if AUTHORIZED.get() || OPEN.get() == 0 {
            return true;
        }
        PENDING.set(true);
        crate::quick_terminal::wake();
        false
    })
}
pub(crate) fn track_window(cx: &mut Context<Workbench>) {
    OPEN.set(OPEN.get() + 1);
    cx.on_release(|_, _| OPEN.set(OPEN.get() - 1)).detach();
}
pub(crate) fn take_system_request() -> bool {
    PENDING.replace(false)
}
pub(crate) fn authorize() {
    AUTHORIZED.set(true);
}

#[derive(Clone, PartialEq)]
pub(crate) struct Activity {
    terminals: BTreeSet<u64>,
    tools: bool,
    started: [Option<Instant>; 3],
}

impl Activity {
    pub(crate) fn read(view: &Workbench) -> Self {
        let terminals = view
            .shells
            .iter()
            .chain(&view.pages.extra)
            .flat_map(Deck::leaves)
            .chain(view.tools.service_panes())
            .filter(|p| p.busy())
            .map(Pane::attachment_id)
            .collect();
        Self {
            terminals,
            tools: view.tools.busy(),
            started: view.tools.running_since(),
        }
    }
    pub(crate) fn busy(&self) -> bool {
        self.tools || !self.terminals.is_empty()
    }
    pub(crate) fn covers(&self, current: &Self) -> bool {
        current.terminals.is_subset(&self.terminals)
            && (!current.tools || self.tools)
            && self
                .started
                .iter()
                .zip(current.started)
                .all(|(old, new)| new.is_none() || *old == new)
    }
}

#[cfg(test)]
mod tests {
    use super::Activity;
    use std::time::{Duration, Instant};

    #[test]
    fn close_confirmation_rejects_replacement_panes_and_restarted_jobs() {
        let start = Instant::now();
        let before = Activity {
            terminals: [4, 12].into(),
            tools: true,
            started: [Some(start), None, Some(start)],
        };
        assert!(before.covers(&before));
        let mut now = before.clone();
        now.terminals.remove(&4);
        now.started[2] = None;
        assert!(before.covers(&now));
        now.terminals.insert(18);
        assert!(!before.covers(&now));
        now.terminals.remove(&18);
        now.started[0] = Some(start + Duration::from_millis(1));
        assert!(!before.covers(&now));
        now.started = [None, Some(start), None];
        assert!(!before.covers(&now));
        now.started = [None; 3];
        now.tools = false;
        now.terminals.clear();
        assert!(before.covers(&now));
        assert!(!now.busy());
        assert!(!now.covers(&Activity {
            tools: true,
            ..now.clone()
        }));
    }
}

struct Before {
    catalog: Option<Review>,
    groups: Vec<Group>,
}

pub(crate) struct Request {
    op: Op,
    windows: BTreeMap<WindowId, Activity>,
    busy: Vec<WindowId>,
    front: Option<PathBuf>,
    before: Option<Before>,
}

#[derive(Default)]
struct Closing(Option<(WindowId, Request)>);
impl Global for Closing {}

pub(crate) fn install(cx: &mut App) {
    cx.set_global(Closing::default());
    cx.on_window_closed(|cx, id| {
        if cx
            .global::<Closing>()
            .0
            .as_ref()
            .is_some_and(|(expected, _)| *expected == id)
        {
            let (_, request) = cx.global_mut::<Closing>().0.take().unwrap();
            cx.defer(move |cx| request.next(cx));
        }
    })
    .detach();
}

/// Route a Dock request through the owner of the key sheet even when the
/// transient view does not implement the application Quit action.
pub(crate) fn dispatch(cx: &mut App) {
    dispatch_quit(Op::Quit, cx);
}
pub(crate) fn dispatch_alternate(cx: &mut App) {
    dispatch_quit(Op::AlternateQuit, cx);
}
fn dispatch_quit(op: Op, cx: &mut App) {
    let windows = all_windows(cx);
    let stack = cx.window_stack().unwrap_or_default();
    let owner = windows
        .iter()
        .find(|h| {
            h.update(cx, |_, w, _| {
                titles::project_focus(w) == titles::ProjectFocus::Owner
            })
            .unwrap_or(false)
        })
        .or_else(|| {
            stack
                .iter()
                .find_map(|window| windows.iter().find(|h| h.window_id() == window.window_id()))
        })
        .or_else(|| windows.first());
    if let Some(h) = owner {
        let _ = h.update(cx, |s, w, cx| {
            #[cfg(debug_assertions)]
            if s.mode == Mode::Windows {
                eprintln!(
                    "Quit dispatched review={} unsaved={} sheet={} dirty={}",
                    s.modal == Some(Modal::Review),
                    s.modal == Some(Modal::Unsaved),
                    titles::attached_sheet(w),
                    s.unsaved()
                );
            }
            activate(w, cx);
            s.act(op, w, cx);
        });
    } else if cx.windows().is_empty() || matches!(op, Op::AlternateQuit) {
        ordinary::restore::apply_quit_policy(op, cx);
        ordinary::restore::quit(cx);
    }
}

fn activate(window: &mut Window, cx: &mut App) {
    if titles::quick_host(window) {
        titles::quick_present(window, true);
    } else {
        titles::focus_project(window);
    }
    cx.activate(true);
    window.activate_window();
}

fn blocked(s: &Workbench) -> bool {
    s.modal.is_some()
        || s.git.writing
        || s.tools.config_pending
        || s.source.composing()
        || s.unsaved()
}

fn show_blocker(handle: WindowHandle<Workbench>, op: Op, cx: &mut App) {
    let _ = handle.update(cx, |s, w, cx| {
        activate(w, cx);
        if s.modal.is_some() {
            s.quit_from_sheet(op, w, cx);
            return;
        }
        if s.git.writing || s.tools.config_pending {
            s.notice = tr("窗口或运行中的任务已变化，请重新确认退出。").into();
        } else {
            s.notice = tr("退出前请先处理此项目的未保存文件").into();
            s.guard_edit(Intent::Quit(op), w, cx);
        }
        cx.notify();
    });
}

fn get(id: WindowId, cx: &App) -> Option<WindowHandle<Workbench>> {
    all_windows(cx).into_iter().find(|h| h.window_id() == id)
}

impl Workbench {
    pub(crate) fn quit_from_sheet(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.writing || self.tools.config_pending || self.editor.saving {
            return;
        }
        // Only dismiss transient navigation and read-only review. A save
        // decision or a sheet with its own editable draft must be resolved
        // by the user. Never interpret a second Quit as a confirmation.
        if !matches!(
            self.modal,
            Some(
                Modal::Finder
                    | Modal::Quick
                    | Modal::Palette
                    | Modal::Review
                    | Modal::GitPages
                    | Modal::FileHistory
                    | Modal::Symbols
                    | Modal::Projects
                    | Modal::CodexMenu
                    | Modal::Basket
                    | Modal::Draft
                    | Modal::Info
            )
        ) {
            return;
        }
        self.act(Op::Escape, w, cx);
        if self.modal.is_none() {
            self.resume_quit = Some((Instant::now(), op));
        }
    }
    pub(crate) fn request_quit(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some()
            || self.git.writing
            || self.tools.config_pending
            || cx.global::<Closing>().0.is_some()
            || self.guard_edit(Intent::Quit(op), w, cx)
        {
            return;
        }
        let host = w.window_handle().window_id();
        let mut windows = BTreeMap::from([(host, Activity::read(self))]);
        for peer in all_windows(cx)
            .into_iter()
            .filter(|h| h.window_id() != host)
        {
            let Ok(s) = peer.read(cx) else { return };
            if blocked(s) {
                show_blocker(peer, op, cx);
                return;
            }
            windows.insert(peer.window_id(), Activity::read(s));
        }
        let mut busy = windows
            .iter()
            .filter(|(_, state)| state.busy())
            .map(|(&id, _)| id)
            .collect::<Vec<_>>();
        if busy.is_empty() {
            ordinary::restore::apply_quit_policy(op, cx);
            close_all(self, cx);
            return;
        }
        let stack = cx.window_stack().unwrap_or_default();
        busy.sort_by_key(|&id| {
            (
                id != host,
                stack
                    .iter()
                    .position(|h| h.window_id() == id)
                    .unwrap_or(usize::MAX),
            )
        });
        let request = Request {
            op,
            windows,
            busy,
            front: (self.mode != Mode::Ordinary).then(|| self.session.root.clone()),
            before: None,
        };
        if request.busy.len() == 1 && request.busy[0] != host {
            cx.defer(move |cx| request.present(cx));
            return;
        }
        self.show_quit(request, w, cx);
    }
    fn show_quit(&mut self, request: Request, w: &mut Window, cx: &mut Context<Self>) {
        if blocked(self) {
            return;
        }
        activate(w, cx);
        let opened = if request.overview() {
            let title = tr("有 {} 个窗口中仍有进程在运行。要在退出前检查这些窗口吗？")
                .replace("{}", &request.busy.len().to_string());
            titles::begin_review_prompt(
                w,
                [
                    &title,
                    tr("如果跳过窗口检查，所有运行中的进程都将终止。"),
                    tr("取消"),
                    tr("检查窗口…"),
                ],
                tr("终止进程"),
            )
        } else {
            titles::begin_confirm_prompt(
                w,
                [
                    tr("退出 BASIC-R？"),
                    tr("终端内还有进程在运行。退出将终止该进程。"),
                    tr("取消"),
                    tr("终止"),
                ],
            )
        };
        if !opened {
            self.notice = tr("无法打开退出确认窗口。").into();
            cx.notify();
            return;
        }
        self.quitting = Some(request);
        self.open_modal(Modal::Quit, w, cx);
    }
    pub(crate) fn poll_quit(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some((since, op)) = self.resume_quit {
            if self.modal.is_some() || since.elapsed() >= Duration::from_secs(2) {
                self.resume_quit = None;
            } else if !titles::attached_sheet(w) {
                self.resume_quit = None;
                self.act(op, w, cx);
                return true;
            }
        }
        if self.modal != Some(Modal::Quit) {
            return false;
        }
        let Some(choice) = titles::edit_choice(w) else {
            return false;
        };
        let overview = self.quitting.as_ref().is_some_and(Request::overview);
        let action = match choice {
            EditChoice::Cancel => Op::Escape,
            EditChoice::Save if overview => Op::ReviewWindows,
            EditChoice::Save | EditChoice::Discard => Op::Confirm,
        };
        self.act(action, w, cx);
        true
    }
    pub(crate) fn answer_quit(&mut self, review: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self.quitting.take() else {
            return;
        };
        let host = w.window_handle().window_id();
        self.act(Op::Escape, w, cx);
        // GPUI does not expose the current window to handle.read during an
        // update. Recheck every window together after the handler returns.
        cx.defer(move |cx| request.respond(host, review, cx));
    }
}

impl Request {
    fn overview(&self) -> bool {
        self.before.is_none() && self.busy.len() > 1
    }
    fn present(self, cx: &mut App) {
        let Some(&id) = self.busy.first() else {
            return;
        };
        if let Some(h) = get(id, cx) {
            let _ = h.update(cx, move |s, w, cx| s.show_quit(self, w, cx));
        }
    }
    fn current(&mut self, cx: &mut App) -> bool {
        let handles = all_windows(cx);
        if handles.len() != self.windows.len()
            || cx.try_global::<Opening>().is_some_and(|g| !g.0.is_empty())
        {
            return false;
        }
        for handle in handles {
            let id = handle.window_id();
            let Some(approved) = self.windows.get(&id) else {
                return false;
            };
            let Ok(view) = handle.read(cx) else {
                return false;
            };
            if blocked(view) {
                show_blocker(handle, self.op, cx);
                return false;
            }
            let now = Activity::read(view);
            if !approved.covers(&now) {
                let _ = handle.update(cx, |s, w, cx| {
                    activate(w, cx);
                    s.notice = tr("窗口或运行中的任务已变化，请重新确认退出。").into();
                    cx.notify();
                });
                return false;
            }
            if !now.busy() {
                self.busy.retain(|&candidate| candidate != id);
            }
        }
        true
    }
    fn respond(mut self, host: WindowId, review: bool, cx: &mut App) {
        if (review && !self.overview()) || !self.current(cx) {
            return;
        }
        if review {
            let catalog = cx
                .try_global::<WorkspaceCatalog>()
                .map(|g| g.0.begin_review(self.front.as_deref()));
            self.before = Some(Before {
                catalog,
                groups: ordinary::restore::capture(cx),
            });
            return self.next(cx);
        }
        if self.before.is_none() || self.busy.is_empty() {
            return self.finish(cx);
        }
        if self.busy[0] != host {
            // The process in the reviewed window already exited. Never
            // transfer the approval to the next window.
            return self.next(cx);
        }
        self.busy.remove(0);
        if self.busy.is_empty() {
            return self.finish(cx);
        }
        let Some(handle) = get(host, cx) else {
            return;
        };
        let quick = handle
            .update(cx, |_, w, _| titles::quick_host(w))
            .unwrap_or(false);
        if quick {
            quick_terminal::save_before_quit(cx);
        }
        self.windows.remove(&host);
        let _ = handle.update(cx, move |s, w, cx| {
            if blocked(s) || cx.global::<Closing>().0.is_some() {
                return;
            }
            if cx.has_global::<WorkspaceCatalog>() {
                cx.global_mut::<WorkspaceCatalog>()
                    .0
                    .reviewed_close(host.as_u64());
            }
            cx.global_mut::<Closing>().0 = Some((host, self));
            s.close_authorized(w, cx);
        });
    }
    fn next(mut self, cx: &mut App) {
        if !self.current(cx) {
            return;
        }
        if self.busy.is_empty() {
            self.finish(cx)
        } else {
            self.present(cx)
        }
    }
    fn finish(self, cx: &mut App) {
        ordinary::restore::apply_quit_policy(self.op, cx);
        if let Some(before) = self.before {
            if let Some(snapshot) = before.catalog
                && let Err(e) = cx
                    .global_mut::<WorkspaceCatalog>()
                    .0
                    .finish_review(snapshot)
            {
                log::warn!("无法保存退出前打开的项目 {e}");
            }
            ordinary::restore::quit_with_groups(Some(before.groups), cx);
        } else {
            finish_catalog(self.front.as_deref(), cx);
            ordinary::restore::quit(cx);
        }
    }
}
