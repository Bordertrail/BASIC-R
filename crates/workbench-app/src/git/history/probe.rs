//! Private EditTest repository only. All commits, broken log settings and
//! pasteboards are discarded with the temporary project.
use super::*;
use crate::git::list_probe::{git_text, seed};
use std::path::Path;

fn populate(root: &Path) {
    seed(root);
    let git = |args: &[&str]| git_text(root, args);
    git(&["config", "--local", "user.name", "测试作者"]);
    git(&["config", "--local", "user.email", "history@example.invalid"]);
    git(&["switch", "-qc", "feature/历史"]);
    std::fs::write(root.join("引用 文档.md"), "引用😀\n").unwrap();
    std::fs::write(root.join("差异.txt"), "另一个文件\n").unwrap();
    git(&["add", "--", "引用 文档.md", "差异.txt"]);
    git(&["commit", "-qm", "功能😀"]);
    git(&["switch", "-q", "main"]);
    git(&["add", "--", "编辑.txt"]);
    git(&["commit", "-qm", "主线更新"]);
    git(&["merge", "--no-ff", "-qm", "合入功能😀", "feature/历史"]);
    git(&["tag", "发布/版本一"]);
    git(&["remote", "add", "zulu", ".git/page-alternative"]);
    git(&["push", "-qu", "zulu", "main"]);
    git(&["push", "-q", "origin", "comparison:main"]);
    git(&["update-ref", "-d", "refs/remotes/origin/main"]);
}

