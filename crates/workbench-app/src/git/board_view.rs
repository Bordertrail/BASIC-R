use super::*;
use BranchOp::*;

const LILAC: u32 = 0xc6a3f8;
const BLUE: u32 = 0x91baff;
fn tint(remote: bool) -> u32 {
    if remote {
        LILAC
    } else {
        terminals::project_accent()
    }
}
impl Workbench {
    fn board_busy(&self) -> bool {
        self.git.loading
            || self.git.writing
            || self.git.board.reviewing
            || self
                .git
                .repo
                .as_ref()
                .is_some_and(|r| r.active_operation().is_some())
    }
    fn board_button(
        &self,
        id: &'static str,
        label: &'static str,
        op: BranchOp,
        enabled: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let primary = op == Fetch;
        let colored = if primary {
            0x0f1726
        } else if chrome::dark() {
            0xffffff
        } else {
            0x000000
        };
        let icon = match op {
            Fetch => Some("arrow.down.to.line"),
            New | From => Some("plus"),
            Merge => Some("arrow.triangle.merge"),
            _ => None,
        };
        let styled = op != From && id != "merge-from";
        div()
            .control_id(id)
            .role(Role::Button)
            .aria_label(tr(label))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(5.))
            .when(styled, |d| {
                d.px(px(10.))
                    .min_h(px(29.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(theme::foreground(INK).opacity(0.13))
                    .bg(if primary {
                        rgb(BLUE)
                    } else {
                        theme::foreground(INK).opacity(0.04)
                    })
            })
            .when(primary, |d| d.text_color(rgb(colored)))
            .when_some(icon, |d, name| {
                d.child(chrome::icon(name, colored, 12).size(px(if op == Merge {
                    12.
                } else {
                    14.
                })))
            })
            .child(tr(label))
            .when(!enabled, |d| d.opacity(0.42))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .when(styled, |d| {
                        d.hover(move |d| {
                            d.border_color(rgb(BLUE)).bg(if primary {
                                rgb(BLUE)
                            } else {
                                theme::foreground(INK).opacity(0.11)
                            })
                        })
                    })
                    .active(|d| d.opacity(0.65))
                    .on_click(cx.listener(move |s, _, w, cx| s.act(Op::Branch(op), w, cx)))
            })
    }
    pub(in crate::git) fn board_bar(&self, cx: &Context<Self>) -> Div {
        let b = &self.git.board;
        let repo = self.git.repo.as_ref().unwrap();
        let ready = !self.board_busy();
        let label = tr(if repo.status.is_clean() {
            "工作区无改动"
        } else {
            "有未提交改动"
        });
        // ViewThatFits discards the fixed-size status before truncating the
        // branch. Measure the actual names and localized button labels.
        let width = ghostty_host::titles::popover::title_width;
        let toolbar = 26.
            + 3. * (20. + 12. + 5. + 2.)
            + 13.
            + 6. * 9.
            + ["分支", "Fetch", "新建", "合并", "更多"]
                .into_iter()
                .map(|v| width(tr(v)))
                .sum::<f32>()
            + repo
                .status
                .branch
                .as_ref()
                .map_or(0., |name| 30. + width(name))
            + if ready { 0. } else { 25. }
            + if b.remotes.len() > 1 {
                b.remotes
                    .get(b.remote)
                    .map_or(120., |r| (width(r) + 27.).min(120.))
                    + 9.
            } else {
                0.
            };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .min_h(px(47.))
            .px(px(13.))
            .py(px(8.))
            .bg(theme::surface(0x242831))
            .border_b_1()
            .border_color(theme::rule())
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("分支")),
            )
            .when_some(repo.status.branch.clone(), |d, name| {
                d.child(chrome::icon("checkmark", MINT, 12).size(px(14.)))
                    .child(
                        div()
                            .id("board-current")
                            .min_w_0()
                            .truncate()
                            .text_color(theme::foreground(MINT))
                            .tooltip(finder::path_help(name.clone()))
                            .child(name),
                    )
            })
            .when(self.git.split.width >= toolbar + width(label), |d| {
                d.child(
                    div()
                        .text_color(theme::foreground(DIM))
                        .map(|d| fonts::caption(d, cx))
                        .truncate()
                        .child(label),
                )
            })
            .child(div().flex_1())
            .when(!ready, |d| {
                d.child(tools::task_progress(cx.reduce_motion()))
            })
            .when(b.remotes.len() > 1, |d| {
                d.child(self.git_picker(Pick::Remote, "", cx).max_w(px(120.)))
            })
            .child(self.board_button(
                "fetch",
                "Fetch",
                Fetch,
                ready && b.remotes.get(b.remote).is_some(),
                cx,
            ))
            .child(self.board_button(
                "new-branch",
                "新建",
                New,
                ready && !b.branches.is_empty(),
                cx,
            ))
            .child(self.board_button(
                "merge",
                "合并",
                Merge,
                ready && b.selected().is_some() && b.branches.iter().any(|r| !r.remote),
                cx,
            ))
            .child(self.git_page_button(cx))
    }
    fn branch_row(&self, i: usize, cx: &Context<Self>) -> AnyElement {
        let b = &self.git.board;
        let Some((repo, r)) = self.git.repo.as_ref().zip(b.branches.get(i)) else {
            return div().into_any_element();
        };
        // The branch name uses a fixed 12pt face. Keep the two caption
        // lines distinct when the workspace UI font changes.
        let line = fonts::interface_height(cx);
        let selected = b.selected == Some(i);
        let current = !r.remote && Some(&r.name) == repo.status.branch.as_ref();
        let hint = if r.remote {
            b.tracking
                .get(&r.reference())
                .and_then(|i| b.branches.get(*i))
                .map(|local| tr("已关联本地 {}").replace("{}", &local.name))
                .unwrap_or_else(|| tr("尚无本地分支").into())
        } else if let Some(up) = &r.upstream {
            let mut hint = tr("跟踪 {}").replace("{}", up.trim_start_matches("refs/remotes/"));
            if current {
                hint.push_str(&format!(
                    "   ↑{} ↓{}",
                    repo.status.ahead, repo.status.behind
                ));
            }
            hint
        } else {
            tr("仅本地").into()
        };
        div()
            .id(("branch", i))
            .role(Role::Button)
            .aria_label(r.name.clone())
            .aria_selected(selected)
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(9.))
            .cursor_pointer()
            .border_b_1()
            .border_color(theme::rule())
            .when(selected, |d| {
                d.bg(rgb(terminals::project_accent()).opacity(0.13)).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(2.))
                        .bg(rgb(terminals::project_accent())),
                )
            })
            .child(
                chrome::icon(
                    if r.remote {
                        "cloud"
                    } else {
                        "arrow.triangle.branch"
                    },
                    tint(r.remote),
                    13,
                )
                .size(px(15.)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .line_height(px(line.max(15.)))
                            .child(
                                div()
                                    .font_family(ghostty_host::system_monospace())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(12.))
                                    .min_w_0()
                                    .line_clamp(2)
                                    .text_ellipsis_middle()
                                    .child(r.name.clone()),
                            )
                            .when(current, |d| {
                                d.child(chrome::icon("checkmark", MINT, 11).size(px(13.)))
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_color(theme::foreground(MINT))
                                            .child(if language::english_enabled() {
                                                "Checked out"
                                            } else {
                                                "当前"
                                            }),
                                    )
                            }),
                    )
                    .child(
                        div()
                            .map(|d| fonts::caption(d, cx))
                            .line_height(px((line - 3.).max(10.)))
                            .text_color(theme::foreground(DIM))
                            .truncate()
                            .child(hint),
                    ),
            )
            .when(selected, |d| {
                d.child(chrome::icon("checkmark", terminals::project_accent(), 12).size(px(14.)))
            })
            .tooltip(finder::path_help(r.name.clone()))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.git.board.selected = Some(i);
                s.git.board.board_choice = s.git.board.branches.get(i).map(|b| b.reference());
                cx.notify();
            }))
            .into_any_element()
    }
    pub(in crate::git) fn board_page(
        &self,
        page: Div,
        repo: &Repository,
        cx: &Context<Self>,
    ) -> Div {
        let b = &self.git.board;
        let ready = !self.board_busy();
        b.filter
            .message_background(u32::from(theme::surface(PANEL).blend(rgba(0x0000002e))) >> 8);
        let mut row = div().flex().flex_1().min_h_0().gap(px(12.)).px(px(13.));
        for column in 0..2 {
            let remote = column == 1;
            let count = b.visible[column].len();
            row = row.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .text_color(rgb(tint(remote)))
                            .px(px(8.))
                            .min_h(px(29.))
                            .bg(theme::surface(0x242831))
                            .rounded(px(5.))
                            .child(chrome::icon(
                                if remote { "cloud" } else { "desktopcomputer" },
                                tint(remote),
                                12,
                            ))
                            .child(div().font_weight(FontWeight::MEDIUM).truncate().child(tr(
                                if remote {
                                    "远程分支"
                                } else {
                                    "本地分支"
                                },
                            )))
                            .when(remote && b.remotes.len() == 1, |d| {
                                d.child(div().truncate().child(format!("· {}", b.remotes[0])))
                            })
                            .child(
                                div()
                                    .text_color(theme::foreground(DIM))
                                    .child(count.to_string()),
                            ),
                    )
                    .when(count == 0, |d| {
                        d.child(
                            div()
                                .w_full()
                                .text_center()
                                .line_height(px(fonts::interface_height(cx)))
                                .p(px(16.))
                                .text_color(theme::foreground(DIM))
                                .child(tr("没有匹配的分支")),
                        )
                    })
                    .when(count != 0, |d| {
                        d.child(
                            list(
                                b.columns[column].clone(),
                                cx.processor(move |s, n, _, cx| {
                                    let Some(&i) = s.git.board.visible[column].get(n) else {
                                        return div().into_any_element();
                                    };
                                    s.branch_row(i, cx)
                                }),
                            )
                            .flex_1()
                            .min_h_0()
                            .w_full(),
                        )
                    }),
            );
        }
        let fetched = b
            .remotes
            .get(b.remote)
            .and_then(|r| b.last_fetch.get(r))
            .map_or("—", String::as_str);
        page.child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .px(px(14.))
                .py(px(9.))
                .text_color(theme::foreground(DIM))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(9.))
                        .w(px(290.))
                        .min_h(px(30.))
                        .bg(rgba(0x0000002e))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(theme::rule())
                        .child(chrome::icon("magnifyingglass", chrome::muted(), 12))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(b.filter.field_height()))
                                .child(b.filter.view.clone()),
                        )
                        .when(!b.query.is_empty(), |d| {
                            d.child(
                                div()
                                    .id("branch-clear")
                                    .cursor_pointer()
                                    .child(chrome::icon("xmark.circle.fill", chrome::muted(), 12))
                                    .on_click(
                                        cx.listener(|s, _, w, cx| s.act(Op::Branch(Clear), w, cx)),
                                    ),
                            )
                        }),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .map(|d| fonts::caption(d, cx))
                        .child(format!("Fetch · {fetched}")),
                ),
        )
        .child(row)
        .when_some(b.selected(), |d, branch| {
            let checkout = branch.checkout(&b.branches);
            let current = !checkout.remote && Some(&checkout.name) == repo.status.branch.as_ref();
            d.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .p(px(11.))
                    .mx(px(13.))
                    .my(px(9.))
                    .bg(theme::surface(0x242831))
                    .border_1()
                    .border_color(theme::rule())
                    .rounded(px(8.))
                    .child(div().text_color(theme::foreground(DIM)).child(tr("已选")))
                    .child(
                        div()
                            .id("selected-branch")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .text_color(rgb(tint(branch.remote)))
                            .tooltip(finder::path_help(branch.name.clone()))
                            .child(branch.name.clone()),
                    )
                    .child(self.board_button(
                        "switch",
                        if current {
                            "当前分支"
                        } else if checkout.remote {
                            "跟踪并切换"
                        } else {
                            "切换"
                        },
                        Switch,
                        ready && !current,
                        cx,
                    ))
                    .child(self.board_button("new-here", "从此新建", From, ready, cx))
                    .child(self.board_button(
                        "merge-from",
                        "合并到…",
                        Merge,
                        ready && b.branches.iter().any(|v| !v.remote),
                        cx,
                    )),
            )
        })
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .map(|d| fonts::caption(d, cx))
                .px(px(15.))
                .min_h(px(31.))
                .border_t_1()
                .border_color(theme::rule())
                .bg(rgba(0x0000001f))
                .child(chrome::icon(
                    "arrow.triangle.branch",
                    terminals::project_accent(),
                    11,
                ))
                .child(
                    div()
                        .truncate()
                        .child(self.git.notice.clone().unwrap_or_else(|| {
                            tr(if repo.status.is_clean() {
                                "选中一个分支后，可以切换、从此新建或合并到其他分支。"
                            } else {
                                "工作区有未提交改动，切换前将提示处理。"
                            })
                            .to_owned()
                        })),
                ),
        )
    }
}
