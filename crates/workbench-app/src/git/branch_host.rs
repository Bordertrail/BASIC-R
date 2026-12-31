// Each child owns its native fields. A queued click may only target the
// originating workbench and the same presentation of this form.
use super::*;
use ghostty_host::titles::{self, SheetAction};

pub(super) struct Session {
    handle: WindowHandle<BranchHost>,
    owner: WindowHandle<Workbench>,
    selection: Option<BranchMenu>,
    pub(super) input: Pane,
    pub(super) note: Option<Pane>,
    pub(super) files: Option<Pane>,
}
struct BranchHost {
    parent: isize,
    owner: WeakEntity<Workbench>,
    focus: FocusHandle,
}
impl Render for BranchHost {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = fonts::apply(
            div()
                .size_full()
                .flex()
                .flex_col()
                .text_size(px(13.))
                .text_color(theme::foreground(INK))
                .bg(theme::surface(PANEL)),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.cancel(w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.cancel(w, cx)));
        let Some(owner) = self.owner.upgrade() else {
            return panel;
        };
        if !owner
            .read(cx)
            .git
            .board
            .form
            .as_ref()
            .is_some_and(|f| Some(f.handle) == w.window_handle().downcast::<Self>())
        {
            return panel;
        }
        owner.update(cx, |s, cx| {
            let card = s.branch_sheet(cx);
            panel.child(super::fitting_form(card))
        })
    }
}
impl BranchHost {
    fn cancel(&self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |s, cx| s.act(Op::Escape, w, cx));
    }
}
impl Workbench {
    pub(crate) fn git_sheet_open(&self) -> bool {
        self.git_action_form() || matches!(self.modal, Some(Modal::Branch(_) | Modal::Switch))
    }
    pub(in crate::git) fn git_action_form(&self) -> bool {
        matches!(
            self.modal,
            Some(Modal::Ref(RefOp::New | RefOp::Rename | RefOp::Tag) | Modal::Stash)
        )
    }
    pub(in crate::git) fn form_values(&self) -> Option<(String, String)> {
        let form = self.git.board.form.as_ref()?;
        let (value, _) = form.input.query()?;
        let note = match &form.note {
            Some(p) => p.query()?.0,
            None => String::new(),
        };
        Some((
            workbench_services::collation::trim(&value).to_owned(),
            workbench_services::collation::trim(&note).to_owned(),
        ))
    }
    pub(crate) fn route_branch(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(child) = w.window_handle().downcast::<BranchHost>() else {
            return false;
        };
        let Some(form) = self.git.board.form.as_ref().filter(|f| f.handle == child) else {
            return true;
        };
        let host = form.owner;
        if self.dismiss_git_options(w, cx) && matches!(op, Op::Escape) {
            return true;
        }
        cx.defer(move |cx| {
            let _ = host.update(cx, |s, w, cx| {
                if s.git.board.form.as_ref().is_some_and(|f| f.handle == child) {
                    s.act(op, w, cx);
                }
            });
        });
        true
    }
    pub(crate) fn close_branch(&mut self, cx: &mut Context<Self>) {
        self.clear_ref_form();
        let b = &mut self.git.board;
        b.serial = b.serial.wrapping_add(1);
        b.pending = None;
        b.has_commit = false;
        b.commit_height = 42.;
        if let Some(form) = b.form.take() {
            let _ = form.handle.update(cx, |s, w, cx| {
                s.focus.focus(w, cx);
                crate::sheet::dismiss(s.parent, w, cx);
            });
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn branch_ready(&self, cx: &mut App) -> bool {
        self.git.board.form.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |s, w, _| {
                    titles::config_sheet(w, s.parent, SheetAction::Attached)
                })
                .unwrap_or(false)
        })
    }
    #[cfg(debug_assertions)]
    pub(in crate::git) fn fill_git_form(&self, name: &str, note: Option<&str>) {
        let f = self.git.board.form.as_ref().unwrap();
        f.input.set_query("", Some(name));
        if let Some(message) = note {
            f.note.as_ref().unwrap().set_query("", Some(message));
        }
    }
    #[cfg(debug_assertions)]
    pub(in crate::git) fn form_click(&self, id: &'static str, cx: &mut Context<Self>) {
        assert!(self.branch_ready(cx));
        let form = self.git.board.form.as_ref().unwrap();
        form.handle
            .update(cx, |_, w, cx| crate::fixture::control(id, w, cx))
            .unwrap();
    }
    #[cfg(debug_assertions)]
    pub(in crate::git) fn probe_sheet_action(&mut self, op: Op, cx: &mut Context<Self>) {
        assert!(self.branch_ready(cx));
        let handle = self.git.board.form.as_ref().unwrap().handle;
        handle
            .update(cx, |_, w, cx| {
                let owner = self.git.board.form.as_ref().unwrap().owner;
                w.defer(cx, move |w, cx| {
                    let _ = owner.update(cx, |s, _, cx| s.act(op, w, cx));
                });
            })
            .unwrap();
    }
    #[cfg(debug_assertions)]
    pub(crate) fn capture_branch(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(f) = &self.git.board.form {
            let _ = f.handle.update(cx, |_, w, cx| {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            });
        }
    }
    pub(crate) fn open_branch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = titles::parent(w) else {
            self.act(Op::Escape, w, cx);
            return;
        };
        let host = w.window_handle().downcast::<Workbench>().unwrap();
        let b = &mut self.git.board;
        b.serial = b.serial.wrapping_add(1);
        let serial = b.serial;
        let dims = match &b.pending {
            Some(review) => size(
                px(535.),
                px(342.
                    + (review.status.changes.len() as f32 * 22.).clamp(40., 174.)
                    + if matches!(review.destination, Destination::Merge(..)) {
                        26.
                    } else {
                        0.
                    }),
            ),
            None => match self.modal {
                Some(Modal::Ref(RefOp::Tag)) => size(px(345.), px(243.)),
                Some(Modal::Ref(RefOp::Rename)) => size(px(345.), px(151.)),
                Some(Modal::Ref(RefOp::New) | Modal::Stash) => size(px(345.), px(187.)),
                _ => size(px(580.), px(196.)),
            },
        };
        let bounds = crate::sheet::centered(dims, cx);
        let owner = cx.entity();
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                show: false,
                focus: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    crate::sheet::bind_to_parent(host.into(), parent, w, cx);
                    cx.observe(&owner, |_, _, cx| cx.notify()).detach();
                    BranchHost {
                        owner: owner.downgrade(),
                        parent,
                        focus,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let child = pending.await.ok();
            if let Some(h) = child {
                for n in 0..75 {
                    let status = cx.update(|cx| {
                        let mut state = 0;
                        let _ = host.update(cx, |s, _, cx| {
                            if s.git.board.serial != serial || !s.git_sheet_open() {
                                return;
                            }
                            let _ = h.update(cx, |_, w, cx| {
                                if !titles::config_sheet(w, parent, SheetAction::Begin) {
                                    state = 1;
                                    return;
                                }
                                let input = s.engine.pane(Kind::Query, w, cx);
                                input.plain_field();
                                input.view.reserve_action::<CloseWindow>();
                                let b = &mut s.git.board;
                                let files = if let Some(review) = &b.pending {
                                    use std::fmt::Write;
                                    let mut rows = String::new();
                                    for change in &review.status.changes {
                                        if !rows.is_empty() {
                                            rows.push('\n');
                                        }
                                        let _ = write!(
                                            rows,
                                            "{}{}  ",
                                            change.index as char, change.worktree as char
                                        );
                                        if let Some(old) = &change.original {
                                            let _ = write!(rows, "{old} → ");
                                        }
                                        rows.push_str(&change.path);
                                    }
                                    let pane = s.engine.pane(Kind::Query, w, cx);
                                    pane.view.reserve_action::<Escape>();
                                    pane.view.reserve_action::<CloseWindow>();
                                    pane.file_rows(&rows);
                                    input.message_field(2, 4);
                                    input.set_query(tr("提交说明"), Some(""));
                                    Some(pane)
                                } else {
                                    let stash = s.modal == Some(Modal::Stash);
                                    let origin = if stash {
                                        &s.git.timeline.field
                                    } else {
                                        &b.field
                                    };
                                    let seed = origin.query().map(|v| v.0).unwrap_or_default();
                                    b.has_name =
                                        !workbench_services::collation::trim(&seed).is_empty();
                                    input.set_query(
                                        tr(if stash { "说明" } else { "名称" }),
                                        Some(&seed),
                                    );
                                    None
                                };
                                if s.modal != Some(Modal::Branch(true))
                                    && b.pending.as_ref().is_none_or(Switch::can_commit)
                                {
                                    input.view.focus_handle(cx).focus(w, cx);
                                }
                                let note = if s.modal == Some(Modal::Ref(RefOp::Tag)) {
                                    let note = s.engine.pane(Kind::Query, w, cx);
                                    note.view.reserve_action::<CloseWindow>();
                                    note.message_field(2, 5);
                                    let seed =
                                        s.git.refs.note.query().map(|v| v.0).unwrap_or_default();
                                    note.set_query(tr("标签说明（可选）"), Some(&seed));
                                    Some(note)
                                } else {
                                    None
                                };
                                b.form = Some(Session {
                                    note,
                                    selection: None,
                                    handle: h,
                                    owner: host,
                                    input,
                                    files,
                                });
                                state = 2;
                                cx.notify();
                            });
                            cx.notify();
                        });
                        state
                    });
                    if status == 2 {
                        // beginSheet is deferred out of the GPUI borrow. It may
                        // lose its parent or race another sheet in that interval.
                        for _ in 0..75 {
                            cx.background_executor()
                                .timer(Duration::from_millis(16))
                                .await;
                            let attached = cx.update(|cx| {
                                h.update(cx, |_, w, _| {
                                    if titles::config_sheet(w, parent, SheetAction::Attached) {
                                        Some(true)
                                    } else if titles::config_sheet(w, parent, SheetAction::Finished)
                                    {
                                        Some(false)
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or(Some(false))
                            });
                            match attached {
                                Some(true) => return,
                                Some(false) => break,
                                None => {}
                            }
                        }
                        // Escape closes and releases this session exactly once.
                        cx.update(|cx| {
                            let _ = host.update(cx, |s, w, cx| {
                                if s.git.board.serial == serial {
                                    s.git.error = Some(tr("无法打开分支窗口。").into());
                                    s.act(Op::Escape, w, cx);
                                }
                            });
                        });
                        return;
                    }
                    if status == 0 || n == 74 {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                }
                cx.update(|cx| {
                    let _ = h.update(cx, |_, child, cx| {
                        child.disable_focus(cx);
                        if !titles::close_host_window(child) {
                            child.remove_window();
                        }
                    });
                });
            }
            cx.update(|cx| {
                let _ = host.update(cx, |s, w, cx| {
                    if s.git.board.serial == serial {
                        s.git.error = Some(tr("无法打开分支窗口。").into());
                        s.act(Op::Escape, w, cx);
                    }
                });
            });
        })
        .detach();
    }
}

struct BranchMenu {
    menu: titles::ContextMenu,
    target: bool,
    rows: Vec<Option<usize>>,
    branches: Vec<Branch>,
}

impl Workbench {
    pub(in crate::git) fn branch_menu(&mut self, target: bool, fixture: Option<&str>, w: &Window) {
        let b = &mut self.git.board;
        let Some(form) = b.form.as_mut() else { return };
        if Some(form.handle) != w.window_handle().downcast::<BranchHost>()
            || b.confirming
            || form.selection.is_some()
            || !matches!(self.modal,Some(Modal::Branch(merge)) if merge || !target)
        {
            return;
        }
        let selected = if target { b.target } else { b.source };
        let mut entries = Vec::new();
        let mut rows = Vec::new();
        for remote in [false, true] {
            if target && remote {
                break;
            }
            let mut group = b
                .branches
                .iter()
                .enumerate()
                .filter(|(_, br)| br.remote == remote)
                .peekable();
            if group.peek().is_none() {
                continue;
            }
            if !target {
                entries.push((
                    tr(if remote {
                        "远程跟踪分支"
                    } else {
                        "本地分支"
                    })
                    .to_string(),
                    4,
                ));
                rows.push(None);
            }
            for (id, branch) in group {
                entries.push((
                    branch.name.clone(),
                    if Some(id) == selected { 16 } else { 0 },
                ));
                rows.push(Some(id));
            }
        }
        let choice = fixture.map(|name| {
            entries
                .iter()
                .position(|(v, k)| *k != 4 && v == name)
                .expect("missing branch fixture")
        });
        if let Some(menu) = titles::ContextMenu::open(w, &entries, choice) {
            form.selection = Some(BranchMenu {
                menu,
                target,
                rows,
                branches: b.branches.clone(),
            });
        }
    }
    pub(super) fn poll_branch_menu(&mut self, cx: &mut Context<Self>) {
        let b = &mut self.git.board;
        let Some(form) = b.form.as_mut() else { return };
        let Some(result) = form.selection.as_ref().and_then(|v| v.menu.poll()) else {
            return;
        };
        let menu = form.selection.take().unwrap();
        if self.git.loading
            || self.git.writing
            || b.confirming
            || b.reviewing
            || menu.branches != b.branches
        {
            return;
        }
        if let Some(id) = result.and_then(|n| menu.rows.get(n).copied().flatten()) {
            if menu.target {
                b.target = Some(id)
            } else {
                b.source = Some(id)
            }
            cx.notify();
        }
    }
    #[cfg(debug_assertions)]
    pub(in crate::git) fn probe_branch_menu(
        &mut self,
        target: bool,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        let h = self.git.board.form.as_ref().unwrap().handle;
        h.update(cx, |_, w, _| self.branch_menu(target, Some(name), w))
            .unwrap();
        let menu = self
            .git
            .board
            .form
            .as_ref()
            .unwrap()
            .selection
            .as_ref()
            .unwrap();
        if target {
            assert_eq!(menu.rows.len(), 2);
            assert!(
                menu.rows
                    .iter()
                    .all(|v| v.is_some_and(|i| !menu.branches[i].remote))
            );
        } else {
            assert_eq!(menu.rows.iter().filter(|v| v.is_none()).count(), 2);
        }
        self.poll_branch_menu(cx);
    }
}
