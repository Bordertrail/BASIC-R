//! Exercise the real sheet owners in disposable edit-check processes.
use super::super::list_probe::{command, git_text};
use super::*;
use ghostty_host::titles::{self, SheetAction};
use std::cell::Cell;

type Attached = Rc<dyn Fn(&mut App) -> bool>;
struct Attachment(Attached);
impl Global for Attachment {}

pub(crate) fn watch<T: Render>(
    child: WindowHandle<T>,
    owner: AnyWindowHandle,
    parent: isize,
    cx: &mut Context<T>,
) {
    let Ok(expected) = std::env::var("WB_PARENT_SHEET") else {
        return;
    };
    if !std::any::type_name::<T>().ends_with(&expected) {
        return;
    }
    let removed = Rc::new(Cell::new(false));
    let seen = removed.clone();
    let token = cx.on_window_closed(move |_, id| {
        if id == owner.window_id() {
            seen.set(true);
        }
    });
    cx.on_release(move |_, _| {
        eprintln!(
            "Child released type={expected} after_owner={}",
            removed.get()
        );
        drop(token);
    })
    .detach();
    cx.set_global(Attachment(Rc::new(move |cx| {
        child
            .update(cx, |_, w, _| {
                titles::config_sheet(w, parent, SheetAction::Attached)
            })
            .unwrap_or(false)
    })));
}

impl Workbench {
    pub(crate) fn parent_probe(
        &mut self,
        kind: &str,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        assert!(self.mode == Mode::EditTest);
        if let Some(a) = cx.try_global::<Attachment>().map(|v| v.0.clone()) {
            if !a(cx) {
                return false;
            }
            eprintln!("Child attached type={kind}");
            if kind == "ConfigSheet" {
                let launcher = cx
                    .windows()
                    .iter()
                    .find_map(|v| v.downcast::<crate::launcher::Launcher>())
                    .unwrap();
                launcher.update(cx, |_, w, _| w.remove_window()).unwrap();
            }
            w.remove_window();
            return true;
        }
        if kind == "ConfigSheet" && n < 817 {
            self.check_editing(n, w, cx);
            return true;
        }
        let root = self.session.root.clone();
        let path = root.join("编辑.txt");
        let git = |args: &[&str]| git_text(&root, args);
        match (n, kind) {
            (1, "SearchSheet") => self.open_finder("编辑".into(), w, cx),
            (1, "StyleWindow") => self.act(Op::Font(crate::fonts::Action::Open), w, cx),
            (1, "ContextSheet") => self.act(Op::Basket, w, cx),
            (1, "config::ReviewWindow") => {
                std::fs::write(root.join("composer.json"), "{}").unwrap();
                self.show_tools(true, w, cx);
            }
            (2, "config::ReviewWindow") => {
                if self.tools.loading {
                    return false;
                }
                self.act(Op::Task(crate::tools::Action::Configure), w, cx);
            }
            (1, "ClipHost") => self.clip_check(1, w, cx),
            (2, "ClipHost") => self.clip_check(2, w, cx),
            (_, "ClipHost") => {
                self.poll_clip(w, cx);
                return false;
            }
            (1, _) => {
                git(&["config", "--local", "user.name", "Fixture"]);
                git(&["config", "--local", "user.email", "fixture@example.invalid"]);
                git(&["add", "--", "编辑.txt"]);
                git(&["commit", "-qm", "base"]);
                if kind == "ConflictHost" {
                    git(&["switch", "-qc", "other"]);
                    std::fs::write(&path, "incoming\n").unwrap();
                    git(&["commit", "-qam", "incoming"]);
                    git(&["switch", "-q", "main"]);
                    std::fs::write(&path, "local\n").unwrap();
                    git(&["commit", "-qam", "local"]);
                    assert_eq!(
                        command(&root)
                            .args(["merge", "other"])
                            .output()
                            .unwrap()
                            .status
                            .code(),
                        Some(1)
                    );
                }
                if matches!(kind, "ReviewSheet" | "HistoryHost") {
                    self.read_file("编辑.txt".into(), w, cx);
                } else {
                    self.act(Op::Git, w, cx)
                }
            }
            (2, "ReviewSheet") => {
                if self.browser.document.is_none() {
                    return false;
                }
                assert!(self.source.edit_probe());
                self.review(false, w, cx);
            }
            (2, "HistoryHost") => {
                self.poll_file_git(w, cx);
                if self.file_git.file.is_none() {
                    return false;
                }
                self.open_file_history(false, w, cx);
            }
            (2, _) if self.modal.is_some() || self.git.loading || self.git.repo.is_none() => {
                return false;
            }
            (2, "RoundHost") => self.round_action(git::RoundOp::Show, w, cx),
            (2, "SyncHost") => self.sync_op(git::SyncOp::Manage, w, cx),
            (2, "BranchHost") => self.branch_op(git::BranchOp::New, w, cx),
            (2, "review_host::ReviewWindow") => self.open_amend(w, cx),
            (2, "ConflictHost") => self.switch_page(Page::Changes, w, cx),
            (3, "ConflictHost") => {
                if self.git.loading {
                    return false;
                }
                self.select_git(0, false, cx);
            }
            (4, "ConflictHost") => {
                if self.git.loading || self.git.preview.is_none() {
                    return false;
                }
                self.conflict_op(git::ConflictOp::Open, w, cx)
            }
            _ => return false,
        }
        true
    }
}
