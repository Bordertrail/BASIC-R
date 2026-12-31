//! Debug-only routing for the isolated editor and project regression suite.
use super::*;

impl Scenario {
    pub(super) fn editing(
        &mut self,
        s: &mut Workbench,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        if s.engine.fixture_pending() {
            if self
                .waiting
                .get_or_insert_with(std::time::Instant::now)
                .elapsed()
                > Duration::from_secs(12)
            {
                eprintln!("Snapshot timeout at step={step}", step = self.step);
                cx.quit()
            }
            return;
        }
        self.waiting = None;
        if self.step == 311
            && s.git.visible
            && s.git.page == git::Page::Refs
            && s.git.split.detail
            && self.retries < 50
            && !s.git.view.fixture_diff_escape(false)
        {
            self.retries += 1;
            request_fixture_frame(w, cx);
            return;
        }
        if s.wait_for_terminal_window(self.step + 1, self.retries, w, cx) {
            self.retries += 1;
            if self.retries >= 120 {
                eprintln!("Terminal window timeout step={}", self.step + 1);
                cx.quit();
            }
            return;
        }
        if std::env::var("WB_KITTY_TEST").as_deref() == Ok("keys") {
            let pane = &s.shells[0];
            let ok = match self.step {
                0 => {
                    pane.view.focus_handle(cx).focus(w, cx);
                    s.shells[1].fixture_equivalent(0)
                }
                1..=4 => pane.fixture_equivalent(self.step),
                5 => s.shells[1].fixture_equivalent(5),
                _ if !s.shells[1].probe(c"EQUIV-END", c"NO-MATCH", false) => false,
                _ => {
                    let pty = pane.probe(c"EQUIV-END true", c"EQUIV-END false", false);
                    let isolated =
                        s.shells[1].probe(
                            c"EQUIV-READY utf8=false empty=true",
                            c"utf8=true",
                            false,
                        ) && s.shells[1].probe(c"EQUIV-END false []", c"EQUIV-END true", false);
                    eprintln!("Equivalent pty={pty} isolated={isolated}");
                    s.close_authorized(w, cx);
                    return;
                }
            };
            if ok {
                self.step += 1;
                self.retries = 0;
            } else if self.retries >= 60 {
                eprintln!("Equivalent timeout step={step}", step = self.step);
                cx.quit();
            } else {
                self.retries += 1;
                request_fixture_frame(w, cx);
            }
            return;
        }
        if std::env::var_os("WB_HISTORY_TEST").is_some() {
            if s.history_probe(self.step + 1, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries >= 90 {
                    s.history_probe_timeout(self.step + 1);
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if std::env::var_os("WB_EXPIRY_TEST").is_some() {
            if s.expiry_probe(self.step + 1, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries > 90 {
                    eprintln!("Expiry timeout step={}", self.step + 1);
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if let Ok(kind) = std::env::var("WB_PARENT_SHEET") {
            if s.parent_probe(&kind, self.step + 1, w, cx) {
                self.step += 1;
                self.retries = 0;
            } else if self.retries >= 25 {
                eprintln!("Parent timeout type={kind} step={step}", step = self.step);
                cx.quit();
            } else {
                self.retries += 1;
                request_fixture_frame(w, cx);
            }
            return;
        }
        if std::env::var("WB_GIT_FOREGROUND").as_deref() == Ok("reveal") {
            if s.git_reveal_probe(self.step + 1, self.retries, w, cx) {
                self.step += 1;
                self.retries = 0;
            } else if self.retries >= 60 {
                eprintln!("Git reveal timeout step={step}", step = self.step);
                cx.quit();
            } else {
                self.retries += 1;
                request_fixture_frame(w, cx);
            }
            return;
        }
        if std::env::var_os("WB_GIT_FOREGROUND").is_some() {
            if s.git_foreground_probe(self.step + 1, self.retries, w, cx) {
                self.step += 1;
                self.retries = 0;
            } else if self.retries >= 60 {
                eprintln!("Git activation timeout step={step}", step = self.step);
                cx.quit();
            } else {
                self.retries += 1;
                request_fixture_frame(w, cx);
            }
            return;
        }
        if std::env::var_os("WB_SURFACE_OPTIONS").is_some() {
            let ok = if std::env::var_os("WB_RUNTIME_TEST").is_some() {
                s.runtime_probe(self.step + 1, w, cx)
            } else if std::env::var_os("WB_PIXEL_TEST").is_some() {
                s.probe_surface_pixels(self.step + 1, w, cx)
            } else {
                s.probe_surface_options(self.step + 1, w, cx)
            };
            if ok {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries >= 60 {
                    s.surface_options_timeout(self.step + 1);
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if std::env::var_os("WB_SCHEME_TEST").is_some() {
            if s.probe_scheme(self.step + 1, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries >= 40 {
                    s.scheme_timeout(self.step + 1);
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if std::env::var_os("WB_KEY_BADGE").is_some() {
            if s.probe_key_badge(self.step + 1, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries >= 50 {
                    s.badge_timeout(self.step + 1, cx);
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if let Some(kind) = std::env::var_os("WB_TERM_FIND") {
            let done = if kind == "transfer" {
                s.transfer_find_probe(self.step + 1, w, cx)
            } else if kind == "press" {
                s.split_press_probe(self.step + 1, w, cx)
            } else if kind == "split" {
                s.split_find_probe(self.step + 1, w, cx)
            } else if kind == "menu" {
                s.menu_find_probe(self.step + 1, w, cx)
            } else if kind == "routing" {
                s.find_routing_probe(self.step + 1, w, cx)
            } else {
                s.terminal_find_probe(self.step + 1, w, cx)
            };
            if done {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries >= 60 {
                    eprintln!(
                        "Terminal find timeout step={} search={:?} field={} pane={} counts={:?}",
                        self.step + 1,
                        s.search_terminal,
                        s.search.search_focused(),
                        s.shells[s.active].ready(),
                        s.search.search_counts()
                    );
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if std::env::var_os("WB_SEARCH_TEST").is_some() {
            if s.search_test_step(self.step + 1, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                let limit = if std::env::var_os("WB_SEARCH_CONFIRM").is_some() {
                    600
                } else {
                    80
                };
                if self.retries >= limit {
                    s.search_test_failure(self.step + 1);
                    cx.quit();
                }
            }
            return;
        }
        if std::env::var_os("WB_APPEARANCE_TEST").is_some() {
            if s.appearance_probe(self.step + 1, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries > 80 {
                    s.appearance_failure(self.step + 1);
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if let Some(kind) = std::env::var_os("WB_SERVICE_SPLITS") {
            let timeout = kind == "timeout";
            let done = if kind == "endpoint" {
                s.service_port_probe(self.step + 1, w, cx)
            } else if timeout {
                s.service_deadline_probe(self.step + 1, &mut self.interrupt, w, cx)
            } else if kind == "group-project" || kind == "group-tools" {
                s.group_probe(self.step + 1, kind == "group-project", w, cx)
            } else {
                s.service_probe(self.step + 1, w, cx)
            };
            if done {
                if kind == "group-project" || kind == "group-tools" {
                    eprintln!("Page group step={}", self.step + 1);
                }
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                let deadline_wait = timeout && self.step == 5;
                if self.retries > if deadline_wait { 450 } else { 70 } {
                    s.service_probe_timeout(self.step + 1, w, cx);
                    cx.quit();
                } else {
                    if deadline_wait {
                        return;
                    }
                    if self.retries == 10 && !w.is_window_active() {
                        cx.activate(true);
                        w.activate_window();
                    }
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if std::env::var_os("WB_LOG_TEST").is_some() {
            if s.task_log_probe(self.step + 1, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries > 70 {
                    s.task_log_timeout(self.step + 1);
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if std::env::var_os("WB_SYNTAX_TEST").is_some() {
            if s.syntax_probe(self.step + 1, self.retries, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries > 70 {
                    eprintln!(
                        "Syntax timeout step={} error={:?}",
                        self.step + 1,
                        s.browser.error
                    );
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if std::env::var_os("WB_OUTLINE_TEST").is_some() {
            if s.outline_pending(self.step + 1, w, cx) {
                self.retries += 1;
                if self.retries > 70 {
                    eprintln!(
                        "Outline timeout step={} ready={} symbols={} error={:?}",
                        self.step + 1,
                        s.syntax.available,
                        s.syntax.symbols.len(),
                        s.browser.error
                    );
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            } else {
                self.retries = 0;
                self.step += 1;
                s.probe_outline(self.step, w, cx);
            }
            return;
        }
        if std::env::var_os("WB_VIEWER_TEST").is_some() {
            if s.viewer_probe(self.step + 1, w, cx) {
                self.step += 1;
                self.retries = 0;
            } else {
                self.retries += 1;
                assert!(
                    self.retries < 60,
                    "Viewer stalled step={} preview={} error={:?} failure={:?}",
                    self.step + 1,
                    s.preview,
                    s.browser.error,
                    s.browser.preview_error
                );
            }
            return;
        }
        if let Ok(kind) = std::env::var("WB_PATH_TREE_TEST") {
            if s.probe_path_tree(&kind, self.step + 1, w, cx) {
                self.retries = 0;
                self.step += 1;
            } else {
                self.retries += 1;
                if self.retries > 60 {
                    eprintln!(
                        "Path tree timeout step={} filter={:?} selection={:?} doc={:?}",
                        self.step + 1,
                        s.browser.filter,
                        s.files.selection.items,
                        s.browser.document.as_ref().map(|d| &d.path)
                    );
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            }
            return;
        }
        if std::env::var_os("WB_TREE_DRAG_TEST").is_some() {
            if s.drag_probe_waiting(self.step + 1, w) {
                self.retries += 1;
                if self.retries > 70 {
                    eprintln!(
                        "Drag fixture timeout step={} active={} error={:?}",
                        self.step + 1,
                        w.is_window_active(),
                        s.browser.error
                    );
                    cx.quit();
                } else {
                    request_fixture_frame(w, cx);
                }
            } else {
                self.retries = 0;
                self.step += 1;
                s.drag_probe(self.step, w, cx);
            }
            return;
        }
        if std::env::var_os("WB_TREE_TEST").is_some()
            && self.retries < 80
            && s.tree_probe_pending(self.step + 1, cx)
        {
            self.retries += 1;
            return;
        }
        if std::env::var_os("WB_DIAGNOSTICS_TEST").is_some()
            && !s.update_control_ready(self.step + 1, cx)
        {
            self.retries += 1;
            if self.retries > 30 {
                eprintln!("Update popup missing at {}", self.step + 1 - 86);
                cx.quit();
            }
            return;
        }
        if std::env::var_os("WB_DIAGNOSTICS_TEST").is_some() && !s.palette_ready(self.step + 1) {
            self.retries += 1;
            if self.retries > 80 {
                eprintln!(
                    "Markdown timeout step={} preview={} error={:?} web={:?} search={:?} stats={:?}",
                    self.step + 1,
                    s.preview,
                    s.browser.error,
                    s.browser.preview_error,
                    s.search_terminal,
                    s.web.as_ref().map(|p| p.fixture_preview_stats(false))
                );
                cx.quit();
            }
            w.refresh();
            return;
        }
        if self.git_draft && s.waiting_for_whole_menu(self.step + 1 - 112, cx) {
            self.retries += 1;
            if self.retries > 80 {
                eprintln!(
                    "Conflict menu timed out step={} visible={} pending={}",
                    self.step + 1 - 112,
                    s.git.picker_active(),
                    s.conflict.pending.is_some()
                );
                cx.quit();
            } else {
                request_fixture_frame(w, cx);
            }
            return;
        }
        if (s.conflict.responding || s.round.responding || s.sync.responding) && self.retries < 70 {
            self.retries += 1;
            return;
        }
        if self.retries < 65
            && (matches!(self.step + 1, 96 | 104)
                && (s.modal == Some(Modal::FileBusy)
                    || s.modal == Some(Modal::UpdateLinks)
                        && !s
                            .files
                            .prompt
                            .as_ref()
                            .is_some_and(|p| p.fixture_references("", None, 0)))
                || matches!(self.step + 1, 98 | 112)
                    && matches!(s.modal, Some(Modal::UpdateLinks | Modal::FileBusy)))
        {
            self.retries += 1;
            return;
        }
        if self.step == 137 && self.retries < 80 && s.reload_pending_status(cx) {
            self.retries += 1;
            return;
        }
        if std::env::var_os("WB_PICKERS_TEST").is_some() && s.picker_waiting(self.step + 1, cx) {
            self.retries += 1;
            if self.retries > 80 {
                eprintln!(
                    "Picker timeout step={} loading={} writing={} review={}",
                    self.step + 1,
                    s.git.loading,
                    s.git.writing,
                    s.git_review_open()
                );
                cx.quit();
            } else if self.retries.is_multiple_of(3) && !s.git.loading {
                request_fixture_frame(w, cx);
            }
            return;
        }
        if matches!(self.step + 1, 137 | 143 | 153 | 160 | 169)
            && std::env::var_os("WB_PANEL_TEST").is_some()
            && self.retries < 80
            && s.config_fixture_waiting(self.step + 1, cx)
        {
            self.retries += 1;
            return;
        }
        // The standalone sequence replays editing steps 750..755
        // as steps 2..7. Its terminal receives focus at step 3.
        if matches!(self.step + 1, 4 | 7) && std::env::var_os("WB_KEYS_TEST").is_some() {
            let pane = &s.shells[s.active];
            let focused = pane.view.focus_handle(cx).is_focused(w);
            let key = w.is_window_active();
            let responder = pane.fixture_key_target_ready();
            if !key || !responder || !focused || !pane.ready() {
                if self.retries.is_multiple_of(20) {
                    eprintln!(
                        "Keys waiting for active terminal step={} key={key} focused={focused} responder={responder} retry={retries}",
                        self.step + 1,
                        retries = self.retries
                    );
                    pane.request_test_frame();
                    request_fixture_frame(w, cx);
                }
                if self.retries == 10 && !key && focused {
                    cx.activate(true);
                    w.activate_window();
                }
                self.retries += 1;
                if self.retries >= 100 {
                    eprintln!("Keys timeout waiting for active terminal");
                    cx.quit();
                }
                return;
            }
            eprintln!(
                "Keys target step={} gpui=true key=true responder=true retries={retries}",
                self.step + 1,
                retries = self.retries
            );
        }
        if self.retries < 50
            && (self.git_leave
                && match self.step + 1 - 112 {
                    54 | 62 | 93 | 106 | 121 | 131 => s.git_prompt_open(),
                    18 | 30 | 38 | 48 | 72 | 83 | 97 | 111 | 124 | 137 => {
                        s.modal == Some(Modal::Unsaved)
                    }
                    _ => false,
                }
                || self.git_draft
                    && matches!(self.step + 1 - 112, 102 | 109 | 114)
                    && matches!(s.modal, Some(Modal::Abort(..))))
        {
            self.retries += 1;
            return;
        }
        if self.git_lists
            && self.retries < 60
            && s.git_lists_waiting((self.step + 1u32).saturating_sub(112), cx)
        {
            self.retries += 1;
            return;
        }
        if std::env::var_os("WB_REVIEW_SHOTS").is_some()
            && (s.editor.saving
                || (self.step == 55 && !s.browser.external.as_ref().is_some_and(Result::is_err))
                || (self.step == 58 && !s.browser.external.as_ref().is_some_and(Result::is_ok)))
            && self.retries < 80
        {
            self.retries += 1;
            return;
        }
        if self.step >= 112
            && (s.editor.saving
                || s.fonts.saving
                || s.settings.saving
                || s.round.loading
                || s.quick.loading
                || s.git.loading
                || s.git.timeline.searching()
                || s.git.writing
                || s.tools.loading
                || s.tools.config_pending
                || s.tools.scanning
                || (matches!(self.step, 455 | 477) && s.tools.running())
                || s.file_git.loading
                || s.conflict.loading
                || s.git.amend.loading
                || s.git.board.reviewing
                || s.git.returning.loading)
            && self.retries < 80
        {
            self.retries += 1;
            return;
        }
        if matches!(self.step + 1, 854 | 870 | 885 | 895)
            && s.pages.current().is_some_and(|p| !p.ready())
            && self.retries < 25
        {
            w.refresh();
            s.shells[0].request_test_frame();
            self.retries += 1;
            return;
        }
        if std::env::var_os("WB_SPLIT_TEST").is_some()
            && matches!(
                self.step + 1,
                3 | 9 | 14 | 16 | 24 | 33 | 40 | 46 | 50 | 51 | 56 | 65 | 73 | 78 | 92 | 101
            )
            && s.deck().is_some_and(|d| !d.ready())
            && self.retries < 25
        {
            self.retries += 1;
            w.refresh();
            s.shells[0].request_test_frame();
            return;
        }
        if self.retries < 60
            && ((self.step + 1 == 327
                && s.modal == Some(Modal::Conflict)
                && !s.conflict.split_rendered(cx))
                || (self.step + 1 == 426
                    && s.modal == Some(Modal::FileHistory)
                    && !s.file_git.split_rendered(cx)))
        {
            self.retries += 1;
            return;
        }
        if self.retries < 60 && !s.clip_ready(self.step + 1, cx) {
            self.retries += 1;
            return;
        }
        if s.modal == Some(Modal::FileHistory) && !s.file_git.ready(cx) && self.retries < 60 {
            self.retries += 1;
            return;
        }
        if s.modal == Some(Modal::GitPages) && !s.git_pages_ready(w, cx) && self.retries < 60 {
            self.retries += 1;
            return;
        }
        if s.modal == Some(Modal::Quick) && !s.quick.ready(w, cx) {
            if self.retries < 100 {
                self.retries += 1;
                return;
            }
            eprintln!(
                "Quick window timed out step={} loading={}",
                self.step + 1,
                s.quick.loading
            );
            cx.quit();
            return;
        }
        if s.git_review_open() && !s.git.reviews.ready(cx) && self.retries < 60 {
            self.retries += 1;
            return;
        }
        if s.modal == Some(Modal::Round) && !s.round.ready(cx) && self.retries < 60 {
            self.retries += 1;
            return;
        }
        if s.modal == Some(Modal::Remotes) && !s.sync.remote_ready(cx) && self.retries < 60 {
            self.retries += 1;
            return;
        }
        if matches!(self.step + 1, 373 | 396)
            && s.modal == Some(Modal::Remotes)
            && self.retries < 60
            && !s.sync.remote_rendered(cx)
        {
            self.retries += 1;
            return;
        }
        if s.modal == Some(Modal::Sync) && !s.sync.ready(cx) && self.retries < 60 {
            self.retries += 1;
            return;
        }
        if s.git_sheet_open() && !s.branch_ready(cx) && self.retries < 60 {
            self.retries += 1;
            return;
        }
        if matches!(s.modal, Some(Modal::Review | Modal::Restore(..)))
            && !s.review_ready(cx)
            && self.retries < 60
        {
            self.retries += 1;
            return;
        }
        if matches!(
            s.modal,
            Some(Modal::FileColors | Modal::Fonts | Modal::Background)
        ) && self.retries < 80
            && !s.style_ready(cx)
        {
            self.retries += 1;
            return;
        }
        if self.git_lists
            && self.list_picture != Some(self.step)
            && s.git_lists_picture((self.step + 1u32).saturating_sub(112), cx)
        {
            self.list_picture = Some(self.step);
            return;
        }
        self.retries = 0;
        self.step += 1;
        if std::env::var_os("WB_TREE_TEST").is_some() {
            s.probe_tree(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_STRIP_TEST").is_some() {
            s.probe_strip(self.step, w, cx);
            return;
        }
        if self.type_test {
            match self.step {
                669 => {
                    let path = PathBuf::from("字体测试.rs");
                    std::fs::write(
                        s.session.root.join(&path),
                        "中文变量 let num = 10; // 😀\ne\u{301}",
                    )
                    .unwrap();
                    s.read_file(path, w, cx);
                }
                674 => {
                    if !s
                        .source
                        .text()
                        .is_some_and(|t| t.starts_with("中文变量 let"))
                        || s.unsaved()
                    {
                        return w.remove_window();
                    }
                }
                675..=755 => s.check_editing(self.step, w, cx),
                756 => {
                    if !s.unsaved()
                        && s.source.text().is_some_and(|t| {
                            t.starts_with("中文变量 let") && t.ends_with('\u{301}')
                        })
                    {
                        eprintln!("Editor face mixed=true preserved=true clean=true");
                    }
                    w.remove_window();
                }
                _ => {}
            }
            return;
        }
        if self.git_leave {
            s.leave_probe(self.step - 112, w, cx);
            return;
        }
        if self.git_draft {
            s.git_draft_check(self.step - 112, w, cx);
            return;
        }
        if self.startup_test {
            s.startup_probe(self.step - 112, w, cx);
            return;
        }
        if self.git_lists {
            s.git_lists_probe(self.step - 112, w, cx);
            return;
        }
        if let Ok(port) = std::env::var("WB_PANEL_TEST") {
            s.panel_check(self.step, port.parse().unwrap(), w, cx);
            return;
        }
        if std::env::var_os("WB_INSPECTOR_TEST").is_some() {
            s.inspector_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_DIAGNOSTICS_TEST").is_some() {
            s.config_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_SERVICE_TEST").is_some() {
            s.service_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_DOCUMENT_TEST").is_some() {
            s.document_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_DOCK_TEST").is_some() {
            s.dock_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_READONLY_TEST").is_some() {
            s.readonly_probe(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_MANAGED_TEST").is_some() {
            s.managed_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_DROP_TEST").is_some() {
            s.terminal_drop_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_WINDOW_UNDO_TEST").is_some() {
            s.window_undo_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_QUICK_TEST").is_some() {
            s.quick_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_SCRIPT_TEST").is_some() {
            if self.step % 6 == 1 {
                let n = self.step / 6 + 1;
                if (9..18).contains(&n) {
                    return;
                }
                let n = n.min(9);
                let ok = s.shells[0].fixture_windows(n);
                eprintln!("Script window stage={n} valid={ok}");
                if !ok {
                    cx.quit()
                } else if n == 9 || n == 8 && std::env::var_os("WB_EVENT_TEST").is_none() {
                    w.remove_window()
                }
            }
            return;
        }
        if std::env::var_os("WB_TRANSFER_TEST").is_some() {
            s.transfer_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_STYLE_TEST").is_some()
            || std::env::var_os("WB_STYLE_LAYOUT").is_some()
        {
            s.style_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_FULLSCREEN_TEST").is_some() {
            s.fullscreen_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_ORDINARY_TEST").is_some() {
            s.ordinary_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_INTENTS_TEST").is_some() {
            s.intent_check(self.step, cx);
            return;
        }
        if std::env::var_os("WB_KITTY_TEST").is_some() {
            s.kitty_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_CLIP_TEST").is_some() {
            s.clip_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_PICKERS_TEST").is_some() {
            s.picker_check(self.step, w, cx);
            return;
        }
        if std::env::var_os("WB_KEYS_TEST").is_some() {
            match self.step {
                2..=7 => s.check_editing(self.step + 748, w, cx),
                8.. if std::env::var_os("WB_PINYIN_TABLE").is_some() => {
                    let result = s.shells[s.active].fixture_pinyin_table(self.step - 8);
                    if result != 0 {
                        let isolated = s.shells.iter().all(|pane| pane.keys().is_none())
                            && s.search_terminal.is_none();
                        eprintln!(
                            "Pinyin table step={step} result={result} isolated={isolated}",
                            step = self.step
                        );
                        w.remove_window();
                    }
                }
                8 => w.remove_window(),
                _ => {}
            }
            return;
        }
        if std::env::var_os("WB_SPLIT_TEST").is_some() {
            s.split_check(self.step, &mut self.split_origin_pid, w, cx);
            return;
        }
        s.check_editing(self.step, w, cx);
    }
}
