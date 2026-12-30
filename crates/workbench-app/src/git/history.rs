#[cfg(debug_assertions)]
mod probe;
use super::*;
pub(crate) use workbench_services::git::RevisionAction;
use workbench_services::git::{History, Revision, Run, file::ReadToken};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Page {
    Board,
    Refs,
    Changes,
    History,
    Stash,
    Sync,
    Worktrees,
}
impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Self::Refs => "分支与标签",
            Self::Board => "分支",
            Self::Changes => "改动",
            Self::History => "历史",
            Self::Sync => "同步",
            Self::Worktrees => "工作树",
            Self::Stash => "储藏",
        }
    }
}
pub(crate) struct Timeline {
    pub field: Pane,
    pub data: History,
    rows: Rows,
    scroll: UniformListScrollHandle,
    pub query: String,
    limit: usize,
    pub selected: Option<usize>,
    commit_id: Option<String>,
    stash_id: Option<String>,
    pub paths: Vec<String>,
    pub file: Option<usize>,
    pub diff: String,
    truncated: bool,
    pub(super) hash: selectable::Label,
    pub(super) references: selectable::Label,
    pub untracked: bool,
    pending: Option<std::time::Instant>,
    reading: Option<ReadToken>,
    preview: Option<ReadToken>,
    error: Option<String>,
    error_label: selectable::Label,
    preview_error: bool,
}
impl Drop for Timeline {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl Timeline {
    pub(crate) fn searching(&self) -> bool {
        self.reading.is_some() || self.pending.is_some()
    }
    pub(super) fn cancel_search(&mut self) -> bool {
        self.pending = None;
        if let Some(t) = self.reading.take() {
            t.cancel();
            return true;
        }
        false
    }
    pub(super) fn cancel_preview(&mut self) -> bool {
        if let Some(t) = self.preview.take() {
            t.cancel();
            return true;
        }
        false
    }
    pub(super) fn cancel(&mut self) -> bool {
        let reading = self.cancel_search();
        self.cancel_preview() || reading
    }
    pub(super) fn clear_rows(&mut self) {
        self.cancel();
        self.data = History::default();
        self.rows = Rows::default();
        self.error = None;
        self.preview_error = false;
        self.selected = None;
        self.paths = Vec::new();
        self.file = None;
        self.diff = String::new();
        self.truncated = false;
    }
    pub(super) fn reset(&mut self) {
        self.clear_rows();
        self.field.set_query(tr("搜索提交"), Some(""));
        self.query.clear();
        self.limit = 100;
        self.commit_id = None;
        self.stash_id = None;
        self.untracked = false;
    }
    pub fn new(field: Pane) -> Self {
        field.plain_field();
        field.initial_query(tr("搜索提交"));
        Self {
            field,
            data: History::default(),
            rows: Rows::default(),
            scroll: Default::default(),
            query: String::new(),
            limit: 100,
            selected: None,
            commit_id: None,
            stash_id: None,
            paths: vec![],
            file: None,
            diff: String::new(),
            hash: Default::default(),
            references: Default::default(),
            truncated: false,
            untracked: false,
            pending: None,
            reading: None,
            preview: None,
            error: None,
            error_label: Default::default(),
            preview_error: false,
        }
    }
    pub fn current(&self) -> Option<&Revision> {
        self.data.entries.get(self.selected?)
    }
}
#[derive(Default)]
struct Rows {
    lines: Vec<(usize, Option<usize>)>,
    columns: usize,
}
impl Rows {
    fn visible_columns(&self, width: f32, cell: f32, query: &str) -> usize {
        if History::query(query).is_empty() {
            self.columns
                .min(((width * 0.33 / cell.max(1.)) as usize).max(3))
        } else {
            0
        }
    }
    fn index(data: &History) -> Self {
        let mut rows = Self::default();
        for (i, rev) in data.entries.iter().enumerate() {
            for (j, line) in rev.graph.iter().enumerate() {
                rows.columns = rows
                    .columns
                    .max(line.iter().map(|r| r.text.chars().count()).sum());
                if j + 1 < rev.graph.len() {
                    rows.lines.push((i, Some(j)));
                }
            }
            rows.lines.push((i, None));
        }
        rows
    }
}
fn badge(refs: &str) -> String {
    let mut parts = refs.split(", ");
    let first = parts.next().unwrap_or_default();
    let name = first
        .strip_prefix("HEAD -> ")
        .or_else(|| first.strip_prefix("tag: "))
        .unwrap_or(first);
    match parts.count() {
        0 => name.to_owned(),
        n => format!("{name} +{n}"),
    }
}
#[derive(Clone, Copy)]
struct Geometry {
    colors: [Rgba; 6],
    cell: f32,
    height: f32,
    columns: usize,
}
impl Geometry {
    fn graph_line(&self, runs: &[Run]) -> Div {
        let mut line = div()
            .flex()
            .items_center()
            .flex_none()
            .w(px(self.cell * self.columns as f32))
            .h(px(self.height))
            .overflow_hidden();
        let clipped = runs.iter().map(|r| r.text.chars().count()).sum::<usize>() > self.columns;
        let mut remaining = self.columns.saturating_sub(usize::from(clipped));
        for run in runs {
            if remaining == 0 {
                break;
            }
            let color = run
                .lane
                .map(|i| self.colors[i])
                .unwrap_or_else(|| theme::foreground(INK));
            let text = run.text.chars().take(remaining).collect::<String>();
            remaining -= text.chars().count();
            line = line.child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_color(color)
                    .child(text),
            );
        }
        line.when(clipped, |d| d.child("…"))
    }
}
impl Workbench {
    pub(crate) fn switch_page(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.writing {
            return;
        }
        if self.modal == Some(Modal::GitPages) {
            self.act(Op::Escape, w, cx);
        }
        if self.git.page == page {
            return;
        }
        self.git.board.switch_page(self.git.page, page);
        self.git.page = page;
        self.git.split.detail = false;
        self.git.timeline.clear_rows();
        self.git
            .timeline
            .field
            .set_query(tr("搜索提交"), Some(&self.git.timeline.query));
        self.focus_page_target(self.git_list_focus.clone(), w, cx);
        self.refresh_git(cx);
    }
    pub(crate) fn poll_history(&mut self, cx: &mut Context<Self>) {
        if !self.git.visible || self.git.writing {
            return;
        }
        if self.modal.is_some() || self.git.page != Page::History {
            return;
        }
        let t = &mut self.git.timeline;
        let Some((value, cmd)) = t.field.query() else {
            return;
        };
        if cmd == 3 {
            t.field.set_query(tr("搜索提交"), Some(""));
            return;
        }
        if value != t.query {
            t.cancel_search();
            t.error = None;
            t.query = value;
            t.limit = 100;
            t.pending = Some(std::time::Instant::now());
            cx.notify();
        }
        if t.pending.is_some_and(|started| {
            History::query(&t.query).is_empty() || started.elapsed() >= Duration::from_millis(180)
        }) && self.git.repo.is_some()
        {
            self.start_history(cx);
        }
    }
    pub(crate) fn more_history(&mut self, cx: &mut Context<Self>) {
        if self.git.writing
            || self.git.page != Page::History
            || !self.git.timeline.data.more
            || self.git.timeline.searching()
        {
            return;
        }
        self.git.timeline.limit += 100;
        self.load_history(cx);
    }
    pub(crate) fn load_history(&mut self, cx: &mut Context<Self>) {
        let t = &mut self.git.timeline;
        t.cancel_search();
        t.error = None;
        if self.git.page == Page::History && !History::query(&t.query).is_empty() {
            t.pending = Some(std::time::Instant::now());
            cx.notify();
            return;
        }
        self.start_history(cx);
    }
    fn start_history(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let stash = self.git.page == Page::Stash;
        if stash {
            self.git.begin();
        }
        let t = &mut self.git.timeline;
        t.cancel_search();
        t.error = None;
        let query = t.query.clone();
        let limit = t.limit;
        // A search and the selected commit's preview have independent
        // lifetimes. A preview completing must never cancel a newer search.
        let token = ReadToken::default();
        t.reading = Some(token.clone());
        let reader = token.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if stash {
                        repo.stashes_with(Some(&reader))
                    } else {
                        repo.history_with(&query, limit, &reader)
                    }
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if token.cancelled() {
                    return;
                }
                if stash {
                    s.git.loading = false;
                }
                let t = &mut s.git.timeline;
                t.reading = None;
                if s.git.writing {
                    return;
                }
                match result {
                    Ok(data) => {
                        let previous = if stash { &t.stash_id } else { &t.commit_id };
                        let index = data
                            .entries
                            .iter()
                            .position(|r| Some(&r.id) == previous.as_ref());
                        let file = index.and(t.file);
                        t.rows = Rows::index(&data);
                        t.data = data;
                        if t.data.entries.is_empty() {
                            if stash {
                                t.stash_id = None;
                            } else {
                                t.commit_id = None;
                            }
                            t.clear_rows();
                            s.git.generation += 1;
                            s.git.loading = false;
                            s.git.view.load("");
                        } else {
                            s.select_revision(index.unwrap_or(0), file, cx);
                        }
                    }
                    Err(error) if stash => {
                        t.clear_rows();
                        s.git.error = Some(language::git_error(error));
                    }
                    Err(error) => t.error = Some(language::git_error(error)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn select_revision(
        &mut self,
        index: usize,
        file: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if self.git.writing {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let Some(rev) = self.git.timeline.data.entries.get(index).cloned() else {
            return;
        };
        // Pin the literal path, not its row number. A second read may have
        // different rename detection or ordering after the user changes config.
        let path = file.and_then(|i| self.git.timeline.paths.get(i).cloned());
        let generation = self.git.begin_preview();
        let t = &mut self.git.timeline;
        let token = ReadToken::default();
        t.preview = Some(token.clone());
        t.preview_error = false;
        if t.selected != Some(index) {
            let pos = t
                .rows
                .lines
                .partition_point(|&(i, _)| i <= index)
                .saturating_sub(1);
            t.scroll.scroll_to_item(pos, ScrollStrategy::Nearest);
        }
        t.selected = Some(index);
        if rev.stash.is_some() {
            t.stash_id = Some(rev.id.clone());
        } else {
            t.commit_id = Some(rev.id.clone());
        }
        t.diff.clear();
        t.file = file;
        t.paths.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let paths = repo.revision_paths_with(&rev, Some(&token))?;
                    let file = path.and_then(|p| paths.iter().position(|name| name == &p));
                    let diff = repo.revision_preview_with(
                        &rev,
                        file.map(|i| paths[i].as_str()),
                        Some(&token),
                    )?;
                    Ok::<_, std::io::Error>((paths, file, diff))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.git.generation {
                    return;
                }
                s.git.loading = false;
                s.git.timeline.preview = None;
                match result {
                    Ok((paths, file, diff)) => {
                        s.git.timeline.paths = paths;
                        s.git.timeline.file = file;
                        s.git.timeline.truncated = diff.truncated;
                        s.git.timeline.diff = diff.text;
                        s.git.display(&s.git.timeline.diff);
                    }
                    Err(error) => {
                        s.git.timeline.preview_error = true;
                        s.git.view.load(&language::git_error(error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn revision_action(
        &mut self,
        action: RevisionAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.git.loading || self.git.writing || !self.git.visible || self.modal.is_some() {
            return;
        }
        let Some(rev) = self.git.timeline.current().cloned() else {
            return;
        };
        let title = match (action, self.git.page, &rev.stash) {
            (RevisionAction::Apply, Page::Stash, Some(_)) => {
                self.prepare_tree_change(leave::Change::Revision(rev, action), w, cx);
                return;
            }
            (RevisionAction::Drop, Page::Stash, Some(name)) => tr("删除 {}？").replace("{}", name),
            (RevisionAction::Pick, Page::History, None) => tr("拣选此提交？").into(),
            (RevisionAction::Revert, Page::History, None) => tr("回退此提交？").into(),
            _ => return,
        };
        if self.begin_git_prompt(w, &title, &rev.subject, action == RevisionAction::Drop, cx) {
            self.open_modal(
                Modal::Revision(action, Box::new(rev), self.git.generation),
                w,
                cx,
            );
        }
    }
    pub(crate) fn git_prompt_open(&self) -> bool {
        matches!(
            self.modal,
            Some(Modal::Revision(..) | Modal::Ref(RefOp::Merge | RefOp::Delete | RefOp::RemoveTag))
        )
    }
    pub(crate) fn confirm_revision(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use ghostty_host::titles::{self, ClosePrompt};
        match self.modal.as_ref() {
            Some(Modal::Revision(action, rev, generation)) => {
                if titles::close_prompt(w, ClosePrompt::Poll) != Some(true) {
                    return;
                }
                let (action, rev, generation) = (*action, rev.as_ref().clone(), *generation);
                self.act(Op::Escape, w, cx);
                if self.git.generation != generation
                    || self.git.timeline.current() != Some(&rev)
                    || self.git.writing
                    || self.git.loading
                {
                    self.stale_git_prompt(cx);
                    return;
                }
                if action == RevisionAction::Drop {
                    if let Some(repo) = self.git.repo.clone() {
                        self.git_mutation(cx, move || repo.apply_revision(&rev, action));
                    }
                } else {
                    self.prepare_tree_change(leave::Change::Revision(rev, action), w, cx);
                }
            }
            Some(Modal::Stash) if !self.git.writing && !self.git.loading => {
                let Some((msg, _)) = self.form_values().filter(|(v, _)| !v.is_empty()) else {
                    return;
                };
                let untracked = self.git.timeline.untracked;
                self.act(Op::Escape, w, cx);
                self.prepare_tree_change(leave::Change::Stash(msg, untracked), w, cx);
            }
            _ => {}
        }
    }
    pub(super) fn git_control(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        op: Op,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .control_id(id)
            .role(Role::Button)
            .aria_label(tr(label))
            .flex_none()
            .child(tr(label))
            .when(!enabled, |d| d.opacity(0.45))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|d| d.opacity(0.75))
                    .on_click(cx.listener(move |s, _, w, cx| s.act(op, w, cx)))
            })
    }
    pub(super) fn revision_body(
        &self,
        detail: Div,
        text: &str,
        truncated: bool,
        cx: &Context<Self>,
    ) -> Div {
        if text.is_empty() {
            let center = div().m_auto().text_color(theme::foreground(DIM));
            return detail.child(if self.git.loading {
                center.child(tools::task_progress(cx.reduce_motion()))
            } else {
                center.child(tr("没有差异"))
            });
        }
        detail
            .when(truncated, |d| {
                d.child(
                    div()
                        .p(px(5.))
                        .text_color(theme::foreground(DIM))
                        .child(tr("差异过大 · 预览已截断")),
                )
            })
            .child(div().flex().px(px(9.)).py(px(5.)).child(self.git_control(
                "git-collect",
                "将差异加入 Codex 上下文",
                true,
                Op::CollectDiff,
                cx,
            )))
            .child(div().flex_1().min_h_0().child(self.git.view.view.clone()))
    }
    fn activate_revision_row(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.writing
            || self.modal.is_some()
            || !self.git.visible
            || !matches!(self.git.page, Page::History | Page::Stash)
            || (self.git.page == Page::Stash && self.git.timeline.searching())
        {
            return;
        }
        self.focus_git_list(w, cx);
        self.git.split.detail = true;
        self.select_revision(index, None, cx);
    }

    pub(crate) fn history_page(&self, page: Div, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let g = &self.git;
        let t = &g.timeline;
        let stash = g.page == Page::Stash;
        let mut left = div().flex().flex_col();
        let width = if g.split.compact() {
            g.split.width
        } else {
            g.split.left(g.page)
        };
        let field = div()
            .line_height(px(fonts::interface_height(cx)))
            .flex()
            .items_center()
            .flex_none()
            .border_b_1()
            .border_color(theme::rule());
        if stash {
            left = left.child(field.p(px(8.)).child(self.git_control(
                "stash-create",
                "创建储藏",
                !g.writing && !g.loading,
                Op::SaveStash,
                cx,
            )));
        } else {
            t.field
                .message_background(u32::from(theme::surface(PANEL)) >> 8);
            left = left.child(
                field
                    .gap(px(6.))
                    .px(px(6.))
                    // The native text view already includes 3pt at each edge.
                    .py(px(3.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(t.field.field_height()))
                            .child(t.field.view.clone()),
                    )
                    .when(!t.query.is_empty(), |d| {
                        d.child(
                            div()
                                .control_id("clear-query")
                                .cursor_pointer()
                                .child(chrome::icon("xmark.circle", chrome::muted(), 13))
                                .tooltip(finder::help("清除提交搜索"))
                                .on_click(
                                    cx.listener(|s, _, w, cx| s.act(Op::ClearHistory, w, cx)),
                                ),
                        )
                    })
                    .when(t.searching(), |d| {
                        d.child(
                            div()
                                .id("history-progress")
                                .child(tools::task_progress(cx.reduce_motion())),
                        )
                    }),
            );
        }
        // ProjectGitList pads the scrolling content, not the viewport.
        let inset = px(if stash { 8. } else { 4. });
        let mut list = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(inset)
            .when(t.data.entries.is_empty(), |d| d.py(inset));
        if let Some(error) = t.error.as_deref().filter(|_| !stash) {
            list = list.child(div().id("history-error").flex_none().p(px(6.)).child(
                selectable::text(
                    t.error_label.mount(&self.engine, w, cx),
                    error,
                    width - 20.,
                    self.git_removed(),
                    theme::surface(PANEL),
                    150.,
                ),
            ));
        }
        if !t.data.entries.is_empty() {
            let (cell, line_height) = self.source.editor_grid(14.);
            let cell = cell.max(1.);
            let geometry = Geometry {
                colors: self.engine.git_palette().map(|c| {
                    rgb(theme::current()
                        .map_or(c, |bg| workbench_services::appearance::readable(c, bg)))
                }),
                height: if stash {
                    (f32::from(cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13)) * 1.2)
                        .ceil()
                        + 10.
                } else {
                    (line_height + 2.).ceil().max(19.)
                },
                cell,
                columns: t.rows.visible_columns(width, cell, &t.query),
            };
            let count = if geometry.columns == 0 {
                t.data.entries.len()
            } else {
                t.rows.lines.len()
            } + usize::from(t.data.more);
            list = list.child(
                uniform_list(
                    "revisions",
                    count,
                    cx.processor(move |s, range: std::ops::Range<usize>, window, cx| {
                        let g = &s.git;
                        let t = &g.timeline;
                        range
                            .map(|row| {
                                let base = div()
                                    .w_full()
                                    .h(px(geometry.height))
                                    .flex()
                                    .items_center()
                                    .px(px(6.))
                                    .gap(px(7.));
                                let item = if geometry.columns == 0 {
                                    (row < t.data.entries.len()).then_some((row, None))
                                } else {
                                    t.rows.lines.get(row).copied()
                                };
                                let Some((i, connector)) = item else {
                                    return base
                                        .control_id("more-history")
                                        .role(Role::Button)
                                        .aria_label(tr("加载更多"))
                                        .aria_disabled(t.searching())
                                        .child(crate::tr("加载更多"))
                                        .when(t.searching(), |d| d.opacity(0.45))
                                        .when(!t.searching(), |d| {
                                            let view = cx.weak_entity();
                                            d.on_a11y_action(
                                                AccessibleAction::Click,
                                                move |_, _, cx| {
                                                    let _ = view.update(cx, |s, cx| {
                                                        if s.modal.is_none() && s.git.visible {
                                                            s.more_history(cx);
                                                        }
                                                    });
                                                },
                                            )
                                            .cursor_pointer()
                                            .on_click(cx.listener(|s, _, _, cx| s.more_history(cx)))
                                        })
                                        .into_any_element();
                                };
                                let rev = &t.data.entries[i];
                                if let Some(j) = connector {
                                    return base
                                        .child(geometry.graph_line(&rev.graph[j]))
                                        .into_any_element();
                                }
                                let subject = if rev.subject.is_empty() {
                                    crate::tr("（无标题）")
                                } else {
                                    &rev.subject
                                };
                                let refs = rev.refs.replace(" -> ", " → ");
                                let help = format!(
                                    "{}  {}  {}",
                                    &rev.id[..12],
                                    rev.author,
                                    rev.date.chars().take(10).collect::<String>()
                                );
                                let tip = [subject, &refs, &help]
                                    .into_iter()
                                    .filter(|x| !x.is_empty())
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                let tip = if stash { subject.to_owned() } else { tip };
                                let label = badge(&rev.refs);
                                let key = if geometry.columns > 0
                                    && let Some(line) = rev.graph.last()
                                {
                                    geometry.graph_line(line)
                                } else {
                                    div().flex_none().text_color(theme::foreground(DIM)).child(
                                        rev.stash.as_deref().unwrap_or(&rev.id[..8]).to_owned(),
                                    )
                                };
                                let row = base
                                    .when(stash, |d| d.h(px(geometry.height - 2.)))
                                    .id(("revision", i))
                                    .git_scroll_row(
                                        if stash {
                                            format!(
                                                "{}  {subject}",
                                                rev.stash.as_deref().unwrap_or("")
                                            )
                                        } else {
                                            tip.clone()
                                        },
                                        t.selected == Some(i),
                                    )
                                    .cursor_pointer()
                                    .when(t.selected == Some(i), |d| {
                                        d.bg(theme::foreground(INK).opacity(0.13))
                                    })
                                    .child(key)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .when(stash, |d| d.text_ellipsis_middle())
                                            .child(subject.to_owned()),
                                    )
                                    .when(!label.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .flex_none()
                                                .max_w(px(150.))
                                                .truncate()
                                                .text_ellipsis_middle()
                                                .text_color(geometry.colors[1])
                                                .child(label),
                                        )
                                    })
                                    .aria_description(tip.clone())
                                    .native_help(tip)
                                    // GPUI's default AXPress synthesizes a mouse click at
                                    // the center of the row, which can be outside the clip.
                                    .when(window.is_a11y_active(), |d| {
                                        let view = cx.weak_entity();
                                        let id = rev.id.clone();
                                        let slot = rev.stash.clone();
                                        d.on_a11y_action(
                                            AccessibleAction::Click,
                                            move |_, w, cx| {
                                                let _ = view.update(cx, |s, cx| {
                                                    if s.git
                                                        .timeline
                                                        .data
                                                        .entries
                                                        .get(i)
                                                        .is_some_and(|r| {
                                                            r.id == id && r.stash == slot
                                                        })
                                                    {
                                                        s.activate_revision_row(i, w, cx);
                                                    }
                                                });
                                            },
                                        )
                                    })
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.activate_revision_row(i, w, cx)
                                    }));
                                if stash {
                                    div()
                                        .w_full()
                                        .h(px(geometry.height))
                                        .child(row)
                                        .into_any_element()
                                } else {
                                    row.into_any_element()
                                }
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&t.scroll)
                .with_accessible_neighbors()
                .py(inset)
                .w_full()
                .flex_1()
                .min_h_0(),
            );
        }
        if t.data.entries.is_empty()
            && !t.searching()
            && t.error.is_none()
            && !(stash && g.error.is_some())
        {
            list = list.child(
                div()
                    .when(!stash, |d| d.p(px(6.)))
                    .text_color(theme::foreground(DIM))
                    .child(crate::tr(if stash {
                        "暂无储藏条目"
                    } else if t.query.is_empty() {
                        "暂无提交"
                    } else {
                        "没有匹配的提交"
                    })),
            );
        }
        left = left.child(
            self.git_list_viewport(
                list.id("git-revision-list")
                    .git_scroll_area(tr(if stash {
                        "储藏条目"
                    } else {
                        "提交历史"
                    }))
                    .track_focus(&self.git_list_focus)
                    .on_key_down(cx.listener(Self::git_list_key)),
                w,
            ),
        );
        let mut right = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .line_height(px(fonts::interface_height(cx)));
        if let Some(rev) = t.current() {
            use RevisionAction::*;
            let mut header = div().flex_none().flex().flex_col().p(px(8.)).gap(px(5.));
            let mut bar = div()
                .flex()
                .items_center()
                .gap(px(if stash { 12. } else { 8. }));
            let enabled = !g.writing && !g.loading;
            if let Some(label) = &rev.stash {
                bar = bar
                    .child(label.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme::foreground(DIM))
                            .child(rev.subject.clone()),
                    )
                    .child(self.git_control(
                        "revision-apply",
                        "应用",
                        enabled,
                        Op::Revision(Apply),
                        cx,
                    ))
                    .child(self.git_control(
                        "revision-drop",
                        "删除储藏",
                        enabled,
                        Op::Revision(Drop),
                        cx,
                    ));
                header = header.child(bar);
            } else {
                let width = if g.split.compact() {
                    g.split.width
                } else {
                    g.split.width - g.split.left(g.page) - PANE_SPACING
                };
                let short = &rev.id[..8];
                let hash = selectable::lines(
                    t.hash.mount(&self.engine, w, cx),
                    short,
                    110.,
                    theme::foreground(INK),
                    1,
                    false,
                );
                let hash_width = ghostty_host::titles::popover::title_width(short).ceil() + 3.;
                bar = bar
                    .child(div().w(px(hash_width)).flex_none().child(hash))
                    .child(div().flex_1())
                    .child(self.git_control(
                        "revision-tag",
                        "标签",
                        enabled,
                        Op::Ref(RefOp::Tag),
                        cx,
                    ))
                    .child(self.git_control(
                        "revision-pick",
                        "拣选",
                        enabled,
                        Op::Revision(Pick),
                        cx,
                    ))
                    .child(self.git_control(
                        "revision-revert",
                        "回退",
                        enabled,
                        Op::Revision(Revert),
                        cx,
                    ));
                header = header
                    .child(bar)
                    .child(div().line_clamp(2).child(rev.subject.clone()));
                if !rev.refs.is_empty() {
                    let label = selectable::lines(
                        t.references.mount(&self.engine, w, cx),
                        &rev.refs.replace(" -> ", " → "),
                        width - 16.,
                        rgb(self.git_added()),
                        2,
                        false,
                    );
                    header = header.child(
                        div()
                            .id("commit-references")
                            .tooltip(finder::path_help(rev.refs.clone()))
                            .child(label),
                    );
                }
                header = header.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .id("commit-date")
                                .text_color(theme::foreground(DIM))
                                .tooltip(finder::path_help(rev.date.clone()))
                                .child(format!("{}  {:.10}", rev.author, rev.date)),
                        )
                        .when(!t.paths.is_empty(), |d| {
                            d.child(self.git_picker(super::Pick::Diff, "差异文件", cx))
                        }),
                );
            }
            right = right
                .child(header)
                .child(div().h(px(1.)).flex_none().bg(theme::rule()));
            right = if t.preview_error {
                right.child(div().flex_1().min_h_0().child(g.view.view.clone()))
            } else {
                self.revision_body(right, &t.diff, t.truncated, cx)
            };
        } else {
            right = right.child(div().m_auto().text_color(theme::foreground(DIM)).child(tr(
                if stash {
                    "请选择储藏"
                } else {
                    "请选择提交"
                },
            )));
        }
        self.git_split(page, left, right, t.current().is_some(), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn history_lanes_and_labels() {
        assert_eq!(badge("HEAD -> topic, origin/topic, tag: v1"), "topic +2");
        assert_eq!(badge("tag: v1"), "v1");
        assert_eq!(badge(""), "");
        let line = |text: &str| {
            vec![Run {
                text: text.into(),
                lane: None,
            }]
        };
        let rows = Rows::index(&History {
            entries: vec![
                Revision {
                    graph: vec![line("* ")],
                    ..Default::default()
                },
                Revision {
                    graph: vec![line("|/  "), line("* ")],
                    ..Default::default()
                },
                Revision::default(),
            ],
            more: true,
        });
        assert_eq!(rows.columns, 4);
        assert_eq!(rows.visible_columns(60., 8., ""), 3);
        assert_eq!(rows.visible_columns(500., 8., "　\u{200b}"), 4);
        assert_eq!(rows.visible_columns(500., 8., "git"), 0);
        assert_eq!(rows.lines, [(0, None), (1, Some(0)), (1, None), (2, None)]);
    }
}
