use super::*;
#[cfg(debug_assertions)]
mod probe;
use ghostty_host::titles::popover;
use std::cell::Cell;

#[derive(Default)]
pub(super) struct Popup {
    anchor: Rc<Cell<Bounds<Pixels>>>,
    child: Option<WindowHandle<Outline>>,
    ticket: u64,
}

struct Outline {
    owner: WindowHandle<Workbench>,
    focus: FocusHandle,
    generation: u64,
    items: Rc<[Symbol]>,
    scroll: UniformListScrollHandle,
    cursor: Option<usize>,
}
fn dimensions(count: usize, cx: &App) -> Size<Pixels> {
    if count == 0 {
        let width = popover::title_width(tr("未找到声明")).ceil();
        let font = cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13);
        return size(px(width + 28.), px((font as f32 * 1.2).ceil() + 28.));
    }
    size(px(280.), px((count as f32 * 25. + 12.).min(270.)))
}
impl Outline {
    fn finish(&self, index: Option<usize>, w: &Window, cx: &mut Context<Self>) {
        let Some(here) = w.window_handle().downcast::<Self>() else {
            return;
        };
        let owner = self.owner;
        let generation = self.generation;
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if s.modal != Some(Modal::Symbols) || s.syntax.popup.child != Some(here) {
                    return;
                }
                if let Some(i) = index
                    && s.can_jump_symbol(generation)
                    && here
                        .update(cx, |_, child, _| popover::attached(w, child))
                        .unwrap_or(false)
                {
                    s.jump_symbol(i, w, cx);
                } else {
                    s.act(Op::Escape, w, cx);
                }
            });
        });
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.modifiers != Modifiers::default() || self.items.is_empty() {
            return;
        }
        let n = self.items.len();
        let next = match e.keystroke.key.as_str() {
            "home" => 0,
            "end" => n - 1,
            "down" => self.cursor.map_or(0, |i| (i + 1) % n),
            "up" => self.cursor.map_or(n - 1, |i| (i + n - 1) % n),
            "pagedown" => (self.cursor.unwrap_or(0) + 10).min(n - 1),
            "pageup" => self.cursor.unwrap_or(0).saturating_sub(10),
            "enter" if !e.is_held && self.cursor.is_some() => {
                cx.stop_propagation();
                self.finish(self.cursor, w, cx);
                return;
            }
            _ => return,
        };
        self.cursor = Some(next);
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.stop_propagation();
        cx.notify();
    }
    fn row(&self, i: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let item = &self.items[i];
        div()
            .id(("symbol", i))
            .w_full()
            .h(px(25.))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(5.))
            .cursor_pointer()
            .when(self.cursor == Some(i), |d| d.bg(theme::surface(0x355b81)))
            .hover(|d| d.bg(theme::surface(0x355b81)))
            .child(chrome::icon(
                if item.is_type { "cube" } else { "function" },
                if chrome::dark() { INK } else { 0x242424 },
                12,
            ))
            .child(div().min_w_0().truncate().child(item.name.clone()))
            .child(div().flex_1().min_w(px(6.)))
            .child(
                div()
                    .flex_none()
                    .text_color(theme::foreground(DIM))
                    .child(item.line.to_string()),
            )
            .on_click(cx.listener(move |s, _, w, cx| s.finish(Some(i), w, cx)))
    }
}
impl Render for Outline {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = fonts::apply(div().font_family(".SystemUIFont").text_size(px(13.)), cx, 0)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::surface(PANEL))
            .text_color(theme::foreground(INK))
            .track_focus(&self.focus)
            .on_action(cx.listener(|s, _: &Escape, w, cx| s.finish(None, w, cx)))
            .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.finish(None, w, cx)))
            .on_key_down(cx.listener(Self::key));
        if self.items.is_empty() {
            return panel
                .justify_center()
                .items_center()
                .child(tr("未找到声明"));
        }
        panel.p(px(6.)).child(
            uniform_list(
                "symbols",
                self.items.len(),
                cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    range.map(|i| s.row(i, cx)).collect::<Vec<_>>()
                }),
            )
            .size_full()
            .track_scroll(&self.scroll),
        )
    }
}
impl Workbench {
    pub(crate) fn symbol_button(&self, cx: &Context<Self>) -> Div {
        let anchor = self.syntax.popup.anchor.clone();
        let enabled = self.syntax.available && self.syntax.revision == self.source.revision();
        div()
            .flex_none()
            .on_children_prepainted(move |frames, _, _| {
                if let Some(frame) = frames.first() {
                    anchor.set(*frame);
                }
            })
            .child(
                div()
                    .id("symbols")
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(chrome::icon("list.bullet.rectangle", chrome::muted(), 11))
                    .child(tr("符号"))
                    .tooltip(finder::help("跳转至此文件中的声明"))
                    .when(!enabled, |d| d.opacity(0.4))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(|s, _, w, cx| s.act(Op::Symbols, w, cx)))
                    }),
            )
    }
    fn can_jump_symbol(&self, generation: u64) -> bool {
        self.syntax.generation == generation
            && self.syntax.available
            && self.syntax.revision == self.source.revision()
            && !self.source.composing()
            && !self.preview
            && !self.git.visible
            && !self.top_hidden
            && !self.tools.visible
            && self
                .browser
                .document
                .as_ref()
                .is_some_and(|d| Syntax::detect(&d.path).is_some_and(Syntax::has_symbols))
    }
    pub(crate) fn open_symbols(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let generation = self.syntax.generation;
        if self.modal.is_some() || !self.can_jump_symbol(generation) {
            return;
        }
        let Some(owner) = w.window_handle().downcast::<Workbench>() else {
            return;
        };
        let items = self.syntax.symbols.clone();
        let ticket = self.syntax.popup.ticket;
        self.open_modal(Modal::Symbols, w, cx);
        let options = crate::sheet::popover_options(w, dimensions(items.len(), cx), cx);
        let pending = cx.open_window(options, move |child, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(child, cx);
                child.on_window_should_close(cx, |_, _| false);
                Outline {
                    owner,
                    items,
                    generation,
                    focus,
                    cursor: None,
                    scroll: UniformListScrollHandle::new(),
                }
            })
        });
        cx.spawn(async move |_, cx| {
            let result = pending.await;
            let mounted = owner
                .update(cx, |s, w, cx| {
                    if s.syntax.popup.ticket != ticket || s.modal != Some(Modal::Symbols) {
                        return false;
                    }
                    if let Ok(handle) = &result
                        && s.can_jump_symbol(generation)
                        && handle
                            .update(cx, |_, child, _| {
                                popover::present(w, child, s.syntax.popup.anchor.get(), true)
                            })
                            .unwrap_or(false)
                    {
                        s.syntax.popup.child = Some(*handle);
                        cx.notify();
                        return true;
                    }
                    s.act(Op::Escape, w, cx);
                    false
                })
                .unwrap_or(false);
            if !mounted && let Ok(h) = result {
                let _ = h.update(cx, |_, child, _| child.remove_window());
            }
        })
        .detach();
    }
    pub(crate) fn poll_symbols(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(h) = self.syntax.popup.child
            && !h
                .update(cx, |view, child, cx| {
                    self.can_jump_symbol(view.generation)
                        && popover::update(
                            child,
                            self.syntax.popup.anchor.get(),
                            dimensions(view.items.len(), cx),
                        )
                })
                .unwrap_or(false)
        {
            self.act(Op::Escape, w, cx);
        }
    }
    pub(crate) fn close_symbols(&mut self, cx: &mut App) {
        let popup = &mut self.syntax.popup;
        popup.ticket = popup.ticket.wrapping_add(1);
        if let Some(h) = popup.child.take() {
            cx.defer(move |cx| {
                let _ = h.update(cx, |_, child, _| {
                    popover::dismiss(child);
                    child.remove_window();
                });
            });
        }
    }
}
#[cfg(test)]
mod tests {
    #[::core::prelude::v1::test]
    fn declaration_gate_uses_utf8_source_limit_and_supported_languages() {
        use std::path::Path;
        use workbench_services::syntax::{MAX_BYTES, Syntax};
        let supported = |p: &str| Syntax::detect(Path::new(p)).is_some_and(Syntax::has_symbols);
        assert!(supported("类型.tsx") && supported("schema.JAVA"));
        assert!(!supported(".env") && !supported("file.sql") && !supported("script.vue"));
        assert!(
            Syntax::Ts
                .analyze(&format!("class Huge {{}}{}", "😀".repeat(MAX_BYTES / 4)))
                .symbols
                .is_empty()
        );
    }
}
