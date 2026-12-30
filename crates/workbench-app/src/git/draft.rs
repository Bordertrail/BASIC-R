// Capture the exact operation before prompting. Never re-read the current
// checkboxes or reuse a previously reviewed restore patch after saving.
use super::*;
use std::path::Path;
use workbench_services::{files::Document, git::Change};
#[derive(PartialEq)]
pub(crate) struct Draft {
    generation: u64,
    reading: u64,
    revision: u64,
    text: String,
    path: PathBuf,
    repo: PathBuf,
    action: AfterSave,
}
#[derive(PartialEq)]
pub(super) enum AfterSave {
    Stage(Arc<[Change]>),
    Ignore(Arc<[Change]>),
    Review(Arc<Preview>, Option<usize>),
    Resolve(Change),
}
impl AfterSave {
    fn affected(&self, relative: &Path) -> bool {
        let touches = |c: &Change| c.affects_document(relative);
        match self {
            Self::Stage(items) => items.iter().any(touches),
            Self::Ignore(_) => relative == Path::new(".gitignore"),
            Self::Review(p, _) => touches(&p.change),
            Self::Resolve(c) => touches(c),
        }
    }
    fn label(&self) -> &'static str {
        tr(match self {
            Self::Stage(_) => "保存并暂存",
            Self::Ignore(_) => "保存并忽略",
            Self::Review(..) => "保存并查看",
            Self::Resolve(_) => "保存并打开冲突",
        })
    }
}
impl Draft {
    fn current(&self, s: &Workbench, saved: bool) -> bool {
        s.git.visible
            && s.git.page == Page::Changes
            && !s.git.navigation_busy()
            && (!s.git.loading || matches!(self.action, AfterSave::Stage(_) | AfterSave::Ignore(_)))
            && !s.editor.saving
            && !s.source.composing()
            && s.git.generation == self.generation
            && s.source.revision() == self.revision
            && s.source.text().as_ref() == Some(&self.text)
            && s.browser.reading == self.reading.wrapping_add(u64::from(saved))
            && s.git.repo.as_ref().is_some_and(|r| r.root == self.repo)
            && s.browser
                .document
                .as_ref()
                .is_some_and(|d| d.path == self.path)
    }
}
impl Workbench {
    pub(super) fn save_before_git(
        &mut self,
        action: AfterSave,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(doc), Some(repo)) = (&self.browser.document, &self.git.repo) else {
            return false;
        };
        let path = self.session.root.join(&doc.path);
        if !path
            .strip_prefix(&repo.root)
            .is_ok_and(|p| action.affected(p))
            || !self.unsaved()
        {
            return false;
        }
        if self.modal.is_some() || self.editor.saving || self.source.composing() {
            return true;
        }
        let Some(text) = self.source.text() else {
            self.git.error = Some(tr("无法读取编辑内容，未保存").into());
            cx.notify();
            return true;
        };
        let name = doc.path.file_name().unwrap_or_default().to_string_lossy();
        let title = tr("保存对 {} 的改动？").replace("{}", &name);
        if !ghostty_host::titles::begin_confirm_prompt(w, [&title, "", tr("取消"), action.label()])
        {
            self.git.error = Some(tr("无法打开保存确认窗口。").into());
            cx.notify();
            return true;
        }
        let plan = Draft {
            text,
            generation: self.git.generation,
            reading: self.browser.reading,
            revision: self.source.revision(),
            path: doc.path.clone(),
            repo: repo.root.clone(),
            action,
        };
        self.open_modal(Modal::GitSave(Arc::new(plan)), w, cx);
        true
    }
    pub(crate) fn confirm_git_save(
        &mut self,
        plan: Arc<Draft>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ghostty_host::titles::close_prompt(w, ghostty_host::titles::ClosePrompt::Poll)
            != Some(true)
        {
            return;
        }
        self.act(Op::Escape, w, cx);
        if !plan.current(self, false) || !self.unsaved() {
            self.git.error = Some(tr("文档已更改。请关闭此预览后重新查看。").into());
            cx.notify();
            return;
        }
        self.save_editor(Some(Intent::GitSave(plan)), w, cx);
    }
    pub(crate) fn after_git_save(
        &mut self,
        plan: Arc<Draft>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() || !plan.current(self, true) || self.unsaved() {
            self.git.error = Some(tr("文件已保存，Git 状态已更改，请重新检查。").into());
            cx.notify();
            return;
        }
        let repo = self.git.repo.clone().unwrap();
        let saved = self.browser.document.clone().unwrap();
        let english = language::english_enabled();
        let root = self.session.root.clone();
        self.git.cancel_selection();
        self.git.writing = true;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let request = plan.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let disk = Document::read(&root, &saved.path)?;
                    if !saved.same_baseline(&disk) {
                        return Err(std::io::Error::other(tr(
                            "文件已保存，Git 状态已更改，请重新检查。",
                        )));
                    }
                    match &request.action {
                        AfterSave::Stage(items) => repo.batch_stage(items, false)?,
                        AfterSave::Ignore(items) => repo.ignore(items)?,
                        AfterSave::Review(old, hunk) => {
                            return repo.review_restore(old, *hunk, english).map(Some);
                        }
                        AfterSave::Resolve(_) => {}
                    }
                    Ok(None)
                })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.git.writing = false;
                let valid = plan.current(s, true) && s.modal.is_none() && !s.unsaved();
                match result {
                    Err(e) => s.reload_after_failure(e, cx),
                    Ok(_) if !valid => s.refresh_git(cx),
                    Ok(Some(review)) => s.present_restore(review, w, cx),
                    Ok(None) if matches!(plan.action, AfterSave::Resolve(_)) => {
                        s.conflict_op(ConflictOp::Open, w, cx)
                    }
                    Ok(None) => {
                        s.refresh_tree(cx);
                        s.refresh_git(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn git_draft_check(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        use ghostty_host::titles::{ClosePrompt, close_prompt};
        let root = self.session.root.clone();
        let path = root.join("save.txt");
        let git = |args: &[&str]| {
            let out = std::process::Command::new("/usr/bin/git")
                .current_dir(&root)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args(args)
                .output()
                .unwrap();
            if args.first() == Some(&"merge") {
                assert_eq!(out.status.code(), Some(1));
            } else {
                assert!(
                    out.status.success(),
                    "git {args:?}: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            String::from_utf8(out.stdout).unwrap()
        };
        let disk = || std::fs::read_to_string(&path).unwrap();
        let index = || git(&["show", ":save.txt"]);
        let ok = match n {
            1 => {
                std::fs::write(&path, "base").unwrap();
                git(&["add", "--", "save.txt"]);
                std::fs::write(&path, "disk").unwrap();
                self.read_file("save.txt".into(), w, cx);
                true
            }
            5 => {
                self.source.load("编辑😀");
                self.act(Op::Git, w, cx);
                self.unsaved()
            }
            6 => {
                self.switch_page(Page::Changes, w, cx);
                true
            }
            7 | 24 | 36 => {
                let Some(i) = self
                    .git
                    .repo
                    .as_ref()
                    .and_then(|r| r.status.changes.iter().position(|c| c.path == "save.txt"))
                else {
                    eprintln!("Git draft no row {n}");
                    w.remove_window();
                    return;
                };
                self.select_git(i, false, cx);
                true
            }
            8 | 14 | 26 | 38 => {
                self.act(Op::StageGit, w, cx);
                matches!(self.modal, Some(Modal::GitSave(_)))
            }
            11 => {
                self.act(Op::Confirm, w, cx);
                close_prompt(w, ClosePrompt::TestCancel);
                matches!(self.modal, Some(Modal::GitSave(_)))
            }
            13 => self.modal.is_none() && disk() == "disk" && index() == "base" && self.unsaved(),
            16 => {
                self.source.load("更新😀");
                close_prompt(w, ClosePrompt::TestClose);
                true
            }
            18 => {
                let valid =
                    self.modal.is_none() && disk() == "disk" && index() == "base" && self.unsaved();
                self.act(Op::GitAction(Action::Restore(false)), w, cx);
                valid && matches!(self.modal, Some(Modal::GitSave(_)))
            }
            20 | 28 => {
                close_prompt(w, ClosePrompt::TestClose);
                true
            }
            23 => {
                let valid = matches!(&self.modal,Some(Modal::Restore(p)) if p.hunk().is_none() && p.text().contains("更新"))
                    && disk() == "更新😀"
                    && index() == "base";
                self.act(Op::Escape, w, cx);
                self.source.load("暂存😀");
                valid
            }
            34 => {
                let valid = disk() == "暂存😀" && index() == "暂存😀" && !self.unsaved();
                std::fs::write(&path, "external").unwrap();
                self.source.load("禁止覆盖");
                self.refresh_git(cx);
                valid
            }
            40 => {
                std::fs::write(&path, "changed").unwrap();
                close_prompt(w, ClosePrompt::TestClose);
                true
            }
            45 => {
                let valid = self.unsaved()
                    && disk() == "changed"
                    && index() == "暂存😀"
                    && self.browser.error.is_some();
                if valid {
                    eprintln!(
                        "Git draft cancel=true stale=true review=true stage=true conflict_blocked=true"
                    );
                }
                std::fs::write(root.join(".gitignore"), "# original\n").unwrap();
                std::fs::write(root.join("ignored.tmp"), "keep").unwrap();
                self.read_file(".gitignore".into(), w, cx);
                valid
            }
            48 => {
                let valid = self.modal == Some(Modal::Unsaved);
                self.act(Op::Discard, w, cx);
                valid
            }
            52 | 67 | 81 => {
                let (name, content) = match n {
                    52 => (".gitignore", "# 自定义"),
                    67 => ("save.txt", "批量暂存"),
                    _ => ("merge.txt", "我的合并草稿"),
                };
                let valid = self
                    .browser
                    .document
                    .as_ref()
                    .is_some_and(|d| d.path == Path::new(name))
                    && !self.git.visible;
                self.source.load(content);
                self.act(Op::Git, w, cx);
                valid && self.unsaved()
            }
            54 | 83 => {
                let path = if n == 54 { "ignored.tmp" } else { "merge.txt" };
                let Some(i) = self
                    .git
                    .repo
                    .as_ref()
                    .and_then(|r| r.status.changes.iter().position(|c| c.path == path))
                else {
                    eprintln!("Git draft missing {path}");
                    w.remove_window();
                    return;
                };
                self.select_git(i, false, cx);
                true
            }
            55 | 85 => {
                self.act(
                    if n == 55 {
                        Op::GitAction(Action::Ignore(false))
                    } else {
                        Op::Conflict(ConflictOp::Open)
                    },
                    w,
                    cx,
                );
                matches!(self.modal, Some(Modal::GitSave(_)))
            }
            58 | 72 | 88 => {
                close_prompt(w, ClosePrompt::TestClose);
                true
            }
            62 => {
                let valid = std::fs::read_to_string(root.join(".gitignore")).unwrap()
                    == "# 自定义\n/ignored.tmp\n"
                    && git(&["check-ignore", "ignored.tmp"]) == "ignored.tmp\n"
                    && std::fs::read_to_string(root.join("ignored.tmp")).unwrap() == "keep";
                std::fs::write(root.join("also.txt"), "two").unwrap();
                self.read_file("save.txt".into(), w, cx);
                valid
            }
            69 => {
                for file in ["save.txt", "also.txt"] {
                    let i = self
                        .git
                        .repo
                        .as_ref()
                        .unwrap()
                        .status
                        .changes
                        .iter()
                        .position(|c| c.path == file)
                        .unwrap();
                    self.check_change(i, false, cx);
                }
                self.select_git(0, false, cx);
                let read = self.git.pending_selection();
                self.act(Op::GitAction(Action::Batch(false)), w, cx);
                matches!(self.modal, Some(Modal::GitSave(_)))
                    && !read.cancelled()
                    && !self.git.writing
            }
            76 => {
                let valid = index() == "批量暂存"
                    && git(&["show", ":also.txt"]) == "two"
                    && git(&["ls-files", "--", ".gitignore"]).is_empty();
                let conflict = root.join("merge.txt");
                std::fs::write(&conflict, "base").unwrap();
                git(&["add", "merge.txt"]);
                git(&["commit", "-qm", "base"]);
                git(&["switch", "-qc", "other"]);
                std::fs::write(&conflict, "other").unwrap();
                git(&["commit", "-qam", "other"]);
                git(&["switch", "-q", "main"]);
                std::fs::write(&conflict, "main").unwrap();
                git(&["commit", "-qam", "main"]);
                git(&["merge", "other"]);
                self.read_file("merge.txt".into(), w, cx);
                valid
            }
            92 => {
                if self.modal == Some(Modal::Conflict)
                    && self.conflict.editor_text().as_deref() == Some("我的合并草稿")
                    && std::fs::read_to_string(root.join("merge.txt")).unwrap() == "我的合并草稿"
                    && git(&["ls-files", "-u", "merge.txt"]).lines().count() == 3
                {
                    eprintln!("Git draft ignore=true batch=true merge=true index_unresolved=true");
                } else {
                    eprintln!(
                        "Git draft merge failed {:?} {:?}",
                        self.git.error, self.conflict.error
                    );
                }
                self.act(Op::Escape, w, cx);
                self.refresh_git(cx);
                self.modal.is_none()
            }
            95 => {
                self.act(Op::FinishGit(false), w, cx);
                let blocked = !self.git.writing;
                self.act(Op::FinishGit(true), w, cx);
                self.act(Op::Confirm, w, cx);
                blocked && matches!(self.modal, Some(Modal::Abort("merge", _))) && !self.git.writing
            }
            98 => {
                close_prompt(w, ClosePrompt::TestCancel);
                true
            }
            102 | 109 => {
                let valid = self.modal.is_none()
                    && git(&["ls-files", "-u", "merge.txt"]).lines().count() == 3
                    && std::fs::read_to_string(root.join("merge.txt")).unwrap() == "我的合并草稿";
                self.act(Op::FinishGit(true), w, cx);
                valid && matches!(self.modal, Some(Modal::Abort("merge", _)))
            }
            105 => {
                self.git.generation += 1;
                close_prompt(w, ClosePrompt::TestClose);
                true
            }
            112 => {
                close_prompt(w, ClosePrompt::TestClose);
                true
            }
            117 => {
                if self.modal.is_none()
                    && git(&["ls-files", "-u", "merge.txt"]).is_empty()
                    && std::fs::read_to_string(root.join("merge.txt")).unwrap() == "main"
                    && !root.join(".git/MERGE_HEAD").exists()
                {
                    eprintln!(
                        "Git abort unresolved_blocked=true cancel=true expired=true confirmed=true"
                    );
                    true
                } else {
                    eprintln!(
                        "Git abort failed {:?} {:?}",
                        self.git.error, self.git.failure
                    );
                    false
                }
            }
            118 => {
                self.read_file("save.txt".into(), w, cx);
                true
            }
            121 => {
                let ok = self
                    .browser
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.path == Path::new("save.txt"))
                    && !self.git.visible;
                self.source.load("切换草稿😀");
                self.act(Op::Git, w, cx);
                ok && self.unsaved()
            }
            124 | 130 | 139 | 149 => {
                use workbench_services::git::Destination;
                let Some(repo) = self.git.repo.clone() else {
                    return w.remove_window();
                };
                if n == 139 || n == 149 {
                    self.source.load(if n == 139 {
                        "保存后审查"
                    } else {
                        "不能覆盖"
                    });
                }
                self.review_destination(
                    repo,
                    Destination::NewAtHead("draft-target".into()),
                    n == 124,
                    w,
                    cx,
                );
                self.modal == Some(Modal::Unsaved) && !self.git.writing
            }
            126 | 132 | 141 | 151 => {
                if n == 151 {
                    std::fs::write(&path, "外部改动").unwrap();
                }
                close_prompt(
                    w,
                    match n {
                        126 => ClosePrompt::TestCancel,
                        132 => ClosePrompt::TestDiscard,
                        _ => ClosePrompt::TestClose,
                    },
                );
                self.modal == Some(Modal::Unsaved)
            }
            129 => {
                self.modal.is_none()
                    && self.unsaved()
                    && self.source.text().as_deref() == Some("切换草稿😀")
                    && disk() == "批量暂存"
                    && git(&["branch", "--show-current"]).trim() == "main"
            }
            137 | 146 => {
                let saved = n == 146;
                let expected = if saved {
                    "保存后审查"
                } else {
                    "批量暂存"
                };
                let ok = self.modal == Some(Modal::Switch)
                    && !self.unsaved()
                    && self.git.board.pending.as_ref().is_some_and(|review| {
                        review.destination.name() == "draft-target"
                            && review
                                .status
                                .changes
                                .iter()
                                .any(|item| item.path == "save.txt")
                                == saved
                    })
                    && disk() == expected
                    && index() == "批量暂存";
                self.act(Op::Escape, w, cx);
                ok
            }
            155 => {
                let ok = self.unsaved()
                    && self.modal.is_none()
                    && self.browser.error.is_some()
                    && disk() == "外部改动"
                    && index() == "批量暂存"
                    && self.source.text().as_deref() == Some("不能覆盖")
                    && git(&["branch", "--show-current"]).trim() == "main"
                    && git(&["branch", "--list", "draft-target"]).is_empty();
                if ok {
                    eprintln!(
                        "Git switch draft cancel=true discard=true save=true conflict=true branch_preserved=true"
                    );
                    std::fs::write(&path, index()).unwrap();
                    self.source.load("保存后审查");
                }
                ok
            }
            157..=178 => self.restore_probe(n - 156, w, cx, &git),
            179..=213 => self.gitlink_probe(n - 178, w, cx, &git),
            214.. => self.merge_file_probe(n - 213, w, cx),
            _ => true,
        };
        if !ok {
            eprintln!(
                "Git draft failed step={n} disk={} index={} error={:?} modal={} dirty={}",
                disk(),
                index(),
                self.git.error,
                self.modal.is_some(),
                self.unsaved()
            );
            w.remove_window();
        }
    }
}
