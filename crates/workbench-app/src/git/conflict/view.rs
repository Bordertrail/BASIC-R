use super::*;
use ConflictOp::*;
use ghostty_host::titles::popover;

fn strip(inset: f32, gap: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .p(px(inset))
        .gap(px(gap))
}
fn rule() -> Div {
    div().flex_none().h(px(1.)).bg(theme::rule())
}
fn placeholder(label: &'static str) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme::foreground(DIM))
        .child(tr(label))
}

impl Workbench {
    pub(crate) fn conflict_sheet(&self, w: &Window, error: Option<Div>, cx: &Context<Self>) -> Div {
        let c = &self.conflict;
        let Some(host) = &c.host else {
            return div();
        };
        let width = f32::from(w.viewport_size().width);
        let compact = width < 640.;
        let busy = c.loading || self.git.writing;
        let muted = theme::foreground(DIM);
        let ink = theme::foreground(INK);
        let button = |id: &'static str, label: &'static str, action: ConflictOp| {
            let enabled = !self.git.writing
                && (!c.loading || action == Close)
                && c.pending.is_none()
                && match action {
                    Save => !c.remaining && c.editable(),
                    Next(false) => c.selection > 0,
                    Next(true) => c.selection + 1 < c.items.len(),
                    _ => true,
                };
            let active = match action {
                Source(side) if !compact && side != 0 => c.source != 0,
                Source(side) => side == c.source,
                _ => true,
            };
            let color = if active { ink } else { muted };
            let base = div()
                .control_id(id)
                .role(Role::Button)
                .aria_label(tr(label))
                .when(matches!(action, Source(_)), |d| d.aria_selected(active))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(5.))
                .text_color(color)
                .when(!enabled, |d| d.opacity(0.4))
                .when(enabled, |d| {
                    d.cursor_pointer().on_click(
                        cx.listener(move |s, _, w, cx| s.act(Op::Conflict(action), w, cx)),
                    )
                });
            match action {
                Next(forward) => base.tooltip(finder::help(label)).child(chrome::icon(
                    if forward {
                        "chevron.right"
                    } else {
                        "chevron.left"
                    },
                    u32::from(ink) >> 8,
                    12,
                )),
                Menu => base.child(tr(label)).child(chrome::icon(
                    "chevron.down",
                    u32::from(ink) >> 8,
                    8,
                )),
                _ => base.child(tr(label)),
            }
        };
        let mut card = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme::surface(PANEL))
            .child(
                strip(10., 10.)
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::MEDIUM)
                            .child(tr("解决冲突")),
                    )
                    .child(
                        div()
                            .id("conflict-path")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .tooltip(finder::path_help(c.path.clone()))
                            .child(c.path.clone()),
                    )
                    .when(busy, |d| d.child(tools::task_progress(cx.reduce_motion())))
                    .child(button("reload", "重新加载源版本", Reload))
                    .child(button("close-merge", "关闭", Close)),
            )
            .child(rule());
        if let Some(error) = error {
            card = card
                .child(div().flex_none().p(px(8.)).child(error))
                .child(rule());
        }
        if let Some(snapshot) = &c.snapshot {
            let mut bar = strip(8., 12.);
            if compact {
                bar = bar
                    .child(button("show-ours", "当前版本", Source(1)))
                    .child(button("show-theirs", "传入版本", Source(2)));
            } else {
                bar = bar.child(button("show-both", "当前 / 传入", Source(1)));
            }
            bar = bar.child(button("show-base", "基准版本", Source(0)));
            let source = |i: usize| {
                let title = ["基准 · 阶段 1", "当前版本 · 阶段 2", "传入版本 · 阶段 3"][i];
                let version = snapshot.versions[i].as_ref();
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .overflow_hidden()
                    .child(
                        strip(7., 7.)
                            .text_color(muted)
                            .child(div().flex_1().min_w_0().truncate().child(tr(title)))
                            .when(version.is_some_and(|v| v.truncated), |d| {
                                d.child(tr("预览已截断"))
                            }),
                    )
                    .child(rule())
                    .child(match version {
                        Some(v) if v.text.is_some() => {
                            div().flex_1().min_h_0().child(host.sources[i].view.clone())
                        }
                        Some(_) => placeholder("二进制版本"),
                        None => placeholder("此版本中没有该文件"),
                    })
            };
            let row = if compact || c.source == 0 {
                div().flex_1().min_h_0().child(source(c.source))
            } else {
                c.dividers.split(Drag::Width, source(1), source(2), cx)
            };
            let sources = div()
                .size_full()
                .flex()
                .flex_col()
                .child(bar)
                .child(rule())
                .child(row);
            let mut controls =
                strip(8., 10.).child(div().font_weight(FontWeight::MEDIUM).child(tr("结果")));
            if !c.items.is_empty() {
                controls = controls
                    .child(button("prev-conflict", "上一个冲突", Next(false)))
                    .child(button("next-conflict", "下一个冲突", Next(true)))
                    .child(div().text_color(muted).child(format!(
                        "{}/{}",
                        c.selection + 1,
                        c.items.len()
                    )))
                    .child(div().flex_1())
                    .child(
                        button("take-ours", "当前版本", Accept(Choice::Ours))
                            .tooltip(finder::help("将当前版本的行用于所选冲突")),
                    )
                    .child(
                        button("take-theirs", "传入版本", Accept(Choice::Theirs))
                            .tooltip(finder::help("将传入版本的行用于所选冲突")),
                    )
                    .child(
                        button("take-both", "保留两者", Accept(Choice::Both))
                            .tooltip(finder::help("依次保留当前版本和传入版本的行")),
                    );
            } else if c.editable() {
                let line = c.line.max(1);
                let label = if language::english_enabled() {
                    format!("Line {line}")
                } else {
                    format!("第 {line} 行")
                };
                controls = controls
                    .child(div().flex_1())
                    .child(div().text_color(muted).child(label));
            }
            let content = if c.editable() {
                div().flex_1().min_h_0().child(host.editor.view.clone())
            } else if snapshot.is_submodule() {
                div()
                    .m_auto()
                    .px(px(12.))
                    .text_color(muted)
                    .child(if language::english_enabled() {
                        "Choose a version below. Only the parent repository’s index will change."
                    } else {
                        "请在下方选择版本。仅更新父仓库的暂存区，子模块工作区保持不变。"
                    })
            } else {
                placeholder("请选择下方的文件版本")
            };
            let result = div()
                .size_full()
                .flex()
                .flex_col()
                .child(controls)
                .child(rule())
                .child(content);
            card = card
                .child(c.dividers.split(Drag::Height, sources, result, cx))
                .child(rule());
            let hint = || div().text_color(muted).child(tr("处理剩余冲突标记"));
            let measure = |label| popover::title_width(tr(label)).ceil();
            let required = 20.
                + measure("处理剩余冲突标记")
                + 26.
                + measure("整个文件")
                + 17.
                + if c.editable() {
                    12. + measure("保存并标记为已解决")
                } else {
                    0.
                };
            let stacked = c.remaining && width < required;
            let anchor = self.git.anchors.whole();
            let actions = div()
                .flex()
                .items_center()
                .gap(px(12.))
                .flex_none()
                .on_children_prepainted(move |frames, _, _| {
                    if let Some(r) = frames.first() {
                        anchor.set(*r);
                    }
                })
                .child(button("whole", "整个文件", Menu))
                .when(c.editable(), |d| {
                    d.child(button("save-merge", "保存并标记为已解决", Save))
                });
            let footer = div()
                .flex()
                .flex_col()
                .flex_none()
                .p(px(10.))
                .gap(px(8.))
                .when(stacked, |d| d.child(hint()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .when(c.remaining && !stacked, |d| d.child(hint()))
                        .child(div().flex_1())
                        .child(actions),
                );
            card = card.child(footer);
        } else if c.loading {
            card = card.child(
                div()
                    .m_auto()
                    .child(tools::task_progress(cx.reduce_motion())),
            );
        } else {
            card = card.child(placeholder("无法读取冲突"));
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .child(card)
            .map(|overlay| self.capture_sheet_drag(overlay, c.dividers.active, cx))
    }
}
