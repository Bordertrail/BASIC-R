use super::*;

impl Workbench {
    pub(in crate::git::sync) fn remote_sheet(
        &self,
        w: &mut Window,
        error: Option<Div>,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = &self.sync;
        let Some(inputs) = s.remote_fields() else {
            return div();
        };
        let active = s.selected_remote();
        // The URL text can be much wider than the sheet. Clip only the middle
        // of the rendered line so Select All and Copy keep the complete URL.
        let width = f32::from(w.viewport_size().width) - 155. - 1. - 24.;
        let mut labels = s.host.as_ref().unwrap().extra_urls.borrow_mut();
        let extra = active
            .into_iter()
            .flat_map(|r| r.fetch.iter().skip(1).chain(r.push.iter().skip(1)))
            .collect::<Vec<_>>();
        labels.resize_with(extra.len(), Default::default);
        let mut lines = labels
            .iter()
            .zip(extra)
            .map(|(label, url)| {
                selectable::lines(
                    label.mount(&self.engine, w, cx),
                    url,
                    width,
                    theme::foreground(DIM),
                    1,
                    true,
                )
            })
            .collect::<Vec<_>>()
            .into_iter();
        drop(labels);
        let busy = self.git.loading || s.pending_remove.is_some();
        let button = |id, label, action| {
            let enabled = !busy
                && match action {
                    Op::Sync(SyncOp::Edit(e)) => s.allowed(e),
                    Op::Sync(SyncOp::Select(_)) => s.loaded,
                    _ => true,
                };
            if enabled {
                self.button(id, label, false, action, cx)
                    .px(px(0.))
                    .h(px(18.))
                    .text_color(theme::foreground(INK))
            } else {
                div()
                    .id(id)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(18.))
                    .opacity(0.4)
                    .child(tr(label))
            }
        };
        let rule = || div().flex_none().h(px(1.)).bg(theme::rule());
        let muted = || div().flex_none().text_color(theme::foreground(DIM));
        let selected = theme::foreground(INK).opacity(0.13);
        let bar = Self::bar()
            .px(px(10.))
            .gap(px(14.))
            .bg(theme::surface(PANEL))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(localized("管理远程仓库", "Manage Remotes")),
            )
            .child(div().flex_1())
            .when(self.git.loading, |d| {
                d.child(tools::task_progress(cx.reduce_motion()))
            })
            .child(button("remote-reload", "刷新", Op::Sync(SyncOp::Manage)))
            .child(button("remote-close", "关闭", Op::Escape));
        let mut list = div()
            .id("remote-list")
            .git_list(localized("远程仓库", "Remotes"))
            .track_scroll(&s.scroll)
            .flex()
            .flex_col()
            .gap(px(1.))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .p(px(4.));
        for (i, r) in s.remotes.iter().enumerate() {
            list = list.child(
                div()
                    .id(("remote-name", i))
                    .git_row(r.name.clone(), s.selected == Some(i))
                    .flex_none()
                    .w_full()
                    .truncate()
                    .text_ellipsis_middle()
                    .p(px(6.))
                    .tooltip(finder::path_help(r.name.clone()))
                    .when(s.selected == Some(i), |d| d.bg(selected))
                    .when(!busy, |d| {
                        d.cursor_pointer()
                            .hover(|d| d.text_color(theme::foreground(MINT)))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.act(Op::Sync(SyncOp::Select(Some(i))), w, cx)
                            }))
                    })
                    .child(r.name.clone()),
            );
        }
        let left = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(155.))
            .child(
                div()
                    .p(px(9.))
                    .when(active.is_none() && s.loaded, |d| d.bg(selected))
                    .child(button(
                        "new-remote",
                        localized("＋ 添加远程仓库", "＋ Add Remote"),
                        Op::Sync(SyncOp::Select(None)),
                    )),
            )
            .child(rule())
            .child(list);
        let mut form = div()
            .id("remote-form")
            .flex()
            .flex_col()
            .gap(px(if active.is_some() { 12. } else { 13. }))
            .p(px(12.))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll();
        if active.is_none() {
            form = form.child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .child(localized("新建远程仓库", "New Remote")),
            );
        }
        for (i, (title, id, label, action)) in [
            (
                "名称",
                "rename-remote",
                localized("重命名", "Rename"),
                Edit::Rename,
            ),
            ("抓取地址", "fetch-url", "保存", Edit::Fetch),
            ("推送地址", "push-url", "保存", Edit::Push),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 2 && active.is_none() {
                continue;
            }
            let controls = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    Git::message_box(&inputs[i], inputs[i].field_height().max(22.), 6.)
                        .flex_1()
                        .min_w_0(),
                )
                .when(active.is_some(), |d| {
                    d.child(
                        button(id, label, Op::Sync(SyncOp::Edit(action)))
                            .role(Role::Button)
                            .aria_label(match action {
                                Edit::Fetch => tr("保存抓取地址"),
                                Edit::Push => tr("保存推送地址"),
                                _ => label,
                            }),
                    )
                });
            form = form.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(muted().child(tr(title)))
                    .child(controls),
            );
            if i > 0
                && let Some(remote) = active
            {
                let urls = if i == 1 { &remote.fetch } else { &remote.push };
                if urls.len() > 1 {
                    form = form.child(muted().child(tr("其他已配置地址")));
                }
                for (index, url) in urls.iter().enumerate().skip(1) {
                    form = form.child(
                        muted()
                            .id((if i == 1 { "extra-fetch" } else { "extra-push" }, index))
                            .tooltip(finder::path_help(url.clone()))
                            .children(lines.next()),
                    );
                }
            }
        }
        let row = || div().flex_none().flex().items_center();
        if let Some(remote) = active {
            if remote.push.len() == 1 {
                form = form.child(row().child(button(
                    "reset-push",
                    localized("推送时使用抓取地址", "Use Fetch URL for Push"),
                    Op::Sync(SyncOp::Edit(Edit::Reset)),
                )));
            }
            form = form.child(rule()).child(
                row().child(
                    button(
                        "remove-remote",
                        localized("移除远程仓库…", "Remove Remote…"),
                        Op::Sync(SyncOp::Edit(Edit::Remove)),
                    )
                    .text_color(self.git_removed()),
                ),
            );
        } else {
            form = form.child(row().child(button(
                "add-remote",
                localized("添加远程仓库", "Add Remote"),
                Op::Sync(SyncOp::Edit(Edit::Add)),
            )));
        }
        let mut card = div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(left)
                    .child(div().flex_none().w(px(1.)).bg(theme::rule()))
                    .when(s.loaded, |d| d.child(form)),
            );
        if let Some(error) = error {
            card = card
                .child(rule())
                .child(div().flex_none().p(px(9.)).child(error));
        } else if s.saved {
            card = card.child(rule()).child(muted().p(px(9.)).child(localized(
                "已保存远程仓库配置",
                "Remote configuration saved",
            )));
        }
        card.on_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
            if !s.sync.list_focused(w)
                || s.git.loading
                || !s.sync.loaded
                || s.sync.pending_remove.is_some()
            {
                return;
            }
            if let Some(Navigation::Select(next)) =
                navigate(event, s.sync.remotes.len(), s.sync.selected)
            {
                cx.stop_propagation();
                // Already running on the owning workbench with the child
                // list focused. Resolve repeats against each preceding key,
                // even if an entire batch arrives before the next frame.
                if s.sync.selected != Some(next) {
                    s.sync.select(Some(next));
                    cx.notify();
                }
            }
        }))
    }
}
