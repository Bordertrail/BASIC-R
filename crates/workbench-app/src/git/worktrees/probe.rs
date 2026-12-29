//! --history uses a private repository and solely local linked checkouts.
use super::*;
use crate::git::list_probe::git_text;
use std::fs;

const SIDE: &str = "关联-00-长目录名-用于检查完整路径和选中文字😀";
const LAST: &str = "关联-99-分离";

fn prepare(root: &std::path::Path) {
    let git = |args: &[&str]| git_text(root, args);
    git(&[
        "worktree",
        "add",
        "-qb",
        "工作树/带有很长名称的本地分支-测试-尾部",
        SIDE,
        "HEAD",
    ]);
    git(&["worktree", "lock", "--reason", "正在使用", SIDE]);
    for n in 1..=12 {
        git(&[
            "worktree",
            "add",
            "-q",
            "--detach",
            &format!("关联-{n:02}"),
            "HEAD",
        ]);
    }
    git(&["worktree", "add", "-q", "--detach", LAST, "HEAD"]);
    let side = root.join(SIDE);
    fs::write(side.join("暂存.txt"), "staged\n").unwrap();
    git_text(&side, &["add", "--", "暂存.txt"]);
    fs::write(side.join("暂存.txt"), "edited\n").unwrap();
    fs::create_dir(side.join("未跟踪")).unwrap();
    for n in 0..4 {
        fs::write(side.join("未跟踪").join(format!("文件 {n}")), "保留").unwrap();
    }
}

impl Trees {
    fn copied(&self) -> bool {
        let Some(tree) = self.selected() else {
            return false;
        };
        self.path_label.visible()
            && self.oid_label.visible()
            && self
                .path_label
                .copied(&tree.directory.display().to_string())
            && tree
                .oid
                .as_ref()
                .is_some_and(|id| self.oid_label.copied(&id[..12]))
    }
    fn in_view(&self, idx: usize) -> bool {
        self.scroll.bounds_for_item(idx).is_some_and(|row| {
            let y = row.top() + self.scroll.offset().y;
            let bounds = self.scroll.bounds();
            y >= bounds.top() - px(1.) && y + row.size.height <= bounds.bottom() + px(1.)
        })
    }
}

impl Workbench {
    pub(in crate::git) fn linked_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        assert!(self.mode == Mode::EditTest);
        let root = self.session.root.clone();
        let side = root.join(SIDE);
        let last = root.join(LAST);
        let trees = &self.git.trees;
        let selected = |path: &PathBuf| trees.selected.as_ref() == Some(path);
        let status = |counts| trees.status.as_ref().is_some_and(|s| s.counts() == counts);
        let shot = |label: &std::ffi::CStr, w: &mut Window, cx: &mut Context<Self>| {
            crate::prepare_snapshot(w, cx);
            self.engine.fixture_screenshot(&self.shells[0], label);
            true
        };
        let key = |value: &'static str, w: &mut Window, cx: &mut Context<Self>| {
            w.defer(cx, move |w, cx| {
                w.dispatch_keystroke(Keystroke::parse(value).unwrap(), cx);
            });
            true
        };
        if self.git.loading || self.git.writing || self.modal.is_some() {
            return false;
        }
        match n {
            1 => {
                prepare(&root);
                self.switch_page(Page::Worktrees, w, cx);
                true
            }
            2 => {
                selected(&root)
                    && trees.entries.len() == 15
                    && trees.statuses.len() == 1
                    && trees.copied()
                    && shot(c"worktrees-current", w, cx)
            }
            3 => {
                self.focus_git_list(w, cx);
                key("down", w, cx)
            }
            4 => {
                selected(&side)
                    && status([1, 1, 1, 0])
                    && trees
                        .selected()
                        .is_some_and(|t| t.locked && t.branch.is_some())
                    && trees.copied()
                    && shot(c"worktrees-locked", w, cx)
            }
            5 => {
                fs::write(side.join("额外文件.txt"), "next").unwrap();
                self.select_worktree(3, cx);
                let token = self.git.trees.reading.clone().unwrap();
                self.select_worktree(4, cx);
                assert!(token.cancelled());
                let second = self.git.trees.reading.clone().unwrap();
                self.select_worktree(1, cx);
                assert!(second.cancelled() && !self.git.loading);
                true
            }
            6 => {
                if !selected(&side) || !status([1, 1, 1, 0]) || trees.statuses.len() != 2 {
                    return false;
                }
                self.refresh_git(cx);
                true
            }
            7 => selected(&side) && status([1, 1, 2, 0]) && trees.copied() && key("end", w, cx),
            8 => {
                selected(&last)
                    && status([0, 0, 0, 0])
                    && trees.in_view(14)
                    && trees.copied()
                    && shot(c"worktrees-detached", w, cx)
            }
            9 => {
                fs::rename(&last, root.join("移动后")).unwrap();
                self.open_worktree(w, cx);
                assert!(self.git.trees.opening);
                true
            }
            10 => {
                trees.error.as_ref().is_some_and(|s| {
                    s.contains(LAST) && trees.error_label.visible() && trees.error_label.copied(s)
                }) && trees.in_view(14)
                    && projects::windows(cx).len() == 1
                    && shot(c"worktrees-open-failed", w, cx)
            }
            11 => {
                self.refresh_git(cx);
                true
            }
            12 => {
                selected(&last)
                    && trees.selected().is_some_and(|t| t.prunable && !t.available)
                    && trees.error.is_none()
                    && trees.in_view(14)
                    && shot(c"worktrees-prunable", w, cx)
            }
            13 => {
                let target = root.join("关联-01");
                fs::rename(target.join(".git"), target.join("指针备份")).unwrap();
                self.select_worktree(2, cx);
                true
            }
            14 => {
                selected(&root.join("关联-01"))
                    && trees.status.is_none()
                    && trees.error.is_none()
                    && self.git.error.is_none()
                    && shot(c"worktrees-unavailable", w, cx)
            }
            15 => {
                let target = root.join("关联-01");
                fs::rename(target.join("指针备份"), target.join(".git")).unwrap();
                self.select_worktree(0, cx);
                self.select_worktree(2, cx);
                true
            }
            16 => {
                selected(&root.join("关联-01"))
                    && status([0, 0, 0, 0])
                    && trees.copied()
                    && key("home", w, cx)
            }
            17 => {
                if !selected(&root) || !trees.in_view(0) || !trees.copied() {
                    return false;
                }
                assert_eq!(
                    fs::read_to_string(side.join("暂存.txt")).unwrap(),
                    "edited\n"
                );
                assert_eq!(git_text(&side, &["show", ":暂存.txt"]), "staged\n");
                eprintln!(
                    "Worktrees count=15 copy=true cached=true refreshed=true cancelled=true stale_blocked=true prunable=true retry=true scroll=true"
                );
                w.remove_window();
                true
            }
            _ => false,
        }
    }
}
