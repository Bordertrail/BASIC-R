use super::*;
use std::{fs, path::Path};

const MODULE: &str = "deps/依赖, module";
const DIRTY: &str = "child unsaved A";
const UPDATED: &str = "child unsaved B";

// The --edit-check repository and this local origin both live in the same
// temporary directory. Exercise a real .git file and separate object database.
fn prepare(root: &Path, git: &impl Fn(&[&str]) -> String) {
    let source = root.join(".git/local-child");
    let src = source.to_str().unwrap();
    git(&["init", "-q", "-b", "main", src]);
    let commit = |name: &str| {
        fs::write(source.join("data"), name).unwrap();
        git(&["-C", src, "add", "data"]);
        git(&["-C", src, "commit", "-qm", name]);
        git(&["-C", src, "rev-parse", "HEAD"])
    };
    let base = commit("base");
    git(&["-C", src, "switch", "-qc", "topic"]);
    let theirs = commit("incoming");
    git(&["-C", src, "switch", "-q", "main"]);
    let ours = commit("current");
    git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--name",
        "child",
        "--",
        src,
        MODULE,
    ]);
    let record = |id: &str| {
        git(&["-C", MODULE, "switch", "--detach", id.trim()]);
        git(&["add", "--", MODULE]);
        git(&["commit", "-qm", id.trim()]);
    };
    record(&base);
    git(&["switch", "-qc", "link-incoming"]);
    record(&theirs);
    git(&["switch", "-q", "main"]);
    record(&ours);
    git(&["merge", "link-incoming"]);

    let child = root.join(MODULE);
    fs::write(child.join("data"), "child staged").unwrap();
    git(&["-C", MODULE, "add", "data"]);
    fs::write(child.join("data"), DIRTY).unwrap();
    fs::write(child.join("local"), "untracked").unwrap();
    fs::write(root.join("parent.txt"), "parent staged").unwrap();
    git(&["add", "parent.txt"]);
}

