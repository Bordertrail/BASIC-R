use super::*;
use workbench_services::git::file::ReadToken;
use workbench_services::git::round::{Baseline, Detail, Entry};
mod host;
#[cfg(debug_assertions)]
mod probe;
#[derive(Clone, Copy)]
pub(crate) enum RoundOp {
    Show,
    Choose,
    Start,
    Compare,
    Select(usize),
    End,
    Collect,
    Open(usize),
}
#[derive(Default)]
pub(crate) struct Round {
    pub baseline: Option<Arc<Baseline>>,
    pub entries: Vec<Entry>,
    pub loading: bool,
    pub confirming: bool,
    #[cfg(debug_assertions)]
    pub responding: bool,
    pub detail: Option<Detail>,
    pub links: Vec<usize>,
    selected: Option<usize>,
    folder: PathBuf,
    host: Option<host::Presentation>,
    generation: u64,
    compared: bool,
    reading_detail: bool,
    reading: Option<ReadToken>,
    can_open: bool,
    detail_error: Option<String>,
    error: Option<String>,
    notice: Option<&'static str>,
}
fn localized(zh: &'static str, en: &'static str) -> &'static str {
    if language::english_enabled() { en } else { zh }
}
fn read_error(error: std::io::Error, active: bool) -> String {
    use std::io::ErrorKind;
    let message = match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory if active => localized(
            "找不到本轮仓库或文件。请确认位置后刷新。",
            "The repository or file is missing. Check its location, then refresh.",
        ),
        ErrorKind::NotFound | ErrorKind::NotADirectory => localized(
            "找不到所选目录。请重新选择仓库。",
            "The selected directory is missing. Choose the repository again.",
        ),
        ErrorKind::PermissionDenied => localized(
            "没有读取权限。请检查仓库和文件的访问权限。",
            "Check read access to the repository and its files.",
        ),
        _ => return language::git_error(error),
    };
    message.into()
}
fn header_links(text: &str) -> (Vec<usize>, Vec<[usize; 2]>) {
    let mut lines = vec![];
    let mut pairs = vec![];
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if let Some(n) = line
            .strip_prefix("@@ -")
            .and_then(|s| s.split_whitespace().nth(1))
            .and_then(|v| v.strip_prefix('+'))
            .and_then(|v| v.split(',').next())
            .and_then(|n| n.parse::<usize>().ok())
        {
            lines.push(n.max(1));
            pairs.push([
                offset,
                line.trim_end_matches(['\r', '\n']).encode_utf16().count(),
            ]);
        }
        offset += line.encode_utf16().count();
    }
    (lines, pairs)
}
impl Drop for Round {
    fn drop(&mut self) {
        self.cancel_read();
    }
}
impl Round {
    fn cancel_read(&mut self) {
        if let Some(token) = self.reading.take() {
            token.cancel();
        }
    }
    fn request(&mut self) -> ReadToken {
        self.cancel_read();
        let token = ReadToken::default();
        self.reading = Some(token.clone());
        token
    }
    fn busy(&self) -> bool {
        self.loading && !self.reading_detail
    }
    #[cfg(debug_assertions)]
    pub fn click_header(&self) -> bool {
        self.host.as_ref().is_some_and(|f| f.view.click_header())
    }
    fn clear_detail(&mut self) {
        self.detail = None;
        self.detail_error = None;
        self.notice = None;
        self.links.clear();
        self.can_open = false;
        if let Some(f) = &self.host {
            f.view.task_links(&[]);
            let _ = f.view.take_link();
            f.view.load("");
        }
    }
    fn reset(&mut self) {
        self.cancel_read();
        self.generation += 1;
        self.loading = false;
        self.reading_detail = false;
        self.selected = None;
        self.clear_detail();
        self.entries.clear();
        self.compared = false;
        self.confirming = false;
        self.error = None;
    }
    fn display(&mut self, d: Detail, can_open: bool) {
        let Some(f) = &self.host else { return };
        self.can_open = can_open;
        if d.summary.is_none() {
            let text = &d.diff;
            Git::display_in(&f.view, text);
            if can_open {
                let (lines, pairs) = header_links(text);
                self.links = lines;
                f.view.task_links(&pairs);
            }
            f.view.restore_position(0, 0, 0.);
        }
        self.detail = Some(d)
    }
}
enum Loaded {
    Start(Arc<Baseline>),
    Compare(Vec<Entry>),
    Detail(Detail, bool),
}
impl Workbench {
    pub(crate) fn close_round(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.round.confirming {
            return;
        }
        self.round.close_host(cx);
        self.round.reset();
        self.modal = None;
        if let Some(previous) = self.previous.take() {
            previous.focus(w, cx)
        }
        cx.notify()
    }
    pub(crate) fn round_action(&mut self, action: RoundOp, w: &mut Window, cx: &mut Context<Self>) {
        use RoundOp::*;
        if matches!(action, Show) {
            if self.git.writing || self.modal.is_some() {
                return;
            }
            self.round.reset();
            self.round.folder = self.git.folder.clone();
            self.open_modal(Modal::Round, w, cx);
            self.open_round_host(w, cx);
            return;
        }
        let r = &mut self.round;
        if self.modal != Some(Modal::Round) || r.host.is_none() || r.busy() || r.confirming {
            return;
        }
        r.error = None;
        cx.notify();
        match action {
            Choose if r.baseline.is_none() => {
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    directories: true,
                    files: false,
                    multiple: false,
                    prompt: Some(localized("选择仓库", "Choose Repository").into()),
                });
                let generation = r.generation;
                r.loading = true;
                cx.spawn(async move |this, cx| {
                    let selected = prompt
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|result| result.map_err(|e| e.to_string()));
                    let _ = this.update(cx, |s, cx| {
                        let r = &mut s.round;
                        if generation != r.generation {
                            return;
                        }
                        r.loading = false;
                        match selected {
                            Ok(Some(paths)) => {
                                if let Some(p) = paths.first() {
                                    match p.strip_prefix(&s.session.root) {
                                        Ok(path) => r.folder = path.to_owned(),
                                        Err(_) => {
                                            r.error = Some(
                                                workbench_services::git::Issue::RoundRepository
                                                    .message(language::english_enabled()),
                                            )
                                        }
                                    }
                                }
                            }
                            Err(e) => r.error = Some(e),
                            _ => {}
                        }
                        cx.notify()
                    });
                })
                .detach();
            }
            End if r.baseline.is_some() => {
                if !r.begin_prompt(cx) {
                    r.error = Some(
                        localized(
                            "无法显示结束轮次确认。",
                            "Could not open the end round confirmation.",
                        )
                        .into(),
                    );
                }
            }
            Collect | Open(_) => {
                let Some((base, entry)) = r
                    .baseline
                    .as_ref()
                    .zip(r.selected.and_then(|i| r.entries.get(i)))
                else {
                    return;
                };
                let file = base.root.join(&entry.path);
                let Ok(path) = file.strip_prefix(&self.session.root) else {
                    return;
                };
                if let Open(line) = action {
                    if !r.can_open {
                        return;
                    }
                    if let Err(e) =
                        workbench_services::files::operations::source(&self.session.root, path)
                    {
                        r.error = Some(e.to_string());
                        return;
                    }
                    let location = workbench_services::tasks::Location {
                        path: path.into(),
                        line,
                        column: 1,
                        range: 0..0,
                    };
                    self.open_after_round(location, w, cx);
                } else if let Some(diff) =
                    r.detail.as_ref().map(|v| &v.diff).filter(|d| !d.is_empty())
                {
                    let item = basket::Item::diff(&path.display().to_string(), diff);
                    let added = self.collect_item(item, cx);
                    self.round.notice = Some(if added {
                        localized("已添加", "Added")
                    } else {
                        localized("篮子已满", "Basket full")
                    });
                }
            }
            Start | Compare | Select(_) => {
                let root = self.session.root.clone();
                let folder = r.folder.clone();
                let baseline = r.baseline.clone();
                let mut entry = None;
                match action {
                    Select(i) if i < r.entries.len() && r.selected != Some(i) => {
                        entry = Some(r.entries[i].clone());
                        r.selected = Some(i);
                        r.clear_detail();
                    }
                    Compare if baseline.is_some() => {
                        r.selected = None;
                        r.clear_detail();
                    }
                    Start if baseline.is_none() => {}
                    _ => return,
                }
                r.generation += 1;
                let generation = r.generation;
                r.loading = true;
                r.reading_detail = entry.is_some();
                let token = r.request();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            match (baseline, entry) {
                                (None, _) => Baseline::capture_with(&root, &folder, &token)
                                    .map(Arc::new)
                                    .map(Loaded::Start),
                                (Some(b), None) => b.changes_with(&token).map(Loaded::Compare),
                                (Some(b), Some(e)) => {
                                    let can_open = e.kind != 'D'
                                        && b.root
                                            .join(&e.path)
                                            .strip_prefix(&root)
                                            .ok()
                                            .and_then(|path| {
                                                workbench_services::files::operations::source(
                                                    &root, path,
                                                )
                                                .ok()
                                            })
                                            .is_some_and(|path| path.is_file());
                                    b.detail_with(&e, &token)
                                        .map(|d| Loaded::Detail(d, can_open))
                                }
                            }
                        })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        let r = &mut s.round;
                        if generation != r.generation {
                            return;
                        }
                        r.loading = false;
                        r.reading = None;
                        let was_detail = std::mem::take(&mut r.reading_detail);
                        match result {
                            Err(e) if was_detail => r.detail_error = Some(read_error(e, true)),
                            Err(e) => r.error = Some(read_error(e, r.baseline.is_some())),
                            Ok(Loaded::Start(b)) => r.baseline = Some(b),
                            Ok(Loaded::Compare(entries)) => {
                                r.entries = entries;
                                r.compared = true
                            }
                            Ok(Loaded::Detail(d, can_open)) => r.display(d, can_open),
                        }
                        cx.notify()
                    });
                })
                .detach();
            }
            _ => {}
        }
    }
}
impl Workbench {
    fn round_sheet(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        use RoundOp::*;
        let r = &self.round;
        let Some(host) = &r.host else { return div() };
        let error_label = host.errors[0].sheet_error(r.error.as_deref(), self, w, cx, 8., 104.);
        let detail_error = r.detail_error.as_deref().map(|error| {
            let pane = host.errors[1].mount(&self.engine, w, cx);
            selectable::text(
                pane,
                error,
                f32::from(w.viewport_size().width) - 281. - 16.,
                self.git_removed(),
                theme::surface(PANEL),
                250.,
            )
        });
        let strip = |inset, gap| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .p(px(inset))
                .gap(px(gap))
        };
        let column = || {
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
        };
        let action = |id: &'static str, label: &'static str, op: Op, enabled: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(tr(label))
                .flex_none()
                .text_color(theme::foreground(INK))
                .when(!enabled, |d| d.opacity(0.4))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |s, _, w, cx| s.act(op, w, cx)))
                })
                .child(tr(label))
        };
        let button = |id, label, op| action(id, label, Op::Round(op), !r.busy() && !r.confirming);
        let folder_label = |id: &'static str, folder: &std::path::Path| {
            let name = folder
                .strip_prefix(&self.session.root)
                .ok()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| projects::name(folder));
            div()
                .id(id)
                .min_w_0()
                .truncate()
                .text_ellipsis_middle()
                .tooltip(finder::path_help(folder.display().to_string()))
                .child(name)
        };
        let mut bar = strip(10., 12.).child(
            div()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .child(localized("本轮改动审查", "Round Review")),
        );
        if let Some(base) = &r.baseline {
            let time = jiff::Timestamp::try_from(base.started)
                .unwrap_or_default()
                .to_zoned(jiff::tz::TimeZone::system())
                .strftime("%H:%M:%S")
                .to_string();
            bar = bar.child(folder_label("round-root", &base.root)).child(
                div()
                    .flex_none()
                    .text_color(theme::foreground(DIM))
                    .child(time),
            );
        }
        bar = bar
            .child(div().flex_1())
            .when(r.busy(), |d| {
                d.child(tools::task_progress(cx.reduce_motion()))
            })
            .when(r.baseline.is_some(), |d| {
                d.child(button("round-refresh", "刷新", Compare))
                    .child(button(
                        "round-end",
                        localized("结束本轮…", "End Round…"),
                        End,
                    ))
            })
            .child(action("round-close", "关闭", Op::Escape, !r.confirming));
        let mut card = div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(bar)
            .child(div().flex_none().h(px(1.)).bg(theme::rule()))
            .when_some(error_label, |d, label| {
                d.child(div().w_full().flex_none().p(px(8.)).child(label))
            });
        if r.baseline.is_none() {
            card = card.child(
                div()
                    .m_auto()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .p(px(12.))
                    .child(localized("请先开始一轮审查，再让 Codex 修改文件。", "Start a round before asking Codex to edit files."))
                    .child(div().text_color(theme::foreground(DIM)).child(localized(
                        "稍后可以查看此 Git 仓库相对基线发生的改动。",
                        "Review later to see what changed in this Git repository since the baseline."
                    )))
                    .child(
                        div().flex().items_center().gap(px(12.))
                            .child(folder_label("round-folder", &self.session.root.join(&r.folder)).max_w(px(280.)))
                            .child(button("round-choose", "选择仓库…", Choose))
                            .child(button("round-start", localized("开始本轮", "Start Round"), Start)),
                    ),
            );
        } else {
            let list = uniform_list(
                "round-items",
                r.entries.len(),
                cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            let entry = s.round.entries.get(i)?;
                            Some(
                                div()
                                    .id(("round-file", i))
                                    .w_full()
                                    .role(Role::Button)
                                    .aria_label(entry.path.clone())
                                    .mb(px(3.))
                                    .p(px(5.))
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .when(!s.round.busy(), |d| d.cursor_pointer())
                                    .tooltip(finder::path_help(entry.path.clone()))
                                    .when(s.round.selected == Some(i), |d| {
                                        d.bg(theme::foreground(INK).opacity(0.12))
                                    })
                                    .child(
                                        div()
                                            .text_color(if entry.kind == 'D' {
                                                s.git_removed()
                                            } else {
                                                rgb(s.git_added())
                                            })
                                            .child(entry.kind.to_string()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_ellipsis_middle()
                                            .child(entry.path.clone()),
                                    )
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.act(Op::Round(Select(i)), w, cx)
                                    })),
                            )
                        })
                        .collect()
                }),
            )
            .flex_1()
            .w_full()
            .min_h_0();
            let sidebar = column()
                .gap(px(3.))
                .w(px(280.))
                .flex_none()
                .p(px(8.))
                .child(div().text_color(theme::foreground(DIM)).child(
                    if language::english_enabled() {
                        format!("{} changed files", r.entries.len())
                    } else {
                        format!("{} 个改动文件", r.entries.len())
                    },
                ))
                .child(list);
            let mut detail = column().flex_1();
            if let Some(item) = r.selected.and_then(|i| r.entries.get(i)) {
                detail = detail
                    .child(
                        strip(8., 8.)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .child(item.path.clone()),
                            )
                            .when_some(r.notice, |d, v| {
                                d.child(div().text_color(theme::foreground(DIM)).child(v))
                            })
                            .when(r.detail.as_ref().is_some_and(|d| !d.diff.is_empty()), |d| {
                                d.child(button("round-collect", "将差异加入 Codex 上下文", Collect))
                            })
                            .when(r.can_open, |d| {
                                d.child(button("round-open", "打开文件", Open(1)))
                            }),
                    )
                    .child(div().flex_none().h(px(1.)).bg(theme::rule()))
                    .when(r.detail.as_ref().is_some_and(|d| d.truncated), |d| {
                        d.child(
                            div()
                                .p(px(5.))
                                .text_color(theme::foreground(DIM))
                                .child(tr("差异过大 · 预览已截断")),
                        )
                    })
                    .child(if let Some(error) = detail_error {
                        div().w_full().p(px(8.)).child(error)
                    } else if let Some(summary) = r.detail.as_ref().and_then(|d| d.summary.as_ref())
                    {
                        div()
                            .p(px(8.))
                            .text_color(theme::foreground(DIM))
                            .child(summary.text(language::english_enabled()))
                    } else if r.reading_detail {
                        div()
                            .m_auto()
                            .child(tools::task_progress(cx.reduce_motion()))
                    } else {
                        div().flex_1().min_h_0().child(host.view.view.clone())
                    });
            } else {
                detail = detail.child(div().m_auto().text_color(theme::foreground(DIM)).child(
                    if !r.compared {
                        localized(
                            "已记录基线。刷新即可查看改动。",
                            "Baseline recorded. Refresh to review the changes.",
                        )
                    } else if r.entries.is_empty() {
                        localized("相对基线没有改动。", "No changes since the baseline.")
                    } else {
                        localized("请选择改动文件。", "Select a changed file.")
                    },
                ))
            }
            card = card.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(sidebar)
                    .child(div().flex_none().w(px(1.)).bg(theme::rule()))
                    .child(detail),
            )
        }
        card
    }
}

#[::core::prelude::v1::test]
fn round_header_locations_use_utf16_and_new_file_line_numbers() {
    let prefix = "--- a/😀.rs\r\n+++ b/😀.rs\r\n";
    let first = "@@ -1 +0,0 @@ 删除";
    let middle = "\r\n-旧内容\r\n+😀\n";
    let last = "@@ -6,2 +17 @@";
    let (lines, links) = header_links(&format!("{prefix}{first}{middle}{last}"));
    assert_eq!(lines, [1, 17]);
    assert_eq!(
        links,
        [
            [prefix.encode_utf16().count(), first.encode_utf16().count()],
            [
                format!("{prefix}{first}{middle}").encode_utf16().count(),
                last.len()
            ],
        ]
    );
}
