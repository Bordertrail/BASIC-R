use super::*;

#[derive(Clone)]
pub(crate) struct TrashRequest(Vec<(PathBuf, ops::ReviewedEntry)>);

impl Workbench {
    fn refuse_changed_trash(&mut self, cx: &mut Context<Self>) {
        self.browser.error = Some(tr("所选文件已变化，请重新确认。").into());
        self.refresh_tree(cx);
        cx.notify();
    }
    pub(super) fn request_trash(
        &mut self,
        items: Vec<PathBuf>,
        reviewed: Vec<ops::ReviewedEntry>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty()
            || reviewed.len() != items.len()
            || reviewed
                .iter()
                .zip(&items)
                .any(|(entry, path)| entry.verify(&self.session.root, path).is_err())
        {
            return self.refuse_changed_trash(cx);
        }
        let edited = self
            .browser
            .document
            .as_ref()
            .is_some_and(|doc| items.iter().any(|p| doc.path.starts_with(p)));
        let request = TrashRequest(items.into_iter().zip(reviewed).collect());
        if edited && self.guard_edit(editing::Intent::Trash(request.clone()), w, cx) {
            return;
        }
        self.finish_trash(request, false, w, cx);
    }
    pub(crate) fn finish_trash(
        &mut self,
        mut request: TrashRequest,
        saved: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() || self.git.writing || self.editor.saving || self.source.composing()
        {
            return;
        }
        let root = self.session.root.clone();
        for (path, entry) in &mut request.0 {
            if saved {
                let Some(updated) = self
                    .browser
                    .document
                    .as_ref()
                    .and_then(|doc| entry.after_editor_save(&root, path, doc).ok())
                else {
                    return self.refuse_changed_trash(cx);
                };
                *entry = updated;
            }
            if entry.verify(&root, path).is_err() {
                return self.refuse_changed_trash(cx);
            }
        }
        // A nested workspace may have its own unsaved document. Don't leave
        // it pointing at an absent root or make its local changes unreachable.
        let mut peers = vec![];
        for window in projects::all_windows(cx) {
            if window.window_id() == w.window_handle().window_id() {
                continue;
            }
            let Ok(peer) = window.read(cx) else {
                continue;
            };
            if peer.mode == Mode::Ordinary {
                continue;
            }
            let project = &peer.session.root;
            let mut affected = false;
            for (path, _) in &request.0 {
                let source = root.join(path);
                if project.starts_with(&source)
                    || (source.starts_with(project)
                        && (peer.git.writing
                            || peer.modal.is_some()
                            || peer.editor.saving
                            || peer.browser.document.as_ref().is_some_and(|d| {
                                project.join(&d.path).starts_with(&source) && peer.unsaved()
                            })))
                {
                    self.browser.error =
                        Some(tr("请先关闭受影响的项目窗口或完成其中的编辑。").into());
                    cx.notify();
                    return;
                }
                affected |= source.starts_with(project);
            }
            if affected {
                peers.push(window);
            }
        }
        let mut failures = Vec::new();
        let mut moved = Vec::new();
        for (item, entry) in request.0 {
            match entry.verify(&root, &item) {
                Ok(identity) if self.engine.trash(&root.join(&item), identity) => {
                    moved.push(root.join(&item));
                    self.forget_trashed(&item, cx);
                }
                _ => failures.push(item.display().to_string()),
            }
        }
        for peer in peers {
            let _ = peer.update(cx, |s, _, cx| {
                for path in &moved {
                    if let Ok(item) = path.strip_prefix(&s.session.root) {
                        s.forget_trashed(item, cx);
                    }
                }
                s.quick.invalidate(false);
                s.refresh_tree(cx);
            });
        }
        if !failures.is_empty() {
            self.browser.error = Some(format!("{} {}", tr("无法移到废纸篓"), failures.join("、")));
        }
        self.quick.invalidate(false);
        self.refresh_tree(cx);
        cx.notify();
    }
    fn forget_trashed(&mut self, item: &Path, cx: &mut Context<Self>) {
        self.files
            .selection
            .items
            .retain(|path| !path.starts_with(item));
        if self
            .files
            .selection
            .anchor
            .as_ref()
            .is_some_and(|p| p.starts_with(item))
        {
            self.files.selection.anchor = None;
        }
        self.apply_move(item, None, cx);
    }
}
