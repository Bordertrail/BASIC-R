use super::*;
use ghostty_host::titles::{self, SheetAction};

pub(super) struct ConfigSheet {
    owner: WeakEntity<Launcher>,
    notes: tools::config::Notes,
    focus: FocusHandle,
    parent: isize,
}
impl ConfigSheet {
    fn dispatch(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |s, cx| {
            if s.reviewing && s.sheet == w.window_handle().downcast::<Self>() {
                s.config_action(op, w, cx);
            }
        });
    }
    pub(super) fn attached(&self, w: &Window) -> bool {
        titles::config_sheet(w, self.parent, SheetAction::Attached)
    }
    pub(super) fn finished(&self, w: &Window) -> bool {
        titles::config_sheet(w, self.parent, SheetAction::Finished)
    }
    pub(super) fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        titles::config_sheet(w, self.parent, SheetAction::End);
        cx.spawn_in(w, async move |this, cx| {
            for n in 0..60 {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                if this
                    .update_in(cx, |s, w, _| {
                        if s.finished(w) || n == 59 {
                            w.remove_window();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(true)
                {
                    break;
                }
            }
        })
        .detach();
    }
}
impl Render for ConfigSheet {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = fonts::apply(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .text_size(px(13.))
                .text_color(theme::foreground(INK))
                .bg(appearance::sheet_fill()),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.dispatch(Op::Escape, w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.dispatch(Op::Escape, w, cx)))
        .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
            if e.keystroke.key == "enter" && s.focus.is_focused(w) {
                s.dispatch(Op::Confirm, w, cx)
            }
        }));
        let Some(owner) = self.owner.upgrade() else {
            return panel;
        };
        let state = owner.read(cx);
        if !state.reviewing || state.sheet != w.window_handle().downcast::<Self>() {
            return panel;
        }
        let Some(root) = state.root.as_ref() else {
            return panel;
        };
        panel.child(config_card(
            &state.review,
            &self.notes,
            root,
            state.busy,
            cx,
            Self::dispatch,
        ))
    }
}

impl Launcher {
    pub(super) fn show_sheet(&mut self, parent: isize, cx: &mut Context<Self>) {
        let owner = cx.entity();
        let host = self.window;
        let engine = self.engine.clone();
        let height = self
            .review
            .review
            .as_ref()
            .map_or(275., |r| tools::config::initial_height(r, cx));
        let bounds = crate::sheet::centered(size(px(530.), px(height)), cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                show: false,
                focus: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    cx.observe(&owner, |_, _, cx| cx.notify()).detach();
                    crate::sheet::bind_to_parent(host.into(), parent, w, cx);
                    ConfigSheet {
                        notes: tools::config::Notes::new(&engine, w, cx),
                        owner: owner.downgrade(),
                        focus,
                        parent,
                    }
                })
            },
        );
        cx.spawn(async move |this, cx| {
            let result = pending.await;
            cx.update(|cx| {
                let handle = match result {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = this.update(cx, |s, cx| {
                            s.reviewing = false;
                            s.error = Some(e.to_string());
                            cx.notify();
                        });
                        return;
                    }
                };
                let attached = handle
                    .update(cx, |_, w, cx| {
                        let ready = this
                            .update(cx, |s, cx| {
                                if !s.reviewing {
                                    return false;
                                }
                                let Some(form) = s.review.review.as_ref() else {
                                    return false;
                                };
                                // Native GPUI views belong to the window that created them.
                                s.review.inputs = Configuration::url_inputs(&s.engine, form, w, cx);
                                true
                            })
                            .unwrap_or(false);
                        if ready && titles::config_sheet(w, parent, SheetAction::Begin) {
                            true
                        } else {
                            w.remove_window();
                            false
                        }
                    })
                    .unwrap_or(false);
                let _ = this.update(cx, |s, cx| {
                    if attached {
                        s.sheet = Some(handle);
                    } else {
                        s.reviewing = false;
                        s.error = Some(tr("无法打开配置审查窗口").into());
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}
