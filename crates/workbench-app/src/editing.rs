mod copy;
#[cfg(debug_assertions)]
mod probe;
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