impl Workbench {
    pub(crate) fn waiting_for_whole_menu(&self, draft_step: u32, cx: &mut App) -> bool {
        use ConflictOp::*;
        if draft_step > 213 {
            return self.waiting_for_file_probe(draft_step - 213, cx);
        }
        match draft_step.checked_sub(178) {
            Some(13) => !self.whole_picker_ready(0, None, cx),
            Some(14 | 15) => !self.whole_picker_ready(1, None, cx),
            Some(16) => self.conflict.pending != Some(Whole(2)),
            _ => false,
        }
    }
    pub(in crate::git) fn gitlink_probe(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
        git: &impl Fn(&[&str]) -> String,
    ) -> bool {
        use ConflictOp::*;
        let root = self.session.root.clone();
        let child = root.join(MODULE);
        let pointer = |rev: &str| git(&["rev-parse", &format!("{rev}:{MODULE}")]);
        let line = |rev: &str| format!("Subproject commit {}", pointer(rev));
        let unmerged = || {
            git(&["ls-files", "-u", "--", MODULE]).lines().count() == 3
                && pointer(":1") == pointer("HEAD^")
                && pointer(":2") == pointer("HEAD")
                && pointer(":3") == pointer("link-incoming")
        };
        let preserved = |dirty: &str| {
            git(&["-C", MODULE, "rev-parse", "HEAD"]) == pointer("HEAD")
                && git(&["-C", MODULE, "show", ":data"]) == "child staged"
                && fs::read_to_string(child.join("data")).unwrap() == dirty
                && fs::read_to_string(child.join("local")).unwrap() == "untracked"
                && git(&["-C", MODULE, "status", "--porcelain"]) == "MM data\n?? local\n"
                && git(&["show", ":parent.txt"]) == "parent staged"
        };
        if let Some(label) = match step {
            6 => Some(c"gitlink-preview"),
            10 => Some(c"gitlink-conflict"),
            16 => Some(c"gitlink-confirm"),
            24 => Some(c"gitlink-stale"),
            34 => Some(c"gitlink-resolved"),
            _ => None,
        } {
            w.refresh();
            if self.modal == Some(Modal::Conflict) {
                self.capture_conflict(label, cx);
            } else {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(&self.shells[0], label);
            }
        }
        let ok = match step {
            1 => {
                prepare(&root, git);
                self.refresh_git(cx);
                true
            }
            4 | 32 => {
                let staged = step == 32;
                let row = self.git.repo.as_ref().and_then(|r| {
                    r.status.changes.iter().position(|c| {
                        c.path == MODULE
                            && c.submodule
                            && c.unstaged()
                            && if staged { c.staged() } else { c.conflict }
                    })
                });
                if let Some(i) = row {
                    self.select_git(i, staged, cx);
                }
                row.is_some() && self.modal.is_none() && self.git.visible
            }
            7 => {
                let sides = self.git.view.text() == Some(line("HEAD"))
                    && self.git.theirs.text() == Some(line("link-incoming"));
                self.act(Op::Conflict(Open), w, cx);
                sides && self.modal == Some(Modal::Conflict)
            }
            9 | 27 => {
                let c = &self.conflict;
                let form = c.host.as_ref().unwrap();
                self.modal == Some(Modal::Conflict)
                    && c.error.is_none()
                    && !c.editable()
                    && c.snapshot
                        .as_ref()
                        .is_some_and(|s| s.path == MODULE && s.is_submodule())
                    && form.sources[0].text() == Some(line("HEAD^"))
                    && form.sources[1].text() == Some(line("HEAD"))
                    && form.sources[2].text() == Some(line("link-incoming"))
            }
            12 | 19 | 28 => self.conflict.click_whole_menu(cx),
            13 => {
                self.queue_option_key("down");
                true
            }
            14 => self.whole_picker_ready(1, Some(c"gitlink-versions"), cx),
            15 => {
                self.queue_option_key("enter");
                true
            }
            16 => {
                let ready = !self.conflict.menu
                    && self.conflict.pending == Some(Whole(2))
                    && unmerged()
                    && preserved(DIRTY);
                if ready {
                    eprintln!(
                        "Conflict popover attached=true keyboard=true pending_incoming=true unchanged=true"
                    );
                }
                ready
            }
            20 | 29 => {
                if !self.conflict.menu {
                    return false;
                }
                self.act(Op::Conflict(Whole(2)), w, cx);
                !self.conflict.menu && self.conflict.pending == Some(Whole(2))
            }
            17 => {
                self.conflict.answer_prompt(false, cx);
                self.conflict.pending == Some(Whole(2))
            }
            18 => {
                self.modal == Some(Modal::Conflict)
                    && self.conflict.pending.is_none()
                    && !self.git.writing
                    && unmerged()
                    && preserved(DIRTY)
            }
            21 | 30 => {
                if step == 21 {
                    // Same size and porcelain status. An old confirmation must still fail.
                    fs::write(child.join("data"), UPDATED).unwrap();
                }
                self.conflict.answer_prompt(true, cx);
                self.conflict.pending == Some(Whole(2))
            }
            23 => {
                self.modal == Some(Modal::Conflict)
                    && self
                        .conflict
                        .error
                        .as_deref()
                        .is_some_and(|s| s == "磁盘或索引中的冲突已改变。请重新加载后再保存。")
                    && unmerged()
                    && preserved(UPDATED)
            }
            25 => {
                self.act(Op::Conflict(Reload), w, cx);
                self.conflict.loading
            }
            35 => {
                let incoming = pointer("link-incoming");
                let valid = self.git.preview.as_ref().is_some_and(|p| {
                    p.change.path == MODULE
                        && p.staged
                        && p.sides.is_none()
                        && p.text.contains(&format!("+Subproject commit {incoming}"))
                }) && pointer("HEAD") != incoming
                    && pointer("") == incoming
                    && git(&["ls-files", "-u"]).is_empty()
                    && preserved(UPDATED);
                if valid {
                    eprintln!(
                        "Git submodule preview=true cancel=true stale=true parent_index=true child_head=true staged=true dirty=true untracked=true"
                    );
                }
                valid
            }
            _ => true,
        };
        if !ok {
            eprintln!(
                "Git submodule failed step={step} error={:?} conflict={:?}",
                self.git.error, self.conflict.error
            );
        }
        ok
    }
}
