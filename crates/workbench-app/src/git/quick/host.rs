use super::*;

pub(super) struct Presentation {
    owner: WindowHandle<Workbench>,
    pub(super) handle: WindowHandle<QuickHost>,
    pub(super) field: Pane,
    pub(super) branch: Pane,
    pub(super) error: Pane,
    pub(super) focus: FocusHandle,
}
pub(super) struct QuickHost {
    owner: WeakEntity<Workbench>,
    focus: FocusHandle,
    height: Rc<Cell<Pixels>>,
    measured_query: Rc<Cell<Option<u64>>>,
}
impl Render for QuickHost {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = fonts::apply(
            div()
                .size_full()
                .flex()
                .flex_col()
                .rounded(px(10.))
                .overflow_hidden()
                .font_family(".SystemUIFont")
                .text_size(px(13.))
                .text_color(theme::foreground(INK))
                .bg(theme::surface(PANEL)),
            cx,
            0,
        )
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.cancel(w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.cancel(w, cx)));
        let Some(owner) = self.owner.upgrade() else {
            return panel;
        };
        if !owner.read(cx).quick.owns(w) {
            return panel;
        }
        let height = self.height.clone();
        let measured = self.measured_query.clone();
        owner.update(cx, |s, cx| {
            let query = (!s.quick.loading).then_some(s.quick.generation);
            panel.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .on_children_prepainted(move |frames, w, cx| {
                        let Some(frame) = frames.first() else { return };
                        let limit = w
                            .display(cx)
                            .map(|screen| screen.visible_bounds().size.height - px(76.))
                            .unwrap_or(px(620.));
                        height.set(frame.size.height.ceil().clamp(px(40.), limit.max(px(40.))));
                        measured.set(query);
                    })
                    .id("quick-content")
                    .overflow_y_scroll()
                    .child(s.quick_sheet(cx).track_focus(&self.focus)),
            )
        })
    }
}
impl QuickHost {
    fn cancel(&self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |s, cx| s.act(Op::Escape, w, cx));
    }
}
impl Quick {
    fn owns(&self, w: &Window) -> bool {
        self.host
            .as_ref()
            .is_some_and(|f| Some(f.handle) == w.window_handle().downcast::<QuickHost>())
    }
    pub(super) fn focus_list(&self, cx: &mut App) {
        if let Some(f) = &self.host {
            let _ = f.handle.update(cx, |h, w, cx| h.focus.focus(w, cx));
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn ready(&self, parent: &Window, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |h, w, cx| {
                    let ready = !self.loading
                        && h.measured_query.get() == Some(self.generation)
                        && (self.repo.is_none() || f.field.fixture_attached())
                        && (self.error().is_none() || f.error.fixture_attached())
                        && popover::attached(parent, w)
                        && (h.height.get() - w.viewport_size().height).abs() <= px(1.);
                    if !ready && !self.loading {
                        // Occluded windows may not get a display-link callback
                        // after the loading-only frame. Measure before input.
                        crate::request_fixture_frame(w, cx);
                    }
                    ready
                })
                .unwrap_or(false)
        })
    }
    pub(super) fn dismissed(&self, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            !f.handle
                .update(cx, |h, w, _| {
                    // A background read can finish while the first, loading-only frame
                    // is being presented. Request another frame until the panel has
                    // measured the current set of branches.
                    if !self.loading && h.measured_query.get() != Some(self.generation) {
                        w.refresh();
                    }
                    popover::update(w, self.anchor.get(), size(px(385.), h.height.get()))
                })
                .unwrap_or(false)
        })
    }
    pub(crate) fn close_host(&mut self, cx: &mut App) {
        self.switch_error = None;
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(f) = self.host.take() {
            cx.defer(move |cx| {
                let _ = f.handle.update(cx, |_, w, _| {
                    popover::dismiss(w);
                    w.remove_window();
                });
            });
        }
    }
}
impl Workbench {
    // A click queued by a child may outlive a refresh, dismissal, or a new
    // presentation. Recheck the ref as well as its OID before reviewing it.
    pub(super) fn activate_quick(
        &mut self,
        index: usize,
        branch: &Branch,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = self.quick.host.as_ref().filter(|_| self.quick.owns(w)) else {
            return;
        };
        if self.quick.loading
            || self.quick.current(branch)
            || self.quick.branch(index) != Some(branch)
        {
            return;
        }
        let handle = f.handle;
        let owner = f.owner;
        let branch = branch.clone();
        self.quick.select(index);
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if s.modal == Some(Modal::Quick)
                    && s.quick.host.as_ref().is_some_and(|f| f.handle == handle)
                    && s.quick.branch(index) == Some(&branch)
                    && !s.quick.dismissed(cx)
                {
                    s.quick_switch(index, w, cx);
                }
            });
        });
        cx.notify();
    }
    pub(crate) fn route_quick(&self, op: Op, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(child) = w.window_handle().downcast::<QuickHost>() else {
            return false;
        };
        let Some(f) = self.quick.host.as_ref().filter(|f| f.handle == child) else {
            return true;
        };
        let owner = f.owner;
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if s.modal == Some(Modal::Quick)
                    && s.quick.host.as_ref().is_some_and(|f| f.handle == child)
                {
                    s.act(op, w, cx);
                }
            });
        });
        true
    }
    pub(crate) fn open_quick_host(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.quick.close_host(cx);
        let epoch = self.quick.epoch;
        let owner = cx.entity();
        let host = w.window_handle().downcast::<Workbench>().unwrap();
        let height = if self.quick.repo.is_some() {
            px(421.)
        } else {
            px(48.)
        };
        let display_id = w.display(cx).map(|d| d.id());
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(385.), height),
                ))),
                display_id,
                kind: WindowKind::PopUp,
                titlebar: None,
                window_background: WindowBackgroundAppearance::Transparent,
                is_resizable: false,
                is_minimizable: false,
                is_movable: false,
                show: false,
                focus: false,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    w.on_window_should_close(cx, |_, _| false);
                    cx.observe(&owner, |_, _, cx| cx.notify()).detach();
                    QuickHost {
                        owner: owner.downgrade(),
                        focus,
                        height: Rc::new(Cell::new(height)),
                        measured_query: Default::default(),
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let result = pending.await;
            cx.update(|cx| {
                let shown = host
                    .update(cx, |s, w, cx| {
                        if s.modal != Some(Modal::Quick) || s.quick.epoch != epoch {
                            return false;
                        }
                        s.quick.host = result.as_ref().ok().and_then(|&handle| {
                            handle
                                .update(cx, |h, child, cx| {
                                    if !popover::present(w, child, s.quick.anchor.get(), false) {
                                        return None;
                                    }
                                    let field = s.engine.pane(Kind::Query, child, cx);
                                    field.set_query(tr("筛选分支"), Some(&s.quick.query));
                                    field.branch_filter();
                                    field.view.reserve_action::<CloseWindow>();
                                    let mut label = || {
                                        let view = s.engine.pane(Kind::Query, child, cx);
                                        view.view.reserve_action::<CloseWindow>();
                                        view.view.reserve_action::<Escape>();
                                        view
                                    };
                                    Some(Presentation {
                                        owner: host,
                                        handle,
                                        field,
                                        branch: label(),
                                        error: label(),
                                        focus: h.focus.clone(),
                                    })
                                })
                                .ok()
                                .flatten()
                        });
                        if s.quick.host.is_none() {
                            s.notice = tr("无法打开分支窗口。").into();
                            s.act(Op::Escape, w, cx);
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !shown && let Ok(handle) = result {
                    let _ = handle.update(cx, |_, w, _| w.remove_window());
                }
            });
        })
        .detach()
    }
}
