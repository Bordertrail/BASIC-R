#[cfg(debug_assertions)]
mod reveal_probe;
use super::*;
use workbench_services::git::Change;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Section(usize, usize, usize),
    Ignore(usize),
    File(usize, bool),
}
#[cfg(any(debug_assertions, test))]
fn rows(changes: &[Change], checked: &std::collections::HashSet<(String, bool)>) -> Vec<Row> {
    let mut out = Vec::with_capacity(changes.len() + 4);
    for group in 0..3 {
        let staged = group == 2;
        let start = out.len();
        let (mut selected, mut ignore) = (0, 0);
        for (i, c) in changes.iter().enumerate() {
            let show = match group {
                0 => c.conflict,
                1 => c.unstaged() && !c.conflict,
                _ => c.staged(),
            };
            if !show {
                continue;
            }
            if !checked.is_empty() && checked.contains(&(c.path.clone(), staged)) {
                selected += 1;
                ignore += usize::from(c.untracked);
            }
            out.push(Row::File(i, staged));
        }
        if out.len() > start {
            let count = out.len() - start;
            if ignore > 0 {
                out.insert(start, Row::Ignore(ignore))
            }
            out.insert(start, Row::Section(group, count, selected));
        }
    }
    out
}
pub(super) type Checks = std::collections::HashSet<(String, bool)>;

// The three vectors stay in status order. A checkbox changes at most one
// header and the optional Ignore row, never the file order itself.
#[derive(Default, Clone)]
pub(super) struct List {
    groups: Arc<[Vec<usize>; 3]>,
    checked: [usize; 3],
    ignore: usize,
    cursor: Option<usize>,
}

impl List {
    pub(super) fn build(changes: &[Change], checks: &Checks) -> Self {
        let mut groups: [Vec<usize>; 3] = Default::default();
        let mut list = Self::default();
        let checked = checks
            .iter()
            .map(|(p, s)| (p.as_str(), *s))
            .collect::<std::collections::HashSet<_>>();
        for (i, c) in changes.iter().enumerate() {
            if c.conflict {
                groups[0].push(i);
                continue;
            }
            for (group, show) in [(1, c.unstaged()), (2, c.staged())] {
                if show {
                    groups[group].push(i);
                    if !checked.is_empty() && checked.contains(&(c.path.as_str(), group == 2)) {
                        list.check(group == 2, c.untracked, true);
                    }
                }
            }
        }
        list.groups = Arc::new(groups);
        list
    }
    pub(super) fn check(&mut self, staged: bool, untracked: bool, add: bool) {
        let adjust = |n: &mut usize| if add { *n += 1 } else { *n -= 1 };
        adjust(&mut self.checked[1 + usize::from(staged)]);
        if untracked {
            adjust(&mut self.ignore);
        }
    }
    fn headers(&self, group: usize) -> usize {
        usize::from(!self.groups[group].is_empty()) + usize::from(group == 1 && self.ignore != 0)
    }
    fn files(&self) -> usize {
        self.groups.iter().map(Vec::len).sum()
    }
    fn len(&self) -> usize {
        self.files() + (0..3).map(|g| self.headers(g)).sum::<usize>()
    }
    fn row(&self, mut n: usize) -> Option<Row> {
        for (g, entries) in self.groups.iter().enumerate() {
            let headers = self.headers(g);
            if n < headers {
                return Some(if n == 0 {
                    Row::Section(g, entries.len(), self.checked[g])
                } else {
                    Row::Ignore(self.ignore)
                });
            }
            n -= headers;
            if let Some(&i) = entries.get(n) {
                return Some(Row::File(i, g == 2));
            }
            n -= entries.len();
        }
        None
    }
    // Keyboard navigation omits headings. Translate to a physical row only
    // at the edge of the virtual list, including the dynamic Ignore action.
    fn entry(&self, mut n: usize) -> Option<(usize, usize, bool)> {
        let mut row = n;
        for (g, entries) in self.groups.iter().enumerate() {
            row += self.headers(g);
            if let Some(&i) = entries.get(n) {
                return Some((row, i, g == 2));
            }
            n -= entries.len();
        }
        None
    }
    fn position(&self, index: usize, staged: bool) -> Option<usize> {
        let mut start = 0;
        for (g, entries) in self.groups.iter().enumerate() {
            if (g == 2) == staged
                && let Ok(i) = entries.binary_search(&index)
            {
                return Some(start + i);
            }
            start += entries.len();
        }
        None
    }
    pub(super) fn select(&mut self, index: usize, staged: bool) {
        self.cursor = self.position(index, staged);
    }
}

