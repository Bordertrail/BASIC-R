//! A user decision may span two sheets and an asynchronous file save.
//! Keep the original operation, repository, and entry across that boundary.
use super::*;
use workbench_services::git::{Revision, sync::Upstream};

pub(super) enum Change {
    Stash(String, bool),
    Revision(Revision, RevisionAction),
    Pull(Upstream),
}

pub(crate) struct TreeRequest {
    generation: u64,
    page: Page,
    repo: Arc<Repository>,
    operation: Change,
    document: Option<PathBuf>,
}

impl TreeRequest {
    fn current(&self, s: &Workbench) -> bool {
        if !s.git.visible
            || s.git.page != self.page
            || s.git.generation != self.generation
            || s.git.writing
            || s.git.loading
            || s.modal.is_some()
            || s.unsaved()
            || s.git
                .repo
                .as_ref()
                .is_none_or(|r| !Arc::ptr_eq(r, &self.repo))
            || self.document.as_ref() != s.browser.document.as_ref().map(|d| &d.path)
        {
            return false;
        }
        match &self.operation {
            Change::Stash(..) => self.page == Page::Stash,
            Change::Revision(r, op) => {
                s.git.timeline.current() == Some(r)
                    && match op {
                        RevisionAction::Apply => self.page == Page::Stash && r.stash.is_some(),
                        RevisionAction::Pick | RevisionAction::Revert => {
                            self.page == Page::History && r.stash.is_none()
                        }
                        RevisionAction::Drop => false,
                    }
            }
            Change::Pull(up) => self.page == Page::Sync && s.sync.upstream.as_ref() == Some(up),
        }
    }
}

impl Workbench {
    pub(super) fn prepare_tree_change(
        &mut self,
        operation: Change,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        if self.modal.is_some() || self.git.writing || self.git.loading || !self.git.visible {
            return;
        }
        let request = Arc::new(TreeRequest {
            page: self.git.page,
            repo,
            generation: self.git.generation,
            operation,
            document: self.browser.document.as_ref().map(|d| d.path.clone()),
        });
        if !self.guard_edit(Intent::TreeChange(request.clone()), w, cx) {
            self.resume_tree_change(request, false, cx);
        }
    }

    pub(crate) fn resume_tree_change(
        &mut self,
        request: Arc<TreeRequest>,
        saved: bool,
        cx: &mut Context<Self>,
    ) {
        if !request.current(self) {
            self.stale_git_prompt(cx);
            return;
        }
        let root = self.session.root.clone();
        let document = if saved {
            self.browser.document.clone()
        } else {
            None
        };
        self.git_mutation(cx, move || {
            let refreshed;
            let repo = if let Some(doc) = document {
                refreshed = request.repo.after_editor_save(&root, &doc)?;
                &refreshed
            } else {
                &*request.repo
            };
            match &request.operation {
                Change::Stash(message, untracked) => repo.save_stash(message, *untracked),
                Change::Revision(r, op) => repo.apply_revision(r, *op),
                Change::Pull(up) => repo.pull(up),
            }
        });
    }
    pub(super) fn stale_git_prompt(&mut self, cx: &mut Context<Self>) {
        self.git.error = Some(tr("Git 操作状态已改变。请刷新 Git 后重试。").into());
        cx.notify();
    }
    pub(super) fn begin_git_prompt(
        &mut self,
        w: &Window,
        title: &str,
        detail: &str,
        destructive: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        use ghostty_host::titles;
        let labels = [title, detail, tr("取消"), tr("继续")];
        let opened = if destructive {
            titles::begin_destructive_prompt(w, labels)
        } else {
            titles::begin_close_prompt(w, labels)
        };
        if !opened {
            self.git.error = Some(tr("无法打开 Git 确认窗口。").into());
            cx.notify();
        }
        opened
    }
}
