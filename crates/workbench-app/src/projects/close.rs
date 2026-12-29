use super::*;
use ghostty_host::titles;

#[derive(Clone)]
pub(crate) struct ProjectClose {
    owner: WindowId,
    root: PathBuf,
    members: BTreeMap<WindowId, quit::Activity>,
}

impl Workbench {
    // A macOS tab group can include unrelated projects. Match only the owner
    // and its detached companions, using both window identity and directory.
    fn project_snapshot(
        &self,
        owner: WindowId,
        root: PathBuf,
        w: &Window,
        cx: &App,
    ) -> Option<ProjectClose> {
        let mut members = BTreeMap::new();
        for handle in all_windows(cx) {
            let id = handle.window_id();
            let view = if id == w.window_handle().window_id() {
                self
            } else {
                handle.read(cx).ok()?
            };
            if view.mode == Mode::Ordinary || view.session.root != root {
                continue;
            }
            if view.pages.owner.map_or(id, |p| p.window_id()) == owner {
                members.insert(id, quit::Activity::read(view));
            }
        }
        members.contains_key(&owner).then_some(ProjectClose {
            owner,
            root,
            members,
        })
    }

    pub(super) fn close_selected_project(
        &mut self,
        id: WindowId,
        root: PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Completing the hold is the authorization for this project only.
        let Some(plan) = self.project_snapshot(id, root, w, cx) else {
            return;
        };
        if plan.owner == w.window_handle().window_id() {
            self.finish_project_close(plan, w, cx);
            return;
        }
        // Release the menu window's borrow before inspecting all windows.
        cx.defer(move |cx| {
            if let Some(target) = all_windows(cx)
                .into_iter()
                .find(|h| h.window_id() == plan.owner)
            {
                let _ = target.update(cx, |s, w, cx| s.finish_project_close(plan, w, cx));
            }
        });
    }

    pub(crate) fn finish_project_close(
        &mut self,
        plan: ProjectClose,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if plan.owner != w.window_handle().window_id()
            || self.session.root != plan.root
            || self.mode == Mode::Ordinary
            || self.pages.owner.is_some()
        {
            return;
        }
        if self.modal.is_some()
            || self.git.writing
            || self.tools.config_pending
            || titles::attached_sheet(w)
        {
            titles::focus_project(w);
            return;
        }
        let Some(now) = self.project_snapshot(plan.owner, plan.root.clone(), w, cx) else {
            return;
        };
        // An old confirmation must not terminate a new process or window.
        if !now.members.iter().all(|(id, activity)| {
            plan.members
                .get(id)
                .is_some_and(|before| before.covers(activity))
        }) {
            self.notice = tr("项目活动已变化，请重新长按关闭。").into();
            cx.notify();
            return;
        }
        let companions = all_windows(cx)
            .into_iter()
            .filter(|h| h.window_id() != plan.owner && now.members.contains_key(&h.window_id()))
            .collect::<Vec<_>>();
        for handle in &companions {
            let Ok(view) = handle.read(cx) else { return };
            if view.unsaved()
                || view.source.composing()
                || view.tools.config_pending
                || view.git.writing
                || view.modal.is_some()
            {
                let _ = handle.update(cx, |_, w, _| titles::focus_project(w));
                return;
            }
        }
        if self.unsaved() || self.source.composing() {
            titles::focus_project(w);
            if self.guard_edit(Intent::CloseProject(plan), w, cx) {
                return;
            }
        }
        for handle in companions {
            let _ = handle.update(cx, |s, w, cx| s.close_authorized(w, cx));
        }
        self.close_authorized(w, cx);
    }
}
