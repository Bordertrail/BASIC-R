use super::*;
use ghostty_host::titles;

fn find(root: &Path, cx: &App) -> Option<WindowHandle<Workbench>> {
    windows(cx)
        .into_iter()
        .find(|h| h.read(cx).is_ok_and(|s| s.session.root == root))
}
fn close(peer: WindowHandle<Workbench>, cx: &mut App) -> bool {
    peer.update(cx, |s, w, cx| {
        s.act(Op::Close, w, cx);
        if s.modal == Some(Modal::Close) {
            s.act(Op::Confirm, w, cx);
        }
    })
    .is_ok()
}

impl Workbench {
    fn probe_project_actions(stage: &str, w: &Window, cx: &App) {
        eprintln!(
            "Project actions {stage} files={} git={} search={}",
            w.is_action_available(&ShowFiles, cx),
            w.is_action_available(&ShowGit, cx),
            w.is_action_available(&menu::SearchProject, cx)
        );
    }

    // SIGKILL skips the usual Ghostty surface destructor. Ask each live
    // test PTY for its own foreground PID before arming the crash harness.
    fn catalog_pids(&self, w: &Window, cx: &App) -> bool {
        let mut pids = BTreeSet::new();
        for h in windows(cx) {
            let view = if Some(h) == w.window_handle().downcast::<Self>() {
                self
            } else if let Ok(peer) = h.read(cx) {
                peer
            } else {
                return false;
            };
            for pane in view.shells.iter().flat_map(Deck::leaves) {
                let id = pane.fixture_pid();
                if id == 0 || !pids.insert(id) {
                    return false;
                }
            }
        }
        if pids.len() != 6 {
            return false;
        }
        for pid in pids {
            eprintln!("M0 pid={pid}");
        }
        true
    }
    pub(crate) fn catalog_progress(&self, scenario: &str, step: u32, w: &Window, cx: &App) {
        if scenario == "window-find" && (51..=56).contains(&step) {
            eprintln!(
                "History checkpoint dirty={} original={} previous={} latest={} actions={}",
                self.editor.dirty,
                self.source.text().as_deref() == Some("keep"),
                self.source.text().as_deref() == Some("修改😀"),
                self.source.text().as_deref() == Some("立即保存😀"),
                self.source.fixture_source_history(0, false)
            );
        }
        if scenario == "window-find"
            && step == 8
            && let Some(peer) = find(&self.session.root.join("子项目"), cx)
            && let Ok(s) = peer.read(cx)
        {
            eprintln!(
                "Peer search terminal={:?} focused={} origin={} source={} parent={:?}",
                s.search_terminal,
                s.search.search_focused(),
                s.search_origin == Some(s.shells[0].view.focus_handle(cx)),
                s.source.find_source(SourceFind::Visible),
                self.search_terminal
            );
        }
        let catalog = &cx.global::<WorkspaceCatalog>().0;
        eprintln!(
            "Catalog waiting {scenario} step={step} gpui={} responder={} input={} recent={:?} key={:?} windows={}",
            w.is_window_active(),
            self.shells[0].ready(),
            self.shells[0].fixture_key_target_ready(),
            catalog.recent(),
            cx.active_window().map(|v| v.window_id()),
            windows(cx).len()
        );
    }
    pub(crate) fn catalog_probe(
        &mut self,
        scenario: &str,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if scenario == "source-pinyin" {
            return self.source_pinyin_probe(n, w, cx);
        }
        if scenario == "window-find" {
            return self.window_find_probe(n, w, cx);
        }
        if scenario == "monitor" {
            return self.probe_monitor(n, w, cx);
        }
        if scenario.starts_with("quit-") {
            let ready = self.quit_probe(scenario, n, w, cx);
            if ready {
                eprintln!("Quit probe {scenario} step={n}");
            }
            return ready;
        }
        let root = self.session.root.clone();
        let first = root.join("子项目");
        let second = root.join("另一路/子项目");
        let parked = root.join("未打开/子项目");
        let recent = cx.global::<WorkspaceCatalog>().0.recent().to_vec();
        let peers = windows(cx);
        let self_active = w.is_window_active()
            && cx.active_window() == Some(w.window_handle())
            && self.shells[0].ready();
        let interrupt = scenario == "interrupt";
        match (if interrupt { "order" } else { scenario }, n) {
            ("checkpoint", 1) => {
                self.layout = Layout::restored(0.32, 0.55);
                self.persist_layout();
                self.switch(Some(first), w, cx);
                true
            }
            ("checkpoint", 2) => {
                let Some(peer) = find(&first, cx) else {
                    return false;
                };
                if peers.len() != 2
                    || !peer
                        .update(cx, |s, _, _| {
                            s.layout = Layout::restored(0.35, 0.60);
                            s.persist_layout();
                            true
                        })
                        .unwrap_or(false)
                {
                    return false;
                }
                self.switch(Some(second), w, cx);
                true
            }
            ("checkpoint", 3) => {
                let Some(peer) = find(&second, cx) else {
                    return false;
                };
                if peers.len() != 3 || recent != [root, first, second] {
                    return false;
                }
                if peer
                    .update(cx, |s, _, _| {
                        s.layout = Layout::restored(0.38, 0.65);
                        s.persist_layout();
                    })
                    .is_err()
                {
                    return false;
                }
                if !self.catalog_pids(w, cx) {
                    return false;
                }
                eprintln!("Catalog checkpoint ready windows=3");
                true
            }
            ("checkpoint", _) => false,
            ("read-checkpoint", 1) => {
                let Some(base) = root.parent().and_then(|p| p.parent()) else {
                    return false;
                };
                let first = base.join("子项目");
                let ready = |p: &Path, layout| {
                    find(p, cx).is_some_and(|h| {
                        h.read(cx).is_ok_and(|s| {
                            s.session.state.layout == layout
                                && s.layout == layout
                                && s.session.start_services.is_none()
                        })
                    })
                };
                if peers.len() != 3
                    || recent != [base.to_path_buf(), first.clone(), root.clone()]
                    || root != base.join("另一路/子项目")
                    || !ready(base, Layout::restored(0.32, 0.55))
                    || !ready(&first, Layout::restored(0.35, 0.60))
                    || self.layout != Layout::restored(0.38, 0.65)
                    || self.session.start_services.is_some()
                {
                    return false;
                }
                eprintln!(
                    "Catalog checkpoint recovered windows=3 layouts=true ordered=true passive=true"
                );
                close_all(self, cx);
                true
            }
            ("order", 1) => {
                if !self_active || recent != [parked, root.clone()] {
                    return false;
                }
                self.switch(Some(first), w, cx);
                true
            }
            ("order", 2) => {
                if peers.len() != 2 || recent.last() != Some(&first) {
                    return false;
                }
                w.activate_window();
                true
            }
            ("order", 3) => {
                if !self_active || recent.last() != Some(&root) {
                    return false;
                }
                self.choose_project([10., 32., 148.], w, cx);
                let index = self.projects.iter().position(|p| p.path == root).unwrap();
                let i = self
                    .projects
                    .iter()
                    .position(|p| p.path == parked && p.window.is_none())
                    .unwrap();
                assert!(titles::project_fixture(w, index, i as isize));
                self.poll_project(w, cx);
                true
            }
            ("order", 4) => {
                if recent != [first.clone(), root] || !parked.is_dir() || self.modal.is_some() {
                    return false;
                }
                let Some(peer) = find(&first, cx) else {
                    return false;
                };
                peer.update(cx, |_, v, _| v.minimize_window()).is_ok()
            }
            ("order", 5) => {
                let Some(peer) = find(&first, cx) else {
                    return false;
                };
                if !peer
                    .update(cx, |_, v, _| titles::fixture_miniaturized(v))
                    .unwrap_or(false)
                {
                    return false;
                }
                self.choose_project([10., 32., 148.], w, cx);
                let index = self.projects.iter().position(|p| p.path == root).unwrap();
                assert!(titles::project_fixture(w, index, -2));
                self.poll_project(w, cx);
                true
            }
            ("order", 6) => {
                let Some(peer) = find(&first, cx) else {
                    return false;
                };
                if recent.last() != Some(&first)
                    || !peer
                        .update(cx, |s, v, _| {
                            v.is_window_active()
                                && s.shells[0].ready()
                                && !titles::fixture_miniaturized(v)
                        })
                        .unwrap_or(false)
                {
                    return false;
                }
                eprintln!("Catalog minimized=true selected=true reused=true parked_forgotten=true");
                self.switch(Some(second), w, cx);
                true
            }
            ("order", 7) => {
                if peers.len() != 3 || recent.last() != Some(&second) {
                    return false;
                }
                let Some(peer) = find(&first, cx) else {
                    return false;
                };
                close(peer, cx)
            }
            ("order", 8) => {
                if peers.len() != 2 || recent.contains(&first) {
                    return false;
                }
                w.activate_window();
                true
            }
            ("order", 9) => {
                if !self_active || recent != [second.clone(), root] {
                    return false;
                }
                self.switch(Some(first), w, cx);
                true
            }
            ("order", 10) => {
                let Some(peer) = find(&first, cx) else {
                    return false;
                };
                if peers.len() != 3
                    || recent != [second, root, first]
                    || !peer
                        .update(cx, |s, v, _| v.is_window_active() && s.shells[0].ready())
                        .unwrap_or(false)
                {
                    return false;
                }
                eprintln!("Catalog ordinary_close=true reopened=true activation=true count=3");
                if interrupt {
                    // The harness waits for the atomic project record on disk and
                    // kills only this dedicated --windows-check child.
                    if !self.catalog_pids(w, cx) {
                        return false;
                    }
                    eprintln!("Catalog crash ready windows=3");
                    return true;
                }
                // Exercise GPUI's application quit observer without calling
                // the workbench's explicit quit action from the front window.
                cx.quit();
                true
            }
            ("order", 11) if interrupt => false,
            ("recover", 1) => {
                let Some(base) = root.parent() else {
                    return false;
                };
                let other = base.join("另一路/子项目");
                if peers.len() != 3
                    || !self_active
                    || root.file_name() != Some(std::ffi::OsStr::new("子项目"))
                    || recent != [other.clone(), base.to_path_buf(), root.clone()]
                {
                    return false;
                }
                let Some(peer) = find(&other, cx) else {
                    return false;
                };
                eprintln!("Catalog recovered=true key=true responder=true order=true");
                close(peer, cx)
            }
            ("recover", 2) => {
                if peers.len() != 2 || recent.len() != 2 {
                    return false;
                }
                let Some(peer) = find(root.parent().unwrap(), cx) else {
                    return false;
                };
                close(peer, cx)
            }
            ("recover", 3) => {
                if peers.len() != 1 || recent != [root] {
                    return false;
                }
                eprintln!("Catalog remaining=true close_last=true");
                self.act(Op::Close, w, cx);
                if self.modal == Some(Modal::Close) {
                    self.act(Op::Confirm, w, cx);
                }
                true
            }
            ("last", 1) => {
                if !self_active
                    || peers.len() != 1
                    || recent != [root.clone()]
                    || root.file_name() != Some(std::ffi::OsStr::new("子项目"))
                {
                    return false;
                }
                eprintln!("Catalog last_closed=true active=true");
                close_all(self, cx);
                true
            }
            _ => false,
        }
    }
}

