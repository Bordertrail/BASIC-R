use super::*;
use std::rc::Rc;

pub(super) struct Banner {
    pub(super) raw: Rc<str>,
    pub(super) text: SharedString,
    pub(super) right: bool,
    #[cfg(debug_assertions)]
    pub(super) bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
}
impl Banner {
    fn new(raw: Rc<str>, cx: &mut Context<Self>) -> Self {
        let value = raw.to_string();
        cx.spawn(async move |this, cx| {
            let text = cx
                .background_executor()
                .spawn(async move {
                    let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
                    workbench_services::terminal_link::preview(&value, &dir)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.text = text.into();
                cx.notify();
            });
        })
        .detach();
        Self {
            raw,
            text: SharedString::default(),
            right: false,
            #[cfg(debug_assertions)]
            bounds: Default::default(),
        }
    }
}
impl Workbench {
    pub(super) fn sync_link_banners(&mut self, cx: &mut Context<Self>) {
        let mut old = std::mem::take(&mut self.badges.links);
        let mut updated = false;
        let next = self
            .inspector_panes()
            .filter_map(|p| {
                let raw = p.hovered_link()?;
                let focus = p.view.focus_handle(cx);
                if let Some(i) = old
                    .iter()
                    .position(|(f, b)| f == &focus && b.read(cx).raw == raw)
                {
                    return Some(old.swap_remove(i));
                }
                updated = true;
                Some((focus, cx.new(|cx| Banner::new(raw, cx))))
            })
            .collect();
        self.badges.links = next;
        if updated || !old.is_empty() {
            cx.notify();
        }
    }
}
impl Render for Banner {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.text.is_empty() {
            return div();
        }
        let dark = matches!(
            w.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let content = || {
            div()
                .max_w_full()
                .p(px(5.))
                .font_family(".SystemUIFont")
                .text_size(px(13.))
                .line_height(px(16.))
                .truncate()
                .text_ellipsis_middle()
                .text_color(rgb(if dark { 0xffffff } else { 0x1d1d1f }))
                .bg(rgb(if dark { 0x282828 } else { 0xffffff }))
                .child(self.text.clone())
        };
        let left = content()
            .rounded_tr(px(9.))
            .id("hover-url-left")
            .opacity(if self.right { 0. } else { 1. })
            .on_hover(cx.listener(|s, over: &bool, _, cx| {
                if s.right != *over {
                    s.right = *over;
                    cx.notify();
                }
            }));
        let row = div()
            .relative()
            .w_full()
            .flex()
            .items_end()
            .child(left)
            .when(self.right, |d| {
                d.child(content().absolute().right_0().bottom_0().rounded_tl(px(9.)))
            });
        #[cfg(debug_assertions)]
        let row = row.on_children_prepainted({
            let bounds = self.bounds.clone();
            move |items, _, _| {
                if let Some(b) = items.last() {
                    bounds.set(*b);
                }
            }
        });
        row
    }
}
