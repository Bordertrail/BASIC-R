#[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
mod metrics;
#[cfg(debug_assertions)]
mod monitor_probe;
#[cfg(debug_assertions)]
mod path_probe;
#[cfg(debug_assertions)]
mod position_probe;
#[cfg(debug_assertions)]
mod tree_probe;
mod viewer;
use super::*;
use std::{collections::BTreeSet, ops::Range, path::Path};
use workbench_core::navigation::{Direction, Location, Navigation, Position, Scope};
use workbench_services::files::{self, Document, Row};
use workbench_services::preview::Format;
use workbench_services::search::Hit;

struct Opened {
    doc: Document,
    recovered: Option<(std::sync::Arc<files::recovery::Slot>, String)>,
    external: Option<Result<(), String>>,
    damaged: bool,
}

impl Opened {
    fn read(
        root: &Path,
        path: &Path,
        slot: Option<std::sync::Arc<files::recovery::Slot>>,
    ) -> std::io::Result<Self> {
        let disk = Document::open_for_view(root, path);
        let mut damaged = false;
        if let Some(slot) = slot {
            match slot.recover(&disk) {
                Ok(Some(item)) => {
                    return Ok(Self {
                        doc: item.baseline,
                        recovered: Some((slot, item.text)),
                        external: item
                            .conflict
                            .then(|| disk.map(drop).map_err(|e| e.to_string())),
                        damaged: false,
                    });
                }
                Err(_) => damaged = true,
                Ok(None) => {}
            }
        }
        Ok(Self {
            doc: disk?,
            recovered: None,
            external: None,
            damaged,
        })
    }
}

// Carry the origin through background reads and the unsaved-changes prompt.
// Only a terminal path explicitly locates and selects the file in the tree.
#[derive(Clone)]
pub(super) enum Visit {
    Open(PathBuf, Option<Direction>),
    Tab(PathBuf),
    Search(Hit),
    Terminal(Hit),
}

impl Visit {
    fn path(&self) -> &Path {
        match self {
            Self::Open(path, _) | Self::Tab(path) => path,
            Self::Search(hit) | Self::Terminal(hit) => &hit.path,
        }
    }

    fn direction(&self) -> Option<Direction> {
        match self {
            Self::Open(_, direction) => *direction,
            _ => None,
        }
    }

    fn hit(&self) -> Option<&Hit> {
        match self {
            Self::Search(hit) | Self::Terminal(hit) if hit.line > 0 => Some(hit),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Browser {
    pub(super) navigation: Navigation,
    tabs_scroll: ScrollHandle,
    pub rows: std::sync::Arc<Vec<Row>>,
    changes: workbench_services::watch::Changes,
    pub visible: Vec<usize>,
    pub filter_open: bool,
    pub filter: String,
    pub(super) expanded: BTreeSet<PathBuf>,
    relist: bool,
    filter_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    scroll_document: Option<PathBuf>,
    rendering: u64,
    renders: viewer::Queue,
    pub(super) rendering_pending: bool,
    pub reading: u64,
    loading: bool,
    events: Option<ghostty_host::events::Events>,
    pending_refresh: bool,
    paused: Option<std::time::Instant>,
    detached: bool,
    scheduled: Option<std::time::Instant>,
    watch: Option<workbench_services::watch::Watch>,
    pub external: Option<Result<(), String>>,
    restoring: bool,
    pub document: Option<Document>,
    pending_position: Option<(Option<Position>, std::time::Instant)>,
    pub preview_query: String,
    pub(super) preview_focus: find_bar::PreviewFocus,
    reopen_preview_find: bool,
    preview_css: Option<String>,
    display: viewer::Display,
    pub(super) preview_error: Option<String>,
    pub error: Option<String>,
    failure: Option<(u64, PathBuf, String)>,
}

fn language(file: &Path) -> &'static str {
    use workbench_services::syntax::Syntax;
    if Syntax::detect(file) == Some(Syntax::Env) {
        return if language::english_enabled() {
            "Env"
        } else {
            "环境变量"
        };
    }
    match file
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
        .as_str()
    {
        "md" | "markdown" => "Markdown",
        "html" | "htm" => "HTML",
        "csv" => "CSV",
        "svg" => "SVG",
        "xlsx" | "xlsm" | "xls" => "Excel",
        "png" => "PNG",
        "jpg" | "jpeg" | "jpe" => "JPEG",
        "webp" => "WebP",
        "bmp" => "BMP",
        "heic" | "heif" => "HEIF",
        "avif" => "AVIF",
        "tif" | "tiff" => "TIFF",
        "ico" => "ICO",
        "gif" => "GIF",
        "json" => "JSON",
        "sql" => "SQL",
        "vue" => "Vue",
        "xml" => "XML",
        "java" => "Java",
        "ts" | "tsx" | "mts" | "cts" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        _ => tr("纯文本"),
    }
}

fn mark(file: &Path) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let ext = file.extension().unwrap_or_default().to_string_lossy();
    match ext.to_lowercase().as_str() {
        "md" | "markdown" => "M↓",
        "vue" => "V",
        "java" => "J",
        "html" | "xml" | "htm" => "<>",
        "json" | "jsonc" => "{}",
        "css" | "scss" => "#",
        "sh" | "zsh" => ">_",
        "" => "·",
        _ => {
            return ext
                .graphemes(true)
                .take(3)
                .collect::<String>()
                .to_uppercase();
        }
    }
    .to_owned()
}

impl Browser {
    pub(super) fn tracks_names(&self) -> bool {
        self.events.is_some() && !self.detached && !self.pending_refresh
    }
}

impl Workbench {
    pub(super) fn restore_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.browser.events = ghostty_host::events::Events::new(&self.session.root);
        let state = &self.session.browser;
        self.files.pinned = state.pinned.clone();
        self.browser.expanded = state.expanded.iter().cloned().collect();
        self.browser.navigation.restore(
            &state.recent,
            state.opened.as_deref().zip(state.editor_position()),
        );
        if let Some(path) = state.opened.clone() {
            self.browser.restoring = true;
            self.open_visit(Visit::Tab(path), w, cx);
        }
        self.refresh_tree(cx);
    }

    pub(super) fn remember_files(&mut self) {
        if self.pages.owner.is_some()
            || self.browser.restoring
            || !matches!(
                self.mode,
                Mode::Interactive | Mode::Files | Mode::RestoreFiles
            )
        {
            return;
        }
        let position = self.editor_position();
        self.browser.pending_position = None;
        let (terminals, terminal) = self.terminal_snapshot();
        let mut state = workbench_services::workspace::BrowserState {
            tools_visible: self.tools.visible,
            tasks_visible: self.tools.tasks_visible,
            selected_task: self
                .tools
                .commands
                .tasks
                .get(self.tools.selected)
                .map(|t| t.name.clone())
                .or_else(|| self.session.browser.selected_task.clone()),
            service: self.tools.role,
            git_visible: self.git.visible,
            terminals,
            terminal,
            pinned: self.files.pinned.clone(),
            expanded: self.browser.expanded.iter().take(256).cloned().collect(),
            recent: self.browser.navigation.recent().to_vec(),
            opened: self.browser.document.as_ref().map(|doc| doc.path.clone()),
            ..Default::default()
        };
        state.set_editor_position(position);
        self.session.save_browser(state);
    }

