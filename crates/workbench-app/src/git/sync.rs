use super::*;
use workbench_services::git::{
    remotes::{Edit, Remote},
    sync::{CommitRange, Push, Upstream},
};
mod divider;
mod host;
#[cfg(debug_assertions)]
mod probe;
mod remotes;
mod review;
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Review {
    Branch,
    #[default]
    Incoming,
    Outgoing,
    Push,
}
#[derive(Clone, Copy)]
pub(crate) enum SyncOp {
    Manage,
    Select(Option<usize>),
    Edit(Edit),
    Review(Review),
    Side(usize),
    SelectCommit(usize),
    More,
    Pull,
    Send,
    Back,
}
#[derive(Default)]
pub(crate) struct Sync {
    host: Option<host::Presentation>,
    epoch: u64,
    pub remotes: Vec<Remote>,
    pub selected: Option<usize>,
    pending_remove: Option<(Arc<Repository>, Remote)>,
    #[cfg(debug_assertions)]
    pub responding: bool,
    scroll: ScrollHandle,
    loaded: bool,
    saved: bool,
    form: [String; 3],
    pub upstream: Option<Upstream>,
    pub error: Option<String>,
    request: Review,
    pub ranges: Vec<CommitRange>,
    pub push: Option<Push>,
    side: usize,
    pub(crate) index: usize,
    commit_scroll: ScrollHandle,
    diff_token: workbench_services::git::file::ReadToken,
    diff_loading: bool,
    diff_error: Option<String>,
    pub(super) truncated: bool,
    detail: bool,
    divider: divider::Divider,
}
impl Drop for Sync {
    fn drop(&mut self) {
        self.cancel_diff()
    }
}
impl Sync {
    fn cancel_diff(&mut self) {
        self.diff_token.cancel();
        self.diff_loading = false;
        self.diff_error = None;
        self.truncated = false;
    }

