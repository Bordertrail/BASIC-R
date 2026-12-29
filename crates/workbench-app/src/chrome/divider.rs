//! Match SplitView.Divider. Its hit area extends three points into each
//! adjacent panel without changing their sizes or tinting the separator.
use super::*;

#[derive(Default, Clone, Copy)]
pub(crate) struct DragStart(Option<Point<Pixels>>);

impl DragStart {
    pub(crate) fn new(position: Point<Pixels>) -> Self {
        Self(Some(position))
    }

    // A click or an unsteady double-click must not nudge the divider.
    // Once the drag starts, dragging back to its origin is allowed.
    pub(crate) fn moved(&mut self, position: Point<Pixels>) -> bool {
        if let Some(from) = self.0 {
            let offset = position - from;
            if f32::from(offset.x).hypot(f32::from(offset.y)) < 10. {
                return false;
            }
            self.0 = None;
        }
        true
    }
}

pub(crate) fn adjusted(ratio: f32, increase: bool) -> f32 {
    if increase {
        (ratio + 0.025).min(0.9)
    } else {
        (ratio - 0.025).max(0.1)
    }
}

pub(crate) fn resize_grip(
    id: impl Into<ElementId>,
    axis: Drag,
    ratio: f32,
    gap: f32,
    cx: &Context<Workbench>,
    adjust: impl Fn(&mut Workbench, bool, &mut Window, &mut Context<Workbench>) + Copy + 'static,
) -> Stateful<Div> {
    let horizontal = axis == Drag::Width;
    let (label, hint) = if horizontal {
        (
            "Horizontal split divider",
            "Drag to resize the left and right panes",
        )
    } else {
        (
            "Vertical split divider",
            "Drag to resize the top and bottom panes",
        )
    };
    let mut grip = div()
        .id(id)
        .absolute()
        .occlude()
        .role(Role::Button)
        .aria_label(label)
        .aria_description(hint)
        .aria_value(format!("{}%", (ratio * 100.) as u32))
        .when(horizontal, |d| d.w(px(gap + 6.)).cursor_col_resize())
        .when(!horizontal, |d| d.h(px(gap + 6.)).cursor_row_resize());
    for (action, increase) in [
        (AccessibleAction::Increment, true),
        (AccessibleAction::Decrement, false),
    ] {
        let handle = cx.weak_entity();
        grip = grip.on_a11y_action(action, move |_, w, cx| {
            let _ = handle.update(cx, |s, cx| {
                adjust(s, increase, w, cx);
                cx.notify();
            });
        });
    }
    grip
}

impl Workbench {
    fn workspace_height(&self, w: &Window, cx: &App) -> f32 {
        f32::from(w.viewport_size().height)
            - self.header_height(cx)
            - 2. * GAP
            - if self.has_global_find() { 36. } else { 0. }
    }

    pub(crate) fn workspace_ratio(&self, axis: Drag, w: &Window, cx: &App) -> f32 {
        match axis {
            Drag::Width if self.git.visible => self.git.split.ratio(self.git.page),
            Drag::Width => self.layout.sidebar,
            Drag::Height => self.layout.top_for(self.workspace_height(w, cx)),
        }
    }

    pub(crate) fn adjust_workspace(&mut self, axis: Drag, increase: bool, w: &Window, cx: &App) {
        let ratio = adjusted(self.workspace_ratio(axis, w, cx), increase);
        match axis {
            Drag::Width if self.git.visible => {
                self.git.split.set_ratio(self.git.page, ratio);
                return;
            }
            Drag::Width => self.layout.sidebar = ratio,
            Drag::Height => {
                self.layout.top = ratio;
                self.layout.top = self.layout.top_for(self.workspace_height(w, cx));
            }
        }
        self.persist_layout();
    }

    pub(crate) fn divider(
        &self,
        axis: Drag,
        offset: f32,
        ratio: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let horizontal = axis == Drag::Width;
        let gap = if horizontal && self.git.visible {
            git::PANE_SPACING
        } else {
            GAP
        };
        resize_grip(
            if horizontal { "width" } else { "height" },
            axis,
            ratio,
            gap,
            cx,
            move |s, increase, w, cx| s.adjust_workspace(axis, increase, w, cx),
        )
        .when(horizontal, |d| d.left(px(offset - 3.)).top_0().h_full())
        .when(!horizontal, |d| d.top(px(offset - 3.)).left_0().w_full())
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                if e.click_count == 2 {
                    s.drag = None;
                    if s.git.visible && horizontal {
                        s.git.split.reset(s.git.page);
                    } else {
                        s.layout.equalize(axis);
                        s.persist_layout();
                    }
                } else {
                    s.drag = Some((axis, DragStart::new(e.position)));
                }
                cx.stop_propagation();
                cx.notify();
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{DragStart, adjusted, point, px};
    #[test]
    fn clicks_never_shift_the_gap_and_drag_can_return_to_its_start() {
        let p = point(px(15.), px(30.));
        let mut d = DragStart::new(p);
        assert!(!d.moved(p));
        assert!(!d.moved(p + point(px(7.), px(-7.))));
        assert!(d.moved(p + point(px(8.), px(6.))));
        assert!(d.moved(p));
    }
    #[test]
    fn accessible_adjustment_respects_the_directional_bounds() {
        assert!((adjusted(0.27, true) - 0.295).abs() < 0.00001);
        assert!((adjusted(0.6, false) - 0.575).abs() < 0.00001);
        assert_eq!(adjusted(0.89, true), 0.9);
        assert_eq!(adjusted(0.105, false), 0.1);
    }
}
