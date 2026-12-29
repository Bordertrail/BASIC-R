//! Lay out the terminal views, their hit targets and drag preview from the
//! same point-aligned split tree, using the current frame (including during
//! live window resize). Services have a full gap and rounded pane corners.
use super::*;
use workbench_core::split::Spacing;

impl Workbench {
    pub(super) fn placed_splits(&self, d: &Deck, cx: &Context<Self>) -> Div {
        let service = self.tools.visible;
        let spacing = if service {
            Spacing::Workspace
        } else {
            Spacing::Terminal
        };
        let colors = ghostty_host::status::split_colors();
        let separator = if service {
            theme::surface(BG)
        } else {
            rgb(colors.divider)
        };
        let tree = d.tree.clone();
        let layout = tree.layout();
        let mut panes = Vec::with_capacity(layout.panes.len());
        for (id, _) in layout.panes {
            let shade = (id != d.active && colors.opacity > 0.)
                .then(|| rgb(colors.fill).opacity(colors.opacity));
            let leaf = div().flex().flex_col().overflow_hidden().child(
                self.split_leaf(d, id, shade, cx)
                    .id(("terminal-pane", id))
                    .role(Role::Group)
                    .aria_label("Terminal pane"),
            );
            panes.push(if service {
                chrome::pane_corners(leaf)
            } else {
                leaf
            });
        }
        let mut grips = Vec::with_capacity(layout.dividers.len());
        for divider in layout.dividers {
            let id = divider.id;
            let horizontal = divider.horizontal;
            let grip = chrome::resize_grip(
                ("divider", id),
                if horizontal {
                    Drag::Width
                } else {
                    Drag::Height
                },
                divider.ratio,
                spacing.line(),
                cx,
                move |s, increase, _, _| {
                    if let Some(d) = s.deck_mut() {
                        let current = d.tree.layout().dividers.into_iter().find(|v| v.id == id);
                        if let Some(current) = current {
                            d.exchange = None;
                            d.tree
                                .set_ratio(id, chrome::adjusted(current.ratio, increase));
                        }
                    }
                },
            )
            .child(
                div()
                    .absolute()
                    .bg(separator)
                    .when(horizontal, |line| {
                        line.left(px(3.)).top_0().h_full().w(px(spacing.line()))
                    })
                    .when(!horizontal, |line| {
                        line.top(px(3.)).left_0().w_full().h(px(spacing.line()))
                    }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    if let Some(d) = s.deck_mut() {
                        if e.click_count == 2 {
                            d.drag = None;
                            d.exchange = None;
                            d.tree.equalize();
                        } else {
                            d.drag = d
                                .geometry
                                .borrow()
                                .dividers
                                .iter()
                                .copied()
                                .find(|v| v.id == id);
                        }
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
            grips.push(grip);
        }

        let frame = d.frame.clone();
        let geometry = d.geometry.clone();
        let body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(separator)
            .child(
                canvas(
                    move |bounds, w, cx| {
                        frame.set(bounds);
                        let layout = tree.measured(
                            bounds.size.width.into(),
                            bounds.size.height.into(),
                            spacing,
                        );
                        let mut root = div().relative().w(bounds.size.width).h(bounds.size.height);
                        for (leaf, (_, area)) in panes.into_iter().zip(&layout.panes) {
                            root = root.child(
                                leaf.absolute()
                                    .left(px(area.x))
                                    .top(px(area.y))
                                    .w(px(area.w))
                                    .h(px(area.h)),
                            );
                        }
                        for (grip, divider) in grips.into_iter().zip(&layout.dividers) {
                            let b = divider.bounds;
                            let start = px(divider.center(spacing) - spacing.line() * 0.5 - 3.);
                            root = root.child(if divider.horizontal {
                                grip.left(start).top(px(b.y)).h(px(b.h))
                            } else {
                                grip.top(start).left(px(b.x)).w(px(b.w))
                            });
                        }
                        geometry.replace(layout);
                        let mut view = root.into_any_element();
                        view.prepaint_as_root(
                            bounds.origin,
                            bounds.size.map(AvailableSpace::Definite),
                            w,
                            cx,
                        );
                        view
                    },
                    |_, mut view, w, cx| view.paint(w, cx),
                )
                .absolute()
                .inset_0(),
            );
        d.preview(body)
    }
}
