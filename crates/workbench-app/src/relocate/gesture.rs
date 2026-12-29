use super::*;
#[cfg(debug_assertions)]
mod probe;
use std::time::Instant;

type Frame = Bounds<Pixels>;
type Cursor = Point<Pixels>;

/// This gesture belongs to the viewport. The source row can be recycled
/// before the user reaches a folder further down a long list.
pub(crate) struct TreeDrag {
    file: DragFile,
    start: Cursor,
    at: Cursor,
    started: Option<Instant>,
}
impl TreeDrag {
    fn move_to(&mut self, at: Cursor) {
        self.at = at;
        let delta = at - self.start;
        if self.started.is_none() && f32::from(delta.x).hypot(f32::from(delta.y)) >= 5. {
            self.started = Some(Instant::now());
        }
    }
}
fn preview_frame(tree: Frame, at: Cursor) -> Frame {
    let width = (tree.size.width - px(12.)).clamp(px(1.), px(220.));
    let x = (at.x + px(12.))
        .min(tree.right() - width - px(5.))
        .max(tree.left() + px(5.));
    let center = if at.y - tree.top() < px(48.) {
        at.y + px(28.)
    } else {
        at.y - px(28.)
    };
    let top = center
        .min(tree.bottom() - px(16.))
        .max(tree.top() + px(16.))
        - px(14.);
    Bounds::new(point(x, top), size(width, px(28.)))
}
impl Workbench {
    pub(crate) fn start_tree_drag(
        &mut self,
        file: DragFile,
        start: Cursor,
        cx: &mut Context<Self>,
    ) {
        let view = self.files.scroll.0.borrow().base_handle.bounds();
        if file.root != self.session.root || !self.tree_available() || !view.contains(&start) {
            return;
        }
        self.files.drag = Some(TreeDrag {
            file,
            start,
            at: start,
            started: None,
        });
        cx.notify();
    }
    fn tree_hit(&self, at: Cursor, cx: &App) -> Option<(&workbench_services::files::Row, Frame)> {
        let scroll = self.files.scroll.0.borrow();
        let view = scroll.base_handle.bounds();
        if !view.contains(&at) || at.x < view.left() + px(8.) || at.x >= view.right() - px(8.) {
            return None;
        }
        let top = view.top() + px(8.) + scroll.base_handle.offset().y;
        if at.y < top {
            return None;
        }
        let height = fonts::row_height(cx);
        let index = (f32::from(at.y - top) / height).floor() as usize;
        let row = self.browser.rows.get(*self.browser.visible.get(index)?)?;
        let bounds = Bounds::new(
            point(view.left() + px(8.), top + px(index as f32 * height)),
            size(view.size.width - px(16.), px(height)),
        );
        Some((row, bounds.intersect(&view)))
    }
    fn destination(&self, drag: &TreeDrag, cx: &App) -> Option<(PathBuf, Frame)> {
        let bar = self.files.tree_bar.get();
        let (target, frame) = if bar.contains(&drag.at) {
            (PathBuf::new(), bar)
        } else {
            let (row, frame) = self.tree_hit(drag.at, cx)?;
            if !row.folder {
                return None;
            }
            (row.path.clone(), frame)
        };
        (drag.file.path.parent() != Some(target.as_path())).then_some((target, frame))
    }
    pub(crate) fn finish_tree_drag(
        &mut self,
        event: &MouseUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut drag) = self.files.drag.take() else {
            return false;
        };
        drag.move_to(event.position);
        if self.tree_available() && w.is_window_active() {
            if drag.started.is_some() {
                if let Some((target, _)) = self.destination(&drag, cx) {
                    self.plan_drop(&drag.file, target, w, cx);
                }
            } else if let Some((row, _)) = self.tree_hit(event.position, cx)
                && !row.folder
                && row.path == drag.file.path
            {
                let row = row.clone();
                self.tree_focus.focus(w, cx);
                let m = event.modifiers;
                if self.files.selection.click(
                    &self.browser.rows,
                    &self.browser.visible,
                    &row.path,
                    m.platform,
                    m.shift,
                ) {
                    self.select_row(&row, w, cx);
                }
            }
        }
        cx.notify();
        true
    }
    fn move_tree_drag(&mut self, event: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.files.drag.as_mut() else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) || !w.is_window_active() {
            self.files.drag = None;
            cx.notify();
            return;
        }
        drag.move_to(event.position);
        if drag.started.is_none() {
            return;
        }
        cx.notify();
        if self.files.scrolling
            || velocity(
                event.position,
                self.files.scroll.0.borrow().base_handle.bounds(),
            ) == 0.
        {
            return;
        }
        self.files.scrolling = true;
        cx.spawn_in(w, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs_f64(1. / 30.))
                    .await;
                if !this
                    .update_in(cx, |s, w, cx| {
                        s.files.scrolling = false;
                        let Some(drag) = s.files.drag.as_ref().filter(|d| d.started.is_some())
                        else {
                            return false;
                        };
                        if !w.is_window_active() || !s.tree_available() {
                            return false;
                        }
                        let scroll = s.files.scroll.0.borrow().base_handle.clone();
                        let mut p = scroll.offset();
                        let y = (p.y - px(velocity(drag.at, scroll.bounds()) / 30.))
                            .clamp(-scroll.max_offset().y, px(0.));
                        if (p.y - y).abs() <= px(0.1) {
                            return false;
                        }
                        p.y = y;
                        scroll.set_offset(p);
                        s.files.scrolling = true;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub(crate) fn drag_tree(&self, layout: Div, w: &Window, cx: &Context<Self>) -> Div {
        let Some(drag) = &self.files.drag else {
            return layout.on_mouse_move(cx.listener(Self::move_tree_drag));
        };
        let mut overlay = div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(Self::move_tree_drag));
        let Some(started) = drag.started else {
            return layout.child(overlay);
        };
        let bar = self.files.tree_bar.get();
        let view = self.files.scroll.0.borrow().base_handle.bounds();
        let tree = Bounds::from_corners(bar.origin, view.bottom_right());
        let color = rgb(chrome::selection());
        if let Some((_, rect)) = self.destination(drag, cx) {
            overlay = overlay.child(
                div()
                    .absolute()
                    .left(rect.left())
                    .top(rect.top())
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .rounded(px(5.))
                    .border_1()
                    .border_color(color)
                    .bg(color.opacity(0.16)),
            );
        }
        let p = if cx.reduce_motion() {
            1.
        } else {
            terminals::ease_out(started.elapsed().as_secs_f32() / 0.12)
        };
        if p < 1. {
            w.request_animation_frame();
        }
        let area = preview_frame(tree, drag.at);
        let rect = area.inset(px((1. - p) * 1.12));
        let extra = rect.size.width * ((1. - p) * 0.04);
        layout.child(
            overlay.child(
                div()
                    .absolute()
                    .left(rect.left() + extra)
                    .top(rect.top())
                    .w(rect.size.width - extra * 2.)
                    .min_h(rect.size.height)
                    .px(px(9.))
                    .opacity(p)
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(color.opacity(0.8))
                    .bg(theme::surface(0x242831))
                    .shadow(vec![BoxShadow {
                        color: rgba(0x0000003d).into(),
                        offset: point(px(0.), px(2.)),
                        blur_radius: px(4.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .text_color(theme::foreground(INK))
                    .map(|d| fonts::apply(d, cx, 2))
                    .child(chrome::icon("doc", chrome::muted(), 13))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .child(projects::name(&drag.file.path)),
                    ),
            ),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn tree_drag_threshold_and_preview_limits() {
        let tree = Bounds::new(point(px(50.), px(40.)), size(px(250.), px(300.)));
        let mut d = TreeDrag {
            file: DragFile {
                root: "/project".into(),
                path: "a".into(),
            },
            start: tree.center(),
            at: tree.center(),
            started: None,
        };
        d.move_to(d.start + point(px(3.), px(3.)));
        assert!(d.started.is_none());
        d.move_to(d.start + point(px(3.), px(4.)));
        assert!(d.started.is_some());
        let rect = preview_frame(tree, tree.origin);
        assert_eq!(rect.size.width, px(220.));
        assert_eq!(rect.origin, point(px(62.), px(54.)));
        let rect = preview_frame(tree, tree.bottom_right() + point(px(90.), px(80.)));
        assert_eq!(rect.right(), px(295.));
        assert_eq!(rect.bottom(), px(338.));
    }
}
