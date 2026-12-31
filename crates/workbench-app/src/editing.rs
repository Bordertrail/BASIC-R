mod copy;
mod recovery;
mod review;
use super::*;
use workbench_core::navigation::Scope;

#[derive(Clone)]
pub(super) enum Intent {
    FinishGit(bool, u64),
    TreeChange(std::sync::Arc<git::TreeRequest>),
    SwitchBranch(std::sync::Arc<git::SwitchRequest>),
    GitSave(std::sync::Arc<git::Draft>),
    Paste(WindowHandle<Workbench>, PathBuf, isize),
    Trash(file_menu::TrashRequest),
    Reload,
    Visit(browser::Visit),
    CloseTabs(PathBuf, Scope),
    Pages(page_close::Plan),
    CloseProject(projects::ProjectClose),
    CloseWindow,
    CloseAll,
    Quit(Op),
}

#[derive(Default)]
pub(super) struct Editor {
    checkpoint: recovery::Checkpoint,
    pub dirty: bool,
    pub(super) composing: bool,
    pub caret: [usize; 2],
    pub saving: bool,
    pub(super) revision: u64,
    sheet: Option<WindowHandle<review::ReviewSheet>>,
    review_id: u64,
    pub review_reading: u64,
    pub review_revision: u64,
    pub can_save_review: bool,
    pub review: String,
    pending: Option<Intent>,
}

impl Workbench {
    pub(super) fn review(&mut self, compare: bool, w: &mut Window, cx: &mut Context<Self>) {
        if compare && self.browser.external.as_ref().is_some_and(Result::is_err) {
            return;
        }
        let Some(doc) = self
            .browser
            .document
            .as_ref()
            .filter(|d| d.viewer.is_none())
            .cloned()
        else {
            return;
        };
        let Some(text) = self.source.text() else {
            return;
        };
        let revision = self.source.revision();
        let id = self.browser.reading;
        self.editor.can_save_review = false;
        self.editor.review_revision = revision;
        self.editor.review_reading = id;
        self.editor.review_id = self.editor.review_id.wrapping_add(1);
        self.editor.review.clear();
        self.open_modal(Modal::Review, w, cx);
        self.show_review(compare, Some((doc, text)), w, cx);
    }

    pub(super) fn can_save_source(&self, w: &Window, cx: &App) -> bool {
        self.mode != Mode::Ordinary
            && self.tree_available()
            && !self.preview
            && !self.editor.saving
            && self.browser.document.is_some()
            && self.source.view.focus_handle(cx).is_focused(w)
            && !self.source.composing()
    }

    pub(super) fn unsaved(&self) -> bool {
        self.editor.saving
            || self.browser.document.as_ref().is_some_and(|doc| {
                doc.viewer.is_none()
                    && (self.source.composing()
                        || !self.source.matches_source(&doc.text, doc.utf16_len))
            })
    }

    pub(super) fn poll_editor(&mut self, cx: &mut Context<Self>) {
        let composing = self.browser.document.is_some() && self.source.composing();
        // A marked range can change without advancing the committed revision.
        // Revalidate the menu even if the caret returns to its old position.
        if self.editor.composing != composing {
            self.editor.composing = composing;
            cx.notify();
        }
        if self.browser.document.is_none() || composing {
            return;
        }
        let caret = self.source.caret();
        if self.editor.caret != caret {
            self.editor.caret = caret;
            cx.notify();
        }
        let revision = self.source.revision();
        let changed = self.editor.revision != revision;
        if changed {
            self.editor.revision = revision;
            self.editor.dirty = self.unsaved();
            self.schedule_highlight(cx);
            cx.notify();
        }
        self.poll_edit_checkpoint(changed);
    }

    pub(super) fn guard_edit(
        &mut self,
        intent: Intent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.editor.saving || self.source.composing() {
            self.notice = if self.editor.saving {
                tr("正在保存，请稍候")
            } else {
                tr("请先完成输入法组词")
            }
            .into();
            cx.notify();
            return true;
        }
        if !self.unsaved() {
            self.clear_edit_checkpoint();
            return false;
        }
        if self.modal == Some(Modal::Unsaved) {
            return true;
        }
        let Some(doc) = &self.browser.document else {
            return true;
        };
        let name = doc.path.file_name().unwrap_or_default().to_string_lossy();
        let title = tr("保存对 {} 的改动？").replace("{}", &name);
        if !ghostty_host::titles::begin_edit_prompt(w, &title, tr("保存"), tr("放弃"), tr("取消"))
        {
            self.notice = tr("无法打开保存确认窗口。").into();
            cx.notify();
            return true;
        }
        self.editor.pending = Some(intent);
        self.open_modal(Modal::Unsaved, w, cx);
        true
    }

    pub(super) fn cancel_unsaved(&mut self) {
        self.editor.pending = None;
    }

    fn resume(&mut self, intent: Intent, saved: bool, w: &mut Window, cx: &mut Context<Self>) {
        match intent {
            Intent::Paste(target, folder, version) => self.resume_cut(target, folder, version, cx),
            Intent::Trash(request) => self.finish_trash(request, saved, w, cx),
            Intent::FinishGit(abort, generation) => self.resume_operation(abort, generation, cx),
            Intent::GitSave(plan) => self.after_git_save(plan, w, cx),
            Intent::TreeChange(plan) => self.resume_tree_change(plan, saved, cx),
            Intent::SwitchBranch(plan) => self.resume_switch(plan, w, cx),
            Intent::Reload => self.act(Op::Reload, w, cx),
            Intent::Visit(visit) => self.open_visit(visit, w, cx),
            Intent::CloseTabs(path, scope) => self.close_tabs(&path, scope, w, cx),
            Intent::Pages(plan) => self.finish_pages(plan, w, cx),
            Intent::CloseProject(plan) => self.finish_project_close(plan, w, cx),
            Intent::CloseWindow => self.request_close(false, w, cx),
            Intent::CloseAll => self.request_close(true, w, cx),
            Intent::Quit(op) => self.act(op, w, cx),
        }
    }

    pub(super) fn resolve_edit(&mut self, save: bool, w: &mut Window, cx: &mut Context<Self>) {
        let next = self.editor.pending.take();
        self.act(Op::Escape, w, cx);
        if save {
            self.save_editor(next, w, cx);
            return;
        }
        // A rejected or partially completed Trash request must leave the
        // buffer editable until the open file really has been moved.
        if !matches!(next, Some(Intent::Trash(_)))
            && let Some(doc) = &self.browser.document
        {
            self.source.load(&doc.text);
            self.clear_edit_checkpoint();
            self.editor = Editor::default();
        }
        if let Some(intent) = next {
            self.resume(intent, false, w, cx);
        }
    }

