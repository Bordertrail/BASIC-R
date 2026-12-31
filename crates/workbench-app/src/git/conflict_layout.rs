use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(super) struct Dividers {
    history: bool,
    sources: Divider,
    result: Divider,
    pub active: Option<Drag>,
    start: chrome::DragStart,
}
#[derive(Default)]
struct Divider {
    frame: Rc<Cell<Bounds<Pixels>>>,
    ratio: Option<f32>,
}
impl Dividers {
    pub fn history() -> Self {
        Self {
            history: true,
            ..Default::default()
        }
    }

    fn axis(&self, axis: Drag) -> &Divider {
        match axis {
            Drag::Width => &self.sources,
            Drag::Height => &self.result,
        }
    }
    pub(super) fn ratio(&self, axis: Drag) -> f32 {
        self.axis(axis).ratio.unwrap_or(match axis {
            Drag::Width if self.history => 0.33,
            Drag::Width => 0.5,
            Drag::Height => 0.41,
        })
    }
    fn begin(&mut self, axis: Drag, double: bool) {
        self.active = (!double).then_some(axis);
        if double {
            match axis {
                Drag::Width => self.sources.ratio = None,
                Drag::Height => self.result.ratio = None,
            }
        }
    }
    fn adjust(&mut self, axis: Drag, increase: bool) {
        let mut ratio = chrome::adjusted(self.ratio(axis), increase);
        if self.history {
            ratio = ratio.clamp(0.23, 0.62);
        }
        match axis {
            Drag::Width => self.sources.ratio = Some(ratio),
            Drag::Height => self.result.ratio = Some(ratio),
        }
    }
    pub fn resize(&mut self, pos: Point<Pixels>) {
        if !self.start.moved(pos) {
            return;
        }
        let Some(axis) = self.active else {
            return;
        };
        let rect = self.axis(axis).frame.get();
        let offset = pos - rect.origin;
        let (at, total, d) = match axis {
            Drag::Width => (offset.x, rect.size.width, &mut self.sources),
            Drag::Height => (offset.y, rect.size.height, &mut self.result),
        };
        let total = f32::from(total);
        if total >= 20. {
            let ratio = f32::from(at).clamp(10., total - 10.) / total;
            d.ratio = Some(if self.history {
                ratio.clamp(0.23, 0.62)
            } else {
                ratio
            });
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn rendered(&self, w: &mut Window, cx: &mut App) -> bool {
        let ready = [Drag::Width, Drag::Height].into_iter().all(|axis| {
            if self.history && axis == Drag::Height {
                return true;
            }
            let rect = self.axis(axis).frame.get();
            rect.size.width >= px(40.) && rect.size.height >= px(40.)
        });
        if !ready {
            crate::request_fixture_frame(w, cx);
        }
        ready
    }
    #[cfg(debug_assertions)]
    pub fn probe(&self, step: u32, w: &Window, cx: &mut App) -> bool {
        if !cfg!(debug_assertions) {
            return false;
        }
        for (axis, new) in [(Drag::Width, 0.60f32), (Drag::Height, 0.35f32)] {
            if self.history && axis == Drag::Height {
                continue;
            }
            let rect = self.axis(axis).frame.get();
            let ratio = self.ratio(axis);
            let original = if self.history {
                0.33
            } else if axis == Drag::Width {
                0.5
            } else {
                0.41
            };
            let expected = if step == 328 { new } else { original };
            eprintln!(
                "Conflict divider {axis:?} {step} size={:?} ratio={ratio}",
                rect.size
            );
            if rect.size.width < px(40.)
                || rect.size.height < px(40.)
                || (ratio - expected).abs() > 0.01
            {
                return false;
            }
            if step == 329 {
                continue;
            }
            let at = |r| {
                if axis == Drag::Width {
                    point(rect.origin.x + rect.size.width * r, rect.center().y)
                } else {
                    point(rect.center().x, rect.origin.y + rect.size.height * r)
                }
            };
            let start = at(ratio);
            let end = if step == 327 { at(new) } else { start };
            w.defer(cx, move |w, cx| {
                let click_count = if step == 327 { 1 } else { 2 };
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
        }
        true
    }
    pub fn split(&self, axis: Drag, first: Div, second: Div, cx: &Context<Workbench>) -> Div {
        let frame = self.axis(axis).frame.clone();
        let ratio = self.ratio(axis);
        let vertical = axis == Drag::Height;
        let history = self.history;
        let line = if history { PANE_SPACING } else { 1. };
        // Git detail pages reserve seven points. The conflict editor uses
        // SplitView's default one-point rule overlapping the leading pane.
        let before = line * 0.5;
        let after = if history { before } else { 0. };
        let panel = || div().absolute().flex().flex_col().overflow_hidden();
        let content = |view: Div| {
            if history {
                chrome::pane_corners(
                    view.min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .bg(theme::surface(PANEL)),
                )
            } else {
                view
            }
        };
        let first_panel = panel().top_0().left_0().map(|d| {
            if vertical {
                d.w_full().h(relative(ratio)).pb(px(before))
            } else {
                d.h_full().w(relative(ratio)).pr(px(before))
            }
        });
        let second_panel = panel().bottom_0().right_0().map(|d| {
            if vertical {
                d.w_full().h(relative(1. - ratio)).pt(px(after))
            } else {
                d.h_full().w(relative(1. - ratio)).pl(px(after))
            }
        });
        let start = -(line * 0.5 + 3.) - if history { 0. } else { 0.5 };
        let grip = chrome::resize_grip(
            if vertical {
                "editor-height"
            } else {
                "editor-width"
            },
            axis,
            ratio,
            line,
            cx,
            move |s, increase, _, _| s.sheet_dividers().adjust(axis, increase),
        )
        .flex()
        .items_center()
        .justify_center()
        .map(|d| {
            if vertical {
                d.left_0()
                    .top(relative(ratio))
                    .mt(px(start))
                    .w_full()
                    .when(!history, |d| {
                        d.child(div().h(px(1.)).w_full().bg(theme::rule()))
                    })
            } else {
                d.top_0()
                    .left(relative(ratio))
                    .ml(px(start))
                    .h_full()
                    .when(!history, |d| {
                        d.child(div().w(px(1.)).h_full().bg(theme::rule()))
                    })
            }
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                let dividers = s.sheet_dividers();
                dividers.begin(axis, e.click_count == 2);
                dividers.start = chrome::DragStart::new(e.position);
                cx.stop_propagation();
                cx.notify();
            }),
        );
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(div().absolute().inset_0())
            .on_children_prepainted(move |frames, _, _| {
                if let Some(f) = frames.first() {
                    frame.set(*f)
                }
            })
            .when(history, |d| d.bg(theme::surface(BG)))
            .child(first_panel.child(content(first)))
            .child(second_panel.child(content(second)))
            .child(grip)
    }
}
#[::core::prelude::v1::test]
fn ratios_clamp_and_reset_independently() {
    let mut d = Dividers::default();
    let rect = Bounds::new(point(px(20.), px(50.)), size(px(400.), px(200.)));
    d.sources.frame.set(rect);
    d.result.frame.set(rect);
    d.begin(Drag::Height, false);
    d.resize(point(px(120.), px(180.)));
    d.begin(Drag::Width, false);
    d.resize(point(px(-5.), px(180.)));
    assert_eq!(d.ratio(Drag::Height), 0.65);
    assert_eq!(d.ratio(Drag::Width), 0.025);
    d.begin(Drag::Width, true);
    assert_eq!(d.ratio(Drag::Width), 0.5);
    assert_eq!(d.ratio(Drag::Height), 0.65);
    d.begin(Drag::Height, true);
    assert_eq!(d.ratio(Drag::Height), 0.41);
    assert!(d.active.is_none());
}
