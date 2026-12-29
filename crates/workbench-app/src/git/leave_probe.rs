//! Only entered by --edit-check. The repository, identity, and local
//! upstream all live inside the fresh disposable edit fixture.
use super::*;
use ghostty_host::titles::{self, ClosePrompt, close_prompt};
use list_probe::git_text;

impl Workbench {
    pub(crate) fn leave_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        assert!(self.mode == Mode::EditTest);
        let root = self.session.root.clone();
        let git = |args: &[&str]| git_text(&root, args);
        let file = root.join("笔记.txt");
        let disk = || std::fs::read_to_string(&file).unwrap();
        let stashes = || git(&["stash", "list"]).lines().count();
        let answering = |w: &Window, op| {
            close_prompt(w, op);
            true
        };
        let ok = match n {
            1 => {
                git(&["config", "--local", "user.name", "Fixture"]);
                git(&["config", "--local", "user.email", "fixture@example.invalid"]);
                std::fs::write(&file, "base").unwrap();
                git(&["add", "--", "笔记.txt", "编辑.txt"]);
                git(&["commit", "-qm", "base"]);
                git(&["switch", "-qc", "incoming"]);
                std::fs::write(root.join("incoming.txt"), "upstream").unwrap();
                git(&["add", "--", "incoming.txt"]);
                git(&["commit", "-qm", "Incoming"]);
                git(&["switch", "-q", "main"]);
                git(&["branch", "--set-upstream-to=incoming", "main"]);
                self.read_file("笔记.txt".into(), w, cx);
                true
            }
            5 => {
                let loaded = self.source.text().as_deref() == Some("base");
                self.source.load("保存到储藏😀");
                self.select_workspace_pane(true, w, cx);
                loaded && self.unsaved()
            }
            7 => {
                self.switch_page(Page::Stash, w, cx);
                true
            }
            10 | 20 => {
                self.act(Op::SaveStash, w, cx);
                self.modal == Some(Modal::Stash) && stashes() == 0 && self.unsaved()
            }
            12 | 22 => {
                self.fill_git_form("临时储藏", None);
                self.probe_sheet_action(Op::Confirm, cx);
                true
            }
            15 | 25 | 35 | 43 | 69 | 78 | 94 | 106 | 121 => {
                let choice = match n {
                    15 | 35 | 69 | 121 => ClosePrompt::TestCancel,
                    25 => ClosePrompt::TestClose,
                    _ => ClosePrompt::TestDiscard,
                };
                self.modal == Some(Modal::Unsaved) && !self.git.writing && answering(w, choice)
            }
            18 => self.modal.is_none() && self.unsaved() && stashes() == 0 && disk() == "base",
            30 => {
                let ok = self.modal.is_none()
                    && self.git.error.is_none()
                    && self.git.failure.is_none()
                    && !self.unsaved()
                    && stashes() == 1
                    && disk() == "base"
                    && git(&["show", "stash@{0}:笔记.txt"]) == "保存到储藏😀";
                if ok {
                    eprintln!("Git leave stash_cancel=true saved=true reviewed=true");
                }
                self.source.load("保留的草稿");
                ok
            }
            32 | 40 => {
                self.act(Op::Revision(RevisionAction::Apply), w, cx);
                self.modal == Some(Modal::Unsaved)
            }
            38 => self.unsaved() && disk() == "base" && stashes() == 1,
            48 => {
                let ok = self.modal.is_none()
                    && !self.unsaved()
                    && disk() == "保存到储藏😀"
                    && stashes() == 1;
                self.source.load("删除储藏不丢失编辑");
                ok
            }
            49 | 56 => {
                self.act(Op::Revision(RevisionAction::Drop), w, cx);
                self.git_prompt_open() && self.unsaved()
            }
            51 | 58 => {
                let marked = titles::fixture_git_alert(w, "stash@{0}", true);
                marked
                    && answering(
                        w,
                        if n == 51 {
                            ClosePrompt::TestCancel
                        } else {
                            ClosePrompt::TestClose
                        },
                    )
            }
            54 => self.modal.is_none() && stashes() == 1 && self.unsaved(),
            62 => {
                let valid = self.modal.is_none()
                    && self.unsaved()
                    && stashes() == 0
                    && disk() == "保存到储藏😀"
                    && self.source.text().as_deref() == Some("删除储藏不丢失编辑");
                if valid {
                    eprintln!(
                        "Git leave apply_cancel=true apply_discard=true drop_destructive=true drop_dirty_preserved=true"
                    );
                }
                self.switch_page(Page::Sync, w, cx);
                valid
            }
            66 | 75 => {
                self.act(Op::Sync(SyncOp::Pull), w, cx);
                self.modal == Some(Modal::Unsaved) && !root.join("incoming.txt").exists()
            }
            72 => {
                self.modal.is_none()
                    && self.unsaved()
                    && git(&["log", "-1", "--format=%s"]).trim() == "base"
            }
            83 => {
                let valid = !self.unsaved()
                    && root.join("incoming.txt").is_file()
                    && git(&["log", "-1", "--format=%s"]).trim() == "Incoming";
                if valid {
                    eprintln!("Git leave pull_cancel=true local_fast_forward=true");
                }
                self.switch_page(Page::History, w, cx);
                valid
            }
            88 | 100 => {
                self.source.load("未保存文档");
                self.act(Op::Revision(RevisionAction::Revert), w, cx);
                self.git_prompt_open() && self.unsaved()
            }
            90 | 102 | 117 | 127 => {
                let title = tr(if n <= 102 {
                    "回退此提交？"
                } else {
                    "拣选此提交？"
                });
                titles::fixture_git_alert(w, title, false) && answering(w, ClosePrompt::TestClose)
            }
            93 => {
                self.git.generation += 1;
                self.modal == Some(Modal::Unsaved)
            }
            97 => {
                let ok = self.modal.is_none()
                    && !self.git.writing
                    && self.git.error.is_some()
                    && root.join("incoming.txt").is_file();
                self.refresh_git(cx);
                ok
            }
            111 => {
                let ok = !root.join("incoming.txt").exists()
                    && !self.unsaved()
                    && self.git.failure.is_none();
                let Some(i) = self
                    .git
                    .timeline
                    .data
                    .entries
                    .iter()
                    .position(|r| r.subject == "Incoming")
                else {
                    return w.remove_window();
                };
                self.select_revision(i, None, cx);
                ok
            }
            115 | 125 => {
                self.source.load("拣选时不能丢失");
                self.act(Op::Revision(RevisionAction::Pick), w, cx);
                self.git_prompt_open() && self.unsaved()
            }
            124 => self.unsaved() && self.modal.is_none() && !root.join("incoming.txt").exists(),
            131 => self.modal == Some(Modal::Unsaved) && answering(w, ClosePrompt::TestDiscard),
            137 => {
                let ok = !self.unsaved()
                    && self.modal.is_none()
                    && self.git.failure.is_none()
                    && root.join("incoming.txt").exists()
                    && disk() == "保存到储藏😀"
                    && git(&["log", "-1", "--format=%s"]).trim() == "Incoming";
                if ok {
                    eprintln!(
                        "Git leave stale=true revert=true pick_cancel=true pick=true disk_preserved=true"
                    );
                    w.remove_window();
                }
                ok
            }
            _ => true,
        };
        if !ok {
            eprintln!(
                "Git leave failed step={n} page={:?} error={:?} failure={:?} modal={} dirty={} waiting={} writing={}",
                self.git.page,
                self.git.error,
                self.git.failure,
                self.modal.is_some(),
                self.unsaved(),
                self.git_prompt_open(),
                self.git.writing
            );
            w.remove_window();
        }
    }
}
