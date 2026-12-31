mod sheet;
use super::*;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use workbench_services::search::{FileIndex, Hit, Query, Results};
use workbench_services::watch::Names;

/// Use AppKit for plain help text. The absolute canvas has no hitbox
/// and follows the GPUI control when its list scrolls or is clipped.
pub(super) trait NativeHelp {
    fn native_help(self, text: impl Into<SharedString>) -> Self;
}

impl NativeHelp for Stateful<Div> {
    fn native_help(self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, _| ghostty_host::paint_help(w, bounds, text),
            )
            .absolute()
            .inset_0(),
        )
    }
}

struct Help(String);

impl Render for Help {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(7.))
            .py(px(4.))
            .rounded(px(5.))
            .shadow_sm()
            .bg(theme::surface(PANEL))
            .border_1()
            .border_color(theme::rule())
            .text_color(theme::foreground(INK))
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

pub(super) fn help(label: &'static str) -> impl Fn(&mut Window, &mut App) -> AnyView {
    path_help(tr(label).to_owned())
}
pub(super) fn path_help(label: String) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, cx| cx.new(|_| Help(label.clone())).into()
}

// A partial text scan may publish the first hit before reaching the old
// selection. Show a provisional preview without losing the identity of the
// selected path and line. Any explicit keyboard or pointer choice replaces it.
fn resolve_hit(
    selection: &mut Option<(PathBuf, usize)>,
    hits: &[Hit],
    pending: bool,
) -> Option<usize> {
    if let Some((path, line)) = selection.as_ref()
        && let Some(index) = hits.iter().position(|h| h.path == *path && h.line == *line)
    {
        return Some(index);
    }
    if !pending || selection.is_none() {
        *selection = hits.first().map(|h| (h.path.clone(), h.line));
    }
    hits.first().map(|_| 0)
}

#[cfg(test)]
mod selection_tests {
    use super::{FilenameScan, Hit, PathBuf, resolve_hit};

    #[test]
    fn cancelled_filename_refresh_retains_both_batches_and_newer_events_survive_success() {
        use std::sync::atomic::Ordering;
        use workbench_services::watch::Changes;
        let mut changes = Changes::default();
        changes.record("src/一.rs".as_ref());
        let mut pending = changes.take_names();
        let scan = FilenameScan::start(&mut pending);
        let stop = scan.stop.clone();
        let running = scan.names.clone();
        assert!(pending.is_empty());
        changes.record("dist/二.js".as_ref());
        pending.merge(changes.take_names());
        assert!(!stop.load(Ordering::Relaxed));
        scan.cancel(&mut pending);
        assert!(stop.load(Ordering::Relaxed));
        assert_eq!(running.paths().unwrap().len(), 1);
        assert_eq!(pending.paths().unwrap().len(), 2);
        let retry = FilenameScan::start(&mut pending);
        changes.record("三.md".as_ref());
        pending.merge(changes.take_names());
        drop(retry);
        assert_eq!(pending.paths().unwrap().len(), 1);
        assert!(
            pending
                .paths()
                .unwrap()
                .contains(std::path::Path::new("三.md"))
        );
    }
    #[test]
    fn search_progress_retains_selection_until_results_or_user_supersede_it() {
        use workbench_services::tasks::Location;
        let path = PathBuf::from("文档 A/项目搜索2.ts");
        let hits: Vec<_> = (2..=4)
            .map(|line| {
                Hit::diagnostic(Location {
                    path: path.clone(),
                    line,
                    column: 1,
                    range: 0..1,
                })
            })
            .collect();
        let mut selection = Some((path.clone(), 3));
        assert_eq!(resolve_hit(&mut selection, &hits[..1], true), Some(0));
        assert_eq!(selection, Some((path.clone(), 3)));
        assert_eq!(resolve_hit(&mut selection, &hits[..2], true), Some(1));
        assert_eq!(resolve_hit(&mut selection, &hits, false), Some(1));
        selection = Some((path.clone(), 2));
        assert_eq!(resolve_hit(&mut selection, &hits, false), Some(0));
        selection = Some((path.clone(), 4));
        assert_eq!(resolve_hit(&mut selection, &hits[..2], false), Some(0));
        assert_eq!(selection, Some((path, 2)));
        assert_eq!(resolve_hit(&mut selection, &[], false), None);
        assert!(selection.is_none());
    }
}

