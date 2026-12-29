// Runs exclusively in Mode::EditTest, whose root is a new private directory.
use super::*;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use workbench_services::git::file::File;
use workbench_services::git::remotes::Edit;

pub(super) fn command(dir: &std::path::Path) -> Command {
    let mut git = Command::new("/usr/bin/git");
    git.current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    git
}
pub(super) fn seed(dir: &std::path::Path) {
    let mut import = command(dir)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = import.stdin.take().unwrap();
    for i in 0..146 {
        let title = format!("跨页记录 {i:03}");
        let body = if i == 145 {
            "首行😀\n".repeat(35000)
        } else {
            format!("第 {i:03} 行\n")
        };
        // Blaming this unchanged line must find a commit before page one.
        let body = format!("文件历史保留行\n{body}");
        writeln!(pipe,"commit refs/heads/main\ncommitter Tester <test@example.invalid> {} +0000\ndata {}\n{title}\nM 100644 inline pages.txt\ndata {}\n{body}\n",1700000000+i,title.len(),body.len()).unwrap();
    }
    writeln!(pipe, "done").unwrap();
    drop(pipe);
    assert!(import.wait().unwrap().success());
    for args in [
        &["checkout", "main", "--", "pages.txt"][..],
        &["branch", "comparison", "HEAD~4"],
        &["init", "--bare", "-qb", "main", ".git/page-remote"],
        &["init", "--bare", "-qb", "main", ".git/page-alternative"],
        &["remote", "add", "origin", ".git/page-remote"],
    ] {
        assert!(command(dir).args(args).status().unwrap().success());
    }
}
impl Workbench {
    // Wait for the actual native read-only view. Repository completion can
    // precede the sheet's next Metal frame by several event loop iterations.
    pub(crate) fn git_lists_waiting(&self, n: u32, cx: &mut App) -> bool {
        match n {
            5 | 26 if self.modal == Some(Modal::Sync) => {
                let waiting = !self.sync.diff_rendered();
                if waiting {
                    self.sync.refresh_fixture(cx);
                }
                return waiting;
            }
            116 | 131 if self.modal == Some(Modal::Remotes) => {
                return !self.sync.remote_rendered(cx);
            }
            // Attached is an NSWindow state. AppKit can still be waiting for
            // the first GPUI frame with the actual message and diff views.
            138 | 140 | 144 | 148 | 152 | 158 if self.modal == Some(Modal::Amend) => {
                let reviews = &self.git.reviews;
                let diff_visible = !matches!(n, 140 | 158);
                let ready = !self.git.amend.loading
                    && reviews.input().is_some_and(Pane::fixture_attached)
                    && reviews
                        .diff()
                        .is_some_and(|p| p.fixture_attached() == diff_visible);
                if !ready {
                    reviews.refresh_fixture(cx);
                }
                return !ready;
            }
            260 => return self.round.empty_waiting(cx),
            55 | 241 | 247 => return self.round.fixture_waiting(None, cx),
            12 | 78 | 102 | 105 => return self.file_git.fixture_waiting(None, cx),
            95 | 98 => return self.file_git.fixture_waiting(Some(n == 98), cx),
            229 | 257 => return self.round.fixture_waiting(Some(0), cx),
            236 => return self.round.fixture_waiting(Some(1), cx),
            27 | 37 => return self.modal == Some(Modal::Sync),
            133 => return self.modal == Some(Modal::Remotes),
            _ => {}
        }
        let label = match n {
            22 | 124 if self.sync.error.is_some() => self.sync.error_label(),
            146 | 150 if self.git.amend.error.is_some() => self.git.reviews.error_label(),
            _ => return false,
        };
        let waiting = label.is_none_or(|label| !label.visible());
        if waiting {
            if matches!(n, 146 | 150) {
                self.git.reviews.refresh_fixture(cx);
            } else {
                self.sync.refresh_fixture(cx);
            }
        }
        waiting
    }
    // SCScreenshotManager captures asynchronously. Do not move the selection
    // or refresh the remote list until its preceding snapshot has completed.
    pub(crate) fn git_lists_picture(&self, n: u32, cx: &mut App) -> bool {
        match n {
            22 => self.capture_sync(c"review-endpoint-changed", cx),
            124 => self.capture_sync(c"remote-stale", cx),
            146 => self.capture_git_review(c"amend-stale", cx),
            _ => return false,
        }
        self.engine.fixture_pending()
    }