impl Workbench {
    fn source_pinyin_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let file = self.session.root.join("existing");
        let available = w.is_action_available(&SaveDocument, cx);
        let marked = self.source.composing();
        let draft = "编辑😀e\u{301}";
        let committed = "编辑😀e\u{301}中文";
        match n {
            1 if w.is_window_active() && self.shells[0].ready() => {
                self.visit("existing".into(), None, w, cx);
                true
            }
            2 if self.source.text().as_deref() == Some("keep") => {
                self.source.view.focus_handle(cx).focus(w, cx);
                self.source.replace_block(0, "keep", draft)
            }
            3 if self.editor.dirty && available => true,
            4..=24 => {
                let step = n - 4;
                // Exercise the real local Command-F monitor after paging the
                // candidates and again while composing the next word. The
                // event must not move focus, finish composition, or wait in
                // the queue until after Escape.
                if matches!(step, 7 | 13) {
                    let before = self.source.text();
                    let selection = self.source.selection_utf16();
                    let routed = marked
                        && self.finder.input.fixture_file_find(false)
                        && self.poll_file_find(w, cx);
                    let intact = before.is_some()
                        && self.source.text() == before
                        && selection.is_some()
                        && self.source.selection_utf16() == selection
                        && self.source.composing();
                    let focused = self.source.find_source(SourceFind::EditorFocused);
                    let hidden = self.search_terminal.is_none()
                        && !self.source.find_source(SourceFind::Visible)
                        && !self.finder.input.poll_file_find(true);
                    eprintln!(
                        "Source IME find step={step} routed={routed} intact={intact} focused={focused} hidden={hidden}"
                    );
                    if !(routed && intact && focused && hidden) {
                        close_all(self, cx);
                        return true;
                    }
                }
                if step == 6 {
                    Self::probe_project_actions("marked", w, cx);
                    eprintln!(
                        "Source IME history={}",
                        self.source.fixture_source_history(0, false)
                    );
                }
                let unchanged = std::fs::read_to_string(&file).as_deref().ok() == Some("keep");
                if step == 9 {
                    // Allow a display frame to re-enable Save after Esc.
                    if !marked && !available {
                        return false;
                    }
                    Self::probe_project_actions("cancelled", w, cx);
                    eprintln!(
                        "Source IME find after_cancel={} focused={}",
                        self.search_terminal.is_none()
                            && !self.source.find_source(SourceFind::Visible),
                        self.source.find_source(SourceFind::EditorFocused)
                    );
                    eprintln!(
                        "Source IME cancel_exact={}",
                        !marked && self.source.text().as_deref() == Some(draft)
                    );
                }
                let result = self.source.fixture_source_pinyin(&self.shells[0], step);
                eprintln!(
                    "Source IME step={step} marked={marked} save={available} disk_unchanged={unchanged} result={result}"
                );
                if result < 0 || !unchanged {
                    close_all(self, cx);
                } else if step == 6 {
                    w.defer(cx, |w, cx| {
                        w.dispatch_keystroke(gpui::Keystroke::parse("cmd-s").unwrap(), cx);
                    });
                }
                true
            }
            25 if !marked && available && self.source.text().as_deref() == Some(committed) => {
                w.defer(cx, |w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("cmd-s").unwrap(), cx);
                });
                true
            }
            26 if !self.unsaved()
                && !available
                && std::fs::read_to_string(&file).as_deref().ok() == Some(committed) =>
            {
                eprintln!("Source IME saved=true exact=true");
                close_all(self, cx);
                true
            }
            _ => false,
        }
    }
    fn window_find_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let child = self.session.root.join("子项目");
        let active = w.is_window_active() && cx.active_window() == Some(w.window_handle());
        let visible = |s: &Self| {
            s.find_bar.native
                && s.search_terminal == Some(false)
                && s.source.find_source(SourceFind::Visible)
        };
        let untouched =
            |s: &Self| s.search_terminal.is_none() && !s.source.find_source(SourceFind::Visible);
        let ready = |s: &Self, expected: &str| {
            s.browser.document.is_some() && s.source.text().as_deref() == Some(expected)
        };
        // A completed save does not mean the source view is the current
        // AppKit responder. Don't advance past an action that wasn't sent.
        // Query the menu first so an unavailable command cannot be invoked
        // twice while we wait for the expected undo/redo state.
        let history = |label: &str, invoke, keyboard, expected| {
            if !active
                || !self.source.view.focus_handle(cx).is_focused(w)
                || self.source.fixture_source_history(0, false) != expected
            {
                return false;
            }
            let mask = if invoke == 0 {
                expected
            } else {
                self.source.fixture_source_history(invoke, keyboard)
            };
            if mask < 0 {
                return false;
            }
            eprintln!("Source history {label}={mask}");
            true
        };
        let peer = find(&child, cx);
        let web = |s: &Self| s.web.as_ref().unwrap().fixture_preview_stats(false);
        // BASIC's preview buttons leave the terminal query and responder intact.
        let terminal_field = |s: &Self| {
            s.search_terminal == Some(true)
                && s.search_origin == Some(s.shells[0].view.focus_handle(cx))
                && s.search.search_focused()
                && s.search.search_counts() == [-1, 2]
                && s.split_finds.is_empty()
        };
        let key = |name: &'static str, w: &mut Window, cx: &mut Context<Self>| {
            w.defer(cx, move |w, cx| {
                w.dispatch_keystroke(gpui::Keystroke::parse(name).unwrap(), cx);
            });
            true
        };
        let ok = match n {
            1 if active && self.shells[0].ready() => {
                self.visit("existing".into(), None, w, cx);
                true
            }
            2 if active && ready(self, "keep") => {
                self.source.view.focus_handle(cx).focus(w, cx);
                self.switch(Some(child), w, cx);
                true
            }
            3..=6 => peer.is_some_and(|p| {
                p.update(cx, |s, v, cx| {
                    if !v.is_window_active() || !untouched(self) {
                        return false;
                    }
                    match n {
                        3 if s.shells[0].ready() => {
                            s.visit("existing".into(), None, v, cx);
                            true
                        }
                        4 if ready(s, "move") => {
                            s.source.view.focus_handle(cx).focus(v, cx);
                            true
                        }
                        5 if untouched(s) => s.finder.input.fixture_file_find(false),
                        6 if visible(s) => {
                            s.act(Op::Escape, v, cx);
                            s.shells[0].view.focus_handle(cx).focus(v, cx);
                            true
                        }
                        _ => false,
                    }
                })
                .unwrap_or(false)
            }),
            7 if untouched(self) => peer.is_some_and(|p| {
                p.update(cx, |s, v, cx| {
                    if !v.is_window_active()
                        || !untouched(s)
                        || !s.finder.input.fixture_file_find(true)
                    {
                        return false;
                    }
                    v.defer(cx, |v, cx| {
                        v.dispatch_keystroke(gpui::Keystroke::parse("cmd-f").unwrap(), cx);
                    });
                    true
                })
                .unwrap_or(false)
            }),
            8 if untouched(self)
                && peer.is_some_and(|p| {
                    p.read(cx).is_ok_and(|s| {
                        s.search_terminal == Some(true)
                            && s.search.search_focused()
                            && s.search_origin == Some(s.shells[0].view.focus_handle(cx))
                    })
                }) =>
            {
                w.activate_window();
                true
            }
            9 if active && untouched(self) => {
                self.source.view.focus_handle(cx).focus(w, cx);
                true
            }
            10 if active && untouched(self) => self.finder.input.fixture_file_find(false),
            11 if active
                && visible(self)
                && ready(self, "keep")
                && peer.is_some_and(|p| {
                    p.read(cx).is_ok_and(|s| {
                        s.search_terminal == Some(true)
                            && !s.source.find_source(SourceFind::Visible)
                            && ready(s, "move")
                    })
                }) =>
            {
                eprintln!("Window find source=true isolated=true terminal=true returned=true");
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            12 if active && self.shells[0].fixture_key_target_ready() => {
                self.shells[0].probe(c"双查找😀", c"", true)
            }
            13 if active && self.shells[0].probe(c"双查找😀", c"", false) => {
                key("cmd-f", w, cx)
            }
            14 if self.search_terminal == Some(true) && self.search.search_focused() => {
                self.search.find_terminal_needle("双查找");
                true
            }
            15 if self.search.search_counts() == [-1, 2] => {
                let retained = self.source.find_source(SourceFind::Visible);
                eprintln!(
                    "Window find concurrent={retained} terminal_hits={}",
                    self.search.search_counts()[1]
                );
                key("cmd-g", w, cx)
            }
            16 if self.search.search_counts() == [0, 2] => {
                self.source.view.focus_handle(cx).focus(w, cx);
                true
            }
            17 if visible(self) && self.source.view.focus_handle(cx).is_focused(w) => {
                key("cmd-g", w, cx)
            }
            18 if visible(self)
                && self.split_finds.len() == 1
                && self.split_finds[0].field.search_counts() == [0, 2] =>
            {
                eprintln!("Window find source_next=true terminal_unchanged=true");
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            19 if self.shells[0].fixture_key_target_ready()
                && self.search.search_counts() == [0, 2] =>
            {
                key("cmd-shift-g", w, cx)
            }
            20 if self.search.search_counts() == [1, 2]
                && self.source.find_source(SourceFind::Visible) =>
            {
                self.act(Op::Escape, w, cx);
                true
            }
            21 if self.search_terminal.is_none()
                && self.source.find_source(SourceFind::Visible) =>
            {
                self.source.view.focus_handle(cx).focus(w, cx);
                true
            }
            22 if visible(self) => self.source.fixture_source_mark(true),
            23 if self.source.composing() && visible(self) => {
                self.finder.input.fixture_file_find(false)
            }
            24 if self.source.composing() && visible(self) => {
                if !self.source.fixture_source_mark(false) {
                    return false;
                }
                eprintln!("Window find composition=true visible=true focus=true");
                self.act(Op::Escape, w, cx);
                true
            }
            25 if untouched(self)
                && self.split_finds.is_empty()
                && self.parked_document.is_none()
                && ready(self, "keep") =>
            {
                eprintln!("Window find terminal_previous=true close_independent=true");
                self.visit("双查找.md".into(), None, w, cx);
                true
            }
            26 if self.preview && web(self)[3] == 1 => {
                self.doc().view.focus_handle(cx).focus(w, cx);
                true
            }
            27 if untouched(self) && self.preview => self.finder.input.fixture_file_find(false),
            28 if self.search_terminal == Some(false) && self.search.search_focused() => {
                self.search.check_find(true);
                true
            }
            29 if self.search.check_find(false) && web(self)[1] == 1 => {
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            30 if self.shells[0].fixture_key_target_ready() && self.shows_document_find() => {
                self.open_search_with(true, "双查找", w, cx);
                true
            }
            31 if terminal_field(self)
                && self.parked_document.as_ref().is_some_and(|f| {
                    f.field.fixture_attached() && f.field.preview_query().as_deref() == Some("终端")
                }) =>
            {
                fixture::control("previous-match", w, cx);
                true
            }
            32 if terminal_field(self)
                && web(self)[1..] == [2, 1, 1]
                && self.shows_document_find() =>
            {
                eprintln!("Window preview previous retained terminal field=true");
                true
            }
            33 if terminal_field(self) && self.shows_document_find() => {
                fixture::control("done", w, cx);
                true
            }
            34 if !self.shows_document_find()
                && self.browser.preview_query == "终端"
                && terminal_field(self) =>
            {
                eprintln!("Window preview done retained terminal field=true");
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            35 if self.search_terminal == Some(true) && self.search.search_counts() == [-1, 2] => {
                self.act(Op::Preview(false), w, cx);
                true
            }
            36 if !self.preview
                && self.split_finds.len() == 1
                && self.split_finds[0].field.fixture_attached() =>
            {
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            37 if self.search_terminal == Some(true) && self.search.search_counts() == [-1, 2] => {
                self.visit("existing".into(), None, w, cx);
                true
            }
            38 if ready(self, "keep")
                && peer.is_some_and(|p| {
                    p.read(cx).is_ok_and(|s| {
                        ready(s, "move")
                            && s.search_terminal == Some(true)
                            && !s.source.find_source(SourceFind::Visible)
                    })
                }) =>
            {
                let live = self.search.search_counts() == [-1, 2]
                    || self
                        .split_finds
                        .iter()
                        .any(|f| f.field.search_counts() == [-1, 2]);
                if !live {
                    return false;
                }
                eprintln!(
                    "Window find preview_previous=true preview_done=true source_toggle=true file_change=true peer_unchanged=true"
                );
                self.focus_existing_terminal(1, w, cx);
                true
            }
            39 if self.active == 1
                && self.shells[1].fixture_key_target_ready()
                && self.search_terminal.is_none()
                && self.split_finds.len() == 1
                && !self.split_finds[0].field.fixture_attached() =>
            {
                key("cmd-g", w, cx)
            }
            40 if self.active == 1
                && self.shells[1].fixture_key_target_ready()
                && self.search_terminal.is_none()
                && self.split_finds.len() == 1 =>
            {
                self.open_search_with(true, "此终端没有这个词", w, cx);
                true
            }
            41 if self.search.search_counts()[1] == 0 && self.search.search_focused() => {
                self.focus_existing_terminal(0, w, cx);
                true
            }
            42 if self.search_origin == Some(self.shells[0].view.focus_handle(cx))
                && self.search.fixture_attached()
                && self.search.search_counts() == [-1, 2]
                && self.split_finds.len() == 1
                && self.split_finds[0].field.search_counts()[1] == 0
                && !self.split_finds[0].field.fixture_attached() =>
            {
                self.focus_existing_terminal(1, w, cx);
                true
            }
            43 if self.search_origin == Some(self.shells[1].view.focus_handle(cx))
                && self.search.fixture_attached()
                && self.search.search_counts()[1] == 0
                && self.split_finds.len() == 1
                && self.split_finds[0].field.search_counts() == [-1, 2] =>
            {
                self.act(Op::Escape, w, cx);
                self.focus_existing_terminal(0, w, cx);
                true
            }
            44 if self.search.search_counts() == [-1, 2]
                && self.split_finds.is_empty()
                && self.search.fixture_attached() =>
            {
                eprintln!(
                    "Window find tab_parked=true no_implicit_search=true restored=true closed_other=true"
                );
                self.source.view.focus_handle(cx).focus(w, cx);
                true
            }
            45 if ready(self, "keep") && self.source.view.focus_handle(cx).is_focused(w) => {
                if w.is_action_available(&SaveDocument, cx) {
                    eprintln!("Window save clean_enabled=true");
                    return false;
                }
                history("clean", 0, false, 0) && self.source.edit_probe()
            }
            46 if self.editor.dirty && w.is_action_available(&SaveDocument, cx) => {
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            47 if self.shells[0].view.focus_handle(cx).is_focused(w)
                && !w.is_action_available(&SaveDocument, cx) =>
            {
                self.source.view.focus_handle(cx).focus(w, cx);
                true
            }
            48 if w.is_action_available(&SaveDocument, cx) && self.editor.dirty => {
                key("cmd-s", w, cx)
            }
            49 if !self.editor.saving
                && !self.editor.dirty
                && !w.is_action_available(&SaveDocument, cx)
                && std::fs::read_to_string(self.session.root.join("existing"))
                    .as_deref()
                    .ok()
                    == Some("修改😀")
                && std::fs::read_to_string(child.join("existing"))
                    .as_deref()
                    .ok()
                    == Some("move") =>
            {
                eprintln!(
                    "Window save clean=false dirty=true shell=false saved=true peer_unchanged=true"
                );
                // Dispatch before poll_editor can observe the new revision.
                self.source.replace_block(0, "修改😀", "立即保存😀") && key("cmd-s", w, cx)
            }
            50 if !self.editor.saving
                && !self.unsaved()
                && !w.is_action_available(&SaveDocument, cx)
                && std::fs::read_to_string(self.session.root.join("existing"))
                    .as_deref()
                    .ok()
                    == Some("立即保存😀")
                && std::fs::read_to_string(child.join("existing"))
                    .as_deref()
                    .ok()
                    == Some("move") =>
            {
                // Exercise an actual NSTextView edit. The private pasteboard
                // import below bypasses AppKit's normal paste command.
                if !history("edited", 1, false, 1) {
                    return false;
                }
                eprintln!("Window save immediate=true clean_after=true");
                true
            }
            51 if ready(self, "修改😀") && self.editor.dirty => history("undone", 2, false, 3),
            52 if ready(self, "立即保存😀") && !self.unsaved() && !self.editor.dirty => {
                history("redone", 1, true, 1)
            }
            53 if ready(self, "修改😀") && self.editor.dirty => history("key_undo", 2, true, 3),
            54 if ready(self, "立即保存😀") && !self.unsaved() && !self.editor.dirty => {
                history("key_redo", 0, false, 1) && self.source.fixture_source_import()
            }
            55 if self.editor.dirty
                && ready(self, "粘贴👩‍💻e\u{301}")
                && w.is_action_available(&SaveDocument, cx) =>
            {
                key("cmd-s", w, cx)
            }
            56 if !self.editor.saving
                && !self.unsaved()
                && !w.is_action_available(&SaveDocument, cx)
                // The disk write can finish before the next GPUI frame
                // replaces the disabled actions from the saving state.
                && w.is_action_available(&menu::SearchProject, cx)
                && std::fs::read_to_string(self.session.root.join("existing"))
                    .as_deref()
                    .ok()
                    == Some("粘贴👩‍💻e\u{301}")
                && std::fs::read_to_string(child.join("existing"))
                    .as_deref()
                    .ok()
                    == Some("move") =>
            {
                eprintln!("Window save private_import=true unicode=true untouched_peer=true");
                Self::probe_project_actions("ready", w, cx);
                w.defer(cx, |w, cx| {
                    w.dispatch_action(Box::new(menu::SearchProject), cx)
                });
                true
            }
            57 if self.modal == Some(Modal::Finder) => {
                Self::probe_project_actions("finder", w, cx);
                self.act(Op::Escape, w, cx);
                true
            }
            58 if self.modal.is_none()
                && active
                && w.is_action_available(&menu::SearchProject, cx) =>
            {
                Self::probe_project_actions("restored", w, cx);
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            59 if self.shells[0].fixture_key_target_ready()
                && self.search.search_counts() == [-1, 2]
                && self.search.fixture_attached() =>
            {
                w.defer(cx, |w, cx| {
                    w.dispatch_action(Box::new(menu::SearchProject), cx)
                });
                true
            }
            60 if self.modal == Some(Modal::Finder) => {
                eprintln!("Window retained finder={:?}", self.search.search_counts());
                self.act(Op::Escape, w, cx);
                true
            }
            61 if self.modal.is_none() && active && self.shells[0].fixture_key_target_ready() => {
                self.toggle_git(w, cx);
                true
            }
            62 if self.git.visible && self.git_list_focus.is_focused(w) => {
                eprintln!(
                    "Window retained git={:?}",
                    self.parked_counts(&self.shells[0], true, cx)
                        .unwrap_or_default()
                );
                self.switch_page(git::Page::Changes, w, cx);
                true
            }
            63 if self.git.page == git::Page::Changes && self.git_list_focus.is_focused(w) => {
                eprintln!(
                    "Window retained changes={:?}",
                    self.parked_counts(&self.shells[0], true, cx)
                        .unwrap_or_default()
                );
                self.toggle_git(w, cx);
                true
            }
            64 if !self.git.visible && self.source.view.focus_handle(cx).is_focused(w) => {
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            65 if self.shells[0].fixture_key_target_ready() => {
                eprintln!("Window retained restored={:?}", self.search.search_counts());
                key("cmd-g", w, cx)
            }
            66 if self.search_origin == Some(self.shells[0].view.focus_handle(cx))
                && self.search.fixture_attached()
                && self.search.search_counts() == [0, 2] =>
            {
                eprintln!("Window retained next=true");
                close_all(self, cx);
                true
            }
            _ => false,
        };
        if ok {
            eprintln!("Window find step={n}");
        }
        ok
    }
}
