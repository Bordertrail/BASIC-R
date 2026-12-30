use super::*;
use crate::git::list_probe::{command, git_text};
use ConflictOp::*;
use std::{fs, path::Path};

const ROOT: &str = "合并与删除";
const TEXT: &str = "选择 [a].txt";
const BINARY: &str = "两份数据.dat";
const REMOVED: &str = "保留删除.txt";
const CURRENT_BYTES: &[u8] = b"\0ours\xff";
const CHANGED: &str = "磁盘或索引中的冲突已改变。请重新加载后再保存。";

fn file(a: &str, b: &str, c: &str) -> String {
    let middle = "上下文 1\n上下文 2\n上下文 3\n上下文 4\n上下文 5\n上下文 6\n上下文 7\n上下文 8\n";
    format!("标题 e\u{301} 👩‍💻\n{a}\n{middle}{b}\n{middle}{c}\n结束处\n")
}
fn merged() -> String {
    file("甲 😀", "乙 来自传入", "丙 当前\n丙 传入")
}
fn prepare(dir: &Path) {
    fs::create_dir(dir).unwrap();
    let git = |args: &[&str]| git_text(dir, args);
    git(&["init", "-qb", "main"]);
    for (key, value) in [
        ("user.name", "Tester"),
        ("user.email", "test@example.invalid"),
        ("merge.conflictStyle", "diff3"),
    ] {
        git(&["config", "--local", key, value]);
    }
    fs::write(dir.join(".gitattributes"), "*.txt conflict-marker-size=9\n").unwrap();
    let record = |text: String, data: &[u8], keep: Option<&str>, label: &str| {
        fs::write(dir.join(TEXT), text).unwrap();
        fs::write(dir.join(BINARY), data).unwrap();
        if let Some(s) = keep {
            fs::write(dir.join(REMOVED), s).unwrap();
        } else {
            git(&["rm", "--", REMOVED]);
        }
        git(&["add", "-A"]);
        git(&["commit", "-qm", label]);
    };
    record(
        file("甲 原始", "乙 原始", "丙 原始"),
        b"\0base",
        Some("基础\n"),
        "base",
    );
    git(&["switch", "-qc", "feature"]);
    record(
        file("甲 传入", "乙 来自传入", "丙 传入"),
        b"\0theirs",
        None,
        "incoming",
    );
    git(&["switch", "-q", "main"]);
    record(
        file("甲 😀", "乙 当前 e\u{301}", "丙 当前"),
        CURRENT_BYTES,
        Some("当前保留\n"),
        "ours",
    );
    assert_eq!(
        command(dir)
            .args(["merge", "feature"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    assert_eq!(git(&["ls-files", "-u"]).lines().count(), 8);
}
impl ConflictSheet {
    // Run each key outside the owner's update, then inspect the native
    // result editor on a later frame. The parent must never own this bar.
    fn merge_find_ready(&self, cx: &mut App) -> bool {
        self.fixture_form(cx, |form, sheet, cx| {
            let phase = self.find_step.get();
            let visible = form.editor.find_source(SourceFind::Visible);
            let focused = form.editor.view.focus_handle(cx).is_focused(sheet);
            if form.editor.text().as_deref() != Some(&self.draft)
                || form
                    .sources
                    .iter()
                    .any(|p| p.find_source(SourceFind::Visible))
            {
                return false;
            }
            let key = match phase {
                0 if !visible && focused && sheet.is_action_available(&Find, cx) => "cmd-f",
                1 if visible && sheet.is_action_available(&NextMatch, cx) => "cmd-g",
                2 if visible && sheet.is_action_available(&PreviousMatch, cx) => "cmd-shift-g",
                3 if visible && sheet.is_action_available(&menu::HideFind, cx) => "",
                4 if !visible && focused && !sheet.is_action_available(&menu::HideFind, cx) => {
                    "cmd-f"
                }
                5 if visible => "escape",
                // AppKit hides the bar before GPUI has repainted the action
                // tree. Inspect the new frame, as for the menu path above.
                6 if !visible && focused && !sheet.is_action_available(&menu::HideFind, cx) => {
                    eprintln!(
                        "Merge find hidden=true escape=true focused=true draft=true sources=true"
                    );
                    return true;
                }
                _ => {
                    crate::request_fixture_frame(sheet, cx);
                    return false;
                }
            };
            eprintln!("Merge find phase={phase} visible={visible} focused={focused}");
            self.find_step.set(phase + 1);
            sheet.defer(cx, move |w, cx| {
                if key.is_empty() {
                    w.dispatch_action(Box::new(menu::HideFind), cx);
                } else {
                    w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
                }
            });
            false
        })
    }
    fn selection_matches(&self, index: usize) -> bool {
        self.items.get(index).is_some_and(|b| {
            let start = self.draft[..b.range.start].encode_utf16().count();
            self.selection == index
                && self.host.as_ref().unwrap().editor.selection_utf16() == Some((start, start))
        })
    }
    fn form_active(&self, step: u32, cx: &mut App) -> bool {
        self.fixture_form(cx, |form, w, cx| {
            let ready = match step {
                8 | 18 => {
                    w.viewport_size().width >= px(640.)
                        && form.sources[1].fixture_attached()
                        && form.sources[2].fixture_attached()
                        && !form.sources[0].fixture_attached()
                        && form.editor.fixture_attached()
                }
                12 | 15 => {
                    let i = if step == 12 { 2 } else { 0 };
                    w.viewport_size().width < px(640.)
                        && form.editor.fixture_attached()
                        && form
                            .sources
                            .iter()
                            .enumerate()
                            .all(|(idx, p)| p.fixture_attached() == (i == idx))
                }
                22 | 23 => form.editor.view.focus_handle(cx).is_focused(w),
                33 => form.error.visible(),
                _ => true,
            };
            if !ready {
                crate::request_fixture_frame(w, cx);
            }
            ready
        })
    }
}
impl Workbench {
    pub(super) fn waiting_for_file_probe(&self, step: u32, cx: &mut App) -> bool {
        match step {
            22 => {
                self.search_terminal.is_some()
                    || self.source.find_source(SourceFind::Visible)
                    || !self.conflict.merge_find_ready(cx)
            }
            8 | 12 | 15 | 18 | 23 | 33 => !self.conflict.form_active(step, cx),
            47 | 60 | 69 => !self.whole_picker_ready(0, None, cx),
            61 | 62 | 70 => !self.whole_picker_ready(1, None, cx),
            48 => self.conflict.pending != Some(Whole(1)),
            63 | 71 => self.conflict.pending != Some(Whole(0)),
            _ => false,
        }
    }
    pub(in crate::git) fn merge_file_probe(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let dir = self.session.root.join(ROOT);
        let git = |args: &[&str]| git_text(&dir, args);
        let disk = || fs::read_to_string(dir.join(TEXT)).unwrap();
        let unresolved = |name| {
            git(&["--literal-pathspecs", "ls-files", "-u", "--", name])
                .lines()
                .count()
        };
        let selected = if step < 40 {
            TEXT
        } else if step < 53 {
            BINARY
        } else {
            REMOVED
        };
        let ok = match step {
            1 => {
                prepare(&dir);
                self.git_folder(ROOT.into(), cx);
                true
            }
            3 | 40 | 53 => {
                let row = self.git.repo.as_ref().and_then(|r| {
                    r.status
                        .changes
                        .iter()
                        .position(|c| c.path == selected && c.conflict)
                });
                if let Some(i) = row {
                    self.select_git(i, false, cx);
                }
                row.is_some() && self.git.visible && self.modal.is_none()
            }
            5 | 42 | 55 => {
                self.act(Op::Conflict(Open), w, cx);
                self.modal == Some(Modal::Conflict) && self.conflict.path == selected
            }
            8 => {
                self.capture_conflict(c"merge-diff-three", cx);
                let c = &self.conflict;
                c.items.len() == 3
                    && c.source == 1
                    && c.remaining
                    && c.selection_matches(0)
                    && c.snapshot.as_ref().unwrap().size == 9
                    && c.draft == disk()
                    && c.draft.contains("|||||||||")
                    && c.draft.contains("👩‍💻")
            }
            9 => {
                self.act(Op::Conflict(Save), w, cx);
                !self.git.writing
                    && self.conflict.draft == disk()
                    && unresolved(TEXT) == 3
                    && self.conflict.fixture_form(cx, |_, child, _| {
                        child.resize(size(px(460.), px(480.)));
                        true
                    })
            }
            11 | 14 | 16 => {
                let side = match step {
                    11 => 2,
                    14 => 0,
                    _ => 1,
                };
                self.act(Op::Conflict(Source(side)), w, cx);
                self.conflict.source == side
                    && (step != 16
                        || self.conflict.fixture_form(cx, |_, child, _| {
                            child.resize(size(px(850.), px(600.)));
                            true
                        }))
            }
            12 | 15 => {
                self.capture_conflict(
                    if step == 12 {
                        c"merge-incoming"
                    } else {
                        c"merge-base"
                    },
                    cx,
                );
                true
            }
            18..=20 => {
                let forward = step != 19;
                self.act(Op::Conflict(Next(forward)), w, cx);
                self.conflict.selection_matches(usize::from(forward))
            }
            21 | 25 | 26 => {
                self.act(
                    Op::Conflict(Accept(match step {
                        21 => Choice::Theirs,
                        25 => Choice::Ours,
                        _ => Choice::Both,
                    })),
                    w,
                    cx,
                );
                let c = &self.conflict;
                match step {
                    21 => {
                        c.items.len() == 2
                            && c.selection_matches(1)
                            && !c.draft.contains("乙 当前")
                            && !c.draft.contains("乙 原始")
                            && c.fixture_form(cx, |f, w, cx| {
                                f.editor.view.focus_handle(cx).focus(w, cx);
                                true
                            })
                    }
                    25 => {
                        c.items.len() == 1 && c.selection_matches(0) && !c.draft.contains("甲 传入")
                    }
                    _ => !c.remaining && c.items.is_empty() && c.draft == merged() && c.dirty(),
                }
            }
            22 | 23 => {
                if step == 22 {
                    self.conflict.fixture_form(cx, |form, sheet, cx| {
                        eprintln!(
                            "Merge find result_focus={} show={} next={} previous={} hide={}",
                            form.editor.view.focus_handle(cx).is_focused(sheet),
                            sheet.is_action_available(&Find, cx),
                            sheet.is_action_available(&NextMatch, cx),
                            sheet.is_action_available(&PreviousMatch, cx),
                            sheet.is_action_available(&menu::HideFind, cx),
                        );
                        true
                    });
                }
                if !self
                    .conflict
                    .host
                    .as_ref()
                    .unwrap()
                    .editor
                    .fixture_editor_history(step == 23)
                {
                    eprintln!("Merge history unavailable step={step}");
                    return false;
                }
                self.poll_conflict(cx);
                let c = &self.conflict;
                if step == 22 {
                    c.draft == disk() && !c.dirty() && c.items.len() == 3
                } else {
                    c.dirty() && c.items.len() == 2 && !c.draft.contains("乙 当前")
                }
            }
            24 => {
                self.act(Op::Conflict(Next(false)), w, cx);
                self.conflict.selection_matches(0)
            }
            27 => {
                self.capture_conflict(c"merge-edited", cx);
                self.conflict.draft == merged()
            }
            28 => {
                self.act(Op::Conflict(Close), w, cx);
                self.conflict.pending == Some(Close)
            }
            29 => {
                self.capture_conflict(c"merge-discard", cx);
                true
            }
            30 | 49 | 65 | 72 => {
                self.conflict.answer_prompt(matches!(step, 49 | 72), cx);
                true
            }
            31 => {
                let cancelled = self.conflict.pending.is_none()
                    && self.conflict.draft == merged()
                    && self.modal == Some(Modal::Conflict);
                fs::write(dir.join(TEXT), disk().replace("结束处", "外部改")).unwrap();
                self.act(Op::Conflict(Save), w, cx);
                cancelled && self.git.writing
            }
            33 => {
                self.capture_conflict(c"merge-stale", cx);
                self.conflict.error.as_deref() == Some(CHANGED)
                    && self.conflict.host.as_ref().unwrap().error.copied(CHANGED)
                    && self.conflict.draft == merged()
                    && disk().contains("外部改")
                    && unresolved(TEXT) == 3
            }
            34 => {
                self.act(Op::Conflict(Reload), w, cx);
                self.conflict.loading
            }
            36 => {
                let c = &self.conflict;
                let kept = c.dirty()
                    && c.draft == merged()
                    && c.error.is_none()
                    && c.snapshot.as_ref().unwrap().document.as_ref().unwrap().text == disk();
                self.act(Op::Conflict(Save), w, cx);
                kept && self.git.writing
            }
            38 => {
                let valid = self.modal.is_none()
                    && merged() == disk()
                    && git(&["show", &format!(":{TEXT}")]) == merged()
                    && unresolved(TEXT) == 0;
                if valid {
                    eprintln!(
                        "Conflict result diff3=true compact=true stages=true markers=true navigation=true utf16=true undo=true redo=true cancel=true stale=true retained=true saved=true"
                    );
                }
                valid
            }
            44 => {
                self.capture_conflict(c"merge-binary", cx);
                let c = &self.conflict;
                !c.editable()
                    && c.snapshot
                        .as_ref()
                        .unwrap()
                        .versions
                        .iter()
                        .all(|s| s.as_ref().is_some_and(|s| s.text.is_none()))
                    && c.whole_choices() == [(1, "使用当前版本"), (2, "使用传入版本")]
            }
            46 | 59 | 68 => self.conflict.click_whole_menu(cx),
            47 | 62 | 70 => {
                self.queue_option_key("enter");
                true
            }
            48 => self.conflict.pending == Some(Whole(1)) && unresolved(BINARY) == 3,
            51 => {
                let blob = command(&dir)
                    .args(["show", &format!(":{BINARY}")])
                    .output()
                    .unwrap();
                self.modal.is_none()
                    && blob.status.success()
                    && blob.stdout == CURRENT_BYTES
                    && fs::read(dir.join(BINARY)).unwrap() == CURRENT_BYTES
                    && unresolved(BINARY) == 0
            }
            57 => {
                self.capture_conflict(c"merge-removed", cx);
                self.conflict.whole_choices() == [(1, "使用当前版本"), (0, "保留删除")]
                    && self.conflict.snapshot.as_ref().unwrap().versions[2].is_none()
            }
            60 | 69 => {
                self.queue_option_key("down");
                true
            }
            61 => self.whole_picker_ready(1, Some(c"merge-delete-menu"), cx),
            63 | 71 => {
                self.conflict.pending == Some(Whole(0))
                    && unresolved(REMOVED) == 2
                    && dir.join(REMOVED).is_file()
            }
            67 => {
                self.conflict.pending.is_none()
                    && unresolved(REMOVED) == 2
                    && dir.join(REMOVED).is_file()
            }
            75 => {
                let valid = self.modal.is_none()
                    && !dir.join(REMOVED).exists()
                    && git(&["ls-files", "-u"]).is_empty()
                    && git(&["ls-files", "--", REMOVED]).is_empty()
                    && merged() == disk();
                if valid {
                    eprintln!(
                        "Conflict file binary=true current=true missing=true cancelled=true deleted=true index=true"
                    );
                    w.remove_window();
                }
                valid
            }
            _ => true,
        };
        if !ok {
            eprintln!(
                "Conflict file failed step={step} git={:?} error={:?} blocks={} cursor={} dirty={} modal={}",
                self.git.error,
                self.conflict.error,
                self.conflict.items.len(),
                self.conflict.selection,
                self.conflict.dirty(),
                self.modal.is_some()
            );
        }
        ok
    }
}
