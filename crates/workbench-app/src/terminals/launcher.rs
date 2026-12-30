//! A failed project-terminal launch owns the same tab until retried or closed.
//! No input, search, scripting or split operation may target an empty surface.
use super::*;

pub(super) fn failure(codex: bool) -> &'static str {
    tr(if codex {
        "无法启动 Codex 终端。"
    } else {
        "无法启动 Shell"
    })
}
impl Mode {
    pub(crate) fn history_test(self) -> bool {
        #[cfg(debug_assertions)]
        return self == Self::Files && std::env::var_os("WB_CLI_HISTORY").is_some();
        #[cfg(not(debug_assertions))]
        false
    }
    pub(super) fn uses_codex(self) -> bool {
        #[cfg(debug_assertions)]
        if self == Self::Files && std::env::var_os("WB_CLI_RECOVERY").is_some() {
            return true;
        }
        self == Self::Interactive || self.history_test()
    }
}
impl Workbench {
    fn can_launch(&self, id: usize) -> bool {
        self.modal.is_none()
            && self.pages.selected.is_none()
            && !self.tools.visible
            && !self.pages.closed[0]
            && self
                .terminals
                .tabs
                .get(self.active)
                .is_some_and(|tab| tab.id == id)
            && self.shells[self.active].needs_launch()
    }
    fn retry_tab(&mut self, id: usize, resume: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_launch(id) {
            return;
        }
        let focus = self.shells[self.active].view.focus_handle(cx);
        if self.terminals.retry_pending.as_ref() == Some(&focus) {
            return;
        }
        let mut tab = self.terminals.tabs[self.active].clone();
        if !resume {
            tab.session = None;
        }
        if !tab.codex || !resume || tab.session.is_some() {
            self.finish_retry(tab, resume, w, cx);
            return;
        }
        // Resolve the latest session off the UI thread. A late result cannot
        // replace a reopened tab, follow a focus change or reuse a reserved ID.
        let reserved: Vec<_> = self
            .terminals
            .tabs
            .iter()
            .filter_map(|t| t.session.clone())
            .collect();
        self.terminals.retry_pending = Some(focus.clone());
        cx.notify();
        let cwd = tab.directory.clone();
        cx.spawn_in(w, async move |this, cx| {
            let latest = cx
                .background_executor()
                .spawn(async move {
                    workbench_services::codex::History::configured()?.latest(&cwd, &reserved)
                })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                if s.terminals.retry_pending.as_ref() != Some(&focus) {
                    return;
                }
                s.terminals.retry_pending = None;
                cx.notify();
                if !s.can_launch(id)
                    || focus != s.shells[s.active].view.focus_handle(cx)
                    || tab != s.terminals.tabs[s.active]
                {
                    return;
                }
                tab.session = latest;
                s.finish_retry(tab, true, w, cx);
            });
        })
        .detach();
    }
    fn finish_retry(
        &mut self,
        mut tab: TerminalTab,
        resume: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let others = self
            .terminals
            .tabs
            .iter()
            .filter(|t| t.id != tab.id && t.codex);
        if tab.session.is_some() && others.clone().any(|t| t.session == tab.session) {
            tab.session = None;
        }
        let launch = if !resume {
            Launch::New
        } else if let Some(ref id) = tab.session {
            Launch::Exact(id)
        } else if others.count() != 0 {
            Launch::Picker
        } else {
            Launch::Last
        };
        let Some(pane) = self.launch_tab(&tab, launch, w, cx) else {
            return;
        };
        self.clear_find();
        self.terminals.processes.remove(&tab.id);
        self.terminals.tabs[self.active] = tab;
        self.shells[self.active] = pane.into();
        self.focus_terminal(w, cx);
        self.remember_files();
    }
    pub(crate) fn terminal_launcher(&self, cx: &Context<Self>) -> Div {
        let tab = &self.terminals.tabs[self.active];
        let id = tab.id;
        let codex = tab.codex;
        let focus = self.shells[self.active].view.focus_handle(cx);
        let waiting = self.terminals.retry_pending.as_ref() == Some(&focus);
        let button = |resume: bool, title: &'static str| {
            div()
                .control_id(title)
                .role(Role::Button)
                .aria_label(tr(title))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .h(px(22.))
                .px(px(10.))
                .bg(theme::surface(0x393e47))
                .text_size(px(13.))
                .text_color(theme::foreground(INK))
                .child(tr(title))
                .when(self.terminals.launcher_selection == Some(resume), |d| {
                    d.border_1()
                        .border_color(rgb(ghostty_host::system_accent()))
                })
                .when(waiting, |d| d.opacity(0.45))
                .when(!waiting, |d| {
                    d.cursor_pointer()
                        .hover(|d| d.bg(theme::surface(0x454b56)))
                        .active(|d| d.opacity(0.7))
                        .on_click(cx.listener(move |s, _, w, cx| s.retry_tab(id, resume, w, cx)))
                })
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .track_focus(&focus)
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                if waiting
                    || e.is_held
                    || e.keystroke.modifiers != Modifiers::default()
                    || !focus.is_focused(w)
                    || !s.can_launch(id)
                {
                    return;
                }
                let selected = s.terminals.launcher_selection;
                match e.keystroke.key.as_str() {
                    "left" => s.terminals.launcher_selection = Some(true),
                    "right" => s.terminals.launcher_selection = Some(!codex),
                    "tab" => {
                        s.terminals.launcher_selection = Some(!codex || !selected.unwrap_or(false))
                    }
                    "enter" | "space" if selected.is_some() => {
                        s.retry_tab(id, selected.unwrap(), w, cx)
                    }
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(button(
                true,
                if codex {
                    "恢复项目 Codex 会话"
                } else {
                    "重试"
                },
            ))
            .when(codex, |d| d.child(button(false, "新建 Codex 会话")))
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    // This only runs inside --files-check, using the private home and proxy
    // set up by check.py. Simulate failed discovery, never change PATH or CLI.
    pub(crate) fn seed_failed_launch(&mut self) {
        assert!(self.mode == Mode::Files && std::env::var_os("WB_LOCAL_COMPOSER").is_some());
        self.cli = None;
        self.session.browser.terminals = [0, 2]
            .map(|id| TerminalTab {
                id,
                directory: self.session.root.clone(),
                codex: true,
                session: (id == 0).then(|| "01234567-89ab-cdef-0123-456789abcdef".into()),
                note: None,
            })
            .into();
    }
    pub(crate) fn probe_failed_launch(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        if (3..=7).contains(&n) {
            const LONG: &str = "一二三四五六七八九👩🏽‍💻测试";
            let expected = match n {
                4 | 5 => Some(LONG),
                6 => Some("新备注"),
                _ => None,
            };
            assert_eq!(self.active, 0);
            assert_eq!(self.terminals.tabs[0].note, None);
            assert_eq!(self.terminals.tabs[1].note.as_deref(), expected);
            let (short, full) = self.terminals.labels.title(&self.terminals.tabs[1], None);
            assert_eq!(full.as_deref(), expected);
            if expected == Some(LONG) {
                assert_eq!(short.as_ref(), "一二三四五六七八九👩🏽‍💻…");
            }
            assert!(self.terminals.note_answer.is_none());
            if n < 7 {
                self.terminals.note_answer = Some(match n {
                    3 => Some(LONG),
                    4 => None,
                    5 => Some("新备注"),
                    _ => Some("   "),
                });
                let scroll = self.terminals.scroll.clone();
                w.defer(cx, move |w, cx| {
                    // The previous edit may have changed the tab width while occluded.
                    w.refresh();
                    w.draw(cx).clear(cx);
                    let position = scroll.bounds_for_item(1).unwrap().center() + scroll.offset();
                    w.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Right,
                            position,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                    w.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Right,
                            position,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                });
                return;
            }
            eprintln!("Codex note inactive=true add=true cancel=true edit=true clear=true");
        }
        match n {
            1 => crate::fixture::control("恢复项目 Codex 会话", w, cx),
            2 => {
                assert!(
                    self.shells.len() == 2
                        && self
                            .shells
                            .iter()
                            .all(|d| d.needs_launch() && d.fixture_pid() == 0 && !d.busy())
                );
                assert!(!self.current_codex() && self.deck().is_none());
                self.open_search(true, w, cx);
                assert!(self.search_terminal.is_none());
                assert_eq!(self.browser.error.as_deref(), Some(failure(true)));
                self.retry_tab(0, false, w, cx);
                let (tabs, active) = self.terminal_snapshot();
                assert!(
                    active == 0
                        && tabs == self.session.browser.terminals
                        && tabs[0].session.is_some()
                );
                assert_eq!(self.browser.error.as_deref(), Some(failure(true)));
                assert!(self.notice.is_empty());
                eprintln!("CLI launch missing=true no_shell=true preserved=true");
                self.engine
                    .fixture_screenshot(&self.filter, c"codex-unavailable");
            }
            7 => {
                self.add_terminal(false, Launch::New, w, cx);
                self.reorder_terminal(0, 3, cx);
                assert_eq!(self.terminals.tabs[self.active].id, 3);
                let index = self.terminals.tabs.iter().position(|t| t.id == 2).unwrap();
                self.switch_terminal(index, w, cx);
                self.cli = Some(codex::discover().expect("installed CLI"));
                self.retry_tab(2, true, w, cx);
                assert!(self.terminals.retry_pending.is_some());
                let primary = self.terminals.tabs.iter().position(|t| t.id == 0).unwrap();
                self.switch_terminal(primary, w, cx);
            }
            9 => {
                assert!(self.terminals.retry_pending.is_none());
                assert!(
                    self.shells[self.active].needs_launch()
                        && self.terminals.tabs[self.active].id == 0
                );
                assert!(
                    self.terminals
                        .tabs
                        .iter()
                        .zip(&self.shells)
                        .all(|(t, d)| t.codex == d.needs_launch())
                );
                crate::fixture::control("新建 Codex 会话", w, cx);
            }
            10 => {
                assert!(self.current_codex() && self.deck().is_some());
                self.retry_tab(0, false, w, cx);
                assert!(self.terminals.tabs[self.active].session.is_none());
                assert!(self.current_codex() && self.deck().is_some());
                assert_ne!(self.browser.error.as_deref(), Some(failure(true)));
                eprintln!("CLI launch error_in_detail=true cleared=true");
            }
            11..=84 => {
                let deck = &self.shells[self.active];
                if self.verified && deck.session_footer().is_some() && deck.ready() {
                    let snapshot = self.terminal_snapshot();
                    assert_eq!(snapshot.1, 0);
                    assert!(
                        snapshot.0.len() == 3 && snapshot.0.iter().filter(|t| t.codex).count() == 2
                    );
                    eprintln!("CLI launch reordered=true stale_refused=true new=true focused=true");
                    self.remove_terminal(2, w, cx);
                    self.remove_terminal(3, w, cx);
                    assert!(self.shells.len() == 1 && self.current_codex());
                    w.remove_window();
                } else if n == 84 {
                    eprintln!(
                        "CLI launch failed verified={} ready={} footer={}",
                        self.verified,
                        deck.ready(),
                        deck.session_footer().is_some()
                    );
                    w.remove_window();
                }
            }
            _ => {}
        }
    }
}
