use super::*;

pub(crate) struct Split {
    pub width: f32,
    pub detail: bool,
    ratios: [f32; 3],
}
impl Default for Split {
    fn default() -> Self {
        Self {
            width: 0.,
            detail: false,
            ratios: [0.31, 0.4, 0.33],
        }
    }
}
impl Split {
    pub fn compact(&self) -> bool {
        self.width < 640.
    }
    fn index(page: Page) -> usize {
        match page {
            Page::History => 1,
            Page::Worktrees => 2,
            _ => 0,
        }
    }
    pub(crate) fn ratio(&self, page: Page) -> f32 {
        self.ratios[Self::index(page)]
    }
    pub(crate) fn set_ratio(&mut self, page: Page, ratio: f32) {
        self.ratios[Self::index(page)] = ratio.clamp(0.23, 0.62);
    }
    pub fn resize(&mut self, page: Page, x: f32, width: f32) {
        if width >= 640. {
            self.set_ratio(page, x / width);
        }
    }
    pub fn reset(&mut self, page: Page) {
        let i = Self::index(page);
        self.ratios[i] = Self::default().ratios[i];
    }
    pub(crate) fn left(&self, page: Page) -> f32 {
        (self.width * self.ratio(page) - PANE_SPACING / 2.)
            .floor()
            .max(0.)
    }
}
impl Workbench {
    pub(super) fn git_split(
        &self,
        page: Div,
        left: Div,
        right: Div,
        selected: bool,
        cx: &Context<Self>,
    ) -> Div {
        let split = &self.git.split;
        let left = left
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(theme::surface(PANEL))
            .rounded(px(RADIUS));
        let right = right
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(theme::surface(PANEL))
            .rounded(px(RADIUS));
        if split.compact() {
            if split.detail && selected {
                return page
                    .track_focus(&self.git_list_focus)
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .line_height(px(fonts::interface_height(cx)))
                            .px(px(8.))
                            .py(px(6.))
                            .border_b_1()
                            .border_color(theme::surface(BG))
                            .child(
                                div()
                                    .id("refs-back")
                                    .role(Role::Button)
                                    .aria_label(tr("返回列表"))
                                    .aria_keyshortcuts("Esc")
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(
                                        chrome::icon(
                                            "chevron.left",
                                            u32::from(theme::foreground(INK)) >> 8,
                                            12,
                                        )
                                        .size(px(12.)),
                                    )
                                    .child(tr("返回列表"))
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        s.git.split.detail = false;
                                        s.focus_git_list(w, cx);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(right);
            }
            return page.child(left.flex_1());
        }
        page.child(
            div()
                .flex()
                .min_h_0()
                .flex_1()
                .bg(theme::surface(BG))
                .child(chrome::pane_corners(
                    left.w(px(split.left(self.git.page))).flex_none(),
                ))
                .relative()
                .gap(px(PANE_SPACING))
                .child(chrome::pane_corners(right))
                .child(self.divider(
                    Drag::Width,
                    split.left(self.git.page),
                    split.ratio(self.git.page),
                    cx,
                )),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::{Page, Split};
    #[test]
    fn git_sidebar_clamps_and_separates_history() {
        let mut s = Split {
            width: 639.,
            ..Default::default()
        };
        assert!(s.compact());
        s.width = 640.;
        assert!(!s.compact());
        s.resize(Page::Refs, -1., 640.);
        s.resize(Page::History, 650., 640.);
        assert_eq!(s.ratios, [0.23, 0.62, 0.33]);
        assert_eq!(s.left(Page::Changes), s.left(Page::Refs));
        s.reset(Page::Stash);
        assert_eq!(s.ratios, [0.31, 0.62, 0.33]);
        s.reset(Page::History);
        assert_eq!(s.ratios, Split::default().ratios);
    }
}
