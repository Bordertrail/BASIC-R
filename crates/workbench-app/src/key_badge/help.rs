use super::*;
use ghostty_host::titles::popover;
use std::{cell::Cell, rc::Rc};
const WIDTH: f32 = 400.;

pub(super) struct Help {
    focus: FocusHandle,
    pub(super) height: Rc<Cell<Pixels>>,
    pub(super) table: bool,
    pub(super) sequence: bool,
    close: bool,
}
impl Help {
    fn section(icon: &'static str, title: &'static str, text: &'static str) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(13.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(chrome::icon(icon, chrome::muted(), 13))
                    .child(tr(title)),
            )
            .child(
                div()
                    .text_color(theme::foreground(DIM))
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .child(tr(text)),
            )
    }
}
impl Render for Help {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut content = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(16.));
        if self.table {
            content = content.child(Self::section(
                "keyboard.badge.ellipsis",
                "键位表",
                "键位表是一组可用其他按键激活的按键绑定。在停用之前，按键会按该表处理。",
            ));
        }
        if self.table && self.sequence {
            content = content.child(div().h(px(1.)).bg(theme::rule()));
        }
        if self.sequence {
            content = content.child(Self::section(
                "character.cursor.ibeam",
                "按键序列",
                "按键序列是一组触发操作的按键。当前有一个序列等待后续按键。",
            ));
        }
        let height = self.height.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(".SystemUIFont")
            .rounded(px(10.))
            .overflow_hidden()
            .text_color(theme::foreground(INK))
            .bg(theme::surface(PANEL))
            .track_focus(&self.focus)
            .on_action(cx.listener(|s, _: &Escape, _, _| s.close = true))
            .on_action(cx.listener(|s, _: &CloseWindow, _, _| s.close = true))
            .on_children_prepainted(move |frames, _, _| {
                if let Some(frame) = frames.first() {
                    height.set(frame.size.height.ceil());
                }
            })
            .child(content)
    }
}
impl Badge {
    pub(super) fn close_help(&mut self, cx: &mut App) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = false;
        if let Some(child) = self.help.take() {
            cx.defer(move |cx| {
                let _ = child.update(cx, |_, w, _| {
                    popover::dismiss(w);
                    w.remove_window();
                });
            });
        }
    }

    pub(super) fn toggle_help(&mut self, w: &Window, cx: &mut Context<Self>) {
        if self.pending || self.help.is_some() {
            self.close_help(cx);
            return;
        }
        let Some(parent) = w.window_handle().downcast::<Workbench>() else {
            return;
        };
        let initial = size(px(WIDTH), px(96.));
        let generation = self.generation;
        self.pending = true;
        let table = !self.keys.tables.is_empty();
        let sequence = !self.keys.sequence.is_empty();
        let display_id = w.display(cx).map(|display| display.id());
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Point::default(),
                    initial,
                ))),
                display_id,
                kind: WindowKind::PopUp,
                window_background: WindowBackgroundAppearance::Transparent,
                titlebar: None,
                is_resizable: false,
                is_minimizable: false,
                is_movable: false,
                show: false,
                focus: false,
                ..Default::default()
            },
            move |child, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(child, cx);
                    child.on_window_should_close(cx, |_, _| false);
                    Help {
                        focus,
                        height: Rc::new(Cell::new(initial.height)),
                        table,
                        sequence,
                        close: false,
                    }
                })
            },
        );
        cx.spawn(async move |this, cx| {
            let result = pending.await;
            let visible = parent
                .update(cx, |s, w, cx| {
                    this.update(cx, |badge, cx| {
                        if generation != badge.generation {
                            return false;
                        }
                        badge.pending = false;
                        if let Ok(handle) = result.as_ref()
                            && s.modal.is_none()
                            && badge.keys.visible()
                            && handle
                                .update(cx, |_, child, _| {
                                    popover::present(w, child, badge.anchor.get(), !badge.top)
                                })
                                .unwrap_or(false)
                        {
                            badge.help = Some(*handle);
                            return true;
                        }
                        false
                    })
                    .unwrap_or(false)
                })
                .unwrap_or(false);
            if !visible && let Ok(handle) = result {
                let _ = handle.update(cx, |_, child, _| child.remove_window());
            }
        })
        .detach();
    }

    pub(super) fn poll_help(&mut self, cx: &mut Context<Self>) {
        let Some(child) = self.help else { return };
        let attached = child
            .update(cx, |view, w, cx| {
                if view.close {
                    return false;
                }
                let sections = (!self.keys.tables.is_empty(), !self.keys.sequence.is_empty());
                if (view.table, view.sequence) != sections {
                    (view.table, view.sequence) = sections;
                    cx.notify();
                }
                popover::update(w, self.anchor.get(), size(px(WIDTH), view.height.get()))
            })
            .unwrap_or(false);
        if !attached {
            self.close_help(cx);
        }
    }
}
