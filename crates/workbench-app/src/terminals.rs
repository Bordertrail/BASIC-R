use super::*;
use workbench_services::workspace::TerminalTab;

#[derive(Default)]
pub(super) struct Terminals {
    drag: Option<order::Drag>,
    settle: Option<order::Settle>,
    cwd: Option<PathBuf>,
    pub tabs: Vec<TerminalTab>,
    pub next: usize,
    restoring: std::collections::BTreeSet<usize>,
    restore_job: Option<gpui::Task<()>>,
    scroll: ScrollHandle,
    probing: bool,
    processes: std::collections::HashMap<usize, [u64; 3]>,
    last_probe: Option<std::time::Instant>,
    last_footer_check: Option<std::time::Instant>,
    latest: Option<String>,
    menu_generation: u64,
    labels: note::Labels,
    note_menu: Option<(usize, ghostty_host::titles::ContextMenu)>,
    pub(super) note_prompt: Option<ghostty_host::titles::FilePrompt>,
    #[cfg(debug_assertions)]
    note_answer: Option<Option<&'static str>>,
    retry_pending: Option<FocusHandle>,
    launcher_selection: Option<bool>,
    feedback: Option<(String, std::time::Instant)>,
}
mod checkpoint;
#[cfg(debug_assertions)]
mod history_probe;
mod launcher;
#[cfg(debug_assertions)]
mod manual_probe;
mod note;
mod order;
pub(crate) use order::{ease_in_out, ease_out};
impl Mode {
    pub(super) fn dynamic(self) -> bool {
        matches!(self, Self::Interactive | Self::Files | Self::RestoreFiles)
    }
}
pub(super) fn project_accent() -> u32 {
    if theme::current().is_none() && chrome::dark() {
        0x91baff
    } else {
        ghostty_host::system_accent()
    }
}
pub(super) fn label(tab: &TerminalTab) -> String {
    let title = if tab.codex { "Codex" } else { "Shell" };
    if tab.id == 0 {
        title.into()
    } else {
        format!("{title} {}", tab.id)
    }
}
pub(super) fn configure(pane: &Pane) {
    menu::reserve(pane);
    pane.view.reserve_action::<ShowFiles>();
    pane.view.reserve_action::<ShowGit>();
    pane.view.reserve_action::<Find>();
    pane.view.reserve_action::<NextMatch>();
    pane.view.reserve_action::<PreviousMatch>();
    pane.view.reserve_action::<ToggleFull>();
    pane.view.reserve_action::<Quit>();
    pane.view.reserve_action::<CloseWindow>();
    pane.view.reserve_action::<First>();
    pane.view.reserve_action::<Second>();
}
impl Workbench {
    pub(super) fn current_codex(&self) -> bool {
        if self.pages.owner.is_some()
            || self.pages.selected.is_some()
            || self.tools.visible
            || !self.shells[self.active].primary()
        {
            return false;
        }
        if self.mode.dynamic() {
            self.terminals.tabs[self.active].codex
        } else {
            self.active == 2 || (self.mode == Mode::CliTest && self.active == 3)
        }
    }
    pub(super) fn terminal_snapshot(&self) -> (Vec<TerminalTab>, usize) {
        if !self.mode.dynamic()
            || self.pages.owner.is_some()
            || self.active >= self.terminals.tabs.len()
        {
            return (vec![], 0);
        }
        let mut tabs = self.terminals.tabs.clone();
        for (tab, pane) in tabs.iter_mut().zip(&self.shells) {
            // The project footer follows the leftmost split. Reopening instead
            // follows the last focus, unless observe_jobs found a Codex owner.
            if !tab.codex
                && !pane.needs_launch()
                && let Some(path) = pane.project_shell_directory()
            {
                tab.directory = path
            }
        }
        let selected = tabs[self.active].id;
        (tabs, selected)
    }
    fn launch_tab(
        &mut self,
        tab: &TerminalTab,
        launch: Launch<'_>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Pane> {
        if tab.codex && self.mode == Mode::Interactive {
            self.cli = codex::discover();
        }
        self.launch_with_cli(tab, launch, w, cx)
    }

