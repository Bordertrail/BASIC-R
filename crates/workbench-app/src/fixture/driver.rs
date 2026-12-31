//! One state machine per debug window. A slow PTY, sheet, or web view can
//! request a retry without keeping test counters in the production poll loop.
use super::*;
use std::time::Instant;
mod editing;

pub(crate) struct Scenario {
    mode: Mode,
    step: u32,
    retries: u32,
    split_origin_pid: u64,
    interrupt: Option<(Instant, u64)>,
    list_picture: Option<u32>,
    waiting: Option<Instant>,
    git_lists: bool,
    startup_test: bool,
    git_draft: bool,
    git_leave: bool,
    type_test: bool,
}

impl Scenario {
    pub(crate) fn new(mode: Mode) -> Self {
        let mut step = if mode == Mode::EditTest && std::env::var_os("WB_LAUNCH_TEST").is_some() {
            794
        } else {
            0
        };
        let git_lists = mode == Mode::EditTest && std::env::var_os("WB_GIT_LISTS").is_some();
        let startup_test = mode == Mode::EditTest && std::env::var_os("WB_STARTUP_CHECK").is_some();
        let git_draft = mode == Mode::EditTest && std::env::var_os("WB_GIT_DRAFT_TEST").is_some();
        let git_leave = mode == Mode::EditTest && std::env::var_os("WB_GIT_LEAVE").is_some();
        if git_lists || startup_test || git_draft || git_leave {
            step = 112;
        }
        let type_test = mode == Mode::EditTest && std::env::var_os("WB_TYPE_TEST").is_some();
        if type_test {
            step = 668;
        }

        Self {
            mode,
            step,
            retries: 0,
            split_origin_pid: 0,
            interrupt: None,
            list_picture: None,
            waiting: None,
            git_lists,
            startup_test,
            git_draft,
            git_leave,
            type_test,
        }
    }

    pub(crate) fn starting(&self) -> bool {
        self.step == 0 && self.retries == 0
    }

    pub(crate) fn interval(&self) -> u64 {
        if self.mode == Mode::Ime && self.step > 1 {
            90
        } else if self.mode == Mode::Ordinary || self.retries > 0 || self.step > 12 {
            100
        } else {
            400
        }
    }

