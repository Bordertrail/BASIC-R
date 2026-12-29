//! Verify the selected path, diff and actual list viewport in a disposable repository.
use super::super::list_probe::git_text;
use super::*;

impl Workbench {
    pub(crate) fn git_reveal_probe(
        &mut self,
        n: u32,
        retry: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        assert!(self.mode == Mode::EditTest);
        let root = self.session.root.clone();
        let g = &self.git;
        let key = |name: &'static str, w: &mut Window, cx: &mut Context<Self>| {
            w.defer(cx, move |w, cx| {
                w.dispatch_keystroke(gpui::Keystroke::parse(name).unwrap(), cx);
            });
        };
        const WORKTREE: &str = "内容000\n独立工作区\n";
        let sequence =
            |keys: &'static [(&'static str, bool)], w: &mut Window, cx: &mut Context<Self>| {
                w.defer(cx, move |w, cx| {
                    // One event turn: the preview cannot finish between the
                    // selection change and the immediately following Space.
                    for &(name, held) in keys {
                        w.dispatch_event(
                            gpui::PlatformInput::KeyDown(KeyDownEvent {
                                keystroke: gpui::Keystroke::parse(name).unwrap(),
                                is_held: held,
                                prefer_character_input: false,
                            }),
                            cx,
                        );
                    }
                });
            };
        let ready = !g.loading && !g.writing && self.modal.is_none();
        if retry.is_multiple_of(20) {
            eprintln!(
                "Git reveal step={n} ready={ready} focus={} selection={:?} error={:?}",
                self.git_list_focus.is_focused(w),
                g.selected,
                g.error
            );
        }
        if n == 1 {
            git_text(&root, &["config", "--local", "user.name", "Fixture"]);
            git_text(
                &root,
                &["config", "--local", "user.email", "fixture@example.invalid"],
            );
            git_text(&root, &["add", "--", "编辑.txt"]);
            git_text(&root, &["commit", "-qm", "base"]);
            for i in 0..90 {
                std::fs::write(root.join(format!("行{i:03}.txt")), format!("内容{i:03}\n"))
                    .unwrap();
            }
            self.act(Op::Git, w, cx);
            return true;
        }
        if !ready {
            return false;
        }
        if n == 2 {
            self.switch_page(Page::Changes, w, cx);
            return true;
        }
        // Allow layout to process the pending selection, even when the Git
        // preview finished before the next display-link callback.
        let filter_step = matches!(n, 28 | 29 | 32 | 33);
        if retry < 2 || self.git_list_focus.is_focused(w) == filter_step {
            return false;
        }
        // macOS 13 uses onMoveCommand in the reference app. Exercise the
        // actual platform path instead of dispatching Sonoma-only commands.
        if !ghostty_host::macos_14_or_later() {
            let Some((path, false)) = g.selected.as_ref() else {
                return false;
            };
            match n {
                3 if path == "行000.txt" => {
                    sequence(&[("down", false), ("down", true)], w, cx);
                }
                4 if path == "行002.txt" => {
                    sequence(&[("up", true), ("enter", false), ("space", false)], w, cx);
                }
                5 if path == "行001.txt" && !g.split.detail && g.checked.is_empty() => {
                    key("right", w, cx);
                }
                6 if path == "行001.txt" && g.split.detail => {
                    let clean = git_text(&root, &["diff", "--cached", "--name-only"]).is_empty();
                    eprintln!("Git reveal move_commands=true detail=true clean={clean}");
                    self.close_authorized(w, cx);
                }
                _ => return false,
            }
            return true;
        }
        if n == 22 {
            assert!(g.page == Page::Changes);
            for i in 0..32 {
                git_text(&root, &["branch", &format!("new-{i:02}")]);
            }
            self.switch_page(Page::Refs, w, cx);
            return true;
        }
        if (15..=33).contains(&n) {
            assert!(g.page == Page::Refs);
            let b = &g.board;
            let r = &g.refs;
            let last_branch = b.selected == Some(3) && r.selected.is_none() && r.tag.is_none();
            let last_tag = b.selected.is_none()
                && r.selected.as_ref() == r.tags.last()
                && r.tag
                    .as_ref()
                    .is_some_and(|tag| Some(&tag.name) == r.tags.last());
            match n {
                15 => {
                    assert_eq!(b.branches.len(), 4);
                    assert_eq!(r.tags.len(), 2);
                    key("home", w, cx);
                }
                16 => {
                    assert!(b.selected == Some(0) && r.selected.is_none());
                    sequence(&[("down", false), ("down", true), ("down", true)], w, cx);
                }
                17 => {
                    eprintln!(
                        "Git reveal refs_branches={last_branch} index={:?}",
                        b.selected
                    );
                    key("end", w, cx);
                }
                18 => {
                    assert!(last_tag);
                    sequence(&[("up", false), ("up", true)], w, cx);
                }
                19 => {
                    eprintln!(
                        "Git reveal refs_crossed={last_branch} index={:?} tag={:?}",
                        b.selected, r.selected
                    );
                    key("home", w, cx);
                }
                20 => {
                    sequence(
                        &[
                            ("down", false),
                            ("down", true),
                            ("down", true),
                            ("down", true),
                            ("down", true),
                            ("space", true),
                            ("enter", true),
                            ("shift-up", false),
                        ],
                        w,
                        cx,
                    );
                }
                21 => {
                    let main = git_text(&root, &["branch", "--show-current"]).trim() == "main";
                    let clean = git_text(&root, &["diff", "--cached", "--name-only"]).is_empty();
                    eprintln!(
                        "Git reveal refs_tag={last_tag} list={} main={main} clean={clean} index={:?} tag={:?}",
                        !g.split.detail, b.selected, r.selected
                    );
                    self.switch_page(Page::Changes, w, cx);
                }
                23..=26 => {
                    assert_eq!(b.branches.len(), 36);
                    if r.scroll.children_count() != b.branches.len() + r.tags.len() + 2 {
                        return false;
                    }
                    let view = r.scroll.bounds();
                    let row = if n == 24 {
                        1
                    } else {
                        b.branches.len() + r.tags.len() + 1
                    };
                    let cell = r.scroll.bounds_for_item(row).unwrap();
                    let y = cell.top() + r.scroll.offset().y - view.top();
                    let visible = y >= px(0.) && y + cell.size.height <= view.size.height + px(0.5);
                    let selected = if n == 24 {
                        b.selected == Some(0) && r.selected.is_none()
                    } else {
                        last_tag
                    };
                    eprintln!(
                        "Git reveal refs_{n} selected={selected} visible={visible} y={y:?} height={:?} viewport={:?}",
                        cell.size.height, view.size.height
                    );
                    match n {
                        23 => key("home", w, cx),
                        24 => key("end", w, cx),
                        25 => {
                            r.scroll.set_offset(Default::default());
                            cx.notify();
                        }
                        _ => sequence(
                            &[("right", false), ("right", true), ("shift-enter", false)],
                            w,
                            cx,
                        ),
                    }
                }
                27 => {
                    let modern = ghostty_host::macos_14_or_later();
                    eprintln!(
                        "Git reveal modern={modern} right_ignored={} tag={last_tag}",
                        !g.split.detail
                    );
                    b.filter.view.focus_handle(cx).focus(w, cx);
                    b.filter.set_query(tr("筛选分支和标签"), Some("qa-"));
                    cx.notify();
                }
                28 | 29 => {
                    let native = b.filter.search_focused();
                    let focused = b.filter.view.focus_handle(cx).is_focused(w);
                    if !native || !focused || b.query != "qa-" {
                        if retry.is_multiple_of(10) {
                            eprintln!(
                                "Git filter step={n} native={native} focused={focused} query={:?}",
                                b.query
                            );
                        }
                        return false;
                    }
                    if n == 28 {
                        sequence(
                            &[
                                ("home", true),
                                ("down", true),
                                ("space", true),
                                ("enter", true),
                            ],
                            w,
                            cx,
                        );
                    } else {
                        eprintln!(
                            "Git reveal filter={focused} responder={native} isolated={last_tag} list={}",
                            !g.split.detail
                        );
                        self.focus_git_list(w, cx);
                        cx.notify();
                    }
                }
                30 => {
                    if b.filter.search_focused() {
                        return false;
                    }
                    sequence(&[("up", true), ("ctrl-up", false), ("enter", true)], w, cx);
                }
                31 => {
                    let first = r.selected.as_deref() == Some("qa-first")
                        && r.tag.as_ref().is_some_and(|tag| tag.name == "qa-first");
                    let clean = git_text(&root, &["diff", "--cached", "--name-only"]).is_empty();
                    let main = git_text(&root, &["branch", "--show-current"]).trim() == "main";
                    eprintln!(
                        "Git reveal returned={first} list={} main={main} clean={clean}",
                        !g.split.detail
                    );
                    b.filter.view.focus_handle(cx).focus(w, cx);
                    cx.notify();
                }
                32 => {
                    if !b.filter.search_focused() {
                        return false;
                    }
                    eprintln!(
                        "Git reveal native_arrows={}",
                        b.filter.fixture_filter_arrows()
                    );
                }
                33 => {
                    if !b.query.is_empty() {
                        return false;
                    }
                    let same = r.selected.as_deref() == Some("qa-first");
                    eprintln!("Git reveal cleared_filter=true unchanged={same}");
                    self.switch_page(Page::Changes, w, cx);
                }
                _ => return false,
            }
            return true;
        }
        let Some(repo) = &g.repo else {
            return false;
        };
        let Some(preview) = &g.preview else {
            return false;
        };
        let Some((path, side)) = &g.selected else {
            return false;
        };
        assert_eq!(preview.change.path, *path);
        assert_eq!(preview.staged, *side);
        let changes = &repo.status.changes;
        let items = rows(changes, &g.checked);
        let row = items
            .iter()
            .position(|r| matches!(*r,Row::File(i,s) if s==*side && changes[i].path==*path))
            .unwrap();
        let visible = {
            let scroll = g.change_scroll.0.borrow();
            // A finished Git read can still precede the layout that consumes
            // this request. Never divide the previous frame by the new row count.
            if let Some(request) = &scroll.deferred_scroll_to_item {
                eprintln!(
                    "Git reveal waiting step={n} pending_row={} target={row}",
                    request.item_index
                );
                return false;
            }
            let Some(dim) = scroll.last_item_size else {
                return false;
            };
            let height = dim.contents.height / items.len() as f32;
            let y = px(8.) + scroll.base_handle.offset().y + height * row;
            // Neither the painted button nor the clip includes the trailing gap.
            let viewport = scroll.base_handle.bounds().size.height - px(1.);
            let bottom = y + height - px(1.);
            let shown = y >= px(-0.5) && bottom <= viewport + px(0.5);
            eprintln!(
                "Git reveal row={row} top={y:?} height={height:?} viewport={:?} visible={shown}",
                viewport
            );
            shown
        };
        let checked = g.checked.contains(&(path.clone(), *side));
        match n {
            3 => {
                assert_eq!(path, "行000.txt");
                assert!(!side && visible);
                key("end", w, cx);
            }
            4 => {
                assert_eq!(path, "行089.txt");
                eprintln!("Git reveal end={visible}");
                key("space", w, cx);
            }
            5 => {
                eprintln!("Git reveal inserted={visible} checked={checked}");
                key("space", w, cx);
            }
            6 => {
                assert!(!checked);
                key("home", w, cx);
            }
            7 => {
                assert!(visible && path == "行000.txt" && !side);
                self.act(Op::StageGit, w, cx);
            }
            8 => {
                assert!(path == "行000.txt" && *side);
                eprintln!(
                    "Git reveal staged={visible} diff={}",
                    preview.text.contains("内容000")
                );
                std::fs::write(root.join("行000.txt"), WORKTREE).unwrap();
                self.refresh_git_from_bar(cx);
            }
            9 => {
                assert!(path == "行000.txt" && *side && preview.change.unstaged());
                assert!(!preview.text.contains("独立工作区"));
                sequence(
                    &[
                        ("up", true),
                        ("space", false),
                        ("space", true),
                        ("down", true),
                        ("space", false),
                        ("down", true),
                    ],
                    w,
                    cx,
                );
            }
            10 => {
                let staged = path == "行000.txt"
                    && *side
                    && checked
                    && preview.text.contains("内容000")
                    && !preview.text.contains("独立工作区");
                let previous =
                    g.checked.contains(&("行089.txt".into(), false)) && g.checked.len() == 2;
                eprintln!("Git reveal crossing={visible} staged={staged} previous={previous}");
                sequence(&[("home", true), ("space", false)], w, cx);
            }
            11 => {
                let worktree =
                    path == "行000.txt" && !side && checked && preview.text.contains("独立工作区");
                let separate = g.checked.contains(&(path.clone(), true)) && g.checked.len() == 3;
                eprintln!("Git reveal worktree={worktree} separate={separate} visible={visible}");
                sequence(&[("space", false), ("end", true), ("space", false)], w, cx);
            }
            12 => {
                assert!(path == "行000.txt" && *side && !checked && g.checked.len() == 1);
                sequence(&[("up", true), ("space", false), ("down", true)], w, cx);
            }
            13 => {
                assert!(path == "行000.txt" && *side && g.checked.is_empty());
                let index = git_text(&root, &["show", ":行000.txt"]) == "内容000\n";
                eprintln!("Git reveal cleared={visible} index_unchanged={index}");
                self.act(Op::StageGit, w, cx);
            }
            14 => {
                assert!(path == "行000.txt" && !side);
                let clean = git_text(&root, &["diff", "--cached", "--name-only"]).is_empty();
                let intact = (0..90).all(|i| {
                    std::fs::read_to_string(root.join(format!("行{i:03}.txt"))).unwrap()
                        == if i == 0 {
                            WORKTREE.to_owned()
                        } else {
                            format!("内容{i:03}\n")
                        }
                });
                eprintln!("Git reveal unstaged={visible} index={clean} intact={intact}");
                for name in ["qa-a", "qa-b", "qa-c"] {
                    git_text(&root, &["branch", name]);
                }
                for name in ["qa-first", "qa-last"] {
                    git_text(&root, &["tag", name]);
                }
                self.switch_page(Page::Refs, w, cx);
            }
            34 | 35 => {
                // Start reading one file, then operate on a different checked
                // path in the same event turn, before the read can complete.
                let staged = n == 35;
                let other = if staged { "行002.txt" } else { "行001.txt" };
                let find = |name: &str| changes.iter().position(|c| c.path == name).unwrap();
                let target = find("行089.txt");
                let selected = find(other);
                let unrelated = find("行088.txt");
                assert!(g.checked.is_empty());
                if staged {
                    assert_eq!(git_text(&root, &["show", ":行089.txt"]), "内容089\n");
                    assert_eq!(
                        git_text(&root, &["diff", "--cached", "--numstat"])
                            .lines()
                            .count(),
                        1
                    );
                    self.check_change(unrelated, false, cx);
                }
                self.check_change(target, staged, cx);
                self.select_git(selected, false, cx);
                let read = self.git.pending_selection();
                self.act(Op::StageGit, w, cx);
                assert!(!self.git.writing && !read.cancelled());
                self.act(Op::GitAction(Action::Batch(staged)), w, cx);
                assert!(self.git.writing && read.cancelled() && !self.git.loading);
                eprintln!("Git reveal batch unstage={staged} preview_cancelled=true");
            }
            36 => {
                let clean = git_text(&root, &["diff", "--cached", "--name-only"]).is_empty();
                assert_eq!(g.checked.len(), 1);
                assert!(g.checked.contains(&("行088.txt".into(), false)));
                assert!(path == "行002.txt" && !side);
                assert_eq!(
                    std::fs::read_to_string(root.join("行089.txt")).unwrap(),
                    "内容089\n"
                );
                eprintln!(
                    "Git reveal batch clean={clean} selection=true intact=true opposite_kept=true"
                );
                self.close_authorized(w, cx);
            }
            _ => return false,
        }
        true
    }
}
