//! Isolated window regression. Bounds are recorded from real GPUI layout.
use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::CStr,
    fs,
    path::Path,
};

const DIR: &str = "文档 A";
const FILE: &str = "文档 A/项目搜索2.ts";
const BODY: &str = "// 顶部\n中文 😀 Match42\ne\u{301} 👩‍💻 Match43\n底部 match44\n";
const QUERY: &str = "Match4";
const REGEX: &str = "Match4[23]";
const RECENT: &str = "最近.md";

#[derive(Clone, Default)]
pub(super) struct Frames {
    generation: u64,
    requested: Rc<Cell<(u32, u64)>>,
    presented: Rc<Cell<(u32, u64)>>,
    pub(super) controls: Rc<RefCell<HashMap<&'static str, Point<Pixels>>>>,
}
impl Frames {
    pub(super) fn changed(&mut self) {
        self.generation += 1;
    }
    // Rendering a GPUI entity and committing a drawable to the compositor are
    // separate operations. Wait for two real platform frames for each state.
    fn presented(&self, step: u32, w: &mut Window, cx: &mut App) -> bool {
        // A keystroke may be queued before the model sees it. Count frames
        // from the latest result / preview update, even at the same step.
        let expected = (step, self.generation);
        if self.requested.replace(expected) != expected {
            let done = self.presented.clone();
            w.defer(cx, move |w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(400.), px(17.)),
                        ..Default::default()
                    }),
                    cx,
                );
                w.refresh();
                w.on_next_frame(move |w, _| {
                    w.refresh();
                    w.on_next_frame(move |_, _| done.set(expected));
                    if !w.is_window_active() {
                        titles::refresh_fixture_window(w);
                    }
                });
                if !w.is_window_active() {
                    titles::refresh_fixture_window(w);
                }
            });
        }
        self.presented.get() == expected
    }
}
use crate::fixture::click;
impl Workbench {
    pub(crate) fn search_test_failure(&self, next: u32) {
        let f = &self.finder;
        eprintln!(
            "Search timeout step={next} text={} pattern={:?} folder={:?} case={} regex={} sheet={} loading={} preview={} hits={} selected={} attached={} error={:?}",
            f.query.text,
            f.query.pattern,
            f.query.folder,
            f.query.case,
            f.query.regex,
            f.sheet.is_some(),
            f.pending,
            f.preview_pending,
            f.results.hits.len(),
            f.selected,
            f.input.fixture_attached(),
            (&f.error, &f.scope_error)
        );
    }
    fn search_child(
        &self,
        cx: &mut App,
        action: impl FnOnce(&mut SearchSheet, &mut Window, &mut Context<SearchSheet>),
    ) {
        self.finder.sheet.unwrap().update(cx, action).unwrap();
    }
    fn search_picture(&self, label: &CStr, cx: &mut App) {
        self.search_child(cx, |v, child, cx| {
            assert!(titles::config_sheet(child, v.parent, SheetAction::Attached));
            assert!(v.input.fixture_attached());
            let size = child.viewport_size();
            eprintln!(
                "Search frame {:?} {size:?} rows={}",
                label,
                v.model.results.hits.len()
            );
            // The two platform frames above have already been presented.
            // Re-entering displayLayer here races the normal Metal drawable.
            self.engine.fixture_window(child, label);
            if std::env::var_os("WB_SCREENSHOTS").is_some() {
                crate::refresh_occluded_capture(child, cx);
            }
        });
    }
    pub(crate) fn search_test_step(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let current = |path: &str| {
            self.browser
                .document
                .as_ref()
                .is_some_and(|doc| doc.path == Path::new(path))
        };
        let f = &self.finder;
        if let Some(h) = f.sheet {
            let _ = h.update(cx, |_, child, cx| {
                // A sheet can remain key while the display is asleep. Let
                // the test render the real result rows before hit testing.
                if titles::fixture_window_occluded(child) {
                    crate::request_fixture_frame(child, cx);
                } else if !child.is_window_active() {
                    child.refresh();
                    titles::refresh_fixture_window(child);
                }
            });
        }
        let ready = |cx: &mut App| {
            !f.pending
                && !f.preview_pending
                && f.sheet.is_some_and(|h| {
                    h.update(cx, |v, w, _| {
                        Rc::ptr_eq(&f.results, &v.model.results)
                            && Rc::ptr_eq(&f.context, &v.model.context)
                            && v.model.query == f.query
                            && v.model.selected == f.selected
                            && !v.model.pending
                            && !v.model.preview_pending
                            && v.model.error == f.error
                            && v.model.scope_error == f.scope_error
                            && v.input.fixture_attached()
                            && (f.results.hits.is_empty()
                                || v.model
                                    .scroll
                                    .bounds_for_item(f.results.hits.len() - 1)
                                    .is_some())
                            && (f.error.is_none() || v.message.fixture_attached())
                            && (f.context.is_empty() || v.preview.fixture_attached())
                            && titles::config_sheet(w, v.parent, SheetAction::Attached)
                    })
                    .unwrap_or(false)
                })
        };
        if matches!(n,3..=9|11..=32|36..=38|40|42..=56|58..=60) && !ready(cx) {
            return false;
        }
        if matches!(n, 3 | 5 | 7 | 12 | 14 | 16 | 20 | 23 | 25 | 27 | 29 | 58)
            && std::env::var_os("WB_SCREENSHOTS").is_some()
            && !f
                .sheet
                .unwrap()
                .update(cx, |v, w, cx| v.probe.presented(n, w, cx))
                .unwrap_or(false)
        {
            return false;
        }
        let key = |key: &'static str, cx: &mut App| {
            self.search_child(cx, |_, child, cx| {
                child.defer(cx, move |w, cx| {
                    w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                });
            });
        };
        let row = |index: usize, count: usize, cx: &mut App| {
            self.search_child(cx, |v, child, cx| {
                let mut bounds = v.model.scroll.bounds_for_item(index).unwrap();
                bounds.origin += v.model.scroll.offset();
                assert!(bounds.size.height > px(12.));
                click(bounds.center(), count, child, cx);
            });
        };
        let button = |id: &str, cx: &mut App| {
            self.search_child(cx, |v, child, cx| {
                click(v.probe.controls.borrow()[id], 1, child, cx);
            });
        };
        let enter = |value: &str| f.input.set_query(f.label(), Some(value));
        let hits = &f.results.hits;
        match n {
            1 => {
                let root = &self.session.root;
                fs::create_dir(root.join(DIR)).unwrap();
                fs::write(root.join(RECENT), "# 最近查看\n").unwrap();
                fs::write(root.join(FILE), BODY).unwrap();
                fs::write(root.join("项目搜索10.ts"), "export class Project {}\n").unwrap();
                fs::write(root.join("密集行.md"), "DENSE-LINE\n".repeat(205)).unwrap();
                self.read_file(RECENT.into(), w, cx);
            }
            2 => {
                if !current(RECENT) {
                    return false;
                }
                self.open_finder(String::new(), w, cx);
            }
            3 => {
                if !self.search_probe(cx) {
                    return false;
                }
                assert_eq!(hits.len(), 1);
                assert_eq!(hits[0].path, Path::new(RECENT));
                self.search_picture(c"search-recent", cx);
            }
            4 => enter("项目搜索"),
            5 => {
                if f.query.pattern != "项目搜索" || !f.refreshed {
                    return false;
                }
                assert_eq!(hits.len(), 2);
                assert_eq!(hits[0].path, Path::new("项目搜索10.ts"));
                self.search_picture(c"search-files", cx);
            }
            6 => f.folder.set_query(tr("所有文件夹"), Some(DIR)),
            7 => {
                if f.query.folder != DIR {
                    return false;
                }
                assert_eq!(hits.len(), 1);
                assert_eq!(hits[0].path, Path::new(FILE));
                self.search_picture(c"search-folder", cx);
            }
            8 => button("clear-folder", cx),
            9 => {
                if !f.query.folder.is_empty() || hits.len() != 2 {
                    return false;
                }
                assert_eq!(f.selected, 1);
                row(0, 1, cx);
            }
            10 => {
                if self.modal.is_some() || !current("项目搜索10.ts") {
                    return false;
                }
                self.open_finder(String::new(), w, cx);
            }
            11 => key("cmd-2", cx),
            12 => {
                if !f.query.text {
                    return false;
                }
                assert!(hits.is_empty());
                eprintln!("Search sheet files=true recent=true keys=true folder=true text=true");
                self.search_picture(c"search-empty", cx);
            }
            13 => enter(QUERY),
            14 => {
                if f.query.pattern != QUERY {
                    return false;
                }
                assert_eq!(hits.len(), 3);
                assert_eq!(hits[0].line, 2);
                assert_eq!(f.context.len(), 4);
                self.search_picture(c"search-preview", cx);
            }
            15 => row(1, 1, cx),
            16 => {
                if f.selected != 1 {
                    return false;
                }
                assert!(self.search_probe(cx));
                assert_eq!(hits[1].line, 3);
                let line = &f.context[2];
                assert_eq!(&line.text[line.highlight.clone()], QUERY);
                self.search_picture(c"search-selected", cx);
            }
            17 => assert!(f.input.fixture_search_move(true)),
            18 => {
                if f.selected != 2 {
                    return false;
                }
                assert!(f.input.fixture_search_move(false));
            }
            19 => {
                if f.selected != 1 {
                    return false;
                }
                button("case", cx);
            }
            20 => {
                if !f.query.case {
                    return false;
                }
                assert_eq!(hits.len(), 2);
                assert_eq!(f.selected, 1);
                self.search_picture(c"search-case", cx);
            }
            21 => button("regex", cx),
            22 => {
                if !f.query.regex {
                    return false;
                }
                enter(REGEX);
            }
            23 => {
                if f.query.pattern != REGEX {
                    return false;
                }
                assert_eq!(hits.len(), 2);
                assert_eq!(f.selected, 1);
                self.search_picture(c"search-regex", cx);
            }
            24 => enter("("),
            25 => {
                if f.query.pattern != "(" || f.error.is_none() {
                    return false;
                }
                let message = f.error.as_deref().unwrap();
                assert!(message.contains("unclosed group"));
                self.search_child(cx, |v, _, _| assert!(v.message.fixture_label_copy(message)));
                self.search_picture(c"search-error", cx);
            }
            26 => enter("NothingLikeThis123"),
            27 => {
                if f.query.pattern != "NothingLikeThis123" {
                    return false;
                }
                assert!(f.error.is_none() && hits.is_empty() && f.preferred.is_empty());
                self.search_picture(c"search-none", cx);
            }
            28 => enter("DENSE-LINE"),
            29 => {
                if f.query.pattern != "DENSE-LINE" {
                    return false;
                }
                assert_eq!(hits.len(), 200);
                assert!(f.results.more);
                self.search_picture(c"search-cap", cx);
            }
            30 => {
                enter("DENSE");
                self.poll_query(w, cx);
                let canceled = self.finder.cancel.clone();
                self.finder.input.set_query(tr("搜索文字"), Some(REGEX));
                self.poll_query(w, cx);
                assert!(canceled.load(Ordering::Relaxed));
            }
            31 => {
                if f.query.pattern != REGEX {
                    return false;
                }
                assert_eq!(hits.len(), 2);
                assert!(self.search_probe(cx));
                assert_eq!(f.preferred, [PathBuf::from(FILE)]);
            }
            32 => row(1, 2, cx),
            33 => {
                if self.modal.is_some() || !current(FILE) {
                    return false;
                }
                let expected = BODY[..BODY.find("Match43").unwrap()].encode_utf16().count();
                assert_eq!(
                    self.source.selection_utf16(),
                    Some((expected, expected + 7))
                );
                assert_eq!(f.preferred, [PathBuf::from(FILE)]);
                eprintln!(
                    "Search rows preview=true arrows=true focus=true single=true double=true selection=true"
                );
            }
            34 => {
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], c"search-open");
            }
            35 => self.open_finder(QUERY.to_owned(), w, cx),
            36 => {
                assert!(f.query.text && !f.query.case && !f.query.regex);
                assert_eq!(f.preferred, [PathBuf::from(FILE)]);
                key("cmd-1", cx);
            }
            37 => {
                if f.query.text {
                    return false;
                }
                assert_eq!(f.query.pattern, QUERY);
                assert!(hits.is_empty());
            }
            38 => key("escape", cx),
            39 => {
                if self.modal.is_some() {
                    return false;
                }
                assert!(!self.unsaved());
                self.open_finder("Match42".into(), w, cx);
            }
            40 => {
                assert_eq!(hits.len(), 1);
                assert_eq!(hits[0].line, 2);
                assert!(self.search_probe(cx));
                assert!(f.input.fixture_query_return());
            }
            41 => {
                if self.modal.is_some() {
                    return false;
                }
                assert!(current(FILE));
                let expected = BODY[..BODY.find("Match42").unwrap()].encode_utf16().count();
                assert_eq!(
                    self.source.selection_utf16(),
                    Some((expected, expected + 7))
                );
                assert!(!self.unsaved());
                eprintln!("Search enter=true existing=true unicode=true");
                eprintln!(
                    "Search extras case=true regex=true error_copy=true miss=true cap=true cancel=true preferred=true"
                );
                fs::create_dir(self.session.root.join("node_modules")).unwrap();
                self.open_finder(QUERY.to_owned(), w, cx);
            }
            42..=44 | 46..=48 | 50..=52 | 54..=56 => {
                let target = match n {
                    42..=44 => self.session.root.join(DIR),
                    46..=48 => PathBuf::from(std::env::var_os("WB_SEARCH_OUTSIDE").unwrap()),
                    50..=52 => self.session.root.join("node_modules"),
                    _ => self.session.root.clone(),
                };
                if matches!(n, 42 | 46 | 50 | 54) {
                    if !f.folder.fixture_folder(false) || hits.len() != 3 {
                        return false;
                    }
                    if std::env::var_os("WB_SEARCH_CONFIRM").is_some() {
                        assert!(f.folder.fixture_folder_target(&target, false));
                    }
                    button("folder", cx);
                } else {
                    return f.folder.fixture_folder_target(&target, n.is_multiple_of(2));
                }
            }
            45 => {
                if f.query.folder != DIR || !f.folder.fixture_folder(false) {
                    return false;
                }
                assert!(f.scope_error.is_none());
                assert_eq!(hits.len(), 3);
            }
            49 | 53 => {
                if !f.folder.fixture_folder(false) {
                    return false;
                }
                let expected = if n == 49 {
                    "请选择此项目内的文件夹。"
                } else {
                    "项目搜索已排除此文件夹。"
                };
                if f.scope_error.as_deref() != Some(tr(expected)) {
                    return false;
                }
                assert_eq!(f.query.folder, DIR);
                assert_eq!(hits.len(), 3);
            }
            57 => {
                if !ready(cx)
                    || !f.folder.fixture_folder(false)
                    || !f.query.folder.is_empty()
                    || f.scope_error.is_some()
                {
                    return false;
                }
                assert_eq!(hits.len(), 3);
                fs::write(self.session.root.join(FILE), "// 已截短").unwrap();
                row(2, 1, cx);
            }
            58 => {
                if f.selected != 2 || f.preview_pending {
                    return false;
                }
                assert_eq!(hits[2].line, 4);
                assert!(f.context.is_empty() && f.preview_error.is_none());
                self.search_picture(c"search-removed-line", cx);
            }
            59 => {
                fs::write(self.session.root.join(FILE), BODY).unwrap();
                row(0, 1, cx);
            }
            60 => {
                if f.selected != 0 || f.preview_pending {
                    return false;
                }
                assert!(f.preview_error.is_none() && f.context.len() == 4);
                assert_eq!(&f.context[1].text[f.context[1].highlight.clone()], QUERY);
                eprintln!("Search removed_line=true stale_hidden=true recovered=true");
                // Switch queries before preview I/O completes. A stale click and
                // selector may not open the previously selected document.
                self.select_hit(1, cx);
                assert!(self.finder.preview_pending);
                self.finder
                    .input
                    .set_query(tr("搜索文字"), Some("NotInProject0123"));
                self.submit_hit(1, w, cx);
                assert!(self.modal == Some(Modal::Finder));
                self.poll_query(w, cx);
                assert!(!self.finder.preview_pending);
            }
            61 => {
                if !ready(cx) || f.query.pattern != "NotInProject0123" || !hits.is_empty() {
                    return false;
                }
                assert!(f.context.is_empty());
                button("close-search", cx);
            }
            62 => {
                if self.modal.is_some() {
                    return false;
                }
                assert!(current(FILE));
                assert!(!self.unsaved());
                eprintln!(
                    "Search folder valid=true outside=true excluded=true root=true close=true stale=true"
                );
                w.remove_window();
            }
            _ => unreachable!(),
        }
        true
    }
}
