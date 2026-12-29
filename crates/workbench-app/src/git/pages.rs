//! Git page selector. Keep the picker in an attached window so that a
//! native Diff or search field cannot occlude it or receive its keystrokes.
use super::*;
use ghostty_host::titles::popover;
use std::{cell::Cell, rc::Rc};

const PAGES: [Page; 7] = [
    Page::Board,
    Page::Changes,
    Page::Refs,
    Page::History,
    Page::Stash,
    Page::Sync,
    Page::Worktrees,
];

#[derive(Default)]
pub(super) struct Menu {
    pub(super) anchor: Rc<Cell<Bounds<Pixels>>>,
    child: Option<WindowHandle<Picker>>,
    ticket: u64,
}

struct Picker {
    owner: WindowHandle<Workbench>,
    focus: FocusHandle,
    selected: Page,
    cursor: Option<usize>,
}

fn dimensions(cx: &App) -> Size<Pixels> {
    let width = PAGES
        .iter()
        .map(|p| popover::title_width(tr(p.title())).ceil() + 51.)
        .fold(180., f32::max);
    let line = line_height(cx);
    size(
        px(width),
        line * PAGES.len() as f32 + px(20. + 9. * (PAGES.len() - 1) as f32),
    )
}
fn line_height(cx: &App) -> Pixels {
    px((cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13) as f32 * 1.2).ceil())
}

impl Picker {
    fn finish(&self, page: Option<Page>, w: &Window, cx: &mut Context<Self>) {
        let Some(here) = w.window_handle().downcast::<Picker>() else {
            return;
        };
        let owner = self.owner;
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if s.git.pages.child != Some(here) || s.modal != Some(Modal::GitPages) {
                    return;
                }
                let visible = here
                    .update(cx, |_, child, _| popover::attached(w, child))
                    .unwrap_or(false);
                s.act(Op::Escape, w, cx);
                if visible
                    && s.git.visible
                    && !s.git.writing
                    && let Some(page) = page
                {
                    s.switch_page(page, w, cx);
                }
            });
        })
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.modifiers != Modifiers::default() {
            return;
        }
        let i = self.cursor.unwrap_or_else(|| {
            PAGES
                .iter()
                .position(|p| *p == self.selected)
                .unwrap_or_default()
        });
        match e.keystroke.key.as_str() {
            "up" => self.cursor = Some((i + PAGES.len() - 1) % PAGES.len()),
            "down" => self.cursor = Some((i + 1) % PAGES.len()),
            "home" => self.cursor = Some(0),
            "end" => self.cursor = Some(PAGES.len() - 1),
            "enter" if !e.is_held => self.finish(Some(PAGES[i]), w, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}
impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = line_height(cx);
        fonts::apply(div().font_family(".SystemUIFont").text_size(px(13.)), cx, 0)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(9.))
            .p(px(10.))
            .line_height(line)
            .bg(theme::surface(PANEL))
            .text_color(theme::foreground(INK))
            .track_focus(&self.focus)
            .on_action(cx.listener(|s, _: &Escape, w, cx| s.finish(None, w, cx)))
            .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.finish(None, w, cx)))
            .on_key_down(cx.listener(Self::key))
            .children(PAGES.into_iter().enumerate().map(|(i, page)| {
                div()
                    .id(("git-page", i))
                    .role(Role::Button)
                    .aria_label(tr(page.title()))
                    .aria_selected(self.selected == page)
                    .when(self.cursor == Some(i), |d| d.aria_active_descendant())
                    .h(line)
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .child(tr(page.title()))
                    .child(div().min_w(px(10.)).flex_1())
                    .when(self.selected == page, |d| {
                        d.child(chrome::icon("checkmark", chrome::muted(), 9))
                    })
                    .when(self.cursor == Some(i), |d| {
                        d.text_color(theme::foreground(MINT))
                    })
                    .hover(|d| d.text_color(theme::foreground(MINT)))
                    .on_click(cx.listener(move |s, _, w, cx| s.finish(Some(page), w, cx)))
            }))
    }
}
impl Workbench {
    pub(crate) fn close_git_pages(&mut self, cx: &mut App) {
        self.git.pages.ticket = self.git.pages.ticket.wrapping_add(1);
        if let Some(handle) = self.git.pages.child.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, child, _| {
                    popover::dismiss(child);
                    child.remove_window();
                });
            });
        }
    }
    pub(crate) fn open_git_pages(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() || !self.git.visible || self.git.navigation_busy() {
            return;
        }
        let Some(owner) = w.window_handle().downcast::<Workbench>() else {
            return;
        };
        let selected = self.git.page;
        self.open_modal(Modal::GitPages, w, cx);
        let ticket = self.git.pages.ticket;
        let initial = dimensions(cx);
        let options = crate::sheet::popover_options(w, initial, cx);
        let pending = cx.open_window(options, move |w, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(w, cx);
                w.on_window_should_close(cx, |_, _| false);
                Picker {
                    owner,
                    selected,
                    focus,
                    cursor: None,
                }
            })
        });
        cx.spawn(async move |_, cx| {
            let result = pending.await;
            let mounted = owner
                .update(cx, |s, w, cx| {
                    if s.git.pages.ticket != ticket || s.modal != Some(Modal::GitPages) {
                        return false;
                    }
                    if let Ok(handle) = &result
                        && s.git.page == selected
                        && s.git.visible
                        && handle
                            .update(cx, |_, child, _| {
                                popover::present(w, child, s.git.pages.anchor.get(), false)
                            })
                            .unwrap_or(false)
                    {
                        s.git.pages.child = Some(*handle);
                        cx.notify();
                        return true;
                    }
                    s.act(Op::Escape, w, cx);
                    false
                })
                .unwrap_or(false);
            if !mounted && let Ok(handle) = result {
                let _ = handle.update(cx, |_, child, _| child.remove_window());
            }
        })
        .detach();
    }
    pub(super) fn poll_git_pages(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.git.pages.child
            && (!self.git.visible
                || self.git.writing
                || !handle
                    .update(cx, |view, child, cx| {
                        view.selected == self.git.page
                            && popover::update(child, self.git.pages.anchor.get(), dimensions(cx))
                    })
                    .unwrap_or(false))
        {
            self.act(Op::Escape, w, cx);
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn git_pages_ready(&self, w: &Window, cx: &mut App) -> bool {
        self.git.pages.child.is_some_and(|handle| {
            handle
                .update(cx, |view, child, _| {
                    popover::attached(w, child) && view.focus.is_focused(child)
                })
                .unwrap_or(false)
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn capture_git_pages(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(handle) = self.git.pages.child {
            let _ = handle.update(cx, |_, child, cx| {
                crate::prepare_snapshot(child, cx);
                self.engine.fixture_window(child, label);
            });
        }
    }
}
