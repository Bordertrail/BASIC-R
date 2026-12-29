#[cfg(debug_assertions)]
mod probe;
use super::*;
use std::collections::HashMap;
use workbench_services::git::{Status, Worktree, file::ReadToken};

#[derive(Default)]
pub(crate) struct Trees {
    scroll: ScrollHandle,
    pub entries: Vec<Worktree>,
    pub selected: Option<PathBuf>,
    pub status: Option<Arc<Status>>,
    statuses: HashMap<PathBuf, Arc<Status>>,
    reading: Option<ReadToken>,
    listing: bool,
    opening: bool,
    error: Option<String>,
    error_label: selectable::Label,
    path_label: selectable::Label,
    oid_label: selectable::Label,
}
impl Drop for Trees {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl Trees {
    fn selected(&self) -> Option<&Worktree> {
        self.entries
            .iter()
            .find(|t| Some(&t.directory) == self.selected.as_ref())
    }
    pub(super) fn cancel(&mut self) {
        if let Some(token) = self.reading.take() {
            token.cancel();
        }
        self.listing = false;
        self.opening = false;
    }
    fn request(&mut self) -> ReadToken {
        let token = ReadToken::default();
        self.reading = Some(token.clone());
        token
    }
}
fn branch(tree: &Worktree) -> String {
    tree.branch.clone().unwrap_or_else(|| {
        tr(if tree.bare {
            "裸仓库"
        } else {
            "分离的 HEAD"
        })
        .into()
    })
}

impl Workbench {
    pub(super) fn load_worktrees(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let generation = self.git.begin();
        let trees = &mut self.git.trees;
        trees.status = None;
        trees.statuses.clear();
        trees
            .statuses
            .insert(repo.root.clone(), Arc::new(repo.status.clone()));
        trees.error = None;
        trees.listing = true;
        let token = trees.request();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.worktrees_with(&token).map(|v| (v, repo)) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.git.generation {
                    return;
                }
                s.git.loading = false;
                let trees = &mut s.git.trees;
                trees.reading = None;
                trees.listing = false;
                match result {
                    Ok((entries, repo)) => {
                        let index = entries
                            .iter()
                            .position(|t| Some(&t.directory) == trees.selected.as_ref())
                            .or_else(|| entries.iter().position(|t| t.directory == repo.root))
                            .unwrap_or_default();
                        trees.entries = entries;
                        if trees.entries.is_empty() {
                            trees.selected = None;
                        } else {
                            s.select_worktree(index, cx);
                        }
                    }
                    Err(e) => trees.error = Some(language::git_error(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn select_worktree(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.git.page != Page::Worktrees || self.git.trees.listing {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let Some(tree) = self.git.trees.entries.get(index).cloned() else {
            return;
        };
        let generation = self.git.begin();
        let trees = &mut self.git.trees;
        trees.scroll.scroll_to_item(index);
        trees.selected = Some(tree.directory.clone());
        trees.status = trees.statuses.get(&tree.directory).cloned();
        cx.notify();
        if trees.status.is_some() || !tree.available {
            self.git.loading = false;
            return;
        }
        let token = trees.request();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    repo.worktree_status_with(&tree, &token)
                        .map(|status| (tree.directory, Arc::new(status)))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.git.generation {
                    return;
                }
                s.git.loading = false;
                let trees = &mut s.git.trees;
                trees.reading = None;
                if let Ok((path, status)) = result {
                    trees.statuses.insert(path, status.clone());
                    trees.status = Some(status);
                }
                // A failed status read is local to this inspector. Selecting it
                // again retries the read without discarding the rest of the list.
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn open_worktree(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.writing
            || self.git.trees.opening
            || self.git.trees.listing
            || self.git.page != Page::Worktrees
            || !self.git.visible
            || self.modal.is_some()
        {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let Some(tree) = self
            .git
            .trees
            .selected()
            .filter(|t| t.available && t.directory != repo.root)
            .cloned()
        else {
            return;
        };
        let generation = self.git.begin();
        let token = self.git.trees.request();
        self.git.trees.opening = true;
        self.git.trees.error = None;
        let mode = if self.mode == Mode::Interactive {
            Mode::Interactive
        } else {
            Mode::Secondary
        };
        let state = (mode == Mode::Interactive).then(projects::store).flatten();
        let engine = self.engine.clone();
        let path = tree.directory.clone();
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let safety = token.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    repo.validate_worktree(&tree, &token)?;
                    let session =
                        Session::open(Some(tree.directory.clone()), PathBuf::new(), state)?;
                    if session.root != tree.directory || token.cancelled() {
                        return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
                    }
                    Ok(session.prepare(mode == Mode::Interactive, None))
                })
                .await;
            let mut current = false;
            crate::sheet::update_origin(&this, cx, |s, _, cx| {
                if generation != s.git.generation {
                    return;
                }
                current = s.git.visible
                    && s.git.page == Page::Worktrees
                    && s.modal.is_none()
                    && !safety.cancelled();
                if !current {
                    s.git.trees.cancel();
                    s.git.loading = false;
                    cx.notify();
                }
            });
            if !current {
                return;
            }
            let opened = match result {
                Ok(session) => projects::launch(session, engine, mode, cx).await.is_ok(),
                Err(_) => false,
            };
            crate::sheet::update_origin(&this, cx, |s, _, cx| {
                if generation != s.git.generation {
                    return;
                }
                s.git.trees.reading = None;
                s.git.trees.opening = false;
                s.git.loading = false;
                if !opened {
                    let trees = &mut s.git.trees;
                    trees.error =
                        Some(tr("无法打开 {}。").replace("{}", &path.display().to_string()));
                    // The selectable error takes height away from the list.
                    if let Some(index) = trees
                        .entries
                        .iter()
                        .position(|entry| entry.directory == path)
                    {
                        trees.scroll.scroll_to_item(index);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn worktree_page(
        &self,
        page: Div,
        repo: &Repository,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let trees = &self.git.trees;
        let split = &self.git.split;
        let left = if split.compact() {
            split.width
        } else {
            split.left(Page::Worktrees)
        };
        let width = if split.compact() {
            split.width
        } else {
            split.width - left - PANE_SPACING
        } - 24.;
        let muted = theme::foreground(DIM);
        let mut list = div()
            .id("worktrees")
            .git_scroll_area(tr("工作树"))
            .line_height(px(fonts::interface_height(cx)))
            .track_scroll(&trees.scroll)
            .track_focus(&self.git_list_focus)
            .on_key_down(cx.listener(Self::git_list_key))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(6.));
        let mut sidebar = Self::panel();
        if let Some(error) = &trees.error {
            sidebar = sidebar.child(div().p(px(6.)).child(selectable::text(
                trees.error_label.mount(&self.engine, w, cx),
                error,
                left - 12.,
                theme::foreground(INK),
                theme::surface(PANEL),
                94.,
            )));
        }
        if trees.listing {
            sidebar = sidebar.child(
                div()
                    .p(px(6.))
                    .child(tools::task_progress(cx.reduce_motion())),
            );
        }
        for (i, t) in trees.entries.iter().enumerate() {
            let directory = t.directory.clone();
            list = list.child(
                div()
                    .id(("tree-row", i))
                    .git_scroll_row(
                        format!("{}  {}", branch(t), t.directory.display()),
                        trees.selected.as_ref() == Some(&t.directory),
                    )
                    .when(t.directory == repo.root, |d| {
                        d.aria_description(if language::english_enabled() {
                            "Current worktree"
                        } else {
                            "当前工作树"
                        })
                    })
                    .native_help(t.directory.display().to_string())
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .mb(px(2.))
                    .p(px(6.))
                    .cursor_pointer()
                    .when(trees.selected.as_ref() == Some(&t.directory), |d| {
                        d.bg(theme::foreground(INK).opacity(0.13))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .when(t.directory == repo.root, |d| {
                                d.child(div().flex_none().child("❯"))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .child(branch(t)),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(muted)
                            .child(projects::name(&t.directory)),
                    )
                    .on_git_press(&self.git, cx, move |s, w, cx| {
                        if s.git.trees.listing
                            || s.git
                                .trees
                                .entries
                                .get(i)
                                .is_none_or(|tree| tree.directory != directory)
                        {
                            return;
                        }
                        s.focus_git_list(w, cx);
                        s.git.split.detail = true;
                        s.select_worktree(i, cx);
                    }),
            );
        }
        let mut right = Self::panel().line_height(px(fonts::interface_height(cx)));
        if let Some(t) = trees.selected() {
            let mut body = div()
                .id("worktree-detail")
                .flex()
                .flex_col()
                .gap(px(9.))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(12.));
            let mut bar = div().flex().items_center().gap(px(8.)).flex_none().child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .font_weight(FontWeight::MEDIUM)
                    .child(branch(t)),
            );
            if t.directory == repo.root {
                bar = bar.child(div().flex_none().text_color(muted).child(tr("当前工作树")));
            } else if t.available {
                let disabled = trees.opening || trees.listing;
                let title = if language::english_enabled() {
                    "Open Workspace"
                } else {
                    "打开工作区"
                };
                bar = bar.child(
                    div()
                        .id("open-tree")
                        .flex_none()
                        .child(title)
                        .when(disabled, |d| d.opacity(0.45))
                        .when(!disabled, |d| {
                            d.cursor_pointer()
                                .on_click(cx.listener(|s, _, w, cx| s.open_worktree(w, cx)))
                        }),
                );
            }
            body = body.child(bar).child(selectable::text(
                trees.path_label.mount(&self.engine, w, cx),
                &t.directory.display().to_string(),
                width,
                theme::surface(PANEL).blend(muted),
                theme::surface(PANEL),
                f32::MAX,
            ));
            if let Some(id) = &t.oid {
                body = body.child(selectable::text(
                    trees.oid_label.mount(&self.engine, w, cx),
                    &id.chars().take(12).collect::<String>(),
                    width,
                    theme::foreground(INK),
                    theme::surface(PANEL),
                    f32::MAX,
                ));
            }
            let hint = |label| div().text_color(muted).child(tr(label));
            if t.locked {
                body = body.child(hint("已锁定"));
            }
            if !t.available {
                body = body.child(hint("工作树目录不可用"));
            } else if let Some(status) = &trees.status {
                if status.is_clean() {
                    body = body.child(tr("工作区无改动"));
                } else {
                    let [staged, modified, untracked, conflicts] = status.counts();
                    let (first, second) = if language::english_enabled() {
                        (
                            format!("Staged {staged} · Modified {modified}"),
                            format!("Untracked {untracked} · Conflicts {conflicts}"),
                        )
                    } else {
                        (
                            format!("已暂存 {staged} · 已修改 {modified}"),
                            format!("未跟踪 {untracked} · 冲突 {conflicts}"),
                        )
                    };
                    body = body.child(first).child(second);
                }
            } else if self.git.loading {
                body = body.child(tools::task_progress(cx.reduce_motion()));
            } else {
                body = body.child(hint("无法读取工作树状态"));
            }
            right = right.child(body);
        } else {
            right = right.child(div().m_auto().text_color(muted).child(tr("请选择工作树")));
        }
        self.git_split(
            page,
            sidebar.child(self.git_list_viewport(list, w)),
            right,
            trees.selected().is_some(),
            cx,
        )
    }
}
