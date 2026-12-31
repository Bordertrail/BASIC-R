#[cfg(debug_assertions)]
mod port_probe;
#[cfg(debug_assertions)]
mod timeout_probe;
use super::*;
use ghostty_host::titles::ServicePrompt;
use std::{
    sync::mpsc::{Receiver, channel},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Control {
    Choose,
    Both,
    Shell,
    Start,
    Replace,
    Cancel,
    Stop,
    Restart,
    Open,
}
#[derive(Clone, Copy, PartialEq)]
enum PortPurpose {
    Start,
    ReplaceShell,
    Readiness,
    AfterExit,
}

struct PortCheck {
    result: Receiver<Result<bool, String>>,
    purpose: PortPurpose,
}
#[derive(Default)]
pub(super) struct Service {
    stopped: bool,
    shell: bool,
    started: Option<Instant>,
    stopping: Option<(Instant, bool)>,
    ready: bool,
    occupied: bool,
    probe_error: Option<String>,
    probe: Option<PortCheck>,
    last_check: Option<Instant>,
    seconds: u64,
    error: Option<String>,
    replace: bool,
    replacement_stale: bool,
}
impl Service {
    // Keep checking startup and recovery promptly. Once healthy, an inactive
    // tools page only needs a periodic check. Recompute on each poll so opening
    // the page never waits for the background interval to expire.
    fn check_due(&self, visible: bool, now: Instant) -> bool {
        let interval = Duration::from_secs(if visible || !self.ready { 1 } else { 10 });
        self.last_check
            .is_none_or(|last| now.saturating_duration_since(last) >= interval)
    }

    fn timer(&self) -> String {
        let minutes = self.seconds / 60;
        let seconds = self.seconds % 60;
        if minutes < 60 {
            format!("{minutes}:{seconds:02}")
        } else {
            format!("{}:{:02}:{seconds:02}", minutes / 60, minutes % 60)
        }
    }
    fn launch_pending(&self) -> bool {
        self.probe
            .as_ref()
            .is_some_and(|p| matches!(p.purpose, PortPurpose::Start | PortPurpose::ReplaceShell))
    }

    fn check(&mut self, url: String, purpose: PortPurpose, cx: &Context<Workbench>) {
        let (tx, rx) = channel();
        self.probe = Some(PortCheck {
            result: rx,
            purpose,
        });
        cx.background_executor()
            .spawn(async move {
                let _ = tx.send(
                    workbench_services::configuration::accepts_connections(&url)
                        .map_err(|e| e.to_string()),
                );
            })
            .detach();
    }
    fn busy(&self) -> bool {
        self.replace || self.started.is_some() || self.launch_pending()
    }
}
const ROLES: [&str; 2] = ["前端", "后端"];
impl Tools {
    pub(crate) fn running_since(&self) -> [Option<Instant>; 3] {
        [
            self.active.as_ref().map(|t| t.start),
            self.services[0].started,
            self.services[1].started,
        ]
    }
    pub(crate) fn busy(&self) -> bool {
        self.running()
            || self.services.iter().any(Service::busy)
            || self.service_panes().any(Pane::busy)
    }
    #[cfg(debug_assertions)]
    pub(crate) fn service_running(&self, i: usize) -> bool {
        self.services[i].started.is_some()
    }
    fn command(&self, i: usize) -> Option<&str> {
        if i == 0 {
            &self.commands.frontend
        } else {
            &self.commands.backend
        }
        .as_deref()
    }
    fn url(&self, i: usize) -> Option<&str> {
        let endpoints = self.commands.endpoints.as_ref()?;
        if i == 0 {
            &endpoints.frontend
        } else {
            &endpoints.backend
        }
        .as_deref()
        .filter(|u| !u.is_empty())
    }
    fn status_label(&self, i: usize) -> String {
        let s = &self.services[i];
        if let Some(error) = s.error.as_ref().or(s.probe_error.as_ref()) {
            return error.clone();
        }
        if let Some((_, restart)) = s.stopping {
            return tr(if restart {
                "正在重启…"
            } else {
                "正在停止…"
            })
            .into();
        }
        if s.started.is_some() {
            let state = if self.url(i).is_none() {
                "运行中"
            } else if s.ready {
                "可以连接"
            } else {
                "正在启动…"
            };
            return tr(state).into();
        }
        tr(if s.launch_pending() {
            "正在检查端口…"
        } else if s.occupied {
            "端口已被占用"
        } else if self.command(i).is_none() {
            "无启动命令"
        } else if s.stopped {
            "已停止"
        } else {
            "就绪"
        })
        .into()
    }
    pub(super) fn reconcile_services(&mut self, next: &Commands) {
        for (i, (before, after)) in self.commands.pair().iter().zip(next.pair()).enumerate() {
            let url = next.endpoints.as_ref().and_then(|ep| {
                if i == 0 {
                    ep.frontend.as_deref()
                } else {
                    ep.backend.as_deref()
                }
            });
            let changed_urls = self.url(i) != url;
            let service = &mut self.services[i];
            if before != &after && service.started.is_none() {
                service.stopped = false;
            }
            if changed_urls || before != &after {
                // A pending start must never run a newly substituted command.
                service.replacement_stale = service.replace;
                service.probe = None;
                service.ready = false;
                service.occupied = false;
                service.probe_error = None;
                service.last_check = None;
                service.error = None;
                if let Some((_, restart)) = &mut service.stopping {
                    *restart = false;
                }
            }
        }
    }
    fn sidebar_label(&self, i: usize) -> String {
        let s = &self.services[i];
        if s.started.is_some()
            && s.stopping.is_none()
            && let Some(raw) = self.url(i)
            && let Ok(url) = workbench_services::configuration::endpoint(raw)
            && let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default())
        {
            return format!("{host}:{port}");
        }
        self.status_label(i)
    }
    fn can_start(&self, i: usize) -> bool {
        let s = &self.services[i];
        self.command(i).is_some()
            && !self.loading
            && !s.replace
            && s.started.is_none()
            && !s.launch_pending()
    }
    pub(crate) fn running_services(&self) -> usize {
        self.services
            .iter()
            .filter(|s| s.started.is_some() && s.stopping.is_none())
            .count()
    }
    pub(crate) fn sync_visibility(&mut self) {
        if self.visible && self.tasks_visible && self.archive.is_none() {
            self.show_selected_output();
        }
        self.tree
            .show(self.visible && !self.tasks_visible, self.role);
    }
    pub(crate) fn displayed_role(&self) -> Option<usize> {
        self.tree.filter(self.role)
    }
    pub(crate) fn deck(&self) -> Option<&Deck> {
        if !self.visible || self.tasks_visible {
            return None;
        }
        self.tree.displayed(self.role)
    }
    pub(crate) fn deck_mut(&mut self) -> Option<&mut Deck> {
        if !self.visible || self.tasks_visible {
            return None;
        }
        self.tree.displayed_mut(self.role)
    }
    pub(crate) fn poll_titles(&mut self) -> bool {
        self.tree.raw_mut().is_some_and(Deck::poll_titles)
    }
    pub(crate) fn service_panes(&self) -> impl Iterator<Item = &Pane> {
        self.tree.panes()
    }
    pub(crate) fn service_target(&self, w: &Window, cx: &App) -> Option<&Pane> {
        let deck = self.deck()?;
        if self.displayed_role().is_some() {
            return Some(deck);
        }
        Some(deck.focused_pane(w, cx).unwrap_or(deck))
    }
}
impl Workbench {
    pub(crate) fn focus_service_leaf(
        &mut self,
        focus: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(role) = self.tools.tree.role_for_focus(focus, cx) else {
            return false;
        };
        self.select_page(1, w, cx);
        if !self.tools.visible {
            return false;
        }
        self.tools.tasks_visible = false;
        self.tools.role = role;
        self.tools.tree.raw_mut().unwrap().select_focus(focus, cx);
        self.tools.sync_visibility();
        self.focus_page_target(focus.clone(), w, cx);
        w.activate_window();
        self.remember_files();
        cx.notify();
        true
    }

