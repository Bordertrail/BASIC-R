//! Workbench commands and focus routing across editors, terminals and sheets.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Op {
    ClipRemember,
    ReviewWindows,
    Theme(theme::Action),
    Font(fonts::Action),
    Color(appearance::Action),
    Round(git::RoundOp),
    Quick,
    ReturnDiff(bool),
    ReturnIndex,
    Blame,
    FileHistory(bool),
    Sync(git::SyncOp),
    Conflict(git::ConflictOp),
    FinishGit(bool),
    Branch(git::BranchOp),
    Ref(git::RefOp),
    GitPages,
    ClearHistory,
    SaveStash,
    IncludeUntracked,
    Revision(git::RevisionAction),
    Amend,
    AmendInclude,
    SubmitAmend,
    Git,
    GitAction(git::Action),
    StageGit,
    StageHunk,
    Hunk(Option<usize>),
    CommitGit,
    RefreshGit,
    CollectDiff,
    ChooseCodex,
    AddTerminal(bool),
    CloseTerminal(usize),
    Filter,
    ClearTreeFilter,
    FileMenu,
    Pins,
    Locate,
    Finder,
    Query(finder::Choice),
    Review,
    Compare,
    ReviewSave,
    RestoreApproved,
    Save,
    SaveAndContinue,
    Discard,
    Navigate(workbench_core::navigation::Direction),
    RefreshTree,
    Reload,
    FindDocument,
    Match(bool),
    Symbols,
    Task(tools::Action),
    Close,
    File(usize),
    Tab(usize),
    Preview(bool),
    Find,
    Escape,
    Info,
    Quit,
    AlternateQuit,
    Confirm,
    Reset,
    ToggleTop,
    Basket,
    Collect,
    ClearBasket,
    Draft,
    Insert,
    Copy,
}

impl Workbench {
    pub(super) fn doc(&self) -> &Pane {
        if self.tools.visible {
            &self.tools.view
        } else if self.git.visible {
            &self.git.view
        } else if self.preview {
            self.web.as_ref().unwrap_or(&self.source)
        } else {
            &self.source
        }
    }
    pub(super) fn draft_tab(&self, modal: &Modal) -> Option<usize> {
        if !matches!(modal, Modal::Draft | Modal::Basket)
            || self.pages.closed[0]
            || self.pages.selected.is_some()
        {
            return None;
        }
        // Respect an explicitly selected Codex session, even if it has since
        // exited or its split changed. Never redirect such a draft elsewhere.
        if !self.tools.visible {
            let selected_codex = match self.mode {
                Mode::Interactive | Mode::Files => {
                    self.terminals.tabs.get(self.active)?.codex
                        || self.cli.as_deref().is_some_and(|cli| {
                            self.shells[self.active].observed_process(cli).is_some()
                        })
                }
                Mode::CliTest => matches!(self.active, 2 | 3),
                _ => return None,
            };
            if selected_codex {
                // The observation can precede the next 3-second layout
                // checkpoint. Require the actual pane, executable and footer
                // at preview, and again at confirmation.
                return self
                    .shells
                    .get(self.active)?
                    .primary()
                    .then_some(self.active);
            }
        }
        // A shell or service itself is never a destination. The project
        // primary is stable by ID across reordering, not by array position.
        let index = match self.mode {
            Mode::Interactive => self
                .terminals
                .tabs
                .iter()
                .position(|t| t.id == 0 && t.codex)?,
            Mode::CliTest => 2,
            _ => return None,
        };
        self.shells.get(index)?.primary().then_some(index)
    }
    pub(super) fn draft_redirected(&self) -> bool {
        self.draft_target.is_some()
            && (self.tools.visible
                || self
                    .modal
                    .as_ref()
                    .and_then(|m| self.draft_tab(m))
                    .is_some_and(|i| i != self.active))
    }
    pub(super) fn open_modal(&mut self, modal: Modal, w: &mut Window, cx: &mut Context<Self>) {
        if !modal.begin_close_alert(self, w, cx) {
            return;
        }
        self.dismiss_git_options(w, cx);
        if self.modal.is_none() {
            self.previous = w.focused(cx);
        }
        self.draft_target = self.draft_tab(&modal).and_then(|i| {
            let pane = &self.shells[i];
            pane.draft_target(&self.engine, self.cli.as_deref()?)
                .zip(pane.session_footer())
        });
        self.cancel_tab_drag();
        self.files.drag = None;
        self.modal = Some(modal);
        self.drag = None;
        self.modal_focus.focus(w, cx);
        if self.modal == Some(Modal::Quick) {
            self.open_quick_host(w, cx);
        }
        if self.git_sheet_open() {
            self.open_branch(w, cx);
        }
        if matches!(self.modal, Some(Modal::Restore(..))) {
            self.show_restore(w, cx);
        }
        cx.notify();
    }
    pub(super) fn reserve_pane(pane: &Pane) {
        menu::reserve(pane);
        pane.view.reserve_action::<ShowFiles>();
        pane.view.reserve_action::<ShowGit>();
        pane.view.reserve_action::<Find>();
        pane.view.reserve_action::<NextMatch>();
        pane.view.reserve_action::<PreviousMatch>();
        pane.view.reserve_action::<ToggleFull>();
        pane.view.reserve_action::<First>();
        pane.view.reserve_action::<Second>();
        pane.view.reserve_action::<Quit>();
        pane.view.reserve_action::<CloseWindow>();
        pane.view.reserve_action::<Info>();
    }
    pub(super) fn clear_find(&mut self) {
        self.discard_parked_document();
        self.end_active_find();
    }

