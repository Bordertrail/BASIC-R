use super::*;

impl Workbench {
    pub(crate) fn begin_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_modal(Modal::FileBusy, w, cx);
        self.browser.reading += 1;
        self.source.set_editable(false);
    }
    pub(crate) fn end_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.source.set_editable(true);
        self.modal = None;
        if let Some(previous) = self.previous.take() {
            previous.focus(w, cx);
        }
        cx.notify();
    }
    pub(crate) fn saved_cut(&self, saved: &workbench_services::files::Document, cx: &mut App) {
        if let Some(records) = &mut cx.default_global::<FileClipboard>().0
            && let Ok(relative) = self
                .session
                .root
                .join(&saved.path)
                .strip_prefix(&records.root)
            && let Some((_, dev, ino)) = records.items.iter_mut().find(|r| r.0 == relative)
        {
            (*dev, *ino) = saved.identity();
        }
    }
    pub(crate) fn resume_cut(
        &self,
        target: WindowHandle<Self>,
        folder: PathBuf,
        version: isize,
        cx: &mut App,
    ) {
        cx.defer(move |cx| {
            let _ = target.update(cx, |s, w, cx| {
                if s.modal.is_none()
                    && s.engine.clipboard_version() == version
                    && cx
                        .try_global::<FileClipboard>()
                        .and_then(|c| c.0.as_ref())
                        .is_some_and(|r| r.version == version)
                {
                    w.activate_window();
                    s.perform_operation(folder, true, Paste, String::new(), w, cx);
                }
            });
        });
    }
    pub(super) fn paste_cut(
        &mut self,
        cut: CutItems,
        parent: PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = w.window_handle().downcast::<Self>().unwrap();
        let root = self.session.root.clone();
        if self.git.writing || self.modal.is_some() || self.editor.saving || self.source.composing()
        {
            return;
        }
        // The source may have been closed and reopened since Cut, and nested
        // projects can display a second editor for the very same file.
        let sources = cut
            .items
            .iter()
            .map(|i| cut.root.join(&i.0))
            .collect::<Vec<_>>();
        let destination = root.join(&parent);
        let mut affected = Vec::new();
        for peer in projects::all_windows(cx) {
            if peer.window_id() == target.window_id() {
                continue;
            }
            let Ok(other) = peer.read(cx) else { continue };
            if other.mode == Mode::Ordinary {
                continue;
            }
            let project = &other.session.root;
            if sources.iter().any(|path| project.starts_with(path)) {
                self.browser.error = Some("请先关闭将被移动的项目窗口".into());
                cx.notify();
                return;
            }
            if !sources.iter().any(|path| path.starts_with(project)) {
                continue;
            }
            let ready = peer.update(cx, |s, win, cx| {
                if s.modal.is_some() || s.git.writing || s.editor.saving || s.source.composing() {
                    return false;
                }
                if !destination.starts_with(&s.session.root)
                    && s.browser.document.as_ref().is_some_and(|doc| {
                        let path = s.session.root.join(&doc.path);
                        sources.iter().any(|src| path.starts_with(src))
                    })
                    && s.guard_edit(
                        editing::Intent::Paste(target, parent.clone(), cut.version),
                        win,
                        cx,
                    )
                {
                    win.activate_window();
                    return false;
                }
                true
            });
            if !matches!(ready, Ok(true)) {
                self.browser.error = Some("请先完成来源窗口中的操作".into());
                cx.notify();
                return;
            }
            affected.push(peer);
        }
        // Do not lock any editor until every peer has completed its guard.
        for peer in &affected {
            let _ = peer.update(cx, |s, win, cx| s.begin_files(win, cx));
        }
        self.browser.error = None;
        self.begin_files(w, cx);
        let batch = cut.clone();
        cx.spawn_in(w, async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    batch
                        .items
                        .iter()
                        .map(|(path, dev, ino)| {
                            ops::move_between(
                                &batch.root,
                                path,
                                &root,
                                &parent,
                                &projects::name(path),
                                Some((*dev, *ino)),
                            )
                            .map(|dest| root.join(dest))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let mut moves = vec![];
            let mut remaining = vec![];
            let mut errors = vec![];
            for (item, result) in cut.items.into_iter().zip(results) {
                match result {
                    Ok(dest) => moves.push((cut.root.join(item.0), dest)),
                    Err(err) => {
                        errors.push(format!("{}，{err}", item.0.display()));
                        remaining.push(item);
                    }
                }
            }
            for peer in affected {
                let _ = peer.update(cx, |s, w, cx| {
                    s.end_files(w, cx);
                    s.rebase_transfers(&moves, cx);
                    s.files.selection = Selection::default();
                    s.refresh_tree(cx);
                });
            }
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.end_files(w, cx);
                s.rebase_transfers(&moves, cx);
                if !errors.is_empty() {
                    s.browser.error = Some(errors.join("，"));
                }
                if moves.is_empty() {
                    s.refresh_tree(cx);
                    return;
                };
                if cut.version == s.engine.clipboard_version() {
                    let paths = if remaining.is_empty() {
                        moves.iter().map(|m| m.1.clone()).collect::<Vec<_>>()
                    } else {
                        remaining.iter().map(|i| cut.root.join(&i.0)).collect()
                    };
                    if s.engine.file_list(&paths, false) {
                        cx.set_global(FileClipboard((!remaining.is_empty()).then(|| CutItems {
                            root: cut.root,
                            items: remaining,
                            version: s.engine.clipboard_version(),
                        })));
                    } else {
                        s.browser.error = Some("文件已移动，无法更新剪贴板".into());
                    }
                }
                let destinations = moves
                    .iter()
                    .filter_map(|m| m.1.strip_prefix(&s.session.root).ok().map(Path::to_owned))
                    .collect();
                s.select_destinations(destinations, cx);
            });
        })
        .detach();
    }
    fn rebase_transfers(&mut self, moves: &[(PathBuf, PathBuf)], cx: &mut Context<Self>) {
        for (old, new) in moves {
            if old != new
                && let Ok(path) = old.strip_prefix(&self.session.root)
            {
                self.apply_move(path, new.strip_prefix(&self.session.root).ok(), cx);
            }
        }
    }
}