// Separate in-flight names from events that arrive while scanning. An
// ongoing build must not keep restarting a large directory walk at row 0.
struct FilenameScan {
    stop: Arc<AtomicBool>,
    names: Arc<Names>,
}
impl FilenameScan {
    fn start(pending: &mut Names) -> Self {
        Self {
            stop: Arc::default(),
            names: Arc::new(std::mem::take(pending)),
        }
    }
    fn cancel(self, pending: &mut Names) {
        self.stop.store(true, Ordering::Relaxed);
        pending.merge(Arc::unwrap_or_clone(self.names));
    }
}

pub(super) struct Finder {
    index: Option<Arc<FileIndex>>,
    scan: Option<FilenameScan>,
    refreshed: bool,
    names: Names,
    context_cache: workbench_services::search::ContextCache,
    pub input: Rc<Pane>,
    folder: Rc<Pane>,
    sheet: Option<WindowHandle<sheet::SearchSheet>>,
    saved: Option<[Rc<Pane>; 2]>,
    epoch: u64,
    pub query: Query,
    pub results: Rc<Results>,
    selected: usize,
    selection: Option<(PathBuf, usize)>,
    scroll: ScrollHandle,
    pub context: Rc<Vec<workbench_services::search::PreviewLine>>,
    preferred: Vec<PathBuf>,
    context_id: u64,
    preview_pending: bool,
    preview_error: Option<String>,
    scope_error: Option<String>,
    pending: bool,
    error: Option<String>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Finder {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.stop_scan();
    }
}
impl Finder {
    pub fn new(input: Pane, folder: Pane) -> Self {
        Self {
            index: None,
            scan: None,
            refreshed: false,
            names: Default::default(),
            context_cache: Default::default(),
            input: input.into(),
            folder: folder.into(),
            sheet: None,
            saved: None,
            epoch: 0,
            query: Query::default(),
            results: Default::default(),
            selected: 0,
            selection: None,
            scroll: ScrollHandle::new(),
            context: Default::default(),
            preferred: vec![],
            context_id: 0,
            preview_pending: false,
            preview_error: None,
            scope_error: None,
            pending: false,
            error: None,
            cancel: Arc::default(),
        }
    }
    fn label(&self) -> &'static str {
        if self.query.text {
            tr("搜索文字")
        } else {
            tr("文件名或路径")
        }
    }
    fn stop_scan(&mut self) {
        if let Some(scan) = self.scan.take() {
            scan.cancel(&mut self.names);
        }
    }
    // Once the recursive stream is detached, this snapshot cannot be
    // refreshed incrementally again. Drop its per-file allocations away
    // from the window thread without touching open tabs or search history.
    pub(super) fn discard_index(&mut self, cx: &App) {
        self.refreshed = false;
        self.names.rescan();
        if let Some(index) = self.index.take() {
            cx.background_executor()
                .spawn(async move { drop(index) })
                .detach();
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn fixture_index(&mut self, root: &std::path::Path) -> std::sync::Weak<FileIndex> {
        let index = Arc::new(FileIndex::build(root, &AtomicBool::new(false)).unwrap());
        let weak = Arc::downgrade(&index);
        self.index = Some(index);
        self.refreshed = true;
        weak
    }
    pub fn stop(&mut self) {
        self.stop_scan();
        self.context_cache = Default::default();
        self.cancel.store(true, Ordering::Relaxed);
        self.context_id += 1;
        self.context = Default::default();
        self.results = Default::default();
        // Recent text hits belong to this project, including across sheets.
        self.selection = None;
        self.selected = 0;
        self.scroll = ScrollHandle::new();
        self.error = None;
        self.preview_pending = false;
        self.preview_error = None;
        self.scope_error = None;
        self.pending = false;
        self.query = Query::default();
        self.input.set_query("", Some(""));
        self.folder.set_query("", Some(""));
    }
}
trait SearchPattern {
    fn has_pattern(&self) -> bool;
}
impl SearchPattern for Query {
    fn has_pattern(&self) -> bool {
        if self.regex {
            !self.pattern.is_empty()
        } else {
            !self.pattern.trim().is_empty()
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum Choice {
    Files,
    Text,
    Case,
    Regex,
    Folder,
    Clear,
}

impl Workbench {
    pub(super) fn open_finder(&mut self, seed: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() || self.git.writing || self.editor.saving || self.source.composing()
        {
            return;
        }
        if self.pages.owner.is_some() {
            self.in_project(cx, move |s, w, cx| s.open_finder(seed, w, cx));
            return;
        }
        if self.tools.visible || self.pages.selected.is_some() {
            self.select_page(0, w, cx);
        }
        self.open_modal(Modal::Finder, w, cx);
        let f = &mut self.finder;
        if !self.browser.tracks_names() {
            f.names.rescan();
            f.refreshed = false;
        }
        f.query = Query {
            text: !seed.is_empty(),
            pattern: seed,
            ..Default::default()
        };
        f.input.set_query(f.label(), Some(&f.query.pattern));
        f.folder.set_query(tr("所有文件夹"), Some(""));
        f.folder
            .query_help(tr("通过相对项目根目录的文件夹路径指定范围"));
        self.begin_search(w, cx);
        self.run_query(cx);
    }
    pub(super) fn change_query(&mut self, choice: Choice, _w: &mut Window, cx: &mut Context<Self>) {
        let f = &mut self.finder;
        if matches!(choice, Choice::Text) && f.query.text
            || matches!(choice, Choice::Files) && !f.query.text
        {
            return;
        }
        match choice {
            Choice::Files => f.query.text = false,
            Choice::Text => f.query.text = true,
            Choice::Case => f.query.case = !f.query.case,
            Choice::Regex => f.query.regex = !f.query.regex,
            Choice::Clear => {
                f.scope_error = None;
                f.query.folder.clear();
                f.folder.set_query(tr("所有文件夹"), Some(""));
            }
            Choice::Folder => {
                let root = &self.session.root;
                let folder = f
                    .folder
                    .query()
                    .map_or_else(|| f.query.folder.clone(), |q| q.0);
                let start = root.join(folder);
                let path = if workbench_services::search::scope_folder(root, &start).is_ok() {
                    &start
                } else {
                    root
                };
                if !f.folder.choose_search_folder(path, tr("选择搜索文件夹")) {
                    f.scope_error = Some(tr("无法打开文件夹选择器").to_owned());
                }
                return;
            }
        }
        f.input.set_query(f.label(), None);
        if let Some(h) = f.sheet {
            let _ = h.update(cx, |v, w, cx| v.focus_input(w, cx));
        }
        self.run_query(cx);
    }
    fn scan_filenames(&mut self, cx: &mut Context<Self>) {
        let root = self.session.root.clone();
        let scan = FilenameScan::start(&mut self.finder.names);
        let cancel = scan.stop.clone();
        let names = scan.names.clone();
        self.finder.scan = Some(scan);
        self.finder.refreshed = false;
        let previous = self.finder.index.clone();
        cx.spawn(async move |this, cx| {
            let stop = cancel.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    match previous {
                        Some(previous) => previous.refresh(&root, &names, &stop),
                        None => FileIndex::build(&root, &stop),
                    }
                })
                .await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = this.update(cx, |s, cx| {
                if s.modal != Some(Modal::Finder) {
                    s.finder.stop_scan();
                    return;
                }
                match result {
                    Ok(index) => {
                        s.finder.scan = None;
                        s.finder.index = Some(Arc::new(index));
                        s.finder.refreshed = true;
                        // Serve this snapshot now, then catch up any newer batch.
                        s.run_query(cx);
                    }
                    Err(error) => {
                        s.finder.stop_scan();
                        s.finder.pending = false;
                        s.finder.error = Some(language::search_error(error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn invalidate_search_index(
        &mut self,
        names: workbench_services::watch::Names,
        cx: &mut Context<Self>,
    ) {
        if names.is_empty() {
            return;
        }
        let f = &mut self.finder;
        f.refreshed = false;
        let refresh_hit = f.query.text
            && f.results.hits.get(f.selected).is_some_and(|hit| {
                names
                    .paths()
                    .is_none_or(|paths| hit.path.ancestors().any(|dir| paths.contains(dir)))
            });
        f.names.merge(names);
        if f.names.paths().is_none() {
            f.discard_index(cx);
        }
        if self.modal != Some(Modal::Finder) {
            return;
        }
        if refresh_hit {
            f.context_cache = Default::default();
            let selected = f.selected;
            self.preview_hit(selected, cx);
        } else if !f.query.text && f.scan.is_none() {
            self.run_query(cx);
        }
    }
    fn run_query(&mut self, cx: &mut Context<Self>) {
        let f = &mut self.finder;
        f.cancel.store(true, Ordering::Relaxed);
        f.cancel = Arc::default();
        let cancel = f.cancel.clone();
        f.results = Default::default();
        f.error = None;
        f.pending = true;
        f.preview_pending = false;
        f.preview_error = None;
        f.context_id += 1;
        f.context = Default::default();
        f.context_cache = Default::default();
        f.selected = 0;
        let query = f.query.clone();
        let recent = if query.text {
            f.preferred.clone()
        } else {
            self.browser.navigation.recent().to_vec()
        };
        let needs_index = !query.text && (!query.pattern.trim().is_empty() || recent.is_empty());
        let index = if needs_index && f.refreshed {
            f.index.clone()
        } else {
            None
        };
        if !needs_index {
            f.stop_scan();
        } else if (!f.refreshed || !f.names.is_empty()) && f.scan.is_none() {
            self.scan_filenames(cx);
        }
        if needs_index && index.is_none() {
            cx.notify();
            return;
        }
        let root = self.session.root.clone();
        cx.spawn(async move |this, cx| {
            if query.text && query.has_pattern() {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
            if query.text && query.has_pattern() {
                ghostty_host::search_metrics::started();
            }
            let stop = cancel.clone();
            // The reader publishes complete snapshots, so only the newest
            // progress message matters. Wake GPUI directly on the first hit
            // without blocking the scanner or waiting for the input timer.
            let (progress, updates) = async_channel::bounded(1);
            let scan = cx.background_executor().spawn(async move {
                if let Some(index) = index {
                    return index.lookup(&query.pattern, &query.folder, &stop);
                }
                query.run_with(&root, &recent, &stop, |results| {
                    #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
                    ghostty_host::search_metrics::first();
                    let _ = progress.force_send(results.clone());
                })
            });
            while let Ok(results) = updates.recv().await {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if updates.is_closed() {
                    break;
                }
                if this
                    .update(cx, |s, cx| s.show_results(results, cx))
                    .is_err()
                {
                    cancel.store(true, Ordering::Relaxed);
                    return;
                }
            }
            let result = scan.await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = this.update(cx, |s, cx| {
                s.finder.pending = false;
                match result {
                    Ok(results) => s.show_results(results, cx),
                    Err(error) => {
                        s.finder.results = Default::default();
                        s.finder.context_id += 1;
                        s.finder.context = Default::default();
                        s.finder.preview_pending = false;
                        s.finder.preview_error = None;
                        s.finder.error = Some(language::search_error(error));
                        s.sync_search(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn show_results(&mut self, results: Results, cx: &mut Context<Self>) {
        let f = &mut self.finder;
        let initial = f.results.hits.is_empty();
        if f.query.text && !f.pending && results.hits.is_empty() && f.query.has_pattern() {
            f.preferred.clear();
        }
        if f.query.text && !results.hits.is_empty() {
            let mut seen = std::collections::HashSet::new();
            f.preferred = results
                .hits
                .iter()
                .filter(|h| seen.insert(&h.path))
                .take(32)
                .map(|h| h.path.clone())
                .collect();
        }
        f.results = results.into();
        if let Some(index) = resolve_hit(&mut f.selection, &f.results.hits, f.pending)
            && (initial || index != f.selected)
        {
            self.preview_hit(index, cx);
        }
        self.sync_search(cx);
        cx.notify();
    }
    pub(super) fn poll_file_find(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let file_find = self.modal.is_none()
            && !self.git.writing
            && !self.editor.saving
            && self.file_find_available();
        if self.finder.input.poll_file_find(file_find) {
            self.act(Op::FindDocument, w, cx);
            return true;
        }
        false
    }
    pub(super) fn poll_query(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.poll_feedback(cx);
        self.poll_git_options(w, cx);
        if self.poll_file_find(w, cx) {
            return;
        }
        if let Some(seed) = self.finder.input.pending_query(self.cli.as_deref())
            && self.modal.is_none()
        {
            self.open_finder(seed, w, cx);
        }
        if self.modal == Some(Modal::Finder) && self.poll_search_sheet(w, cx) {
            return;
        }
        if self.modal == Some(Modal::Palette) {
            return self.poll_palette(w, cx);
        }
        if matches!(
            self.modal,
            Some(Modal::Appearance | Modal::Background | Modal::Fonts | Modal::FileColors)
        ) {
            return self.poll_appearance(w, cx);
        }
        if self.mode == Mode::Ordinary {
            return;
        }
        if self.modal == Some(Modal::Configuration) {
            return self.poll_config(w, cx);
        }
        if self.tools.visible && self.modal.is_none() {
            return;
        }
        if self.modal.is_none() && !self.git.visible {
            self.poll_environment(w, cx)
        }
        if self.modal == Some(Modal::Round) {
            return self.poll_round(w, cx);
        }
        self.poll_quick(w, cx);
        if self.modal == Some(Modal::Quick) {
            return;
        }
        self.poll_file_git(w, cx);
        if self.modal == Some(Modal::FileHistory) {
            return;
        }
        if self.modal == Some(Modal::Remotes) {
            return self.poll_remotes(w, cx);
        }
        if self.modal == Some(Modal::Conflict) {
            self.poll_conflict_host(w, cx);
            return;
        }
        if self.modal == Some(Modal::Sync) {
            return self.poll_sync_host(w, cx);
        }
        if self.git_review_open() {
            self.poll_git_review(w, cx);
            return;
        }
        self.poll_board(w, cx);
        self.poll_history(cx);
        let action = self.git.view.context_action();
        let other = self.git.theirs.context_action();
        if (action != 0 || other != 0) && self.git.visible && self.modal.is_none() {
            let side = self
                .git
                .preview
                .as_ref()
                .and_then(|p| p.sides.as_ref())
                .map(|_| usize::from(other != 0));
            let (pane, command) = if other != 0 {
                (&self.git.theirs, other)
            } else {
                (&self.git.view, action)
            };
            if let Some((title, text)) = self.diff_context(side) {
                if command == 2 {
                    self.collect_item(basket::Item::diff(&title, text), cx);
                } else {
                    self.draft = codex::reference(
                        std::path::Path::new(&title),
                        text,
                        pane.selection_utf16(),
                    );
                    self.notice.clear();
                    self.open_modal(Modal::Draft, w, cx);
                }
            }
            return;
        }
        let action = self.source.context_action();
        if action != 0 && self.modal.is_none() && !self.preview && self.browser.document.is_some() {
            self.act(if action == 1 { Op::Draft } else { Op::Collect }, w, cx);
            return;
        }
        if self.git.visible && self.modal.is_none() {
            let height = self.git.message.field_height().max(22.);
            let has_message = self.git.page == git::Page::Changes
                && self.git.message.query().is_some_and(|(message, _)| {
                    !workbench_services::collation::trim(&message).is_empty()
                });
            if height != self.git.height || self.git.has_message != has_message {
                self.git.has_message = has_message;
                self.git.height = height;
                cx.notify()
            }
        }
        if self.modal == Some(Modal::Basket) {
            self.poll_basket(w, cx);
            return;
        }
        self.poll_filter(w, cx);
        if self.modal != Some(Modal::Finder) {
            return;
        }
        let f = &mut self.finder;
        if let Some(path) = f.folder.chosen_search_folder() {
            match workbench_services::search::scope_folder(&self.session.root, &path) {
                Ok(rel) => {
                    f.scope_error = None;
                    f.folder.set_query(tr("所有文件夹"), Some(&rel));
                }
                Err(msg) => f.scope_error = Some(tr(msg).to_owned()),
            }
        }
        let (Some((pattern, cmd)), Some((folder, other))) = (f.input.query(), f.folder.query())
        else {
            return;
        };
        let cmd = if cmd != 0 { cmd } else { other };
        if cmd == 3 {
            self.act(Op::Escape, w, cx);
            return;
        }
        if pattern != f.query.pattern || folder != f.query.folder {
            f.query.pattern = pattern;
            if f.query.folder != folder {
                f.scope_error = None
            }
            f.query.folder = folder;
            self.run_query(cx);
            return;
        }
        let index = f.selected;
        match cmd {
            1 => self.select_hit(index + 1, cx),
            -1 => self.select_hit(index.saturating_sub(1), cx),
            2 => self.submit_hit(index, w, cx),
            _ => {}
        }
    }
    fn select_hit(&mut self, i: usize, cx: &mut Context<Self>) {
        let f = &mut self.finder;
        let Some(hit) = f.results.hits.get(i) else {
            return;
        };
        f.selection = Some((hit.path.clone(), hit.line));
        self.preview_hit(i, cx);
    }
    fn preview_hit(&mut self, i: usize, cx: &mut Context<Self>) {
        let f = &mut self.finder;
        let Some(hit) = f.results.hits.get(i).cloned() else {
            return;
        };
        f.selected = i;
        let recent = !f.query.text
            && f.query.pattern.trim().is_empty()
            && !self.browser.navigation.recent().is_empty();
        f.scroll
            .scroll_to_item(i + usize::from(recent) + usize::from(f.scope_error.is_some()));
        f.preview_error = None;
        f.preview_pending = hit.line > 0;
        f.context = Default::default();
        f.context_id += 1;
        let id = f.context_id;
        cx.notify();
        if hit.line == 0 {
            return;
        }
        let root = self.session.root.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            let Some(mut cache) = this
                .update(cx, |s, _| {
                    (s.finder.context_id == id).then(|| s.finder.context_cache.clone())
                })
                .ok()
                .flatten()
            else {
                return;
            };
            let (result, cache) = cx
                .background_executor()
                .spawn(async move { (cache.preview(&root, &hit), cache) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.finder.context_id != id {
                    return;
                }
                s.finder.preview_pending = false;
                s.finder.context_cache = cache;
                match result {
                    Ok(lines) => s.finder.context = lines.into(),
                    Err(e) => s.finder.preview_error = Some(language::search_error(e)),
                }
                s.sync_search(cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn submit_hit(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(hit) = self.finder.results.hits.get(i).cloned() else {
            return;
        };
        if self
            .finder
            .input
            .query()
            .is_none_or(|(s, _)| s != self.finder.query.pattern)
            || self
                .finder
                .folder
                .query()
                .is_none_or(|(s, _)| s != self.finder.query.folder)
        {
            return;
        }
        self.act(Op::Escape, w, cx);
        self.select_workspace_pane(false, w, cx);
        self.open_hit(hit, w, cx);
    }
    pub(super) fn open_hit(&mut self, hit: Hit, w: &mut Window, cx: &mut Context<Self>) {
        self.top_hidden = false;
        self.open_visit(browser::Visit::Search(hit), w, cx);
    }
}