    pub(super) fn end_active_find(&mut self) {
        self.readonly_info = None;
        if self.find_bar.native && self.source.find_source(SourceFind::Visible) {
            self.source.find_source(SourceFind::Hide);
        }
        self.find_bar = Default::default();
        if let Some(query) = self.search.preview_query() {
            self.browser.preview_query = query;
        }
        self.search.search_in(None, "", "");
        self.search_terminal = None;
        self.search_origin = None;
    }
    pub(super) fn open_search(&mut self, terminal: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.open_search_with(terminal, "", w, cx);
    }

    pub(super) fn open_search_with(
        &mut self,
        terminal: bool,
        needle: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_split(w, cx);
        if !terminal
            && self.file_find_available()
            && (self.picture_preview() || (!self.preview && self.source.composing()))
        {
            return;
        }
        if terminal {
            let Some(deck) = self.deck() else { return };
            self.switch_find(&deck.view.focus_handle(cx), w, cx);
        } else if self.file_find_available() || self.search_terminal == Some(true) {
            self.switch_find(&self.doc().view.focus_handle(cx), w, cx);
        }
        // A service role can be empty while another role, the task log
        // and the workspace shell all still have live, hidden views.
        let target: &Pane = if terminal {
            let Some(deck) = self.deck() else { return };
            deck
        } else {
            if self.tools.visible && !self.tools.tasks_visible {
                return;
            }
            if self.git.visible
                && self.git.preview.as_ref().is_some_and(|p| p.sides.is_some())
                && self.git.theirs.view.focus_handle(cx).is_focused(w)
            {
                &self.git.theirs
            } else {
                self.doc()
            }
        };
        if target.needs_launch() {
            return;
        }
        let focus = target.view.focus_handle(cx);
        let preview = !terminal && self.preview && self.file_find_available();
        let mounted = preview && self.shows_document_find();
        if self.search_terminal != Some(terminal)
            || (!self.search.view.focus_handle(cx).is_focused(w)
                && self.search_origin.as_ref() != Some(&focus))
        {
            if self.find_bar.native {
                self.source.find_source(SourceFind::Hide);
            }
            let label = if terminal {
                tr("搜索")
            } else {
                tr("在文档中查找")
            };
            let previous = self.search.preview_query();
            self.search.search_in(
                Some(target),
                label,
                if terminal {
                    needle
                } else {
                    &self.browser.preview_query
                },
            );
            if let Some(query) = previous {
                self.browser.preview_query = query;
            }
            self.find_bar = Default::default();
            self.search_origin = Some(focus);
            self.search_terminal = Some(terminal);
        } else if terminal && !needle.is_empty() {
            self.search.find_terminal_needle(needle);
        } else if terminal {
            // Reopening a retained SurfaceSearchOverlay by command selects
            // the query for replacement. Mouse and split focus stay separate.
            self.search.select_find_text();
        }
        if !terminal
            && self.browser.document.is_some()
            && !self.git.visible
            && !self.tools.visible
            && !self.preview
            && !self.top_hidden
        {
            self.source.view.focus_handle(cx).focus(w, cx);
            self.find_bar.native = self.source.find_source(SourceFind::Show);
        }
        if !self.find_bar.native {
            if preview {
                let page =
                    self.doc().view.focus_handle(cx).is_focused(w) || w.focused(cx).is_none();
                let field = self.search.view.focus_handle(cx).is_focused(w);
                if !self.browser.preview_focus.show(
                    mounted,
                    page,
                    field,
                    self.search.preview_query(),
                ) {
                    if w.focused(cx).is_none() {
                        let container = cx.focus_handle();
                        container.focus(w, cx);
                        self.find_bar.container = Some(container);
                    }
                    cx.notify();
                    return;
                }
                self.search.select_find_text();
            }
            let field = self.search.view.focus_handle(cx);
            let entering_terminal = terminal && !field.is_focused(w);
            field.focus(w, cx);
            if entering_terminal {
                // The first responder cannot enter an overlay that has not
                // been mounted yet. Present once before AppKit delivers the
                // next key, after the current Workbench update has returned.
                #[cfg(debug_assertions)]
                let check = (self.mode == Mode::EditTest
                    && std::env::var("WB_TERM_FIND").as_deref() == Ok("1"))
                .then(|| cx.entity().downgrade());
                w.defer(cx, move |w, cx| {
                    if field.is_focused(w) && w.is_window_active() {
                        let arena = w.draw(cx);
                        w.present_if_needed();
                        arena.clear(cx);
                        #[cfg(debug_assertions)]
                        if let Some(handle) = check.and_then(|handle| handle.upgrade()) {
                            let state = handle.read(cx);
                            let ready = state.search_terminal == Some(true)
                                && state.search.search_focused();
                            eprintln!("Find immediate_responder={ready}");
                            if !ready {
                                w.remove_window();
                            }
                        }
                    }
                });
            }
        }
        cx.notify();
    }
    pub(super) fn act(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        self.resume_quit = None;
        // A command may switch the selected deck before the mouse comes up.
        if self.end_grab(None, w, cx) && matches!(op, Op::Escape) {
            return;
        }
        if self.route_appearance(op, w, cx)
            || self.route_branch(op, w, cx)
            || self.route_quick(op, w, cx)
            || self.route_conflict(op, w, cx)
            || self.route_sync(op, w, cx)
            || self.route_round(op, w, cx)
            || self.route_file_history(op, w, cx)
            || self.route_review(op, w, cx)
        {
            return;
        }
        if self.modal == Some(Modal::Moving) {
            return;
        }
        if self.dismiss_git_options(w, cx) && matches!(op, Op::Escape | Op::Confirm) {
            return;
        }
        if self.modal == Some(Modal::TerminalClipboard) {
            self.finish_clip(op, w, cx);
            return;
        }
        if matches!(op, Op::Quit | Op::AlternateQuit) && self.modal.is_some() {
            self.quit_from_sheet(op, w, cx);
            return;
        }
        if self.modal.is_none() {
            self.sync_split(w, cx);
        }
        if self.mode == Mode::Ordinary
            && matches!(op, Op::Info | Op::ChooseCodex | Op::Finder | Op::Save)
        {
            return;
        }
        if matches!(self.modal, Some(Modal::Appearance | Modal::Background)) {
            match op {
                Op::Escape | Op::Close => self.close_background(w, cx),
                Op::Theme(a) => self.theme_action(a, w, cx),
                Op::Font(a) => self.font_action(a, w, cx),
                Op::Color(a) => self.color_action(a, w, cx),
                Op::Confirm if self.modal == Some(Modal::Background) => {
                    self.theme_action(theme::Action::Apply, w, cx)
                }
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::Fonts) {
            match op {
                Op::Escape | Op::Close => self.close_fonts(w, cx),
                Op::Font(action) => self.font_action(action, w, cx),
                Op::Confirm => self.font_action(fonts::Action::Apply, w, cx),
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::FileColors) {
            match op {
                Op::Escape | Op::Close => self.close_colors(w, cx),
                Op::Color(action) => self.color_action(action, w, cx),
                Op::Confirm => self.color_action(appearance::Action::Apply, w, cx),
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::FileHistory) {
            if matches!(op, Op::Escape | Op::Close) {
                self.close_file_history(w, cx);
            }
            return;
        }
        if self.modal == Some(Modal::Round) {
            match op {
                Op::Escape | Op::Close => self.close_round(w, cx),
                Op::Round(action) => self.round_action(action, w, cx),
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::Quick) {
            match op {
                Op::Close | Op::Quick => return self.act(Op::Escape, w, cx),
                Op::RefreshGit => return self.refresh_quick(cx),
                Op::Git => {
                    self.act(Op::Escape, w, cx);
                    self.select_workspace_pane(true, w, cx);
                    return;
                }
                Op::Escape => self.quick.close_host(cx),
                _ => return,
            }
        }
        if self.modal == Some(Modal::Configuration) {
            return self.config_action(op, w, cx);
        }
        if self.modal == Some(Modal::Remotes) {
            match op {
                Op::Sync(action) => self.sync_op(action, w, cx),
                Op::Escape | Op::Close => self.close_remotes(w, cx),
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::Sync) {
            match op {
                Op::Sync(action) => return self.sync_op(action, w, cx),
                Op::Escape if !self.git.writing => {
                    self.sync.close_host(cx);
                    self.git.generation += 1;
                    self.git.loading = false;
                }
                _ => return,
            }
        }
        if self.modal == Some(Modal::Conflict) {
            match op {
                Op::Conflict(action) => self.conflict_op(action, w, cx),
                Op::Escape | Op::Close => self.conflict_op(git::ConflictOp::Close, w, cx),
                Op::Confirm => self.conflict_op(git::ConflictOp::Confirm, w, cx),
                _ => {}
            }
            return;
        }
        if let Some(Modal::Ref(action)) = self.modal {
            if matches!(action, git::RefOp::Push(_)) {
                if self.git.writing {
                    return;
                }
                if matches!(op, Op::Escape) {
                    self.close_tag_review(cx);
                } else if !matches!(op, Op::Confirm | Op::Ref(git::RefOp::Push(_))) {
                    return;
                }
            }
            match op {
                Op::Confirm => return self.submit_ref(action, w, cx),
                Op::Ref(next) => return self.ref_op(next, w, cx),
                Op::Escape => {}
                _ => return,
            }
        }
        if matches!(self.modal, Some(Modal::Branch(_) | Modal::Switch))
            && let Op::Branch(action) = op
        {
            return self.branch_op(action, w, cx);
        }
        if self.modal == Some(Modal::Returning) {
            if self.git.writing {
                return;
            }
            match op {
                Op::ReturnDiff(staged) => {
                    return self.preview_returning(self.git.returning.selected, staged, cx);
                }
                Op::ReturnIndex => {
                    self.git.returning.index = !self.git.returning.index;
                    cx.notify();
                    return;
                }
                Op::Confirm => return self.apply_returning(w, cx),
                Op::Escape => {
                    self.git.reviews.close(cx);
                    self.git.returning.cancel();
                    self.refresh_git(cx);
                }
                _ => return,
            }
        }
        if self.modal == Some(Modal::Stash) && matches!(op, Op::IncludeUntracked) {
            self.git.timeline.untracked = !self.git.timeline.untracked;
            cx.notify();
            return;
        }
        if self.git.writing && matches!(op, Op::Quit | Op::AlternateQuit | Op::Close) {
            self.notice = "正在执行 Git 操作，请稍候".into();
            cx.notify();
            return;
        }
        if self.modal == Some(Modal::Amend) {
            if self.git.writing {
                return;
            }
            match op {
                Op::Amend => return self.open_amend(w, cx),
                Op::AmendInclude => {
                    self.git.amend.include = !self.git.amend.include;
                    cx.notify();
                    return;
                }
                Op::SubmitAmend => return self.submit_amend(w, cx),
                Op::Escape => {
                    self.git.reviews.close(cx);
                    self.git.amend.generation += 1;
                    self.git.amend.loading = false;
                }
                _ => return,
            }
        }
        if self.modal == Some(Modal::UpdateLinks) {
            if matches!(op, Op::Escape) {
                self.end_move(w, cx);
            }
            return;
        }
        if self.modal == Some(Modal::Basket) && matches!(op, Op::ClearBasket) {
            self.basket.clear();
            cx.notify();
            return;
        }
        if self.modal == Some(Modal::FileBusy) {
            return;
        }
        if self.modal == Some(Modal::Finder) {
            match op {
                Op::Escape => self.close_search(cx),
                Op::Tab(0) => return self.change_query(finder::Choice::Files, w, cx),
                Op::Tab(1) => return self.change_query(finder::Choice::Text, w, cx),
                Op::Query(choice) => return self.change_query(choice, w, cx),
                _ => return,
            }
        }
        if matches!(self.modal, Some(Modal::Restore(..))) && matches!(op, Op::RestoreApproved) {
            if self.review_ready(cx) {
                self.restore_git(w, cx);
            }
            return;
        }
        if self.modal == Some(Modal::Review) && matches!(op, Op::ReviewSave) {
            if self.editor.can_save_review {
                if self.source.revision() != self.editor.review_revision
                    || self.editor.review_reading != self.browser.reading
                    || self.source.composing()
                {
                    self.review_error(Some(tr("文档已更改。请关闭此预览后重新查看。").into()), cx);
                } else {
                    self.review_error(None, cx);
                    self.save_editor(None, w, cx);
                }
            }
            return;
        }
        if self.modal == Some(Modal::Unsaved) && matches!(op, Op::SaveAndContinue | Op::Discard) {
            self.resolve_edit(matches!(op, Op::SaveAndContinue), w, cx);
            return;
        }
        if self.modal.is_some()
            && !matches!(
                op,
                Op::Escape | Op::Confirm | Op::ReviewWindows | Op::Copy | Op::Insert
            )
        {
            return;
        }
        match op {
            Op::ReviewWindows => {
                if self.modal == Some(Modal::Quit) {
                    self.answer_quit(true, w, cx);
                } else if let Some(Modal::CloseGroup {
                    all: false,
                    ref ids,
                    ref running,
                }) = self.modal
                {
                    self.review_tabs(ids.clone(), running.clone(), w, cx);
                }
            }
            Op::Amend => self.open_amend(w, cx),
            Op::AmendInclude | Op::SubmitAmend => return,
            Op::ReturnDiff(_) | Op::ReturnIndex => return,
            Op::Blame => self.toggle_blame(cx),
            Op::FileHistory(focused) => self.open_file_history(focused, w, cx),
            Op::Ref(action) => self.ref_op(action, w, cx),
            Op::Sync(action) => self.sync_op(action, w, cx),
            Op::Conflict(action) => self.conflict_op(action, w, cx),
            Op::FinishGit(abort) => self.finish_operation(abort, w, cx),
            Op::Branch(action) => self.branch_op(action, w, cx),
            Op::GitPages => {
                if !self.git.writing {
                    self.open_git_pages(w, cx)
                }
            }
            Op::ClearHistory => self.git.timeline.field.set_query(tr("搜索提交"), Some("")),
            Op::IncludeUntracked => return,
            Op::SaveStash => {
                if self.git.visible
                    && self.git.page == git::Page::Stash
                    && !self.git.loading
                    && !self.git.writing
                    && self.git.repo.is_some()
                {
                    self.git.timeline.field.set_query(tr("说明"), Some(""));
                    self.git.timeline.untracked = false;
                    self.open_modal(Modal::Stash, w, cx)
                }
            }
            Op::Revision(action) => self.revision_action(action, w, cx),
            Op::Theme(a) => self.theme_action(a, w, cx),
            Op::Font(action) => self.font_action(action, w, cx),
            Op::Color(action) => self.color_action(action, w, cx),
            Op::Round(action) => self.round_action(action, w, cx),
            Op::Quick => self.open_quick(w, cx),
            Op::Git => self.toggle_git(w, cx),
            Op::RefreshGit => self.refresh_git_from_bar(cx),
            Op::GitAction(action) => self.git_action(action, w, cx),
            Op::StageGit => self.stage_git(false, w, cx),
            Op::StageHunk => self.stage_git(true, w, cx),
            Op::CommitGit => self.commit_git(cx),
            Op::Hunk(index) => {
                self.git.hunk = index;
                self.git.paint();
                cx.notify();
            }
            Op::CollectDiff => self.collect_diff(cx),
            Op::Pins => self.pins_menu(w, cx),
            Op::Locate => {
                if let Some(doc) = &self.browser.document {
                    self.locate_file(doc.path.clone(), cx);
                    self.tree_focus.focus(w, cx);
                }
            }
            Op::ClearTreeFilter => {
                self.clear_filter();
                self.filter.view.focus_handle(cx).focus(w, cx);
                cx.notify();
            }
            Op::Filter => {
                self.browser.filter_open = !self.browser.filter_open;
                if self.browser.filter_open {
                    self.filter.view.focus_handle(cx).focus(w, cx)
                } else {
                    self.clear_filter();
                    self.tree_focus.focus(w, cx)
                }
            }
            Op::FileMenu => {
                let (path, dir, _) = self.tree_target();
                self.tree_menu(path, dir, w, cx);
            }
            Op::Finder => self.open_finder(String::new(), w, cx),
            Op::Query(_) => return,
            Op::Review | Op::Compare => {
                if !self.git.writing && !self.editor.saving {
                    self.review(matches!(op, Op::Compare), w, cx)
                }
            }
            Op::ReviewSave | Op::RestoreApproved => return,
            Op::Save => self.save_editor(None, w, cx),
            Op::SaveAndContinue | Op::Discard => return,
            Op::Navigate(direction) => self.navigate(direction, w, cx),
            Op::RefreshTree => {
                self.quick.invalidate(false);
                self.refresh_tree(cx)
            }
            Op::Reload => {
                if !self.guard_edit(Intent::Reload, w, cx)
                    && let Some(doc) = &self.browser.document
                {
                    self.visit_result(browser::Visit::Tab(doc.path.clone()), w, cx);
                }
            }
            Op::Symbols => self.open_symbols(w, cx),
            Op::FindDocument => {
                self.open_search(false, w, cx);
            }
            Op::Task(action) => self.task_action(action, w, cx),
            Op::Close
                if self.search_terminal == Some(true)
                    && self.search.view.focus_handle(cx).is_focused(w) =>
            {
                self.act(Op::Escape, w, cx);
            }
            Op::Close if self.tools.visible && self.close_service(false, w, cx) => {}
            Op::Close
                if self
                    .deck()
                    .is_some_and(|d| d.multiple() && d.focus_id(w, cx).is_some()) =>
            {
                self.sync_split(w, cx);
                let d = self.deck().unwrap();
                if d.focused_pane(w, cx).is_some_and(|pane| !pane.busy()) {
                    self.split(splits::Operation::Remove, w, cx);
                } else {
                    let target = d.view.focus_handle(cx);
                    self.open_modal(Modal::CloseSplit(target), w, cx)
                }
            }
            Op::Close if ghostty_host::titles::quick_host(w) => {
                ghostty_host::titles::quick_present(w, false);
                cx.defer(menu::refresh);
            }
            Op::Close if self.mode == Mode::Ordinary => self.close_terminal_surface(w, cx),
            Op::Close
                if self.mode.dynamic() && self.pages.selected.is_none() && !self.tools.visible =>
            {
                self.close_project_surface(w, cx)
            }
            Op::Close if self.pages.selected.is_some() || self.tools.visible => {
                self.close_tab_action(w, cx)
            }
            Op::Close => {
                if self.git.writing
                    || self.tools.config_pending
                    || self.guard_edit(Intent::CloseWindow, w, cx)
                {
                    return;
                }
                if self.tools.busy() || self.pages.busy() || self.shells.iter().any(Deck::busy) {
                    self.open_modal(Modal::Close, w, cx);
                } else {
                    self.close_authorized(w, cx);
                }
            }
            Op::ClearBasket => return,
            Op::Collect => {
                if let Some(doc) = &self.browser.document {
                    let item = basket::Item::file(
                        &doc.path,
                        &self.source.text().unwrap_or_default(),
                        if self.preview {
                            None
                        } else {
                            self.source.selection_utf16()
                        },
                    );
                    self.collect_item(item, cx);
                }
            }
            Op::Basket => {
                self.notice.clear();
                self.basket.insertion_error = None;
                self.open_modal(Modal::Basket, w, cx);
                self.show_basket(w, cx);
            }
            Op::Draft => {
                if matches!(
                    self.mode,
                    Mode::Interactive | Mode::Files | Mode::RestoreFiles | Mode::EditTest
                ) {
                    let Some(doc) = &self.browser.document else {
                        return;
                    };
                    self.draft = codex::reference(
                        &doc.path,
                        &self.source.text().unwrap_or_default(),
                        if self.preview {
                            None
                        } else {
                            self.source.selection_utf16()
                        },
                    );
                    self.notice.clear();
                    self.open_modal(Modal::Draft, w, cx);
                    return;
                }
                if !cfg!(debug_assertions) {
                    return;
                }
                let (name, text) = FILES[self.file];
                self.draft = codex::draft(
                    name,
                    text,
                    if self.preview {
                        None
                    } else {
                        self.source.lines()
                    },
                );
                self.notice.clear();
                self.open_modal(Modal::Draft, w, cx);
            }
            Op::Insert => {
                let basket = self.modal == Some(Modal::Basket);
                if basket {
                    let Some((request, _)) = self.basket.input.as_deref().and_then(Pane::query)
                    else {
                        return;
                    };
                    let Some(draft) = self.basket.items.draft(&request) else {
                        return;
                    };
                    self.draft = draft;
                } else if self.modal != Some(Modal::Draft) {
                    return;
                }
                let index = self.modal.as_ref().and_then(|modal| self.draft_tab(modal));
                if let Some(index) = index
                    && let Some((path, (target, session))) =
                        self.cli.as_deref().zip(self.draft_target.as_ref())
                    && self.shells[index].session_footer().as_ref() == Some(session)
                    && self.shells[index].insert_draft(&self.engine, path, *target, &self.draft)
                {
                    if basket {
                        self.basket.reset_request()
                    }
                    let from_tools = self.tools.visible;
                    self.notice = tr("草稿已排入终端，请在 Codex 中检查后发送").into();
                    self.previous = Some(self.shells[index].view.focus_handle(cx));
                    self.act(Op::Escape, w, cx);
                    if from_tools {
                        self.show_tools(false, w, cx);
                    }
                    if self.mode == Mode::Interactive && (from_tools || self.active != index) {
                        self.focus_existing_terminal(index, w, cx);
                    } else if self.mode == Mode::CliTest && self.active != index {
                        self.act(Op::Tab(index), w, cx);
                    }
                } else {
                    let pane = &self.shells[self.active];
                    self.draft_target = None;
                    if basket {
                        self.basket.insertion_error = Some(
                            if self.current_codex()
                                && self.cli.as_deref().is_some_and(|cli| pane.verified(cli))
                            {
                                tr("无法填入草稿。请确认 Codex 窗格已打开并可输入。")
                            } else {
                                tr("Codex 当前不在前台运行。请在下方窗格启动或恢复 Codex，再重试。")
                            },
                        );
                    } else {
                        self.notice =
                            tr("无法填入。请检查 Codex 前台进程和输入框，重新打开草稿。").into();
                    }
                }
            }
            Op::Copy => {
                if self.modal != Some(Modal::Draft) {
                    return;
                }
                if self.engine.copy(&self.draft) {
                    self.notice = tr("已复制草稿").into();
                    self.act(Op::Escape, w, cx);
                } else {
                    self.notice = tr("无法写入剪贴板").into();
                }
            }
            Op::File(n) => {
                if !cfg!(debug_assertions) {
                    return;
                }
                self.notice.clear();
                self.clear_find();
                self.file = n;
                self.preview = n == 0;
                self.source.load(FILES[n].1);
                self.doc().view.focus_handle(cx).focus(w, cx);
            }
            Op::Preview(p) => {
                if self.preview == p {
                    return;
                }
                if !p {
                    self.show_source(cx);
                } else if self.browser.document.is_some() {
                    self.clear_document_find();
                    self.ensure_web(w, cx);
                    self.render_preview(cx);
                } else {
                    self.preview = true;
                }
                self.doc().view.focus_handle(cx).focus(w, cx);
                self.restore_preview_find(w, cx);
            }
            Op::ChooseCodex => self.choose_codex(w, cx),
            Op::AddTerminal(codex) => self.add_terminal(codex, Launch::New, w, cx),
            Op::CloseTerminal(id) => {
                if id != 0 && self.terminals.tabs.iter().any(|t| t.id == id) {
                    self.open_modal(
                        Modal::CloseTerminal(id, Self::group_ids(false, w, cx)),
                        w,
                        cx,
                    )
                }
            }
            Op::Tab(n) if self.mode.dynamic() => self.switch_terminal(n, w, cx),
            Op::Tab(n) => {
                if n == 2 && !matches!(self.mode, Mode::Interactive | Mode::CliTest) {
                    return;
                }
                self.clear_find();
                self.notice.clear();
                if self
                    .shells
                    .get(n)
                    .is_none_or(|d| !d.multiple() && d.exited())
                {
                    let v = if n == 2 || (n == 3 && self.mode == Mode::CliTest) {
                        self.cli = codex::discover();
                        let Some(path) = &self.cli else {
                            self.notice = "未找到 Codex CLI".into();
                            cx.notify();
                            return;
                        };
                        let Some(v) = self.engine.codex(path, Launch::New, w, cx) else {
                            self.notice = "Codex 启动失败".into();
                            cx.notify();
                            return;
                        };
                        v
                    } else {
                        self.engine.pane(Kind::Terminal, w, cx)
                    };
                    menu::reserve(&v);
                    v.view.reserve_action::<ShowFiles>();
                    v.view.reserve_action::<ShowGit>();
                    v.view.reserve_action::<Find>();
                    v.view.reserve_action::<NextMatch>();
                    v.view.reserve_action::<PreviousMatch>();
                    v.view.reserve_action::<ToggleFull>();
                    v.view.reserve_action::<Quit>();
                    v.view.reserve_action::<CloseWindow>();
                    v.view.reserve_action::<First>();
                    v.view.reserve_action::<Second>();
                    v.view.reserve_action::<Info>();
                    if self.shells.len() == n {
                        self.shells.push(v.into())
                    } else {
                        self.shells[n] = v.into();
                    }
                }
                self.shells[self.active].show(false);
                self.active = n;
                if self.mode == Mode::Interactive {
                    self.finder.input.bind_query(&self.shells[n]);
                }
                self.verified = false;
                self.exited = false;
                self.shells[n].show(true);
                self.metrics = self.shells[n].metrics();
                self.shells[n].view.focus_handle(cx).focus(w, cx);
            }
            Op::Find | Op::Match(_) => {
                self.sync_split(w, cx);
                // BASIC's Find command targets the open file when a field
                // editor owns focus. Next/Previous still navigate the
                // current terminal query from its input field.
                let terminal_field = self.search_terminal == Some(true)
                    && self.search.view.focus_handle(cx).is_focused(w)
                    && (matches!(op, Op::Match(_)) || !self.file_find_available());
                let terminal = self.mode == Mode::Ordinary
                    || self.pages.current().is_some()
                    || self.tools.service_target(w, cx).is_some()
                    || !self.tools.visible
                        && (self.top_hidden
                            || (matches!(
                                self.mode,
                                Mode::Interactive
                                    | Mode::Files
                                    | Mode::RestoreFiles
                                    | Mode::EditTest
                            ) && !self.git.visible
                                && self.browser.document.is_none())
                            || self.shells[self.active].view.focus_handle(cx).is_focused(w)
                            || terminal_field);
                if !terminal && (self.git.writing || self.editor.saving) {
                    return;
                }
                if let Op::Match(backwards) = op {
                    // BASIC forwards navigation to the first responder. It
                    // never starts a new terminal query just to navigate.
                    if terminal && self.search_terminal != Some(true) {
                        if let Some(p) = self.deck() {
                            p.terminal_command(if backwards {
                                ghostty_host::TerminalCommand::PreviousMatch
                            } else {
                                ghostty_host::TerminalCommand::NextMatch
                            });
                        }
                        return;
                    }
                    if !terminal && self.file_find_available() && !self.preview {
                        self.source.find_source(if backwards {
                            SourceFind::Previous
                        } else {
                            SourceFind::Next
                        });
                        return;
                    }
                }
                if !matches!(op, Op::Match(_)) || self.search_terminal != Some(terminal) {
                    self.open_search(terminal, w, cx);
                }
                if let Op::Match(backwards) = op
                    && self.search_terminal == Some(terminal)
                {
                    self.search.search_step(backwards);
                }
            }
            Op::Escape if self.readonly_info.is_some() && self.modal.is_none() => {
                self.dismiss_readonly(cx)
            }
            Op::Escape => {
                ordinary::undo::cancel_pending(w, cx);
                self.cancel_window_undo(cx);
                if self.files.drag.take().is_some() || self.cancel_tab_drag() {
                    cx.notify();
                    return;
                }
                if cx.stop_active_drag(w) {
                    return;
                }
                if self.git_sheet_open() {
                    self.close_branch(cx);
                }
                if self.modal == Some(Modal::Basket) {
                    self.close_basket(cx);
                }
                if self.git_prompt_open()
                    || matches!(
                        self.modal,
                        Some(
                            Modal::NativeTabs(..)
                                | Modal::Close
                                | Modal::CloseGroup { .. }
                                | Modal::ReviewTab(_)
                                | Modal::CloseTerminal(..)
                                | Modal::CloseSplit(_)
                                | Modal::Quit
                                | Modal::ClosePages(_)
                                | Modal::Abort(..)
                                | Modal::Unsaved
                                | Modal::GitSave(_)
                        )
                    )
                {
                    self.clear_ref_prompt();
                    self.quitting = None;
                    if self.modal == Some(Modal::Unsaved) {
                        self.cancel_unsaved();
                    }
                    ghostty_host::titles::close_prompt(w, ghostty_host::titles::ClosePrompt::Clear);
                }
                if matches!(self.modal, Some(Modal::Review | Modal::Restore(..))) {
                    self.dismiss_review(cx);
                }
                if self.modal == Some(Modal::GitPages) {
                    self.close_git_pages(cx);
                }
                if self.modal == Some(Modal::Symbols) {
                    self.close_symbols(cx);
                }
                if matches!(self.modal, Some(Modal::FilePrompt(..))) {
                    self.files.prompt = None;
                }
                if matches!(self.modal, Some(Modal::CodexNote(_))) {
                    self.terminals.note_prompt = None;
                }
                if self.modal.take().is_some() {
                    if let Some(previous) = self.previous.take() {
                        previous.focus(w, cx);
                    }
                } else if let Some(origin) = self.search_origin.take() {
                    let preview = self.search_terminal == Some(false)
                        && self.file_find_available()
                        && self.preview;
                    let removed_focus = self.search.view.focus_handle(cx).is_focused(w);
                    self.end_active_find();
                    if preview {
                        self.browser
                            .preview_focus
                            .dismiss(removed_focus, &self.browser.preview_query);
                        // Only a disappearing field loses first responder.
                        // Escape in the preview leaves WebKit in control.
                        if removed_focus {
                            w.blur(cx);
                        }
                    } else {
                        origin.focus(w, cx);
                    }
                } else if self.git.visible && self.git.split.compact() {
                    self.git.split.detail = false;
                    self.focus_git_list(w, cx);
                }
            }
            Op::ClipRemember => {}
            Op::Info => {
                if cfg!(debug_assertions) && self.mode != Mode::Interactive {
                    self.open_modal(Modal::Info, w, cx)
                }
            }
            Op::Quit | Op::AlternateQuit => self.request_quit(op, w, cx),
            Op::Confirm => {
                match self.modal {
                    Some(Modal::GitSave(ref plan)) => self.confirm_git_save(plan.clone(), w, cx),
                    Some(Modal::Abort(..)) => self.finish_operation(true, w, cx),
                    Some(Modal::Revision(..) | Modal::Stash) => self.confirm_revision(w, cx),
                    Some(Modal::Restore(..)) => return,
                    Some(Modal::Quit) => self.answer_quit(false, w, cx),
                    Some(Modal::NativeTabs(scope, ref ids, target)) => {
                        self.finish_native_tabs(scope, ids.clone(), target, w, cx)
                    }
                    Some(Modal::ReviewTab(ref ids)) => {
                        let queue = ids.clone();
                        self.act(Op::Escape, w, cx);
                        if self.mode == Mode::Ordinary {
                            self.next_review(queue, w, cx);
                            self.remember_terminal_close(w, cx);
                            self.close_authorized(w, cx);
                        }
                    }
                    Some(Modal::CloseGroup {
                        all,
                        ref ids,
                        ref running,
                    }) => {
                        if self.running_tabs(ids, w, cx).iter().any(|(id, now)| {
                            !running
                                .iter()
                                .any(|(old_id, before)| id == old_id && before.covers(now))
                        }) {
                            let same = *ids == Self::group_ids(all, w, cx);
                            self.act(Op::Escape, w, cx);
                            if same {
                                self.request_close(all, w, cx);
                            }
                        } else {
                            self.finish_close(all, ids.clone(), w, cx)
                        }
                    }
                    Some(Modal::CloseSplit(ref target)) => {
                        let target = target.clone();
                        self.act(Op::Escape, w, cx);
                        if target.is_focused(w)
                            && !self.close_service(true, w, cx)
                            && self
                                .deck()
                                .is_some_and(|d| d.multiple() && d.view.focus_handle(cx) == target)
                        {
                            self.split(splits::Operation::Remove, w, cx);
                        }
                    }
                    Some(Modal::ClosePages(ref plan)) => self.finish_pages(plan.clone(), w, cx),
                    Some(Modal::CloseTerminal(id, ref group)) => {
                        let unchanged = *group == Self::group_ids(false, w, cx);
                        self.act(Op::Escape, w, cx);
                        if unchanged {
                            self.remove_terminal(id, w, cx);
                        }
                    }
                    Some(Modal::Close) => {
                        self.act(Op::Escape, w, cx);
                        if !self.git.writing
                            && !self.tools.config_pending
                            && !self.guard_edit(Intent::CloseWindow, w, cx)
                        {
                            self.close_authorized(w, cx);
                        }
                    }
                    _ => {}
                }
                return;
            }
            Op::ToggleTop => {
                if self.git.writing {
                    return;
                }
                self.clear_document_find();
                self.drag = None;
                self.top_hidden = !self.top_hidden;
                self.persist_layout();
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
            }
            Op::Reset => {
                self.top_hidden = false;
                self.layout = Layout::default();
                self.persist_layout();
            }
        }
        cx.notify()
    }
}
