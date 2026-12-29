use super::*;
use workbench_services::git::Amend;
#[derive(Default)]
pub(crate) struct Sheet {
    pub generation: u64,
    pub review: Option<(Repository, Amend)>,
    pub include: bool,
    pub checked: Option<usize>,
    pub loading: bool,
    pub error: Option<String>,
    pub can_submit: bool,
    height: f32,
}
impl Sheet {
    fn valid(&self, message: &str) -> bool {
        !self.loading
            && self.checked.is_some()
            && !workbench_services::collation::trim(message).is_empty()
            && self.review.as_ref().is_some_and(|(_, review)| {
                review.message != message || self.include && review.staged
            })
    }
}
impl Workbench {
    pub(crate) fn poll_amend(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let sheet = &mut self.git.amend;
        let query = self.git.reviews.input().and_then(Pane::query);
        if let Some((_, 3)) = query {
            self.act(Op::Escape, w, cx);
            return;
        }
        let can = query.is_some_and(|(s, _)| sheet.valid(&s));
        let height = self.git.reviews.input().map_or(0., Pane::field_height);
        if can != sheet.can_submit || sheet.height != height {
            sheet.height = height;
            sheet.can_submit = can;
            cx.notify();
        }
    }
    pub(crate) fn open_amend(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.writing || self.git.amend.loading && self.modal == Some(Modal::Amend) {
            return;
        }
        let Some(root) = self.git.repo.as_ref().map(|r| r.root.clone()) else {
            return;
        };
        if self.modal != Some(Modal::Amend) {
            self.git.amend.review = None;
            return self.present_review(Modal::Amend, w, cx);
        }
        if self.git.reviews.input().is_none() {
            return;
        }
        let sheet = &mut self.git.amend;
        sheet.generation += 1;
        let generation = sheet.generation;
        sheet.loading = true;
        sheet.checked = None;
        sheet.error = None;
        sheet.can_submit = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let repo = Repository::open(&root)?
                        .filter(|r| r.root == root)
                        .ok_or_else(|| {
                            std::io::Error::other(workbench_services::git::Issue::RepositoryMoved)
                        })?;
                    let review = repo.review_amend()?;
                    Ok::<_, std::io::Error>((repo, review))
                })
                .await;
            let check = this.update(cx, |s, cx| {
                let state = &mut s.git.amend;
                if state.generation != generation || s.modal != Some(Modal::Amend) {
                    return None;
                }
                cx.notify();
                match result {
                    Err(e) => {
                        state.error = Some(language::git_error(e));
                        state.loading = false;
                        None
                    }
                    Ok((repo, review)) => {
                        if state
                            .review
                            .as_ref()
                            .is_none_or(|(_, old)| old.head != review.head)
                        {
                            s.git
                                .reviews
                                .input()?
                                .set_query(tr("提交说明"), Some(&review.message));
                            state.include = review.staged;
                        } else if !review.staged {
                            state.include = false;
                        }
                        Git::display_in(s.git.reviews.diff()?, &review.diff);
                        state.review = Some((repo.clone(), review.clone()));
                        Some((repo, review))
                    }
                }
            });
            let Ok(Some((repo, review))) = check else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { repo.check_publication(&review) })
                .await;
            let _ = this.update(cx, |s, cx| {
                let state = &mut s.git.amend;
                if state.generation != generation || s.modal != Some(Modal::Amend) {
                    return;
                }
                state.loading = false;
                match result {
                    Ok(n) => state.checked = Some(n),
                    Err(e) => state.error = Some(language::git_error(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn submit_amend(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let sheet = &self.git.amend;
        let Some(input) = self.git.reviews.input() else {
            return;
        };
        let Some((message, _)) = input.query() else {
            return;
        };
        if !sheet.valid(&message) || self.git.writing || self.modal != Some(Modal::Amend) {
            return;
        }
        let Some((repo, review)) = sheet.review.clone() else {
            return;
        };
        let include = sheet.include;
        input.query_enabled(false);
        self.git.writing = true;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.amend(&review, &message, include) })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.git.writing = false;
                match result {
                    Ok(()) => {
                        s.act(Op::Escape, w, cx);
                        s.git.notice = Some(tr("提交已修订").into());
                        s.refresh_git(cx);
                    }
                    Err(e) => {
                        if let Some(input) = s.git.reviews.input() {
                            input.query_enabled(true);
                        }
                        s.git.amend.error = Some(language::git_error(e));
                        s.git.amend.checked = None;
                        s.git.amend.can_submit = false;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn amend_sheet(&self, error: Option<Div>, cx: &Context<Self>) -> Div {
        let sheet = &self.git.amend;
        let busy = self.git.writing;
        let muted = theme::foreground(DIM);
        let mut head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .p(px(10.))
            .border_b_1()
            .border_color(theme::rule())
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(tr("修订上次提交")),
            );
        let mut body = div().flex().flex_col().flex_1().min_h_0();
        if let Some((_, review)) = &sheet.review
            && let Some(input) = self.git.reviews.input()
        {
            head = head.child(
                div()
                    .id("amend-head")
                    .min_w_0()
                    .text_color(muted)
                    .truncate()
                    .text_ellipsis_middle()
                    .tooltip(finder::path_help(review.head.clone()))
                    .child(format!("{} · {:.8}", review.branch, review.head)),
            );
            let message = div()
                .flex()
                .flex_col()
                .flex_none()
                .p(px(10.))
                .gap(px(6.))
                .border_b_1()
                .border_color(theme::rule())
                .child(div().text_color(muted).child(tr("提交说明")))
                .child(Git::message_box(input, input.field_height(), 7.))
                .when(review.staged, |d| {
                    d.child(
                        div()
                            .id("include-index")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .when(!busy, |d| {
                                d.cursor_pointer().on_click(
                                    cx.listener(|s, _, w, cx| s.act(Op::AmendInclude, w, cx)),
                                )
                            })
                            .when(busy, |d| d.opacity(0.45))
                            .child(chrome::icon(
                                if sheet.include {
                                    "checkmark.square.fill"
                                } else {
                                    "square"
                                },
                                if sheet.include {
                                    ghostty_host::system_accent()
                                } else {
                                    chrome::muted()
                                },
                                14,
                            ))
                            .child(tr("包含已暂存的改动")),
                    )
                });
            body = body.child(message);
            if sheet.include && review.staged {
                body = body
                    .when(review.truncated, |d| {
                        d.child(
                            div()
                                .text_color(muted)
                                .p(px(7.))
                                .child(tr("差异过大 · 预览已截断")),
                        )
                    })
                    .when_some(self.git.reviews.diff(), |d, diff| {
                        d.child(div().flex_1().min_h_0().child(diff.view.clone()))
                    });
            } else {
                body = body.child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(muted)
                        .child(tr("仅修改说明")),
                );
            }
        }
        let status = if busy {
            "正在验证并修订…"
        } else if sheet.loading {
            if sheet.review.is_some() {
                "正在检查远程仓库…"
            } else {
                "正在加载审查内容…"
            }
        } else {
            match sheet.checked {
                Some(0) => "本地仓库",
                Some(_) => "已检查远程仓库",
                None => "",
            }
        };
        let button = |id, label, enabled, op| {
            div()
                .id(id)
                .flex_none()
                .child(tr(label))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(|h| h.text_color(theme::foreground(MINT)))
                        .on_click(cx.listener(move |s, _, w, cx| s.act(op, w, cx)))
                })
                .when(!enabled, |d| d.opacity(0.4))
        };
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .border_t_1()
            .border_color(theme::rule())
            .p(px(10.))
            .gap(px(12.))
            .when(busy || sheet.loading, |d| {
                d.child(tools::task_progress(cx.reduce_motion()))
            })
            .child(
                div()
                    .flex_1()
                    .text_color(muted)
                    .truncate()
                    .child(tr(status)),
            )
            .when(sheet.error.is_some(), |d| {
                d.child(button(
                    "amend-refresh",
                    "刷新审查",
                    !busy && !sheet.loading,
                    Op::Amend,
                ))
            })
            .child(button("amend-cancel", "取消", !busy, Op::Escape))
            .child(button(
                "amend-submit",
                "修订提交",
                sheet.can_submit && !busy,
                Op::SubmitAmend,
            ));
        Self::panel()
            .size_full()
            .child(head)
            .child(body)
            .when_some(error, |d, error| {
                d.child(div().flex_none().p(px(8.)).child(error))
            })
            .child(footer)
    }
}