    fn detach_service_leaf(
        &mut self,
        id: usize,
        restore: bool,
        undoable: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.tools.tree.pane(id) else {
            return;
        };
        let old = pane.view.focus_handle(cx);
        let searching = self.search_origin.as_ref() == Some(&old);
        let search_focused = self.search.view.focus_handle(cx).is_focused(w);
        let focused = old.is_focused(w) || searching && search_focused;
        if searching && (!undoable || self.tools.tree.role_of(id).is_some()) {
            self.end_active_find();
        }
        self.tools.tree.remove(id, undoable);
        // When the last independent shell exits, the selected service filter
        // takes effect again. Its sibling may still own the keyboard or Find.
        let hidden_focus = self.tools.displayed_role().is_some_and(|role| {
            self.tools.tree.get(1 - role).is_some_and(|other| {
                let focus = other.view.focus_handle(cx);
                focus.is_focused(w) || search_focused && self.search_origin.as_ref() == Some(&focus)
            })
        });
        self.tools.sync_visibility();
        if (focused || restore || hidden_focus)
            && self.modal.is_none()
            && self.tools.visible
            && !self.tools.tasks_visible
        {
            let target = self.tools.service_target(w, cx).unwrap_or(&self.tools.view);
            self.focus_page_target(target.view.focus_handle(cx), w, cx);
        }
        cx.notify();
    }

