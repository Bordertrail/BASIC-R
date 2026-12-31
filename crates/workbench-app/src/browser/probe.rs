//! File navigation, selection and restart checks for disposable projects.
use super::*;
impl Workbench {
    pub(crate) fn check_files(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let file = Path::new("源代码/例子.txt");
        if self.mode == Mode::RestoreFiles {
            let draft = std::env::var("WB_DRAFT_RESTORE").ok();
            let moved = Path::new("源代码/改名后.txt");
            let file = if draft.as_deref() == Some("save-moved") {
                moved
            } else {
                file
            };
            if step == 4 {
                if self.tools.visible
                    && self.tools.tasks_visible
                    && self.tools.selected == 1
                    && !self.tools.busy()
                    && !self.session.root.join("unexpected-command").exists()
                {
                    eprintln!("Tools restored=true task=true passive=true");
                }
                if self.browser.rows.len() == 9
                    && self
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.path == file)
                    && self.source.selection_utf16() == Some((4, 6))
                {
                    eprintln!("Files restarted=true expanded=true selection=true");
                    if self.terminals.tabs.iter().map(|t| t.id).collect::<Vec<_>>() == [2, 0]
                        && self.active == 0
                        && self.shells.len() == 2
                    {
                        eprintln!("Tabs restored=true active=true");
                    }
                }
                if draft.as_deref() == Some("move-marked") {
                    assert!(self.editor.dirty);
                    assert_eq!(
                        self.source.text().as_deref(),
                        Some("崩溃前未保存的变更😀\ne\u{301}\n")
                    );
                    assert!(self.source.fixture_source_mark(true));
                    // A rename started earlier can finish while the IME owns
                    // a marked range. Deliver its real on-disk result now.
                    let dest = self.session.root.join(moved);
                    assert!(!dest.exists());
                    std::fs::rename(self.session.root.join(file), dest).unwrap();
                    self.apply_move(file, Some(moved), cx);
                    assert!(self.source.composing());
                    self.poll_editor(cx);
                    assert!(self.source.fixture_source_mark(false));
                    self.source.reveal(4, 2);
                    self.poll_editor(cx);
                    self.remember_files();
                } else if draft.as_deref() == Some("fast-save") {
                    assert!(!self.unsaved());
                    assert!(self.source.fixture_editor_draft());
                    std::fs::write(self.session.root.join(file), "外部修改").unwrap();
                    self.save_editor(None, w, cx);
                    // Consume the edit revision while the save is in flight.
                    // A rejected save still needs a new crash checkpoint.
                    assert!(self.editor.saving);
                    self.poll_editor(cx);
                } else if let Some(case) = draft.as_deref() {
                    assert_eq!(
                        self.source.text().as_deref(),
                        Some("崩溃前未保存的变更😀\ne\u{301}\n")
                    );
                    assert!(self.editor.dirty && self.unsaved() && !self.preview);
                    assert_eq!(self.browser.external.is_some(), case == "conflict");
                    self.save_editor(None, w, cx);
                } else {
                    w.remove_window();
                }
            } else if step > 4
                && let Some(case) = draft.as_deref()
            {
                assert!(step < 40);
                if self.editor.saving {
                    return;
                }
                if case == "move-marked" {
                    self.poll_editor(cx);
                    if step < 7 {
                        return;
                    }
                    assert!(self.editor.dirty && !self.source.composing());
                    assert_eq!(
                        self.source.text().as_deref(),
                        Some("崩溃前未保存的变更😀\ne\u{301}\n")
                    );
                    eprintln!("Draft moved=true marked_cancelled=true dirty=true");
                } else if case == "fast-save" {
                    assert!(self.editor.dirty && self.unsaved() && self.browser.error.is_some());
                    assert_eq!(
                        std::fs::read_to_string(self.session.root.join(file)).unwrap(),
                        "外部修改"
                    );
                    eprintln!("Draft fast_save=true conflict=true dirty=true");
                } else if case == "conflict" {
                    assert!(self.editor.dirty && self.browser.external.is_some());
                    assert_eq!(
                        self.source.text().as_deref(),
                        Some("崩溃前未保存的变更😀\ne\u{301}\n")
                    );
                    assert_eq!(
                        std::fs::read_to_string(self.session.root.join(file)).unwrap(),
                        "外部修改"
                    );
                    assert!(self.guard_edit(Intent::Reload, w, cx));
                    assert!(self.modal == Some(Modal::Unsaved));
                    self.resolve_edit(false, w, cx);
                    eprintln!("Draft recovered=true external=true refused=true discarded=true");
                } else {
                    assert!(!self.editor.dirty && !self.unsaved());
                    eprintln!("Draft recovered=true external=false saved=true");
                }
                w.remove_window();
            }
            return;
        }
        let valid = match step {
            2 | 4 => {
                let target = if step == 2 {
                    Path::new("源代码")
                } else {
                    file
                };
                let expected = if step == 2 { 1 } else { 8 };
                if let Some(row) = self.browser.rows.iter().find(|r| r.path == target).cloned() {
                    self.select_row(&row, w, cx);
                    self.browser.rows.len() == expected
                } else {
                    false
                }
            }
            6 => {
                let ok = self.check_context(file, w, cx)
                    && self
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.bom && d.crlf && d.text == "前😀\n终端后");
                self.act(Op::Find, w, cx);
                ok && self.search_terminal == Some(false) && self.search.check_find(true)
            }
            7 => {
                self.act(Op::Escape, w, cx);
                self.act(Op::Draft, w, cx);
                let ok = self.source.caret() == [2, 1]
                    && self.draft.contains("例子.txt:2")
                    && self.draft.contains("Selected text: \"终端\"");
                self.act(Op::Escape, w, cx);
                let ok = ok && self.source.context_probe();
                self.poll_query(w, cx);
                let ok = ok && self.basket.items.len() == 1;
                self.act(Op::Collect, w, cx);
                self.act(Op::Basket, w, cx);

                ok
            }
            8 => {
                let ok = self.modal.is_none();
                self.probe_trash_change(w, cx);
                self.source.load("保留草稿😀");
                self.read_file("源代码/binary".into(), w, cx);
                ok
            }
            9 => {
                if self
                    .browser
                    .failure
                    .as_ref()
                    .is_some_and(|f| f.1 == Path::new("源代码/binary"))
                    && self.browser.error.is_none()
                    && self.unsaved()
                    && self.modal.is_none()
                    && self.source.text().as_deref() == Some("保留草稿😀")
                    && self
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.path == file)
                {
                    eprintln!("Files real=true focus=true selection=true binary_rejected=true");
                }
                self.read_file(file.into(), w, cx);
                if self.browser.failure.is_some() || !self.unsaved() {
                    return cx.quit();
                }
                self.source
                    .load(&self.browser.document.as_ref().unwrap().text);
                self.source.reveal(4, 2);
                self.jump_in_source(0, 1, cx);
                self.navigate(Direction::Back, w, cx);
                if self.source.selection_utf16() != Some((4, 6)) {
                    return cx.quit();
                }
                self.navigate(Direction::Forward, w, cx);
                if self.source.selection_utf16() != Some((0, 1)) {
                    return cx.quit();
                }
                self.navigate(Direction::Back, w, cx);
                eprintln!("Files draft_kept=true reselect=true same_file_history=true");
                self.read_file("源代码/另一个.txt".into(), w, cx);
                true
            }
            11 => {
                let ok = self.browser.navigation.tabs().len() == 2;
                self.navigate(Direction::Back, w, cx);
                ok
            }
            13 => {
                let ok = self.source.selection_utf16() == Some((4, 6))
                    && self
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.path == file);
                self.navigate(Direction::Forward, w, cx);
                ok
            }
            15 => {
                let ok = self
                    .browser
                    .document
                    .as_ref()
                    .is_some_and(|d| d.text == "other");
                self.close_tabs(file, Scope::Others, w, cx);
                ok
            }
            17 => {
                if self.browser.navigation.tabs() == [file.to_path_buf()]
                    && self
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.path == file)
                {
                    eprintln!("Files tabs=true history=true selection_restored=true");
                }
                self.read_file("源代码/文 档#.md".into(), w, cx);
                true
            }
            19 | 24 => ghostty_host::titles::fixture_find_menu(w, cx),
            20 | 25 => {
                let empty = self.search.preview_query().is_some_and(|s| s.is_empty());
                self.search.check_find(true);
                empty && self.preview && self.search_terminal == Some(false)
            }
            22 => {
                let ok = self.search.check_find(false);
                self.act(Op::Escape, w, cx);
                // The route-only regression cannot establish AppKit activation.
                // Keep its result distinct from the local event monitor test.
                let direct = std::env::var_os("WB_FILES_ROUTING").is_some();
                let sent = if direct {
                    self.finder.input.fixture_find_route()
                } else {
                    self.finder.input.fixture_file_find(false)
                };
                if sent {
                    self.poll_query(w, cx);
                    if direct {
                        eprintln!("Find routed_preview=true monitor=untested");
                    } else {
                        eprintln!("Find local_preview=true");
                    }
                }
                let restored = self.search.preview_query().as_deref() == Some("终端");
                eprintln!("Preview query restored={restored}");
                self.act(Op::Escape, w, cx);
                self.act(Op::Preview(false), w, cx);
                let source = self.source.text().is_some_and(|t| t.starts_with("# "));
                self.read_file("源代码/网页.html".into(), w, cx);
                eprintln!(
                    "Markdown found={ok} source={source} error={:?}",
                    self.browser.error
                );
                ok && restored && source && !self.preview
            }
            27 => {
                if self.search.check_find(false) && self.browser.error.is_none() {
                    eprintln!("Files markdown=true html=true web_find=true");
                }
                self.act(Op::Escape, w, cx);
                self.read_file("源代码/demo.ts".into(), w, cx);
                true
            }
            29 => {
                let ok = self.source.has_color(0);
                self.source.restore_position(3, 8, 1400.);
                let y = self.source.scroll_offset();
                let valid = self.source.selection_utf16() == Some((3, 8)) && (y - 1400.).abs() < 2.;
                self.source.load("🙂");
                self.source.restore_position(usize::MAX, usize::MAX, 0.);
                let end = self.source.selection_utf16() == Some((2, 2));
                self.source.restore_position(1, 1, 0.);
                let pair = self.source.selection_utf16() == Some((0, 0));
                if valid && end && pair {
                    eprintln!("Files independent_scroll=true stale=true emoji_boundary=true")
                } else {
                    eprintln!("Files position y={y} valid={valid} end={end} pair={pair}")
                }
                self.source
                    .load(&self.browser.document.as_ref().unwrap().text);
                self.schedule_highlight(cx);
                self.source.reveal(2050, 0);
                ok
            }
            30 => {
                let ok = !self.source.has_color(0) && self.source.has_color(2050);
                self.source.reveal(0, 0);
                if ok {
                    eprintln!("Files viewport=true clipped=true")
                }
                ok
            }
            31 => {
                self.act(Op::Symbols, w, cx);
                self.source.has_color(0)
                    && self.source.has_color(6)
                    && self.syntax.symbols.len() == 1
            }
            32 => {
                self.jump_symbol(0, w, cx);
                if self.source.caret() == [2, 17] && !self.unsaved() && self.source.revision() == 0
                {
                    eprintln!("Files color=true symbol=true unchanged=true");
                }
                self.read_file(file.into(), w, cx);
                true
            }
            33 => {
                self.select_workspace_pane(true, w, cx);
                self.act(Op::ToggleTop, w, cx);
                w.dispatch_action(Box::new(menu::SearchProject), cx);
                true
            }
            35 => {
                if !self.git.visible || !self.top_hidden || self.modal != Some(Modal::Finder) {
                    eprintln!("Search menu did not preserve the collapsed Git pane");
                    w.remove_window();
                    return;
                }
                self.finder.input.set_query("文件名或路径", Some("demo"));
                true
            }
            39 => {
                let ok = self.finder.results.hits.len() == 1 && self.search_probe(cx);
                if ok && self.finder.input.fixture_search_paste() {
                    eprintln!(
                        "Search attached=true focused=true paste=true private=true emoji=true modifiers=true"
                    );
                }
                self.act(Op::Tab(1), w, cx);
                self.act(Op::Query(finder::Choice::Regex), w, cx);
                self.finder
                    .input
                    .set_query("搜索文字", Some("function h.llo"));
                ok
            }
            44 => {
                self.draw_search_preview(cx);
                true
            }
            45 => {
                let ok = self.finder.query.text
                    && self.finder.results.hits.len() == 1
                    && self.finder.context.len() == 6;
                if self.preview_probe(cx) {
                    eprintln!("Search preview=true selected=true private_copy=true readonly=true");
                }
                self.submit_hit(0, w, cx);
                ok
            }
            48 => {
                if self.source.selection_utf16() == Some((13, 27)) && self.source.caret() == [2, 8]
                {
                    if !self.git.visible && !self.top_hidden {
                        eprintln!("Search menu_preserved=true hit_switched=true");
                    }
                    eprintln!("Files project_search=true regex=true context=true reveal=true");
                } else {
                    eprintln!(
                        "Unexpected search selection {:?}",
                        self.source.selection_utf16()
                    );
                }
                self.read_file(file.into(), w, cx);
                true
            }
            51 => {
                std::fs::create_dir_all(self.session.root.join("折叠/模块/子库")).unwrap();
                fixture::control("add-terminal", w, cx);
                true
            }
            56 => {
                let ok = self.active == 1 && self.shells[1].probe(c"first-中文", c"second", true);
                fixture::control("add-terminal", w, cx);
                ok
            }
            61 => {
                let ok = self.active == 2 && self.shells[2].probe(c"second-中文", c"first", true);
                ok && self.probe_tab_drag(w, cx)
            }
            63 => {
                let ok = self.active == 0 && self.terminals.tabs[0].id == 2;
                if ok {
                    eprintln!("Terminal drag=true active=true");
                }
                ok
            }
            64 => {
                self.git_folder("折叠/模块/子库".into(), cx);
                std::fs::rename(
                    self.session.root.join("折叠/模块/子库"),
                    self.session.root.join("折叠/模块/已移动"),
                )
                .unwrap();
                self.browser.events.is_some()
                    && !self.browser.loading
                    && self.browser.scheduled.is_none()
            }
            66 => {
                let ok = self.shells[0].probe(c"second-中文", c"first", false)
                    && self.shells[2].probe(c"first-中文", c"second", false);
                self.act(Op::CloseTerminal(0), w, cx);
                ok && self.modal.is_none()
            }
            68 => {
                self.act(Op::Tab(2), w, cx);
                true
            }
            70 | 75 => {
                let ok = self.modal.is_none() && self.shells.len() == 3 && self.active == 2;
                fixture::control("close-shell-one", w, cx);
                ok
            }
            72 | 77 => {
                use ghostty_host::titles::{self, ClosePrompt};
                let ok = matches!(self.modal, Some(Modal::CloseTerminal(1, _)))
                    && titles::fixture_terminal_alert(w, true);
                if ok {
                    titles::close_prompt(
                        w,
                        if step == 72 {
                            ClosePrompt::TestCancel
                        } else {
                            ClosePrompt::TestClose
                        },
                    );
                }
                ok
            }
            78 => {
                let ok = self.modal.is_none() && self.active == 1 && self.shells.len() == 2;
                if ok {
                    eprintln!("Terminal controls add=true cancel=true confirm=true native=true");
                }
                ok
            }
            79 => {
                if self.git.folder == Path::new("折叠/模块") {
                    eprintln!("Files recursive=true ancestor=true");
                }
                for dir in ["折叠/模块/已移动", "折叠/模块", "折叠"] {
                    std::fs::remove_dir(self.session.root.join(dir)).unwrap();
                }
                self.act(Op::Tab(0), w, cx);
                true
            }
            81 => {
                let previous = self.layout.top;
                self.layout.top = 0.547;
                let mut valid = true;
                for git in [false, true, false] {
                    self.top_hidden = true;
                    self.select_workspace_pane(git, w, cx);
                    self.select_workspace_pane(git, w, cx);
                    valid &=
                        !self.top_hidden && self.git.visible == git && self.layout.top == 0.547;
                }
                self.layout.top = previous;
                if valid {
                    eprintln!("Files pane_reopened=true repeated=true layout=true")
                }
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                valid
            }
            85 => {
                if self.shells[0].probe(c"second-中文", c"first", false) && self.shells[0].ready()
                {
                    eprintln!(
                        "Tabs isolated=true reordered=true protected=true cancel=true closed=true"
                    );
                }
                std::fs::write(self.session.root.join("basic-workspace.json"),r#"{"tasks":[{"name":"任务一","command":"touch unexpected-command"},{"name":"任务二","command":"touch unexpected-command"}]}"#).unwrap();
                self.workspace_key(true, w, cx);
                true
            }
            87 | 89 => {
                let key = if step == 87 { "cmd-1" } else { "cmd-2" };
                w.defer(cx, move |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
                });
                if step == 87 {
                    self.tools.visible && !self.tools.tasks_visible && self.tools.deck().is_none()
                } else {
                    !self.tools.visible && self.pages.selected.is_none()
                }
            }
            91 => {
                if !self.tools.visible || self.tools.tasks_visible {
                    return cx.quit();
                }
                eprintln!("Files empty_service_return=true shortcut_roundtrip=true");
                self.act(Op::Task(tools::Action::Select(1)), w, cx);
                self.tools.selected == 1
            }
            94 => {
                std::fs::write(self.session.root.join("稍后刷新.txt"), "new").unwrap();
                self.browser.paused.is_some()
            }
            104 => {
                let paused = !self
                    .browser
                    .rows
                    .iter()
                    .any(|r| r.path == Path::new("稍后刷新.txt"));
                self.workspace_key(false, w, cx);
                paused
            }
            116 => {
                if self
                    .browser
                    .rows
                    .iter()
                    .any(|r| r.path == Path::new("稍后刷新.txt"))
                {
                    eprintln!("Files deferred=true resumed=true");
                }
                std::fs::remove_file(self.session.root.join("稍后刷新.txt")).unwrap();
                self.workspace_key(true, w, cx);
                true
            }
            119 if std::env::var_os("WB_CRASH_TEST").is_some() => {
                if self
                    .browser
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.path == file)
                    && !self.unsaved()
                {
                    assert!(self.source.fixture_editor_draft());
                    if self.unsaved() {
                        for shell in &self.shells {
                            let pid = shell.fixture_pid();
                            assert!(pid > 1 && pid <= i32::MAX as u64);
                            eprintln!("M0 pid={pid}");
                        }
                        eprintln!("Crash fixture ready dirty=true");
                    }
                }
                true
            }
            119 => {
                w.remove_window();
                return;
            }
            _ => true,
        };
        if !valid {
            eprintln!("Files failed step={step}");
            w.remove_window();
        }
    }
}
