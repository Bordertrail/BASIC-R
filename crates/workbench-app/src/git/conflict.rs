use super::*;
use workbench_services::git::conflict::{Block, Choice, Conflict, Resolution, blocks};
#[cfg(debug_assertions)]
mod file_probe;
mod host;
#[cfg(debug_assertions)]
mod submodule_probe;
mod view;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConflictOp {
    Open,
    Reload,
    Close,
    Confirm,
    Source(usize),
    Next(bool),
    Accept(Choice),
    Menu,
    Whole(usize),
    Save,
}
#[derive(Default)]
pub(crate) struct ConflictSheet {
    pub(super) dividers: conflict_layout::Dividers,
    generation: u64,
    pub loading: bool,
    pub snapshot: Option<Arc<Conflict>>,
    host: Option<host::Presentation>,
    epoch: u64,
    path: String,
    revision: u64,
    draft: String,
    remaining: bool,
    items: Vec<Block>,
    selection: usize,
    source: usize,
    line: usize,
    pub(super) menu: bool,
    pub pending: Option<ConflictOp>,
    #[cfg(debug_assertions)]
    pub responding: bool,
    #[cfg(debug_assertions)]
    find_step: std::cell::Cell<u8>,
    pub error: Option<String>,
}
impl ConflictSheet {
    pub(super) fn whole_choices(&self) -> Vec<(usize, &'static str)> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let ours = snapshot.versions[1].is_some();
        let theirs = snapshot.versions[2].is_some();
        [
            (ours, 1, "使用当前版本"),
            (theirs, 2, "使用传入版本"),
            (!ours || !theirs, 0, "保留删除"),
        ]
        .into_iter()
        .filter_map(|(on, i, label)| on.then_some((i, label)))
        .collect()
    }
    fn dirty(&self) -> bool {
        self.snapshot
            .as_ref()
            .and_then(|c| c.document.as_ref())
            .is_some_and(|d| self.draft != d.text)
    }
    fn parse(&mut self) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let Some(host) = &self.host else { return };
        self.draft = host.editor.text().unwrap_or_default();
        self.revision = host.editor.revision();
        (self.items, self.remaining) = blocks(&self.draft, snapshot.size);
        self.selection = self.selection.min(self.items.len().saturating_sub(1));
    }
    fn reveal(&self) {
        if let Some(v) = self.items.get(self.selection)
            && let Some(host) = &self.host
        {
            host.editor
                .reveal(self.draft[..v.range.start].encode_utf16().count(), 0);
        }
    }
    fn editable(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|c| c.document.is_some())
    }
    fn allow_edit(&self) {
        if let Some(host) = &self.host {
            host.editor
                .set_editable(self.editable() && !self.loading && self.pending.is_none());
        }
    }
    fn display(&mut self, snapshot: Conflict, keep: bool) {
        let Some(host) = &self.host else { return };
        for (i, pane) in host.sources.iter().enumerate() {
            pane.load(
                snapshot.versions[i]
                    .as_ref()
                    .and_then(|v| v.text.as_deref())
                    .unwrap_or_default(),
            );
        }
        if !keep {
            host.editor
                .load(snapshot.document.as_ref().map_or("", |d| &d.text));
        }
        self.snapshot = Some(Arc::new(snapshot));
        self.parse();
        self.reveal();
    }
}
impl Workbench {
    pub(crate) fn poll_conflict(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.conflict;
        let Some(host) = &c.host else { return };
        if c.loading || self.git.writing || host.editor.composing() {
            return;
        }
        let line = host.editor.caret()[0];
        let edited = c.revision != host.editor.revision();
        if edited || c.line != line {
            c.line = line;
            if edited {
                c.parse();
            }
            cx.notify();
        }
    }
    fn dismiss_conflict(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.close_git_options(cx);
        self.modal = None;
        self.conflict.close_host(cx);
        self.conflict.generation += 1;
        self.conflict.loading = false;
        self.conflict.snapshot = None;
        self.conflict.draft.clear();
        self.conflict.menu = false;
        self.conflict.remaining = false;
        self.conflict.line = 1;
        self.conflict.items.clear();
        self.conflict.pending = None;
        if let Some(previous) = self.previous.take() {
            previous.focus(w, cx);
        }
        cx.notify();
    }
    pub(crate) fn conflict_op(
        &mut self,
        action: ConflictOp,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use ConflictOp::*;
        if self.git.writing
            || self.git.loading
            || self.conflict.loading && !matches!(action, Close | Confirm)
            || self
                .conflict
                .host
                .as_ref()
                .is_some_and(|f| f.editor.composing())
        {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        if action == Open
            && let Some(p) = self.git.preview.as_ref().filter(|p| p.change.conflict)
            && self.save_before_git(AfterSave::Resolve(p.change.clone()), w, cx)
        {
            return;
        }
        self.poll_conflict(cx);
        let c = &mut self.conflict;
        let confirmed = c.pending.is_some();
        let action = if let Some(pending) = c.pending {
            if action == Close {
                c.clear_prompt(cx);
                c.pending = None;
                c.allow_edit();
                cx.notify();
                return;
            }
            if action != Confirm || c.prompt_response(cx) != Some(true) {
                return;
            }
            c.clear_prompt(cx);
            pending
        } else {
            action
        };
        if c.menu && action == Close {
            c.menu = false;
            cx.notify();
            return;
        }
        c.menu = false;
        match action {
            Open | Reload => {
                if action == Open {
                    let Some(p) = self.git.preview.as_ref().filter(|p| p.change.conflict) else {
                        return;
                    };
                    if self.editor.saving {
                        self.git.error = Some(tr("请先保存编辑器中的更改。").into());
                        cx.notify();
                        return;
                    }
                    self.conflict.path = p.change.path.clone();
                    self.conflict.selection = 0;
                    self.conflict.source = 1;
                    self.conflict.dividers = Default::default();
                    self.open_modal(Modal::Conflict, w, cx);
                    self.open_conflict_host(w, cx);
                    return;
                }
                let c = &mut self.conflict;
                let path = c.path.clone();
                let keep = action == Reload && c.dirty();
                c.error = None;
                c.loading = true;
                c.generation += 1;
                let generation = c.generation;
                c.allow_edit();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { repo.conflict(&path) })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        let c = &mut s.conflict;
                        if c.generation != generation || s.modal != Some(Modal::Conflict) {
                            return;
                        }
                        c.loading = false;
                        match result {
                            Ok(snapshot) if keep && snapshot.document.is_none() => {
                                c.error =
                                    Some(tr("文件已无法作为文本编辑，合并草稿已保留。").into())
                            }
                            Ok(snapshot) => c.display(snapshot, keep),
                            Err(e) => c.error = Some(language::git_error(e)),
                        }
                        c.allow_edit();
                        cx.notify()
                    });
                })
                .detach();
            }
            Source(i) => c.source = i,
            Menu if c.snapshot.is_some() => {
                let generation = c.generation;
                self.show_options(Pick::Whole(generation), w, cx);
                self.conflict.menu = self.git.picker.is_some();
            }
            Next(forward) => {
                c.selection = if forward {
                    (c.selection + 1).min(c.items.len().saturating_sub(1))
                } else {
                    c.selection.saturating_sub(1)
                };
                c.reveal();
            }
            Accept(choice) => {
                let Some(item) = c.items.get(c.selection) else {
                    return;
                };
                let at = c.draft[..item.range.start].encode_utf16().count();
                let Some(host) = &c.host else { return };
                if host.editor.replace_block(
                    at,
                    &c.draft[item.range.clone()],
                    &item.replacement(&c.draft, choice),
                ) {
                    c.parse();
                    if c.items.is_empty() {
                        if let Some(host) = &c.host {
                            host.editor.reveal(at, 0);
                        }
                    } else {
                        c.reveal();
                    }
                } else {
                    c.error = Some(tr("结果已改变，请选择冲突后重试。").into());
                }
            }
            Close if !c.dirty() || confirmed => {
                self.dismiss_conflict(w, cx);
                return;
            }
            Close | Whole(_) if !confirmed => {
                if c.begin_prompt(action, cx) {
                    c.pending = Some(action);
                    c.allow_edit();
                } else {
                    c.error = Some(
                        if language::english_enabled() {
                            "Could not open confirmation. Try again."
                        } else {
                            "无法打开确认窗口，请重试。"
                        }
                        .into(),
                    );
                }
            }
            Save | Whole(_) => {
                let Some(snapshot) = c.snapshot.clone() else {
                    return;
                };
                let resolution = match action {
                    Whole(1) => Resolution::Ours,
                    Whole(2) => Resolution::Theirs,
                    Whole(0) => Resolution::Delete,
                    Save if !c.remaining && c.editable() => Resolution::Edit(c.draft.clone()),
                    _ => return,
                };
                self.git.writing = true;
                c.pending = None;
                c.error = None;
                if let Some(host) = &c.host {
                    host.editor.set_editable(false);
                }
                cx.spawn_in(w, async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { repo.resolve(&snapshot, resolution) })
                        .await;
                    crate::sheet::update_origin(&this, cx, |s, w, cx| {
                        s.git.writing = false;
                        match result {
                            Ok(()) => {
                                s.dismiss_conflict(w, cx);
                                s.git.notice = Some(tr("冲突已解决").into());
                                s.refresh_tree(cx);
                                s.refresh_git(cx);
                            }
                            Err(e) => {
                                s.conflict.error = Some(language::git_error(e));
                                s.conflict.allow_edit();
                            }
                        }
                        cx.notify()
                    });
                })
                .detach();
            }
            _ => {}
        }
        cx.notify();
    }
    pub(super) fn sheet_dividers(&mut self) -> &mut conflict_layout::Dividers {
        if self.modal == Some(Modal::FileHistory) {
            &mut self.file_git.dividers
        } else {
            &mut self.conflict.dividers
        }
    }
    pub(super) fn capture_sheet_drag(
        &self,
        overlay: Div,
        active: Option<Drag>,
        cx: &Context<Self>,
    ) -> Div {
        overlay
            .when_some(active, |d, axis| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .when(axis == Drag::Width, |d| d.cursor_col_resize())
                        .when(axis == Drag::Height, |d| d.cursor_row_resize())
                        .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                            if e.pressed_button == Some(MouseButton::Left) {
                                s.sheet_dividers().resize(e.position);
                            } else {
                                s.sheet_dividers().active = None;
                            }
                            cx.notify();
                        })),
                )
            })
            .capture_any_mouse_up(cx.listener(Self::end_sheet_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_sheet_drag))
    }
    // A native text pane can occlude the sheet hitbox between press and
    // release, even when the pointer is still inside the card.
    fn end_sheet_drag(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.button == MouseButton::Left && self.sheet_dividers().active.is_some() {
            self.sheet_dividers().resize(e.position);
            self.sheet_dividers().active = None;
            cx.stop_propagation();
            cx.notify();
        }
    }
}