    pub(crate) fn git_lists_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        let sync = &self.sync;
        let f = &self.file_git;
        let extra_url = || format!(".git/{}/额外推送目录", "含空格 路径".repeat(22));
        let ok = match n {
            1 => {
                seed(&self.session.root);
                self.act(Op::Git, w, cx);
                self.switch_page(Page::Sync, w, cx);
                true
            }
            3 => {
                self.act(Op::Sync(SyncOp::Review(Review::Push)), w, cx);
                self.modal == Some(Modal::Sync)
            }
            5 => {
                let ok = sync
                    .ranges
                    .first()
                    .is_some_and(|r| r.entries.len() == 120 && r.total == 146)
                    && sync.truncated
                    && sync
                        .probe_text()
                        .is_some_and(|s| s.starts_with("diff --git") && !s.contains("Author:"));
                ok && sync.probe_attachment(w, cx) && sync.probe_key("end", 1, cx)
            }
            6 => {
                let ok = sync.index == 119 && !sync.truncated;
                ok && sync.review_click("sync-more", cx)
            }
            7 => {
                let ok = sync.index == 119
                    && sync.ranges[0].entries.len() == 146
                    && sync.probe_text().is_some_and(|v| v.contains("+第 026 行"));
                ok && sync.probe_key("end", 1, cx)
            }
            8 => {
                let ok = sync.index == 145
                    && sync.probe_text().is_some_and(|v| v.contains("+第 000 行"));
                self.act(Op::Escape, w, cx);
                self.act(Op::Git, w, cx);
                eprintln!("Git sync_paged={ok} preserved={ok} patch_only={ok} truncated={ok}");
                ok && !self
                    .session
                    .root
                    .join(".git/page-remote/refs/heads/main")
                    .exists()
            }
            10 => {
                self.file_git.file = File::resolve(&self.session.root.join("pages.txt")).unwrap();
                self.act(Op::FileHistory(false), w, cx);
                self.modal == Some(Modal::FileHistory)
            }
            12 => {
                f.entries.len() == 80
                    && f.truncated
                    && f.probe_attachment(w, cx)
                    && f.probe_key("end", 1, cx)
            }
            13 => {
                let ok = f.selected == 79 && !f.truncated;
                self.more_file_history(cx);
                ok
            }
            14 => {
                f.entries.len() == 146
                    && f.selected == 79
                    && f.probe_text().is_some_and(|v| v.contains("+第 066 行"))
                    && f.probe_key("end", 1, cx)
            }
            15 => {
                f.selected == 145
                    && f.probe_text().is_some_and(|v| v.contains("+第 000 行"))
                    && f.probe_key("escape", 1, cx)
            }
            17 => {
                let closed = self.modal.is_none() && !f.ready(cx);
                self.act(Op::Git, w, cx);
                self.switch_page(Page::Sync, w, cx);
                closed
            }
            19 | 25 => {
                self.act(Op::Sync(SyncOp::Review(Review::Push)), w, cx);
                self.modal == Some(Modal::Sync)
            }
            20 => {
                // Key repeats must supersede a slow diff, including before its
                // first callback. Only the most recent selection may paint.
                sync.index == 0 && sync.probe_key("down", 3, cx)
            }
            21 => {
                let ok =
                    sync.index == 3 && sync.probe_text().is_some_and(|v| v.contains("+第 142 行"));
                // Change only the push endpoint after review. The service
                // must refuse to write to either temporary bare repository.
                assert!(
                    command(&self.session.root)
                        .args([
                            "remote",
                            "set-url",
                            "--push",
                            "origin",
                            ".git/page-alternative"
                        ])
                        .status()
                        .unwrap()
                        .success()
                );
                self.act(Op::Sync(SyncOp::Send), w, cx);
                self.act(Op::Escape, w, cx);
                ok && self.git.writing && self.modal == Some(Modal::Sync)
            }
            22 => {
                self.modal == Some(Modal::Sync)
                    && sync.error.as_deref().is_some_and(|e| {
                        e == "远程分支或目标已变化。请重新检查推送。"
                            && sync.error_label().is_some_and(|l| l.copied(e))
                    })
                    && sync.push.is_some()
                    && sync.index == 3
                    && sync.probe_key("down", 1, cx)
            }
            23 => {
                sync.index == 4
                    && sync.error.is_some()
                    && sync.probe_text().is_some_and(|v| v.contains("+第 141 行"))
                    && sync.review_click("review-refresh", cx)
            }
            24 => {
                let ok = sync.index == 4
                    && sync.error.is_none()
                    && sync.push.is_some()
                    && sync.probe_text().is_some_and(|v| v.contains("+第 141 行"))
                    && ["page-remote", "page-alternative"].iter().all(|dir| {
                        !self
                            .session
                            .root
                            .join(".git")
                            .join(dir)
                            .join("refs/heads/main")
                            .exists()
                    });
                let outside = ghostty_host::titles::fixture_outside(w);
                self.poll_sync_host(w, cx);
                ok && outside && self.modal.is_none()
            }
            26 => sync.index == 0 && sync.truncated && sync.probe_close_from_diff(cx),
            27 => {
                let closed = self.modal.is_none() && !sync.ready(cx);
                self.switch_page(Page::Refs, w, cx);
                closed
            }
            28 => {
                let b = &mut self.git.board;
                b.selected = b.branches.iter().position(|v| v.name == "comparison");
                crate::fixture::control("compare-branch", w, cx);
                true
            }
            29 => {
                let ok = sync.ranges.len() == 2
                    && sync.ranges[0].total == 0
                    && sync.ranges[1].total == 4;
                ok && sync.review_click("review-outgoing", cx)
            }
            30 => sync.index == 0 && sync.truncated && sync.probe_key("end", 1, cx),
            31 => {
                let ok = sync.index == 3 && !sync.truncated;
                self.act(Op::Sync(SyncOp::Side(1)), w, cx);
                let ok = ok && self.sync.index == 3 && !self.git.loading;
                self.act(Op::Sync(SyncOp::Review(Review::Branch)), w, cx);
                ok
            }
            32 => {
                let ok =
                    sync.index == 3 && sync.probe_text().is_some_and(|v| v.contains("+第 142 行"));
                self.act(Op::Sync(SyncOp::Side(0)), w, cx);
                ok && self.sync.index == 0 && !self.git.loading
            }
            33..=35 => sync.probe_review_divider(n, cx),
            36 => sync.probe_key("escape", 1, cx),
            37 => {
                let closed = self.modal.is_none() && !sync.ready(cx);
                // Cancel before the pending GPUI window is available and
                // immediately reopen. The old attachment must be discarded.
                self.act(Op::Sync(SyncOp::Review(Review::Branch)), w, cx);
                self.act(Op::Escape, w, cx);
                self.act(Op::Sync(SyncOp::Review(Review::Branch)), w, cx);
                closed && self.modal == Some(Modal::Sync)
            }
            39 => {
                let ready = sync.ready(cx) && sync.ranges.len() == 2;
                self.act(Op::Sync(SyncOp::Side(1)), w, cx);
                let loading = self.git.loading;
                // The large patch must not appear in the newly opened empty side.
                self.act(Op::Escape, w, cx);
                self.act(Op::Sync(SyncOp::Review(Review::Branch)), w, cx);
                ready && loading && self.modal == Some(Modal::Sync)
            }
            41 => {
                let fresh = sync.ready(cx)
                    && sync.ranges.first().is_some_and(|r| r.total == 0)
                    && sync.probe_text().is_none_or(|text| text.is_empty())
                    && !sync.truncated;
                fresh && sync.review_click("review-close", cx)
            }
            42 => self.modal.is_none() && !sync.ready(cx),
            44..=75 => self.round_probe(n - 43, w, cx),
            76..=111 => self.file_history_probe(n - 75, w, cx),
            112 => {
                self.act(Op::Git, w, cx);
                self.switch_page(Page::Sync, w, cx);
                self.git.visible
            }
            114 | 129 => {
                self.act(Op::Sync(SyncOp::Manage), w, cx);
                // The native form cannot be dropped while loading its repository.
                self.act(Op::Escape, w, cx);
                self.modal == Some(Modal::Remotes) && self.git.loading
            }
            116 => {
                let attached = sync.probe_remote_attachment(w, cx) && sync.selected == Some(0);
                self.act(Op::Sync(SyncOp::Edit(Edit::Remove)), w, cx);
                self.act(Op::Sync(SyncOp::Edit(Edit::Remove)), w, cx);
                self.act(Op::Sync(SyncOp::Select(None)), w, cx);
                self.act(Op::Escape, w, cx);
                attached
                    && self.sync.probe_remove_pending()
                    && self.sync.selected == Some(0)
                    && !self.git.writing
                    && self.modal == Some(Modal::Remotes)
            }
            118 => self.sync.answer_remove(false, cx),
            120 => {
                let cancelled = !self.git.writing
                    && sync.error.is_none()
                    && sync.remotes.len() == 1
                    && sync.remotes[0].push == [".git/page-alternative"];
                self.act(Op::Sync(SyncOp::Edit(Edit::Remove)), w, cx);
                cancelled && self.sync.probe_remove_pending()
            }
            122 => {
                // Only this test's private config is changed underneath the
                // prompt. Approval for the old endpoint must not remove it.
                let changed = command(&self.session.root)
                    .args(["remote", "set-url", "--push", "origin", ".git/page-remote"])
                    .status()
                    .unwrap()
                    .success();
                changed && self.sync.answer_remove(true, cx)
            }
            124 => {
                let stale = !self.git.writing
                    && sync.error.as_deref().is_some_and(|e| {
                        e == "远程仓库配置已更改。请刷新后重试。"
                            && sync.error_label().is_some_and(|l| l.copied(e))
                    })
                    && sync.remotes.len() == 1
                    && command(&self.session.root)
                        .args(["remote", "get-url", "--push", "origin"])
                        .output()
                        .unwrap()
                        .stdout
                        == b".git/page-remote\n";
                if !stale {
                    eprintln!(
                        "Remote stale failure error={:?} writing={} responding={} count={} visible={}",
                        sync.error,
                        self.git.writing,
                        sync.responding,
                        sync.remotes.len(),
                        sync.error_label().is_some_and(|label| label.visible())
                    );
                    return cx.quit();
                }
                self.act(Op::Sync(SyncOp::Manage), w, cx);
                self.git.loading
            }
            126 => {
                let refreshed = sync.error.is_none()
                    && sync.remotes.len() == 1
                    && sync.remotes[0].push == [".git/page-remote"];
                let outside = ghostty_host::titles::fixture_outside(w);
                self.poll_remotes(w, cx);
                refreshed && outside && self.modal.is_none()
            }
            127 => command(&self.session.root)
                .args([
                    "remote",
                    "set-url",
                    "--add",
                    "--push",
                    "origin",
                    &extra_url(),
                ])
                .status()
                .unwrap()
                .success(),
            131 => {
                sync.probe_remote_attachment(w, cx)
                    && sync.probe_additional_url(&extra_url())
                    && sync.probe_remote_close(cx)
            }
            133 => self.modal.is_none() && !sync.remote_ready(cx),
            134..=159 => self.amend_probe(n - 133, w, cx),
            162..=223 => self.quick_probe(n - 161, w, cx),
            224 => amend_preserved(
                &self.session.root,
                &self.session.root.join(TARGET),
                SECOND,
                true,
            ),
            225..=265 => self.round_failures(n, w, cx),
            267 => {
                eprintln!(
                    "Round failures start_copy=true detail_copy=true refreshed=true preserved=true"
                );
                eprintln!(
                    "Git error_copy sync=true remote=true amend_index=true amend_branch=true"
                );
                eprintln!(
                    "Git quick_stale=true reopened=true branch_copy=true error_copy=true manual_refresh=true worktree_preserved=true"
                );
                eprintln!(
                    "Git staged_amend=true sheet=true target=true cancel=true stale_index=true stale_branch=true draft=true parent_unchanged=true worktree_preserved=true"
                );
                eprintln!(
                    "Git remote_sheet=true fields=true repeated_remove_blocked=true cancel=true stale=true refreshed=true outside=true close=true"
                );
                eprintln!("Git file_paged=true preserved=true oldest=true");
                eprintln!(
                    "Git file_sheet=true diff_attached=true input_attached=true focus=true repeat=true query=true compact=true outside=true cancelled=true older_blame=true"
                );
                eprintln!(
                    "Git review repeat=true failure_retained=true refreshed_selection=true reopened=true branch_side=true divider=true"
                );
                eprintln!(
                    "Git review sheet=true diff_attached=true focus=true outside=true close=true cancelled_open=true cancelled_diff=true"
                );
                eprintln!(
                    "Round sheet=true outside=true latest=true diff_attached=true basket=true opened=true cancel=true end=true files_preserved=true"
                );
                w.remove_window();
                return;
            }
            _ => true,
        };
        if !ok {
            eprintln!(
                "Git paging failed n={n} sync={:?} git={:?} file={:?} index={} rows={}",
                self.sync.error,
                self.git.error,
                self.file_git.error,
                self.sync.index,
                self.file_git.entries.len()
            );
            cx.quit();
        }
    }
}