pub(super) fn retained(mut checks: Arc<Checks>, changes: &[Change]) -> Arc<Checks> {
    if !checks.is_empty() {
        let available: std::collections::HashMap<_, _> = changes
            .iter()
            .filter(|c| !c.conflict)
            .map(|c| (c.path.as_str(), c))
            .collect();
        Arc::make_mut(&mut checks).retain(|(path, staged)| {
            available
                .get(path.as_str())
                .is_some_and(|c| if *staged { c.staged() } else { c.unstaged() })
        });
    }
    checks
}

impl Git {
    pub(super) fn reveal_change(&self, index: usize, staged: bool) {
        if let Some((row, _, _)) = self
            .list
            .position(index, staged)
            .and_then(|i| self.list.entry(i))
        {
            self.change_scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
    }
}

fn batch_label(staged: bool, n: usize) -> String {
    match (staged, n) {
        (true, 0) => tr("取消全部暂存").into(),
        (false, 0) => tr("暂存全部").into(),
        (true, n) => tr("取消选中项的暂存（{}）").replace("{}", &n.to_string()),
        (false, n) => tr("暂存选中项（{}）").replace("{}", &n.to_string()),
    }
}
impl Workbench {
    #[cfg(debug_assertions)]
    pub(crate) fn change_probe(&self, checked: bool) -> bool {
        let g = &self.git;
        g.repo
            .as_ref()
            .and_then(|repo| repo.status.changes.iter().rev().find(|c| c.unstaged()))
            .is_some_and(|c| {
                g.selected
                    .as_ref()
                    .is_some_and(|k| k.0 == c.path && !k.1 && g.checked.contains(k) == checked)
            })
    }
    fn change_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let g = &self.git;
        if !self.git_list_focus.is_focused(w) || self.modal.is_some() || g.writing {
            return;
        }
        let entries = &g.list;
        let selected = entries.cursor;
        let next = match navigate(e, entries.files(), selected) {
            Some(Navigation::Select(i)) => i,
            Some(Navigation::Open) => {
                self.git.split.detail = true;
                cx.stop_propagation();
                cx.notify();
                return;
            }
            Some(Navigation::Toggle(n)) if !g.navigation_busy() => {
                let Some((_, i, side)) = entries.entry(n) else {
                    return;
                };
                self.check_change(i, side, cx);
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        let Some((row, i, side)) = entries.entry(next) else {
            return;
        };
        g.change_scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.stop_propagation();
        if selected != Some(next) {
            self.select_git(i, side, cx)
        }
        cx.notify();
    }
    pub(super) fn change_list(&self, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let items = self.git.list.clone();
        let list = div()
            .id("change-list")
            .git_scroll_area(tr("改动文件"))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .px(px(8.))
            .when(items.len() == 0, |d| d.py(px(8.)))
            .track_focus(&self.git_list_focus)
            .on_key_down(cx.listener(Self::change_key));
        let omitted = self
            .git
            .repo
            .as_ref()
            .is_some_and(|r| !r.status.paths_complete());
        let list = list.when(omitted, |d| {
            d.child(
                div()
                    .text_color(self.git_removed())
                    .child(tr("部分路径无法显示，可用储藏一起保留这些改动。")),
            )
        });
        if items.len() == 0 && omitted {
            return list;
        }
        if items.len() == 0 {
            return list.child(
                div()
                    .text_color(theme::foreground(DIM))
                    .child(tr("工作区无改动")),
            );
        }
        let line = ghostty_host::workspace_line_height(false);
        let height = line + 9.;
        list.child(
            uniform_list(
                "git-list",
                items.len(),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    let g = &s.git;
                    let busy = g.navigation_busy() || s.editor.saving;
                    range
                        .filter_map(|row| {
                            let base = div()
                                .line_height(px(line))
                                .w_full()
                                .flex()
                                .items_center()
                                .h(px(height))
                                .pb(px(1.));
                            Some(match items.row(row)? {
                                Row::Section(group, count, selected) => {
                                    let staged = group == 2;
                                    base.child(div().text_color(theme::foreground(DIM)).child(
                                        format!(
                                            "{}  {count}",
                                            tr(["冲突", "未暂存", "已暂存"][group])
                                        ),
                                    ))
                                    .child(div().flex_1())
                                    .when(group > 0, |d| {
                                        d.child(
                                            div()
                                                .id(("batch", group))
                                                .role(Role::Button)
                                                .aria_label(batch_label(staged, selected))
                                                .child(batch_label(staged, selected))
                                                .aria_disabled(busy)
                                                .when(busy, |b| b.opacity(0.45))
                                                .when(!busy, |b| {
                                                    let revision = g.checked_revision;
                                                    b.cursor_pointer().on_git_press(
                                                        g,
                                                        cx,
                                                        move |s, w, cx| {
                                                            if s.git.checked_revision == revision {
                                                                s.act(
                                                                    Op::GitAction(Action::Batch(
                                                                        staged,
                                                                    )),
                                                                    w,
                                                                    cx,
                                                                )
                                                            }
                                                        },
                                                    )
                                                }),
                                        )
                                    })
                                }
                                Row::Ignore(n) => base.justify_end().child(
                                    div()
                                        .id("ignore-selection")
                                        .role(Role::Button)
                                        .aria_label(
                                            tr("忽略选中项（{}）").replace("{}", &n.to_string()),
                                        )
                                        .child(tr("忽略选中项（{}）").replace("{}", &n.to_string()))
                                        .aria_disabled(busy)
                                        .when(busy, |b| b.opacity(0.45))
                                        .when(!busy, |b| {
                                            let revision = g.checked_revision;
                                            b.cursor_pointer().on_git_press(
                                                g,
                                                cx,
                                                move |s, w, cx| {
                                                    if s.git.checked_revision == revision {
                                                        s.act(
                                                            Op::GitAction(Action::Ignore(true)),
                                                            w,
                                                            cx,
                                                        )
                                                    }
                                                },
                                            )
                                        }),
                                ),
                                Row::File(i, staged) => {
                                    let c = g.repo.as_ref()?.status.changes.get(i)?;
                                    let selected = g
                                        .selected
                                        .as_ref()
                                        .is_some_and(|(p, side)| p == &c.path && *side == staged);
                                    let code = if c.conflict {
                                        'U'
                                    } else if c.untracked {
                                        '?'
                                    } else if staged {
                                        c.index as char
                                    } else {
                                        c.worktree as char
                                    };
                                    let id = i * 2 + usize::from(staged);
                                    base.gap(px(3.))
                                        .when(!c.conflict, |d| {
                                            let busy = g.navigation_busy();
                                            let checked =
                                                g.checked.contains(&(c.path.clone(), staged));
                                            d.child(
                                                div()
                                                    .id(("check-change", id))
                                                    .role(Role::Button)
                                                    .aria_label(
                                                        tr(if checked {
                                                            "取消选择 {}"
                                                        } else {
                                                            "选择 {}"
                                                        })
                                                        .replacen("{}", &c.path, 1),
                                                    )
                                                    .aria_selected(checked)
                                                    .aria_description(tr(if staged {
                                                        "已暂存"
                                                    } else {
                                                        "未暂存"
                                                    }))
                                                    .flex_none()
                                                    .w(px(18.))
                                                    .h(px(height - 2.))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(chrome::icon(
                                                        if checked {
                                                            "checkmark.square"
                                                        } else {
                                                            "square"
                                                        },
                                                        if checked { INK } else { chrome::muted() },
                                                        12,
                                                    ))
                                                    .aria_disabled(busy)
                                                    .when(busy, |b| b.opacity(0.45))
                                                    .when(!busy, |b| {
                                                        b.cursor_pointer().on_git_press(
                                                            g,
                                                            cx,
                                                            move |s, w, cx| {
                                                                s.focus_git_list(w, cx);
                                                                s.check_change(i, staged, cx)
                                                            },
                                                        )
                                                    }),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id(("git-path", id))
                                                .git_scroll_row(
                                                    format!("{code}  {}", c.path),
                                                    selected,
                                                )
                                                .aria_description(tr(if c.conflict {
                                                    "冲突"
                                                } else if staged {
                                                    "已暂存"
                                                } else {
                                                    "未暂存"
                                                }))
                                                .flex()
                                                .items_center()
                                                .min_w_0()
                                                .flex_1()
                                                .h_full()
                                                .px(px(6.))
                                                .gap(px(7.))
                                                .cursor_pointer()
                                                .when(selected, |d| {
                                                    d.bg(theme::foreground(INK).opacity(0.13))
                                                })
                                                .child(
                                                    div()
                                                        .text_color(theme::foreground(DIM))
                                                        .child(code.to_string()),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_ellipsis_middle()
                                                        .child(c.path.clone()),
                                                )
                                                .native_help(c.path.clone())
                                                .on_git_press(g, cx, move |s, w, cx| {
                                                    if s.git.writing {
                                                        return;
                                                    }
                                                    s.focus_git_list(w, cx);
                                                    s.git.split.detail = true;
                                                    s.git.reveal_change(i, staged);
                                                    s.select_git(i, staged, cx)
                                                }),
                                        )
                                }
                            })
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .w_full()
            .py(px(8.))
            // Each virtual row reserves a one-point gap after the button.
            // Reveal the button to the clip edge, leaving that gap outside.
            .mb(px(-1.))
            .with_accessible_neighbors()
            .track_scroll(&self.git.change_scroll)
            .flex_1()
            .min_h_0(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Change, Row, rows};

    #[test]
    fn conflicts_partial_and_untracked_preserve_keyboard_order() {
        let change = |path: &str, index, worktree, conflict, untracked| Change {
            path: path.into(),
            index,
            worktree,
            conflict,
            untracked,
            submodule: false,
            original: None,
        };
        let data = [
            change("both", b'M', b'M', false, false),
            change("new", b'?', b'?', false, true),
            change("merge", b'U', b'U', true, false),
        ];
        let checked = [("both".into(), true), ("new".into(), false)]
            .into_iter()
            .collect();
        assert!(matches!(
            rows(&data, &checked).as_slice(),
            [
                Row::Section(0, 1, 0),
                Row::File(2, false),
                Row::Section(1, 2, 1),
                Row::Ignore(1),
                Row::File(0, false),
                Row::File(1, false),
                Row::Section(2, 1, 1),
                Row::File(0, true)
            ]
        ));
        assert!(rows(&[], &checked).is_empty());
        let mut list = super::List::build(&data, &checked);
        let mut checks = checked;
        for toggle in [true, false, true] {
            let reference = rows(&data, &checks);
            assert_eq!(list.len(), reference.len());
            let mut file = 0;
            for (row, expected) in reference.into_iter().enumerate() {
                assert_eq!(list.row(row), Some(expected));
                if let Row::File(i, side) = expected {
                    assert_eq!(list.entry(file), Some((row, i, side)));
                    assert_eq!(list.position(i, side), Some(file));
                    file += 1;
                }
            }
            assert_eq!(file, list.files());
            assert_eq!(list.entry(file), None);
            assert_eq!(list.row(list.len()), None);
            let previous = list.groups.clone();
            list.check(false, true, !toggle);
            if toggle {
                checks.remove(&("new".into(), false));
            } else {
                checks.insert(("new".into(), false));
            }
            assert!(std::sync::Arc::ptr_eq(&previous, &list.groups));
        }
    }
}
