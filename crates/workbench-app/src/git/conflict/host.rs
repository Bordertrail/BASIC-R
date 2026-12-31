// Native text views are bound to the GPUI window they were created in.
// Allocate all four in the sheet, isolated from the parent's Git preview.
use super::*;
use ghostty_host::titles::{self, ClosePrompt, SheetAction};

pub(super) struct Presentation {
    pub(super) error: selectable::Label,
    owner: WindowHandle<Workbench>,
    handle: WindowHandle<ConflictHost>,
    pub(super) editor: Pane,
    pub(super) sources: [Pane; 3],
}
struct ConflictHost {
    parent: isize,
    owner: WeakEntity<Workbench>,
    focus: FocusHandle,
}
impl Render for ConflictHost {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base = fonts::apply(
            div()
                .relative()
                .size_full()
                .text_size(px(13.))
                .text_color(theme::foreground(INK))
                .bg(theme::surface(PANEL)),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, w, cx| {
            if !s.hide_find(w, cx) {
                s.cancel(w, cx);
            }
        }))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.cancel(w, cx)));
        let Some(owner) = self.owner.upgrade() else {
            return base;
        };
        let parent = owner.read(cx);
        let Some(form) = Self::form(parent, w) else {
            return base;
        };
        let base = base
            .when(Self::can_find(parent, form, w, cx), |base| {
                base.on_action(cx.listener(|s, _: &Find, w, cx| s.find(SourceFind::Show, w, cx)))
                    .on_action(
                        cx.listener(|s, _: &NextMatch, w, cx| s.find(SourceFind::Next, w, cx)),
                    )
                    .on_action(cx.listener(|s, _: &PreviousMatch, w, cx| {
                        s.find(SourceFind::Previous, w, cx)
                    }))
            })
            .when(form.editor.find_source(SourceFind::Visible), |base| {
                base.on_action(cx.listener(|s, _: &menu::HideFind, w, cx| {
                    s.hide_find(w, cx);
                }))
            });
        owner.update(cx, |s, cx| {
            let error = s.conflict.host.as_ref().unwrap().error.sheet_error(
                s.conflict.error.as_deref(),
                s,
                w,
                cx,
                8.,
                64.,
            );
            base.child(s.conflict_sheet(w, error, cx))
        })
    }
}
impl ConflictHost {
    fn form<'a>(parent: &'a Workbench, w: &Window) -> Option<&'a Presentation> {
        let form = parent.conflict.host.as_ref()?;
        (Some(form.handle) == w.window_handle().downcast::<Self>()).then_some(form)
    }
    fn can_find(parent: &Workbench, form: &Presentation, w: &Window, cx: &App) -> bool {
        let sheet = &parent.conflict;
        !sheet.loading
            && !parent.git.writing
            && sheet.pending.is_none()
            && sheet.editable()
            && !sheet.menu
            && form.editor.view.focus_handle(cx).is_focused(w)
    }
    // The merge result owns its own NSTextFinder. Never route a sheet action
    // through the parent workbench's document or terminal search state.
    fn find(&self, command: SourceFind, w: &Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let parent = owner.read(cx);
        if let Some(form) = Self::form(parent, w)
            && Self::can_find(parent, form, w, cx)
            && form.editor.find_source(command)
        {
            cx.notify();
        }
    }
    fn hide_find(&self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let Some(form) = Self::form(owner.read(cx), w) else {
            return false;
        };
        if !form.editor.find_source(SourceFind::Visible) {
            return false;
        }
        if form.editor.find_source(SourceFind::Hide) {
            form.editor.view.focus_handle(cx).focus(w, cx);
            cx.notify();
        }
        true
    }
    fn cancel(&self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |s, cx| s.act(Op::Escape, w, cx));
    }
}
impl ConflictSheet {
    pub(in crate::git) fn whole_parent(&self, generation: u64) -> Option<AnyWindowHandle> {
        if self.generation != generation
            || self.loading
            || self.pending.is_some()
            || self.snapshot.is_none()
        {
            return None;
        }
        Some(self.host.as_ref()?.handle.into())
    }
    #[cfg(debug_assertions)]
    pub(crate) fn split_rendered(&self, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |h, w, cx| {
                    titles::config_sheet(w, h.parent, SheetAction::Attached)
                        && self.dividers.rendered(w, cx)
                })
                .unwrap_or(false)
        })
    }
    #[cfg(debug_assertions)]
    pub(super) fn click_whole_menu(&self, cx: &mut App) -> bool {
        self.fixture_form(cx, |_, w, cx| {
            crate::fixture::control("whole", w, cx);
            true
        })
    }
    #[cfg(debug_assertions)]
    pub(super) fn fixture_form(
        &self,
        cx: &mut App,
        f: impl FnOnce(&Presentation, &mut Window, &mut App) -> bool,
    ) -> bool {
        self.host.as_ref().is_some_and(|form| {
            form.handle
                .update(cx, |h, w, cx| {
                    titles::config_sheet(w, h.parent, SheetAction::Attached) && f(form, w, cx)
                })
                .unwrap_or(false)
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn probe_dividers(&self, step: u32, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |h, w, cx| {
                    titles::config_sheet(w, h.parent, SheetAction::Attached)
                        && self.dividers.probe(step, w, cx)
                })
                .unwrap_or(false)
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn editor_text(&self) -> Option<String> {
        self.host.as_ref()?.editor.text()
    }
    pub(super) fn begin_prompt(&self, op: ConflictOp, cx: &mut App) -> bool {
        let english = language::english_enabled();
        let submodule = self.snapshot.as_ref().is_some_and(|s| s.is_submodule());
        let [title, detail] = match (op, english) {
            (ConflictOp::Close, false) => ["放弃本次合并编辑？", "将保留磁盘上的文件内容。"],
            (ConflictOp::Close, true) => [
                "Discard your merge edits?",
                "The file on disk will stay as it is.",
            ],
            (ConflictOp::Whole(0), false) if submodule => {
                ["在父仓库暂存删除子模块？", "子模块目录和文件将保留。"]
            }
            (ConflictOp::Whole(0), true) if submodule => [
                "Stage the removal in the parent repository?",
                "The submodule directory and files will be kept.",
            ],
            (_, false) if submodule => [
                "在父仓库暂存所选版本？",
                "子模块的当前提交和文件将保持不变。",
            ],
            (_, true) if submodule => [
                "Stage the selected version in the parent repository?",
                "The submodule checkout and files will stay unchanged.",
            ],
            (_, false) => ["替换整个合并结果？", "将用所选版本解决冲突，并暂存结果。"],
            (_, true) => [
                "Replace the entire merge result?",
                "This resolves the file using the selected version and stages the result.",
            ],
        };
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |_, w, _| {
                    titles::begin_destructive_prompt(w, [title, detail, tr("取消"), tr("继续")])
                })
                .unwrap_or(false)
        })
    }
    pub(super) fn prompt_response(&self, cx: &mut App) -> Option<bool> {
        self.host
            .as_ref()?
            .handle
            .update(cx, |_, w, _| titles::close_prompt(w, ClosePrompt::Poll))
            .ok()
            .flatten()
    }
    pub(super) fn clear_prompt(&mut self, cx: &mut App) {
        #[cfg(debug_assertions)]
        {
            self.responding = false;
        }
        if let Some(f) = &self.host {
            let _ = f
                .handle
                .update(cx, |_, w, _| titles::close_prompt(w, ClosePrompt::Clear));
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn answer_prompt(&mut self, confirm: bool, cx: &mut App) {
        let f = self.host.as_ref().unwrap();
        self.responding = true;
        f.handle
            .update(cx, |_, w, _| {
                titles::close_prompt(
                    w,
                    if confirm {
                        ClosePrompt::TestClose
                    } else {
                        ClosePrompt::TestCancel
                    },
                )
            })
            .unwrap();
    }
    pub(super) fn close_host(&mut self, cx: &mut App) {
        self.clear_prompt(cx);
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(form) = self.host.take() {
            let _ = form.handle.update(cx, |h, w, cx| {
                h.focus.focus(w, cx);
                crate::sheet::dismiss(h.parent, w, cx);
            });
        }
    }
}
impl Workbench {
    #[cfg(debug_assertions)]
    pub(crate) fn capture_conflict(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(f) = &self.conflict.host {
            let _ = f.handle.update(cx, |_, w, cx| {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            });
        }
    }
    pub(crate) fn route_conflict(&self, op: Op, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(child) = w.window_handle().downcast::<ConflictHost>() else {
            return false;
        };
        let Some(form) = self.conflict.host.as_ref().filter(|f| f.handle == child) else {
            return true;
        };
        let host = form.owner;
        cx.defer(move |cx| {
            let _ = host.update(cx, |s, w, cx| {
                if s.conflict.host.as_ref().is_some_and(|f| f.handle == child) {
                    s.act(op, w, cx);
                }
            });
        });
        true
    }
    fn conflict_unavailable(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.git.error = Some(
            if language::english_enabled() {
                "Could not open the conflict editor."
            } else {
                "无法打开冲突编辑器。"
            }
            .into(),
        );
        self.dismiss_conflict(w, cx);
    }
    pub(crate) fn poll_conflict_host(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.conflict.host else {
            return;
        };
        let ended = form
            .handle
            .update(cx, |h, sheet, _| {
                titles::config_sheet(sheet, h.parent, SheetAction::Finished)
            })
            .unwrap_or(true);
        if ended {
            self.conflict_unavailable(w, cx);
            return;
        }
        self.poll_conflict(cx);
        let outside = titles::sheet_outside(w, false) == 1;
        if self.conflict.pending.is_some() {
            if let Some(accepted) = self.conflict.prompt_response(cx) {
                self.conflict_op(
                    if accepted {
                        ConflictOp::Confirm
                    } else {
                        ConflictOp::Close
                    },
                    w,
                    cx,
                );
            }
        } else if outside && !self.git.writing {
            self.conflict_op(ConflictOp::Close, w, cx);
        }
    }
    pub(super) fn open_conflict_host(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = titles::parent(w) else {
            return self.conflict_unavailable(w, cx);
        };
        let host = w.window_handle().downcast::<Workbench>().unwrap();
        self.conflict.epoch = self.conflict.epoch.wrapping_add(1);
        let epoch = self.conflict.epoch;
        self.conflict.loading = true;
        self.conflict.error = None;
        let owner = cx.entity();
        let dims = w.display(cx).map(|d| d.visible_bounds().size);
        let width = dims.map_or(px(1000.), |s| {
            (s.width - px(32.)).clamp(px(450.), px(1000.))
        });
        let height = dims.map_or(px(660.), |s| (s.height - px(80.)).clamp(px(430.), px(660.)));
        let bounds = crate::sheet::centered(size(width, height), cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(450.), px(430.))),
                titlebar: None,
                show: false,
                focus: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |sheet, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(sheet, cx);
                    crate::sheet::bind_to_parent(host.into(), parent, sheet, cx);
                    cx.observe(&owner, |_, _, cx| cx.notify()).detach();
                    ConflictHost {
                        parent,
                        owner: owner.downgrade(),
                        focus,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let child = pending.await.ok();
            if let Some(handle) = child {
                // Another modal can still be completing its endSheet animation.
                for _ in 0..90 {
                    let active = cx.update(|cx| {
                        host.update(cx, |s, w, cx| {
                            if s.conflict.epoch != epoch || s.modal != Some(Modal::Conflict) {
                                return None;
                            }
                            if s.git.loading {
                                return Some(false);
                            }
                            let form = handle
                                .update(cx, |_, sheet, cx| {
                                    if !titles::config_sheet(sheet, parent, SheetAction::Begin) {
                                        return None;
                                    }
                                    let mut field = || {
                                        let p = s.engine.pane(Kind::Source, sheet, cx);
                                        p.inherit_editor_face(&s.source);
                                        p.view.reserve_action::<Escape>();
                                        p.view.reserve_action::<CloseWindow>();
                                        p
                                    };
                                    let sources = std::array::from_fn(|_| {
                                        let pane = field();
                                        pane.diff_style();
                                        pane.set_editable(false);
                                        pane
                                    });
                                    let editor = field();
                                    editor.project_editor();
                                    editor.view.reserve_action::<Find>();
                                    editor.view.reserve_action::<NextMatch>();
                                    editor.view.reserve_action::<PreviousMatch>();
                                    editor.view.reserve_action::<menu::HideFind>();
                                    editor.set_editable(false);
                                    Some(Presentation {
                                        error: Default::default(),
                                        owner: host,
                                        handle,
                                        editor,
                                        sources,
                                    })
                                })
                                .ok()
                                .flatten();
                            let Some(form) = form else { return Some(false) };
                            s.conflict.host = Some(form);
                            s.conflict.loading = false;
                            s.conflict_op(ConflictOp::Reload, w, cx);
                            cx.notify();
                            Some(true)
                        })
                        .ok()
                        .flatten()
                    });
                    match active {
                        Some(true) => return,
                        None => break,
                        Some(false) => {}
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                }
                cx.update(|cx| {
                    let _ = handle.update(cx, |_, sheet, _| sheet.remove_window());
                });
            }
            cx.update(|cx| {
                let _ = host.update(cx, |s, w, cx| {
                    if s.conflict.epoch == epoch && s.modal == Some(Modal::Conflict) {
                        s.conflict_unavailable(w, cx);
                    }
                });
            });
        })
        .detach();
    }
}