impl Workbench {
    pub(crate) fn history_probe_timeout(&self, n: u32) {
        let t = &self.git.timeline;
        if (31..=41).contains(&n) {
            let b = &self.git.board;
            eprintln!(
                "Board failed step={n} remotes={:?} selected={} notice={:?} writing={} fetched={:?}",
                b.remotes, b.remote, self.git.notice, self.git.writing, b.last_fetch
            );
        }
        if n > 60 {
            let trees = &self.git.trees;
            eprintln!(
                "Worktrees failed pos={} entries={} selected={:?} status={:?} focus={}",
                n - 60,
                trees.entries.len(),
                trees.selected,
                trees.status.as_ref().map(|s| s.counts()),
                self.git.visible
            );
        }
        eprintln!(
            "Commits failed step={n} ready={} loading={} reading={} query={:?} count={} rows={} selected={:?} file={:?} paths={:?} error={:?} status={:?}",
            self.git.repo.is_some(),
            self.git.loading,
            t.searching(),
            t.query,
            t.data.entries.len(),
            t.rows.lines.len(),
            t.current().map(|r| &r.subject),
            t.file,
            t.paths,
            t.error,
            self.git.error
        );
    }
    pub(crate) fn history_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        assert!(self.mode == Mode::EditTest);
        let root = self.session.root.clone();
        let t = &self.git.timeline;
        if self.picker_waiting(n, cx) || t.searching() {
            return false;
        }
        let shot = |name: &std::ffi::CStr, w: &mut Window, cx: &mut Context<Self>| {
            crate::prepare_snapshot(w, cx);
            self.engine.fixture_screenshot(&self.shells[0], name);
            true
        };
        let fail = |bad| {
            let args: &[&str] = if bad {
                &["config", "--local", "log.date", "broken-date"]
            } else {
                &["config", "--local", "--unset", "log.date"]
            };
            git_text(&root, args);
        };
        let copied = || {
            self.git.error.is_none()
                && t.error.as_deref().is_some_and(|e| {
                    e.contains("broken-date") && t.error_label.visible() && t.error_label.copied(e)
                })
        };
        let head = || t.current().is_some_and(|r| r.subject == "合入功能😀");
        let search = |s: &mut Self, text: &str, cx: &mut Context<Self>| {
            s.git.timeline.field.set_query(tr("搜索提交"), Some(text));
            s.poll_history(cx);
            true
        };
        match n {
            1 => {
                self.select_workspace_pane(true, w, cx);
                self.switch_page(Page::History, w, cx);
                true
            }
            2 => {
                self.git.repo.is_some()
                    && t.field.fixture_attached()
                    && t.current().is_none()
                    && t.data.entries.is_empty()
                    && t.error.is_none()
                    && shot(c"commits-empty", w, cx)
            }
            3 => {
                fail(true);
                self.load_history(cx);
                true
            }
            4 => copied() && t.data.entries.is_empty() && shot(c"commits-failure", w, cx),
            5 => {
                eprintln!("Commits unborn=true error_copy=true");
                fail(false);
                populate(&root);
                self.refresh_git(cx);
                true
            }
            6 => {
                head()
                    && t.data.entries.len() == 100
                    && t.data.more
                    && t.rows.lines.len() > 100
                    && t.rows.columns >= 4
                    && t.data
                        .entries
                        .iter()
                        .flat_map(|r| &r.graph)
                        .flatten()
                        .any(|r| r.lane.is_some())
                    && t.current().is_some_and(|r| {
                        r.refs.contains("发布/版本一") && r.refs.contains("HEAD -> main")
                    })
                    && t.paths.len() == 2
                    && t.hash.copied(&t.current().unwrap().id[..8])
                    && t.references
                        .copied(&t.current().unwrap().refs.replace(" -> ", " → "))
                    && shot(c"commits-graph", w, cx)
            }
            7 => {
                let Some(i) = t.paths.iter().position(|v| v == "引用 文档.md") else {
                    return false;
                };
                self.select_revision(0, Some(i), cx);
                true
            }
            8 => {
                if !t.diff.contains("+引用😀") || t.diff.contains("+另一个文件") || t.file.is_none()
                {
                    return false;
                }
                eprintln!("Commits merge=true lanes=true refs=true file=true");
                search(self, "  \u{200b}功能😀　", cx)
            }
            9 => {
                head()
                    && t.data.entries.len() == 2
                    && t.rows.columns == 0
                    && t.file.is_some()
                    && t.diff.contains("+引用😀")
                    && !t.diff.contains("+另一个文件")
                    && shot(c"commits-filter", w, cx)
            }
            10 => {
                fail(true);
                self.load_history(cx);
                true
            }
            11 => {
                copied()
                    && head()
                    && t.data.entries.len() == 2
                    && t.file.is_some()
                    && t.diff.contains("+引用😀")
                    && shot(c"commits-retained", w, cx)
            }
            12 => {
                fail(false);
                self.load_history(cx);
                true
            }
            13 => head() && t.error.is_none() && t.file.is_some() && search(self, "无此结果", cx),
            14 => {
                t.error.is_none()
                    && t.data.entries.is_empty()
                    && t.current().is_none()
                    && t.diff.is_empty()
                    && shot(c"commits-missing", w, cx)
            }
            15 => {
                crate::fixture::control("clear-query", w, cx);
                true
            }
            16 => {
                if !head()
                    || t.data.entries.len() != 100
                    || !t.query.is_empty()
                    || t.rows.columns == 0
                {
                    return false;
                }
                eprintln!(
                    "Commits filtered=true retained=true retry=true missing=true cleared=true"
                );
                t.scroll
                    .scroll_to_item(t.rows.lines.len(), ScrollStrategy::Nearest);
                crate::fixture::control("more-history", w, cx);
                true
            }
            17 => {
                if t.data.entries.len() != 149 || t.data.more {
                    return false;
                }
                self.focus_git_list(w, cx);
                let view = cx.entity();
                w.defer(cx, move |w, cx| {
                    // Exercise repeats through the focused list while the previous
                    // preview is still loading, including both list boundaries.
                    let press = |key: &'static str,
                                 expected: usize,
                                 cx: &mut gpui::App,
                                 w: &mut Window| {
                        w.dispatch_event(
                            gpui::PlatformInput::KeyDown(KeyDownEvent {
                                keystroke: gpui::Keystroke::parse(key).unwrap(),
                                is_held: true,
                                prefer_character_input: false,
                            }),
                            cx,
                        );
                        assert_eq!(view.read(cx).git.timeline.selected, Some(expected), "{key}");
                    };
                    press("home", 0, cx, w);
                    press("up", 0, cx, w);
                    for i in 1..=12 {
                        press("down", i, cx, w);
                    }
                    press("shift-down", 12, cx, w);
                    press("up", 11, cx, w);
                    press("end", 148, cx, w);
                    press("down", 148, cx, w);
                    eprintln!("Git held arrows=true bounds=true modifiers=true");
                });
                true
            }
            18 => {
                if std::env::var_os("WB_HISTORY_ARROWS").is_some() {
                    thread_local! {
                        static STEP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
                    }
                    let i = STEP.get();
                    let sequence = [
                        (148, true, 12, false),
                        (136, false, 3, true),
                        (136, false, 12, false),
                        (148, false, 3, false),
                    ];
                    if let Some(&(row, up, count, shift)) = sequence.get(i) {
                        if t.selected == Some(row)
                            && self.git_list_focus.is_focused(w)
                            && ghostty_host::titles::fixture_history_arrow(w, up, count, shift)
                        {
                            STEP.set(i + 1);
                        }
                        return false;
                    }
                }
                if t.selected != Some(148)
                    || !t.current().is_some_and(|r| r.subject == "跨页记录 000")
                {
                    return false;
                }
                {
                    // The last row reaches the clip edge, leaving just the
                    // content's four-point trailing inset below the viewport.
                    let state = t.scroll.0.borrow();
                    if state.deferred_scroll_to_item.is_some() {
                        return false;
                    }
                    let h = &state.base_handle;
                    let trailing = h.max_offset().y + h.offset().y;
                    assert!((trailing - px(4.)).abs() <= px(0.5), "{trailing:?}");
                }
                shot(c"commits-more", w, cx)
            }
            19 => {
                crate::fixture::control("revision-tag", w, cx);
                true
            }
            20 => {
                if !self.branch_ready(cx) {
                    return false;
                }
                self.fill_git_form("\u{200b} 保留位置　", Some("\u{200b} 旧提交😀\n核对目标　"));
                true
            }
            21 => {
                if !self.branch_ready(cx)
                    || self.form_values() != Some(("保留位置".into(), "旧提交😀\n核对目标".into()))
                {
                    return false;
                }
                self.capture_branch(c"commits-create-tag", cx);
                true
            }
            22 => {
                // Mimic a focus change behind the attached sheet. Its target
                // must stay bound to the revision that opened the form.
                self.select_revision(0, None, cx);
                true
            }
            23 => {
                if !head() || !self.branch_ready(cx) {
                    return false;
                }
                {
                    let state = t.scroll.0.borrow();
                    if state.deferred_scroll_to_item.is_some() {
                        return false;
                    }
                    let leading = -state.base_handle.offset().y;
                    assert!((leading - px(4.)).abs() <= px(0.5), "{leading:?}");
                    eprintln!("History reveal first=true last=true scrollable_insets=true");
                }
                self.form_click("ref-confirm", cx);
                true
            }
            24 => {
                if self.modal.is_some() || t.data.entries.len() != 149 || self.git.error.is_some() {
                    return false;
                }
                let tag = self.git.repo.as_ref().unwrap().tag("保留位置").unwrap();
                assert_eq!(tag.annotation, "旧提交😀\n核对目标");
                assert_eq!(tag.target, t.data.entries[148].id);
                assert_ne!(tag.target, t.data.entries[0].id);
                eprintln!("Commits target_tag=true annotation=true preserved_after_selection=true");
                self.select_revision(148, None, cx);
                self.refresh_git(cx);
                true
            }
            25 => {
                t.current()
                    .is_some_and(|r| r.subject == "跨页记录 000" && r.refs.contains("保留位置"))
                    && t.data.entries.len() == 149
                    && t.selected == Some(148)
                    && shot(c"commits-restored", w, cx)
            }
            26 => {
                self.select_revision(1, None, cx);
                let preview = self.git.timeline.preview.clone().unwrap();
                self.select_revision(0, None, cx);
                assert!(preview.cancelled());
                self.load_history(cx);
                let old = self.git.timeline.reading.clone().unwrap();
                search(self, "不会命中", cx);
                assert!(old.cancelled());
                search(self, "发布/版本一", cx)
            }
            27 => {
                if !head() || t.data.entries.len() != 1 || t.error.is_some() {
                    return false;
                }
                self.switch_page(Page::Stash, w, cx);
                true
            }
            28 => {
                self.git.page == Page::Stash
                    && self.git.repo.is_some()
                    && t.data.entries.is_empty()
                    && t.current().is_none()
                    && self.git.error.is_none()
                    && shot(c"stashes-empty", w, cx)
            }
            29 => {
                self.switch_page(Page::History, w, cx);
                true
            }
            30 => {
                if !head()
                    || t.data.entries.len() != 1
                    || t.query != "发布/版本一"
                    || t.file.is_some()
                    || !t.diff.contains("+引用😀")
                {
                    return false;
                }
                eprintln!(
                    "Commits paged=true keyboard=true preserved=true preview_cancel=true search_cancel=true stash_empty=true"
                );
                self.switch_page(Page::Board, w, cx);
                true
            }
            31 => {
                let b = &self.git.board;
                b.remotes == ["origin", "zulu"]
                    && b.remote == 1
                    && b.filter.fixture_attached()
                    && b.branches.iter().any(|r| r.remote && r.name == "zulu/main")
                    && shot(c"board-upstream", w, cx)
            }
            32 => {
                // The restored board can already show the previous snapshot
                // while refresh_git is still loading. Wait for the same
                // enabled state as a real user before opening the picker.
                if self.git.loading || self.git.writing || self.git.board.reviewing {
                    return false;
                }
                self.show_options(Pick::Remote, w, cx);
                self.git.picker.is_some()
            }
            33 => {
                if self.git.picker.is_none() {
                    return false;
                }
                self.queue_option_key("up");
                true
            }
            34 => {
                self.queue_option_key("enter");
                true
            }
            35 => {
                if self.git.picker.is_some() || self.git.board.remote != 0 {
                    return false;
                }
                self.switch_page(Page::Sync, w, cx);
                true
            }
            36 => {
                if self.git.board.remote != 0
                    || self
                        .sync
                        .upstream
                        .as_ref()
                        .is_none_or(|u| u.remote != "zulu")
                {
                    return false;
                }
                self.switch_page(Page::Board, w, cx);
                true
            }
            37 => {
                let b = &self.git.board;
                if b.remote != 0 || b.remotes != ["origin", "zulu"] {
                    return false;
                }
                self.act(Op::Branch(BranchOp::Fetch), w, cx);
                self.git.writing
            }
            38 => {
                let b = &self.git.board;
                b.remote == 0
                    && b.last_fetch
                        .get("origin")
                        .is_some_and(|time| !time.is_empty())
                    && !b.last_fetch.contains_key("zulu")
                    && self.git.notice.as_deref() == Some(tr("完成"))
                    && b.branches
                        .iter()
                        .any(|r| r.remote && r.name == "origin/main")
                    && b.filter.fixture_attached()
                    && shot(c"board-fetched", w, cx)
            }
            39 => {
                git_text(&root, &["remote", "rename", "origin", "alpha"]);
                self.act(Op::RefreshGit, w, cx);
                true
            }
            40 => {
                let b = &self.git.board;
                // The overview's Refresh only invalidates the snapshot. The
                // separate toolbar on the other pages clears the notice.
                if b.remotes != ["alpha", "zulu"]
                    || b.remote != 1
                    || self.git.notice.as_deref() != Some(tr("完成"))
                    || !b.last_fetch.contains_key("origin")
                    || b.last_fetch.contains_key("zulu")
                {
                    return false;
                }
                eprintln!(
                    "Board upstream=true chosen=true sync_kept=true fetched=true removed_fallback=true"
                );
                // Stage a valid Git filename that macOS cannot turn into a
                // String. This path exists only in the temporary index.
                use std::os::unix::ffi::OsStrExt;
                let oid = git_text(&root, &["rev-parse", "HEAD:编辑.txt"]);
                let mut option = format!("100644,{},", oid.trim()).into_bytes();
                option.extend_from_slice(b"opaque-\xff.bin");
                assert!(
                    crate::git::list_probe::command(&root)
                        .args(["update-index", "--add", "--cacheinfo"])
                        .arg(std::ffi::OsStr::from_bytes(&option))
                        .status()
                        .unwrap()
                        .success()
                );
                std::fs::write(root.join("额外文件.txt"), "保留未跟踪文件").unwrap();
                self.refresh_git(cx);
                true
            }
            41 => {
                let Some(repo) = self.git.repo.clone() else {
                    return false;
                };
                if repo.status.paths_complete() || repo.status.counts() != [1, 1, 1, 0] {
                    return false;
                }
                let Some(target) = self
                    .git
                    .board
                    .branches
                    .iter()
                    .find(|b| b.name == "comparison")
                else {
                    return false;
                };
                self.review_destination(
                    repo,
                    workbench_services::git::Destination::Existing(target.clone()),
                    false,
                    w,
                    cx,
                );
                true
            }
            42 => {
                if self.modal != Some(Modal::Switch) || !self.branch_ready(cx) {
                    return false;
                }
                let b = &self.git.board;
                let (files, input) = b.switch_views();
                if !files.fixture_attached()
                    || input.fixture_attached()
                    || !files.query().is_some_and(|(text, _)| {
                        text.contains("??  额外文件.txt") && files.fixture_label_copy(&text)
                    })
                {
                    return false;
                }
                let review = b.pending.as_ref().unwrap();
                assert!(!review.can_commit() && review.can_stash());
                self.capture_branch(c"switch-unrepresentable", cx);
                true
            }
            43 => {
                self.fill_git_form("不能提交", None);
                self.probe_sheet_action(Op::Branch(BranchOp::Commit), cx);
                true
            }
            44 => {
                if self.modal != Some(Modal::Switch)
                    || self.git.board.has_commit
                    || !self.branch_ready(cx)
                {
                    return false;
                }
                self.probe_sheet_action(Op::Branch(BranchOp::Stash), cx);
                true
            }
            45 => {
                if self.modal.is_some()
                    || self.git.repo.as_ref().is_none_or(|r| {
                        r.status.branch.as_deref() != Some("comparison") || !r.status.is_clean()
                    })
                {
                    return false;
                }
                let tree = crate::git::list_probe::command(&root)
                    .args(["ls-tree", "-z", "--name-only", "stash@{0}^2"])
                    .output()
                    .unwrap();
                assert!(
                    tree.status.success()
                        && tree
                            .stdout
                            .split(|v| *v == 0)
                            .any(|name| name == b"opaque-\xff.bin")
                );
                assert_eq!(
                    git_text(&root, &["show", "stash@{0}^3:额外文件.txt"]),
                    "保留未跟踪文件"
                );
                assert_eq!(
                    git_text(&root, &["log", "main", "-1", "--format=%s"]).trim(),
                    "合入功能😀"
                );
                eprintln!(
                    "Commits opaque=true counted=true commit_blocked=true stash_verified=true"
                );
                for i in 0..35 {
                    let name = if i == 0 {
                        format!("000-{}.md", "分支清单".repeat(18))
                    } else {
                        format!("{i:03}-中文路径😀.md")
                    };
                    std::fs::write(root.join(name), format!("{i} 保留文件\n")).unwrap();
                }
                self.refresh_git(cx);
                true
            }
            46 => {
                let Some(repo) = self.git.repo.clone() else {
                    return false;
                };
                if repo.status.counts() != [0, 0, 35, 0] {
                    return false;
                }
                let Some(main) = self
                    .git
                    .board
                    .branches
                    .iter()
                    .find(|b| !b.remote && b.name == "main")
                    .cloned()
                else {
                    return false;
                };
                self.review_destination(
                    repo,
                    workbench_services::git::Destination::Existing(main),
                    false,
                    w,
                    cx,
                );
                true
            }
            47 | 48 => {
                if self.modal != Some(Modal::Switch) || !self.branch_ready(cx) {
                    return false;
                }
                let (files, input) = self.git.board.switch_views();
                if !files.fixture_attached() || !input.fixture_attached() {
                    return false;
                }
                let text = files.query().unwrap().0;
                if text.lines().count() != 35
                    || !text.ends_with("034-中文路径😀.md")
                    || !files.fixture_file_rows(n == 48)
                {
                    return false;
                }
                if n == 47 {
                    assert!(files.fixture_label_copy(&text));
                }
                self.capture_branch(
                    if n == 47 {
                        c"switch-list-start"
                    } else {
                        c"switch-list-end"
                    },
                    cx,
                );
                true
            }
            49 => {
                self.probe_sheet_action(Op::Escape, cx);
                true
            }
            50 => {
                if self.modal.is_some() {
                    return false;
                }
                assert_eq!(
                    git_text(&root, &["branch", "--show-current"]).trim(),
                    "comparison"
                );
                assert_eq!(
                    std::fs::read_to_string(root.join("034-中文路径😀.md")).unwrap(),
                    "34 保留文件\n"
                );
                eprintln!("Board switch_wrap=true scroll=true copy=true cancelled=true");
                // Only local path remotes are used. Ensure the previous
                // selection begins below the first viewport.
                let mut addresses = String::new();
                for i in 0..48 {
                    addresses.push_str(&format!(
                        "[remote \"mirror.{i:02}/中文长名称-临时库\"]\n    url = .git/page-remote\n"
                    ));
                }
                std::fs::write(root.join(".git/extra-remotes"), addresses).unwrap();
                git_text(
                    &root,
                    &["config", "--local", "include.path", "extra-remotes"],
                );
                self.switch_page(Page::Sync, w, cx);
                true
            }
            51 => {
                let b = &self.git.board;
                if b.remotes.len() != 50 || b.remote != 49 {
                    return false;
                }
                self.act(Op::Sync(SyncOp::Manage), w, cx);
                self.modal == Some(Modal::Remotes)
            }
            52 | 54 | 56 | 58 => {
                let index = match n {
                    54 => 0,
                    56 => 13,
                    _ => 49,
                };
                if !self.sync.remote_rendered(cx) || !self.sync.probe_remote_visible(index, cx) {
                    return false;
                }
                if self.git.board.remote != 49 || self.git.board.remotes[49] != "zulu" {
                    return false;
                }
                if n == 52 || n == 56 {
                    self.capture_remotes(
                        if n == 52 {
                            c"remotes-end"
                        } else {
                            c"remotes-multiple"
                        },
                        cx,
                    );
                }
                if n == 56 {
                    self.act(Op::Sync(SyncOp::Manage), w, cx);
                    assert!(self.git.loading);
                }
                true
            }
            53 => self.sync.probe_key("home", 1, cx),
            55 => self.sync.probe_key("down", 13, cx),
            57 => {
                if !self.sync.remote_rendered(cx) || !self.sync.probe_remote_visible(13, cx) {
                    return false;
                }
                assert_eq!(self.git.board.remotes[self.git.board.remote], "zulu");
                self.sync.probe_key("end", 1, cx)
            }
            59 => self.sync.probe_remote_close(cx),
            60 => {
                if self.modal.is_some() || self.git.board.remote != 49 {
                    return false;
                }
                eprintln!(
                    "Board remote_rows=50 preferred_visible=true home=true down=true end=true close=true sheet_reload_isolated=true"
                );
                true
            }
            61.. => self.linked_probe(n - 60, w, cx),
            _ => false,
        }
    }
}
