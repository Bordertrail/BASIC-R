//! Native sheets for commit amendment, returning stashes, and tag pushes.
//! The parent owns the operation. Native fields belong to the sheet that
//! displays them and are discarded as soon as that presentation is retired.
use super::*;
use ghostty_host::titles::{self, SheetAction};

#[derive(Default)]
pub(crate) struct Host {
    epoch: u64,
    current: Option<Presentation>,
}
struct Presentation {
    error: selectable::Label,
    owner: WindowHandle<Workbench>,
    handle: WindowHandle<ReviewWindow>,
    input: Option<Pane>,
    diff: Option<Pane>,
    tag_labels: Option<[Pane; 3]>,
}
struct ReviewWindow {
    parent: isize,
    owner: WeakEntity<Workbench>,
    focus: FocusHandle,
}

fn dimensions(kind: &Modal, screen: Option<Size<Pixels>>) -> (Size<Pixels>, Size<Pixels>) {
    let (minimum, ideal) = if matches!(kind, Modal::Ref(RefOp::Push(_))) {
        (size(px(465.), px(128.)), size(px(465.), px(300.)))
    } else if *kind == Modal::Returning {
        (size(px(680.), px(360.)), size(px(680.), px(470.)))
    } else {
        (size(px(500.), px(355.)), size(px(700.), px(490.)))
    };
    let initial = screen.map_or(ideal, |s| {
        size(
            (s.width - px(32.)).clamp(minimum.width, ideal.width),
            (s.height - px(80.)).clamp(minimum.height, ideal.height),
        )
    });
    (minimum, initial)
}

