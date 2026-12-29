use super::*;
use std::time::Instant;
use workbench_services::git::file::{Attribution, Entry, File, ReadToken};
mod host;
#[cfg(debug_assertions)]
mod probe;

const DEBOUNCE: Duration = Duration::from_millis(170);
const PAGE: usize = 80;
#[derive(Default)]
pub(crate) struct FileTools {
    path: Option<PathBuf>,
    pub file: Option<File>,
    host: Option<host::Presentation>,
    pub blame: Option<Attribution>,
    enabled: bool,
    blame_error: Option<String>,
    key: Option<(u64, usize, u64)>,
    blame_at: Option<Instant>,
    seq: u64,
    pub entries: Vec<Entry>,
    query: String,
    limit: usize,
    pub(crate) selected: usize,
    scroll: ScrollHandle,
    diff_loading: bool,
    pub loading: bool,
    pub error: Option<String>,
    diff_error: Option<String>,
    empty_diff: bool,
    pending: Option<Instant>,
    generation: u64,
    token: ReadToken,
    pub(super) truncated: bool,
    pub(super) dividers: conflict_layout::Dividers,
    detail: bool,
}
impl Drop for FileTools {
    fn drop(&mut self) {
        self.token.cancel()
    }
}
impl FileTools {
    fn cancel_read(&mut self) {
        self.token.cancel();
        self.generation += 1;
        self.diff_loading = false;
        self.loading = false;
        self.pending = None;
        self.truncated = false;
        self.diff_error = None;
        self.empty_diff = false;
        if let Some(host) = &self.host {
            host.view.load("");
        }
    }
    fn start_read(&mut self) -> ReadToken {
        self.cancel_read();
        self.token = ReadToken::default();
        self.loading = true;
        self.token.clone()
    }
}
fn localized(zh: &'static str, en: &'static str) -> &'static str {
    if language::english_enabled() { en } else { zh }
}
impl Workbench {
    pub(crate) fn toggle_blame(&mut self, cx: &mut Context<Self>) {
        let f = &mut self.file_git;
        f.enabled = !f.enabled;
        f.key = None;
        f.seq += 1;
        f.blame = None;
        f.blame_at = None;
        f.blame_error = None;
        cx.notify();
    }
    pub(crate) fn poll_file_git(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal == Some(Modal::FileHistory) {
            if self.file_git.dismissed(w, cx) {
                return self.close_file_history(w, cx);
            }
            let f = &mut self.file_git;
            if let Some((value, cmd)) = f.host.as_ref().and_then(|h| h.input.query()) {
                if cmd == 3 {
                    self.act(Op::Escape, w, cx);
                    return;
                }
                if value != f.query {
                    f.query = value;
                    f.cancel_read();
                    f.pending = Some(Instant::now());
                    f.loading = true;
                    f.limit = PAGE;
                    f.detail = false;
                    f.error = None;
                    cx.notify();
                }
                if f.pending.is_some_and(|at| at.elapsed() >= DEBOUNCE) {
                    f.pending = None;
                    self.read_file_history(false, cx);
                }
            }
            return;
        }
        if self.git.visible || self.modal.is_some() || self.preview || self.top_hidden {
            return;
        }
        let f = &mut self.file_git;
        let path = self.browser.document.as_ref().map(|d| &d.path);
        if f.path.as_ref() != path {
            f.path = path.cloned();
            f.file = None;
            f.enabled = false;
            f.blame = None;
            f.blame_error = None;
            f.key = None;
            f.seq += 1;
            f.blame_at = None;
            let seq = f.seq;
            cx.notify();
            let Some(path) = path else { return };
            let path = self.session.root.join(path);
            cx.spawn(async move |this, cx| {
                let file = cx
                    .background_executor()
                    .spawn(async move { File::resolve(&path).ok().flatten() })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if s.file_git.seq == seq {
                        s.file_git.file = file;
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        if !f.enabled || self.source.composing() {
            return;
        }
        let line = self.editor.caret[0].max(1);
        let key = (self.browser.reading, line, self.source.revision());
        if f.key != Some(key) {
            f.key = Some(key);
            f.blame_at = Some(Instant::now());
            f.seq += 1;
            f.blame = None;
            f.blame_error = None;
            cx.notify();
        }
        if f.blame_at.is_some_and(|at| at.elapsed() >= DEBOUNCE)
            && let Some(file) = f.file.clone()
            && let Some(text) = self.source.text()
        {
            let seq = f.seq;
            f.blame_at = None;
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { file.blame(line, &text) })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if s.file_git.seq == seq {
                        s.file_git.blame_error = result.as_ref().err().map(ToString::to_string);
                        s.file_git.blame = result.ok();
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }
    pub(crate) fn file_tools(&self, cx: &Context<Self>) -> Div {
        let f = &self.file_git;
        let mut bar = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id("file-history")
                    .role(Role::Button)
                    .aria_label(tr("历史"))
                    .cursor_pointer()
                    .child(tr("历史"))
                    .tooltip(finder::path_help(
                        localized("显示此文件的提交历史", "Show the history of this file").into(),
                    ))
                    .on_click(cx.listener(|s, _, w, cx| s.act(Op::FileHistory(false), w, cx))),
            )
            .child(
                div()
                    .id("file-blame")
                    .role(Role::Button)
                    .aria_label(localized("逐行追溯", "Blame"))
                    .aria_selected(f.enabled)
                    .cursor_pointer()
                    .child(localized("逐行追溯", "Blame"))
                    .text_color(theme::foreground(if f.enabled { INK } else { DIM }))
                    .tooltip(finder::path_help(
                        localized(
                            "显示最后修改光标所在行的人",
                            "Show who last changed the line at the cursor",
                        )
                        .into(),
                    ))
                    .on_click(cx.listener(|s, _, w, cx| s.act(Op::Blame, w, cx))),
            );
        if f.enabled {
            bar = match &f.blame {
                Some(Attribution::None) => {
                    bar.child(localized("此行无归属信息", "No attribution on this line"))
                }
                Some(Attribution::Uncommitted) => {
                    bar.child(localized("此行未提交", "Uncommitted line"))
                }
                Some(Attribution::Commit(r)) => bar.child(
                    div()
                        .id("line-history")
                        .tooltip(finder::path_help(format!(
                            "{} · {}\n{}",
                            r.author, r.subject, r.id
                        )))
                        .truncate()
                        .cursor_pointer()
                        .hover(|d| d.text_color(theme::foreground(MINT)))
                        .child(format!("{} · {}", r.author, r.subject))
                        .on_click(cx.listener(|s, _, w, cx| s.act(Op::FileHistory(true), w, cx))),
                ),
                None => match &f.blame_error {
                    Some(error) => bar.child(
                        div()
                            .id("blame-error")
                            .tooltip(finder::path_help(error.clone()))
                            .child(localized("无法追溯", "Blame unavailable")),
                    ),
                    None => bar.child("…"),
                },
            };
        }
        bar
    }
    pub(crate) fn open_file_history(
        &mut self,
        focused: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let f = &mut self.file_git;
        if f.file.is_none() || self.modal.is_some() {
            return;
        }
        f.cancel_read();
        f.query.clear();
        f.error = None;
        f.limit = PAGE;
        f.entries.clear();
        f.selected = 0;
        f.scroll = Default::default();
        f.detail = focused;
        f.dividers = conflict_layout::Dividers::history();
        self.open_modal(Modal::FileHistory, w, cx);
        self.open_history_host(focused, w, cx);
    }
    pub(super) fn more_file_history(&mut self, cx: &mut Context<Self>) {
        if self.file_git.host.is_none()
            || self.file_git.loading
            || self.file_git.entries.len() < self.file_git.limit
        {
            return;
        }
        self.file_git.limit += PAGE;
        self.read_file_history(false, cx);
    }
    fn read_file_history(&mut self, focused: bool, cx: &mut Context<Self>) {
        let f = &mut self.file_git;
        let Some(file) = f.file.clone() else { return };
        let mut selected = f.entries.get(f.selected).map(|v| v.commit.id.clone());
        let focus = match &f.blame {
            Some(Attribution::Commit(r)) if focused => {
                selected = Some(r.id.clone());
                Some(r.clone())
            }
            _ => None,
        };
        let query = workbench_services::collation::trim(&f.query).to_owned();
        let limit = f.limit;
        let token = f.start_read();
        let generation = f.generation;
        f.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut rows = file.revisions_with(&query, limit, &token)?;
                    if let Some(mut commit) = focus
                        && !rows.iter().any(|r| r.commit.id == commit.id)
                    {
                        if let Ok(seconds) = commit.date.parse::<i64>()
                            && let Ok(date) = jiff::Timestamp::from_second(seconds)
                        {
                            commit.date = date.to_string();
                        }
                        let row = file
                            .revisions_with(&commit.id, 1, &token)?
                            .into_iter()
                            .next()
                            .unwrap_or(Entry {
                                commit,
                                paths: vec![],
                            });
                        rows.insert(0, row);
                    }
                    Ok::<_, std::io::Error>(rows)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let f = &mut s.file_git;
                if f.generation != generation {
                    return;
                }
                f.diff_loading = false;
                f.loading = false;
                match result {
                    Ok(rows) => {
                        let index = rows
                            .iter()
                            .position(|r| Some(&r.commit.id) == selected.as_ref())
                            .unwrap_or(0);
                        f.entries = rows;
                        f.selected = index;
                        s.file_diff(index, cx);
                    }
                    Err(e) => {
                        f.entries.clear();
                        f.error = Some(language::git_error(e));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn file_diff(&mut self, i: usize, cx: &mut Context<Self>) {
        let f = &mut self.file_git;
        let Some(file) = f.file.clone() else { return };
        let Some(row) = f.entries.get(i).cloned() else {
            return;
        };
        f.scroll.scroll_to_item(i);
        f.selected = i;
        let token = f.start_read();
        let generation = f.generation;
        f.error = None;
        f.diff_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { file.preview(&row, &token) })
                .await;
            let _ = this.update(cx, |s, cx| {
                let f = &mut s.file_git;
                let Some(host) = f.host.as_ref().filter(|_| generation == f.generation) else {
                    return;
                };
                f.diff_loading = false;
                f.loading = false;
                match result {
                    Ok(diff) => {
                        f.truncated = diff.truncated;
                        f.empty_diff = diff.text.is_empty();
                        Git::display_in(&host.view, &diff.text);
                        host.view.restore_position(0, 0, 0.);
                    }
                    Err(e) => f.diff_error = Some(language::git_error(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn file_history_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let f = &self.file_git;
        if self.modal != Some(Modal::FileHistory)
            || !f.list_focused(w)
            || f.loading && !f.diff_loading
            || w.viewport_size().width < px(640.) && f.detail
        {
            return;
        }
        match navigate(e, f.entries.len(), Some(f.selected)) {
            Some(Navigation::Open) => self.file_git.detail = true,
            Some(Navigation::Select(i)) => {
                if f.selected != i {
                    self.file_diff(i, cx)
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
    fn file_history_sheet(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let f = &self.file_git;
        let Some(host) = &f.host else { return div() };
        let compact = w.viewport_size().width < px(640.);
        let width = f32::from(w.viewport_size().width);
        let ratio = f.dividers.ratio(Drag::Width);
        let list_width = if compact { width } else { width * ratio - 3.5 };
        let detail_width = if compact {
            width
        } else {
            width * (1. - ratio) - 3.5
        };
        let mut card = div().size_full().flex().flex_col().overflow_hidden().child(
            Self::bar()
                .gap(px(12.))
                .px(px(10.))
                .bg(theme::surface(PANEL))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr("文件历史")),
                )
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_ellipsis_middle()
                        .id("history-path")
                        .tooltip(finder::path_help(
                            f.file.as_ref().map_or(String::new(), |v| v.path.clone()),
                        ))
                        .child(f.file.as_ref().map_or(String::new(), |v| v.path.clone())),
                )
                .child(
                    self.button("close-history", "关闭", false, Op::Escape, cx)
                        .px(px(0.))
                        .text_color(theme::foreground(INK)),
                ),
        );
        let mut list = div()
            .id("file-entries")
            .git_list(localized("文件历史", "File history"))
            .track_scroll(&f.scroll)
            .flex_1()
            .overflow_y_scroll()
            .p(px(5.));
        if f.loading && !f.diff_loading {
            list = list.child(div().p(px(6.)).child(tr("正在读取…")));
        } else if let Some(error) = &f.error {
            list = list.child(div().p(px(6.)).child(selectable::text(
                host.history_error.mount(&self.engine, w, cx),
                error,
                list_width - 22.,
                theme::foreground(INK),
                theme::surface(PANEL),
                f32::MAX,
            )));
        } else if f.entries.is_empty() {
            list = list.child(div().p(px(6.)).text_color(theme::foreground(DIM)).child(
                if f.query.is_empty() {
                    localized("此文件暂无提交", "No commits for this file")
                } else {
                    tr("没有匹配的提交")
                },
            ));
        }
        for (i, v) in f.entries.iter().enumerate() {
            let r = &v.commit;
            list = list.child(
                div()
                    .id(("file-entry", i))
                    .git_row(
                        format!(
                            "{}  {}  {}",
                            if r.subject.is_empty() {
                                tr("（无标题）")
                            } else {
                                &r.subject
                            },
                            &r.id[..8],
                            r.author
                        ),
                        i == f.selected,
                    )
                    .mb(px(2.))
                    .tooltip(finder::path_help(r.subject.clone()))
                    .cursor_pointer()
                    .p(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .when(i == f.selected, |d| {
                        d.bg(theme::foreground(INK).opacity(0.13))
                    })
                    .hover(|d| d.text_color(theme::foreground(MINT)))
                    .child(div().truncate().child(if r.subject.is_empty() {
                        tr("（无标题）").into()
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
                        if s.file_git.owns(w) && (!s.file_git.loading || s.file_git.diff_loading) {
                            s.file_git.focus_list(w, cx);
                            s.file_git.detail = true;
                            if s.file_git.selected != i {
                                s.file_diff(i, cx);
                            }
                            cx.notify();
                        }
                    })),
            );
        }
        if f.entries.len() >= f.limit && !f.loading {
            list = list.child(
                div()
                    .id("older-file-history")
                    .cursor_pointer()
                    .p(px(6.))
                    .child(crate::tr("加载更多"))
                    .on_click(cx.listener(|s, _, w, cx| {
                        if s.file_git.owns(w) {
                            s.more_file_history(cx);
                        }
                    })),
            );
        }
        let left = Self::panel()
            .child(
                div()
                    .m(px(8.))
                    .h(px(26.))
                    .flex_none()
                    .child(host.input.view.clone()),
            )
            .child(div().h(px(1.)).flex_none().bg(theme::rule()))
            .child(list);
        let mut detail = Self::panel().flex_1();
        if let Some(v) = f.entries.get(f.selected) {
            let r = &v.commit;
            detail = detail
                .when(compact, |d| {
                    d.child(
                        div()
                            .id("back-to-history")
                            .cursor_pointer()
                            .px(px(8.))
                            .py(px(6.))
                            .border_b_1()
                            .border_color(theme::rule())
                            .child(format!("‹ {}", tr("返回提交列表")))
                            .on_click(cx.listener(|s, _, w, cx| {
                                if s.file_git.owns(w) {
                                    s.file_git.focus_list(w, cx);
                                    s.file_git.detail = false;
                                    cx.notify();
                                }
                            })),
                    )
                })
                .child(
                    div()
                        .px(px(9.))
                        .pt(px(9.))
                        .line_clamp(2)
                        .child(r.subject.clone()),
                )
                .child(
                    div()
                        .px(px(9.))
                        .mt(px(5.))
                        .id("file-commit-id")
                        .tooltip(finder::path_help(r.id.clone()))
                        .child(selectable::lines(
                            host.metadata.mount(&self.engine, w, cx),
                            &format!("{}  {}  {:.10}", &r.id[..12], r.author, r.date),
                            detail_width - 18.,
                            theme::foreground(DIM),
                            1,
                            false,
                        )),
                )
                .when(v.paths.len() != 1, |d| {
                    d.child(
                        div()
                            .px(px(9.))
                            .mt(px(5.))
                            .truncate()
                            .text_ellipsis_middle()
                            .text_color(theme::foreground(DIM))
                            .child(if v.paths.is_empty() {
                                tr("提交差异").to_string()
                            } else {
                                v.paths.join(" → ")
                            }),
                    )
                })
                .child(div().mt(px(9.)).h(px(1.)).bg(theme::rule()))
                .when(f.truncated, |d| {
                    d.child(
                        div()
                            .p(px(8.))
                            .text_color(theme::foreground(DIM))
                            .child(tr("差异过大 · 预览已截断")),
                    )
                })
                .child(if let Some(error) = &f.diff_error {
                    div().p(px(8.)).child(selectable::text(
                        host.diff_error.mount(&self.engine, w, cx),
                        error,
                        detail_width - 16.,
                        theme::foreground(INK),
                        theme::surface(PANEL),
                        f32::MAX,
                    ))
                } else if f.loading {
                    div().m_auto().child(tr("正在读取…"))
                } else if f.empty_diff {
                    div()
                        .m_auto()
                        .text_color(theme::foreground(DIM))
                        .child(localized("没有文本差异", "No textual diff"))
                } else {
                    div().flex_1().min_h_0().child(host.view.view.clone())
                });
        } else {
            detail = detail.child(
                div()
                    .m_auto()
                    .text_color(theme::foreground(DIM))
                    .child(localized("请选择提交", "Select a commit")),
            );
        }
        card = if compact {
            card.child(if f.detail && !f.entries.is_empty() {
                detail
            } else {
                left.flex_1()
            })
        } else {
            card.child(f.dividers.split(Drag::Width, left.flex_1(), detail, cx))
        };
        self.capture_sheet_drag(
            card.on_key_down(cx.listener(Self::file_history_key)),
            f.dividers.active,
            cx,
        )
    }
}

#[::core::prelude::v1::test]
fn closing_history_invalidates_pending_queries_and_older_diffs() {
    let mut state = FileTools::default();
    let _ = state.start_read();
    let query = state.generation;
    let _ = state.start_read();
    let diff = state.generation;
    state.diff_loading = true;
    state.pending = Some(Instant::now());
    state.truncated = true;
    state.cancel_read();
    assert!(!state.loading && !state.diff_loading && !state.truncated);
    assert!(state.pending.is_none());
    assert_ne!(query, diff);
    assert_ne!(query, state.generation);
    assert_ne!(diff, state.generation);
    let _ = state.start_read();
    assert!(state.loading);
    assert_ne!(diff, state.generation);
}
