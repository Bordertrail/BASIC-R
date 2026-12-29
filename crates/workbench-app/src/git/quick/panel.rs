use super::*;
use workbench_services::git::Status;

fn label(zh: &'static str, en: &'static str) -> &'static str {
    if language::english_enabled() { en } else { zh }
}
fn button_width(text_width: f32) -> f32 {
    (64. + text_width.ceil()).clamp(100., 300.)
}
fn counts(status: &Status) -> (String, Option<String>) {
    if status.is_clean() {
        return (tr("工作区无改动").into(), None);
    }
    let [staged, modified, untracked, conflicts] = status.counts();
    let line = if language::english_enabled() {
        format!("Staged {staged} · Modified {modified} · Untracked {untracked}")
    } else {
        format!("已暂存 {staged} · 已修改 {modified} · 未跟踪 {untracked}")
    };
    (
        line,
        (conflicts > 0).then(|| format!("{} {conflicts}", tr("冲突"))),
    )
}
fn summary(repo: &Repository, field: &Pane) -> Div {
    let path = repo.root.display().to_string();
    let status = &repo.status;
    let mut block = div().flex().flex_col().gap(px(5.)).child(
        div()
            .id("quick-path")
            .truncate()
            .text_ellipsis_start()
            .text_color(theme::foreground(INK).opacity(0.75))
            .tooltip(finder::path_help(path.clone()))
            .child(path),
    );
    if let Some(branch) = &status.branch {
        let height = field.selectable_label(branch, 338.);
        block = block.child(
            div()
                .flex()
                .gap(px(6.))
                .items_center()
                .child(chrome::icon("arrow.triangle.branch", chrome::muted(), 13))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(height))
                        .child(field.view.clone()),
                ),
        );
    } else if let Some(oid) = &status.oid {
        block = block.child(format!(
            "{} {:.8}",
            label("HEAD 分离于", "Detached HEAD at"),
            oid
        ));
    }
    if let Some(upstream) = &status.upstream {
        block = block.child(
            div()
                .id("quick-upstream")
                .truncate()
                .text_ellipsis_middle()
                .tooltip(finder::path_help(upstream.clone()))
                .child(format!("{upstream}  ↑{} ↓{}", status.ahead, status.behind)),
        );
    }
    let (line, conflicts) = counts(status);
    block.child(line).children(conflicts)
}
impl Workbench {
    pub(crate) fn quick_button(
        &self,
        label_offset: Pixels,
        scale: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let branch = self
            .quick
            .repo
            .as_ref()
            .and_then(|r| r.status.branch.as_deref());
        let title = branch.unwrap_or(tr("分支"));
        let width = button_width(popover::title_width(title));
        let points = cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(12);
        // Snap the symbol to backing pixels. Whole-point rounding also
        // shifts the branch name on Retina displays at larger font sizes.
        let symbol = (f32::from(points) * 1.15 * scale).round() / scale;
        let height = (f32::from(points) + 8.).max(26.);
        let anchor = self.quick.anchor.clone();
        let enabled = !self.git.writing && !self.editor.saving && !self.git.board.reviewing;
        div()
            .flex_none()
            .on_children_prepainted(move |frames, _, _| {
                if let Some(r) = frames.first() {
                    anchor.set(*r)
                }
            })
            .child(
                div()
                    .id("git-quick")
                    .role(Role::Button)
                    .aria_label(label("切换 Git 分支", "Switch Git branch"))
                    .aria_value(branch.unwrap_or_default().to_owned())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(4.))
                    .map(|d| fonts::apply(d.text_size(px(12.)), cx, 0))
                    .bg(theme::foreground(INK).opacity(0.07))
                    .text_color(rgb(chrome::muted()))
                    .tooltip(finder::path_help(
                        branch
                            .unwrap_or(label(
                                "显示 Git 分支和改动",
                                "Show Git branches and changes",
                            ))
                            .to_owned(),
                    ))
                    .child(
                        chrome::icon("arrow.triangle.branch", chrome::muted(), points)
                            .size(px(symbol)),
                    )
                    .child(
                        div()
                            .id(format!("git-title-{title}"))
                            .relative()
                            .top(label_offset)
                            .min_w_0()
                            .flex_1()
                            .overflow_x_scroll()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .w_auto()
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .child(title.to_string()),
                            ),
                    )
                    .child(chrome::icon("chevron.down", chrome::muted(), 8).size(px(10.)))
                    .when(!enabled, |d| d.opacity(0.45))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(|s, _, w, cx| s.act(Op::Quick, w, cx)))
                    }),
            )
    }
    fn quick_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let q = &mut self.quick;
        let Some(f) = q.host.as_ref().filter(|f| f.focus.is_focused(w)) else {
            return;
        };
        if event.keystroke.key == "tab"
            && event.keystroke.modifiers == Modifiers::default()
            && q.repo.is_some()
        {
            f.field.view.focus_handle(cx).focus(w, cx);
        } else {
            let selected = q.selection();
            match navigate(event, q.matches.len(), selected) {
                Some(Navigation::Select(i)) => q.select(i),
                Some(Navigation::Open) => {
                    let Some(i) = selected else { return };
                    let Some(branch) = q.branch(i).cloned() else {
                        return;
                    };
                    self.activate_quick(i, &branch, w, cx);
                }
                _ => return,
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
    fn quick_row(&self, i: usize, cx: &Context<Self>) -> AnyElement {
        let q = &self.quick;
        let Some(branch) = q.branch(i) else {
            return div().into_any_element();
        };
        let current = q.current(branch);
        let selected = q
            .selected
            .as_ref()
            .is_some_and(|(remote, name)| *remote == branch.remote && *name == branch.name);
        let muted = theme::foreground(INK).opacity(0.75);
        let enabled = !current && !q.loading && !self.git.writing && !self.git.board.reviewing;
        let row = div()
            .id(("quick-branch", i))
            .role(Role::Button)
            .aria_label(branch.name.clone())
            .aria_description(tr(if current {
                "当前分支"
            } else if branch.remote {
                "跟踪并切换"
            } else {
                "切换"
            }))
            .when(selected, |d| d.aria_active_descendant())
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(6.))
            .py(px(4.))
            .when(current || selected, |d| {
                d.bg(theme::foreground(INK).opacity(0.13))
            })
            .child(div().flex_1().min_w_0().child(branch.name.clone()))
            .when(current, |d| {
                d.child(chrome::icon("checkmark", chrome::muted(), 12))
            })
            .when(!current, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_color(muted)
                        .child(tr(if branch.remote {
                            "跟踪并切换"
                        } else {
                            "切换"
                        })),
                )
            })
            .tooltip(finder::path_help(branch.name.clone()))
            .when(enabled, |d| {
                let target = branch.clone();
                d.cursor_pointer()
                    .on_click(cx.listener(move |s, _, w, cx| s.activate_quick(i, &target, w, cx)))
            });
        div()
            .w_full()
            .flex()
            .flex_col()
            .pb(px(2.))
            .when_some(q.section(i), |d, title| {
                d.child(
                    div()
                        .pt(px(6.))
                        .pb(px(2.))
                        .text_color(muted)
                        .child(tr(title)),
                )
            })
            .child(row)
            .into_any_element()
    }
    pub(super) fn quick_sheet(&self, cx: &Context<Self>) -> Div {
        let q = &self.quick;
        let Some(f) = &q.host else { return div() };
        let mut card = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(385.))
            .gap(px(10.))
            .p(px(12.))
            .on_key_down(cx.listener(Self::quick_key))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Git"))
                    .child(div().flex_1())
                    .when(q.loading, |d| {
                        d.child(tools::task_progress(cx.reduce_motion()))
                    })
                    .child(
                        div()
                            .control_id("quick-refresh")
                            .role(Role::Button)
                            .aria_label(tr("刷新 Git"))
                            .tooltip(finder::help("刷新 Git"))
                            .child(chrome::icon("arrow.clockwise", chrome::muted(), 13))
                            .when(q.loading, |d| d.opacity(0.45))
                            .when(!q.loading, |d| {
                                d.cursor_pointer().on_click(
                                    cx.listener(|s, _, w, cx| s.act(Op::RefreshGit, w, cx)),
                                )
                            }),
                    ),
            );
        if let Some(repo) = &q.repo {
            card = card.child(summary(repo, &f.branch)).child(
                div()
                    .control_id("quick-open")
                    .role(Role::Button)
                    .aria_label(tr("打开 Git 工作台"))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .child(chrome::icon("rectangle.split.2x1", chrome::muted(), 13))
                    .child(tr("打开 Git 工作台"))
                    .on_click(cx.listener(|s, _, w, cx| s.act(Op::Git, w, cx))),
            );
        } else if !q.loading && q.error().is_none() {
            card = card.child(
                div()
                    .text_color(theme::foreground(INK).opacity(0.75))
                    .child(label(
                        "此文件夹内没有 Git 仓库。",
                        "No Git repository in this folder.",
                    )),
            );
        }
        if let Some(e) = q.error() {
            let height = f.error.selectable_label(e, 347.).min(101.);
            card = card.child(
                div()
                    .h(px(height + 14.))
                    .p(px(7.))
                    .bg(theme::foreground(INK).opacity(0.12))
                    .child(f.error.view.clone()),
            );
        }
        if q.repo.is_some() {
            card = card.child(
                div()
                    .px(px(5.))
                    .border_b_1()
                    .border_color(theme::foreground(INK).opacity(0.22))
                    .h(px(f.field.field_height().max(26.)))
                    .child(f.field.view.clone()),
            );
            let mut body = div()
                .id("quick-branches")
                .git_list(tr("分支列表"))
                .flex_none()
                .h(px(235.))
                .w_full();
            if q.matches.is_empty() {
                body = body.child(div().py(px(6.)).child(if q.query.is_empty() {
                    label("暂无分支", "No branches yet")
                } else {
                    tr("没有匹配的分支")
                }));
            } else {
                body = body.child(
                    list(
                        q.scroll.clone(),
                        cx.processor(|s, i, _, cx| s.quick_row(i, cx)),
                    )
                    .size_full(),
                );
            }
            card = card.child(body);
        }
        card
    }
}

#[::core::prelude::v1::test]
fn branch_button_width_uses_ceiling_and_limits() {
    assert_eq!(button_width(10.), 100.);
    assert_eq!(button_width(68.2), 133.);
    assert_eq!(button_width(800.), 300.);
}
#[::core::prelude::v1::test]
fn conflicts_are_separate_from_modified_and_hidden_when_zero() {
    use workbench_services::git::Change;
    let mut s = Status::default();
    let mut item = Change {
        path: "file".into(),
        original: None,
        index: b'M',
        worktree: b'M',
        untracked: false,
        conflict: false,
        submodule: false,
    };
    s.changes.push(item.clone());
    assert_eq!(counts(&s).1, None);
    item.conflict = true;
    s.changes.push(item);
    let (line, conflicts) = counts(&s);
    assert!(line.ends_with("1 · Untracked 0") || line.ends_with("1 · 未跟踪 0"));
    assert!(conflicts.unwrap().ends_with(" 1"));
}