// The Git panel must act on this nested repository, never on the workspace's
// own branch or index. Both live inside --edit-check's disposable directory.
const TARGET: &str = "修订目标";
const ORIGINAL: &str = "原始标题😀";
const DRAFT: &str = "已复核暂存内容😀\n\n# 保留说明";
const FIRST: &str = "第一次暂存\n";
const SECOND: &str = "外部重新暂存\n";
const WORKTREE: &str = "保留工作区差异\n";

pub(super) fn git_text(root: &Path, args: &[&str]) -> String {
    let out = command(root).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
fn stage_version(dir: &Path, content: &str) {
    fs::write(dir.join("tracked.txt"), content).unwrap();
    git_text(dir, &["add", "--", "tracked.txt"]);
    fs::write(dir.join("tracked.txt"), WORKTREE).unwrap();
}
fn prepare_amend(root: &Path, dir: &Path) {
    fs::create_dir(dir).unwrap();
    git_text(dir, &["init", "-qb", "main"]);
    git_text(dir, &["config", "--local", "user.name", "Test"]);
    git_text(
        dir,
        &["config", "--local", "user.email", "test@example.invalid"],
    );
    git_text(dir, &["commit", "-q", "--allow-empty", "-m", "parent"]);
    fs::write(dir.join("tracked.txt"), "原始内容\n").unwrap();
    git_text(dir, &["add", "--", "tracked.txt"]);
    git_text(dir, &["commit", "-qm", ORIGINAL]);
    git_text(dir, &["branch", "before-amend"]);
    stage_version(dir, FIRST);
    fs::write(dir.join("untracked.txt"), "未跟踪😀").unwrap();
    fs::write(
        dir.join(".git/parent-head"),
        git_text(root, &["rev-parse", "HEAD"]),
    )
    .unwrap();
    fs::write(
        dir.join(".git/parent-index"),
        git_text(root, &["ls-files", "--stage", "-z"]),
    )
    .unwrap();
}
fn amend_preserved(root: &Path, dir: &Path, staged: &str, changed: bool) -> bool {
    let git = |args: &[&str]| git_text(dir, args);
    let read = |file| fs::read_to_string(dir.join(file)).unwrap();
    let original = git(&["rev-parse", "before-amend"]);
    let head = git(&["rev-parse", "HEAD"]);
    (head != original) == changed
        && git(&["rev-parse", "HEAD^"]) == git(&["rev-parse", "before-amend^"])
        && git(&["show", "-s", "--format=%B", "HEAD"]).trim_end_matches('\n')
            == if changed { DRAFT } else { ORIGINAL }
        && git(&["show", "HEAD:tracked.txt"]) == if changed { SECOND } else { "原始内容\n" }
        && git(&["show", ":tracked.txt"]) == staged
        && git(&["ls-files", "-z"]) == "tracked.txt\0"
        && read("tracked.txt") == WORKTREE
        && read("untracked.txt") == "未跟踪😀"
        && read(".git/parent-head") == git_text(root, &["rev-parse", "HEAD"])
        && read(".git/parent-index") == git_text(root, &["ls-files", "--stage", "-z"])
}

#[::core::prelude::v1::test]
fn nested_amend_refuses_stale_work_then_writes_only_the_reviewed_index() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    let target = root.join(TARGET);
    git_text(&root, &["init", "-qb", "main"]);
    seed(&root);
    prepare_amend(&root, &target);
    let repo = Repository::in_project(&root, Path::new(TARGET))
        .unwrap()
        .unwrap();
    assert_eq!(repo.root, target);
    let first = repo.review_amend().unwrap();
    assert!(first.staged && first.diff.contains(FIRST) && !first.diff.contains(WORKTREE));
    assert!(amend_preserved(&root, &target, FIRST, false));
    stage_version(&target, SECOND);
    assert!(repo.amend(&first, DRAFT, true).is_err());
    let reviewed = repo.review_amend().unwrap();
    git_text(&target, &["switch", "-qc", "other"]);
    assert!(repo.amend(&reviewed, DRAFT, true).is_err());
    assert!(amend_preserved(&root, &target, SECOND, false));
    git_text(&target, &["switch", "-q", "main"]);
    repo.amend(&repo.review_amend().unwrap(), DRAFT, true)
        .unwrap();
    assert!(amend_preserved(&root, &target, SECOND, true));
}