    pub(crate) fn close_service(
        &mut self,
        confirmed: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tools.deck().is_none() {
            return false;
        }
        let Some(id) = self.tools.tree.focused(w, cx) else {
            return false;
        };
        let pane = self.tools.tree.pane(id).unwrap();
        let role = self.tools.tree.role_of(id);
        let busy = pane.busy() || role.is_none_or(|i| self.tools.services[i].busy());
        if !confirmed && !pane.exited() && busy {
            self.open_modal(Modal::CloseSplit(pane.view.focus_handle(cx)), w, cx);
        } else {
            if let Some(i) = role {
                self.tools.services[i] = Service {
                    stopped: self.tools.services[i].stopped,
                    ..Default::default()
                };
            }
            self.detach_service_leaf(id, true, !pane.exited(), w, cx);
        }
        true
    }
    fn start_checked_service(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let s = &mut self.tools.services[i];
        if s.shell
            && self
                .tools
                .tree
                .get(i)
                .is_some_and(|p| !p.exited() && p.busy())
        {
            s.replacement_stale = false;
            s.replace = self
                .tools
                .tree
                .get(i)
                .is_some_and(|p| p.service_prompt(w, ServicePrompt::Begin).is_none());
        } else {
            self.attach_service(i, false, w, cx);
        }
    }
    fn attach_service(&mut self, i: usize, shell: bool, w: &mut Window, cx: &mut Context<Self>) {
        let pane = if shell {
            self.engine.shell(w, cx)
        } else {
            let Some(script) = self.tools.command(i) else {
                return;
            };
            self.engine.service(script, w, cx)
        };
        let Some(pane) = pane else {
            self.tools.services[i].error = Some(
                tr(if shell {
                    "无法打开 Shell。"
                } else {
                    "无法启动服务。"
                })
                .into(),
            );
            return;
        };
        pane.mark_service();
        terminals::configure(&pane);
        let visible = self.tools.visible
            && !self.tools.tasks_visible
            && self.tools.displayed_role().is_none_or(|r| r == i);
        let previous = self.tools.tree.get(i).map(|p| p.view.focus_handle(cx));
        let replacing_search = previous.is_some() && previous == self.search_origin;
        let transfer = previous.as_ref().map_or(shell, |old| old.is_focused(w))
            || replacing_search && self.search.view.focus_handle(cx).is_focused(w);
        // An asynchronous port check can complete while the user is typing in
        // another terminal, including in that terminal's find field.
        if replacing_search {
            self.clear_find();
        }
        let focus = visible && transfer && self.modal.is_none();
        self.tools.tree.insert(i, pane, focus);
        self.tools.sync_visibility();
        if focus {
            let target = self.tools.tree.get(i).unwrap().view.focus_handle(cx);
            self.focus_page_target(target, w, cx);
        }
        self.tools.services[i] = Service {
            started: (!shell).then(Instant::now),
            shell,
            ..Default::default()
        };
    }
    pub(super) fn service_action(
        &mut self,
        i: usize,
        action: Control,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Control::*;
        let url = self.tools.url(i).map(String::from);
        let configured = self.tools.command(i).is_some();
        let s = &mut self.tools.services[i];
        match action {
            Choose | Both => {
                self.tools.role = (action == Choose).then_some(i);
                self.tools.tasks_visible = false;
                self.tools.tree.select(self.tools.role);
                self.tools.sync_visibility();
                let target = self.tools.deck().map_or(&self.tools.view, |d| &**d);
                self.focus_page_target(target.view.focus_handle(cx), w, cx);
            }
            Open if s.started.is_some() && s.ready && s.stopping.is_none() => {
                if let Some(url) = url {
                    cx.open_url(&url)
                }
            }
            Shell if self.tools.tree.get(i).is_none() && !s.launch_pending() => {
                self.attach_service(i, true, w, cx)
            }
            Cancel => s.replace = false,
            Start | Replace
                if configured
                    && !self.tools.loading
                    && s.started.is_none()
                    && !s.launch_pending() =>
            {
                if (action == Replace) != s.replace {
                    return;
                }
                s.replace = false;
                s.error = None;
                s.probe_error = None;
                s.occupied = false;
                // The listener can change while the user considers replacing a busy shell.
                if let Some(url) = url {
                    let purpose = if action == Replace {
                        PortPurpose::ReplaceShell
                    } else {
                        PortPurpose::Start
                    };
                    s.check(url, purpose, cx)
                } else if action == Replace {
                    self.attach_service(i, false, w, cx)
                } else {
                    self.start_checked_service(i, w, cx)
                }
            }
            Stop | Restart
                if s.started.is_some()
                    && s.stopping.is_none()
                    && (action == Stop || configured) =>
            {
                s.error = None;
                match self.tools.tree.get(i) {
                    Some(p) if !p.exited() && p.locked() => {
                        s.error = Some(tr("请关闭只读模式后再停止服务。").into())
                    }
                    Some(p) if p.exited() || p.interrupt_service() => {
                        s.probe = None;
                        s.probe_error = None;
                        s.ready = false;
                        s.stopping = Some((Instant::now(), action == Restart))
                    }
                    _ => s.error = Some(tr("无法中断服务。").into()),
                }
            }
            _ => {}
        }
        cx.notify();
    }
    pub(super) fn poll_services(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.tools.tree.expired() {
            self.detach_service_leaf(id, false, false, w, cx);
        }
        for i in 0..2 {
            let s = &mut self.tools.services[i];
            if s.replace {
                if let Some(approved) = self
                    .tools
                    .tree
                    .get(i)
                    .and_then(|p| p.service_prompt(w, ServicePrompt::Poll))
                {
                    let valid = approved && !s.replacement_stale && !self.tools.loading;
                    self.service_action(
                        i,
                        if valid {
                            Control::Replace
                        } else {
                            Control::Cancel
                        },
                        w,
                        cx,
                    );
                }
                continue;
            }
            if s.shell && self.tools.tree.get(i).is_some_and(Pane::exited) {
                // A service that was run explicitly retains its output until
                // closed. An interactive shell that exited frees its slot.
                let id = self.tools.tree.id(i).unwrap();
                s.shell = false;
                self.detach_service_leaf(id, false, false, w, cx);
                continue;
            }
            if s.started.is_some() && self.tools.tree.get(i).is_some_and(Pane::exited) {
                s.started = None;
                s.stopped = true;
                s.probe = None;
                s.ready = false;
                s.probe_error = None;
                s.error = None;
                if s.stopping.take().is_some_and(|v| v.1) {
                    self.service_action(i, Control::Start, w, cx)
                } else if let Some(url) = self.tools.url(i).map(String::from) {
                    // A child or another process may still own the port. Never
                    // infer ownership from the listener or signal it by port.
                    self.tools.services[i].check(url, PortPurpose::AfterExit, cx)
                }
                cx.notify();
                continue;
            }
            if let Some(result) = s.probe.as_ref().and_then(|v| match v.result.try_recv() {
                Ok(value) => Some(value),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err(tr("无法检查端口。").into()))
                }
            }) {
                let before = (s.ready, s.occupied, s.probe_error.clone());
                let purpose = s.probe.take().unwrap().purpose;
                s.last_check = Some(Instant::now());
                s.probe_error = None;
                match result {
                    Err(error) => {
                        s.ready = false;
                        s.probe_error = Some(error);
                    }
                    Ok(listening) if purpose == PortPurpose::AfterExit => {
                        s.occupied = listening;
                    }
                    Ok(listening) if purpose == PortPurpose::Readiness => {
                        s.ready = listening && s.started.is_some();
                    }
                    Ok(true) => s.occupied = true,
                    Ok(false) => {
                        if purpose == PortPurpose::ReplaceShell {
                            if s.shell
                                && !self.tools.loading
                                && self.tools.tree.get(i).is_some_and(|p| !p.exited())
                            {
                                self.attach_service(i, false, w, cx);
                            }
                        } else if !self.tools.loading {
                            self.start_checked_service(i, w, cx);
                        }
                        cx.notify();
                        continue;
                    }
                }
                if matches!(purpose, PortPurpose::Start | PortPurpose::ReplaceShell)
                    || before != (s.ready, s.occupied, s.probe_error.clone())
                {
                    cx.notify();
                }
            }
            let Some(start) = s.started else {
                // Clear stale "port occupied" once a delayed listener exits.
                // This background result cannot authorize a launch.
                if s.stopped
                    && s.occupied
                    && self.tools.visible
                    && w.is_window_active()
                    && s.probe.is_none()
                    && s.check_due(true, Instant::now())
                    && let Some(url) = self.tools.url(i).map(String::from)
                {
                    self.tools.services[i].check(url, PortPurpose::AfterExit, cx);
                }
                continue;
            };
            if s.seconds != start.elapsed().as_secs() {
                s.seconds = start.elapsed().as_secs();
                if self.tools.visible {
                    cx.notify()
                }
            }
            if let Some((time, _)) = s.stopping {
                if time.elapsed() >= Duration::from_secs(30) {
                    s.stopping = None;
                    s.error = Some(tr("终端发出中断信号后，服务仍在运行。").into());
                    cx.notify()
                }
            } else if w.is_window_active()
                && s.probe.is_none()
                && s.check_due(self.tools.visible, Instant::now())
                && let Some(url) = self.tools.url(i).map(String::from)
            {
                self.tools.services[i].check(url, PortPurpose::Readiness, cx)
            }
        }
    }
}
impl Workbench {
    pub(super) fn service_list(&self, cx: &Context<Self>) -> Div {
        let t = &self.tools;
        let accent = terminals::project_accent();
        let row_line = fonts::interface_height(cx);
        let mut list = div().line_height(px(row_line)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .mb(px(4.))
                .p(px(8.))
                .child(crate::tr("服务"))
                .child(count_badge(ROLES.len(), cx))
                .child(div().flex_1())
                .child(
                    div()
                        .control_id("services-both")
                        .role(gpui::Role::Button)
                        .aria_label(tr("分屏显示全部服务"))
                        .aria_description(tr("分屏显示全部服务"))
                        .cursor_pointer()
                        .native_help(tr("分屏显示全部服务").to_owned())
                        .child(chrome::icon(
                            "rectangle.split.1x2",
                            if !t.tasks_visible && t.displayed_role().is_none() {
                                ghostty_host::system_accent()
                            } else {
                                chrome::muted()
                            },
                            14,
                        ))
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.task_action(Action::Service(0, Control::Both), w, cx)
                        })),
                ),
        );
        for (i, title) in ROLES.into_iter().enumerate() {
            let selected = !t.tasks_visible && t.displayed_role() == Some(i);
            let enabled = t.can_start(i);
            let status = t.sidebar_label(i);
            let separator = if language::english_enabled() {
                ", "
            } else {
                "、"
            };
            let service = &t.services[i];
            let running = service.started.is_some() && service.stopping.is_none();
            let indicator = if service.error.is_some() {
                self.git_removed()
            } else if running {
                rgb(MINT)
            } else {
                theme::rule()
            };
            let (symbol, color, help) = if i == 0 {
                ("globe", 0xc6a3f8, "启动前端")
            } else {
                ("server.rack", accent, "启动后端")
            };
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .rounded(px(7.))
                    .mb(px(4.))
                    .relative()
                    .when(selected, |d| {
                        d.bg(rgb(accent).opacity(0.14))
                            .child(selection_bar(rgb(accent)))
                    })
                    .child(
                        div()
                            .control_row("role", i)
                            .aria_selected(selected)
                            .role(gpui::Role::Button)
                            .aria_label(format!("{}{separator}{status}", tr(title)))
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(10.))
                            .p(px(10.))
                            .cursor_pointer()
                            .when_some(t.command(i), |d, cmd| {
                                d.aria_description(cmd.to_owned())
                                    .native_help(cmd.to_owned())
                            })
                            .child(
                                div()
                                    .w(px(18.))
                                    .flex_none()
                                    .flex()
                                    .justify_center()
                                    .child(chrome::icon(symbol, color, 13).size(px(16.))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .when(selected, |d| d.text_color(rgb(accent)))
                                            .child(tr(title)),
                                    )
                                    .child(
                                        fonts::caption(div(), cx)
                                            .line_height(px((row_line - 2.).max(10.)))
                                            .text_color(theme::foreground(DIM))
                                            .truncate()
                                            .child(status),
                                    ),
                            )
                            .child(div().size(px(7.)).flex_none().rounded_full().bg(indicator))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.task_action(Action::Service(i, Control::Choose), w, cx)
                            })),
                    )
                    .child(
                        div()
                            .control_row("sidebar-start", i)
                            .role(gpui::Role::Button)
                            .aria_label(tr(help))
                            .aria_description(tr(help))
                            .aria_disabled(!enabled)
                            .size(px(26.))
                            .mr(px(8.))
                            .rounded(px(6.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .native_help(tr(help).to_owned())
                            .child(
                                chrome::icon(
                                    "play.fill",
                                    if enabled { 0x34c759 } else { chrome::muted() },
                                    12,
                                )
                                .size(px(12.)),
                            )
                            .when(!enabled, |d| d.opacity(0.35))
                            .when(enabled, |d| {
                                d.cursor_pointer().bg(rgb(0x34c759).opacity(0.12)).on_click(
                                    cx.listener(move |s, _, w, cx| {
                                        s.task_action(Action::Service(i, Control::Start), w, cx)
                                    }),
                                )
                            }),
                    ),
            );
        }
        list
    }
    pub(crate) fn service_toolbar(&self, i: usize, cx: &Context<Self>) -> Div {
        use Control::*;
        let t = &self.tools;
        let title = ROLES[i];
        let mut console = div()
            .flex()
            .flex_col()
            .flex_none()
            .min_w_0()
            // The console tracks a fallback focus for empty services. Its
            // mouse-down default would blur the terminal or Find before the
            // button click can transfer focus to the replacement process.
            .on_mouse_down(gpui::MouseButton::Left, |_, w, _| w.prevent_default())
            .overflow_hidden();
        let s = &t.services[i];
        let ink = theme::foreground(INK);
        let blue = rgb(0x91baff);
        let running = s.started.is_some() && s.stopping.is_none();
        let can_open = running && s.ready && t.url(i).is_some();
        let btn = |action: Control, enabled: bool| {
            let (id, label, icon, size, tip) = match action {
                Shell => (
                    "open-shell",
                    "打开 Shell",
                    "terminal",
                    17.,
                    "在项目文件夹打开 Shell",
                ),
                Open => ("open-url", "", "arrow.up.right.square", 14., ""),
                Start => ("run-service", "启动", "play.fill", 11., "运行已配置的命令"),
                Restart => (
                    "restart-service",
                    "重启",
                    "arrow.clockwise",
                    12.5,
                    "重启正在运行的命令",
                ),
                Stop => (
                    "stop-service",
                    "停止",
                    "stop.fill",
                    13.,
                    "停止正在运行的命令",
                ),
                Cancel | Replace | Choose | Both => unreachable!(),
            };
            let primary = action == Start;
            // Keep the text advance independent of the symbol's alignment
            // rect. The filled play glyph sits lower than the outlined icons.
            let symbol_size = match action {
                Stop => size - 1.,
                Restart => size,
                _ => size + 0.5,
            };
            let color = if primary { rgb(0x0f1726) } else { ink };
            let help = if action == Open {
                t.url(i).unwrap_or_default().to_owned()
            } else {
                tr(tip).to_owned()
            };
            div()
                .control_row(id, i)
                .role(gpui::Role::Button)
                .aria_disabled(!enabled)
                .aria_description(help.clone())
                .aria_label(if action == Open {
                    tr("打开服务页面")
                } else {
                    crate::language::service_button(label)
                })
                .flex()
                .flex_none()
                .gap(px(8.))
                .items_center()
                .justify_center()
                .relative()
                .group("service-action")
                .px(px(10.))
                .h(px(29.))
                .rounded(px(6.))
                .text_color(color)
                .bg(if primary { blue } else { ink.opacity(0.04) })
                .native_help(help)
                // ProjectActionStyle centers its 1 pt stroke on the edge.
                // Keep the overlay outside layout and the button hit box.
                .child(
                    div()
                        .absolute()
                        .top(px(-0.5))
                        .bottom(px(-0.5))
                        .left(px(-0.5))
                        .right(px(-0.5))
                        .rounded(px(6.5))
                        .border_1()
                        .border_color(ink.opacity(0.13))
                        .when(enabled, |d| {
                            d.group_hover("service-action", |d| d.border_color(blue))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .w(px(size))
                        .when(action == Stop, |d| d.justify_center())
                        .child(
                            chrome::icon(icon, u32::from(color) >> 8, 12)
                                .size(px(symbol_size))
                                .when(primary, |d| d.relative().top(px(-1.))),
                        ),
                )
                .when(!label.is_empty(), |d| {
                    d.child(crate::language::service_button(label))
                })
                .when(!enabled, |d| d.opacity(0.42))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(|d| d.bg(if primary { blue } else { ink.opacity(0.11) }))
                        .active(|d| d.opacity(0.65))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.task_action(Action::Service(i, action), w, cx)
                        }))
                })
        };
        let command = t.command(i);
        let role_icon = if i == 0 {
            chrome::icon("globe", 0xc6a3f8, 12).size(px(14.))
        } else {
            chrome::icon("server.rack", 0x91baff, 12).size(px(14.))
        };
        let mut bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .text_size(px(12.))
            .map(|d| fonts::apply(d, cx, 0))
            .bg(ink.opacity(0.045))
            .child(role_icon)
            .child(
                div()
                    .id(("service-role", i))
                    .flex_none()
                    .text_size(px(14.))
                    .map(|d| fonts::apply(d, cx, 0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when_some(command, |d, c| d.native_help(c.to_owned()))
                    .child(tr(title)),
            );
        if let Some(message) = s.error.as_ref().or(s.probe_error.as_ref()) {
            bar = bar.child(
                div()
                    .id(("service-error", i))
                    .min_w_0()
                    .truncate()
                    .text_color(theme::foreground(0xf29a97))
                    .native_help(message.clone())
                    .child(message.clone()),
            );
        } else {
            let mint = rgb(0x78dcbb);
            let tone = if running {
                mint
            } else {
                theme::foreground(DIM)
            };
            let help = command.unwrap_or(tr("请在项目工具中生成启动命令。"));
            bar = bar.child(
                div()
                    .id(("service-state", i))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded_full()
                    .text_color(tone)
                    .native_help(help.to_owned())
                    .when(running, |d| d.bg(mint.opacity(0.10)))
                    .child(div().flex_none().size(px(6.)).rounded_full().bg(tone))
                    .child(div().min_w_0().truncate().child(t.status_label(i))),
            );
        }
        if running {
            bar = bar.child(
                div()
                    .flex_none()
                    .text_color(theme::foreground(DIM))
                    .font_features(gpui::FontFeatures(std::sync::Arc::new(vec![(
                        "tnum".into(),
                        1,
                    )])))
                    .child(s.timer()),
            );
        }
        bar = bar.child(div().flex_1());
        if t.url(i).is_some() {
            bar = bar.child(btn(Open, can_open));
        }
        if t.tree.get(i).is_none() {
            bar = bar.child(btn(Shell, !s.launch_pending()));
        }
        if running {
            bar = bar
                .child(btn(Restart, command.is_some()))
                .child(btn(Stop, true));
        } else {
            bar = bar.child(btn(Start, t.can_start(i)));
        }
        console = console.child(bar);
        if let Some(command) = command {
            // ProjectWorkspaceService uses the system caption until the user
            // chooses an interface font. Keep the command row independent of
            // the parent terminal's line height.
            let custom = cx.global::<fonts::Typography>().0.0[0] != Default::default();
            let line = if custom {
                (fonts::interface_height(cx) - 2.).max(10.)
            } else {
                13.
            };
            console = console.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(6.))
                    .line_height(px(line))
                    .map(|d| {
                        if custom {
                            fonts::interface_caption(d, cx)
                        } else {
                            d.text_size(px(10.))
                        }
                    })
                    .child(chrome::icon("chevron.right", 0x34c759, 11).size(px(8.)))
                    .child(
                        div()
                            .id(("service-command", i))
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_ellipsis_middle()
                            .native_help(command.to_owned())
                            .child(command.to_owned()),
                    )
                    .when_some(t.url(i), |d, url| {
                        d.child(
                            div()
                                .id(("service-link", i))
                                .role(gpui::Role::Button)
                                .aria_label(url.to_owned())
                                .aria_disabled(!can_open)
                                .min_w_0()
                                .truncate()
                                .text_color(rgb(ghostty_host::system_accent()))
                                .when(!can_open, |d| d.opacity(0.42))
                                .when(can_open, |d| {
                                    d.cursor_pointer().on_click(cx.listener(move |s, _, w, cx| {
                                        s.task_action(Action::Service(i, Open), w, cx)
                                    }))
                                })
                                .child(url.to_owned()),
                        )
                    }),
            );
        }
        console
    }
    pub(super) fn service_console(&self, cx: &Context<Self>) -> Div {
        let t = &self.tools;
        // The task log and this console are mutually exclusive. Keep the
        // fallback focus in the dispatch tree even after the first service
        // starts. Its asynchronous launch must not steal terminal focus.
        let mut console = Self::panel()
            .flex_1()
            .track_focus(&t.view.view.focus_handle(cx));
        // An unstarted service has a toolbar above the tree. A started
        // service travels with its terminal when a leaf is moved or zoomed.
        for i in 0..ROLES.len() {
            if t.displayed_role().is_none_or(|selected| selected == i) && t.tree.get(i).is_none() {
                console = console.child(self.service_toolbar(i, cx));
            }
        }
        if let Some(deck) = t.deck() {
            console = console.child(self.split_view(deck, cx));
        } else {
            console = console.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .line_height(px(fonts::interface_height(cx)))
                    .text_color(theme::foreground(DIM))
                    .child(
                        chrome::icon("terminal", u32::from(theme::foreground(INK)) >> 8, 26)
                            .my(px(5.)),
                    )
                    .child(tr("请在上方启动服务或打开 Shell。")),
            );
        }
        console
    }
    pub(super) fn service_summary(&self) -> Div {
        let count = self.tools.running_services();
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .text_color(theme::foreground(DIM))
            .child(div().size(px(7.)).rounded_full().bg(if count > 0 {
                rgb(self.git_added())
            } else {
                theme::rule()
            }))
            .child(format!("{count} / 2 {}", tr("个服务运行中")))
    }
}

