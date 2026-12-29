//! Exercise GPUI menu dispatch and the local AppKit event router without sending system keys.
use super::*;

impl Workbench {
    pub(crate) fn menu_find_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pane = &self.shells[0];
        let retained = || self.probe_owns_find(pane, c"查找归属", cx);
        let field =
            || self.search.view.focus_handle(cx).is_focused(w) && self.search.fixture_attached();
        let find = |w: &mut Window, cx: &mut Context<Self>| {
            w.defer(cx, |w, cx| w.dispatch_action(Box::new(Find), cx));
        };
        match n {
            1 => {
                for name in ["归属.txt", "归属.md", "另一页.html", "双查找.md"] {
                    std::fs::write(self.session.root.join(name), "中文查找终端\n").unwrap();
                }
                self.visit("归属.txt".into(), None, w, cx);
            }
            2 if self.file_find_available()
                && self.source.text().as_deref() == Some("中文查找终端\n") =>
            {
                pane.view.focus_handle(cx).focus(w, cx);
            }
            3 if pane.ready() => return pane.probe(c"查找归属Ab", c"", true),
            4 if pane.probe(c"查找归属Ab", c"", false) => find(w, cx),
            5 if self.search_terminal == Some(true) && field() => {
                self.search.find_terminal_needle("查找归属")
            }
            6 if self.search.search_counts() == [-1, 2] && field() => {
                eprintln!(
                    "Menu find terminal_label={}",
                    self.search.fixture_input_label(tr("搜索"), false)
                );
                w.defer(cx, |w, cx| w.dispatch_action(Box::new(NextMatch), cx));
            }
            7 if self.search.search_counts() == [0, 2] && field() => {
                eprintln!("Menu find terminal={} next=true", retained());
                find(w, cx);
            }
            8 => {
                eprintln!(
                    "Menu find source={} visible={} terminal={}",
                    self.search_terminal == Some(false)
                        && self.search_origin == Some(self.source.view.focus_handle(cx)),
                    self.source.find_source(SourceFind::Visible),
                    retained()
                );
                self.visit("归属.md".into(), None, w, cx);
            }
            9 if self.preview
                && self
                    .web
                    .as_ref()
                    .is_some_and(|p| p.fixture_preview_stats(false)[3] == 1) =>
            {
                pane.view.focus_handle(cx).focus(w, cx);
            }
            10 if pane.ready() => find(w, cx),
            11 if self.search_terminal == Some(true) && field() => {
                eprintln!("Menu find resumed={}", retained());
                find(w, cx);
            }
            12 => {
                eprintln!(
                    "Menu find preview={} terminal={}",
                    self.search_terminal == Some(false)
                        && self.search_origin == Some(self.doc().view.focus_handle(cx)),
                    retained()
                );
                pane.view.focus_handle(cx).focus(w, cx);
            }
            13 if pane.ready() && retained() => {
                eprintln!(
                    "Menu find returned={} counts={:?}",
                    self.search_origin == Some(pane.view.focus_handle(cx)),
                    self.search.search_counts()
                );
                eprintln!(
                    "Menu find body_exempt={}",
                    self.finder.input.fixture_file_find(true)
                );
                find(w, cx);
            }
            14 if self.search_terminal == Some(true) && field() => {
                w.defer(cx, |w, cx| w.dispatch_action(Box::new(PreviousMatch), cx));
            }
            15 if self.search.search_counts() == [1, 2] && field() => {
                eprintln!(
                    "Menu find previous={} repeat_route={}",
                    retained(),
                    self.finder.input.fixture_find_route()
                );
            }
            16 if self.search_terminal == Some(false) && field() => {
                eprintln!(
                    "Menu find preview_label={}",
                    self.search.fixture_input_label(tr("在文档中查找"), false)
                );
                eprintln!(
                    "Menu find preview_again={} retained={}",
                    self.search_origin == Some(self.doc().view.focus_handle(cx)),
                    self.parked_counts(pane, true, cx) == Some([1, 2])
                );
                w.defer(cx, |w, cx| w.dispatch_action(Box::new(menu::HideFind), cx));
            }
            17 if !self.shows_document_find() => {
                pane.view.focus_handle(cx).focus(w, cx);
            }
            18 if pane.ready() && retained() => {
                eprintln!(
                    "Menu find hide_independent={}",
                    self.search.search_counts() == [1, 2]
                        && self.search_origin == Some(pane.view.focus_handle(cx))
                );
                // A short replacement is still waiting for the 300 ms timer.
                // Cmd-G must navigate the existing results, not flush the edit.
                self.search.find_terminal_needle("归属");
                self.act(Op::Match(false), w, cx);
                eprintln!(
                    "Menu find short_pending={} counts={:?}",
                    !self.search.fixture_needle(c"归属"),
                    self.search.search_counts()
                );
            }
            19 if !self.search.fixture_needle(c"归属") && self.search.search_counts() == [0, 2] =>
            {
                eprintln!("Menu find navigated_before_delay=true");
            }
            20 if self.search.fixture_needle(c"归属") && self.search.search_counts() == [-1, 2] =>
            {
                self.act(Op::Match(true), w, cx);
            }
            21 if self.search.search_counts() == [1, 2] => {
                eprintln!("Menu find short_applied=true previous=true");
                self.search.find_terminal_needle("归属Ab");
            }
            22 if self.search.fixture_needle(c"归属Ab")
                && self.search.search_counts() == [-1, 2] =>
            {
                self.act(Op::Match(false), w, cx);
            }
            23 if self.search.search_counts() == [0, 2] => {
                self.search.find_terminal_needle("归属aB");
            }
            24 if self.search.fixture_needle(c"归属aB") => {
                eprintln!("Menu find case_change={:?}", self.search.search_counts());
                self.act(Op::Match(false), w, cx);
            }
            25 if self.search.search_counts()[0] == 1 => {
                eprintln!("Menu find case_next={:?}", self.search.search_counts());
                self.act(Op::FindDocument, w, cx);
            }
            26 if self.search_terminal == Some(false) && field() => {
                self.search.check_find(true);
            }
            27 if self.search.check_find(false) => {
                self.act(Op::Preview(true), w, cx);
                eprintln!("Menu find selected_preview={}", self.shows_document_find());
                self.act(Op::Preview(false), w, cx);
            }
            28 if !self.preview && !self.shows_document_find() => {
                self.act(Op::FindDocument, w, cx);
            }
            29 if self.source.find_source(SourceFind::Visible) => {
                self.act(Op::Preview(false), w, cx);
                eprintln!(
                    "Menu find selected_source={}",
                    self.source.find_source(SourceFind::Visible)
                );
                self.act(Op::Preview(true), w, cx);
                eprintln!(
                    "Menu find restored_preview={} query={:?}",
                    self.shows_document_find(),
                    self.search.preview_query()
                );
            }
            30 if self.preview && self.search.check_find(false) && field() => {
                eprintln!(
                    "Menu find restored_match=true term={:?}",
                    self.parked_counts(pane, true, cx)
                );
                pane.view.focus_handle(cx).focus(w, cx);
            }
            31 if self.parked_document.is_some() && self.search.search_counts() == [1, 2] => {
                self.act(Op::Preview(false), w, cx);
            }
            32 if !self.preview && !self.shows_document_find() => {
                self.act(Op::Preview(true), w, cx);
            }
            33 if self.search.check_find(false) && field() => {
                eprintln!(
                    "Menu find parked_restored=true term={:?}",
                    self.parked_counts(pane, true, cx)
                );
                self.act(Op::Escape, w, cx);
                self.act(Op::Preview(false), w, cx);
                self.act(Op::Preview(true), w, cx);
            }
            34 if self.preview && !self.shows_document_find() => {
                eprintln!(
                    "Menu find done_hidden=true query_retained={}",
                    self.browser.preview_query == "终端"
                );
                self.act(Op::FindDocument, w, cx);
            }
            35 if self.search.check_find(false) && field() => {
                self.act(Op::Preview(false), w, cx);
                self.visit("另一页.html".into(), None, w, cx);
            }
            36 if self.preview
                && !self.browser.rendering_pending
                && self
                    .web
                    .as_ref()
                    .is_some_and(|p| p.fixture_preview_stats(false)[3] == 1) =>
            {
                eprintln!(
                    "Menu find new_file_hidden={} empty={}",
                    !self.shows_document_find(),
                    self.browser.preview_query.is_empty()
                );
                self.act(Op::FindDocument, w, cx);
            }
            37 if self.search_terminal == Some(false) && field() => {
                eprintln!(
                    "Menu find new_field_empty={} term={:?}",
                    self.search.preview_query().as_deref() == Some(""),
                    self.parked_counts(pane, true, cx)
                );
                self.search.check_find(true);
            }
            38 if self.search.check_find(false) => {
                self.open_hit(
                    workbench_services::search::Hit::diagnostic(
                        workbench_services::tasks::Location {
                            path: "另一页.html".into(),
                            line: 1,
                            column: 3,
                            range: 0..0,
                        },
                    ),
                    w,
                    cx,
                );
            }
            39 if !self.preview && self.source.view.focus_handle(cx).is_focused(w) => {
                eprintln!(
                    "Menu find location_hidden={} caret={:?}",
                    !self.shows_document_find(),
                    self.source.selection_utf16()
                );
                self.navigate(workbench_core::navigation::Direction::Back, w, cx);
                eprintln!("Menu find back_preview={}", self.preview);
            }
            40 if self.preview && self.search.check_find(false) && field() => {
                self.navigate(workbench_core::navigation::Direction::Forward, w, cx);
            }
            41 if !self.preview && self.source.view.focus_handle(cx).is_focused(w) => {
                eprintln!(
                    "Menu find forward_hidden={} query_retained={} caret={:?}",
                    !self.shows_document_find(),
                    self.browser.preview_query == "终端",
                    self.source.selection_utf16()
                );
                self.navigate(workbench_core::navigation::Direction::Back, w, cx);
            }
            42 if self.search.check_find(false) && field() => {
                self.file_action(
                    "另一页.html".into(),
                    false,
                    file_menu::Action::Rename,
                    w,
                    cx,
                );
                self.test_file_answer(Some("改名.txt"), None);
            }
            43 if self.modal.is_none()
                && self.session.root.join("改名.txt").is_file()
                && !self.session.root.join("另一页.html").exists()
                && self.source.fixture_attached() =>
            {
                eprintln!(
                    "Menu find rename_source={} hidden={} empty={} text={} term={:?}",
                    !self.preview && self.source.fixture_attached(),
                    !self.shows_document_find(),
                    self.browser.preview_query.is_empty(),
                    self.source.text().as_deref() == Some("中文查找终端\n"),
                    self.parked_counts(pane, true, cx)
                );
                self.file_action("改名.txt".into(), false, file_menu::Action::Rename, w, cx);
                self.test_file_answer(Some("恢复.html"), None);
            }
            44 if self.preview
                && self.modal.is_none()
                && self.session.root.join("恢复.html").is_file()
                && !self.session.root.join("改名.txt").exists()
                && !self.browser.rendering_pending
                && self.web.as_ref().is_some_and(|p| {
                    p.fixture_preview_stats(false)[3] == 1 && p.fixture_attached()
                }) =>
            {
                eprintln!(
                    "Menu find renamed_preview={} hidden={} empty={}",
                    self.browser.preview_error.is_none(),
                    !self.shows_document_find(),
                    self.browser.preview_query.is_empty()
                );
                self.act(Op::FindDocument, w, cx);
            }
            45 if self.search_terminal == Some(false) && field() => {
                self.search.check_find(true);
            }
            46 if self.search.check_find(false) => {
                eprintln!(
                    "Menu find renamed_match=true term={:?}",
                    self.parked_counts(pane, true, cx)
                );
                self.open_hit(
                    workbench_services::search::Hit::diagnostic(
                        workbench_services::tasks::Location {
                            path: "恢复.html".into(),
                            line: 1,
                            column: 1,
                            range: 0..0,
                        },
                    ),
                    w,
                    cx,
                );
            }
            47 if !self.preview && self.source.selection_utf16() == Some((0, 0)) => {
                self.navigate(workbench_core::navigation::Direction::Back, w, cx);
            }
            48 if self.preview && field() && self.search.check_find(false) => {
                eprintln!("Menu find zero_back=true");
                self.navigate(workbench_core::navigation::Direction::Forward, w, cx);
            }
            49 if !self.preview && self.source.selection_utf16() == Some((0, 0)) => {
                self.visit("归属.txt".into(), None, w, cx);
            }
            50 if self
                .browser
                .document
                .as_ref()
                .is_some_and(|d| d.path == std::path::Path::new("归属.txt")) =>
            {
                self.navigate(workbench_core::navigation::Direction::Back, w, cx);
            }
            51 if self
                .browser
                .document
                .as_ref()
                .is_some_and(|d| d.path == std::path::Path::new("恢复.html"))
                && self.source.fixture_attached() =>
            {
                eprintln!(
                    "Menu find zero_source={} isolated={} term={:?}",
                    !self.preview && self.source.selection_utf16() == Some((0, 0)),
                    !self.shows_document_find() && self.browser.preview_query.is_empty(),
                    self.parked_counts(pane, true, cx)
                );
                self.file_action("恢复.html".into(), false, file_menu::Action::Rename, w, cx);
                self.test_file_answer(Some("源码.html"), None);
            }
            52 if self.modal.is_none()
                && self.session.root.join("源码.html").is_file()
                && !self.session.root.join("恢复.html").exists()
                && self.source.fixture_attached() =>
            {
                eprintln!(
                    "Menu find rename_kept_source={} clean={} term={:?}",
                    !self.preview && self.source.selection_utf16() == Some((0, 0)),
                    !self.unsaved(),
                    self.parked_counts(pane, true, cx)
                );
                self.act(Op::FindDocument, w, cx);
            }
            53 if self.source.find_source(SourceFind::Visible)
                && !self.source.find_source(SourceFind::EditorFocused)
                && self.parked_counts(pane, true, cx) == Some([1, 2])
                && w.is_action_available(&menu::HideFind, cx) =>
            {
                w.defer(cx, |w, cx| w.dispatch_action(Box::new(menu::HideFind), cx));
            }
            54 if pane.ready()
                && self.source.find_source(SourceFind::Visible)
                && self.search_terminal.is_none()
                && self.split_finds.is_empty() =>
            {
                eprintln!("Menu find hid_terminal_first=true source_kept=true");
                self.source.view.focus_handle(cx).focus(w, cx);
            }
            55 if self.source.find_source(SourceFind::EditorFocused)
                && self.source.find_source(SourceFind::Visible)
                && w.is_action_available(&menu::HideFind, cx) =>
            {
                w.defer(cx, |w, cx| w.dispatch_action(Box::new(menu::HideFind), cx));
            }
            56 if self.source.find_source(SourceFind::EditorFocused)
                && !self.source.find_source(SourceFind::Visible)
                && w.is_action_available(&menu::HideFind, cx) =>
            {
                eprintln!("Menu find hid_source_second=true editor_enabled=true");
                self.act(Op::FindDocument, w, cx);
            }
            57 if self.source.find_source(SourceFind::Visible)
                && !self.source.find_source(SourceFind::EditorFocused)
                && !w.is_action_available(&menu::HideFind, cx) =>
            {
                eprintln!("Menu find field_without_terminal_disabled=true");
                // 归属.md has a saved source position from the navigation cases.
                self.visit("双查找.md".into(), None, w, cx);
            }
            58 if self.preview && self.doc().fixture_preview_stats(false)[3] == 1 => {
                self.act(Op::FindDocument, w, cx);
            }
            59 if field() && self.search.search_focused() => {
                self.search.check_find(true);
            }
            60 if self.search.check_find(false) => {
                self.open_search(true, w, cx);
            }
            61 if self.parked_document.is_some() && field() && self.search.search_focused() => {
                self.search.find_terminal_needle("查找归属");
            }
            62 if self.search.search_counts() == [-1, 2] => {
                find(w, cx);
            }
            63 if self.shows_document_find()
                && self.search_terminal == Some(false)
                && self.search.search_focused()
                && self.search.check_find(false) =>
            {
                self.act(Op::Escape, w, cx);
            }
            64 if !self.shows_document_find() && self.browser.preview_query == "终端" => {
                self.doc().view.focus_handle(cx).focus(w, cx);
            }
            65 if self.doc().view.focus_handle(cx).is_focused(w) => {
                self.act(Op::FindDocument, w, cx);
            }
            66 if self.shows_document_find()
                && self.search.check_find(false)
                && !self.search.search_focused()
                && self.doc().view.focus_handle(cx).is_focused(w) =>
            {
                eprintln!(
                    "Menu find web_reopen=true term={:?}",
                    self.parked_counts(pane, true, cx)
                );
                self.act(Op::FindDocument, w, cx);
            }
            67 if field() && self.search.search_focused() => {
                self.doc().view.focus_handle(cx).focus(w, cx);
            }
            68 if self.doc().view.focus_handle(cx).is_focused(w)
                && !self.search.search_focused() =>
            {
                let count = self.doc().fixture_preview_stats(false)[1];
                self.document_control(Op::Match(true), w, cx);
                let [_, after, backwards, _] = self.doc().fixture_preview_stats(false);
                assert_eq!((after, backwards), (count + 1, 1));
            }
            69 if self.doc().view.focus_handle(cx).is_focused(w)
                && self.search.check_find(false) =>
            {
                let count = self.doc().fixture_preview_stats(false)[1];
                self.document_control(Op::Match(false), w, cx);
                let [_, after, backwards, _] = self.doc().fixture_preview_stats(false);
                assert_eq!((after, backwards), (count + 1, 0));
            }
            70 if self.doc().view.focus_handle(cx).is_focused(w)
                && self.search.check_find(false)
                && w.is_action_available(&menu::HideFind, cx) =>
            {
                w.defer(cx, |w, cx| w.dispatch_action(Box::new(menu::HideFind), cx));
            }
            71 if self.doc().view.focus_handle(cx).is_focused(w)
                && !self.shows_document_find()
                && w.is_action_available(&menu::HideFind, cx)
                && self.parked_counts(pane, true, cx) == Some([-1, 2]) =>
            {
                eprintln!(
                    "Menu find web_buttons=true term={:?}",
                    self.parked_counts(pane, true, cx)
                );
                self.close_authorized(w, cx);
            }
            _ => return false,
        }
        true
    }
}