    fn launch_with_cli(
        &mut self,
        tab: &TerminalTab,
        launch: Launch<'_>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Pane> {
        // A tab in the selected project must retain the directory identity
        // captured when the project opened, even if that path was replaced.
        let engine = if tab.directory == self.session.root {
            self.engine.clone()
        } else {
            self.engine.for_directory(&tab.directory)
        };
        let pane = if tab.codex && self.mode.uses_codex() {
            self.cli
                .as_deref()
                .and_then(|path| engine.codex(path, launch, w, cx))
        } else {
            engine.project_shell(w, cx)
        };
        if let Some(ref pane) = pane {
            pane.enable_paths(&self.session.root);
            configure(pane);
            if self.browser.error.as_deref() == Some(launcher::failure(tab.codex)) {
                self.browser.error = None;
            }
        } else {
            self.browser.error = Some(launcher::failure(tab.codex).into());
            cx.notify();
        }
        pane
    }
    pub(super) fn restore_terminals(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut saved = self.session.browser.terminals.clone();
        let selected = self.session.browser.terminal;
        let root = self.session.root.clone();
        if !saved.iter().any(|tab| tab.id == 0) {
            saved.insert(
                0,
                TerminalTab {
                    directory: root.clone(),
                    ..Default::default()
                },
            );
        }
        for mut tab in saved {
            if self.terminals.tabs.iter().any(|t| t.id == tab.id) {
                continue;
            }
            if tab.session.as_ref().is_some_and(|id| {
                self.terminals
                    .tabs
                    .iter()
                    .any(|other| other.session.as_ref() == Some(id))
            }) {
                tab.session = None;
            }
            if !tab.directory.is_dir() {
                tab.directory = root.clone()
            }
            self.terminals.labels.update(&tab);
            self.terminals.restoring.insert(tab.id);
            self.shells
                .push(self.engine.pane(Kind::TerminalLauncher, w, cx).into());
            self.terminals.next = self.terminals.next.max(tab.id.saturating_add(1));
            self.terminals.tabs.push(tab);
        }
        self.terminals.next = self.terminals.next.max(1);
        self.active = self
            .terminals
            .tabs
            .iter()
            .position(|t| t.id == selected)
            .unwrap_or_default();
        // Attach the selected PTY first. Other tabs retain their exact
        // identity and order while waiting for the next turn of the UI.
        self.focus_terminal(w, cx);
        if !self.terminals.restoring.is_empty() {
            let host = self.host_window;
            self.terminals.restore_job = Some(cx.spawn(async move |_, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(32))
                        .await;
                    if !host
                        .update(cx, |s, w, cx| {
                            if s.pages.closed[0] {
                                return false;
                            }
                            if s.modal.is_some() {
                                return true;
                            }
                            let Some(index) = s
                                .terminals
                                .tabs
                                .iter()
                                .position(|t| s.terminals.restoring.contains(&t.id))
                            else {
                                return false;
                            };
                            s.restore_one(index, w, cx);
                            cx.notify();
                            !s.terminals.restoring.is_empty()
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            }));
        }
    }
    fn restore_one(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.terminals.tabs.get(index) else {
            return;
        };
        if !self.terminals.restoring.remove(&tab.id) || !self.shells[index].needs_launch() {
            return;
        }
        let tab = tab.clone();
        use session::Primary;
        let launch = match (tab.id, self.session.primary) {
            (0, Primary::New) => Launch::New,
            (0, Primary::Last) => Launch::Last,
            _ => tab.session.as_deref().map_or(Launch::Picker, Launch::Exact),
        };
        // Failed launches remain retryable. Never route a pending Codex
        // session's input to a fallback shell.
        if let Some(pane) = self.launch_with_cli(&tab, launch, w, cx) {
            pane.show(false);
            self.shells[index] = pane.into();
        }
    }
    fn focus_terminal(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.refresh_terminal(true, w, cx);
    }
    pub(super) fn refresh_terminal(&mut self, focus: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.restore_one(self.active, w, cx);
        let visible = !self.tools.visible && self.pages.selected.is_none() && !self.pages.closed[0];
        let pane = &self.shells[self.active];
        pane.show(visible);
        self.terminals.launcher_selection = None;
        self.terminals.cwd = pane.leftmost().project_shell_directory();
        self.verified = false;
        self.exited = pane.exited();
        self.metrics = pane.metrics();
        if visible {
            if self.mode == Mode::Interactive {
                self.finder.input.bind_query(pane)
            }
            self.terminals.scroll.scroll_to_item(self.active);
            if focus {
                let owner = pane.view.focus_handle(cx);
                self.switch_find(&owner, w, cx);
                owner.focus(w, cx);
            }
        }
        cx.notify();
    }
    pub(super) fn add_terminal(
        &mut self,
        codex: bool,
        launch: Launch<'_>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.mode.dynamic() || self.terminals.next >= usize::MAX - 1 {
            return;
        }
        let tab = TerminalTab {
            id: self.terminals.next,
            directory: self.session.root.clone(),
            codex,
            note: None,
            session: if let Launch::Exact(id) = launch {
                Some(id.into())
            } else {
                None
            },
        };
        let Some(pane) = self.launch_tab(&tab, launch, w, cx) else {
            return;
        };
        self.checkpoint_departing(cx);
        self.shells[self.active].show(false);
        self.terminals.next += 1;
        self.active = self.shells.len();
        self.terminals.tabs.push(tab);
        self.shells.push(pane.into());
        self.focus_terminal(w, cx);
        self.remember_files();
    }
    pub(super) fn switch_terminal(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.terminals.tabs.get(index).cloned() else {
            return;
        };
        // Allow an explicit retry after the user cancelled a page close.
        // Never replace an exited process still waiting for its final key.
        if self.shells[index].may_restart() {
            let launch = tab.session.as_deref().map_or(Launch::Picker, Launch::Exact);
            let Some(pane) = self.launch_tab(&tab, launch, w, cx) else {
                return;
            };
            self.terminals.processes.remove(&tab.id);
            self.shells[index] = pane.into();
        }
        self.focus_existing_terminal(index, w, cx);
    }
    pub(super) fn focus_existing_terminal(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active != index {
            self.checkpoint_departing(cx);
            self.shells[self.active].show(false);
        }
        self.active = index;
        self.focus_terminal(w, cx);
        self.remember_files();
    }
    pub(super) fn reorder_terminal(&mut self, id: usize, target: usize, cx: &mut Context<Self>) {
        let tabs = &mut self.terminals.tabs;
        let Some((from, to)) = order::indices(tabs, id, target) else {
            return;
        };
        let active = tabs[self.active].id;
        let tab = tabs.remove(from);
        tabs.insert(to, tab);
        let pane = self.shells.remove(from);
        self.shells.insert(to, pane);
        self.active = tabs.iter().position(|t| t.id == active).unwrap();
        self.remember_files();
        cx.notify();
    }
    pub(super) fn reset_main_terminal(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = &mut self.terminals.tabs[index];
        debug_assert_eq!(tab.id, 0);
        self.terminals.restoring.remove(&tab.id);
        self.shells[index] = self.engine.pane(Kind::TerminalLauncher, w, cx).into();
        self.shells[index].show(false);
        tab.codex = true;
        tab.session = None;
        tab.note = None;
        self.terminals.labels.remove(tab.id);
        tab.directory.clone_from(&self.session.root);
        self.terminals.processes.remove(&tab.id);
    }
    pub(super) fn remove_terminal(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        if id == 0 {
            return;
        }
        let Some(index) = self.terminals.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let selected = index == self.active;
        let visible = selected && self.pages.selected.is_none() && !self.tools.visible;
        let focus = visible
            && (self.shells[index].focus_id(w, cx).is_some()
                || self.search_terminal == Some(true)
                    && self.search.view.focus_handle(cx).is_focused(w));
        if visible && self.search_terminal == Some(true) {
            self.end_active_find();
        }
        self.cancel_tab_drag();
        self.terminals.processes.remove(&id);
        self.terminals.restoring.remove(&id);
        self.terminals.labels.remove(id);
        self.terminals.tabs.remove(index);
        let closed = self.shells.remove(index);
        closed.show(false);
        if index < self.active {
            self.active -= 1
        }
        self.active = self.active.min(self.shells.len() - 1);
        if selected {
            self.refresh_terminal(focus, w, cx);
        }
        cx.notify();
        self.remember_files();
    }
    pub(super) fn poll_terminal_paths(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.shells[self.active];
        if self.pages.selected.is_some() || self.tools.visible {
            pane.take_path();
            return;
        }
        let cwd = pane.leftmost().project_shell_directory();
        if cwd != self.terminals.cwd {
            self.terminals.cwd = cwd;
            cx.notify();
        }
        // Command-click is handled before Ghostty's focus-only click. The
        // source can therefore be a visible split that does not own focus.
        let clicked = pane.leaves().find_map(Pane::take_path);
        if let Some(at) = clicked
            && self.modal.is_none()
            && !self.editor.saving
            && !self.git.writing
            && !self.source.composing()
        {
            self.select_workspace_pane(false, w, cx);
            self.open_visit(
                browser::Visit::Terminal(workbench_services::search::Hit::diagnostic(at)),
                w,
                cx,
            );
        }
    }
    // Only time out informational feedback while the project terminal is
    // visible. Modal errors and file-opening failures have separate lifetimes.
    pub(super) fn poll_feedback(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Interactive
            || self.modal.is_some()
            || self.tools.visible
            || self.pages.selected.is_some()
            || self.shells[self.active].needs_launch()
        {
            return;
        }
        if self.notice.is_empty() {
            self.terminals.feedback = None;
            return;
        }
        if let Some((text, start)) = &self.terminals.feedback
            && *text == self.notice
        {
            if start.elapsed() >= Duration::from_secs(5) {
                self.terminals.feedback = None;
                self.notice.clear();
                cx.notify();
            }
        } else {
            self.terminals.feedback = Some((self.notice.clone(), std::time::Instant::now()));
        }
    }
    pub(super) fn terminal_footer(&self, cx: &Context<Self>) -> Div {
        let cwd = self.terminals.cwd.as_ref().unwrap_or(&self.session.root);
        let path = std::env::home_dir()
            .and_then(|home| cwd.strip_prefix(home).ok())
            .map_or_else(|| cwd.clone(), |rel| PathBuf::from("~").join(rel));
        let title = self
            .terminals
            .tabs
            .get(self.active)
            .map(label)
            .unwrap_or_else(|| "Codex".into());
        div()
            .flex()
            .items_center()
            .flex_none()
            .h(px(24.))
            .px(px(12.))
            .gap(px(7.))
            .bg(theme::surface(0x242831))
            .text_color(theme::foreground(DIM))
            .text_size(px(11.))
            .map(|d| fonts::caption(d, cx))
            .child(div().size(px(6.)).rounded_full().bg(theme::foreground(
                if self.shells[self.active].leftmost().exited() {
                    DIM
                } else {
                    MINT
                },
            )))
            .child(title)
            .child(div().flex_1().min_w_0().when(
                !self.notice.is_empty() && self.modal.is_none(),
                |d| {
                    d.child(
                        div()
                            .id("terminal-feedback")
                            .truncate()
                            .tooltip(finder::path_help(self.notice.clone()))
                            .child(self.notice.clone()),
                    )
                },
            ))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_start()
                    .child(path.to_string_lossy().into_owned()),
            )
    }
    pub(super) fn terminal_bar(&self, w: &Window, cx: &Context<Self>) -> Div {
        let settle = self
            .terminals
            .settle
            .as_ref()
            .filter(|_| !cx.reduce_motion())
            .map(|a| (a, a.fraction()))
            .filter(|(_, f)| *f < 1.);
        if settle.is_some()
            || !cx.reduce_motion()
                && self
                    .terminals
                    .drag
                    .as_ref()
                    .is_some_and(|d| d.fraction() < 1.)
        {
            w.request_animation_frame();
        }
        let added = self.git_added();
        let accent = rgb(project_accent()).opacity(0.15);
        let icon = ghostty_host::system_accent();
        let tab_height = (fonts::interface_height(cx) + 10.).max(26.);
        let mut list = div()
            .id("terminal-tabs")
            .py(px(3.))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .overflow_x_scroll()
            .track_scroll(&self.terminals.scroll);
        for (i, tab) in self.terminals.tabs.iter().enumerate() {
            let id = tab.id;
            let (name, full_note) = self
                .terminals
                .labels
                .title(tab, self.shells[i].titles.custom());
            let drag = self.terminals.drag.as_ref();
            let offset = if let Some((animation, f)) = settle {
                animation.offset(id, f)
            } else {
                point(drag.map_or(px(0.), |v| v.offset(id, cx)), px(0.))
            };
            list = list.child(
                div().flex_none().child(
                    div()
                        .relative()
                        .left(offset.x)
                        .top(offset.y)
                        .when(drag.is_some_and(|v| v.lifted(id)), |d| d.opacity(0.))
                        .id(("term", id))
                        .when(tab.codex, |d| {
                            d.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |s, _, w, cx| {
                                    cx.stop_propagation();
                                    s.codex_note_menu(id, w);
                                }),
                            )
                        })
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_color(theme::foreground(if self.active == i { INK } else { DIM }))
                        .rounded(px(6.))
                        .pr(px(if id == 0 { 0. } else { 10. }))
                        .h(px(tab_height))
                        .when(self.active == i, |d| d.bg(accent))
                        .child(
                            div()
                                .map(|d| {
                                    #[cfg(debug_assertions)]
                                    let d = d.on_children_prepainted(move |frames, w, _| {
                                        if id == 0 {
                                            crate::fixture::measure(
                                                "select-main-shell",
                                                &frames,
                                                w,
                                            );
                                        }
                                    });
                                    d.id(("select-term", id))
                                })
                                .role(Role::Button)
                                .aria_label(full_note.as_ref().unwrap_or(&name).clone())
                                .when_some(full_note, |d, text| d.relative().native_help(text))
                                .aria_selected(self.active == i)
                                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                    // Mouse-up is handled by the drag recognizer, including plain taps.
                                    if !matches!(e, ClickEvent::Mouse(_))
                                        && let Some(index) =
                                            s.terminals.tabs.iter().position(|t| t.id == id)
                                    {
                                        s.act(Op::Tab(index), w, cx);
                                    }
                                }))
                                .flex()
                                .gap(px(7.))
                                .h_full()
                                .pl(px(10.))
                                .pr(px(if id == 0 { 10. } else { 0. }))
                                .items_center()
                                .cursor_pointer()
                                .child(if tab.codex {
                                    chrome::icon(
                                        "chevron.left.forwardslash.chevron.right",
                                        added,
                                        12,
                                    )
                                } else {
                                    chrome::icon("terminal", icon, 12)
                                })
                                .child(name)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                        s.start_tab_drag(id, e.position, cx)
                                    }),
                                ),
                        )
                        .when(id != 0, |d| {
                            d.child(
                                div()
                                    .map(|d| {
                                        #[cfg(debug_assertions)]
                                        let d = d.on_children_prepainted(move |frames, w, _| {
                                            if id == 1 {
                                                crate::fixture::measure(
                                                    "close-shell-one",
                                                    &frames,
                                                    w,
                                                );
                                            }
                                        });
                                        d.id(("close-term", id))
                                    })
                                    .role(Role::Button)
                                    .aria_label(tr("关闭终端标签页"))
                                    .tooltip(finder::help("关闭终端标签页"))
                                    .cursor_pointer()
                                    .size(px(16.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(chrome::icon("xmark", chrome::muted(), 9))
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.act(Op::CloseTerminal(id), w, cx)
                                    })),
                            )
                        }),
                ),
            );
        }
        let hint = crate::tr("⌘ 单击路径，在上方打开文件");
        Self::bar()
            .h(px(tab_height + 11.))
            .gap(px(8.))
            .text_color(theme::foreground(DIM))
            .child(
                div()
                    .flex_none()
                    .map(|d| fonts::caption(d, cx))
                    .child(tr("终端")),
            )
            .child(
                list.child(
                    div()
                        .control_id("add-terminal")
                        .role(Role::Button)
                        .aria_label(tr("新建项目 Shell"))
                        .tooltip(finder::help("新建项目 Shell"))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(25.))
                        .rounded(px(6.))
                        .bg(rgba(if chrome::dark() {
                            0xffffff12
                        } else {
                            0x00000012
                        }))
                        .cursor_pointer()
                        .child(chrome::icon("plus", chrome::muted(), 13))
                        .on_click(cx.listener(|s, _, w, cx| s.act(Op::AddTerminal(false), w, cx))),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .map(|d| fonts::caption(d, cx))
                    .truncate()
                    .child(hint),
            )
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn probe_checkpoint(&self, running: bool) {
        let target = self.cli_probe_target.unwrap().process();
        let deck = &self.shells[2];
        let observation =
            checkpoint::observe(deck, self.cli.as_deref().unwrap(), &self.session.root, None);
        let mut tab = TerminalTab::default();
        let id = checkpoint::reconcile(&mut tab, (!running).then_some(target), &observation);
        if running {
            assert_eq!(id, Some(target));
            assert!(tab.codex);
        } else {
            assert_eq!(observation, checkpoint::Job::Shell);
            assert!(id.is_none() && !tab.codex);
            eprintln!("CLI checkpoint=true observed=true shell=true");
        }
    }
    fn checkpoint_departing(&mut self, cx: &mut Context<Self>) {
        if !self.mode.dynamic() || self.cli.is_none() || self.shells[self.active].needs_launch() {
            return;
        }
        // A quick switch can hide the session footer before the three-second
        // timer runs. Only observe the tab about to be parked on this path.
        let (_, pending) = self.observe_jobs(Some(self.active), true);
        self.identify_sessions(pending, cx);
    }
    fn observe_jobs(
        &mut self,
        only: Option<usize>,
        verify_footer: bool,
    ) -> (bool, Vec<session::SessionProbe>) {
        let Some(cli) = self.cli.as_deref() else {
            return (false, vec![]);
        };
        let mut pending = vec![];
        let mut changed = false;
        for (index, (tab, deck)) in self.terminals.tabs.iter_mut().zip(&self.shells).enumerate() {
            if only.is_some_and(|i| i != index) || deck.needs_launch() {
                continue;
            }
            let previous = self.terminals.processes.get(&tab.id).copied();
            let known = previous.filter(|_| tab.session.is_some() && !verify_footer);
            let job = checkpoint::observe(deck, cli, &tab.directory, known);
            let before = tab.clone();
            if let Some(current) = checkpoint::reconcile(tab, previous, &job) {
                self.terminals.processes.insert(tab.id, current);
            } else {
                self.terminals.processes.remove(&tab.id);
            }
            changed |= before != *tab;
            if let checkpoint::Job::Codex {
                identity,
                directory,
                footer,
            } = job
                && tab.session.is_none()
            {
                pending.push(session::SessionProbe {
                    tab: tab.id,
                    process: identity,
                    directory,
                    footer,
                });
            }
        }
        (changed, pending)
    }

    pub(super) fn save_before_release(&mut self) {
        if (self.mode != Mode::Interactive && !self.mode.history_test())
            || self.shells.is_empty()
            || self.terminals.tabs.len() != self.shells.len()
        {
            return self.remember_files();
        }
        // Capture surface identity on the owning thread, even when the
        // periodic lookup is still in flight as the user closes the window.
        let (_, mut pending) = self.observe_jobs(None, true);
        self.remember_files();
        let (tabs, selected) = self.terminal_snapshot();
        pending.sort_by_key(|job| (job.tab != selected, job.footer.is_none()));
        self.session.save_closing_tabs(tabs, selected, pending);
    }

    pub(super) fn capture_sessions(&mut self, cx: &mut Context<Self>) {
        if self
            .shells
            .iter()
            .flat_map(Deck::leaves)
            .any(Pane::command_finished)
        {
            self.terminals.last_probe = None;
            self.terminals.last_footer_check = None;
        }
        if self.terminals.probing
            || self
                .terminals
                .last_probe
                .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
        {
            return;
        }
        self.terminals.last_probe = Some(std::time::Instant::now());
        // A thread can change inside a live CLI process. Sample known
        // footers periodically, immediately on switch/exit and at shutdown.
        let verify = self
            .terminals
            .last_footer_check
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(12));
        if verify {
            self.terminals.last_footer_check = self.terminals.last_probe;
        }
        let (changed, pending) = self.observe_jobs(None, verify);
        if changed {
            self.remember_files();
            cx.notify();
        }
        self.identify_sessions(pending, cx);
    }
    fn identify_sessions(&mut self, pending: Vec<session::SessionProbe>, cx: &mut Context<Self>) {
        if pending.is_empty() {
            return;
        }
        if self.terminals.probing {
            self.terminals.last_probe = None;
            return;
        }
        self.terminals.probing = true;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    let history = workbench_services::codex::History::configured();
                    pending
                        .into_iter()
                        .filter_map(|job| {
                            let session = job.identify(history.as_ref()?, None)?;
                            Some((job, session))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.terminals.probing = false;
                // Re-observe on the UI thread after the database read. A tab
                // may have been reordered, replaced, moved, closed or switched
                // threads without changing its process identity.
                let (observed, current) = s.observe_jobs(None, false);
                let assigned = session::update_saved_ids(&mut s.terminals.tabs, &current, |now| {
                    found
                        .iter()
                        .find_map(|(before, id)| before.accepts(now, id).then(|| id.clone()))
                });
                let changed = observed || assigned;
                if changed {
                    s.remember_files();
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn choose_codex(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::Interactive {
            return;
        }
        self.terminals.latest = None;
        self.terminals.menu_generation += 1;
        let generation = self.terminals.menu_generation;
        self.open_modal(Modal::CodexMenu, w, cx);
        let reserved = self
            .terminals
            .tabs
            .iter()
            .filter_map(|t| t.session.clone())
            .collect::<Vec<_>>();
        let cwd = self.session.root.clone();
        cx.spawn(async move |this, cx| {
            let latest = cx
                .background_executor()
                .spawn(async move {
                    workbench_services::codex::History::configured()?.latest(&cwd, &reserved)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.modal == Some(Modal::CodexMenu) && s.terminals.menu_generation == generation {
                    s.terminals.latest = latest;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn codex_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(300.))
            .rounded(px(8.))
            .bg(theme::surface(PANEL))
            .p(px(8.))
            .gap(px(4.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for (i, title) in ["新建 Codex 会话", "选择历史会话…", "恢复最近的会话"]
            .into_iter()
            .enumerate()
        {
            if i == 2 && self.terminals.latest.is_none() {
                continue;
            }
            list = list.child(
                div()
                    .id(("codex-choice", i))
                    .p(px(8.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|d| d.bg(theme::surface(0x355b81)))
                    .child(tr(title))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if s.modal != Some(Modal::CodexMenu) {
                            return;
                        }
                        s.act(Op::Escape, w, cx);
                        let latest = s.terminals.latest.take();
                        let launch = match i {
                            0 => Launch::New,
                            1 => Launch::Picker,
                            _ => {
                                let Some(id) = latest.as_deref() else { return };
                                if let Some(index) = s
                                    .terminals
                                    .tabs
                                    .iter()
                                    .position(|tab| tab.session.as_deref() == Some(id))
                                {
                                    s.switch_terminal(index, w, cx);
                                    return;
                                }
                                Launch::Exact(id)
                            }
                        };
                        s.add_terminal(true, launch, w, cx);
                    })),
            );
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .track_focus(&self.modal_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| s.act(Op::Escape, w, cx)),
            )
            .child(list)
    }
}