impl Tools {
    #[cfg(debug_assertions)]
    pub(crate) fn check_services(&self) -> bool {
        self.tree
            .get(0)
            .is_some_and(|p| !p.exited() && p.probe(c"前端READY", c"后端READY", false))
            && self
                .tree
                .get(1)
                .is_some_and(|p| !p.exited() && p.probe(c"后端READY", c"前端READY", false))
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn managed_fixture(
        session: &Session,
        engine: &Engine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pane {
        let config = session.root.join(".git/managed-test.conf");
        std::fs::write(
            &config,
            "initial-command = /bin/cat\ninput = raw:WB-LOGIN-INPUT\\n\n",
        )
        .unwrap();
        engine
            .update_style(&Default::default(), None, Some(&config))
            .expect("managed fixture config");
        // The first PTY must run the requested command even with initial-command.
        // Capture actual stdin so a replayed line cannot hide behind terminal echo.
        engine
            .service(
                r#"test -f 编辑.txt && /bin/pwd -P > .git/service-cwd && test -z "$GHOSTTY_QUICK_TERMINAL$WORKBENCH_CLI$WORKBENCH_PROJECT" && echo SERVICE > .git/service-ok && exec /bin/cat > .git/service-input"#,
                window,
                cx,
            )
            .expect("managed service")
    }

    pub(crate) fn managed_check(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        use std::os::unix::fs::PermissionsExt;
        let dir = self.session.root.join(".git");
        if step == 1 {
            eprintln!("Managed invalid_cwd={}", self.engine.fixture_invalid_cwd());
            let path = dir.join("managed probe");
            std::fs::write(
                &path,
                r#"#!/bin/sh
test -f 编辑.txt && test -z "$GHOSTTY_QUICK_TERMINAL$WORKBENCH_CLI$WORKBENCH_PROJECT" || exit 91
while test "$#" -gt 1; do
    if test "$1" = --cd && test "$2" = "$(/bin/pwd -P)"; then
        echo CODEX > .git/codex-ok
        exec /bin/cat > .git/codex-input
    fi
    shift
done
exit 92
"#,
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            if let Some(codex) = self.engine.codex(&path, Launch::New, w, cx) {
                self.tools.tree.insert(0, codex, false);
            }
        } else if step == 11 {
            let read = |name| std::fs::read_to_string(dir.join(name)).ok();
            let first = read("service-ok").as_deref() == Some("SERVICE\n");
            let input = ["service-input", "codex-input"]
                .into_iter()
                .all(|name| read(name).as_deref() == Some(""));
            let service_cwd = read("service-cwd")
                .is_some_and(|s| std::path::Path::new(s.trim_end()) == self.session.root);
            let codex = read("codex-ok").as_deref() == Some("CODEX\n");
            let parent_clean = [
                "GHOSTTY_QUICK_TERMINAL",
                "WORKBENCH_CLI",
                "WORKBENCH_PROJECT",
            ]
            .into_iter()
            .all(|key| std::env::var_os(key).is_none());
            let ordinary = read("ordinary-ok").as_deref() == Some("NORMAL\n");
            eprintln!(
                "Managed first={first} input={input} service_cwd={service_cwd} codex={codex} parent_clean={parent_clean} ordinary={ordinary}"
            );
            w.remove_window();
        }
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(crate) fn panel_check(
        &mut self,
        n: u32,
        port: u16,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Control::*;
        if matches!(n, 2 | 7 | 11 | 16 | 20 | 31 | 39) {
            w.refresh();
            self.shells[0].request_test_frame();
        }
        let state = || [0, 1].map(|i| self.tools.tree.get(i).map(Pane::fixture_attached));
        let trace_path = self.session.root.join("service-events");
        let trace = || {
            std::fs::read_to_string(&trace_path)
                .unwrap_or_default()
                .lines()
                .map(String::from)
                .collect::<Vec<_>>()
        };
        let toggle = |p: &Pane| p.terminal_command(ghostty_host::TerminalCommand::ToggleReadOnly);
        let ok = match n {
            1 => {
                std::fs::write(
                    self.session.root.join("probe.zsh"),
                    r#"trap 'print -r -- "stop $$" >> service-events; exit 0' INT
print -r -- "start $$" >> service-events
print -r -- WB_FRONT_ALIVE
while true; do /bin/sleep 1; done
"#,
                )
                .unwrap();
                std::fs::write(
                    self.session.root.join("basic-workspace.json"),
                    format!(r#"{{"frontend":"exec /bin/zsh -f ./probe.zsh","serviceURLs":{{"frontend":"http://127.0.0.1:{port}"}}}}"#),
                )
                .unwrap();
                self.workspace_key(true, w, cx);
                true
            }
            6 => {
                let idle = self.tools.loaded
                    && self.tools.can_start(0)
                    && !self.tools.can_start(1)
                    && self.tools.running_services() == 0
                    && state() == [None, None];
                self.service_action(0, Choose, w, cx);
                self.service_action(1, Shell, w, cx);
                idle
            }
            10 => {
                let hidden = state() == [None, Some(false)];
                self.service_action(0, Shell, w, cx);
                hidden
            }
            15 => {
                let front = state() == [Some(true), Some(false)];
                self.service_action(1, Choose, w, cx);
                front
            }
            19 => {
                let back = state() == [Some(false), Some(true)];
                self.service_action(0, Both, w, cx);
                back
            }
            21 => {
                let back = self.tools.tree.get(1).unwrap().view.focus_handle(cx);
                let active = back.is_focused(w);
                self.act(Op::Find, w, cx);
                active
                    && self.search_origin == Some(back)
                    && self.search.view.focus_handle(cx).is_focused(w)
            }
            23 => {
                let both = state() == [Some(true), Some(true)];
                self.service_action(0, Start, w, cx);
                both && self.tools.services[0].probe.is_some() && !self.tools.can_start(0)
            }
            29 => {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, c"service-occupied");
                self.tools.services[0].occupied && self.search.view.focus_handle(cx).is_focused(w)
            }
            30 => {
                let service = &self.tools.services[0];
                let occupied = service.shell
                    && !service.replace
                    && service.started.is_none()
                    && service.occupied
                    && service.error.is_none()
                    && self.tools.status_label(0) == tr("端口已被占用");
                self.tools.commands.endpoints = None;
                let s = &mut self.tools.services[0];
                s.replace = self
                    .tools
                    .tree
                    .get(0)
                    .unwrap()
                    .service_prompt(w, ServicePrompt::Begin)
                    .is_none();
                occupied && s.replace
            }
            #[cfg(debug_assertions)]
            34 => self
                .tools
                .tree
                .get(0)
                .unwrap()
                .service_prompt(w, ServicePrompt::TestCancel)
                .is_none(),
            40 | 50 => {
                let s = &mut self.tools.services[0];
                if !s.shell
                    || s.replace
                    || s.started.is_some()
                    || self.session.root.join("MUST_NOT_START").exists()
                {
                    return cx.quit();
                }
                if n == 50 && !s.replacement_stale {
                    return cx.quit();
                }
                s.replacement_stale = false;
                s.replace = self
                    .tools
                    .tree
                    .get(0)
                    .unwrap()
                    .service_prompt(w, ServicePrompt::Begin)
                    .is_none();
                s.replace
            }
            #[cfg(debug_assertions)]
            44 | 54 => {
                if n == 44 {
                    let saved = self.tools.commands.clone();
                    let mut changed = saved.clone();
                    changed.frontend = Some("touch MUST_NOT_START".into());
                    self.apply_commands(changed, cx);
                    self.apply_commands(saved, cx);
                }
                self.tools
                    .tree
                    .get(0)
                    .unwrap()
                    .service_prompt(w, ServicePrompt::TestStart)
                    .is_none()
            }
            60 => {
                let origin = self.tools.tree.get(1).unwrap().view.focus_handle(cx);
                let search = self.search_terminal == Some(true)
                    && self.search_origin == Some(origin)
                    && self.search.view.focus_handle(cx).is_focused(w);
                eprintln!("Service background search={search}");
                let ok = search
                    && self.tools.running_services() == 1
                    && !self.tools.can_start(0)
                    && !self.tools.can_start(1);
                if ok {
                    eprintln!(
                        "Service sheet cancel=true retained=true replace=true summary=true stale=true"
                    );
                }
                ok
            }
            62 => {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, c"service-search");
                self.act(Op::Find, w, cx);
                self.search_origin == Some(self.tools.tree.get(1).unwrap().view.focus_handle(cx))
            }
            64 => {
                self.service_action(0, Choose, w, cx);
                self.act(Op::Close, w, cx);
                let pending = matches!(self.modal, Some(Modal::CloseSplit(_)));
                self.act(Op::Escape, w, cx);
                self.service_action(0, Both, w, cx);
                pending && self.tools.service_running(0)
            }
            66 => toggle(self.tools.tree.get(0).unwrap()),
            68 => {
                self.service_action(0, Restart, w, cx);
                let front = &self.tools.services[0];
                front.stopping.is_none()
                    && front.error.as_deref() == Some(tr("请关闭只读模式后再停止服务。"))
                    && self.tools.tree.get(0).unwrap().locked()
                    && trace().len() == 1
                    && toggle(self.tools.tree.get(0).unwrap())
            }
            71 => {
                let live = self.tools.tree.get(0).is_some_and(|p| {
                    !p.locked() && p.probe(c"WB_FRONT_ALIVE", c"unexpected", false)
                });
                self.service_action(0, Restart, w, cx);
                live && self.tools.services[0].stopping.is_some_and(|v| v.1)
            }
            95 => {
                let rows = trace();
                let restarted = rows.len() == 3
                    && rows[0] != rows[2]
                    && rows[1] == rows[0].replacen("start ", "stop ", 1)
                    && self.tools.running_services() == 1;
                let focused = self
                    .tools
                    .tree
                    .get(0)
                    .unwrap()
                    .view
                    .focus_handle(cx)
                    .is_focused(w);
                eprintln!("Service restart focus={focused}");
                self.service_action(0, Stop, w, cx);
                restarted && focused
            }
            115 => {
                let rows = trace();
                if rows.len() != 4 || rows[3] != rows[2].replacen("start ", "stop ", 1) {
                    return cx.quit();
                }
                for row in [&rows[0], &rows[2]] {
                    let pid = row.strip_prefix("start ").unwrap().parse::<u32>().unwrap();
                    eprintln!("M0 pid={pid}");
                }
                eprintln!(
                    "Service interrupt readonly=true ordered=true distinct=true stopped=true"
                );
                let kept = !self.tools.service_running(0)
                    && self
                        .tools
                        .tree
                        .get(0)
                        .is_some_and(|p| p.probe(c"WB_FRONT_ALIVE", c"unexpected", false));
                self.service_action(0, Choose, w, cx);
                self.act(Op::Close, w, cx);
                if matches!(self.modal, Some(Modal::CloseSplit(_))) {
                    self.act(Op::Confirm, w, cx);
                }
                self.service_action(1, Choose, w, cx);
                kept && self.tools.visible
                    && self.tools.tree.get(0).is_none()
                    && self.tools.tree.get(1).is_some()
            }
            118 => {
                self.act(Op::Find, w, cx);
                self.tools
                    .tree
                    .get(1)
                    .unwrap()
                    .fixture_binding(c"text:\\x04")
            }
            123 => {
                let gone = self.tools.service_panes().next().is_none()
                    && self.search_origin.is_none()
                    && self.search_terminal.is_none();
                self.service_action(1, Shell, w, cx);
                let new_focus = self
                    .tools
                    .tree
                    .get(1)
                    .is_some_and(|p| p.view.focus_handle(cx).is_focused(w));
                eprintln!("Service shell_exit={gone} reopened={new_focus}");
                gone && new_focus
            }
            129 => {
                self.act(Op::Close, w, cx);
                if matches!(self.modal, Some(Modal::CloseSplit(_))) {
                    self.act(Op::Confirm, w, cx);
                }
                self.tools.visible && self.tools.service_panes().next().is_none()
            }
            132 => {
                if self.tools.visible
                    && self.tools.service_panes().next().is_none()
                    && self.tools.command(0).is_some()
                {
                    eprintln!(
                        "Panel idle=true requested=true visibility=true occupied=true retained=true cancel=true closed=true"
                    );
                }
                self.tools.visible
            }
            133..=166 => self.config_retry_probe(n, port, w, cx),
            169 => {
                // Deliberately bypass the close request, as a native owner
                // disappearance would. A remaining hidden child must fail.
                if self.modal == Some(Modal::Configuration) && self.config_probe(cx) {
                    eprintln!("Panel owner_removed=true attached=true");
                }
                w.remove_window();
                return;
            }
            _ => return,
        };
        if !ok {
            eprintln!(
                "Panel visible={} tasks={} role={:?}",
                self.tools.visible, self.tools.tasks_visible, self.tools.role
            );
            eprintln!(
                "Panel failed step={n} state={:?} label={}",
                [0, 1].map(|i| self.tools.tree.get(i).map(Pane::fixture_attached)),
                self.tools.status_label(0)
            );
            w.remove_window();
        }
    }
}

#[cfg(test)]
mod port_schedule_tests {
    use super::{Duration, Instant, Service};
    #[test]
    fn hidden_ready_service_resumes_normal_checks_when_revealed_or_unhealthy() {
        let now = Instant::now();
        let mut service = Service::default();
        assert!(service.check_due(false, now));
        service.last_check = Some(now);
        assert!(!service.check_due(false, now));
        assert!(service.check_due(false, now + Duration::from_secs(1)));
        service.ready = true;
        assert!(!service.check_due(false, now + Duration::from_secs(9)));
        assert!(service.check_due(true, now + Duration::from_secs(1)));
        assert!(service.check_due(false, now + Duration::from_secs(10)));
        service.ready = false;
        assert!(service.check_due(false, now + Duration::from_secs(2)));
    }
}