impl Workbench {
    fn amend_probe(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let root = self.session.root.clone();
        let target = root.join(TARGET);
        let reviews = &self.git.reviews;
        let state = &self.git.amend;
        let text = || {
            reviews
                .input()
                .and_then(Pane::query)
                .map(|(value, _)| value)
        };
        let staged = |expected: &str, message: &str| {
            self.modal == Some(Modal::Amend)
                && state.checked == Some(0)
                && state.include
                && state.error.is_none()
                && state.can_submit
                && text().as_deref() == Some(message)
                && reviews.input().is_some_and(Pane::fixture_attached)
                && state.review.as_ref().is_some_and(|(repo, review)| {
                    repo.root == target
                        && review.staged
                        && review.branch == "main"
                        && review.head == git_text(&target, &["rev-parse", "before-amend"]).trim()
                        && review.message == ORIGINAL
                        && review.diff.contains("-原始内容")
                        && review.diff.contains(&format!("+{expected}"))
                        && !review.diff.contains(WORKTREE)
                        && reviews.diff().is_some_and(|p| {
                            p.fixture_attached()
                                && p.text().as_deref() == Some(review.diff.as_str())
                        })
                })
        };
        let ok = match step {
            1 => {
                prepare_amend(&root, &target);
                self.git_folder(TARGET.into(), cx);
                self.switch_page(Page::Changes, w, cx);
                self.git.visible
            }
            3 | 9 | 23 => {
                let correct = self.git.repo.as_ref().is_some_and(|r| r.root == target);
                if !correct {
                    eprintln!(
                        "Amend target mismatch step={step} folder={:?} error={:?}",
                        self.git.folder, self.git.error
                    );
                    return false;
                }
                self.act(Op::Amend, w, cx);
                self.modal == Some(Modal::Amend)
            }
            5 => {
                let ready = reviews.ready(cx) && staged(FIRST, ORIGINAL);
                self.act(Op::AmendInclude, w, cx);
                self.poll_amend(w, cx);
                ready && !self.git.amend.include && !self.git.amend.can_submit
            }
            7 => {
                let hidden = reviews.diff().is_some_and(|p| !p.fixture_attached());
                self.act(Op::SubmitAmend, w, cx);
                if self.git.writing {
                    return false;
                }
                self.git
                    .reviews
                    .input()
                    .unwrap()
                    .set_query("提交说明", Some("取消的草稿"));
                let outside = ghostty_host::titles::fixture_outside(w);
                self.poll_git_review(w, cx);
                hidden
                    && outside
                    && self.modal.is_none()
                    && !self.git.reviews.ready(cx)
                    && amend_preserved(&root, &target, FIRST, false)
            }
            11 | 15 | 19 => {
                let ready = if step == 11 {
                    staged(FIRST, ORIGINAL)
                } else {
                    staged(SECOND, DRAFT)
                };
                if !ready || !reviews.ready(cx) {
                    eprintln!(
                        "Amend stage unavailable step={step} include={} checked={:?} can_submit={} error={:?}",
                        state.include, state.checked, state.can_submit, state.error
                    );
                    return false;
                }
                if step == 11 {
                    reviews.input().unwrap().set_query("提交说明", Some(DRAFT));
                    stage_version(&target, SECOND);
                } else if step == 15 {
                    git_text(&target, &["switch", "-qc", "other"]);
                }
                self.act(Op::SubmitAmend, w, cx);
                self.act(Op::Escape, w, cx);
                self.git.writing && self.modal == Some(Modal::Amend)
            }
            13 | 17 => {
                let rejected = state.error.as_deref().is_some_and(|e| {
                    e == "提交、暂存改动或远程配置已更改，请重新检查。"
                        && reviews.error_label().is_some_and(|l| l.copied(e))
                }) && state.checked.is_none()
                    && !state.can_submit
                    && !self.git.writing
                    && text().as_deref() == Some(DRAFT)
                    && amend_preserved(&root, &target, SECOND, false);
                if step == 17 {
                    git_text(&target, &["switch", "-q", "main"]);
                }
                self.act(Op::SubmitAmend, w, cx);
                if self.git.writing {
                    return false;
                }
                self.act(Op::Amend, w, cx);
                rejected && self.git.amend.loading
            }
            21 => {
                self.modal.is_none()
                    && !reviews.ready(cx)
                    && !self.git.writing
                    && git_text(&target, &["branch", "--show-current"]).trim() == "main"
                    && amend_preserved(&root, &target, SECOND, true)
            }
            25 => {
                let clean = state.checked == Some(0)
                    && !state.include
                    && !state.can_submit
                    && state
                        .review
                        .as_ref()
                        .is_some_and(|(_, r)| !r.staged && r.message == DRAFT)
                    && text().as_deref() == Some(DRAFT)
                    && reviews.diff().is_some_and(|p| !p.fixture_attached());
                self.act(Op::Escape, w, cx);
                clean && self.modal.is_none()
            }
            _ => true,
        };
        if !ok {
            eprintln!(
                "Amend probe failed step={step} checked={:?} include={} error={:?}",
                self.git.amend.checked, self.git.amend.include, self.git.amend.error
            );
        }
        ok
    }
}