    pub(crate) fn poll(&mut self, s: &mut Workbench, w: &mut Window, cx: &mut Context<Workbench>) {
        let mode = self.mode;
        let terminal = &s.shells[s.active];
        let size = s.metrics;
        let smoke = !matches!(mode, Mode::Interactive | Mode::Ordinary);
        if benchmarking(cx) {
            self.step = 20;
            return;
        }
        if mode == Mode::EditTest && std::env::var_os("WB_WINDOW_CLOSE_TEST").is_some() {
            if s.probe_window_close(self.step, w, cx) {
                eprintln!("Window alerts step={step}", step = self.step);
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries.is_multiple_of(3) {
                    request_fixture_frame(w, cx);
                }
                if self.retries >= 70 {
                    eprintln!(
                        "Window alerts timeout step={step} count={}",
                        projects::all_windows(cx).len(),
                        step = self.step
                    );
                    cx.quit();
                }
            }
            return;
        }
        if mode == Mode::Files && std::env::var_os("WB_PROJECT_EXIT").is_some() {
            // Ghostty deliberately classifies even a successful macOS exit within
            // 250ms of exec as abnormal. Wait for a normal EOF in the new pane.
            if matches!(self.step, 1 | 10 | 16 | 17)
                && self.retries == 0
                && self
                    .waiting
                    .get_or_insert_with(std::time::Instant::now)
                    .elapsed()
                    < Duration::from_millis(400)
            {
                request_fixture_frame(w, cx);
                return;
            }
            if s.probe_project_exit(self.step, w, cx) {
                self.waiting = None;
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries.is_multiple_of(3) {
                    request_fixture_frame(w, cx);
                }
                if self.retries >= 50 {
                    eprintln!(
                        "Project pages {:?}",
                        s.pages
                            .extra
                            .iter()
                            .map(|p| (
                                p.exited(),
                                p.close_requested(),
                                p.fixture_pid(),
                                p.ready(),
                                p.directory()
                            ))
                            .collect::<Vec<_>>()
                    );
                    eprintln!(
                        "Project exit timeout step={step} tabs={} active={} pages={} selected={:?} decks={:?}",
                        s.shells.len(),
                        s.active,
                        s.pages.extra.len(),
                        s.pages.selected,
                        s.shells
                            .iter()
                            .map(|p| (
                                p.multiple(),
                                p.exited(),
                                p.close_requested(),
                                p.needs_launch(),
                                p.ready()
                            ))
                            .collect::<Vec<_>>(),
                        step = self.step
                    );
                    cx.quit();
                }
            }
            return;
        }
        if mode.history_test() {
            if !s.engine.fixture_pending() {
                if s.probe_cli_history(self.step, w, cx) {
                    self.retries = 0;
                    self.step += 1;
                } else {
                    self.retries += 1;
                    if self.retries >= 80 {
                        s.history_timeout(self.step);
                        cx.quit();
                    }
                }
            }
            return;
        }
        if mode == Mode::Files && std::env::var_os("WB_MANUAL_CLI").is_some() {
            if !s.engine.fixture_pending() {
                if s.probe_manual_cli(self.step, w, cx) {
                    self.retries = 0;
                    self.step += 1;
                } else {
                    self.retries += 1;
                    if self.retries >= 60 {
                        let p = &s.shells[0];
                        eprintln!(
                            "Manual CLI isolation home_rejected={} profile_rejected={} status={:?}",
                            p.probe(c"WB-HOME-MISMATCH", c"NO-MATCH", false),
                            p.probe(c"WB-CLI-HOME-MISMATCH", c"NO-MATCH", false),
                            p.status()
                        );
                        let observed = s
                            .cli
                            .as_deref()
                            .is_some_and(|cli| p.observed_process(cli).is_some());
                        eprintln!(
                            "Manual CLI timeout step={step} visible={} exited={} shell={} zsh={} cli={} footer={} ready={} observed={observed}",
                            p.probe(c"WB-SHELL-READY", c"WB-SHELL-ERROR", false),
                            p.exited(),
                            p.verified(std::path::Path::new("/bin/zsh")),
                            p.observed_process(std::path::Path::new("/bin/zsh"))
                                .is_some(),
                            s.cli.as_deref().is_some_and(|cli| p.verified(cli)),
                            p.session_footer().is_some(),
                            p.ready(),
                            step = self.step
                        );
                        cx.quit();
                    }
                }
            }
            return;
        }
        if mode == Mode::Files && std::env::var_os("WB_CLI_RECOVERY").is_some() {
            if !s.engine.fixture_pending() {
                self.step += 1;
                s.probe_failed_launch(self.step, w, cx);
            }
            return;
        }
        if mode == Mode::EditTest {
            return self.editing(s, w, cx);
        }
        if mode == Mode::RestoreFiles
            && let Ok(case) = std::env::var("WB_POSITION_TEST")
        {
            if s.position_probe(&case, self.step, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else if self.retries >= 48 {
                eprintln!(
                    "Position timeout case={case} step={step} preview={} selection={:?} y={}",
                    s.preview,
                    s.source.selection_utf16(),
                    s.source.scroll_offset(),
                    step = self.step
                );
                w.remove_window();
            } else {
                self.retries += 1;
                request_fixture_frame(w, cx);
            }
            return;
        }
        if mode == Mode::Files && launch_request::check(s, self.step, w) {
            self.step += 1;
            return;
        }
        if mode == Mode::Files && self.step == 38 && self.retries < 60 {
            let stage = self.retries / 12;
            if s.check_search_sheet(stage, w, cx) {
                self.retries = (stage + 1) * 12;
                if self.retries == 60 {
                    eprintln!("Search modes=true folder_sheet=true cancel=true retained=true");
                }
            } else {
                self.retries += 1;
                if self.retries.is_multiple_of(12) {
                    eprintln!("Search failed stage={stage}");
                    self.retries = 60;
                }
            }
            return;
        }
        if mode == Mode::Files && self.step == 7 && self.retries < 21 {
            if s.basket_frame_pending(8 + self.retries, cx) {
                if self
                    .waiting
                    .get_or_insert_with(std::time::Instant::now)
                    .elapsed()
                    > Duration::from_secs(12)
                {
                    eprintln!("Basket timed out step={}", 8 + self.retries);
                    cx.quit();
                }
                return;
            }
            self.waiting = None;
            self.retries += 1;
            s.check_basket(7 + self.retries, w, cx);
            w.refresh();
            return;
        }
        if mode == Mode::Files && self.step == 8 && self.retries < 5 {
            if self
                .waiting
                .get_or_insert_with(std::time::Instant::now)
                .elapsed()
                > Duration::from_secs(15)
            {
                eprintln!(
                    "File failure timeout stage={retries}",
                    retries = self.retries
                );
                cx.quit();
                return;
            }
            if s.check_open_failure(self.retries, w, cx) {
                self.retries += 1;
                if self.retries == 5 {
                    self.waiting = None;
                }
            }
            return;
        }
        if mode == Mode::Files
            && matches!(self.step + 1, 29..=31)
            && self.retries < 30
            && !s.source.has_color(if self.step == 29 { 2050 } else { 0 })
        {
            self.retries += 1;
            w.refresh();
            terminal.request_test_frame();
            return;
        }
        // Step 22 sends a real Command-F through the local event monitor.
        // Wait for the test window before closing its existing find bar.
        if mode == Mode::Files
            && self.step == 21
            && std::env::var_os("WB_FILES_ROUTING").is_none()
            && (!w.is_window_active() || cx.active_window() != Some(w.window_handle()))
            && self.retries < 60
        {
            if self.retries == 0 {
                eprintln!("Preview find waiting for its key window");
            }
            self.retries += 1;
            return;
        }
        if mode == Mode::Files
            && matches!(self.step, 21 | 26)
            && !s.search.check_find(false)
            && self.retries < 50
        {
            self.retries += 1;
            return;
        }
        if mode == Mode::Files
            && matches!(self.step + 1, 56 | 61 | 85)
            && !terminal.ready()
            && self.retries < 40
        {
            self.retries += 1;
            terminal.request_test_frame();
            w.refresh();
            cx.notify();
            return;
        }
        if matches!(mode, Mode::Files | Mode::RestoreFiles) {
            self.retries = 0;
            self.step += 1;
            s.check_files(self.step, w, cx);
            return;
        }
        if mode == Mode::Secondary {
            return;
        }
        if matches!(mode, Mode::Windows | Mode::RestoreWindows) {
            if let Ok(scenario) = std::env::var("WB_CATALOG_TEST") {
                if self.retries > 0 && self.retries.is_multiple_of(20) {
                    s.catalog_progress(&scenario, self.step + 1, w, cx);
                }
                if matches!(self.retries, 10 | 40)
                    && !w.is_window_active()
                    && cx.active_window().is_none()
                {
                    // Re-issue the startup request only for a fresh,
                    // solitary fixture. Restored window order and the
                    // native first responder must be verified as found.
                    let fresh =
                        mode == Mode::Windows && self.step == 0 && projects::windows(cx).len() == 1;
                    eprintln!(
                        "Catalog reactivate application {scenario} step={} fresh={fresh}",
                        self.step + 1
                    );
                    cx.activate(true);
                    if fresh {
                        w.activate_window();
                    }
                }
                if s.catalog_probe(&scenario, self.step + 1, w, cx) {
                    self.retries = 0;
                    self.step += 1;
                } else {
                    self.retries += 1;
                    if self.retries >= 80 {
                        eprintln!(
                            "Catalog timeout {scenario} step={} active={} key={:?} windows={}",
                            self.step + 1,
                            w.is_window_active(),
                            cx.active_window().map(|v| v.window_id()),
                            projects::windows(cx).len()
                        );
                        ordinary::restore::quit(cx);
                    }
                }
                return;
            }
            if mode == Mode::Windows && matches!(self.step + 1, 9 | 10) && self.retries < 30 {
                // AppKit delivers project activation after the menu has closed.
                let active = cx.active_window();
                let ready = if self.step + 1 == 9 {
                    active.is_some_and(|h| {
                        h != w.window_handle()
                            && projects::windows(cx)
                                .iter()
                                .any(|p| p.window_id() == h.window_id())
                    })
                } else {
                    w.is_window_active() && active == Some(w.window_handle())
                };
                if !ready {
                    if self.retries == 10 && active.is_none() {
                        cx.activate(true);
                    }
                    self.retries += 1;
                    return;
                }
            }
            if mode == Mode::RestoreWindows
                && self.step + 1 == 5
                && self.retries < 70
                && !(w.is_window_active()
                    && cx.active_window() == Some(w.window_handle())
                    && terminal.fixture_key_target_ready()
                    && cx
                        .window_stack()
                        .is_some_and(|stack| stack.first() == Some(&w.window_handle())))
            {
                // Re-activate the test application only. Let AppKit restore
                // its own window order and first responder.
                if matches!(self.retries, 10 | 40) && cx.active_window().is_none() {
                    cx.activate(true);
                }
                self.retries += 1;
                return;
            }
            if matches!(
                (mode, self.step + 1),
                (Mode::Windows, 2 | 17) | (Mode::RestoreWindows, 5)
            ) && !terminal.ready()
                && self.retries < 40
            {
                if self.retries == 0 {
                    eprintln!(
                        "Window awaiting frame step={} focused={} active={}",
                        self.step + 1,
                        terminal.view.focus_handle(cx).is_focused(w),
                        w.is_window_active()
                    );
                }
                self.retries += 1;
                w.refresh();
                cx.notify();
                return;
            }
            self.retries = 0;
            self.step += 1;
            s.check_windows(self.step, w, cx);
            return;
        }
        if mode == Mode::HandsOn {
            self.step += 1;
            if self.step % 5 == 1 {
                terminal.keyboard_check();
                eprintln!("M0 keyboard size={size:?} ready={}", terminal.ready());
            }
            if self.step > 2800 {
                w.remove_window();
            }
            return;
        }
        if mode == Mode::Bulk {
            if self.step == 11 && std::env::var_os("WB_SCROLL_LAYOUT").is_some() {
                if s.shells[1].probe(c"M0-END-100000", c"unexpected", false) {
                    eprintln!("Scroll layout lines=100000 drag_top=true returned_tail=true");
                }
                w.remove_window();
                return;
            }
            if matches!(self.step, 11 | 20) {
                // Check both sides of cancel. A receiving NSView can
                // still be first responder in an inactive application.
                let key = w.is_window_active();
                let ready = terminal.ready();
                let input = terminal.fixture_key_target_ready();
                if !key || !ready || !input {
                    if self.retries.is_multiple_of(20) {
                        eprintln!(
                            "Composition waiting step={step} key={key} ready={ready} input={input} retry={retries}",
                            step = self.step,
                            retries = self.retries
                        );
                        terminal.request_test_frame();
                        request_fixture_frame(w, cx);
                    }
                    // Re-activate only the fixture's own window. Never
                    // reset focus to hide a broken responder after cancel.
                    if self.retries == 10 && !key && ready {
                        cx.activate(true);
                        w.activate_window();
                    }
                    self.retries += 1;
                    if self.retries >= 120 {
                        eprintln!(
                            "Composition timeout waiting for key window step={step}",
                            step = self.step
                        );
                        w.remove_window();
                    }
                    return;
                }
                eprintln!(
                    "Composition target step={step} gpui=true responder=true key=true retries={retries}",
                    step = self.step,
                    retries = self.retries
                );
            }
            if matches!(self.step, 6 | 7) {
                request_fixture_frame(w, cx);
            }
            if matches!(self.step, 7 | 17 | 43) && !terminal.ready() && self.retries < 40 {
                w.refresh();
                self.retries += 1;
                return;
            }
            self.retries = 0;
            self.step += 1;
            s.check_bulk(self.step, w, cx);
            return;
        }
        if mode == Mode::CliTest {
            if std::env::var_os("WB_CLI_QUESTION").is_some() {
                s.check_question(&mut self.step, &mut self.retries, w, cx);
                return;
            }
            // TUI paint and timer events run independently of PTY creation.
            if matches!(self.step, 9 | 43)
                && std::env::var_os("WB_LOCAL_COMPOSER").is_some()
                && (terminal.session_footer().is_none() || !s.verified)
            {
                self.retries += 1;
                if self.retries >= 100 {
                    eprintln!(
                        "CLI not ready step={step} verified={} session={} visible={}",
                        s.verified,
                        terminal.session_footer().is_some(),
                        terminal.codex_visible(),
                        step = self.step
                    );
                    w.remove_window();
                }
                return;
            }
            self.retries = 0;
            self.step += 1;
            s.check_cli(self.step, w, cx);
            return;
        }
        if mode == Mode::Ime {
            if self.step == 0 && !terminal.ready() && self.retries < 20 {
                self.retries += 1;
                return;
            }
            if self.step > 3900 {
                w.remove_window();
                return;
            }
            if self.step > 0 && (!s.shells[0].ready() || s.active != 0) {
                if std::env::var_os("WB_PINYIN_KEYS").is_some() {
                    w.remove_window();
                    return;
                }
                self.step += 1;
                return;
            }
            let result = s.shells[0].ime_step(self.step);
            if result != 0 {
                eprintln!("IME step={step} result={result}", step = self.step);
                w.remove_window();
            }
            self.step += 1;
            return;
        }
        if smoke {
            // WebKit finishes asynchronously even after the frame is visible.
            if self.step == 10 && !s.search.check_find(false) && self.retries < 50 {
                self.retries += 1;
                return;
            }
            // Check actual Ghostty metrics after the AppKit frame is committed.
            if matches!(self.step, 4 | 11)
                && self.retries < 40
                && (size[1] <= s.initial_rows || (self.step == 11 && size[1] >= s.expanded_rows))
            {
                terminal.request_test_frame();
                w.refresh();
                cx.notify();
                self.retries += 1;
                return;
            }
            // Wait for GPUI's compositor to show the selected native view.
            // Never inject into a hidden view or force AppKit to accept focus.
            if matches!(self.step + 1, 2 | 4 | 14..=113) && !terminal.ready() {
                self.retries += 1;
                if self.retries >= 30 {
                    eprintln!(
                        "M0 focus timeout step={} active={}",
                        self.step + 1,
                        w.is_window_active()
                    );
                    w.remove_window();
                } else {
                    // macOS may suspend display callbacks for covered windows.
                    w.refresh();

                    cx.notify();
                }
                return;
            }
            self.retries = 0;
            self.step += 1;
            s.smoke_step(self.step, mode, w, cx);
        } else {
            s.capture_sessions(cx)
        }
    }
}