    fn editor_position(&self) -> Option<Position> {
        if self.preview || self.browser.document.is_none() {
            return None;
        }
        if self.source.composing() {
            return self.session.browser.editor_position();
        }
        let (start, end) = self.source.selection_utf16()?;
        Some(Position {
            start,
            end,
            scroll_y: self.source.scroll_offset().max(0.),
        })
    }

    // Compare the complete UTF-16 range, not just the status bar's caret.
    // Save only after a quiet period, even during continuous trackpad scroll.
    fn checkpoint_position(&mut self) {
        if self.browser.restoring
            || self.git.visible
            || self.top_hidden
            || self.pages.owner.is_some()
            || self.browser.document.is_none()
            || self.source.composing()
        {
            self.browser.pending_position = None;
            return;
        }
        let current = self.editor_position();
        if current == self.session.browser.editor_position() {
            self.browser.pending_position = None;
            return;
        }
        match self.browser.pending_position {
            Some((last, since)) if last == current => {
                if since.elapsed() >= Duration::from_millis(200) {
                    self.remember_files();
                }
            }
            _ => self.browser.pending_position = Some((current, std::time::Instant::now())),
        }
    }

    pub(super) fn refresh_preview_style(&mut self, cx: &mut Context<Self>) {
        if self.preview
            && let Some(format) = self
                .browser
                .document
                .as_ref()
                .and_then(|doc| Format::detect(&doc.path))
            && format != Format::Html
            && (self.browser.preview_error.is_some()
                || self.browser.preview_css.as_ref()
                    != Some(&(cx.global::<fonts::Typography>().0.css() + &theme::css())))
        {
            self.refresh_viewer_style(format, cx);
        }
    }

    // BASIC keeps the preview field's visibility independently of its text.
    // Done retains the query without asking the next preview to show the bar.
    pub(super) fn show_source(&mut self, cx: &mut Context<Self>) {
        if self
            .browser
            .document
            .as_ref()
            .is_some_and(|d| d.viewer.is_some())
        {
            return;
        }
        if self.preview {
            self.cancel_preview();
            self.browser.display = Default::default();
            self.browser.reopen_preview_find = self.shows_document_find();
            self.browser.preview_focus = Default::default();
            self.clear_document_find();
            self.preview = false;
            self.retire_web(cx);
        }
    }

    pub(super) fn reset_document_preview(&mut self, cx: &mut Context<Self>) {
        self.cancel_preview();
        self.browser.display = Default::default();
        self.clear_document_find();
        self.retire_web(cx);
        self.browser.preview_query.clear();
        self.browser.preview_focus = Default::default();
        self.browser.reopen_preview_find = false;
        self.browser.preview_error = None;
        self.preview = false;
    }

