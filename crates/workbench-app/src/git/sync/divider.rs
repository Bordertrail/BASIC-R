use super::*;

// Positions are local to the review sheet, including after resizing it.
pub(super) struct Divider {
    pub(super) ratio: f32,
    dragging: bool,
    start: chrome::DragStart,
}
impl Default for Divider {
    fn default() -> Self {
        Self {
            ratio: 0.35,
            dragging: false,
            start: Default::default(),
        }
    }
}
impl Divider {
    pub(super) fn left(&self, width: f32) -> f32 {
        (width * self.ratio - PANE_SPACING / 2.).floor().max(0.)
    }
    fn drag_to(&mut self, p: Point<Pixels>, width: f32) {
        if self.start.moved(p) {
            self.resize(p.x.into(), width);
        }
    }
    fn resize(&mut self, x: f32, width: f32) {
        if self.dragging && width >= 640. {
            self.ratio = (x / width).clamp(0.23, 0.62);
        }
    }
    fn begin(&mut self, double_click: bool) {
        if double_click {
            *self = Self::default();
        } else {
            self.dragging = true;
        }
    }
    pub(super) fn split(&self, left: Div, right: Div, width: f32, cx: &Context<Workbench>) -> Div {
        let offset = self.left(width);
        let grip = chrome::resize_grip(
            "review-divider",
            Drag::Width,
            self.ratio,
            PANE_SPACING,
            cx,
            |s, increase, _, _| {
                let divider = &mut s.sync.divider;
                divider.ratio = chrome::adjusted(divider.ratio, increase).clamp(0.23, 0.62);
            },
        )
        .left(px(offset - 3.))
        .top_0()
        .h_full()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|s, e: &MouseDownEvent, _, cx| {
                s.sync.divider.begin(e.click_count == 2);
                s.sync.divider.start = chrome::DragStart::new(e.position);
                cx.stop_propagation();
                cx.notify();
            }),
        );
        div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(px(PANE_SPACING))
            .bg(theme::surface(BG))
            .child(chrome::pane_corners(
                left.w(px(offset)).flex_none().overflow_hidden(),
            ))
            .child(chrome::pane_corners(right.overflow_hidden()))
            .child(grip)
    }
    pub(super) fn capture(&self, overlay: Div, cx: &Context<Workbench>) -> Div {
        // Capture release even if the pointer crosses a native diff pane
        // before the next GPUI frame installs the drag overlay.
        let finish =
            |s: &mut Workbench, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Workbench>| {
                if e.button == MouseButton::Left && s.sync.divider.dragging {
                    s.sync
                        .divider
                        .drag_to(e.position, w.viewport_size().width.into());
                    s.sync.divider.dragging = false;
                    cx.stop_propagation();
                    cx.notify();
                }
            };
        overlay
            .when(self.dragging, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .cursor_col_resize()
                        .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, cx| {
                            if e.pressed_button == Some(MouseButton::Left) {
                                s.sync
                                    .divider
                                    .drag_to(e.position, w.viewport_size().width.into());
                            } else {
                                s.sync.divider.dragging = false;
                            }
                            cx.notify();
                        })),
                )
            })
            .capture_any_mouse_up(cx.listener(finish))
            .on_mouse_up_out(MouseButton::Left, cx.listener(finish))
    }
}

#[cfg(debug_assertions)]
impl Sync {
    pub(in crate::git) fn probe_review_divider(&self, step: u32, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |_, w, cx| self.check_divider(step, w, cx))
                .unwrap_or(false)
        })
    }
    fn check_divider(&self, step: u32, w: &Window, cx: &mut App) -> bool {
        let viewport = w.viewport_size();
        let width = f32::from(viewport.width);
        let ratio = self.divider.ratio;
        let expected = if step == 34 { 0.55 } else { 0.35 };
        if width < 640. || self.divider.dragging || (ratio - expected).abs() > 0.01 {
            eprintln!("Review divider step={step} width={width} ratio={ratio}");
            return false;
        }
        if step == 35 {
            return true;
        }
        let at = |r: f32| point(viewport.width * r, viewport.height * 0.5);
        let start = point(
            px(self.divider.left(width) + if step == 33 { -2. } else { PANE_SPACING + 2. }),
            at(ratio).y,
        );
        let end = at(0.55);
        let click_count = if step == 33 { 1 } else { 2 };
        w.defer(cx, move |w, cx| {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: start,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: start,
                    button: MouseButton::Left,
                    click_count,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: end,
                    button: MouseButton::Left,
                    click_count,
                    ..Default::default()
                }),
                cx,
            );
            w.refresh();
            w.draw(cx).clear(cx);
        });
        true
    }
}

#[::core::prelude::v1::test]
fn review_divider_tracks_resized_sheet_clamps_and_resets() {
    let mut d = Divider::default();
    assert_eq!(d.ratio, 0.35);
    d.begin(false);
    d.resize(740., 1400.);
    assert!((d.ratio - 740. / 1400.).abs() < 0.0001);
    d.resize(800., 800.);
    assert_eq!(d.ratio, 0.62);
    d.resize(16., 640.);
    assert_eq!(d.ratio, 0.23);
    d.resize(300., 639.);
    assert_eq!(d.ratio, 0.23);
    d.begin(true);
    d.resize(800., 800.);
    assert_eq!(d.ratio, 0.35);
    assert!(!d.dragging);
}