    pub(super) fn reset(&mut self) {
        self.cancel_diff();
        self.remotes.clear();
        self.select(None);
        self.upstream = None;
        self.ranges.clear();
        self.push = None;
        self.side = 0;
        self.index = 0;
        self.detail = false;
        if let Some(view) = self.review_view() {
            view.load("");
        }
    }
    fn push_destination(&self, g: &Git) -> String {
        let Some(r) = &g.repo else {
            return String::new();
        };
        let branch = r.status.branch.as_deref().unwrap_or("HEAD");
        let remote = g
            .board
            .remotes
            .get(g.board.remote)
            .map_or("", String::as_str);
        let dest = self
            .upstream
            .as_ref()
            .filter(|u| u.remote == remote)
            .map_or(branch, |u| u.source.trim_start_matches("refs/heads/"));
        format!("{remote}/{dest}")
    }
    fn target(&self, g: &Git) -> String {
        let Some(r) = &g.repo else {
            return String::new();
        };
        let branch = r.status.branch.as_deref().unwrap_or("HEAD");
        format!("{branch} → {}", self.push_destination(g))
    }
}
impl Workbench {
    pub(super) fn load_sync(
        &mut self,
        reads: Arc<workbench_services::git::Refresh>,
        cx: &mut Context<Self>,
    ) {
        let generation = self.git.begin();
        self.sync.upstream = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let worker = reads.clone();
            let result = cx
                .background_executor()
                .spawn(
                    async move { Ok::<_, std::io::Error>((worker.remotes()?, worker.upstream()?)) },
                )
                .await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.git.generation {
                    return;
                }
                s.git.loading = false;
                if reads.discarded() {
                    if s.git.visible && !s.git.writing {
                        s.refresh_git(cx)
                    }
                    return;
                }
                let b = &mut s.git.board;
                match result {
                    Ok((names, upstream)) => {
                        b.replace_remotes(names, upstream.as_ref().map(|u| u.remote.as_str()));
                        s.sync.upstream = upstream;
                    }
                    Err(e) => {
                        b.remotes.clear();
                        s.git.error = Some(language::git_error(e));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn sync_op(&mut self, op: SyncOp, w: &mut Window, cx: &mut Context<Self>) {
        use SyncOp::*;
        let navigate_diff =
            self.sync.diff_loading && matches!(op, Side(_) | SelectCommit(_) | Back);
        if self.git.loading && !navigate_diff
            || self.git.writing
            || self.sync.pending_remove.is_some()
            || self.modal == Some(Modal::Remotes) && !matches!(op, Manage | Edit(_) | Select(_))
        {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        match op {
            Manage => self.open_remotes(w, cx),
            Edit(edit) => self.edit_remote(edit, cx),
            Select(i) => {
                if self.modal != Some(Modal::Remotes)
                    || !self.sync.loaded
                    || i.is_some_and(|i| i >= self.sync.remotes.len())
                {
                    return;
                }
                self.sync.focus_list(cx);
                if i.is_none() || i != self.sync.selected {
                    self.sync.select(i);
                }
                cx.notify();
            }
            Back => {
                self.sync.focus_list(cx);
                self.sync.detail = false;
                cx.notify();
            }
            Pull => {
                if let Some(up) = self.sync.upstream.clone() {
                    self.prepare_tree_change(leave::Change::Pull(up), w, cx);
                }
            }
            Send => self.push_reviewed(repo, w, cx),
            Side(i) => {
                if self.sync.side == i || self.sync.ranges.get(i).is_none() {
                    return;
                }
                self.sync.focus_list(cx);
                self.sync.side = i;
                self.sync.detail = false;
                self.sync_diff(0, cx);
            }
            SelectCommit(i) => {
                self.sync.focus_list(cx);
                self.sync.detail = true;
                if i == self.sync.index {
                    cx.notify();
                } else {
                    self.sync_diff(i, cx);
                }
            }
            Review(request) if self.modal != Some(Modal::Sync) => {
                self.sync.prepare_review(request, false);
                self.open_modal(Modal::Sync, w, cx);
                self.open_sync_host(w, cx);
            }
            Review(_) | More => {
                if self.sync.host.is_none() || self.modal != Some(Modal::Sync) {
                    return;
                }
                let b = &self.git.board;
                let remote = b.remotes.get(b.remote).cloned();
                let up = self.sync.upstream.clone();
                let branch = b.selected().cloned();
                let (range, selected) = match op {
                    Review(request) => (None, self.sync.prepare_review(request, true)),
                    _ => {
                        let Some(range) = self.sync.ranges.get(self.sync.side) else {
                            return;
                        };
                        (Some(range.clone()), None)
                    }
                };
                let request = self.sync.request;
                self.git.loading = true;
                self.git.generation += 1;
                let generation = self.git.generation;
                self.sync.focus_list(cx);
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let stale = || std::io::Error::other("引用已变更，请刷新");
                            if let Some(range) = range {
                                return Ok((vec![repo.more_commits(&range)?], None));
                            }
                            match request {
                                self::Review::Push => {
                                    let p = repo.preview_push(&remote.ok_or_else(stale)?)?;
                                    Ok((vec![p.commits.clone()], Some(p)))
                                }
                                self::Review::Branch => Ok((
                                    repo.compare_commits(&branch.ok_or_else(stale)?)?.into(),
                                    None,
                                )),
                                _ => Ok::<_, std::io::Error>((
                                    vec![repo.sync_commits(
                                        &up.ok_or_else(stale)?,
                                        request == self::Review::Incoming,
                                    )?],
                                    None,
                                )),
                            }
                        })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        if generation != s.git.generation {
                            return;
                        }
                        s.git.loading = false;
                        match result {
                            Ok((mut ranges, _)) if matches!(op, More) => {
                                s.sync.ranges[s.sync.side] = ranges.remove(0);
                            }
                            Ok((ranges, push)) => {
                                s.sync.ranges = ranges;
                                s.sync.push = push;
                                let index = s.sync.restored_index(selected.as_deref());
                                s.sync_diff(index, cx);
                            }
                            Err(e) => {
                                if !matches!(op, More) {
                                    s.sync.ranges.clear();
                                    s.sync.detail = false;
                                }
                                s.sync.error = Some(language::git_error(e));
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }
    fn sync_diff(&mut self, i: usize, cx: &mut Context<Self>) {
        self.sync.cancel_diff();
        // Also invalidate the previous result when switching to an empty side.
        self.git.generation += 1;
        self.git.loading = false;
        self.sync.diff_token = Default::default();
        let token = self.sync.diff_token.clone();
        self.sync.commit_scroll.scroll_to_item(i);
        self.sync.index = i;
        let Some(view) = self.sync.review_view() else {
            return;
        };
        view.load("");
        cx.notify();
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let Some(rev) = self
            .sync
            .ranges
            .get(self.sync.side)
            .and_then(|r| r.entries.get(i))
            .cloned()
        else {
            return;
        };
        let generation = self.git.generation;
        self.git.loading = true;
        self.sync.diff_loading = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.sync_diff(&rev, &token) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.git.generation {
                    return;
                }
                s.git.loading = false;
                s.sync.diff_loading = false;
                match result {
                    Ok(diff) => {
                        s.sync.truncated = diff.truncated;
                        if let Some(view) = s.sync.review_view() {
                            Git::display_in(view, &diff.text)
                        }
                    }
                    Err(e) => s.sync.diff_error = Some(language::git_error(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn sync_page(&self, page: Div, repo: &Repository, cx: &Context<Self>) -> Div {
        let g = &self.git;
        let b = &g.board;
        let s = &self.sync;
        let ready = !g.loading && !g.writing;
        let button = |id, label, op| self.git_control(id, label, ready, Op::Sync(op), cx);
        let path = repo.root.display().to_string();
        let muted = || div().text_color(theme::foreground(DIM));
        let row = || div().flex().flex_none().items_center().gap(px(14.));
        let mut body = div()
            .id("sync-page")
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(14.))
            .child(
                div()
                    .id("sync-root")
                    .truncate()
                    .text_ellipsis_start()
                    .tooltip(finder::path_help(path.clone()))
                    .child(path),
            );
        if let Some(name) = &repo.status.branch {
            body = body.child(tr("分支 · {}").replace("{}", name));
        }
        let status = &repo.status;
        body = body.child(muted().child(status.upstream.as_ref().map_or_else(
            || tr("尚未配置上游分支").into(),
            |up| {
                format!(
                    "{}  ↑{} ↓{}",
                    tr("上游 · {}").replace("{}", up),
                    status.ahead,
                    status.behind
                )
            },
        )));
        let remote = b.remotes.get(b.remote);
        let mut controls = row();
        if remote.is_some() {
            controls = controls
                .child(self.git_picker(Pick::Remote, "远程仓库", cx))
                .child(self.git_control(
                    "sync-fetch",
                    "抓取",
                    ready,
                    Op::Branch(BranchOp::Fetch),
                    cx,
                ));
        } else {
            controls = controls.child(muted().child(tr("尚未配置远程仓库")));
        }
        body =
            body.child(controls.child(button("manage-remotes", "管理远程仓库…", SyncOp::Manage)));
        if let Some(u) = &s.upstream {
            let mut comparisons = row().gap(px(15.));
            for (i, (zh, en, request, count)) in [
                ("待拉取", "Incoming", Review::Incoming, status.behind),
                ("待推送", "Outgoing", Review::Outgoing, status.ahead),
            ]
            .into_iter()
            .enumerate()
            {
                let label = if language::english_enabled() {
                    format!("{en} ({count})")
                } else {
                    format!("{zh}（{count}）")
                };
                comparisons = comparisons.child(
                    div()
                        .control_id(if i == 0 {
                            "sync-incoming"
                        } else {
                            "sync-outgoing"
                        })
                        .role(Role::Button)
                        .aria_label(label.clone())
                        .tooltip(finder::path_help(tr("与上次抓取的上游分支比较").into()))
                        .child(label)
                        .when(!ready, |d| d.opacity(0.45))
                        .when(ready, |d| {
                            d.cursor_pointer()
                                .hover(|d| d.text_color(theme::foreground(MINT)))
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.sync_op(SyncOp::Review(request), w, cx)
                                }))
                        }),
                );
            }
            let name = format!(
                "{}/{}",
                u.remote,
                u.source.trim_start_matches("refs/heads/")
            );
            body = body
                .child(comparisons)
                .child(row().child(button("pull", "拉取 · 仅快进", SyncOp::Pull)))
                .child(muted().child(tr("从 {} 拉取").replace("{}", &name)));
        }
        if remote.is_some() && status.branch.is_some() && status.oid.is_some() {
            body = body
                .child(
                    row().child(
                        button(
                            "push-review",
                            if s.upstream.is_none() {
                                "检查发布…"
                            } else {
                                "检查推送…"
                            },
                            SyncOp::Review(Review::Push),
                        )
                        .tooltip(finder::path_help(tr("推送前检查远程目标和提交内容").into())),
                    ),
                )
                .child(muted().child(tr("推送到 {}").replace("{}", &s.push_destination(g))));
        }
        page.child(body)
    }
    fn sync_sheet(&self, w: &mut Window, error: Option<Div>, cx: &mut Context<Self>) -> Div {
        let g = &self.git;
        let s = &self.sync;
        let Some(view) = s.review_view() else {
            return div();
        };
        let width = f32::from(w.viewport_size().width);
        let compact = width < 640.;
        let detail_width = if compact {
            width
        } else {
            width - s.divider.left(width) - PANE_SPACING
        } - 16.;
        let host = s.host.as_ref().unwrap();
        let metadata = s
            .ranges
            .get(s.side)
            .and_then(|r| r.entries.get(s.index))
            .map(|rev| {
                selectable::lines(
                    host.metadata.mount(&self.engine, w, cx),
                    &format!("{}  {}  {:.10}", &rev.id[..12], rev.author, rev.date),
                    detail_width,
                    theme::foreground(DIM),
                    1,
                    false,
                )
            });
        let diff_error = s.diff_error.as_ref().map(|message| {
            selectable::text(
                host.detail_error.mount(&self.engine, w, cx),
                message,
                detail_width,
                theme::foreground(INK),
                theme::surface(PANEL),
                f32::MAX,
            )
        });
        let english = language::english_enabled();
        let rule = || div().h(px(1.)).flex_none().bg(theme::rule());
        let bar = || {
            div()
                .flex()
                .flex_none()
                .items_center()
                .p(px(10.))
                .gap(px(10.))
        };
        let button = |id, label, action| {
            let enabled = !g.writing
                && match action {
                    SyncOp::Back => !g.loading || s.diff_loading,
                    SyncOp::Send => !g.loading && s.push.as_ref().is_some_and(Push::can_push),
                    _ => !g.loading,
                };
            self.git_control(id, label, enabled, Op::Sync(action), cx)
        };
        let branch = g
            .repo
            .as_ref()
            .and_then(|v| v.status.branch.as_deref())
            .unwrap_or("HEAD");
        let other = g.board.selected().map_or("", |v| &v.name);
        let title = match (s.request, english) {
            (Review::Push, false) => "推送审查",
            (Review::Incoming, false) => "传入提交",
            (Review::Outgoing, false) => "传出提交",
            (Review::Branch, false) => "比较提交",
            (Review::Push, true) => "Review Push",
            (Review::Incoming, true) => "Incoming Commits",
            (Review::Outgoing, true) => "Outgoing Commits",
            (Review::Branch, true) => "Compare Commits",
        };
        let target = match s.request {
            Review::Push => s.target(g),
            Review::Branch => format!("{branch} ↔ {other}"),
            _ => s
                .upstream
                .as_ref()
                .map(|v| v.tracking.trim_start_matches("refs/remotes/").into())
                .unwrap_or_default(),
        };
        let mut card = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                bar()
                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .text_color(theme::foreground(DIM))
                            .child(target),
                    )
                    .when(g.writing, |d| {
                        d.child(tools::task_progress(cx.reduce_motion()))
                    })
                    .child(button(
                        "review-refresh",
                        "刷新预览",
                        SyncOp::Review(s.request),
                    ))
                    .child(self.git_control("review-close", "关闭", !g.writing, Op::Escape, cx)),
            )
            .child(rule());
        if s.request == Review::Branch {
            let mut row = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .p(px(8.));
            for (i, name) in [other, branch].into_iter().enumerate() {
                let count = s
                    .ranges
                    .get(i)
                    .map_or_else(String::new, |r| format!(" ({})", r.total));
                let enabled = s.ranges.get(i).is_some() && (!g.loading || s.diff_loading);
                let title = if english {
                    format!("Only in {name}{count}")
                } else {
                    format!("仅 {name}{count}")
                };
                row = row.child(
                    div()
                        .control_id(if i == 0 {
                            "review-incoming"
                        } else {
                            "review-outgoing"
                        })
                        .px(px(7.))
                        .py(px(4.))
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_middle()
                        .tooltip(finder::path_help(name.to_owned()))
                        .when(s.side == i, |d| d.bg(theme::foreground(INK).opacity(0.13)))
                        .role(Role::Button)
                        .aria_label(title.clone())
                        .aria_selected(s.side == i)
                        .child(title)
                        .when(!enabled, |d| d.opacity(0.4))
                        .when(enabled, |d| {
                            d.cursor_pointer().on_click(cx.listener(move |s, _, w, cx| {
                                s.act(Op::Sync(SyncOp::Side(i)), w, cx)
                            }))
                        }),
                );
            }
            card = card.child(row).child(rule());
        }
        if let Some(e) = error {
            card = card
                .child(div().flex_none().p(px(8.)).child(e))
                .child(rule());
        }
        if let Some(range) = s.ranges.get(s.side) {
            let mut list = div()
                .id("sync-commits")
                .git_list(tr("提交记录"))
                .track_scroll(&s.commit_scroll)
                .flex_1()
                .overflow_y_scroll()
                .p(px(5.));
            for (i, r) in range.entries.iter().enumerate() {
                list = list.child(
                    div()
                        .id(("sync-commit", i))
                        .git_row(
                            format!(
                                "{}  {}  {}",
                                if r.subject.is_empty() {
                                    if english {
                                        "(no subject)"
                                    } else {
                                        "（无主题）"
                                    }
                                } else {
                                    &r.subject
                                },
                                &r.id[..8],
                                r.author
                            ),
                            s.index == i,
                        )
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .flex_none()
                        .p(px(6.))
                        .cursor_pointer()
                        .mb(px(2.))
                        .when(s.index == i, |d| d.bg(theme::foreground(INK).opacity(0.13)))
                        .hover(|d| d.text_color(theme::foreground(MINT)))
                        .tooltip(finder::path_help(r.subject.clone()))
                        .child(div().truncate().child(if r.subject.is_empty() {
                            if english {
                                "(no subject)"
                            } else {
                                "（无主题）"
                            }
                            .to_string()
                        } else {
                            r.subject.clone()
                        }))
                        .child(
                            div()
                                .truncate()
                                .text_color(theme::foreground(DIM))
                                .child(format!("{}  {}", &r.id[..8], r.author)),
                        )
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.act(Op::Sync(SyncOp::SelectCommit(i)), w, cx)
                        })),
                );
            }
            if range.entries.len() < range.total {
                list = list.child(div().p(px(6.)).child(button(
                    "sync-more",
                    "加载更多",
                    SyncOp::More,
                )));
            }
            let new_branch = s.push.as_ref().is_some_and(|p| p.previous.is_none());
            let total = range.total;
            let count = match (english, new_branch, total) {
                (true, true, _) => format!("New branch · {total} commits in branch history"),
                (true, false, 1) => "1 commit".to_string(),
                (true, false, _) => format!("{total} commits"),
                (false, true, _) => format!("新分支 · 分支历史中有 {total} 个提交"),
                (false, false, _) => format!("{total} 个提交"),
            };
            let mut left = Self::panel()
                .child(
                    div()
                        .p(px(8.))
                        .text_color(theme::foreground(DIM))
                        .child(count),
                )
                .child(rule())
                .child(list);
            let mut right = Self::panel().flex_1();
            if let Some(rev) = range.entries.get(s.index) {
                right = right
                    .when(compact, |d| {
                        d.child(Self::bar().child(button(
                            "sync-back",
                            if english {
                                "‹ Back to Commits"
                            } else {
                                "‹ 返回提交列表"
                            },
                            SyncOp::Back,
                        )))
                    })
                    .child(
                        div()
                            .px(px(8.))
                            .pt(px(8.))
                            .pb(px(5.))
                            .line_clamp(2)
                            .child(rev.subject.clone()),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .id("commit-info")
                            .tooltip(finder::path_help(rev.id.clone()))
                            .children(metadata),
                    )
                    .child(div().mt(px(8.)).h(px(1.)).bg(theme::rule()))
                    .when(s.truncated, |d| {
                        d.child(
                            div()
                                .p(px(7.))
                                .text_color(theme::foreground(DIM))
                                .child(tr("差异较大，预览已截断")),
                        )
                    })
                    .child(if let Some(error) = diff_error {
                        div().p(px(8.)).child(error)
                    } else if s.diff_loading {
                        div()
                            .m_auto()
                            .child(tools::task_progress(cx.reduce_motion()))
                    } else {
                        div().flex_1().min_h_0().child(view.view.clone())
                    });
            } else {
                right = right.child(div().m_auto().child(crate::tr("此范围内没有提交")));
            }
            if compact {
                left = left.flex_1();
                card = card.child(if s.detail { right } else { left });
            } else {
                card = card.child(s.divider.split(left, right, width, cx));
            }
        } else if !g.loading {
            card = card.child(div().m_auto().child(if english {
                "Preview unavailable"
            } else {
                "预览不可用"
            }));
        } else {
            card = card.child(
                div()
                    .m_auto()
                    .child(tools::task_progress(cx.reduce_motion())),
            );
        }
        if let Some(p) = &s.push {
            card = card.child(rule()).child(
                bar()
                    .when(!p.fast_forward, |d| {
                        d.child(div().text_color(theme::foreground(DIM)).child(if english {
                            "Integrate remote commits before pushing"
                        } else {
                            "推送前请先整合远端提交"
                        }))
                    })
                    .when(p.fast_forward && p.destinations() > 1, |d| {
                        d.child(tr("{} 个推送目标").replace("{}", &p.destinations().to_string()))
                    })
                    .child(div().flex_1())
                    .child(button(
                        "review-push",
                        if s.upstream.is_some() {
                            "推送"
                        } else {
                            "发布分支"
                        },
                        SyncOp::Send,
                    )),
            );
        }
        s.divider
            .capture(card, cx)
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                if s.modal != Some(Modal::Sync)
                    || !s.sync.list_focused(w)
                    || s.git.loading && !s.sync.diff_loading
                    || s.git.writing
                    || compact && s.sync.detail
                {
                    return;
                }
                let Some(range) = s.sync.ranges.get(s.sync.side) else {
                    return;
                };
                match navigate(e, range.entries.len(), Some(s.sync.index)) {
                    Some(Navigation::Open) => s.sync.detail = true,
                    Some(Navigation::Select(i)) => {
                        if i != s.sync.index {
                            s.sync_diff(i, cx)
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
    }
}