    pub(super) fn save_editor(
        &mut self,
        next: Option<Intent>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.saving || self.source.composing() {
            return;
        }
        let Some(document) = self
            .browser
            .document
            .as_ref()
            .filter(|d| d.viewer.is_none())
            .cloned()
        else {
            return;
        };
        let Some(text) = self.source.text() else {
            self.notice = tr("无法读取编辑内容，未保存").into();
            cx.notify();
            return;
        };
        if text == document.text {
            self.clear_edit_checkpoint();
            if let Some(intent) = next {
                self.resume(intent, false, w, cx);
            }
            return;
        }
        self.browser.reading += 1;
        self.editor.saving = true;
        self.source.set_editable(false);
        let root = self.session.root.clone();
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { document.save(&root, &text) })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.editor.saving = false;
                s.source.set_editable(true);
                match result {
                    Ok(saved) => {
                        if s.modal == Some(Modal::Review) {
                            s.act(Op::Escape, w, cx);
                        }
                        s.saved_cut(&saved, cx);
                        s.browser.document = Some(saved);
                        s.browser.external = None;
                        s.refresh_tree(cx);
                        s.editor.dirty = s.unsaved();
                        if !s.editor.dirty {
                            s.clear_edit_checkpoint();
                        }
                        s.browser.error = None;
                        s.notice = tr("已保存").into();
                        if !s.editor.dirty
                            && let Some(intent) = next
                        {
                            s.resume(intent, true, w, cx);
                        }
                    }
                    Err(error) => {
                        if matches!(
                            next,
                            Some(
                                Intent::GitSave(_)
                                    | Intent::SwitchBranch(_)
                                    | Intent::TreeChange(_)
                            )
                        ) {
                            s.git.error = Some(language::document_error(&error));
                        }
                        s.editor.dirty = true;
                        s.notice.clear();
                        if let Some(recovery) = error.get_ref().and_then(|err| {
                            err.downcast_ref::<workbench_services::files::SaveRecovery>()
                        }) {
                            if s.modal == Some(Modal::Review) {
                                s.act(Op::Escape, w, cx);
                            }
                            let detail = language::document_error(&error);
                            s.browser.error = Some(detail.clone());
                            let backup = recovery.backup.clone();
                            let engine = s.engine.clone();
                            let choice = w.prompt(
                                PromptLevel::Critical,
                                tr("保存后需要核对文件"),
                                Some(&detail),
                                &[tr("在访达中显示保留的文件"), tr("关闭")],
                                cx,
                            );
                            cx.spawn(async move |this, cx| {
                                if choice.await == Ok(0)
                                    && (!backup.is_file()
                                        || !engine
                                            .file_action(&backup, ghostty_host::FileAction::Reveal))
                                {
                                    let _ = this.update(cx, |s, cx| {
                                        s.browser.error = Some(
                                            tr("无法定位保留的文件。{}").replace("{}", &detail),
                                        );
                                        cx.notify()
                                    });
                                }
                            })
                            .detach();
                        } else {
                            let detail = language::document_error(&error);
                            s.review_error(Some(detail.clone()), cx);
                            s.browser.error = Some(tr("保存失败。{}").replace("{}", &detail));
                        }
                        s.refresh_tree(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Workbench {
    pub(super) fn check_editing(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        if step.is_multiple_of(50) || (137..=149).contains(&step) {
            static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
            eprintln!(
                "Editing step={step} elapsed={:?}",
                START.get_or_init(std::time::Instant::now).elapsed()
            );
        }
        #[cfg(debug_assertions)]
        if step >= 32 && std::env::var_os("WB_REVIEW_SHOTS").is_some() {
            self.review_edge_cases(step, w, cx);
            return;
        }
        if (855..906).contains(&step) {
            let n = step - 855;
            if !self.check_title_sheet(n, w, cx) {
                eprintln!("Edit failed title step={n}");
                return cx.quit();
            }
            if let Some(label) = match n {
                4 => Some(c"title-sheet"),
                10 => Some(c"named-tab"),
                _ => None,
            } {
                w.refresh();
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(self.pages.current().unwrap(), label);
            }
            return;
        }
        let step = if step >= 906 { step - 51 } else { step };
        use file_menu::Action;
        let path = PathBuf::from("编辑.txt");
        let renamed = PathBuf::from("已改名.txt");
        let file = self.session.root.join(&path);
        if let Some(label) = match step {
            6 => Some(c"save-review"),
            19 => Some(c"external"),
            24 => Some(c"review"),
            30 => Some(c"review-stale"),
            72 => Some(c"tree-filter"),
            101 => Some(c"move"),
            121 => Some(c"staged"),
            141 => Some(c"changes"),
            151 => Some(c"restore-file"),
            154 => Some(c"restore"),
            175 => Some(c"amend"),
            184 => Some(c"git-pages"),
            233 => Some(c"board-single"),
            235 => Some(c"branch-create"),
            191 => Some(c"history"),
            219 => Some(c"stash"),
            237 => Some(c"switch"),
            251 => Some(c"board"),
            257 => Some(c"returning-diff"),
            259 => Some(c"returning"),
            279 => Some(c"tags"),
            309 => Some(c"compact"),
            328 => Some(c"conflict"),
            345 => Some(c"worktrees"),
            369 => Some(c"sync"),
            373 => Some(c"remotes"),
            396 => Some(c"remotes-edit"),
            383 => Some(c"push"),
            424 => Some(c"file-history"),
            431 => Some(c"file-history-empty"),
            450 => Some(c"tools"),
            459 => Some(c"task-log"),
            462 => Some(c"draft"),
            486 => Some(c"services"),
            542 => Some(c"configuration"),
            565 => Some(c"environment"),
            598 => Some(c"quick-switch"),
            604 => Some(c"quick"),
            613 => Some(c"round-start"),
            632 => Some(c"round-diff"),
            647 => Some(c"round-end"),
            660 => Some(c"colors"),
            671 => Some(c"colored-tree"),
            679 => Some(c"fonts"),
            690 => Some(c"font-tree"),
            707 => Some(c"appearance-trigger"),
            711 => Some(c"background-sheet"),
            721 => Some(c"paper"),
            731 => Some(c"custom-background"),
            741 => Some(c"custom-tree"),
            846 => Some(c"workspace"),
            854 => Some(c"shell-page"),
            888 => Some(c"terminal-path"),
            894 => Some(c"source-find"),
            905 => Some(c"terminal-find"),
            936 => Some(c"terminal-locked"),
            951 => Some(c"palette"),
            958 => Some(c"palette-filter"),
            _ => None,
        } {
            w.refresh();
            if step == 707 {
                #[cfg(debug_assertions)]
                self.capture_appearance_trigger(w, cx);
            } else if matches!(step, 6 | 24 | 30 | 151 | 154) {
                self.capture_review(label, cx);
            } else if matches!(step, 235 | 237 | 598) {
                self.capture_branch(label, cx);
            } else if matches!(step, 424 | 431) {
                self.capture_file_history(label, cx);
            } else if matches!(step, 613 | 632 | 647) {
                self.capture_round(label, cx);
            } else if matches!(step, 175 | 257 | 259) {
                self.capture_git_review(label, cx);
            } else if matches!(step, 373 | 396) {
                self.capture_remotes(label, cx);
            } else if step == 383 {
                self.capture_sync(label, cx);
            } else if step == 328 {
                self.capture_conflict(label, cx);
            } else if step == 184 {
                #[cfg(debug_assertions)]
                self.capture_git_pages(label, cx);
            } else if step == 604 {
                #[cfg(debug_assertions)]
                self.capture_quick(label, cx);
            } else if step == 542 {
                self.config_capture(label, cx);
            } else if matches!(step, 660 | 679 | 711 | 731) {
                #[cfg(debug_assertions)]
                self.capture_style(label, cx);
            } else {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(&self.shells[0], label);
            }
        }
        let success = match step {
            2 => {
                self.read_file(path, w, cx);
                true
            }
            4 => {
                let ok = self.source.edit_probe();
                self.act(Op::Reload, w, cx);
                ok && self.modal == Some(Modal::Unsaved)
            }
            5 => {
                self.act(Op::Escape, w, cx);
                let ok = self.unsaved() && self.source.text().as_deref() == Some("修改😀");
                self.act(Op::Review, w, cx);
                ok
            }
            7 => {
                let ok = self.editor.can_save_review && self.editor.review.contains("+修改😀");
                #[cfg(debug_assertions)]
                self.click_review("save", cx);
                ok
            }
            10 => {
                let ok = !self.unsaved()
                    && std::fs::read_to_string(&file)
                        .as_deref()
                        .is_ok_and(|t| t == "\u{feff}修改😀");
                if !ok {
                    eprintln!("Edit save failed {:?}", self.browser.error);
                }
                if ok {
                    std::fs::write(&file, "clean update").unwrap();
                }
                ok
            }
            13 => {
                let ok = self.source.text().as_deref() == Some("clean update");
                if ok {
                    self.source.load("local draft");
                    std::fs::write(&file, "external").unwrap();
                }
                ok
            }
            20 => {
                let ok = self.browser.external.is_some() && self.unsaved();
                self.act(Op::Compare, w, cx);
                ok
            }
            26 => {
                let ok = !self.editor.can_save_review && self.comparison_probe(cx);
                self.act(Op::Escape, w, cx);
                self.act(Op::Save, w, cx);
                if ok {
                    eprintln!("Edit clean_reload=true dirty_kept=true review=true");
                }
                ok
            }
            28 => {
                let ok = self.browser.error.is_some() && !self.editor.saving;
                self.act(Op::Review, w, cx);
                ok
            }
            31 => {
                let ok = !self.editor.can_save_review && self.stale_probe(cx);
                self.act(Op::ReviewSave, w, cx);
                let blocked = ok && !self.editor.saving && self.modal == Some(Modal::Review);
                self.act(Op::Escape, w, cx);
                if blocked {
                    eprintln!("Review capture diff=true stale_blocked=true");
                }
                blocked
            }
            32 => {
                let ok = self.unsaved()
                    && self.browser.error.is_some()
                    && self.source.text().as_deref() == Some("local draft")
                    && std::fs::read_to_string(&file)
                        .as_deref()
                        .is_ok_and(|t| t == "external");
                self.act(Op::Quit, w, cx);
                ok && self.modal == Some(Modal::Unsaved)
            }
            33 => {
                self.act(Op::Escape, w, cx);
                if self.unsaved() {
                    eprintln!("Edit cancellation=true saved=true conflict=true draft=true");
                }
                self.act(Op::Reload, w, cx);
                self.act(Op::Discard, w, cx);
                true
            }
            38 => {
                self.file_action(path.clone(), false, Action::Pin, w, cx);
                self.file_action(path, false, Action::Rename, w, cx);
                #[cfg(debug_assertions)]
                self.test_file_answer(Some("已改名.txt"), None);
                matches!(self.modal, Some(Modal::FilePrompt(..)))
            }
            46 => {
                let ok = !file.exists()
                    && self.session.root.join(&renamed).is_file()
                    && self.files.pinned == [renamed.clone()]
                    && self.browser.navigation.tabs() == [renamed.clone()]
                    && self
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.path == renamed)
                    && !self.unsaved();
                self.file_action(renamed, false, Action::Duplicate, w, cx);
                ok
            }
            53 => {
                let ok = std::fs::read_to_string(self.session.root.join("已改名 副本.txt"))
                    .as_deref()
                    .is_ok_and(|s| s == "external");
                self.file_action(renamed, false, Action::Trash, w, cx);
                #[cfg(debug_assertions)]
                self.test_file_answer(None, None);
                ok && matches!(self.modal, Some(Modal::FilePrompt(..)))
            }
            55 => {
                self.file_action(PathBuf::new(), true, Action::Folder, w, cx);
                #[cfg(debug_assertions)]
                self.test_file_answer(Some("新目录"), None);
                true
            }
            61 => {
                let ok = self.session.root.join("新目录").is_dir();
                self.file_action(PathBuf::from("新目录"), true, Action::New, w, cx);
                #[cfg(debug_assertions)]
                self.test_file_answer(Some("空白.md"), None);
                ok
            }
            68 => {
                if self.session.root.join("新目录/空白.md").is_file()
                    && self.session.root.join(&renamed).is_file()
                {
                    eprintln!(
                        "Edit create=true directory=true duplicate=true rename_rebased=true trash_cancel=true"
                    );
                }
                self.act(Op::Filter, w, cx);
                self.filter.set_query("筛选文件", Some("空白"));
                true
            }
            73 => {
                let ok = self.browser.visible.len() == 2;
                self.act(Op::Filter, w, cx);
                self.files.selection.one(renamed.clone());
                self.files.selection.items.insert("已改名 副本.txt".into());
                self.file_action(renamed, false, Action::Cut, w, cx);
                self.file_action("新目录".into(), true, Action::Paste, w, cx);
                ok
            }
            81 => {
                let ok = self.session.root.join("新目录/已改名.txt").is_file()
                    && self.session.root.join("新目录/已改名 副本.txt").is_file()
                    && self.files.pinned == [PathBuf::from("新目录/已改名.txt")]
                    && !self.session.root.join(renamed).exists();
                self.file_action("新目录/已改名.txt".into(), false, Action::Copy, w, cx);
                self.file_action(PathBuf::new(), true, Action::Paste, w, cx);
                ok
            }
            89 => {
                if self.session.root.join("已改名.txt").is_file()
                    && self.session.root.join("已改名 副本.txt").is_file()
                {
                    eprintln!(
                        "Edit filter=true batch_move=true batch_copy=true private_board=true"
                    );
                }
                std::fs::write(
                    self.session.root.join("引用.md"),
                    "[文档](新目录/空白.md#标题)",
                )
                .unwrap();
                self.plan_drop(
                    &relocate::DragFile {
                        root: self.session.root.clone(),
                        path: "新目录/空白.md".into(),
                    },
                    PathBuf::new(),
                    w,
                    cx,
                );
                true
            }
            96 => {
                let ok = self.modal == Some(Modal::UpdateLinks)
                    && self
                        .files
                        .move_plan
                        .as_ref()
                        .is_some_and(|p| p.affected().len() == 1);
                #[cfg(debug_assertions)]
                self.test_references("引用.md", None, 2);
                ok && self.session.root.join("新目录/空白.md").is_file()
            }
            98 => {
                self.plan_drop(
                    &relocate::DragFile {
                        root: self.session.root.clone(),
                        path: "新目录/空白.md".into(),
                    },
                    PathBuf::new(),
                    w,
                    cx,
                );
                true
            }
            104 => {
                let ok = self.modal == Some(Modal::UpdateLinks);
                #[cfg(debug_assertions)]
                self.test_references("引用.md", None, 3);
                ok
            }
            112 => {
                if self.session.root.join("空白.md").is_file()
                    && !self.session.root.join("新目录/空白.md").exists()
                    && std::fs::read_to_string(self.session.root.join("引用.md"))
                        .as_deref()
                        .is_ok_and(|s| s == "[文档](空白.md#标题)")
                {
                    eprintln!("Edit drop_cancel=true drop_move=true links=true");
                }
                self.act(Op::Git, w, cx);
                true
            }
            113 => {
                let ok = self.git.page == git::Page::Board;
                self.switch_page(git::Page::Changes, w, cx);
                ok
            }
            114 => {
                #[cfg(debug_assertions)]
                let view = cx.entity();
                w.defer(cx, move |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("end").unwrap(), cx);
                    #[cfg(debug_assertions)]
                    {
                        let old = view.read(cx).git.pending_selection();
                        w.dispatch_keystroke(gpui::Keystroke::parse("up").unwrap(), cx);
                        let middle = view.read(cx).git.pending_selection();
                        w.dispatch_keystroke(gpui::Keystroke::parse("down").unwrap(), cx);
                        let current = view.read(cx).git.pending_selection();
                        assert!(old.cancelled() && middle.cancelled() && !current.cancelled());
                        eprintln!("Git change_repeat=true previous_cancelled=2 current_live=true");
                        // Keep these keys in one event turn so the diff cannot finish between them.
                        assert!(view.read(cx).git.loading && view.read(cx).change_probe(false));
                        let space = gpui::Keystroke::parse("space").unwrap();
                        w.dispatch_keystroke(space.clone(), cx);
                        assert!(view.read(cx).change_probe(true));
                        w.dispatch_event(
                            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                                keystroke: space.clone(),
                                is_held: true,
                                prefer_character_input: false,
                            }),
                            cx,
                        );
                        assert!(view.read(cx).change_probe(true));
                        w.dispatch_keystroke(space, cx);
                        assert!(view.read(cx).change_probe(false) && !current.cancelled());
                        eprintln!(
                            "Git preview_toggle=true held_ignored=true cleared=true read_live=true"
                        );
                    }
                });
                self.git_list_focus.is_focused(w)
            }
            115 => {
                let ok = self.change_probe(false)
                    && self.git.preview.as_ref().is_some_and(|p| {
                        self.git.repo.as_ref().is_some_and(|repo| {
                            repo.status.changes.iter().rev().find(|c| c.unstaged())
                                == Some(&p.change)
                        })
                    });
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("space").unwrap(), cx);
                });
                ok
            }
            116 => {
                let ok = self.change_probe(true);
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("space").unwrap(), cx);
                    w.dispatch_keystroke(gpui::Keystroke::parse("up").unwrap(), cx);
                });
                ok
            }
            117 => {
                let moved = !self.change_probe(false) && !self.change_probe(true);
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("enter").unwrap(), cx);
                });
                let Some(repo) = &self.git.repo else {
                    eprintln!("Git missing {:?}", self.git.error);
                    w.remove_window();
                    return;
                };
                let Some(i) = repo
                    .status
                    .changes
                    .iter()
                    .position(|c| c.path == "引用.md" && c.untracked)
                else {
                    w.remove_window();
                    return;
                };
                let isolated = repo.root == self.session.root;
                self.select_git(i, false, cx);
                isolated && moved
            }
            118 => {
                eprintln!(
                    "Git change_keys=true toggled=true opened={}",
                    self.git.split.detail
                );
                let ok = self.git.split.detail
                    && self
                        .git
                        .preview
                        .as_ref()
                        .is_some_and(|p| !p.staged && p.text.contains("+[文档](空白.md#标题)"))
                    && self.git.view.text().is_some_and(|s| s.contains("空白.md"));
                let styled = self.git.view.diff_probe()
                    && self.git.view.text().is_some_and(|text| {
                        ["+++ ", "@@ ", "+[文档]"].iter().all(|prefix| {
                            text.find(prefix).is_some_and(|i| {
                                self.git.view.has_color(text[..i].encode_utf16().count())
                                    != (*prefix == "+++ ")
                            })
                        })
                    });
                eprintln!("Git styled={styled}");
                let ok = ok && styled;
                self.act(Op::CollectDiff, w, cx);
                self.act(Op::StageGit, w, cx);
                ok && self.git.writing
                    && self
                        .basket
                        .items
                        .draft("")
                        .is_some_and(|d| d.contains("Diff:") && d.contains("引用.md"))
            }
            123 => {
                let ok = self
                    .git
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.staged && p.change.path == "引用.md");
                if ok {
                    self.act(Op::StageGit, w, cx);
                }
                ok && self.git.writing
            }
            128 => {
                let ok = self
                    .git
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.change.untracked && p.change.path == "引用.md")
                    && self
                        .git
                        .repo
                        .as_ref()
                        .is_some_and(|r| r.status.changes.iter().all(|c| !c.staged()));
                if ok {
                    eprintln!("Git diff=true context=true staged=true unstaged=true");
                }
                if std::env::var("GIT_CONFIG_GLOBAL").as_deref() != Ok("/dev/null")
                    || std::env::var("GIT_CONFIG_NOSYSTEM").as_deref() != Ok("1")
                {
                    w.remove_window();
                    return;
                }
                self.act(Op::StageGit, w, cx);
                ok && self.git.writing
            }
            131 => {
                self.git
                    .message
                    .set_query("提交信息", Some("新增中文引用\n\n描述😀"));
                self.act(Op::CommitGit, w, cx);
                self.git.writing
            }
            135 => {
                let ok = self
                    .git
                    .repo
                    .as_ref()
                    .is_some_and(|r| r.status.oid.is_some())
                    && self
                        .git
                        .message
                        .query()
                        .is_some_and(|(msg, _)| msg.is_empty());
                std::fs::write(self.session.root.join("引用.md"), "首次写入\n").unwrap();
                self.refresh_git(cx);
                ok
            }
            136 => {
                let Some(i) = self.git.repo.as_ref().and_then(|r| {
                    r.status
                        .changes
                        .iter()
                        .position(|c| c.path == "引用.md" && !c.untracked)
                }) else {
                    w.remove_window();
                    return;
                };
                self.select_git(i, false, cx);
                true
            }
            137 => {
                let ok = self
                    .git
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.text.contains("+首次写入"));
                std::fs::write(self.session.root.join("引用.md"), "新内容😀\n").unwrap();
                self.quick.invalidate(false);
                self.load_quick(false, cx);
                ok
            }
            138 => {
                let same = self
                    .git
                    .repo
                    .as_ref()
                    .zip(self.quick.repo.as_ref())
                    .is_some_and(|(a, b)| a.status == b.status);
                self.apply_git_refresh(cx);
                same && self.git.loading
            }
            139 => {
                let ok =
                    self.git.preview.as_ref().is_some_and(|p| {
                        p.text.contains("+新内容😀") && !p.text.contains("首次写入")
                    });
                self.apply_git_refresh(cx);
                eprintln!(
                    "Git same_status={ok} refreshed={ok} once={}",
                    !self.git.loading
                );
                ok && !self.git.loading
            }
            142 | 145 => {
                let ok = self
                    .git
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.staged == (step == 145) && p.hunks().len() == 1);
                self.act(Op::Hunk(Some(0)), w, cx);
                let ok = ok
                    && self
                        .git
                        .view
                        .text()
                        .is_some_and(|s| s.starts_with("@@ ") && s.contains("+新内容😀"));
                if ok {
                    self.act(Op::StageHunk, w, cx);
                }
                ok && self.git.writing
            }
            149 => {
                let ok = self
                    .git
                    .preview
                    .as_ref()
                    .is_some_and(|p| !p.staged && p.change.path == "引用.md")
                    && self
                        .git
                        .repo
                        .as_ref()
                        .is_some_and(|r| r.status.changes.iter().all(|c| !c.staged()))
                    && std::fs::read_to_string(self.session.root.join("引用.md")).unwrap()
                        == "新内容😀\n";
                if ok {
                    eprintln!("Git commit=true hunk=true reversed=true disk_preserved=true");
                }
                self.act(Op::GitAction(git::Action::Restore(false)), w, cx);
                ok && self.git.writing && self.modal.is_none()
            }
            150 => {
                self.review_ready(cx)
                    && matches!(&self.modal, Some(Modal::Restore(p)) if p.hunk().is_none() && p.text().contains("+新内容😀"))
            }
            152 => {
                self.act(Op::Escape, w, cx);
                let ok = std::fs::read_to_string(self.session.root.join("引用.md")).unwrap()
                    == "新内容😀\n";
                self.act(Op::Hunk(Some(0)), w, cx);
                self.act(Op::GitAction(git::Action::Restore(true)), w, cx);
                ok && self.git.writing && self.modal.is_none()
            }
            153 => {
                self.review_ready(cx)
                    && matches!(&self.modal, Some(Modal::Restore(p)) if p.hunk()==Some(0) && p.text().starts_with("@@ ") && p.text().contains("+新内容😀"))
            }
            155 => {
                self.act(Op::Confirm, w, cx);
                if self.modal.is_none() {
                    w.remove_window();
                    return;
                }
                self.act(Op::RestoreApproved, w, cx);
                self.git.writing && self.modal.is_none()
            }
            159 => {
                let ok = std::fs::read_to_string(self.session.root.join("引用.md")).unwrap()
                    == "[文档](空白.md#标题)";
                let indices = self
                    .git
                    .repo
                    .as_ref()
                    .unwrap()
                    .status
                    .changes
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.untracked)
                    .take(2)
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>();
                for i in &indices {
                    self.check_change(*i, false, cx);
                }
                if indices.len() == 2 {
                    self.act(Op::GitAction(git::Action::Batch(false)), w, cx);
                }
                ok && self.git.writing
            }
            162 => {
                let ok =
                    self.git.repo.as_ref().is_some_and(|r| {
                        r.status.changes.iter().filter(|c| c.staged()).count() == 2
                    });
                self.act(Op::GitAction(git::Action::Batch(true)), w, cx);
                ok && self.git.writing
            }
            165 => {
                let repo = self.git.repo.as_ref().unwrap();
                let ok = repo.status.changes.iter().all(|c| !c.staged());
                let idx = repo
                    .status
                    .changes
                    .iter()
                    .position(|c| c.path == "空白.md")
                    .unwrap();
                self.check_change(idx, false, cx);
                self.act(Op::GitAction(git::Action::Ignore(true)), w, cx);
                ok && self.git.writing
            }
            168 => {
                let ok = self
                    .git
                    .repo
                    .as_ref()
                    .is_some_and(|r| r.status.changes.iter().all(|c| c.path != "空白.md"))
                    && std::fs::read_to_string(self.session.root.join(".gitignore")).unwrap()
                        == "/空白.md\n";
                if ok {
                    eprintln!("Git restore_cancel=true restore_hunk=true batch=true ignore=true");
                }
                self.act(Op::Amend, w, cx);
                ok && self.modal == Some(Modal::Amend)
            }
            171 => {
                let ok = self.git.amend.checked == Some(0)
                    && self
                        .git
                        .reviews
                        .input()
                        .and_then(|p| p.query())
                        .is_some_and(|(m, _)| m.contains("描述😀"));
                self.git
                    .reviews
                    .input()
                    .unwrap()
                    .set_query("提交信息", Some("未确认"));
                self.act(Op::Escape, w, cx);
                self.act(Op::Amend, w, cx);
                ok
            }
            174 => {
                let ok = self.git.amend.checked == Some(0)
                    && self
                        .git
                        .reviews
                        .input()
                        .and_then(|p| p.query())
                        .is_some_and(|(m, _)| m.contains("描述😀"));
                self.git
                    .reviews
                    .input()
                    .unwrap()
                    .set_query("提交信息", Some("调整描述😀"));
                ok
            }
            177 => {
                let ok = self.git.amend.can_submit;
                self.act(Op::SubmitAmend, w, cx);
                ok && self.git.writing
            }
            180 => {
                let ok =
                    self.modal.is_none() && self.git.notice.as_deref() == Some(tr("提交已修订"));
                self.act(Op::Amend, w, cx);
                ok
            }
            183 => {
                let ok = self.git.amend.checked == Some(0)
                    && self
                        .git
                        .amend
                        .review
                        .as_ref()
                        .is_some_and(|(_, r)| r.message == "调整描述😀");
                self.act(Op::Escape, w, cx);
                if ok {
                    eprintln!("Git amend_cancel=true message_only=true readback=true");
                }
                #[cfg(debug_assertions)]
                crate::fixture::control("git-pages", w, cx);
                ok && self.modal.is_none()
            }
            #[cfg(debug_assertions)]
            184 => {
                let ready = self.modal == Some(Modal::GitPages) && self.git_pages_ready(w, cx);
                eprintln!("Git page_popover={ready}");
                ready
            }
            185 => {
                // The isolated fixture has only one amended commit. Add an older,
                // unrelated line without touching HEAD, the index or any files.
                use std::io::Write;
                let mut import = std::process::Command::new("/usr/bin/git")
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin")
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .current_dir(&self.session.root)
                    .args(["fast-import", "--quiet"])
                    .stdin(std::process::Stdio::piped())
                    .spawn()
                    .unwrap();
                let mut pipe = import.stdin.take().unwrap();
                for n in 0..105 {
                    writeln!(pipe,"commit refs/heads/zz-pagination\ncommitter Test <test@example.invalid> {} +0000\ndata 8\npage-{n:03}\n",1700000000+n).unwrap();
                }
                writeln!(pipe, "done").unwrap();
                drop(pipe);
                assert!(import.wait().unwrap().success());
                self.switch_page(git::Page::History, w, cx);
                true
            }
            186 => {
                let data = &self.git.timeline.data;
                let ok = data.more && data.entries.len() == 100;
                self.more_history(cx);
                ok
            }
            187 => {
                let data = &self.git.timeline.data;
                let ok = !data.more && data.entries.len() > 105;
                eprintln!("History more={ok} count={}", data.entries.len());
                ok
            }
            188 => {
                let t = &self.git.timeline;
                let ok = t
                    .current()
                    .is_some_and(|r| r.subject == "调整描述😀" && !r.graph.is_empty())
                    && t.paths == ["引用.md"]
                    && t.diff.contains("+[文档]");
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("end").unwrap(), cx);
                });
                ok
            }
            189 => {
                let t = &self.git.timeline;
                let ok = t.current().is_some_and(|r| r.subject == "page-000")
                    && t.selected == Some(t.data.entries.len() - 1);
                eprintln!(
                    "History end={ok} focus={}",
                    self.git_list_focus.is_focused(w)
                );
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("home").unwrap(), cx);
                });
                ok
            }
            190 => {
                let ok = self.git.timeline.selected == Some(0);
                self.select_revision(0, Some(0), cx);
                ok
            }
            192 => {
                let ok = self.git.timeline.file == Some(0)
                    && self.git.view.text().is_some_and(|s| s.contains("+[文档]"));
                self.git
                    .timeline
                    .field
                    .set_query("搜索提交", Some("不存在的提交"));
                ok
            }
            197 => {
                let ok = self.git.timeline.data.entries.is_empty();
                self.git
                    .timeline
                    .field
                    .set_query("搜索提交", Some("调整描述"));
                ok
            }
            202 => {
                let ok = self
                    .git
                    .timeline
                    .current()
                    .is_some_and(|r| r.subject == "调整描述😀" && r.graph.is_empty());
                self.act(Op::ClearHistory, w, cx);
                ok
            }
            207 => {
                let t = &self.git.timeline;
                let ok = t.query.is_empty()
                    && t.data.more
                    && t.data.entries.len() == 100
                    && t.current().is_some_and(|r| !r.graph.is_empty());
                eprintln!("History clear={ok}");
                self.switch_page(git::Page::Stash, w, cx);
                ok
            }
            208 => {
                std::fs::write(self.session.root.join("引用.md"), "Stash 测试\n").unwrap();
                self.refresh_git(cx);
                true
            }
            211 => {
                self.act(Op::SaveStash, w, cx);
                self.git
                    .timeline
                    .field
                    .set_query("Stash 说明", Some("临时修改"));
                self.modal == Some(Modal::Stash)
            }
            214 => {
                self.act(Op::Confirm, w, cx);
                self.git.writing
            }
            216 => {
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("enter").unwrap(), cx);
                });
                self.git_list_focus.is_focused(w)
            }
            217 => {
                eprintln!("Git stash_keys={}", self.git.split.detail);
                let ok = self.git.timeline.current().is_some_and(|r| {
                    r.subject.contains("临时修改") && r.stash.as_deref() == Some("stash@{0}")
                }) && self.git.split.detail
                    && self.git.timeline.diff.contains("+Stash 测试")
                    && std::fs::read_to_string(self.session.root.join("引用.md"))
                        .unwrap()
                        .starts_with("[文档]");
                #[cfg(debug_assertions)]
                crate::fixture::control("revision-apply", w, cx);
                ok && self.modal.is_none()
            }
            220 => !self.git.writing && self.modal.is_none() && self.git.error.is_none(),
            223 => {
                let ok = std::fs::read_to_string(self.session.root.join("引用.md")).unwrap()
                    == "Stash 测试\n";
                #[cfg(debug_assertions)]
                crate::fixture::control("revision-drop", w, cx);
                ok && self.git.timeline.data.entries.len() == 1 && !self.git.writing
            }
            #[cfg(debug_assertions)]
            224 | 227 => {
                use ghostty_host::titles::{self, ClosePrompt};
                self.act(Op::Confirm, w, cx);
                let waiting = self.git_prompt_open() && !self.git.writing;
                titles::close_prompt(
                    w,
                    if step == 224 {
                        ClosePrompt::TestCancel
                    } else {
                        ClosePrompt::TestClose
                    },
                );
                waiting
            }
            226 => {
                let cancelled = self.modal.is_none()
                    && !self.git.writing
                    && self.git.timeline.data.entries.len() == 1;
                self.act(Op::Revision(git::RevisionAction::Drop), w, cx);
                cancelled && self.git_prompt_open()
            }
            229 => {
                let ok = self.git.timeline.data.entries.is_empty() && self.git.error.is_none();
                if ok {
                    eprintln!(
                        "Git history=true search=true paths=true stash=true apply=true drop_cancel=true drop=true"
                    );
                }
                self.switch_page(git::Page::Changes, w, cx);
                ok
            }
            230 => {
                let Some(i) = self
                    .git
                    .repo
                    .as_ref()
                    .unwrap()
                    .status
                    .changes
                    .iter()
                    .position(|c| c.path == ".gitignore")
                else {
                    w.remove_window();
                    return;
                };
                self.check_change(i, false, cx);
                self.act(Op::GitAction(git::Action::Batch(false)), w, cx);
                self.git.writing
            }
            231 => {
                self.git.message.set_query("提交信息", Some("记录忽略规则"));
                self.act(Op::CommitGit, w, cx);
                self.git.writing
            }
            #[cfg(debug_assertions)]
            232..=265 => self.check_board_controls(step, w, cx),
            266 => {
                let ok = self.modal.is_none()
                    && std::fs::read_to_string(self.session.root.join("引用.md")).unwrap()
                        == "Stash 测试\n";
                self.switch_page(git::Page::Stash, w, cx);
                if ok {
                    eprintln!("Git returning=true staged_preview=true apply_index=true");
                }
                ok
            }
            269 => {
                let ok = self
                    .git
                    .timeline
                    .current()
                    .is_some_and(|r| r.subject.contains("Ghostty branch switch to 中文分支"));
                self.act(Op::Git, w, cx);
                if ok && !self.git.visible {
                    eprintln!(
                        "Git board=true switch_cancel=true saved=true created=true filtered=true switched=true stash_retained=true"
                    );
                }
                self.act(Op::Git, w, cx);
                self.switch_page(git::Page::Refs, w, cx);
                ok
            }
            272 => {
                if self.git.refs.selected.is_some() || self.git.board.selected.is_some() {
                    return w.remove_window();
                }
                self.act(Op::Ref(git::RefOp::Tag), w, cx);
                self.git.board.field.set_query("名称", Some("测试标签"));
                self.git.refs.note.set_query("消息", Some("附注内容"));
                self.modal == Some(Modal::Ref(git::RefOp::Tag))
            }
            #[cfg(debug_assertions)]
            281 | 284 | 302 => {
                use ghostty_host::titles::{self, ClosePrompt};
                self.act(Op::Confirm, w, cx);
                let waiting = self.git_prompt_open() && !self.git.writing;
                titles::close_prompt(
                    w,
                    if step == 281 {
                        ClosePrompt::TestCancel
                    } else {
                        ClosePrompt::TestClose
                    },
                );
                waiting
            }
            274 | 290 | 296 => {
                self.act(Op::Confirm, w, cx);
                self.git.writing
            }
            275 => {
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("home").unwrap(), cx);
                });
                self.git_list_focus.is_focused(w)
            }
            276 => {
                let ok = self.git.refs.selected.is_none() && self.git.board.selected.is_some();
                #[cfg(debug_assertions)]
                let view = cx.entity();
                w.defer(cx, move |w, cx| {
                    #[cfg(debug_assertions)]
                    {
                        let mut pending = vec![];
                        for (key, expected) in [("down", 1), ("down", 2), ("up", 1)] {
                            w.dispatch_event(
                                gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                                    keystroke: gpui::Keystroke::parse(key).unwrap(),
                                    is_held: true,
                                    prefer_character_input: false,
                                }),
                                cx,
                            );
                            let g = &view.read(cx).git;
                            assert_eq!(g.board.selected, Some(expected));
                            assert_eq!(g.refs.selected, None);
                            pending.push(g.pending_selection());
                        }
                        assert!(pending[0].cancelled() && pending[1].cancelled());
                        assert!(!pending[2].cancelled());
                        eprintln!("Git ref_repeat=true previous_cancelled=2 current_live=true");
                    }
                    w.dispatch_keystroke(gpui::Keystroke::parse("end").unwrap(), cx);
                });
                ok
            }
            277 => {
                let ok = self.git.refs.selected.as_deref() == Some("测试标签")
                    && self.git.refs.tags.iter().any(|t| t == "测试标签");
                eprintln!("Git ref_keys={ok}");
                self.git
                    .board
                    .filter
                    .set_query("筛选分支和标签", Some("标签"));
                ok
            }
            280 => {
                let ok = self
                    .git
                    .refs
                    .tag
                    .as_ref()
                    .is_some_and(|t| t.annotation == "附注内容" && t.object != t.target);
                #[cfg(debug_assertions)]
                crate::fixture::control("remove-tag", w, cx);
                ok
            }
            283 => {
                let cancelled = self.modal.is_none() && self.git.refs.tag.is_some();
                self.act(Op::Ref(git::RefOp::RemoveTag), w, cx);
                cancelled && self.git_prompt_open()
            }
            287 => {
                let ok = self.git.refs.tags.is_empty();
                self.git.board.filter.set_query("筛选分支和标签", Some(""));
                ok
            }
            289 => {
                self.act(Op::Ref(git::RefOp::New), w, cx);
                self.git.board.field.set_query("名称", Some("临时分支"));
                self.modal.is_some()
            }
            293 | 299 => {
                let name = if step == 293 {
                    "临时分支"
                } else {
                    "改名分支"
                };
                self.git
                    .board
                    .filter
                    .set_query("筛选分支和标签", Some(name));
                self.git.board.branches.iter().any(|v| v.name == name)
            }
            294 | 300 => {
                self.focus_git_list(w, cx);
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(Keystroke::parse("home").unwrap(), cx);
                });
                self.git.board.query
                    == if step == 294 {
                        "临时分支"
                    } else {
                        "改名分支"
                    }
            }
            295 | 301 => {
                self.branch_actions(
                    Some(if step == 295 {
                        git::RefOp::Rename
                    } else {
                        git::RefOp::Delete
                    }),
                    w,
                    cx,
                );
                if step == 295 {
                    self.git.board.field.set_query("名称", Some("改名分支"));
                }
                self.modal.is_some()
            }
            305 => {
                if self.git.board.branches.iter().all(|v| v.name != "改名分支")
                    && self.git.error.is_none()
                {
                    eprintln!(
                        "Git annotated=true tag_filter=true delete_cancel=true branch_rename=true delete=true"
                    );
                }
                self.git.board.filter.set_query("筛选分支和标签", Some(""));
                w.resize(size(px(655.), px(640.)));
                true
            }
            306 => {
                let Some(repo) = self.git.repo.as_ref() else {
                    return w.remove_window();
                };
                let Some(i) = self
                    .git
                    .board
                    .branches
                    .iter()
                    .position(|b| !b.remote && Some(&b.name) != repo.status.branch.as_ref())
                else {
                    return w.remove_window();
                };
                let selected = self.git.board.branches[i].name.clone();
                self.git.board.selected = Some(i);
                self.inspect_ref(None, None, cx);
                self.git
                    .board
                    .filter
                    .set_query(tr("筛选分支和标签"), Some(&selected));
                true
            }
            307 => {
                let generation = self.git.generation;
                self.switch_page(git::Page::Refs, w, cx);
                let ok = self.git.generation == generation && !self.git.board.query.is_empty();
                self.switch_page(git::Page::History, w, cx);
                ok
            }
            308 => {
                self.switch_page(git::Page::Refs, w, cx);
                true
            }
            310 => {
                let ok = self.git.split.compact()
                    && self
                        .git
                        .board
                        .selected()
                        .is_some_and(|b| b.name == self.git.board.query);
                eprintln!("Git refs_empty=true same_page=true restored={ok}");
                self.git.split.detail = true;
                cx.notify();
                #[cfg(debug_assertions)]
                crate::request_fixture_frame(w, cx);
                ok
            }
            311 => {
                self.git.view.view.focus_handle(cx).focus(w, cx);
                self.git.split.detail
            }
            #[cfg(debug_assertions)]
            312 => self.git.view.fixture_diff_escape(true),
            313 => {
                w.resize(size(px(1080.), px(740.)));
                !self.git.split.detail && self.git_list_focus.is_focused(w)
            }
            319 => {
                self.drag = Some((Drag::Width, chrome::DragStart::default()));
                self.resize_at(point(px(428.), px(150.)), w, cx);
                self.drag = None;
                if !self.git.split.compact()
                    && (self.git.split.left(git::Page::Refs) - 370.).abs() < 0.01
                {
                    eprintln!("Git compact=true back=true resized=true");
                }
                assert!(self.mode == Mode::EditTest);
                let root = &self.session.root;
                let run = |args: &[&str]| {
                    std::process::Command::new("/usr/bin/git")
                        .current_dir(root)
                        .args(args)
                        .output()
                        .unwrap()
                        .status
                        .success()
                };
                let commit = |text: &str| {
                    std::fs::write(root.join("合并.txt"), text).unwrap();
                    assert!(run(&["add", "--", "合并.txt"]));
                    assert!(run(&["commit", "-m", "测试", "--", "合并.txt"]));
                };
                commit("前😀\n初始\n");
                assert!(run(&["switch", "-c", "incoming"]));
                commit("前😀\n传入\n");
                assert!(run(&["switch", "main"]));
                commit("前😀\n当前\n");
                assert!(!run(&["merge", "incoming"]));
                self.switch_page(git::Page::Changes, w, cx);
                true
            }
            322 => {
                let index = self.git.repo.as_ref().and_then(|r| {
                    r.status
                        .changes
                        .iter()
                        .position(|c| c.conflict && c.path == "合并.txt")
                });
                if let Some(i) = index {
                    self.select_git(i, false, cx);
                }
                index.is_some()
            }
            #[cfg(debug_assertions)]
            323 => {
                crate::fixture::control("continue-operation", w, cx);
                true
            }
            324 => {
                if self.git.writing || self.modal.is_some() {
                    return cx.quit();
                }
                let pair = self.git.view.text().is_some_and(|v| v == "前😀\n当前\n")
                    && self.git.theirs.text().is_some_and(|v| v == "前😀\n传入\n");
                self.git.theirs.view.focus_handle(cx).focus(w, cx);
                self.act(Op::Find, w, cx);
                let pair =
                    pair && self.search_origin == Some(self.git.theirs.view.focus_handle(cx));
                self.act(Op::Escape, w, cx);
                eprintln!("Git conflict sides={pair}");
                #[cfg(debug_assertions)]
                crate::fixture::control("abort-operation", w, cx);
                pair
            }
            325 => {
                let ok = self.modal == Some(Modal::Abort("merge", self.git.generation));
                self.act(Op::Escape, w, cx);
                self.act(Op::Conflict(git::ConflictOp::Open), w, cx);
                self.act(Op::Escape, w, cx);
                let closed = self.modal.is_none() && !self.conflict.loading;
                self.act(Op::Conflict(git::ConflictOp::Open), w, cx);
                ok && closed && self.modal == Some(Modal::Conflict)
            }
            326..=328 => {
                w.refresh();
                self.shells[self.active].request_test_frame();
                step == 326 || self.conflict.probe_dividers(step, cx)
            }
            329 => {
                if !self.conflict.probe_dividers(step, cx) {
                    return cx.quit();
                }
                eprintln!("Conflict close_reopen=true dividers=true reset=true");
                self.act(Op::Conflict(git::ConflictOp::Source(0)), w, cx);
                self.conflict.snapshot.is_some()
                    && self
                        .conflict
                        .editor_text()
                        .is_some_and(|v| v.contains("<<<<<<<"))
            }
            331 => {
                self.act(Op::Conflict(git::ConflictOp::Source(1)), w, cx);
                self.act(
                    Op::Conflict(git::ConflictOp::Accept(
                        workbench_services::git::conflict::Choice::Both,
                    )),
                    w,
                    cx,
                );
                self.conflict.editor_text().as_deref() == Some("前😀\n当前\n传入\n")
            }
            332 => {
                self.act(Op::Escape, w, cx);
                self.conflict.pending == Some(git::ConflictOp::Close)
            }
            333 => {
                #[cfg(debug_assertions)]
                self.conflict.answer_prompt(false, cx);
                true
            }
            334 => {
                let cancelled = self.conflict.pending.is_none();
                self.act(Op::Conflict(git::ConflictOp::Reload), w, cx);
                cancelled && self.conflict.loading
            }
            336 => {
                let ok = self.conflict.editor_text().as_deref() == Some("前😀\n当前\n传入\n");
                self.act(Op::Conflict(git::ConflictOp::Save), w, cx);
                ok && self.git.writing
            }
            339 => {
                let ok = self.modal.is_none()
                    && self.git.repo.as_ref().is_some_and(|r| {
                        r.status
                            .changes
                            .iter()
                            .any(|v| v.path == "合并.txt" && v.staged())
                    });
                #[cfg(debug_assertions)]
                crate::fixture::control("continue-operation", w, cx);
                ok && !self.git.writing
            }
            342 => {
                if self
                    .git
                    .repo
                    .as_ref()
                    .is_some_and(|r| r.active_operation().is_none())
                    && std::fs::read_to_string(self.session.root.join("合并.txt"))
                        .as_deref()
                        .ok()
                        == Some("前😀\n当前\n传入\n")
                {
                    eprintln!(
                        "Git abort_cancel=true conflict_both=true draft_kept=true staged=true continued=true"
                    );
                }
                let dir = &self.session.root;
                let ok = std::process::Command::new("/usr/bin/git")
                    .current_dir(dir)
                    .args(["worktree", "add", "--detach", "关联 工作树", "HEAD"])
                    .output()
                    .unwrap()
                    .status
                    .success();
                if ok {
                    std::fs::write(dir.join("关联 工作树/本地.txt"), "test").unwrap();
                }
                self.switch_page(git::Page::Worktrees, w, cx);
                ok
            }
            346 => {
                let ok = self.git.trees.selected.as_ref() == Some(&self.session.root);
                let i = self
                    .git
                    .trees
                    .entries
                    .iter()
                    .position(|t| t.directory.ends_with("关联 工作树"));
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("down").unwrap(), cx);
                });
                ok && i == Some(1) && self.git_list_focus.is_focused(w)
            }
            348 => {
                let ok = self
                    .git
                    .trees
                    .selected
                    .as_ref()
                    .is_some_and(|p| p.ends_with("关联 工作树"));
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("enter").unwrap(), cx);
                });
                ok
            }
            350 => {
                if !self.git.split.detail {
                    return cx.quit();
                }
                eprintln!("Git worktree_keys=true");
                let ok = self.git.trees.status.as_ref().is_some_and(|v| {
                    v.branch.is_none() && v.changes.len() == 1 && v.changes[0].untracked
                });
                self.open_worktree(w, cx);
                ok && self.git.loading
            }
            362 => {
                let peers: Vec<_> = projects::windows(cx)
                    .into_iter()
                    .filter(|h| h.window_id() != w.window_handle().window_id())
                    .collect();
                peers.len() == 1
                    && peers[0]
                        .update(cx, |v, other, cx| {
                            let ok = v.session.root == self.session.root.join("关联 工作树");
                            v.act(Op::Close, other, cx);
                            if v.modal == Some(Modal::Close) {
                                v.act(Op::Confirm, other, cx);
                            }
                            ok
                        })
                        .unwrap_or(false)
            }
            367 => {
                w.activate_window();
                w.refresh();
                if projects::windows(cx).len() == 1 {
                    eprintln!(
                        "Git worktree=true detached=true status=true opened=true closed=true"
                    );
                }
                let target = self.session.root.join(".git/测试远端");
                let ok = std::process::Command::new("/usr/bin/git")
                    .current_dir(&self.session.root)
                    .args(["init", "--bare", "-b", "main"])
                    .arg(&target)
                    .output()
                    .unwrap()
                    .status
                    .success();
                self.switch_page(git::Page::Sync, w, cx);
                ok
            }
            373 | 396..=404 => self.check_remote_step(step, w, cx),
            #[cfg(debug_assertions)]
            370..=395 => self.check_sync_controls(step, w, cx),
            405 => {
                if self.sync.remotes.is_empty()
                    && self.sync.error.is_none()
                    && self
                        .session
                        .root
                        .join(".git/测试远端/refs/heads/main")
                        .is_file()
                {
                    eprintln!(
                        "Git remote_add=true publish_cancel=true published=true upstream=true pull=true remove=true"
                    );
                }
                self.act(Op::Escape, w, cx);
                self.read_file("合并.txt".into(), w, cx);
                true
            }
            414 => {
                self.source.reveal(0, 0);
                self.act(Op::Blame, w, cx);
                self.file_git
                    .file
                    .as_ref()
                    .is_some_and(|f| f.path == "合并.txt")
            }
            423 => {
                let ok = matches!(
                    self.file_git.blame,
                    Some(workbench_services::git::file::Attribution::Commit(_))
                );
                self.act(Op::FileHistory(true), w, cx);
                ok && self.modal == Some(Modal::FileHistory)
            }
            424 => self.file_git.entries.len() > 1 && self.file_git.probe_key("end", 1, cx),
            425 => {
                let ok = self.file_git.selected + 1 == self.file_git.entries.len();
                eprintln!("Git file_keys={ok}");
                ok && self.file_git.probe_key("home", 1, cx)
            }
            426 | 427 => {
                eprintln!(
                    "History viewport={:?} shown={}",
                    w.viewport_size(),
                    self.modal == Some(Modal::FileHistory)
                );
                self.file_git.probe_split(step, w, cx)
            }
            428 => {
                let ok = self.file_git.selected == 0
                    && self.file_git.probe_split(step, w, cx)
                    && !self.file_git.entries.is_empty()
                    && self
                        .file_git
                        .probe_text()
                        .is_some_and(|t| t.contains("前😀"));
                self.file_git.probe_query("no-such-revision");
                ok
            }
            432 => {
                let ok = self.file_git.entries.is_empty() && self.file_git.error.is_none();
                self.act(Op::Escape, w, cx);
                ok
            }
            435 => self.source.edit_probe(),
            446 => {
                if matches!(
                    self.file_git.blame,
                    Some(workbench_services::git::file::Attribution::Uncommitted)
                ) && std::fs::read_to_string(self.session.root.join("合并.txt"))
                    .is_ok_and(|v| v.starts_with("前😀"))
                {
                    eprintln!(
                        "Git file_history=true blame=true focused=true filtered=true draft_uncommitted=true"
                    );
                }
                self.source
                    .load(&self.browser.document.as_ref().unwrap().text);
                std::fs::write(self.session.root.join("basic-workspace.json"),r#"{"frontend":"echo '前端READY' && echo F >> .git/front-runs && exec sleep 30","backend":"echo '后端READY' && exec sleep 30","tasks":[{"name":"检查","artifacts":["dist"],"command":"mkdir -p dist && echo '合并.txt:2:2 error'; exit 7"},{"name":"取消","command":"sleep 15"}]}"#).unwrap();
                self.workspace_key(true, w, cx);
                self.tools.visible
            }
            #[cfg(debug_assertions)]
            447..=549 => self.check_task_controls(step, w, cx),
            550 => {
                if self.modal.is_none()
                    && self.tools.commands.tasks.len() == 3
                    && self
                        .tools
                        .commands
                        .tasks
                        .iter()
                        .any(|t| t.command == "npm run build")
                    && self
                        .tools
                        .commands
                        .frontend
                        .as_ref()
                        .is_some_and(|c| c.contains("前端READY"))
                    && !self.session.root.join("SHOULD_NOT_EXIST").exists()
                {
                    eprintln!("Configuration cancel=true merge=true reloaded=true passive=true");
                }
                self.workspace_key(false, w, cx);
                std::fs::write(self.session.root.join(".env.example"), "HOST=\nPORT=\n").unwrap();
                std::fs::write(
                    self.session.root.join(".env.local"),
                    "HOST='😀\nPORT=x\n'\nexport HOST=test\n",
                )
                .unwrap();
                self.read_file(".env.local".into(), w, cx);
                true
            }
            560 => self.start_env_check(),
            566 => {
                if self.finish_env_check(w, cx) {
                    eprintln!("Environment duplicate=true missing=true filtered=true selected=true")
                }
                let dir = self.session.root.join("嵌套");
                std::fs::create_dir_all(&dir).unwrap();
                let ok = std::process::Command::new("/usr/bin/git")
                    .args(["init", "-q", "-b", "inner"])
                    .current_dir(&dir)
                    .status()
                    .unwrap()
                    .success();
                std::fs::write(dir.join("only.txt"), "inner").unwrap();
                self.git.page = git::Page::Changes;
                self.git.message.set_query("提交信息", Some("外层草稿"));
                self.read_file("嵌套/only.txt".into(), w, cx);
                ok
            }
            572 => {
                self.act(Op::Git, w, cx);
                self.git.visible
            }
            578 => {
                let ok = self.git.repo.as_ref().is_some_and(|r| {
                    r.root == self.session.root.join("嵌套")
                        && r.status.branch.as_deref() == Some("inner")
                        && r.status.changes.len() == 1
                }) && self.git.message.query().is_some_and(|v| v.0.is_empty());
                if ok {
                    self.check_change(0, false, cx);
                    self.select_git(0, false, cx);
                }
                ok
            }
            581 => {
                let ok = self.diff_context(None).is_some_and(|(title, text)| {
                    title == "嵌套/only.txt" && text.contains("+inner")
                });
                eprintln!("Git nested diff={ok}");
                self.git.message.set_query("提交信息", Some("内层草稿"));
                self.act(Op::Git, w, cx);
                self.git_folder(PathBuf::new(), cx);
                self.act(Op::Git, w, cx);
                ok
            }
            #[cfg(debug_assertions)]
            584 => {
                if self
                    .git
                    .repo
                    .as_ref()
                    .is_some_and(|r| r.root == self.session.root)
                    && self.git.message.query().is_some_and(|v| v.0 == "外层草稿")
                    && self.git.no_checked_changes()
                {
                    eprintln!("Git nested=true root=true drafts=true selections=true")
                }
                self.quick_probe(1, w, cx)
            }
            #[cfg(debug_assertions)]
            585..=609 => self.quick_probe(step - 583, w, cx),
            610 => {
                if self
                    .git
                    .repo
                    .as_ref()
                    .is_some_and(|r| r.status.branch.as_deref() != Some("核对分支"))
                {
                    eprintln!("Git quick=true filter=true switch_cancel=true opened=true");
                }
                self.select_workspace_pane(false, w, cx);
                std::fs::write(
                    self.session.root.join("轮次.txt"),
                    "初稿😀\n甲\n乙\n丙\n旧内容\n",
                )
                .unwrap();
                self.act(Op::Round(git::RoundOp::Show), w, cx);
                self.modal == Some(Modal::Round)
            }
            614 => {
                self.act(Op::Round(git::RoundOp::Start), w, cx);
                self.round.loading
            }
            619 => {
                let ok = self.round.baseline.is_some();
                self.act(Op::Escape, w, cx);
                std::fs::write(
                    self.session.root.join("轮次.txt"),
                    "初稿😀\n甲\n乙\n丙\n新内容\n",
                )
                .unwrap();
                self.act(Op::Round(git::RoundOp::Show), w, cx);
                ok
            }
            624 => {
                let ok = self.round.entries.len() == 1
                    && self.round.entries[0].path == "轮次.txt"
                    && self.round.entries[0].kind == 'M';
                self.act(Op::Round(git::RoundOp::Select(0)), w, cx);
                ok
            }
            629 => {
                let before = self.basket.items.len();
                self.act(Op::Round(git::RoundOp::Collect), w, cx);
                self.basket.items.len() == before + 1
                    && self
                        .round
                        .detail
                        .as_ref()
                        .is_some_and(|d| d.diff.contains("-旧内容") && d.diff.contains("+新内容"))
                    && self.round.links == [2]
            }
            634 => {
                #[cfg(debug_assertions)]
                let clicked = self.round.click_header();
                #[cfg(not(debug_assertions))]
                let clicked = false;
                self.poll_round(w, cx);
                clicked && self.modal.is_none()
            }
            641 => {
                let ok = self.source.caret() == [2, 1]
                    && self
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.path == std::path::Path::new("轮次.txt"));
                self.act(Op::Round(git::RoundOp::Show), w, cx);
                ok
            }
            645 => {
                self.act(Op::Round(git::RoundOp::End), w, cx);
                self.round.confirming
            }
            648 => self.round.answer_prompt(false, cx),
            649 => {
                let ok = !self.round.confirming && self.round.baseline.is_some();
                self.act(Op::Round(git::RoundOp::End), w, cx);
                ok && self.round.confirming
            }
            650 => self.round.answer_prompt(true, cx),
            651 => {
                if self.round.baseline.is_none() && self.round.entries.is_empty() {
                    eprintln!(
                        "Round baseline=true changed=true context=true line=true cancel=true end=true"
                    );
                }
                self.act(Op::Escape, w, cx);
                self.act(Op::Color(appearance::Action::Colors), w, cx);
                self.modal == Some(Modal::FileColors)
            }
            653 => {
                self.settings.input.set_query(".ext", Some(".bad.name"));
                self.poll_colors(w, cx);
                !self.settings.valid
            }
            655 => {
                self.settings.input.set_query(".ext", Some(" .KT "));
                self.poll_colors(w, cx);
                let valid = self.settings.valid;
                self.act(Op::Color(appearance::Action::Add), w, cx);
                self.act(Op::Color(appearance::Action::Mode(true)), w, cx);
                self.settings.wells[0].set_color(Some(0xf6a273));
                self.settings.wells[1].set_color(Some(0x77c4b8));
                valid && !self.settings.valid && self.settings.draft.overridden("kt")
            }
            662 => {
                let ok = self.settings.draft.get("kt") == Some(0xf6a273)
                    && self.settings.draft.folder == Some(0x77c4b8);
                self.act(Op::Color(appearance::Action::Apply), w, cx);
                ok
            }
            667 => {
                let colors = &cx.global::<appearance::Palette>().0;
                let store = Store::new(self.session.root.join(".git/prefs"));
                let ok = self.modal.is_none()
                    && colors.suffix_only
                    && store.colors().as_ref().ok() == Some(colors);
                self.act(Op::Color(appearance::Action::Colors), w, cx);
                self.act(Op::Color(appearance::Action::Defaults), w, cx);
                self.act(Op::Escape, w, cx);
                ok && cx.global::<appearance::Palette>().0.get("kt") == Some(0xf6a273)
            }
            675 => {
                if self.modal.is_none() {
                    eprintln!("Colors extension=true folder=true persisted=true cancel=true");
                }
                self.fonts.metrics = self.shells[self.active].metrics();
                self.act(Op::Font(fonts::Action::Open), w, cx);
                self.modal == Some(Modal::Fonts)
            }
            677 => {
                use fonts::Action::*;
                for (role, pt) in [14, 14, 17, 18, 20].into_iter().enumerate() {
                    for a in [Role(role), PickSize(Some(pt))] {
                        self.act(Op::Font(a), w, cx)
                    }
                }
                self.act(Op::Font(Role(3)), w, cx);
                let index = self
                    .engine
                    .font_families()
                    .iter()
                    .position(|name| name == "Menlo")
                    .unwrap();
                self.act(Op::Font(PickFamily(index + 1)), w, cx);
                self.fonts.draft.0[3].family.as_deref() == Some("Menlo")
            }
            682 => {
                self.act(Op::Confirm, w, cx);
                self.fonts.saving
            }
            #[cfg(debug_assertions)]
            693 => {
                let face = self.source.fixture_editor_face();
                let all = face == Some(("Menlo".into(), 18.))
                    && [&self.git.view, &self.git.theirs, &self.tools.view]
                        .iter()
                        .all(|p| p.fixture_editor_face() == face);
                eprintln!("Font override={all} face={face:?}");
                all
            }
            694 => {
                let before = self.fonts.metrics;
                let after = self.shells[self.active].metrics();
                eprintln!("Font grid {before:?} -> {after:?}");
                let store = Store::new(self.session.root.join(".git/prefs"));
                let ok = self.modal.is_none()
                    && after[0] > 0
                    && after[0] < before[0]
                    && store.fonts().unwrap() == cx.global::<fonts::Typography>().0;
                self.act(Op::Font(fonts::Action::Open), w, cx);
                self.act(Op::Font(fonts::Action::Defaults), w, cx);
                self.act(Op::Escape, w, cx);
                ok && cx.global::<fonts::Typography>().0.0[4].size == Some(20)
            }
            696 => {
                self.act(Op::Font(fonts::Action::Open), w, cx);
                self.act(Op::Font(fonts::Action::Defaults), w, cx);
                self.act(Op::Confirm, w, cx);
                self.fonts.saving
            }
            #[cfg(debug_assertions)]
            704 => {
                let face = self.source.fixture_editor_face();
                let expected = self.shells[self.active].leftmost().surface_font();
                let restored = face.is_some() && face == expected;
                eprintln!("Font restored={restored} face={face:?} expected={expected:?}");
                restored
            }
            705 => {
                if self.modal.is_none()
                    && self.fonts.metrics == self.shells[self.active].metrics()
                    && cx.global::<fonts::Typography>().0 == Default::default()
                {
                    eprintln!("Fonts roles=true persisted=true cancel=true grid=true reset=true");
                }
                self.modal.is_none()
            }
            #[cfg(debug_assertions)]
            706 | 708 | 710 | 712 => {
                let ready = self.modal == (step >= 709).then_some(Modal::Background);
                crate::request_fixture_frame(w, cx);
                eprintln!(
                    "Appearance foreground step={step} ready={ready} active={}",
                    w.is_window_active()
                );
                ready
            }
            709 => {
                self.act(Op::Theme(theme::Action::Background), w, cx);
                self.modal == Some(Modal::Background)
            }
            713 => {
                self.act(Op::Theme(theme::Action::Preset(3)), w, cx);
                self.fonts.saving
            }
            718 => {
                self.act(Op::Confirm, w, cx);
                theme::current() == Some(0xf5f2e9) && self.modal.is_none()
            }
            #[cfg(debug_assertions)]
            721 | 741 => {
                let expected = if step == 721 { 0xf5f2e9 } else { 0x112b27 };
                let actual = self.shells[self.active].surface_background();
                eprintln!("Appearance terminal step={step} actual={actual:06x}");
                theme::current() == Some(expected) && actual == expected
            }
            724 => {
                self.act(Op::Theme(theme::Action::Background), w, cx);
                self.act(Op::Theme(theme::Action::Custom), w, cx);
                self.settings.input.set_query("#1E1E2E", Some("#000"));
                self.act(Op::Confirm, w, cx);
                self.background.error.is_some() && !self.fonts.saving
            }
            727 => {
                self.act(Op::Escape, w, cx);
                let ok = !self.background.custom && theme::current() == Some(0xf5f2e9);
                self.act(Op::Theme(theme::Action::Custom), w, cx);
                self.settings.input.set_query("#1E1E2E", Some(" #112b27 "));
                ok
            }
            734 => {
                let ok = self.settings.wells[0].color() == 0x112b27;
                self.act(Op::Confirm, w, cx);
                ok && self.fonts.saving
            }
            738 => {
                let store = Store::new(self.session.root.join(".git/prefs"));
                self.act(Op::Confirm, w, cx);
                self.modal.is_none()
                    && theme::current() == Some(0x112b27)
                    && store.background().unwrap() == theme::current()
            }
            744 => {
                self.act(Op::Theme(theme::Action::Background), w, cx);
                self.act(Op::Theme(theme::Action::Preset(0)), w, cx);
                self.fonts.saving
            }
            750 => {
                self.act(Op::Confirm, w, cx);
                if self.modal.is_none()
                    && theme::current().is_none()
                    && self.fonts.metrics == self.shells[self.active].metrics()
                {
                    eprintln!(
                        "Background preset=true invalid=true cancel=true hex=true persisted=true reset=true"
                    );
                }
                let file = Store::new(self.session.root.join(".git/prefs"))
                    .terminal_config()
                    .unwrap();
                std::fs::write(
                    file,
                    "background = 193a33\npalette = 2=#37ae8b\nfont-size = 18\nkeybind = ctrl+alt+b=reset_font_size\nkeybind = ctrl+x>ctrl+y=reset_font_size\nkeybind = desk/ctrl+d=deactivate_key_table\nkeybind = alt+j=activate_key_table:desk\nkeybind = ctrl+x>cmd+f=activate_key_table:desk\nkeybind = desk/cmd+f=deactivate_key_table\n",
                )
                .unwrap();
                self.terminal_config(false, cx);
                theme::effective() == Some(0x193a33)
                    && self.engine.git_palette()[1] == 0x37ae8b
                    && self.engine.history_key().bound(0x30b)
            }
            #[cfg(debug_assertions)]
            751 => {
                if std::env::var_os("WB_KEYS_TEST").is_some() {
                    self.shells[self.active].view.focus_handle(cx).focus(w, cx);
                }
                self.shells[self.active].fixture_chord(7, b'x')
            }
            #[cfg(debug_assertions)]
            752 => {
                let p = &self.shells[self.active];
                let keys = p.keys();
                let face = self.source.fixture_editor_face();
                let expected = p.leftmost().surface_font();
                let updated =
                    face == expected && face.is_some_and(|(_, size)| (size - 18.).abs() < 0.1);
                eprintln!("Font reload={updated} actual={expected:?}");
                if !updated {
                    return w.remove_window();
                }
                eprintln!("Key chord {keys:?}");
                keys.is_some_and(|k| k.sequence == ["⌃X"])
                    && self.shells[1 - self.active].keys().is_none()
                    && p.fixture_chord(16, b'y')
            }
            #[cfg(debug_assertions)]
            753 => {
                let p = &self.shells[self.active];
                p.keys().is_none() && p.fixture_binding(c"activate_key_table:desk")
            }
            #[cfg(debug_assertions)]
            754 => {
                let p = &self.shells[self.active];
                let keys = p.keys();
                eprintln!("Key table {keys:?}");
                keys.is_some_and(|k| k.tables == ["desk"])
                    && self.shells[1 - self.active].keys().is_none()
                    && p.fixture_chord(2, b'd')
            }
            #[cfg(debug_assertions)]
            755 => {
                let p = &self.shells[self.active];
                let mut ok = p.keys().is_none();
                if ok && std::env::var_os("WB_KEYS_TEST").is_some() {
                    ok = p.ready()
                        && !p.fixture_active_find()
                        && p.fixture_chord(7, b'x')
                        && p.fixture_active_find()
                        && p.keys()
                            .is_some_and(|k| k.tables == ["desk"] && k.sequence.is_empty())
                        && p.fixture_active_find()
                        && p.keys().is_none()
                        && !p.fixture_active_find()
                        && p.fixture_option_table()
                        && p.keys().is_some_and(|k| k.tables == ["desk"])
                        && self.shells[1 - self.active].keys().is_none()
                        && p.fixture_active_find()
                        && p.keys().is_none();
                    eprintln!("Keys contextual_find={ok}");
                }
                if ok {
                    eprintln!("Keys sequence=true table=true isolated=true cleared=true");
                }
                ok
            }
            756 => {
                let file = Store::new(self.session.root.join(".git/prefs"))
                    .terminal_config()
                    .unwrap();
                let size = self.shells[self.active].metrics();
                std::fs::write(file, "invalid-option-for-test = true\n").unwrap();
                self.terminal_config(false, cx);
                self.notice.contains("无效")
                    && theme::effective() == Some(0x193a33)
                    && self.engine.git_palette()[1] == 0x37ae8b
                    && self.engine.history_key().bound(0x30b)
                    && size[0] < self.fonts.metrics[0]
            }
            759 => {
                let file = Store::new(self.session.root.join(".git/prefs"))
                    .terminal_config()
                    .unwrap();
                std::fs::write(file, include_str!("../../../resources/terminal.conf")).unwrap();
                self.terminal_config(false, cx);
                theme::effective().is_none() && !self.engine.history_key().bound(0x30b)
            }
            766 => {
                if self.fonts.metrics == self.shells[self.active].metrics() {
                    eprintln!("Config valid=true reload=true rejected=true restored=true");
                }
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
                w.dispatch_action(Box::new(menu::Larger), cx);
                cx.get_menus().is_some_and(|m| m.len() >= 6)
            }
            771 => {
                let enlarged = self.shells[self.active].metrics();
                eprintln!("Menu font {:?} -> {:?}", self.fonts.metrics, enlarged);
                w.dispatch_action(Box::new(menu::ActualSize), cx);
                enlarged[0] < self.fonts.metrics[0]
            }
            777 => {
                ghostty_host::titles::fixture_find_menu(w, cx)
                    && self.shells[self.active].metrics() == self.fonts.metrics
            }
            782 => {
                let ok = self.search_terminal == Some(true);
                self.act(Op::Filter, w, cx);
                w.refresh();
                self.shells[self.active].request_test_frame();
                ok && self.browser.filter_open
            }
            783..=784 => {
                w.refresh();
                self.shells[self.active].request_test_frame();
                true
            }
            785 => {
                self.filter.view.focus_handle(cx).is_focused(w)
                    && ghostty_host::titles::fixture_find_menu(w, cx)
            }
            790 => {
                let ok = self.search_terminal == Some(false);
                self.act(Op::Escape, w, cx);
                self.act(Op::Filter, w, cx);
                w.dispatch_action(Box::new(menu::SearchProject), cx);
                ok
            }
            #[cfg(debug_assertions)]
            795 => {
                if self.modal == Some(Modal::Finder) {
                    eprintln!(
                        "Menu installed=true zoom=true reset=true terminal_find=true source_find=true project=true"
                    );
                }
                self.act(Op::Escape, w, cx);
                let dir = self.session.root.join("启动器");
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(
                    dir.join("package.json"),
                    r#"{"devDependencies":{"vite":"*"},"scripts":{"dev":"vite","build":"echo build"}}"#,
                )
                .unwrap();
                w.dispatch_action(Box::new(menu::OpenProject), cx);
                true
            }
            #[cfg(debug_assertions)]
            802..=838 => launcher::check(step, self.session.root.clone(), cx),
            #[cfg(debug_assertions)]
            844 => {
                if cx.windows().len() == 1 && !self.session.root.join("启动器/ran").exists() {
                    eprintln!(
                        "Launcher detected=true review=true cancelled=true preferred=true stale=true reused=true"
                    );
                }
                true
            }
            848 => {
                w.dispatch_action(Box::new(menu::NewPage), cx);
                true
            }
            856 => {
                let ok = self.pages.selected == Some(0)
                    && self
                        .pages
                        .current()
                        .is_some_and(|p| !p.exited() && p.metrics()[0] > 0);
                w.dispatch_action(Box::new(First), cx);
                ok
            }
            857..=859 => {
                w.refresh();
                self.pages.extra[0].request_test_frame();
                true
            }
            860 => {
                let ok = self.pages.selected.is_none() && !self.tools.visible;
                assert_eq!(self.pages.visible_slots(), [0, 2, 1]);
                w.dispatch_action(Box::new(Second), cx);
                ok
            }
            865 => {
                if self.pages.selected != Some(0) {
                    eprintln!("Edit failed step=865 pages={:?}", self.pages.selected);
                    return cx.quit();
                }
                self.act(Op::Close, w, cx);
                let ok = matches!(self.modal, Some(Modal::ClosePages(_)));
                self.act(Op::Escape, w, cx);
                ok && self.pages.extra.len() == 1
            }
            868 => {
                self.act(Op::Close, w, cx);
                self.act(Op::Confirm, w, cx);
                // Render the successor's focus target before dispatching First.
                #[cfg(debug_assertions)]
                crate::request_fixture_frame(w, cx);
                self.pages.extra.is_empty() && self.modal.is_none() && self.tools.visible
            }
            870 => {
                assert_eq!(self.active_page_slot(), 1);
                w.dispatch_action(Box::new(First), cx);
                true
            }
            873 => {
                if self.pages.current().is_none() && !self.tools.visible {
                    eprintln!("Pages new=true switch=true cancel=true closed=true");
                }
                std::fs::write(self.session.root.join("跳转 验证.txt"), "一行\n😀中文\n").unwrap();
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
                w.refresh();
                #[cfg(debug_assertions)]
                if ghostty_host::titles::fixture_window_occluded(w) {
                    // With a paused display link the newly selected page can
                    // still be masked by the previous page's native views.
                    crate::request_fixture_frame(w, cx);
                }
                true
            }
            877 => self.shells[self.active].probe(c"终端 `跳转 验证.txt:2:3`", c"unexpected", true),
            882 => self.shells[self.active].path_click_test(),
            887 => {
                let ok = self
                    .browser
                    .document
                    .as_ref()
                    .is_some_and(|d| d.path == std::path::Path::new("跳转 验证.txt"))
                    && self.source.selection_utf16() == Some((5, 5))
                    && !self.top_hidden
                    && !self.git.visible;
                if ok {
                    eprintln!("Path click=true wide=true quoted=true caret=true");
                } else {
                    eprintln!("Path caret={:?}", self.source.selection_utf16());
                }
                ok
            }
            890 => {
                #[cfg(debug_assertions)]
                {
                    let accepted = self.finder.input.fixture_file_find(false);
                    self.poll_query(w, cx);
                    if accepted && self.find_bar.native {
                        eprintln!("Find local_document=true repeats=true modifier_scope=true");
                    }
                }
                self.find_bar.native
            }
            896 => {
                let ok = self.find_bar.native && self.source.find_source(SourceFind::Visible);
                self.act(Op::Escape, w, cx);
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
                w.refresh();
                ok
            }
            899 => {
                #[cfg(debug_assertions)]
                if self.finder.input.fixture_file_find(true) {
                    eprintln!("Find terminal_passthrough=true");
                }
                self.act(Op::Find, w, cx);
                self.search.check_find(true);
                self.search_terminal == Some(true)
            }
            902..=904 => {
                w.refresh();
                self.shells[self.active].request_test_frame();
                true
            }
            906 => {
                let counts = self.search.search_counts();
                eprintln!("Search counts={counts:?}");
                self.act(Op::Match(false), w, cx);
                counts[1] == 2 && self.search.search_focused()
            }
            910 => {
                let counts = self.search.search_counts();
                eprintln!("Search next={counts:?}");
                self.act(Op::Match(true), w, cx);
                counts == [0, 2]
            }
            914 => {
                let counts = self.search.search_counts();
                eprintln!("Search previous={counts:?}");
                self.act(Op::Escape, w, cx);
                if self.search_terminal.is_none()
                    && self.shells[self.active].view.focus_handle(cx).is_focused(w)
                {
                    eprintln!("Find native=true counts=true restored=true");
                }
                let other = 1 - self.active;
                self.act(Op::Tab(other), w, cx);
                counts == [1, 2] && self.search_terminal.is_none()
            }
            918 => {
                self.act(Op::Find, w, cx);
                self.search.check_find(true);
                self.search_origin == Some(self.shells[self.active].view.focus_handle(cx))
            }
            926 => {
                let counts = self.search.search_counts();
                eprintln!("Search other={counts:?}");
                self.act(Op::Tab(1 - self.active), w, cx);
                if counts[1] == 0 && self.search_terminal.is_none() {
                    eprintln!("Find session_isolated=true");
                }
                w.refresh();
                #[cfg(debug_assertions)]
                if ghostty_host::titles::fixture_window_occluded(w) {
                    // The just-selected tab must be laid out before AppKit
                    // can present a popover anchored to its terminal view.
                    crate::request_fixture_frame(w, cx);
                }
                true
            }
            927 => {
                w.dispatch_action(Box::new(menu::SecureKeyboard), cx);
                self.shells[self.active]
                    .terminal_command(ghostty_host::TerminalCommand::ToggleSecure)
            }
            929 => {
                let p = &self.shells[self.active];
                #[cfg(debug_assertions)]
                if !p.test_shield() {
                    return cx.quit();
                }
                let isolated = p.password_input()
                    && !self.shells[1 - self.active].password_input()
                    && ghostty_host::secure::selected();
                w.dispatch_action(Box::new(menu::SecureKeyboard), cx);
                isolated && p.terminal_command(ghostty_host::TerminalCommand::ToggleSecure)
            }
            933 => {
                if !self.shells[self.active].password_input() && !ghostty_host::secure::selected() {
                    eprintln!("Secure fixture=true scoped=true global=true reset=true");
                }
                true
            }
            930 => {
                w.dispatch_action(Box::new(menu::TerminalReadOnly), cx);
                true
            }
            934 => {
                let p = &self.shells[self.active];
                p.locked()
                    && !self.shells[1 - self.active].locked()
                    && p.probe(c"WB-LOCKED", c"never", true)
            }
            938 => {
                let ok = self.shells[self.active].probe(c"", c"WB-LOCKED", false);
                w.dispatch_action(Box::new(menu::TerminalReadOnly), cx);
                ok
            }
            942 => {
                let p = &self.shells[self.active];
                !p.locked() && p.probe(c"WB-UNLOCKED", c"WB-LOCKED", true)
            }
            #[cfg(debug_assertions)]
            943..=945 => self.palette_fixture(step, w, cx),
            946 => {
                if self.shells[self.active].probe(c"WB-UNLOCKED", c"WB-LOCKED", false) {
                    eprintln!("ReadOnly blocked=true unlocked=true isolated=true");
                }
                w.dispatch_action(Box::new(menu::CommandPalette), cx);
                true
            }
            953 => {
                self.palette
                    .field
                    .set_query("", Some("Toggle Read-Only Mode"));
                self.modal == Some(Modal::Palette)
            }
            960 => {
                self.run_palette(Some(0), w, cx);
                self.modal.is_none()
            }
            963 => {
                if !self.shells[self.active].locked() || self.shells[1 - self.active].locked() {
                    false
                } else {
                    w.dispatch_action(Box::new(menu::TerminalReadOnly), cx);
                    true
                }
            }
            966 => {
                self.shells[1 - self.active].set_tab_title("Shell 定位😀");
                self.toggle_palette(w, cx);
                self.palette
                    .field
                    .set_query("", Some("Focus: Shell 定位😀"));
                true
            }
            971 => {
                let old = self.active;
                if !self.palette.single_jump_to(
                    &self.shells[1 - old].view.focus_handle(cx),
                    "Focus: Shell 定位😀",
                ) {
                    return cx.quit();
                }
                self.run_palette(Some(0), w, cx);
                let ok = self.active == 1 - old;
                self.shells[1 - old].set_tab_title("");
                eprintln!("Palette named_target={ok}");
                self.act(Op::Tab(old), w, cx);
                ok
            }
            973 => {
                self.toggle_palette(w, cx);
                self.modal == Some(Modal::Palette)
            }
            975 => {
                self.toggle_palette(w, cx);
                if self.modal.is_none() && self.focused_terminal(w, cx).is_some_and(|p| !p.locked())
                {
                    eprintln!(
                        "Palette configured=true selected=true isolated=true jump=true cancel=true"
                    );
                }
                true
            }
            976 => {
                clipboard::install(
                    self.engine.clone(),
                    Store::new(self.session.root.join(".git/fixture-prefs")),
                    cx,
                );
                clipboard::open(cx);
                true
            }
            983..=1035 => clipboard::check(step - 30, cx),
            1038 => {
                self.act(Op::Theme(theme::Action::Language), w, cx);
                self.modal.is_none()
            }
            1044..=1058 => clipboard::settings::check(step - 30, cx),
            1061 => {
                clipboard::finish_test(cx);
                w.remove_window();
                return;
            }
            _ => true,
        };
        if !success {
            eprintln!(
                "Edit failed step={step} error={:?} git={:?} remote={:?} conflict={:?} history={:?} tools={:?}",
                self.browser.error,
                self.git.error,
                self.sync.error,
                self.conflict.error,
                self.file_git.error,
                self.tools.error
            );
            cx.quit();
        }
    }
}
