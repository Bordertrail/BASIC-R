use super::*;
use workbench_services::git::{Change, RestoreReview};

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Batch(bool),
    Ignore(bool),
    Open,
    Restore(bool),
}
impl Workbench {
    pub(crate) fn check_change(&mut self, i: usize, side: bool, cx: &mut Context<Self>) {
        if self.git.navigation_busy() {
            return;
        }
        if let Some(change) = self.git.repo.as_ref().and_then(|r| r.status.changes.get(i))
            && !change.conflict
        {
            let key = (change.path.clone(), side);
            let reveal = change.untracked && self.git.selected.as_ref() == Some(&key);
            if (side && !change.staged()) || (!side && !change.unstaged()) {
                return;
            }
            let checked = Arc::make_mut(&mut self.git.checked);
            let adding = !checked.remove(&key);
            if adding {
                checked.insert(key);
            }
            self.git.list.check(side, change.untracked, adding);
            self.git.checked_revision += 1;
            if reveal {
                self.git.reveal_change(i, side);
            }
            cx.notify();
        }
    }
    pub(crate) fn finish_operation(&mut self, abort: bool, w: &mut Window, cx: &mut Context<Self>) {
        use ghostty_host::titles::{self, ClosePrompt};
        if abort && let Some(Modal::Abort(op, generation)) = self.modal {
            if titles::close_prompt(w, ClosePrompt::Poll) != Some(true) {
                return;
            }
            self.act(Op::Escape, w, cx);
            if self.git.generation != generation
                || self.git.repo.as_ref().and_then(|r| r.active_operation()) != Some(op)
            {
                self.git.error = Some(tr("Git 操作状态已改变。请刷新 Git 后重试。").into());
                cx.notify();
                return;
            }
        } else {
            if self.git.writing
                || self.git.loading
                || self.editor.saving
                || !self.git.visible
                || self.modal.is_some()
            {
                return;
            }
            let Some(repo) = self.git.repo.as_ref() else {
                return;
            };
            let Some(op) = repo.active_operation() else {
                return;
            };
            if abort {
                let title = tr("中止 {}？").replace("{}", op);
                if titles::begin_destructive_prompt(
                    w,
                    [
                        &title,
                        tr("Git 会撤销此操作，解决冲突时所做的编辑可能会丢失。"),
                        tr("取消"),
                        tr("继续"),
                    ],
                ) {
                    self.open_modal(Modal::Abort(op, self.git.generation), w, cx);
                } else {
                    self.git.error = Some(tr("无法打开中止确认窗口。").into());
                    cx.notify();
                }
                return;
            }
            if repo.status.changes.iter().any(|c| c.conflict) {
                return;
            }
        }
        let generation = self.git.generation;
        if !self.guard_edit(Intent::FinishGit(abort, generation), w, cx) {
            self.resume_operation(abort, generation, cx);
        }
    }
    pub(crate) fn resume_operation(
        &mut self,
        abort: bool,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        if self.git.generation != generation
            || !self.git.visible
            || self.git.loading
            || self.git.writing
            || self.modal.is_some()
            || self.unsaved()
        {
            self.git.error = Some(tr("Git 操作状态已改变。请刷新 Git 后重试。").into());
            cx.notify();
            return;
        }
        if let Some(repo) = self.git.repo.clone() {
            self.git_mutation(cx, move || repo.finish_operation(abort));
        }
    }
    pub(super) fn reload_after_failure(&mut self, error: std::io::Error, cx: &mut Context<Self>) {
        self.refresh_git(cx);
        self.git.failure = Some(language::git_error(error));
    }
    pub(super) fn git_mutation(
        &mut self,
        cx: &mut Context<Self>,
        perform: impl FnOnce() -> std::io::Result<()> + Send + 'static,
    ) {
        // A batch action can supersede an in-flight diff. Keep it alive up
        // to this point so cancelling a save prompt preserves the inspector.
        self.git.cancel_selection();
        self.git.writing = true;
        self.git.notice = None;
        self.git.error = None;
        self.git.failure = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { perform() })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.git.writing = false;
                s.refresh_tree(cx);
                match result {
                    Ok(()) => {
                        s.git.notice = Some(tr("完成").into());
                        s.refresh_git(cx);
                    }
                    Err(e) => s.reload_after_failure(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn git_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        let list_action = matches!(action, Action::Batch(_) | Action::Ignore(true));
        if self.git.navigation_busy()
            || (self.git.loading && !list_action)
            || !self.git.visible
            || self.editor.saving
            || (list_action && (self.git.page != Page::Changes || self.modal.is_some()))
        {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let changes = &repo.status.changes;
        match action {
            Action::Batch(staged) => {
                let selected = self
                    .git
                    .checked
                    .iter()
                    .filter_map(|(p, side)| (*side == staged).then_some(p.as_str()))
                    .collect::<std::collections::HashSet<_>>();
                let items: Arc<[Change]> = changes
                    .iter()
                    .filter(|c| !c.conflict && (if staged { c.staged() } else { c.unstaged() }))
                    .filter(|c| selected.is_empty() || selected.contains(c.path.as_str()))
                    .cloned()
                    .collect();
                if items.is_empty() {
                    return;
                }
                if !staged && self.save_before_git(AfterSave::Stage(items.clone()), w, cx) {
                    return;
                }
                self.git_mutation(cx, move || repo.batch_stage(&items, staged));
            }
            Action::Ignore(multiple) => {
                let selected = self
                    .git
                    .checked
                    .iter()
                    .filter_map(|(p, side)| (multiple && !side).then_some(p.as_str()))
                    .collect::<std::collections::HashSet<_>>();
                let items: Arc<[Change]> = changes
                    .iter()
                    .filter(|c| {
                        c.untracked
                            && if multiple {
                                selected.contains(c.path.as_str())
                            } else {
                                self.git.preview.as_ref().is_some_and(|p| p.change == **c)
                            }
                    })
                    .cloned()
                    .collect();
                if !items.is_empty() {
                    if self.save_before_git(AfterSave::Ignore(items.clone()), w, cx) {
                        return;
                    }
                    self.git_mutation(cx, move || repo.ignore(&items));
                }
            }
            Action::Open => {
                let Some(p) = &self.git.preview else { return };
                let path = repo.root.join(&p.change.path);
                if let Ok(rel) = path.strip_prefix(&self.session.root) {
                    self.read_file(rel.to_owned(), w, cx);
                }
            }
            Action::Restore(partial) => {
                let Some(preview) = self.git.preview.clone() else {
                    return;
                };
                if preview.staged || !preview.change.restorable() || self.modal.is_some() {
                    return;
                }
                let hunk = if partial {
                    let Some(i) = self.git.hunk else { return };
                    Some(i)
                } else {
                    None
                };
                if self.save_before_git(AfterSave::Review(preview.clone(), hunk), w, cx) {
                    return;
                }
                let generation = self.git.generation;
                let english = language::english_enabled();
                self.git.writing = true;
                self.git.error = None;
                self.git.failure = None;
                self.git.notice = None;
                cx.notify();
                cx.spawn_in(w, async move |this, cx| {
                    let requested = preview.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move { repo.review_restore(&requested, hunk, english) })
                        .await;
                    crate::sheet::update_origin(&this, cx, |s, w, cx| {
                        s.git.writing = false;
                        if s.git.generation == generation
                            && s.git.visible
                            && s.git.page == Page::Changes
                            && !s.git.loading
                            && s.modal.is_none()
                            && s.git
                                .preview
                                .as_ref()
                                .is_some_and(|p| Arc::ptr_eq(p, &preview))
                        {
                            match result {
                                Err(e) => s.reload_after_failure(e, cx),
                                Ok(review) => s.present_restore(review, w, cx),
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }
    fn restore_draft(&self, review: &RestoreReview) -> bool {
        self.editor.saving
            || (self.unsaved()
                && self
                    .browser
                    .document
                    .as_ref()
                    .is_some_and(|d| review.affects(&self.session.root.join(&d.path))))
    }
    pub(super) fn present_restore(
        &mut self,
        review: RestoreReview,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.restore_draft(&review) {
            self.git.error = Some(tr("文档已更改。请关闭此预览后重新查看。").into());
            return;
        }
        self.git.hunk = review.hunk();
        self.git.preview = Some(review.preview().clone());
        self.git.paint();
        self.open_modal(Modal::Restore(Arc::new(review)), w, cx);
    }
    pub(crate) fn restore_git(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Restore(review)) = &self.modal else {
            return;
        };
        let review = review.clone();
        self.act(Op::Escape, w, cx);
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        if self.git.writing
            || self.git.loading
            || !self.git.visible
            || self.git.page != Page::Changes
            || !self
                .git
                .preview
                .as_ref()
                .is_some_and(|p| Arc::ptr_eq(p, review.preview()))
            || self.restore_draft(&review)
        {
            self.git.error = Some(
                workbench_services::git::Issue::RestoreChanged.message(language::english_enabled()),
            );
            cx.notify();
            return;
        }
        self.git_mutation(cx, move || repo.restore_reviewed(&review));
    }
}
