use super::*;
use workbench_services::git::{Preparation, Revision, Switch};
#[derive(Default)]
pub(crate) struct Returning {
    pub entries: Vec<Revision>,
    pub selected: usize,
    pub staged: bool,
    pub index: bool,
    pub diff: Option<String>,
    pub(super) truncated: bool,
    pub error: Option<String>,
    pub loading: bool,
    generation: u64,
    viewed: std::collections::HashSet<String>,
}
impl Returning {
    pub(crate) fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.loading = false;
        self.diff = None;
        self.entries.clear();
    }
    fn ready(&self) -> bool {
        self.diff.is_some()
            && self
                .entries
                .get(self.selected)
                .is_some_and(|v| self.viewed.contains(&v.id))
    }
}

impl Workbench {
    pub(super) fn switch_and_offer(
        &mut self,
        repo: Arc<Repository>,
        review: Switch,
        prep: Preparation,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = if self.mode == Mode::Interactive {
            projects::store()
        } else {
            None
        };
        self.git.error = None;
        self.git.notice = None;
        self.git.writing = true;
        let checks = self.git.checked.clone();
        let listing = self.git.page == Page::Changes;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    repo.switch(&review, prep)?;
                    let current = Repository::open(&repo.root)?
                        .ok_or_else(|| std::io::Error::other("无法重新打开仓库"))?;
                    let entries = if current.root == repo.root
                        && current.status.branch != review.status.branch
                    {
                        let ids = store
                            .map(|db| db.restored_stashes(&repo.root))
                            .transpose()?
                            .unwrap_or_default();
                        current.returning(&ids)?
                    } else {
                        vec![]
                    };
                    // A write blocks checkbox changes. Prepare the post-switch
                    // review before handing its snapshot back to the UI.
                    let checks = changes::retained(checks, &current.status.changes);
                    let list = if listing && !entries.is_empty() {
                        changes::List::build(&current.status.changes, &checks)
                    } else {
                        changes::List::default()
                    };
                    Ok::<_, std::io::Error>((current, entries, checks, list))
                })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.git.writing = false;
                s.refresh_tree(cx);
                match result {
                    Err(e) => {
                        s.reload_after_failure(e, cx);
                        s.git.board.selected = None;
                    }
                    Ok((current, entries, checks, list)) => {
                        s.git.notice = Some(tr("完成").into());
                        s.git.checked = checks;
                        s.git.checked_revision += 1;
                        s.git.list = list;
                        if entries.is_empty() || s.modal.is_some() {
                            s.refresh_git(cx);
                        } else {
                            s.git.repo = Some(Arc::new(current));
                            let generation = s.git.returning.generation + 1;
                            s.git.returning = Returning {
                                entries,
                                index: true,
                                generation,
                                ..Default::default()
                            };
                            s.present_review(Modal::Returning, w, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn preview_returning(&mut self, index: usize, staged: bool, cx: &mut Context<Self>) {
        if self.git.writing || self.modal != Some(Modal::Returning) {
            return;
        }
        let state = &mut self.git.returning;
        let Some((repo, entry)) = self.git.repo.clone().zip(state.entries.get(index).cloned())
        else {
            return;
        };
        state.selected = index;
        state.staged = staged;
        state.error = None;
        state.diff = None;
        state.truncated = false;
        state.loading = true;
        state.generation += 1;
        let generation = state.generation;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.stash_preview(&entry, staged) })
                .await;
            let _ = this.update(cx, |s, cx| {
                let state = &mut s.git.returning;
                if generation != state.generation || s.modal != Some(Modal::Returning) {
                    return;
                }
                state.loading = false;
                match result {
                    Ok(diff) => {
                        let Some(view) = s.git.reviews.diff() else {
                            return;
                        };
                        Git::display_in(view, &diff.text);
                        state.truncated = diff.truncated;
                        state.diff = Some(diff.text);
                        if !staged {
                            state.viewed.insert(state.entries[index].id.clone());
                        }
                    }
                    Err(e) => state.error = Some(language::git_error(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn apply_returning(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &self.git.returning;
        if self.git.writing
            || self.git.loading
            || !state.ready()
            || self.modal != Some(Modal::Returning)
        {
            return;
        }
        if self.unsaved() {
            self.git.returning.error = Some("有未保存的文件，请稍后再恢复。".into());
            cx.notify();
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let stash = state.entries[state.selected].clone();
        let index = state.index;
        let store = if self.mode == Mode::Interactive {
            projects::store()
        } else {
            None
        };
        self.git.writing = true;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    repo.apply_returning(&stash, index)?;
                    Ok::<_, std::io::Error>(
                        store.and_then(|db| db.record_stash(&repo.root, stash.id).err()),
                    )
                })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.git.writing = false;
                match result {
                    Ok(warning) => {
                        s.notice = warning.map_or_else(
                            || "已恢复，Stash 条目仍保留".into(),
                            |e| format!("已恢复，但无法保存恢复记录。{e}"),
                        );
                        s.act(Op::Escape, w, cx);
                    }
                    Err(e) => s.git.returning.error = Some(language::git_error(e)),
                }
                s.refresh_tree(cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn returning_sheet(&self, error: Option<Div>, cx: &Context<Self>) -> Div {
        let state = &self.git.returning;
        let busy = self.git.writing;
        let branch = self
            .git
            .repo
            .as_ref()
            .and_then(|r| r.status.branch.as_deref())
            .unwrap_or("HEAD");
        let choices = if state.entries.len() > 1 {
            self.git_picker(Pick::Stash, "Stash", cx)
        } else {
            div()
                .line_clamp(2)
                .text_color(theme::foreground(DIM))
                .child(
                    state
                        .entries
                        .first()
                        .map(|r| r.subject.clone())
                        .unwrap_or_default(),
                )
        };

        let disabled = |label| div().opacity(0.4).child(tr(label));
        let segment = |id, label, staged| {
            div()
                .control_id(id)
                .role(Role::Button)
                .aria_label(tr(label))
                .aria_selected(state.staged == staged)
                .flex_1()
                .flex()
                .justify_center()
                .py(px(3.))
                .rounded(px(5.))
                .child(tr(label))
                .when(state.staged == staged, |d| {
                    d.bg(theme::surface(PANEL)).shadow_sm()
                })
                .when(!busy, |d| {
                    d.cursor_pointer().on_click(
                        cx.listener(move |s, _, w, cx| s.act(Op::ReturnDiff(staged), w, cx)),
                    )
                })
        };
        let mut diff = div()
            .flex_1()
            .min_h_0()
            .flex()
            .justify_center()
            .items_center()
            .bg(theme::foreground(INK).opacity(0.05))
            .text_color(theme::foreground(DIM));
        diff = match state.diff.as_deref() {
            None if state.loading => diff.child(tr("正在加载差异…")),
            None => diff,
            Some("") => diff.child(tr(if state.staged {
                "没有已暂存的改动。"
            } else {
                "没有可显示的差异。"
            })),
            Some(_) => diff.when_some(self.git.reviews.diff(), |d, pane| {
                d.child(div().size_full().child(pane.view.clone()))
            }),
        };
        let index = if state.index {
            "☑ 恢复原暂存状态"
        } else {
            "☐ 恢复原暂存状态"
        };
        let footer = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .when(busy, |d| {
                d.child(disabled(index))
                    .child(div().flex_1())
                    .child(disabled("稍后"))
                    .child(disabled("正在恢复…"))
            })
            .when(!busy, |d| {
                d.child(self.button("return-index", index, state.index, Op::ReturnIndex, cx))
                    .child(div().flex_1())
                    .child(self.button("return-later", "稍后", false, Op::Escape, cx))
                    .when(state.ready() && !self.git.loading, |d| {
                        d.child(self.button("return-apply", "恢复储藏", true, Op::Confirm, cx))
                    })
                    .when(!state.ready() || self.git.loading, |d| {
                        d.child(disabled("恢复储藏"))
                    })
            });
        Self::panel()
            .size_full()
            .p(px(16.))
            .gap(px(11.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("{} 的储藏改动").replacen("{}", branch, 1)),
            )
            .child(choices)
            .child(
                div()
                    .flex()
                    .gap(px(9.))
                    .items_center()
                    .child(tr("差异"))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .p(px(2.))
                            .rounded(px(6.))
                            .bg(theme::foreground(INK).opacity(0.08))
                            .child(segment("return-all", "全部改动", false))
                            .child(segment("return-staged", "原先已暂存", true)),
                    ),
            )
            .child(diff)
            .when(state.truncated && state.diff.is_some(), |d| {
                d.child(
                    div()
                        .text_color(theme::foreground(DIM))
                        .child(tr("仅显示差异的前一部分。")),
                )
            })
            .when_some(error, |d, e| d.child(e))
            .child(footer)
    }
}