    pub(super) fn restore_preview_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.preview && self.file_find_available() && self.browser.reopen_preview_find {
            self.browser.reopen_preview_find = false;
            self.open_search(false, w, cx);
        }
    }

    pub(super) fn poll_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use ghostty_host::titles::{ProjectFocus, project_focus};
        if self.mode.dynamic() || self.mode == Mode::EditTest || projects::monitor_probe(self.mode)
        {
            let closed = self.pages.closed[0] || self.pages.selected.is_some();
            let focus = if self.mode == Mode::Interactive || projects::monitor_probe(self.mode) {
                project_focus(w)
            } else {
                ProjectFocus::Owner
            };
            if closed || self.tools.visible || focus != ProjectFocus::Owner {
                let start = self
                    .browser
                    .paused
                    .get_or_insert_with(std::time::Instant::now);
                if !self.browser.detached
                    && (closed
                        || focus == ProjectFocus::Other
                        || start.elapsed() >= Duration::from_secs(5))
                {
                    self.browser.events = None;
                    self.browser.watch = None;
                    self.browser.detached = true;
                    self.browser.changes.rescan();
                }
                return;
            }
            if self.browser.paused.take().is_some() && self.browser.detached {
                self.browser.detached = false;
                self.browser.events = ghostty_host::events::Events::new(&self.session.root);
                self.browser.pending_refresh = true;
            }
            if self.mode.dynamic() {
                self.checkpoint_position();
            }
        }
        if self.preview
            && !self.git.visible
            && self.browser.document.is_some()
            && !self.browser.rendering_pending
            && self.modal.is_none()
            && let Some(event) = self.web.as_ref().and_then(Pane::preview_event)
        {
            use ghostty_host::PreviewEvent;
            match event {
                PreviewEvent::PictureZoom(percent) => self.picture_zoom_changed(percent, cx),
                PreviewEvent::Link(path) if Format::detect(Path::new(&path)).is_some() => {
                    self.read_file(path.into(), w, cx)
                }
                PreviewEvent::Link(_) => {}
                PreviewEvent::Loaded => {
                    if self.browser.preview_error.take().is_some() {
                        cx.notify();
                    }
                }
                PreviewEvent::Failed(error) => {
                    self.browser.preview_error = Some(error);
                    cx.notify();
                }
            }
        }
        if matches!(self.modal, Some(Modal::FileBusy | Modal::UpdateLinks))
            || self.editor.saving
            || self.browser.loading
            || self.source.composing()
        {
            return;
        }
        if self.git.writing
            || self.git.board.reviewing
            || self.modal.is_some() && self.browser.pending_refresh
        {
            return;
        }
        let changes = &mut self.browser.changes;
        if std::mem::take(&mut self.browser.pending_refresh) {
            changes.rescan();
        }
        if let Some(events) = &self.browser.events {
            match events.take_change() {
                Some(batch) => changes.merge(batch),
                None => {
                    self.browser.events = None;
                    changes.rescan();
                    self.browser.error = Some("递归监听不可用，已切换到已展开目录监听".into());
                    cx.notify();
                }
            }
        }
        if let Some(watch) = &self.browser.watch {
            match watch.changed() {
                Ok(true) if self.browser.events.is_some() => changes.rescan_tree(),
                Ok(true) => changes.rescan(),
                Ok(false) => {}
                Err(error) => {
                    self.browser.watch = None;
                    self.browser.error = Some(format!("文件监听中断：{error}"));
                    cx.notify();
                }
            }
        }
        if !changes.is_empty() || !changes.names().is_empty() {
            self.browser
                .scheduled
                .get_or_insert_with(std::time::Instant::now);
        }
        if self
            .browser
            .scheduled
            .is_some_and(|t| t.elapsed() >= Duration::from_millis(250))
        {
            self.browser.scheduled = None;
            let mut batch = std::mem::take(changes);
            let mut names = batch.take_names();
            if names.is_empty() && batch.directories().is_none() {
                names.rescan();
            }
            self.invalidate_search_index(names, cx);
            if !batch.is_empty() {
                self.quick.invalidate(false);
                self.refresh_example(&batch, cx);
                self.scan_tree(batch, true, cx);
            }
        }
    }

    pub(super) fn apply_disk_read(
        &mut self,
        result: std::io::Result<Document>,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.browser.document.as_ref() else {
            return;
        };
        match result {
            Ok(incoming) if doc.same_baseline(&incoming) => self.browser.external = None,
            Ok(_) if self.unsaved() => self.browser.external = Some(Ok(())),
            Ok(incoming) => {
                let (start, end) = self.source.selection_utf16().unwrap_or_default();
                let y = self.source.scroll_offset();
                let readonly = incoming.viewer.is_some();
                self.source.set_editable(!readonly);
                self.source.load(&incoming.text);
                self.source.restore_position(start, end, y);
                self.clear_edit_checkpoint();
                self.browser.document = Some(incoming);
                if self.preview || readonly {
                    self.render_preview(cx);
                }
                self.browser.external = None;
                self.editor = Editor::default();
                self.schedule_highlight(cx);
            }
            Err(error) => self.browser.external = Some(Err(language::document_error(&error))),
        }
    }

    pub(super) fn refresh_tree(&mut self, cx: &mut Context<Self>) {
        let mut batch = workbench_services::watch::Changes::default();
        batch.rescan();
        self.scan_tree(batch, false, cx);
    }

    fn scan_tree(
        &mut self,
        batch: workbench_services::watch::Changes,
        automatic: bool,
        cx: &mut Context<Self>,
    ) {
        // poll_files leaves events queued during a scan. Coalesce explicit
        // refreshes and expansion changes without losing the latest choices.
        if self.browser.loading {
            self.browser.relist = true;
            return;
        }
        let previous = self.browser.rows.clone();
        let fallback = self.browser.events.is_none();
        let rebind = !batch.is_empty() || fallback || self.browser.watch.is_none();
        self.browser.loading = true;
        let mut expanded = self.browser.expanded.clone();
        let opened = self.browser.document.as_ref().map(|d| d.path.clone());
        let baseline = self
            .browser
            .document
            .as_ref()
            .filter(|doc| batch.affects(&doc.path))
            .map(Document::baseline);
        let filter = self.browser.filter.clone();
        let reading = self.browser.reading;
        let folder = self.git.folder.clone();
        let root = self.session.root.clone();
        cx.spawn(async move |this, cx| {
            let (result, watch, incoming, selection) = cx
                .background_executor()
                .spawn(async move {
                    let monitor = || -> std::io::Result<_> {
                        let mut watch = workbench_services::watch::Watch::new()?;
                        watch.add(&root)?;
                        if let Some(path) = &opened {
                            let full = root.join(path);
                            if let Some(parent) = full.parent()
                                && parent != root
                            {
                                let _ = watch.add(parent);
                            }
                            let _ = watch.add(&full);
                        }
                        if fallback {
                            for path in expanded.iter().take(256) {
                                let _ = watch.add(&root.join(path));
                            }
                        }
                        Ok(watch)
                    };
                    let watch = rebind.then(monitor);
                    let selection =
                        files::surviving_directory(&root, &folder).map(|dir| (folder, dir));
                    let incoming = baseline.map(|before| {
                        let result = before.recheck(&root);
                        (before, result)
                    });
                    (
                        files::refresh_changed(&root, &mut expanded, &previous, &batch).map(
                            |rows| {
                                let visible = files::selection::visible(&rows, &filter);
                                (rows, expanded, filter, visible)
                            },
                        ),
                        watch,
                        incoming,
                        selection,
                    )
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let state = &mut s.browser;
                state.loading = false;
                if std::mem::take(&mut state.relist) {
                    s.refresh_tree(cx);
                    return;
                }
                if (automatic && state.paused.is_some())
                    || state.detached
                    || s.git.writing
                    || s.editor.saving
                    || matches!(s.modal, Some(Modal::FileBusy | Modal::UpdateLinks))
                    || s.source.composing()
                {
                    state.pending_refresh = true;
                    return;
                }
                match watch {
                    None => {}
                    Some(Ok(watch)) => {
                        // Drain the previous queue after arming its replacement
                        // to cover writes racing a folder-only refresh.
                        if state
                            .watch
                            .replace(watch)
                            .is_some_and(|old| old.changed().unwrap_or(true))
                        {
                            state.pending_refresh = true;
                        }
                    }
                    Some(Err(e)) => {
                        state.watch = None;
                        state.error = Some(format!("无法监听项目目录：{e}"));
                    }
                }
                match result {
                    Ok((rows, expanded, filter, visible)) => {
                        state.expanded = expanded;
                        state.rows = rows.into();
                        s.cancel_tree_filter();
                        if s.browser.filter == filter {
                            s.browser.visible = visible;
                            s.reveal_tree_rows();
                        } else {
                            // Never apply offsets from the previous tree to new rows.
                            s.browser.visible.clear();
                            s.filter_tree(cx);
                        }
                    }
                    Err(error) => {
                        state.error = Some(format!("目录读取失败：{error}"));
                        state.expanded = state
                            .rows
                            .iter()
                            .filter(|r| r.expanded)
                            .map(|r| r.path.clone())
                            .collect();
                    }
                }
                if let Some((before, incoming)) = incoming
                    && s.browser.reading == reading
                    && s.browser
                        .document
                        .as_ref()
                        .is_some_and(|doc| before.is_current(doc))
                    && !matches!(s.modal, Some(Modal::FileBusy | Modal::UpdateLinks))
                    && !s.editor.saving
                {
                    match incoming.transpose() {
                        None => s.browser.external = None,
                        Some(changed) => s.apply_disk_read(changed, cx),
                    }
                }
                if let Ok((before, after)) = selection
                    && s.git.folder == before
                    && before != after
                {
                    if s.modal.is_none() && !s.git.board.reviewing {
                        s.git_folder(after, cx);
                    } else {
                        s.browser.pending_refresh = true;
                    }
                }
                s.remember_files();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn reveal_tree_rows(&mut self) {
        let state = &mut self.browser;
        if let Some(path) = state.scroll_document.take()
            && !self.files.locate
            && self.files.reveal.is_none()
            && state.document.as_ref().is_some_and(|doc| doc.path == path)
            && let Some(index) = state
                .visible
                .iter()
                .position(|&i| state.rows[i].path == path)
        {
            self.files
                .scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
        if let Some((target, filter)) = self.files.reveal.take()
            && self.files.selection.anchor.as_ref() == Some(&target)
            && state.filter == filter
        {
            let visible = state
                .visible
                .iter()
                .position(|&i| state.rows[i].path == target);
            let index = if visible.is_none() && !filter.is_empty() {
                state.filter.clear();
                self.filter.set_query(tr("筛选文件"), Some(""));
                state.visible = (0..state.rows.len()).collect();
                state.rows.iter().position(|r| r.path == target)
            } else {
                visible
            };
            if let Some(index) = index {
                self.files
                    .scroll
                    .scroll_to_item(index, ScrollStrategy::Nearest);
            }
        }
        if std::mem::take(&mut self.files.locate)
            && let Some(index) = state
                .visible
                .iter()
                .position(|i| Some(&state.rows[*i].path) == self.files.selection.anchor.as_ref())
        {
            self.files
                .scroll
                .scroll_to_item(index, ScrollStrategy::Center);
        }
    }

    fn cancel_tree_filter(&mut self) {
        if let Some(cancel) = self.browser.filter_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn filter_tree(&mut self, cx: &mut Context<Self>) {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        self.cancel_tree_filter();
        let rows = self.browser.rows.clone();
        let query = self.browser.filter.clone();
        if rows.len() <= 1024 || query.trim().is_empty() {
            self.browser.visible = files::selection::visible(&rows, &query);
            self.reveal_tree_rows();
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.browser.filter_cancel = Some(cancel.clone());
        cx.spawn(async move |this, cx| {
            let job = cancel.clone();
            let snapshot = rows.clone();
            let matched = cx
                .background_executor()
                .spawn(async move {
                    files::selection::visible_until(&snapshot, &query, || {
                        job.load(Ordering::Relaxed)
                    })
                })
                .await;
            if let Some(visible) = matched {
                let _ = this.update(cx, |s, cx| {
                    if !cancel.load(Ordering::Relaxed) && Arc::ptr_eq(&s.browser.rows, &rows) {
                        s.browser.filter_cancel = None;
                        s.browser.visible = visible;
                        s.reveal_tree_rows();
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn clear_filter(&mut self) {
        self.cancel_tree_filter();
        self.filter.set_query(tr("筛选文件"), Some(""));
        self.browser.filter.clear();
        self.browser.visible = (0..self.browser.rows.len()).collect();
    }
    pub(super) fn poll_filter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.browser.filter_open
            && self.modal.is_none()
            && let Some((text, cmd)) = self.filter.query()
        {
            if cmd == 3 {
                self.act(Op::Filter, w, cx);
                return;
            }
            if text != self.browser.filter {
                self.browser.filter = text;
                self.filter_tree(cx);
                cx.notify();
            }
        }
    }
    pub(super) fn select_row(&mut self, row: &Row, w: &mut Window, cx: &mut Context<Self>) {
        if row.folder {
            if !self.browser.expanded.remove(&row.path) {
                self.browser.expanded.insert(row.path.clone());
                self.git_folder(row.path.clone(), cx);
            }
            // Reuse listings of unaffected directories and the open document.
            // New children are still enumerated on first expansion.
            self.scan_tree(Default::default(), false, cx);
            return;
        }
        self.open_visit(Visit::Tab(row.path.clone()), w, cx);
    }

    pub(super) fn read_file(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        self.visit(path, None, w, cx);
    }

    pub(super) fn navigate(
        &mut self,
        direction: Direction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = self.browser.navigation.target(direction) {
            self.visit(target.path.clone(), Some(direction), w, cx);
        }
    }

    pub(super) fn visit(
        &mut self,
        path: PathBuf,
        direction: Option<Direction>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_visit(Visit::Open(path, direction), w, cx);
    }

    fn follow_document(&mut self, visit: &Visit, changed: bool, cx: &mut Context<Self>) {
        let path = visit.path();
        if matches!(visit, Visit::Terminal(_)) {
            self.browser.scroll_document = None;
            self.locate_file(path.into(), cx);
            return;
        }
        if !matches!(visit, Visit::Tab(_)) {
            self.expand_parents(path);
        } else if !changed {
            return;
        }
        self.browser.scroll_document = Some(path.into());
        self.refresh_tree(cx);
    }

    pub(super) fn open_visit(&mut self, visit: Visit, w: &mut Window, cx: &mut Context<Self>) {
        if !self
            .browser
            .document
            .as_ref()
            .is_some_and(|doc| doc.path == visit.path())
        {
            self.visit_result(visit, w, cx);
            return;
        }
        self.browser.failure = None;
        if let Some(hit) = visit.hit().filter(|_| {
            self.browser
                .document
                .as_ref()
                .is_some_and(|d| d.viewer.is_none())
        }) {
            let Some(text) = self.source.text() else {
                return;
            };
            let (at, len) = hit.selection(&text);
            self.jump_in_source(at, len, cx);
            self.source.view.focus_handle(cx).focus(w, cx);
        } else {
            self.browser.reading += 1;
            if let Some(direction) = visit.direction() {
                let origin = self.source_location();
                let at =
                    self.browser
                        .navigation
                        .visit(visit.path().into(), origin, Some(direction));
                if let Some(at) = at.filter(|_| {
                    self.browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.viewer.is_none())
                }) {
                    self.show_source(cx);
                    self.source.restore_position(at.start, at.end, at.scroll_y);
                    self.source.view.focus_handle(cx).focus(w, cx);
                } else {
                    self.act(Op::Preview(true), w, cx);
                }
            }
        }
        self.follow_document(&visit, false, cx);
        self.remember_files();
        cx.notify();
    }

    fn source_location(&self) -> Option<Location> {
        let previous = self.browser.document.as_ref()?;
        Some(Location {
            path: previous.path.clone(),
            position: self.editor_position(),
        })
    }
    pub(super) fn jump_in_source(&mut self, at: usize, len: usize, cx: &mut Context<Self>) {
        if let Some(origin) = self.source_location() {
            self.browser
                .navigation
                .jump(origin, at, at.saturating_add(len));
        }
        self.show_source(cx);
        self.browser.reading += 1;
        self.browser.failure = None;
        self.source.reveal(at, len);
        self.remember_files();
    }
    pub(super) fn visit_result(&mut self, visit: Visit, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.visible {
            self.clear_document_find();
            self.git.hide();
        }

        self.browser.reading += 1;
        let id = self.browser.reading;
        self.browser.failure = None;
        let path = visit.path().to_owned();
        let slot = self.session.editor_slot(&path);
        let direction = visit.direction();
        let root = self.session.root.clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    Opened::read(&root, &path, slot).map_err(|e| (e.kind(), e.to_string()))
                })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                if s.browser.reading != id {
                    return;
                }
                let restoring = std::mem::take(&mut s.browser.restoring);
                match result {
                    Ok(Opened { doc, recovered, external, damaged }) => {
                        if s.modal.is_some() && !restoring {
                            return;
                        }
                        if s.guard_edit(Intent::Visit(visit.clone()), w, cx) {
                            return;
                        }
                        let origin = s.source_location();
                        if origin.as_ref().is_none_or(|previous| previous.path != doc.path)
                            || s.browser.document.as_ref().is_some_and(|d| d.viewer.is_some()) {
                            s.reset_document_preview(cx);
                        } else if s.preview {
                            s.show_source(cx);
                        } else {
                            s.clear_document_find();
                        }
                        s.browser.preview_error = None;
                        let position =
                            s.browser
                                .navigation
                                .visit(doc.path.clone(), origin, direction);
                        if let Some(i) = s
                            .browser
                            .navigation
                            .tabs()
                            .iter()
                            .position(|p| p == &doc.path)
                        {
                            s.browser.tabs_scroll.scroll_to_item(i);
                        }
                        // ProjectTextEditor leaves the first selection to AppKit unless
                        // the workspace supplies an explicit location to reveal.
                        let initial = recovered.is_none() && restoring && position.is_none() && visit.hit().is_none()
                            && Format::detect(&doc.path).is_none();
                        let text = recovered.as_ref().map_or(doc.text.as_str(), |(_, text)| text);
                        let hit = visit.hit().map(|hit| hit.selection(text));
                        if initial {
                            s.source.load_initial_source(text);
                        } else {
                            s.source.load(text);
                        }
                        let readonly = doc.viewer.is_some();
                        s.source.set_editable(!readonly);
                        s.editor = Editor::default();
                        if let Some((slot, _)) = recovered {
                            s.attach_recovered_edit(slot);
                        } else if damaged {
                            s.notice = tr("无法读取编辑恢复记录，原件已保留。").into();
                        }
                        if !initial {
                            let at = position.unwrap_or_default();
                            s.source.restore_position(at.start, at.end, at.scroll_y);
                        }
                        s.git_folder(doc.path.parent().unwrap_or(Path::new("")).into(), cx);
                        s.browser.document = Some(doc);
                        s.schedule_highlight(cx);
                        if let Some((start, len)) = hit.filter(|_| !readonly) {
                            s.source.reveal(start, len);
                        } else if readonly || position.is_none() && !s.editor.dirty {
                            if Format::detect(visit.path()).is_some() {
                                s.ensure_web(w, cx);
                            }
                            s.render_preview(cx);
                        }
                        s.browser.external = external;
                        s.follow_document(&visit, true, cx);
                        s.browser.error = None;
                        s.remember_files();
                        if !restoring && !s.top_hidden && s.modal.is_none() {
                            s.doc().view.focus_handle(cx).focus(w, cx);
                            s.restore_preview_find(w, cx);
                        }
                    }
                    Err((std::io::ErrorKind::NotFound, error)) if direction.is_some() => {
                        if let Some(direction) = direction {
                            s.browser.navigation.skip(direction);
                            s.browser.error = Some(error);
                            s.navigate(direction, w, cx);
                        }
                    }
                    Err((_, error)) => {
                        s.browser.failure = Some((id, visit.path().into(), error));
                        #[cfg(debug_assertions)]
                        let failed_at=std::time::Instant::now();
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs(5)).await;
                            let _ = this.update(cx, |s, cx| {
                                if s.browser.failure.as_ref().is_some_and(|f| f.0 == id) {
                                    #[cfg(debug_assertions)]
                                    if s.mode == Mode::Files {
                                        let elapsed=failed_at.elapsed();
                                        assert!(elapsed>=Duration::from_millis(4950));
                                        eprintln!("Files failure dismissed=true id={id} elapsed={elapsed:?}");
                                    }
                                    s.browser.failure = None;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(debug_assertions)]
    pub(super) fn check_open_failure(
        &mut self,
        stage: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let visible = self
            .browser
            .failure
            .as_ref()
            .is_some_and(|f| f.1 == Path::new("源代码/binary"));
        match stage {
            0 if visible => {
                assert!(self.unsaved() && self.browser.error.is_none());
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], c"open-failure");
                true
            }
            1 if !visible && !self.engine.fixture_pending() => {
                assert_eq!(self.source.text().as_deref(), Some("保留草稿😀"));
                self.read_file("源代码/binary".into(), w, cx);
                true
            }
            2 if visible => {
                crate::fixture::control("dismiss-open-failure", w, cx);
                true
            }
            3 if !visible => {
                assert!(self.unsaved() && self.source.text().as_deref() == Some("保留草稿😀"));
                eprintln!("Files failure manual=true draft=true");
                self.read_file("源代码/binary".into(), w, cx);
                true
            }
            4 => visible,
            _ => false,
        }
    }

    pub(super) fn open_failure(&self, cx: &Context<Self>) -> Option<Div> {
        let (id, file, reason) = self.browser.failure.as_ref()?;
        let id = *id;
        let ink = u32::from(theme::foreground(INK)) >> 8;
        let toast = div()
            .id("open-failure")
            .max_w_full()
            .min_w_0()
            .occlude()
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(10.))
            .rounded(px(7.))
            .border_1()
            .border_color(theme::rule())
            .bg(rgb(chrome::base()))
            .text_color(theme::foreground(INK))
            .child(chrome::icon("exclamationmark.triangle", ink, 14))
            .child(
                div()
                    .id("open-failure-message")
                    .tooltip(finder::path_help(
                        self.session.root.join(file).display().to_string(),
                    ))
                    .min_w_0()
                    .line_clamp(3)
                    .child(format!("{} — {reason}", projects::name(file))),
            )
            .child(
                div()
                    .control_id("dismiss-open-failure")
                    .role(Role::Button)
                    .aria_label(tr("关闭"))
                    .cursor_pointer()
                    .flex_none()
                    .tooltip(finder::help("关闭"))
                    .child(chrome::icon("xmark", ink, 12))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if s.browser.failure.as_ref().is_some_and(|f| f.0 == id) {
                            s.browser.failure = None;
                            cx.notify();
                        }
                    })),
            );
        Some(
            div()
                .absolute()
                .bottom(px(12.))
                .left(px(12.))
                .right(px(12.))
                .flex()
                .child(toast),
        )
    }
    pub(super) fn real_tree(&self, width: f32, cx: &Context<Self>) -> Div {
        let busy = self.modal == Some(Modal::FileBusy);
        let points = fonts::tree_size(cx);
        let folder = (f32::from(points) * 1.35).floor();
        let side = (f32::from(points) * 1.16).round().max(16.);
        let slots = 4. + u8::from(!self.files.pinned.is_empty()) as f32 + u8::from(busy) as f32;
        let side = side.min(((width - 16. - folder) / slots - 1.).max(12.));
        let gap = ((width - 16. - folder - slots * side) / slots).clamp(1., 7.);
        let label = tr("文件树");
        let show_title = width
            >= 16. + folder + 6. + ghostty_host::tree_title_width(label) + slots * (side + gap);
        let control = |id, symbol, op: Op, enabled: bool| {
            div()
                .id(id)
                .flex_none()
                .size(px(side))
                .flex()
                .items_center()
                .justify_center()
                .opacity(if enabled { 1. } else { 0.42 })
                .child(
                    chrome::icon(symbol, chrome::muted(), points.saturating_sub(1)).size(px(side)),
                )
                .tooltip(finder::help(match op {
                    Op::Locate => "定位当前文件",
                    Op::Pins if language::english_enabled() => "Pinned files",
                    Op::Pins => "固定文件",
                    Op::ClearTreeFilter => "清除",
                    Op::FileMenu => "文件操作",
                    Op::RefreshTree => "刷新文件树",
                    _ => "筛选文件",
                }))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |s, _, w, cx| s.act(op, w, cx)))
                })
        };
        let frames = self.files.tree_bar.clone();
        let mut tree = fonts::apply(Self::panel(), cx, 2)
            .line_height(px(ghostty_host::workspace_line_height(true)))
            .w(px(width))
            .flex_none()
            .h_full()
            .track_focus(&self.tree_focus)
            .on_children_prepainted(move |children, _, _| {
                if let Some(bar) = children.first() {
                    frames.set(*bar);
                }
            })
            .on_action(cx.listener(|s, _: &menu::SelectText, w, cx| s.tree_edit(None, w, cx)))
            .on_action(cx.listener(|s, _: &menu::CopyText, w, cx| {
                s.tree_edit(Some(file_menu::Action::Copy), w, cx)
            }))
            .on_action(cx.listener(|s, _: &menu::CutText, w, cx| {
                s.tree_edit(Some(file_menu::Action::Cut), w, cx)
            }))
            .on_action(cx.listener(|s, _: &menu::PasteText, w, cx| {
                s.tree_edit(Some(file_menu::Action::Paste), w, cx)
            }))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| s.tree_key(e, w, cx)))
            .child(
                Self::bar()
                    .h(px(36f32.max(ghostty_host::workspace_line_height(true))))
                    .gap(px(gap))
                    .id("tree-root")
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .id("select-project-root")
                            .tooltip(finder::path_help(self.session.root.display().to_string()))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .on_click(cx.listener(|s, _, w, cx| {
                                s.files.selection = Default::default();
                                s.git_folder(PathBuf::new(), cx);
                                s.tree_focus.focus(w, cx);
                                cx.notify()
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|s, _: &MouseDownEvent, w, cx| {
                                    s.tree_menu(PathBuf::new(), true, w, cx);
                                }),
                            )
                            .child(
                                chrome::icon("folder.fill", chrome::selection(), points)
                                    .size(px(folder)),
                            )
                            .when(show_title, |d| {
                                d.font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(chrome::muted()))
                                    .child(label)
                            }),
                    )
                    .child(control(
                        "locate",
                        "scope",
                        Op::Locate,
                        self.browser.document.is_some(),
                    ))
                    .when(!self.files.pinned.is_empty(), |d| {
                        d.child(control("pins", "pin", Op::Pins, true))
                    })
                    .when(busy, |d| {
                        d.child(
                            div()
                                .id("busy-files")
                                .flex_none()
                                .tooltip(finder::help("正在处理文件"))
                                .child(tools::task_progress(cx.reduce_motion())),
                        )
                    })
                    .child(control(
                        "files-menu",
                        "ellipsis.circle",
                        Op::FileMenu,
                        self.tree_available(),
                    ))
                    .child(control(
                        "refresh-tree",
                        "arrow.clockwise",
                        Op::RefreshTree,
                        true,
                    ))
                    .child(control("filter-tree", "magnifyingglass", Op::Filter, true)),
            );
        if self.browser.filter_open || !self.browser.filter.is_empty() {
            // GPUI cuts an opening in its own pass for the native input.
            // Blend once, then give both surfaces the same opaque sRGB value.
            let fill =
                u32::from(theme::surface(PANEL).blend(theme::foreground(INK).opacity(0.065))) >> 8;
            self.filter.message_background(fill);
            tree = tree.child(
                div()
                    .mx(px(8.))
                    .mb(px(7.))
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap(px(7.))
                    .rounded(px(6.))
                    .bg(rgb(fill))
                    .px(px(8.))
                    .py(px(5.))
                    .child(chrome::icon(
                        "line.3.horizontal.decrease",
                        chrome::muted(),
                        points,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .h(px(fonts::row_height(cx) - 4.))
                            .child(self.filter.view.clone()),
                    )
                    .when(!self.browser.filter.is_empty(), |d| {
                        d.child(control(
                            "clear-tree-filter",
                            "xmark.circle.fill",
                            Op::ClearTreeFilter,
                            true,
                        ))
                    }),
            );
        }
        if self.browser.visible.is_empty() {
            return tree.when(!self.browser.filter.trim().is_empty(), |d| {
                d.child(
                    div()
                        .p(px(14.))
                        .text_color(theme::foreground(DIM))
                        .child(tr("展开的文件夹中没有匹配项")),
                )
            });
        }
        tree.child(
            uniform_list(
                "tree",
                self.browser.visible.len(),
                cx.processor(move |s, range: Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            let row = s.browser.rows.get(*s.browser.visible.get(i)?)?.clone();
                            let selected = s.files.selection.items.contains(&row.path);
                            let opened = s
                                .browser
                                .document
                                .as_ref()
                                .is_some_and(|doc| doc.path == row.path);
                            let item = row.clone();
                            let dragged = relocate::DragFile {
                                root: s.session.root.clone(),
                                path: row.path.clone(),
                            };
                            let indent = (row.depth as f32 * 13.).min(width * 0.40);
                            let (label, tint) = appearance::label(
                                &cx.global::<appearance::Palette>().0,
                                projects::name(&row.path),
                                row.folder,
                            );
                            let symbol = if row.folder {
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .child(
                                        div().w(px(9.)).flex().justify_center().child(
                                            chrome::icon(
                                                if row.expanded {
                                                    "chevron.down"
                                                } else {
                                                    "chevron.right"
                                                },
                                                chrome::muted(),
                                                9,
                                            )
                                            .size(px(9.)),
                                        ),
                                    )
                                    .child(
                                        chrome::icon(
                                            "folder",
                                            tint.unwrap_or(chrome::muted()),
                                            points,
                                        )
                                        .size(px(folder)),
                                    )
                            } else {
                                div()
                                    .w(px(18.))
                                    .flex_none()
                                    .font_family("Menlo")
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(10.))
                                    .text_center()
                                    .whitespace_nowrap()
                                    .text_color(
                                        tint.map(rgb)
                                            .unwrap_or_else(|| theme::foreground(0x91baff)),
                                    )
                                    .child(mark(&row.path))
                            };
                            Some(
                                div()
                                    .id(("entry", i))
                                    .tooltip(finder::path_help(row.path.display().to_string()))
                                    .when(!row.folder && s.tree_available(), |d| {
                                        d.on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                                s.start_tree_drag(dragged.clone(), e.position, cx)
                                            }),
                                        )
                                    })
                                    .flex()
                                    .w(px((width - 16.).max(1.)))
                                    .map(|d| fonts::apply(d, cx, 2))
                                    .h(px(fonts::row_height(cx)))
                                    .items_center()
                                    .gap(px(7.))
                                    .mx(px(8.))
                                    .pl(px(indent + 6.))
                                    .pr(px(6.))
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .relative()
                                    .when(selected || opened, |d| {
                                        d.bg(rgba(chrome::selection() << 8 | 38))
                                    })
                                    .when(opened, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .left_0()
                                                .top(px(3.))
                                                .bottom(px(3.))
                                                .w(px(2.))
                                                .rounded_full()
                                                .bg(rgb(chrome::selection())),
                                        )
                                    })
                                    .child(symbol)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_ellipsis_middle()
                                            .child(label),
                                    )
                                    .when_some(s.quick.tree_mark(&row.path), |d, m| {
                                        let ink = match m {
                                            'A' | '?' => rgb(s.git_added()),
                                            'D' | 'U' => s.git_removed(),
                                            'M' => rgb(s.engine.modified_color()),
                                            _ => theme::foreground(DIM),
                                        };
                                        let help = match m {
                                            'A' => "已加入 Git",
                                            'C' => "已复制",
                                            'D' => "已从 Git 删除",
                                            'M' => "已修改",
                                            'R' => "已重命名",
                                            'T' => "文件类型已改变",
                                            'U' => "合并冲突",
                                            _ => "未跟踪",
                                        };
                                        d.child(
                                            div()
                                                .id(("tree-status", i))
                                                .tooltip(finder::help(help))
                                                .w(px(14.))
                                                .text_center()
                                                .flex_none()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(ink)
                                                .child(m.to_string()),
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |s, _: &MouseDownEvent, w, cx| {
                                            s.tree_menu(item.path.clone(), item.folder, w, cx);
                                        }),
                                    )
                                    .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                        if !s.tree_available() {
                                            return;
                                        }
                                        s.tree_focus.focus(w, cx);
                                        let m = e.modifiers();
                                        if s.files.selection.click(
                                            &s.browser.rows,
                                            &s.browser.visible,
                                            &row.path,
                                            m.platform,
                                            m.shift,
                                        ) {
                                            s.select_row(&row, w, cx);
                                        }
                                        cx.notify();
                                    })),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.files.scroll)
            .py(px(8.))
            .flex_1()
            .min_h_0(),
        )
    }

    fn document_error(&self) -> Option<Div> {
        self.browser
            .error
            .as_ref()
            .or(self.browser.preview_error.as_ref().filter(|_| self.preview))
            .map(|message| {
                div()
                    .flex_none()
                    .w_full()
                    .p(px(8.))
                    .text_color(theme::foreground(if chrome::dark() {
                        0xff453a
                    } else {
                        0xff3b30
                    }))
                    .child(message.clone())
            })
    }
    pub(super) fn real_document(&self, available: f32, w: &Window, cx: &Context<Self>) -> Div {
        let panel = Self::panel().flex_1().h_full();
        let interface_size = cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13);
        let control = |id: &'static str, symbol, op: Op, enabled: bool| {
            let navigation = matches!(op, Op::Navigate(_));
            // Reserve the symbol's advance independently of its height.
            let width = if navigation {
                (f32::from(interface_size) * 1.5).round() / 2.
            } else {
                f32::from(interface_size) + 2.
            };
            let height = f32::from(interface_size) + 4.;
            div()
                .id(id)
                .w(px(width))
                .h(px(height))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .opacity(if enabled { 1. } else { 0.4 })
                .child(
                    chrome::icon(symbol, chrome::muted(), interface_size)
                        .w(px(width))
                        .h(px(height)),
                )
                .tooltip(finder::help(match id {
                    "back" => "后退",
                    "forward" => "前进",
                    "reload" => "重新加载文件",
                    "save" => "保存（按住 ⌥ 点击可另存副本）",
                    _ => "在文档中查找（⌘F）",
                }))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                            if id == "save" && e.modifiers().alt {
                                s.choose_draft_copy(cx);
                            } else {
                                s.act(op, w, cx);
                            }
                        }))
                })
        };
        let ready = !self.git.writing && !self.editor.saving;
        let nav = |d: Div| {
            d.child(control(
                "back",
                "chevron.left",
                Op::Navigate(Direction::Back),
                ready && self.browser.navigation.target(Direction::Back).is_some(),
            ))
            .child(control(
                "forward",
                "chevron.right",
                Op::Navigate(Direction::Forward),
                ready && self.browser.navigation.target(Direction::Forward).is_some(),
            ))
        };
        let project = projects::name(&self.session.root);
        let Some(doc) = &self.browser.document else {
            let recent = self.browser.navigation.recent();
            let card = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .w_full()
                .max_w(px(430.))
                .child(nav(div()
                    .flex()
                    .gap(px(9.))
                    .items_center()
                    .child(chrome::icon("folder", 0x0a84ff, 13))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(project),
                    )))
                .child(
                    div()
                        .id("empty-search")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .p(px(10.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .bg(rgba(if chrome::dark() {
                            0xffffff12
                        } else {
                            0x00000012
                        }))
                        .child(chrome::icon("magnifyingglass", chrome::muted(), 13))
                        .child(div().flex_1().child(crate::tr("搜索项目")))
                        .child(
                            fonts::caption(div(), cx)
                                .text_color(theme::foreground(DIM))
                                .child("⇧ ⇧"),
                        )
                        .on_click(cx.listener(|s, _, w, cx| s.act(Op::Finder, w, cx))),
                )
                .when(recent.is_empty(), |d| {
                    d.child(
                        div()
                            .text_color(theme::foreground(DIM))
                            .child(crate::tr("请选择文本文件")),
                    )
                })
                .when(!recent.is_empty(), |d| {
                    d.child(
                        fonts::caption(div(), cx)
                            .text_color(theme::foreground(DIM))
                            .child(crate::tr("最近文件")),
                    )
                })
                .children(recent.iter().take(4).enumerate().map(|(i, path)| {
                    let file = path.clone();
                    div()
                        .id(("recent-doc", i))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .child(chrome::icon("doc.text", chrome::muted(), 12))
                        .child(div().truncate().child(projects::name(path)))
                        .child(div().flex_1())
                        .child(
                            fonts::caption(div(), cx)
                                .truncate()
                                .text_color(theme::foreground(DIM))
                                .child(
                                    path.parent().unwrap_or(Path::new("")).display().to_string(),
                                ),
                        )
                        .on_click(cx.listener(move |s, _, w, cx| s.read_file(file.clone(), w, cx)))
                }));
            return panel
                .when_some(self.document_error(), |d, e| d.child(e))
                .child(
                    div()
                        .id("empty-editor")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(22.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(card.flex_none()),
                );
        };
        let tab_height = (interface_size as f32 + 13.).max(36.);
        let close_size = (interface_size.saturating_sub(2).max(8) as f32 * 0.8).round() as u8;
        let mut tabs = div()
            .id("editor-tabs")
            .flex_1()
            .min_w_0()
            .track_scroll(&self.browser.tabs_scroll)
            .map(|d| fonts::apply(d, cx, 0))
            .flex()
            .items_center()
            .h(px(tab_height))
            .px(px(5.))
            .gap(px(4.))
            .overflow_x_scroll();
        for (i, path) in self.browser.navigation.tabs().iter().enumerate() {
            let selected = doc.path == *path;
            let open = path.clone();
            let close = path.clone();
            let menu = path.clone();
            let (label, tint) = appearance::label(
                &cx.global::<appearance::Palette>().0,
                projects::name(path),
                false,
            );
            tabs = tabs.child(
                div()
                    .id(("tab", i))
                    .tooltip(finder::path_help(path.display().to_string()))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h_full()
                    .px(px(7.))
                    .gap(px(5.))
                    .relative()
                    .when(selected, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .w_full()
                                .h(px(2.))
                                .bg(rgb(chrome::selection())),
                        )
                    })
                    .text_color(theme::foreground(if selected { INK } else { DIM }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, _: &MouseDownEvent, w, cx| {
                            s.editor_menu(menu.clone(), w, cx)
                        }),
                    )
                    .child(
                        div()
                            .control_row("tab-open", i)
                            .role(Role::Button)
                            .aria_label(projects::name(path))
                            .aria_selected(selected)
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .max_w(px(184.))
                            .cursor_pointer()
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_family("Menlo")
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_nowrap()
                                    .w(px(18.))
                                    .text_center()
                                    .text_color(
                                        tint.map(rgb)
                                            .unwrap_or_else(|| theme::foreground(0x91baff)),
                                    )
                                    .child(mark(path)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .child(label),
                            )
                            .when(selected && self.editor.dirty, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .size(px(5.))
                                        .rounded_full()
                                        .bg(theme::foreground(INK)),
                                )
                            })
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.open_visit(Visit::Tab(open.clone()), w, cx);
                            })),
                    )
                    .child(
                        div()
                            .id(("tab-close", i))
                            .role(Role::Button)
                            .aria_label(tr("关闭文件标签"))
                            .tooltip(finder::help("关闭文件标签"))
                            .py(px(4.))
                            .rounded(px(4.))
                            .child(
                                chrome::icon(
                                    "xmark",
                                    if selected { INK } else { chrome::muted() },
                                    close_size,
                                )
                                .size(px(close_size as f32)),
                            )
                            .when(!ready, |d| d.opacity(0.4))
                            .when(ready, |d| {
                                d.cursor_pointer()
                                    .hover(|d| d.bg(theme::surface(0x444954)))
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.close_tabs(&close, Scope::Single, w, cx)
                                    }))
                            }),
                    ),
            );
        }
        let header = Self::bar()
            .h(px(tab_height))
            .bg(theme::surface(0x242831))
            .border_b_0()
            .relative()
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .h(px(1.))
                    .bg(theme::rule()),
            )
            .gap(px(10.))
            .pl_0()
            .pr(px(12.))
            .child(tabs)
            .child(control("reload", "arrow.clockwise", Op::Reload, ready))
            .when(self.editor.dirty, |d| {
                d.child(
                    div()
                        .id("review")
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(px(26.))
                        .tooltip(finder::help("将未保存的编辑与磁盘文件对比"))
                        .map(|d| {
                            let label = tr("查看改动…");
                            let width = ghostty_host::titles::popover::title_width(label);
                            // Preserve a visible tab and both 17pt controls.
                            if available >= width + 17. * 2. + 10. * 3. + 12. + 82. {
                                d.child(label)
                            } else {
                                d.child(chrome::icon(
                                    "doc.text.magnifyingglass",
                                    chrome::muted(),
                                    12,
                                ))
                            }
                        })
                        .when(!ready, |d| d.opacity(0.4))
                        .when(ready, |d| {
                            d.cursor_pointer()
                                .on_click(cx.listener(|s, _, w, cx| s.act(Op::Review, w, cx)))
                        }),
                )
            })
            .when(doc.viewer.is_none(), |d| {
                d.child(control(
                    "save",
                    "square.and.arrow.down",
                    Op::Save,
                    ready && self.editor.dirty && !self.source.composing(),
                ))
            });
        let mode = |id, label, preview| {
            let selected = self.preview == preview;
            div()
                .control_id(id)
                .role(Role::Button)
                .aria_label(tr(label))
                .aria_selected(selected)
                .flex_none()
                .py(px(5.))
                .cursor_pointer()
                .text_color(rgb(if selected {
                    chrome::selection()
                } else {
                    chrome::muted()
                }))
                .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(tr(label))
                .on_click(cx.listener(move |s, _, w, cx| s.act(Op::Preview(preview), w, cx)))
        };
        let tools = nav(Self::bar()
            .h(px(31.))
            .gap(px(10.))
            .px(px(10.))
            .bg(theme::surface(PANEL)))
        .child(
            fonts::caption(div(), cx)
                .flex_1()
                .text_color(theme::foreground(DIM))
                .truncate()
                .text_ellipsis_middle()
                .min_w_0()
                .id("document-path")
                .tooltip(finder::path_help(
                    self.session.root.join(&doc.path).display().to_string(),
                ))
                .child(format!(
                    "{project}  ›  {}",
                    doc.path.display().to_string().replace('/', "  ›  ")
                )),
        )
        .when(
            doc.viewer.is_none() && Format::detect(&doc.path).is_some(),
            |d| {
                d.child(mode("preview", "预览", true))
                    .child(mode("source", "源码", false))
            },
        )
        .when(Format::detect(&doc.path) == Some(Format::Html), |d| {
            let path = self.session.root.join(&doc.path);
            d.child(
                div()
                    .id("html-chrome")
                    .tooltip(finder::help("在 Google Chrome 中打开已保存的 HTML 文件"))
                    .cursor_pointer()
                    .child(chrome::icon("arrow.up.forward.app", chrome::muted(), 12))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !s
                            .engine
                            .file_action(&path, ghostty_host::FileAction::Chrome)
                        {
                            s.browser.error =
                                Some("无法在 Google Chrome 中打开已保存的 HTML 文件".into());
                            cx.notify();
                        }
                    })),
            )
        })
        .when(self.picture_preview(), |d| {
            d.child(self.zoom_controls(available, cx))
        })
        .when(!self.picture_preview(), |d| {
            d.child(control(
                "source-find",
                "magnifyingglass",
                Op::FindDocument,
                true,
            ))
        });
        panel
            .child(header)
            .child(tools)
            .when(self.shows_document_find(), |d| {
                d.child(self.document_find(w, cx))
            })
            .when_some(self.browser.external.as_ref(), |panel, external| {
                let message = match external {
                    Ok(()) => tr("磁盘上的文件已更改，编辑器中的文字仍保留。").into(),
                    Err(reason) => tr("无法读取磁盘文件。{}").replace("{}", reason),
                };
                panel.child(
                    Self::bar()
                        .h_auto()
                        .py(px(8.))
                        .gap(px(8.))
                        .bg(theme::surface(PANEL))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(theme::foreground(DIM))
                                .child(message),
                        )
                        .when(external.is_ok(), |d| {
                            d.child(self.button("compare", "对比…", false, Op::Compare, cx))
                        })
                        .child(self.button("disk-reload", "重新加载", false, Op::Reload, cx)),
                )
            })
            .when_some(self.document_error(), |d, e| d.child(e))
            .when(
                workbench_services::syntax::environment::is_environment(&doc.path),
                |d| d.child(self.environment_panel(cx)),
            )
            .child(div().flex_1().min_h_0().child(self.doc().view.clone()))
            .when_some(self.table_bar(cx), |d, tabs| d.child(tabs))
            .child(div().flex_none().h(px(1.)).bg(theme::rule()))
            .child(
                div()
                    .h(px((interface_size as f32 + 8.).max(26.)))
                    .flex_none()
                    .bg(theme::foreground(INK).opacity(0.04))
                    .px(px(9.))
                    .map(|d| fonts::caption(d, cx))
                    .text_color(theme::foreground(DIM))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .overflow_hidden()
                    .when(!self.preview && self.file_git.file.is_some(), |d| {
                        d.child(self.file_tools(cx))
                    })
                    .child(div().flex_1().min_w(px(4.)))
                    .when(
                        !self.preview
                            && workbench_services::syntax::Syntax::detect(&doc.path)
                                .is_some_and(workbench_services::syntax::Syntax::has_symbols),
                        |d| d.child(self.symbol_button(cx)),
                    )
                    .when(!self.preview, |d| {
                        let [row, col] = self.editor.caret.map(|v| v.max(1));
                        d.child(div().flex_none().whitespace_nowrap().child(
                            if language::english_enabled() {
                                format!("Ln {row}, Col {col}")
                            } else {
                                format!("第 {row} 行，第 {col} 列")
                            },
                        ))
                    })
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .child(language(&doc.path)),
                    )
                    .when(doc.viewer.is_none(), |d| {
                        d.child(div().flex_none().whitespace_nowrap().child("· UTF-8"))
                    })
                    .when_some(self.viewer_status(), |d, status| {
                        d.child(format!("· {status}"))
                    })
                    .when(doc.viewer.is_some(), |d| d.child(tr("只读"))),
            )
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn check_files(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let file = Path::new("源代码/例子.txt");
        if self.mode == Mode::RestoreFiles {
            let draft = std::env::var("WB_DRAFT_RESTORE").ok();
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
                if let Some(case) = draft.as_deref() {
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
                if case == "conflict" {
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
                #[cfg(debug_assertions)]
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
            #[cfg(debug_assertions)]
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

impl Workbench {
    pub(super) fn close_tabs(
        &mut self,
        path: &Path,
        scope: Scope,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = &self.browser.document else {
            return;
        };
        let active = doc.path.clone();
        let tabs = self.browser.navigation.tabs();
        let target = tabs.iter().position(|p| p == path);
        let selected = tabs.iter().position(|p| p == &active);
        let removes = match scope {
            Scope::Single => selected == target,
            Scope::Others => selected != target,
            Scope::Left => selected < target,
            Scope::Right => selected > target,
            Scope::All => true,
        };
        if removes && self.guard_edit(Intent::CloseTabs(path.to_owned(), scope), w, cx) {
            return;
        }
        self.browser.reading += 1;
        let next = self.browser.navigation.close(path, scope, &active);
        if next.as_ref() != Some(&active) {
            self.reset_document_preview(cx);
            self.browser.document = None;
            self.browser.external = None;
            self.refresh_tree(cx);
            self.source.load("");
            self.schedule_highlight(cx);
            self.browser.error = None;
            if let Some(next) = next {
                self.open_visit(Visit::Tab(next), w, cx);
            } else {
                self.remember_files();
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
            }
        }
        cx.notify();
    }
}