impl Render for ReviewWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base = fonts::apply(
            div()
                .size_full()
                .text_size(px(13.))
                .text_color(theme::foreground(INK))
                .bg(theme::surface(PANEL)),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.cancel(w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.cancel(w, cx)));
        let Some(owner) = self.owner.upgrade() else {
            return base;
        };
        let s = owner.read(cx);
        if !s.git.reviews.owns(w) {
            return base;
        }
        owner.update(cx, |s, cx| match s.modal {
            Some(Modal::Ref(RefOp::Push(i))) => {
                let card = s.tag_push_sheet(i, cx);
                base.flex().flex_col().child(super::fitting_form(card))
            }
            Some(Modal::Amend) => {
                let error = s.git.reviews.current.as_ref().unwrap().error.sheet_error(
                    s.git.amend.error.as_deref(),
                    s,
                    w,
                    cx,
                    8.,
                    58.,
                );
                base.child(s.amend_sheet(error, cx))
            }
            Some(Modal::Returning) => {
                let error = s.git.reviews.current.as_ref().unwrap().error.sheet_error(
                    s.git.returning.error.as_deref(),
                    s,
                    w,
                    cx,
                    16.,
                    84.,
                );
                base.child(s.returning_sheet(error, cx))
            }
            _ => base,
        })
    }
}
impl ReviewWindow {
    fn cancel(&self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |s, cx| {
            if !s.dismiss_git_options(w, cx) {
                s.route_review(Op::Escape, w, cx);
            }
        });
    }
}
impl Host {
    fn owns(&self, w: &Window) -> bool {
        self.current
            .as_ref()
            .is_some_and(|p| Some(p.handle) == w.window_handle().downcast::<ReviewWindow>())
    }
    pub(super) fn open(&self) -> bool {
        self.current.is_some()
    }
    pub(crate) fn input(&self) -> Option<&Pane> {
        self.current.as_ref()?.input.as_ref()
    }
    pub(crate) fn diff(&self) -> Option<&Pane> {
        self.current.as_ref()?.diff.as_ref()
    }
    #[cfg(debug_assertions)]
    pub(super) fn error_label(&self) -> Option<&selectable::Label> {
        self.current.as_ref().map(|p| &p.error)
    }
    pub(super) fn tag_labels(&self) -> Option<&[Pane; 3]> {
        self.current.as_ref()?.tag_labels.as_ref()
    }
    #[cfg(debug_assertions)]
    pub(super) fn refresh_fixture(&self, cx: &mut App) {
        if let Some(p) = &self.current {
            let _ = p
                .handle
                .update(cx, |_, w, cx| crate::request_fixture_frame(w, cx));
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn ready(&self, cx: &mut App) -> bool {
        self.current.as_ref().is_some_and(|p| {
            p.handle
                .update(cx, |h, w, _| {
                    titles::config_sheet(w, h.parent, SheetAction::Attached)
                })
                .unwrap_or(false)
        })
    }
    pub(crate) fn close(&mut self, cx: &mut App) {
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(p) = self.current.take() {
            let _ = p.handle.update(cx, |h, w, cx| {
                h.focus.focus(w, cx);
                crate::sheet::dismiss(h.parent, w, cx);
            });
        }
    }
}
impl Workbench {
    pub(crate) fn git_review_open(&self) -> bool {
        matches!(
            self.modal,
            Some(Modal::Amend | Modal::Returning | Modal::Ref(RefOp::Push(_)))
        )
    }
    #[cfg(debug_assertions)]
    pub(super) fn review_click(&self, id: &'static str, cx: &mut Context<Self>) {
        let handle = self.git.reviews.current.as_ref().unwrap().handle;
        handle
            .update(cx, |host, w, cx| {
                assert!(titles::config_sheet(w, host.parent, SheetAction::Attached));
                crate::fixture::control(id, w, cx);
            })
            .unwrap();
    }
    #[cfg(debug_assertions)]
    pub(super) fn review_key(&self, open: bool, key: &'static str, cx: &mut Context<Self>) {
        let (kind, width) = if self.modal == Some(Modal::Returning) {
            (Pick::Stash, 680.)
        } else {
            (Pick::Tag(0), 465.)
        };
        let handle = self.git.reviews.current.as_ref().unwrap().handle;
        cx.defer(move |cx| {
            handle
                .update(cx, |host, w, cx| {
                    assert!(titles::config_sheet(w, host.parent, SheetAction::Attached));
                    assert!((w.viewport_size().width - px(width)).abs() <= px(1.));
                    if open {
                        host.owner
                            .update(cx, |s, cx| s.show_options(kind, w, cx))
                            .unwrap();
                    }
                    if !open && key == "escape" {
                        w.defer(cx, move |w, cx| {
                            w.refresh();
                            w.draw(cx).clear(cx);
                            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                        });
                    } else {
                        host.owner
                            .update(cx, |s, _| s.queue_option_key(key))
                            .unwrap();
                    }
                })
                .unwrap();
        });
    }
    #[cfg(debug_assertions)]
    pub(crate) fn capture_git_review(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(p) = &self.git.reviews.current {
            let _ = p.handle.update(cx, |_, w, cx| {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            });
        }
    }
    pub(crate) fn route_review(&self, op: Op, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(handle) = w.window_handle().downcast::<ReviewWindow>() else {
            return false;
        };
        let Some(p) = self
            .git
            .reviews
            .current
            .as_ref()
            .filter(|p| p.handle == handle)
        else {
            return true;
        };
        let host = p.owner;
        cx.defer(move |cx| {
            let _ = host.update(cx, |s, w, cx| {
                if s.git
                    .reviews
                    .current
                    .as_ref()
                    .is_some_and(|p| p.handle == handle)
                {
                    s.act(op, w, cx);
                }
            });
        });
        true
    }
    pub(crate) fn poll_git_review(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.git.reviews.current else {
            return;
        };
        let outside = titles::sheet_outside(w, false) == 1;
        if self.git.writing {
            return;
        }
        let closed = p
            .handle
            .update(cx, |h, sheet, _| {
                titles::config_sheet(sheet, h.parent, SheetAction::Finished)
            })
            .unwrap_or(true);
        if outside || closed {
            self.act(Op::Escape, w, cx);
        } else if self.modal == Some(Modal::Amend) {
            self.poll_amend(w, cx)
        }
    }
    fn review_unavailable(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.notice = if language::english_enabled() {
            "Could not open the Git review."
        } else {
            "无法打开 Git 审查窗口。"
        }
        .into();
        self.act(Op::Escape, w, cx);
    }
    pub(super) fn present_review(&mut self, kind: Modal, w: &mut Window, cx: &mut Context<Self>) {
        self.open_modal(
            match kind {
                Modal::Returning => Modal::Returning,
                Modal::Amend => Modal::Amend,
                Modal::Ref(RefOp::Push(i)) => Modal::Ref(RefOp::Push(i)),
                _ => unreachable!(),
            },
            w,
            cx,
        );
        let Some(parent) = titles::parent(w) else {
            return self.review_unavailable(w, cx);
        };
        let host = w.window_handle().downcast::<Workbench>().unwrap();
        let owner = cx.entity();
        let epoch = self.git.reviews.epoch;
        let (minimum, initial) = dimensions(&kind, w.display(cx).map(|d| d.visible_bounds().size));
        let bounds = crate::sheet::centered(initial, cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(minimum),
                titlebar: None,
                show: false,
                focus: false,
                is_minimizable: false,
                is_resizable: kind == Modal::Amend,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    crate::sheet::bind_to_parent(host.into(), parent, w, cx);
                    cx.observe(&owner, |_, _, cx| cx.notify()).detach();
                    ReviewWindow {
                        parent,
                        owner: owner.downgrade(),
                        focus,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            if let Ok(handle) = pending.await {
                // AppKit can still be finishing the branch-switch sheet.
                for _ in 0..90 {
                    let result = host
                        .update(cx, |s, w, cx| {
                            if s.git.reviews.epoch != epoch || s.modal.as_ref() != Some(&kind) {
                                return None;
                            }
                            let presentation = handle
                                .update(cx, |_, sheet, cx| {
                                    if !titles::config_sheet(sheet, parent, SheetAction::Begin) {
                                        return None;
                                    }
                                    let input = (kind == Modal::Amend).then(|| {
                                        let input = s.engine.pane(Kind::Query, sheet, cx);
                                        input.message_field(2, 6);
                                        input.view.reserve_action::<CloseWindow>();
                                        input
                                    });
                                    let tag = matches!(kind, Modal::Ref(RefOp::Push(_)));
                                    let tag_labels = tag.then(|| {
                                        std::array::from_fn(|_| {
                                            let label = s.engine.pane(Kind::Query, sheet, cx);
                                            label.view.reserve_action::<Escape>();
                                            label.view.reserve_action::<CloseWindow>();
                                            label
                                        })
                                    });
                                    let diff = (!tag).then(|| {
                                        let diff = s.engine.pane(Kind::Source, sheet, cx);
                                        diff.inherit_editor_face(&s.source);
                                        diff.diff_style();
                                        diff.set_editable(false);
                                        diff.view.reserve_action::<Escape>();
                                        diff.view.reserve_action::<CloseWindow>();
                                        diff
                                    });
                                    Some(Presentation {
                                        error: Default::default(),
                                        owner: host,
                                        handle,
                                        input,
                                        diff,
                                        tag_labels,
                                    })
                                })
                                .ok()
                                .flatten();
                            let Some(presentation) = presentation else {
                                return Some(false);
                            };
                            s.git.reviews.current = Some(presentation);
                            if kind == Modal::Amend {
                                s.open_amend(w, cx);
                            } else if kind == Modal::Returning {
                                s.preview_returning(0, false, cx);
                            }
                            cx.notify();
                            Some(true)
                        })
                        .ok()
                        .flatten();
                    match result {
                        Some(true) => return,
                        None => break,
                        Some(false) => {}
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                }
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            }
            let _ = host.update(cx, |s, w, cx| {
                if s.git.reviews.epoch == epoch && s.modal.as_ref() == Some(&kind) {
                    s.review_unavailable(w, cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn sheet_limits() {
        // The tag form can use an intermediate height on a short display.
        let tag = Modal::Ref(RefOp::Push(0));
        assert_eq!(
            dimensions(&tag, Some(size(px(400.), px(240.)))).1,
            size(px(465.), px(160.)),
        );
        for (kind, min, ideal) in [
            (
                Modal::Ref(RefOp::Push(0)),
                size(px(465.), px(128.)),
                size(px(465.), px(300.)),
            ),
            (
                Modal::Returning,
                size(px(680.), px(360.)),
                size(px(680.), px(470.)),
            ),
            (
                Modal::Amend,
                size(px(500.), px(355.)),
                size(px(700.), px(490.)),
            ),
        ] {
            assert_eq!(dimensions(&kind, None), (min, ideal));
            assert_eq!(
                dimensions(&kind, Some(size(px(400.), px(190.)))),
                (min, min)
            );
            assert_eq!(
                dimensions(&kind, Some(size(px(1700.), px(900.)))),
                (min, ideal)
            );
        }
    }
}
