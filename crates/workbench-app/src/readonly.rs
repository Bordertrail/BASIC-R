//! The badge is part of the terminal. Its help window is attached to the
//! actual badge even when the terminal is a narrow or zoomed split.
use super::*;
use ghostty_host::{TerminalCommand, titles::popover};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(super) struct Popup {
    ticket: u64,
    child: Option<WindowHandle<Help>>,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    #[cfg(debug_assertions)]
    probe: Rc<Cell<Bounds<Pixels>>>,
}

struct Help {
    owner: WindowHandle<Workbench>,
    focus: FocusHandle,
    height: Rc<Cell<Pixels>>,
}
const WIDTH: f32 = 280.;

impl Help {
    fn finish(&self, disable: bool, w: &Window, cx: &mut Context<Self>) {
        let Some(here) = w.window_handle().downcast::<Help>() else {
            return;
        };
        let owner = self.owner;
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if s.readonly.child != Some(here) {
                    return;
                }
                let target = s.readonly_info.clone();
                let visible = here
                    .update(cx, |_, child, _| popover::attached(w, child))
                    .unwrap_or(false);
                s.dismiss_readonly(cx);
                if !disable || !visible || s.modal.is_some() {
                    return;
                }
                let Some(focus) = target else { return };
                // Resolve the original view again. A tab change or stale click
                // must never toggle a different terminal, or re-enable its lock.
                if let Some(p) = s
                    .inspector_panes()
                    .find(|p| p.view.focus_handle(cx) == focus && p.locked())
                {
                    p.terminal_command(TerminalCommand::ToggleReadOnly);
                    focus.focus(w, cx);
                }
                cx.notify();
            });
        });
    }
}
impl Render for Help {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = self.height.clone();
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .line_height(px(16.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(chrome::icon("eye.fill", 0xff9500, 13))
            .child(tr("只读模式"));
        let message =
            tr("终端处于只读模式。仍可查看、选择和滚动内容，正在运行的应用不会收到输入。");
        let description = div()
            .text_color(theme::foreground(DIM))
            .text_size(px(11.))
            .line_height(px(14.))
            .child(message);
        let button = div()
            .id("unlock")
            .cursor_pointer()
            .px(px(10.))
            .h(px(20.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .bg(rgb(0x007aff))
            .hover(|d| d.bg(rgb(0x147de5)))
            .text_color(rgb(0xffffff))
            .text_size(px(11.))
            .line_height(px(14.))
            .child(tr("停用"))
            .on_click(cx.listener(|s, _, w, cx| s.finish(true, w, cx)));
        let content = div()
            .w_full()
            .flex_none()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(title)
                    .child(description),
            )
            .child(div().flex().justify_end().child(button));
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
            .on_action(cx.listener(|s, _: &Escape, w, cx| s.finish(false, w, cx)))
            .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.finish(false, w, cx)))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                if !e.is_held
                    && e.keystroke.modifiers == Modifiers::default()
                    && e.keystroke.key == "enter"
                {
                    s.finish(true, w, cx);
                    cx.stop_propagation();
                }
            }))
            .on_children_prepainted(move |frames, _, _| {
                if let Some(frame) = frames.first() {
                    height.set(frame.size.height.ceil())
                }
            })
            .child(content)
    }
}
impl Workbench {
    pub(super) fn readonly_badge(&self, surface: Div, pane: &Pane, cx: &Context<Self>) -> Div {
        let focus = pane.view.focus_handle(cx);
        let shown = self.readonly_info.as_ref() == Some(&focus);
        let frame = if shown {
            self.readonly.anchor.clone()
        } else {
            Rc::default()
        };
        let hit = frame.clone();
        #[cfg(debug_assertions)]
        let probe = self.readonly.probe.clone();
        surface.child(
            div()
                .absolute()
                .right(px(8.))
                .top(px(8.))
                .on_children_prepainted(move |frames, _, _cx| {
                    if let Some(b) = frames.first() {
                        frame.set(*b);
                        #[cfg(debug_assertions)]
                        probe.set(*b);
                    }
                })
                .child(
                    div()
                        .id("readonly")
                        .occlude()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .border(px(1.5))
                        .border_color(rgb(0xff9500).opacity(0.6))
                        .bg(theme::surface(PANEL))
                        .child(chrome::icon("eye.fill", 0xcc9766, 12))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(15.))
                        .text_color(rgb(0xcc9766))
                        .child(tr("只读"))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            if shown {
                                s.dismiss_readonly(cx)
                            } else {
                                s.show_readonly(focus.clone(), hit.get(), w, cx)
                            }
                        })),
                ),
        )
    }
    pub(super) fn dismiss_readonly(&mut self, cx: &mut Context<Self>) {
        self.readonly_info = None;
        self.readonly.ticket = self.readonly.ticket.wrapping_add(1);
        if let Some(handle) = self.readonly.child.take() {
            let _ = handle.update(cx, |_, child, _| {
                popover::dismiss(child);
                child.remove_window();
            });
        }
        cx.notify();
    }
    pub(super) fn release_readonly(&mut self, cx: &mut App) {
        if let Some(handle) = self.readonly.child.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, child, _| {
                    popover::dismiss(child);
                    child.remove_window();
                });
            });
        }
    }
    fn show_readonly(
        &mut self,
        focus: FocusHandle,
        anchor: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some()
            || !self
                .inspector_panes()
                .any(|p| p.view.focus_handle(cx) == focus && p.locked())
        {
            return;
        }
        let Some(owner) = w.window_handle().downcast::<Workbench>() else {
            return;
        };
        self.dismiss_readonly(cx);
        self.readonly.anchor.set(anchor);
        self.readonly_info = Some(focus);
        let ticket = self.readonly.ticket;
        let display_id = w.display(cx).map(|d| d.id());
        let initial = size(px(WIDTH), px(140.));
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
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
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    w.on_window_should_close(cx, |_, _| false);
                    Help {
                        owner,
                        focus,
                        height: Rc::new(Cell::new(initial.height)),
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let result = pending.await;
            let visible = owner
                .update(cx, |s, w, cx| {
                    if s.readonly.ticket != ticket || s.readonly_info.is_none() {
                        return false;
                    }
                    if let Ok(handle) = &result
                        && s.modal.is_none()
                        && handle
                            .update(cx, |_, child, _| {
                                popover::present(w, child, s.readonly.anchor.get(), true)
                            })
                            .unwrap_or(false)
                    {
                        s.readonly.child = Some(*handle);
                        cx.notify();
                        return true;
                    }
                    s.dismiss_readonly(cx);
                    false
                })
                .unwrap_or(false);
            if !visible && let Ok(handle) = result {
                let _ = handle.update(cx, |_, child, _| child.remove_window());
            }
        })
        .detach();
    }
    pub(super) fn poll_readonly(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.readonly.child else {
            return;
        };
        let live = self.readonly_info.as_ref().is_some_and(|focus| {
            self.inspector_panes()
                .any(|p| p.view.focus_handle(cx) == *focus && p.locked())
        });
        if !live
            || self.modal.is_some()
            || !handle
                .update(cx, |view, child, _| {
                    popover::update(
                        child,
                        self.readonly.anchor.get(),
                        size(px(WIDTH), view.height.get()),
                    )
                })
                .unwrap_or(false)
        {
            self.dismiss_readonly(cx);
        }
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(super) fn readonly_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        let focus = self.shells[self.active].view.focus_handle(cx);
        let active = self.shells[self.active].locked();
        let ok = match n {
            1 => {
                focus.focus(w, cx);
                w.dispatch_action(Box::new(menu::TerminalReadOnly), cx);
                !active
            }
            2 | 7 | 11 => {
                crate::request_fixture_frame(w, cx);
                true
            }
            4 | 9 | 13 => self.readonly.child.is_some_and(|h| {
                h.update(cx, |_, child, cx| crate::request_fixture_frame(child, cx))
                    .is_ok()
            }),
            3 | 8 | 12 => {
                let anchor = self.readonly.probe.get();
                let valid = self.readonly.child.is_none()
                    && active
                    && anchor.size.width > px(20.)
                    && anchor.size.height > px(12.);
                eprintln!(
                    "Read-only step={n} bounds={anchor:?} active={active} prior_closed={}",
                    self.readonly.child.is_none()
                );
                self.show_readonly(focus, anchor, w, cx);
                valid
            }
            5 | 10 | 14 => {
                let Some(handle) = self.readonly.child else {
                    eprintln!("Read-only step={n} missing popover");
                    return w.remove_window();
                };
                let ok=handle.update(cx,|view,child,cx|{
                    let attached=popover::attached(w,child);
                    let size=child.viewport_size();
                    let valid=size.width==px(WIDTH) && (size.height-view.height.get()).abs()<=px(1.) && view.focus.is_focused(child);
                    eprintln!("Read-only step={n} attached={attached} size={size:?} requested={:?} focused={}",view.height.get(),view.focus.is_focused(child));
                    if n==5{
                        crate::prepare_snapshot(child,cx);
                        self.engine.fixture_window(child,c"read-only");
                    } else {
                        let key = Keystroke::parse(if n==10{"escape"}else{"enter"}).unwrap();
                        child.defer(cx, move |child,cx| {
                            child.dispatch_keystroke(key,cx);
                        });
                    }
                    attached && valid
                }).unwrap_or(false);
                ok && active
            }
            6 => active && popover::fixture_outside(w),
            18 => {
                if !active
                    && self.readonly.child.is_none()
                    && focus.is_focused(w)
                    && !self.shells[1 - self.active].locked()
                {
                    eprintln!(
                        "Read-only popover=true outside=true escape=true enter=true isolated=true focus=true"
                    );
                }
                w.remove_window();
                return;
            }
            _ => true,
        };
        if !ok {
            eprintln!("Read-only probe failed step={n}");
            w.remove_window()
        }
    }
}
