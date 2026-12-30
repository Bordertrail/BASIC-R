#[cfg(debug_assertions)]
mod leave_probe;
#[cfg(debug_assertions)]
mod list_probe;
mod navigation;
mod pages;
#[cfg(debug_assertions)]
mod restore_probe;
use navigation::{GitListElement, Navigation, navigate};
mod changes;
mod review_host;

// Keep the sheet size tied to its actual wrapping after font and content
// changes. On a small screen the form itself remains scrollable.
fn fitting_form(card: Div) -> impl IntoElement {
    div()
        .flex_1()
        .min_h_0()
        .on_children_prepainted(|frames, w, cx| {
            let Some(card) = frames.first() else { return };
            let current = w.viewport_size();
            let limit = w
                .display(cx)
                .map(|screen| screen.visible_bounds().size.height - px(64.))
                .unwrap_or(px(620.));
            let height = px(card.size.height.as_f32().ceil()).min(limit);
            // AppKit can round the visible sheet to an even point size.
            if height > px(72.) && (current.height - height).abs() >= px(2.) {
                w.resize(size(current.width, height));
            }
        })
        .id("git-form-contents")
        .overflow_y_scroll()
        .child(card)
}

mod round;
pub(crate) use round::{Round, RoundOp};
mod quick;
pub(crate) use quick::Quick;
#[cfg(debug_assertions)]
pub(crate) use quick::parents;
mod board;
mod picker;
use picker::Pick;
mod file;
pub(crate) use file::FileTools;
mod sync;
use sync::Review;
pub(crate) use sync::{Sync, SyncOp};
mod conflict;
mod conflict_layout;
mod worktrees;
pub(crate) use conflict::{ConflictOp, ConflictSheet};
mod layout;
mod refs;
pub(crate) use refs::RefOp;
mod returning;
pub(crate) use board::{BranchOp, SwitchRequest};
mod history;
mod leave;
pub(crate) use history::{Page, RevisionAction};
pub(crate) use leave::TreeRequest;
mod draft;
use draft::AfterSave;
pub(crate) use draft::Draft;
mod actions;
mod amend;
use super::*;
pub(crate) use actions::Action;
use std::sync::Arc;
use workbench_services::git::{Preview, Repository, file::ReadToken};

pub(super) const PANE_SPACING: f32 = 7.;
pub(super) struct Git {
    pages: pages::Menu,
    error_label: selectable::Label,
    picker: Option<picker::Popup>,
    anchors: picker::Anchors,
    displayed: std::sync::Weak<workbench_services::git::Refresh>,
    pub folder: PathBuf,
    loaded_root: Option<PathBuf>,
    drafts: std::collections::HashMap<PathBuf, String>,
    pub returning: returning::Returning,
    pub trees: worktrees::Trees,
    pub split: layout::Split,
    pub refs: refs::Refs,
    pub board: board::Board,
    pub page: Page,
    pub timeline: history::Timeline,
    pub amend: amend::Sheet,
    pub visible: bool,
    pub view: Pane,
    pub theirs: Pane,
    pub(crate) reviews: review_host::Host,
    pub message: Pane,
    change_scroll: UniformListScrollHandle,
    pub has_message: bool,
    pub height: f32,
    pub hunk: Option<usize>,
    pub repo: Option<Arc<Repository>>,
    pub preview: Option<Arc<Preview>>,
    selection_read: Option<ReadToken>,
    pub loading: bool,
    pub writing: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    failure: Option<String>,
    selected: Option<(String, bool)>,
    checked: Arc<changes::Checks>,
    checked_revision: u64,
    list: changes::List,
    pub(super) generation: u64,
}
impl Drop for Git {
    fn drop(&mut self) {
        self.cancel_selection();
    }
}
impl Git {
    // Previewing a row does not invalidate the loaded list or its checkboxes.
    // Actions on the diff itself still require the preview to finish.
    fn navigation_busy(&self) -> bool {
        self.writing || (self.loading && self.selection_read.is_none())
    }
    fn cancel_selection(&mut self) {
        if let Some(read) = self.selection_read.take() {
            read.cancel();
            self.loading = false;
        }
    }
    // Changes and references share one inspector. Only cancel its read-only
    // subprocesses, never a running mutation or a restore review.
    fn start_selection(&mut self) -> ReadToken {
        let token = ReadToken::default();
        self.selection_read = Some(token.clone());
        token
    }
    pub(super) fn hide(&mut self) {
        self.visible = false;
        // The inspector can be reconstructed from a new status. Do not
        // invalidate a mutation or the snapshot owned by a review sheet.
        if !self.writing && !self.board.reviewing && !self.reviews.open() {
            self.preview = None;
            self.hunk = None;
            self.repo = None;
            self.list = Default::default();
            self.view.load("");
            self.theirs.load("");
            self.cancel_selection();
            self.trees.cancel();
            self.timeline.clear_rows();
            self.generation += 1;
            self.loading = false;
        }
    }

    fn message_box(pane: &Pane, height: f32, padding: f32) -> Div {
        // Embedded NSTextView owns its backing layer. Paint the same opaque
        // blend on both sides of the native view's clipping rectangle.
        let fill = theme::surface(PANEL).blend(theme::foreground(INK).opacity(0.08));
        let color = u32::from(fill) >> 8;
        pane.message_background(color);
        div()
            .p(px(padding))
            .bg(rgb(color))
            .child(div().h(px(height)).child(pane.view.clone()))
    }
    pub fn new(
        [view, theirs]: [Pane; 2],
        [message, history, filter, branch, note]: [Pane; 5],
    ) -> Self {
        for pane in [&view, &theirs] {
            pane.diff_style();
            // NSTextView handles an unreserved Escape before GPUI can
            // return a compact Git inspector to the list.
            pane.view.reserve_action::<Escape>();
        }
        message.message_field(1, 4);
        message.initial_query(tr("提交说明"));
        Self {
            pages: Default::default(),
            error_label: Default::default(),
            picker: None,
            anchors: Default::default(),
            displayed: Default::default(),
            folder: Default::default(),
            loaded_root: None,
            drafts: Default::default(),
            visible: false,
            returning: Default::default(),
            page: Page::Board,
            trees: Default::default(),
            split: Default::default(),
            refs: refs::Refs::new(note),
            board: board::Board::new(filter, branch),
            timeline: history::Timeline::new(history),
            amend: Default::default(),
            view,
            theirs,
            reviews: Default::default(),
            message,
            change_scroll: Default::default(),
            has_message: false,
            height: 22.,
            hunk: None,
            repo: None,
            preview: None,
            selection_read: None,
            loading: false,
            writing: false,
            error: None,
            notice: None,
            failure: None,
            selected: None,
            checked: Default::default(),
            checked_revision: 0,
            list: Default::default(),
            generation: 0,
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn pending_selection(&self) -> ReadToken {
        self.selection_read
            .clone()
            .expect("Git selection should start a preview")
    }
    #[cfg(debug_assertions)]
    pub(crate) fn picker_active(&self) -> bool {
        self.picker.is_some()
    }
    #[cfg(debug_assertions)]
    pub(super) fn no_checked_changes(&self) -> bool {
        self.checked.is_empty()
    }
    fn begin(&mut self) -> u64 {
        self.trees.cancel();
        self.timeline.cancel_search();
        self.begin_preview()
    }
    fn begin_preview(&mut self) -> u64 {
        self.cancel_selection();
        self.timeline.cancel_preview();
        self.generation += 1;
        self.loading = true;
        self.error = None;
        self.hunk = None;
        self.preview = None;
        self.view.load("");
        self.theirs.load("");
        self.generation
    }
    fn show(&mut self, preview: Preview) {
        self.preview = Some(Arc::new(preview));
        self.paint();
    }
    pub fn paint(&self) {
        let Some(preview) = &self.preview else { return };
        if let Some(sides) = &preview.sides {
            for (pane, side) in [&self.view, &self.theirs].into_iter().zip(sides) {
                pane.load(match side {
                    Some(version) => version.text.as_deref().unwrap_or(tr("二进制文件")),
                    None => tr("此侧没有文件"),
                })
            }
        } else {
            let excerpt = preview.excerpt(self.hunk);
            self.display(if preview.truncated {
                excerpt
                    .strip_suffix("\n… 差异预览已截断")
                    .unwrap_or(excerpt)
            } else {
                excerpt
            });
        }
    }
    fn display(&self, text: &str) {
        Self::display_in(&self.view, text);
    }
    pub(super) fn display_in(view: &Pane, text: &str) {
        let sanitized;
        let text = if text.contains('\0') {
            sanitized = text.replace('\0', "�");
            sanitized.as_str()
        } else {
            text
        };
        view.load(text);
        let mut at = 0;
        let mut spans = vec![];
        for line in text.split_inclusive('\n') {
            let length = line.encode_utf16().count();
            let role = match line.as_bytes().first() {
                Some(b'+') if !line.starts_with("+++") => Some(2),
                Some(b'-') if !line.starts_with("---") => Some(1),
                Some(b'@') if line.starts_with("@@") => Some(0),
                _ => None,
            };
            if let Some(role) = role {
                spans.push([
                    at,
                    line.trim_end_matches(['\n', '\r']).encode_utf16().count(),
                    role,
                ]);
            }
            at += length;
        }
        view.highlight(&spans);
    }
}

impl Workbench {
    pub(super) fn git_folder(&mut self, relative: PathBuf, cx: &mut Context<Self>) {
        if self.git.folder == relative || self.git.writing {
            return;
        }
        self.git.cancel_selection();
        self.git.timeline.cancel();
        self.git.trees.cancel();
        self.git.folder = relative;
        self.quick.invalidate(true);
        self.git.generation += 1;
        self.git.loading = false;
        self.git.repo = None;
        if self.git.visible {
            self.refresh_git(cx)
        }
    }
    fn repository_changed(&mut self, root: Option<&PathBuf>) {
        let g = &mut self.git;
        if g.loaded_root.as_ref() == root {
            return;
        }
        if let Some(old) = g.loaded_root.take()
            && let Some((draft, _)) = g.message.query()
        {
            if draft.is_empty() {
                g.drafts.remove(&old);
            } else {
                g.drafts.insert(old, draft);
            }
        }
        g.loaded_root = root.cloned();
        let message = root
            .and_then(|p| g.drafts.get(p))
            .map_or("", String::as_str);
        g.has_message = !workbench_services::collation::trim(message).is_empty();
        g.message.set_query(tr("提交说明"), Some(message));
        g.checked = Default::default();
        g.checked_revision += 1;
        g.list = Default::default();
        g.selected = None;
        g.board.reset(g.page);
        g.notice = None;
        g.failure = None;
        g.timeline.reset();
        g.refs.reset();
        g.trees = Default::default();
        g.split.detail = false;
        self.sync.reset();
    }
    pub(super) fn select_workspace_pane(
        &mut self,
        git: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.project_commands_available()
            || !(self.mode.dynamic() || self.mode == Mode::EditTest)
        {
            return;
        }
        if self.pages.owner.is_some() {
            self.in_project(cx, move |s, w, cx| s.select_workspace_pane(git, w, cx));
            return;
        }
        if self.pages.selected.is_some() || self.tools.visible {
            self.select_page(0, w, cx)
        }
        if self.git.visible != git {
            self.top_hidden = false;
            self.toggle_git(w, cx);
        } else if self.top_hidden {
            self.act(Op::ToggleTop, w, cx);
            if git {
                self.focus_git_list(w, cx);
            } else {
                self.doc().view.focus_handle(cx).focus(w, cx)
            }
        }
    }
    pub(super) fn toggle_git(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.source.composing() || self.editor.saving {
            return;
        }
        if !self.git.visible || self.top_hidden {
            self.git.visible = true;
        } else {
            self.git.hide();
        }
        self.top_hidden = false;
        self.persist_layout();
        self.remember_files();
        if self.git.visible {
            self.refresh_git(cx);
            self.focus_page_target(self.git_list_focus.clone(), w, cx);
        } else {
            self.focus_page_target(self.doc().view.focus_handle(cx), w, cx);
        }
        cx.notify();
    }
    pub(super) fn refresh_git_from_bar(&mut self, cx: &mut Context<Self>) {
        if self.git.navigation_busy() {
            return;
        }
        // The overview only invalidates the shared snapshot. The toolbar
        // used by other pages explicitly dismisses both status messages.
        let board = self.git.page == Page::Board && self.git.repo.is_some();
        let previous = if board {
            self.git.error.take().or_else(|| self.git.failure.take())
        } else {
            self.git.notice = None;
            None
        };
        self.refresh_git(cx);
        self.git.failure = previous;
    }
    pub(super) fn refresh_git(&mut self, cx: &mut Context<Self>) {
        if self.git.writing {
            return;
        }
        self.git.failure = None;
        self.quick.invalidate(false);
        let root = self.session.root.clone();
        let folder = self.git.folder.clone();
        let reads = self.quick.snapshot(&root, &folder);
        self.display_snapshot(reads, cx)
    }
    fn display_snapshot(
        &mut self,
        reads: Arc<workbench_services::git::Refresh>,
        cx: &mut Context<Self>,
    ) {
        self.git.displayed = Arc::downgrade(&reads);
        let generation = self.git.begin();
        self.git.repo = None;
        self.git.list = Default::default();
        let root = self.git.loaded_root.clone();
        let checks = self.git.checked.clone();
        let selected = self.git.selected.clone();
        let listing = self.git.page == Page::Changes;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let worker = reads.clone();
            let (result, checks, list, chosen) = cx
                .background_executor()
                .spawn(async move {
                    let result = worker.status();
                    let mut checks = checks;
                    let mut list = changes::List::default();
                    let mut chosen = None;
                    if let Ok(Some(repo)) = &result {
                        let same = root.as_ref() == Some(&repo.root);
                        let files = &repo.status.changes;
                        checks = if same {
                            changes::retained(checks, files)
                        } else {
                            Default::default()
                        };
                        if listing && !worker.discarded() {
                            list = changes::List::build(files, &checks);
                            chosen = files
                                .iter()
                                .enumerate()
                                .flat_map(|(i, c)| {
                                    [(i, true, c.staged()), (i, false, c.unstaged())]
                                })
                                .filter(|t| t.2)
                                .min_by_key(|(i, staged, _)| {
                                    if same
                                        && let Some((path, side)) = &selected
                                        && path == &files[*i].path
                                    {
                                        return u8::from(staged != side);
                                    }
                                    if *staged {
                                        4
                                    } else if files[*i].conflict {
                                        2
                                    } else {
                                        3
                                    }
                                });
                        }
                    }
                    (result, checks, list, chosen)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.git.generation {
                    return;
                }
                s.git.loading = false;
                if reads.discarded() {
                    if s.git.visible && !s.git.writing {
                        s.refresh_git(cx)
                    }
                    return;
                }
                if let Ok(repo) = &result {
                    s.repository_changed(repo.as_ref().map(|r| &r.root))
                }
                match result {
                    Err(e) => s.git.error = Some(language::git_error(e)),
                    Ok(None) => s.git.selected = None,
                    Ok(Some(repo)) => {
                        s.git.checked = checks;
                        s.git.checked_revision += 1;
                        if s.git.page == Page::Sync {
                            s.git.repo = Some(repo);
                            s.load_sync(reads, cx);
                            return;
                        }
                        if s.git.page == Page::Worktrees {
                            s.git.repo = Some(repo);
                            s.load_worktrees(cx);
                            return;
                        }
                        if matches!(s.git.page, Page::Board | Page::Refs) {
                            s.git.repo = Some(repo);
                            s.load_board(reads, cx);
                            return;
                        }
                        if s.git.page != Page::Changes {
                            s.git.repo = Some(repo);
                            s.load_history(cx);
                            return;
                        }
                        s.git.list = list;
                        s.git.repo = Some(repo);
                        if let Some((i, staged, _)) = chosen {
                            s.git.reveal_change(i, staged);
                            s.select_git(i, staged, cx)
                        } else {
                            s.git.selected = None;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn select_git(&mut self, index: usize, staged: bool, cx: &mut Context<Self>) {
        if self.git.writing {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let Some(change) = repo.status.changes.get(index).cloned() else {
            return;
        };
        self.git.selected = Some((change.path.clone(), staged));
        self.git.list.select(index, staged);
        let generation = self.git.begin();
        let token = self.git.start_selection();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.preview_with(&change, staged, Some(&token)) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.git.generation || s.git.selection_read.take().is_none() {
                    return;
                }
                s.git.loading = false;
                match result {
                    Ok(p) => s.git.show(p),
                    Err(e) => s.git.error = Some(language::git_error(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn stage_git(&mut self, partial: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.writing || self.git.loading || !self.git.visible || self.editor.saving {
            return;
        }
        let Some((repo, preview)) = self.git.repo.clone().zip(self.git.preview.clone()) else {
            return;
        };
        if preview.change.conflict {
            return;
        }
        if !partial
            && !preview.staged
            && self.save_before_git(AfterSave::Stage(Arc::from([preview.change.clone()])), w, cx)
        {
            return;
        }
        if !preview.staged
            && self.unsaved()
            && self.browser.document.as_ref().is_some_and(|d| {
                self.session.root.join(&d.path) == repo.root.join(&preview.change.path)
            })
        {
            self.git.error = Some("请先保存此文件，再暂存变更。".into());
            cx.notify();
            return;
        }
        let index = if partial {
            let Some(i) = self.git.hunk else { return };
            Some(i)
        } else {
            None
        };
        self.git.writing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(i) = index {
                        repo.stage_hunk(&preview, i)
                    } else {
                        repo.toggle_stage(&preview)
                    }
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.git.writing = false;
                match result {
                    Ok(()) => s.refresh_git(cx),
                    Err(e) => {
                        s.git.preview = None;
                        s.git.view.load("");
                        s.git.error = Some(language::git_error(e));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn commit_git(&mut self, cx: &mut Context<Self>) {
        if self.git.loading || self.git.writing || !self.git.visible || self.editor.saving {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let Some((message, _)) = self.git.message.query() else {
            return;
        };
        if workbench_services::collation::trim(&message).is_empty() {
            self.git.error = Some("请输入提交信息".into());
            cx.notify();
            return;
        }
        self.git.writing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.commit(&message).map(|_| message) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.git.writing = false;
                match result {
                    Ok(submitted) => {
                        if s.git
                            .message
                            .query()
                            .is_some_and(|(current, _)| current == submitted)
                        {
                            s.git.has_message = false;
                            s.git.message.set_query(tr("提交说明"), Some(""));
                        }
                        s.git.notice = Some(tr("完成").into());
                        s.refresh_git(cx)
                    }
                    Err(e) => s.git.error = Some(language::git_error(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn diff_context(&self, side: Option<usize>) -> Option<(String, &str)> {
        let repo = self.git.repo.as_ref()?;
        let (path, text) = match self.git.page {
            Page::Refs => self.git.refs.context()?,
            Page::Changes => {
                let p = self.git.preview.as_ref()?;
                let text = if let Some(sides) = &p.sides {
                    sides.get(side?)?.as_ref()?.text.as_deref()?
                } else {
                    p.excerpt(self.git.hunk)
                };
                (Some(p.change.path.as_str()), text)
            }
            Page::History | Page::Stash => {
                let t = &self.git.timeline;
                t.current()?;
                (
                    t.file.and_then(|i| t.paths.get(i)).map(String::as_str),
                    t.diff.as_str(),
                )
            }
            _ => return None,
        };
        if text.is_empty() {
            return None;
        }
        let file = repo.root.join(path.unwrap_or_default());
        let mut title = match file.strip_prefix(&self.session.root) {
            Ok(p) if p.as_os_str().is_empty() => projects::name(&repo.root),
            Ok(p) => p.display().to_string(),
            Err(_) => file.display().to_string(),
        };
        if let Some(side) = side {
            title.push_str(if side == 0 {
                " (stage 2)"
            } else {
                " (stage 3)"
            });
        }
        Some((title, text))
    }
    pub(super) fn collect_diff(&mut self, cx: &mut Context<Self>) {
        if let Some((title, text)) = self.diff_context(None) {
            self.collect_item(basket::Item::diff(&title, text), cx);
        }
    }
    fn git_page_button(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let pos = self.git.pages.anchor.clone();
        let ready = !self.git.navigation_busy();
        div()
            .on_children_prepainted(move |frames, _, _| {
                if let Some(frame) = frames.first() {
                    pos.set(*frame);
                }
            })
            .child(
                div()
                    .control_id("git-pages")
                    .role(Role::Button)
                    .aria_label(tr("选择 Git 视图"))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .py(px(if self.git.page == Page::Board { 4. } else { 7. }))
                    .child(tr(if self.git.page == Page::Board {
                        "更多"
                    } else {
                        self.git.page.title()
                    }))
                    .child(
                        chrome::icon("chevron.down", chrome::muted(), 8)
                            .when(self.git.page == Page::Board, |d| d.size(px(9.))),
                    )
                    .tooltip(finder::help("选择 Git 视图"))
                    .when(!ready, |d| d.opacity(0.45))
                    .when(ready, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(|s, _, w, cx| s.act(Op::GitPages, w, cx)))
                    }),
            )
    }
    pub(super) fn git_color(&self, index: usize) -> u32 {
        let color = self.engine.git_palette()[index];
        theme::current().map_or(color, |bg| {
            workbench_services::appearance::readable(color, bg)
        })
    }
    pub(super) fn git_added(&self) -> u32 {
        self.git_color(1)
    }
    pub(super) fn git_removed(&self) -> Rgba {
        rgb(self.git_color(0))
    }
    pub(super) fn git_page(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let g = &self.git;
        let busy = g.navigation_busy();
        let board = g.page == Page::Board && g.repo.is_some();
        let bar = if board {
            self.board_bar(cx)
        } else {
            div()
                .line_height(px(ghostty_host::workspace_line_height(false)))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .px(px(9.))
                .child(
                    div()
                        .control_id("git-board")
                        .role(Role::Button)
                        .aria_label(tr("分支"))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(chrome::icon("arrow.triangle.branch", chrome::muted(), 12))
                        .child(tr("分支"))
                        .when(g.page != Page::Board, |d| {
                            d.text_color(theme::foreground(DIM))
                        })
                        .when(busy, |d| d.opacity(0.45))
                        .when(!busy, |d| {
                            d.cursor_pointer().on_click(
                                cx.listener(|s, _, w, cx| s.switch_page(Page::Board, w, cx)),
                            )
                        }),
                )
                .child(self.git_page_button(cx))
                .when_some(
                    g.repo.as_ref().and_then(|r| r.status.branch.clone()),
                    |d, branch| {
                        d.child(
                            div()
                                .id("git-branch-label")
                                .truncate()
                                .min_w_0()
                                .text_color(rgb(self.git_added()))
                                .tooltip(finder::path_help(branch.clone()))
                                .child(branch),
                        )
                    },
                )
                .child(div().flex_1().min_w(px(4.)))
                .when(busy, |d| d.child(tools::task_progress(cx.reduce_motion())))
                .when_some(
                    g.notice
                        .as_ref()
                        .filter(|_| !busy && g.error.is_none() && g.failure.is_none()),
                    |d, message| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(theme::foreground(DIM))
                                .child(message.clone()),
                        )
                    },
                )
        }
        .child(
            div()
                .control_id(if board { "board-reload" } else { "git-reload" })
                .role(Role::Button)
                .aria_label(tr("刷新 Git"))
                .child(chrome::icon("arrow.clockwise", chrome::muted(), 13).size(px(14.)))
                .tooltip(finder::help("刷新 Git"))
                .when(busy, |d| d.opacity(0.45))
                .when(!busy, |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(|s, _, w, cx| s.act(Op::RefreshGit, w, cx)))
                }),
        );
        let mut page = Self::panel().size_full().child(bar).when(!board, |d| {
            d.child(div().flex_none().h(px(PANE_SPACING)).bg(theme::surface(BG)))
        });
        // Keep the command path in the rendered tree even when neither
        // the list nor the native diff editor is mounted on this page.
        if g.repo.is_none() || matches!(g.page, Page::Board | Page::Sync) {
            page = page.track_focus(&self.git_list_focus);
        }
        if let Some(error) = g.error.as_ref().or(g.failure.as_ref()) {
            let fill = theme::surface(PANEL).blend(theme::foreground(INK).opacity(0.10));
            let pane = g.error_label.mount(&self.engine, w, cx);
            page = page.child(
                div()
                    .id("git-error")
                    .p(px(8.))
                    .bg(fill)
                    .child(selectable::text(
                        pane,
                        error,
                        g.split.width - 16.,
                        theme::foreground(INK),
                        fill,
                        76.,
                    )),
            );
        }
        let Some(repo) = &g.repo else {
            let center = div().m_auto().text_color(theme::foreground(DIM));
            return page.child(if g.loading {
                center.child(tools::task_progress(cx.reduce_motion()))
            } else {
                center.child(tr(if g.error.is_some() {
                    "无法读取 Git 状态"
                } else {
                    "此文件夹内没有 Git 仓库"
                }))
            });
        };
        if let Some(op) = repo.active_operation() {
            let busy = g.loading || g.writing;
            let count = repo.status.conflicts();
            let button = |id, label, enabled: bool, abort| {
                div()
                    .control_id(id)
                    .child(tr(label))
                    .when(!enabled, |d| d.opacity(0.45))
                    .when(enabled, |d| {
                        d.cursor_pointer().on_click(
                            cx.listener(move |s, _, w, cx| s.act(Op::FinishGit(abort), w, cx)),
                        )
                    })
            };
            let status = div()
                .flex()
                .flex_none()
                .items_center()
                .p(px(8.))
                .gap(px(12.))
                .border_b_1()
                .border_color(theme::rule())
                .child(tr("进行中 · {}").replace("{}", op))
                .when(count > 0, |d| {
                    d.child(
                        div()
                            .text_color(theme::foreground(DIM))
                            .child(tr("{} 处冲突").replace("{}", &count.to_string())),
                    )
                })
                .child(div().flex_1())
                .child(button(
                    "continue-operation",
                    "继续",
                    !busy && count == 0 && repo.status.paths_complete(),
                    false,
                ))
                .child(button(
                    "abort-operation",
                    "中止",
                    !busy && repo.status.paths_complete(),
                    true,
                ));
            page = page.child(status);
        }
        if g.page == Page::Sync {
            return self.sync_page(page, repo, cx);
        }
        if g.page == Page::Worktrees {
            return self.worktree_page(page, repo, w, cx);
        }
        if g.page == Page::Board {
            return self.board_page(page, repo, cx);
        }
        if g.page == Page::Refs {
            return self.refs_page(page, repo, w, cx);
        }
        if g.page != Page::Changes {
            return self.history_page(page, w, cx);
        }
        let list = self.git_list_viewport(self.change_list(cx), w);
        let action = |id: &'static str, label, enabled: bool, op| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(tr(label))
                .aria_disabled(!enabled)
                .text_color(theme::foreground(INK))
                .child(tr(label))
                .when(!enabled, |d| d.opacity(0.45))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |s, _, w, cx| s.act(op, w, cx)))
                })
        };
        let ready = !g.writing && !g.loading;
        let row = || {
            div()
                .flex()
                .flex_none()
                .items_center()
                .px(px(8.))
                .py(px(8.))
                .border_b_1()
                .border_color(theme::rule())
        };
        let line = px(ghostty_host::workspace_line_height(false));
        let mut detail = div().flex().flex_col().min_w_0().flex_1().line_height(line);
        if let Some(p) = &g.preview {
            detail = detail.child(
                row()
                    .gap(px(12.))
                    .child(
                        div()
                            .id("git-change-title")
                            .tooltip(finder::path_help(p.change.path.clone()))
                            .flex_1()
                            .min_w(px(3.))
                            .truncate()
                            .text_ellipsis_middle()
                            .child(p.change.path.clone()),
                    )
                    .when(
                        p.file_exists
                            && repo
                                .root
                                .join(&p.change.path)
                                .starts_with(&self.session.root),
                        |d| {
                            d.child(action(
                                "git-open",
                                "打开文件",
                                !g.writing,
                                Op::GitAction(Action::Open),
                            ))
                        },
                    )
                    .when(!p.staged && p.change.untracked, |d| {
                        d.child(
                            action(
                                "git-ignore",
                                "忽略",
                                ready,
                                Op::GitAction(Action::Ignore(false)),
                            )
                            .tooltip(finder::help("将此路径加入仓库的 .gitignore")),
                        )
                    })
                    .when(!p.staged && p.change.restorable(), |d| {
                        d.child(action(
                            "restore-file",
                            "还原文件…",
                            ready,
                            Op::GitAction(Action::Restore(false)),
                        ))
                    })
                    .child(if p.staged {
                        action(
                            "git-stage",
                            "取消暂存",
                            ready && p.change.staged(),
                            Op::StageGit,
                        )
                    } else if p.change.conflict {
                        action(
                            "conflict",
                            "解决冲突…",
                            ready,
                            Op::Conflict(ConflictOp::Open),
                        )
                    } else {
                        action(
                            "git-stage",
                            "暂存",
                            ready && p.change.unstaged(),
                            Op::StageGit,
                        )
                    }),
            );
            if p.sides.is_some() {
                let mut pair = div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(1.))
                    .bg(theme::rule());
                for (name, pane) in [
                    ("我们的版本 · 阶段 2", &g.view),
                    ("对方的版本 · 阶段 3", &g.theirs),
                ] {
                    pair = pair.child(
                        Self::panel()
                            .flex_1()
                            .min_w_0()
                            .child(Self::bar().child(tr(name)))
                            .child(div().flex_1().min_h_0().child(pane.view.clone())),
                    );
                }
                detail = detail.child(pair);
            } else if !p.change.conflict && !p.text.is_empty() {
                let count = p.hunks().len();
                if count > 0 {
                    let arrow = |id: &'static str, name, label, enabled: bool, index| {
                        div()
                            .id(id)
                            .role(Role::Button)
                            .aria_label(tr(label))
                            .tooltip(finder::help(label))
                            .child(chrome::icon(name, chrome::muted(), 12).size(px(10.)))
                            .when(!enabled, |d| d.opacity(0.4))
                            .when(enabled, |d| {
                                d.cursor_pointer().on_click(cx.listener(move |s, _, w, cx| {
                                    s.act(Op::Hunk(Some(index)), w, cx)
                                }))
                            })
                    };
                    let mut bar = row()
                        .py(px(7.5))
                        .gap(px(10.))
                        .child(arrow(
                            "prev-hunk",
                            "chevron.left",
                            "上一个改动块",
                            g.hunk != Some(0),
                            g.hunk.unwrap_or(0).saturating_sub(1),
                        ))
                        .child(arrow(
                            "next-hunk",
                            "chevron.right",
                            "下一个改动块",
                            g.hunk != Some(count - 1),
                            g.hunk.map_or(0, |i| i + 1),
                        ));
                    if let Some(i) = g.hunk {
                        bar = bar
                            .child(format!("{} {}/{count}", tr("改动块"), i + 1))
                            .child(div().flex_1())
                            .child(action("all-hunks", "全部差异", true, Op::Hunk(None)))
                            .when(!p.staged && p.change.restorable(), |d| {
                                d.child(action(
                                    "restore-hunk",
                                    "还原改动块…",
                                    ready,
                                    Op::GitAction(Action::Restore(true)),
                                ))
                            })
                            .child(action(
                                "stage-hunk",
                                if p.staged {
                                    "取消暂存改动块"
                                } else {
                                    "暂存改动块"
                                },
                                ready,
                                Op::StageHunk,
                            ));
                    } else {
                        bar = bar
                            .child(
                                div()
                                    .text_color(theme::foreground(DIM))
                                    .child(format!("{count} {}", tr("个改动块"))),
                            )
                            .child(div().flex_1())
                            .child(action("hunk", "选择改动块", true, Op::Hunk(Some(0))));
                    }
                    detail = detail.child(bar);
                }
                if p.truncated {
                    detail = detail.child(
                        div()
                            .p(px(5.))
                            .text_color(theme::foreground(DIM))
                            .child(tr("差异过大 · 预览已截断")),
                    );
                }
                detail = detail.child(div().flex().px(px(9.)).py(px(5.)).child(action(
                    "git-collect",
                    "将差异加入 Codex 上下文",
                    true,
                    Op::CollectDiff,
                )));
            }
        }
        let placeholder = || {
            div()
                .flex()
                .flex_1()
                .justify_center()
                .items_center()
                .text_color(theme::foreground(DIM))
        };
        detail = match &g.preview {
            None if g.loading => {
                detail.child(placeholder().child(tools::task_progress(cx.reduce_motion())))
            }
            None => detail.child(placeholder().child(tr(if repo.status.is_clean() {
                "工作区无改动"
            } else {
                "请选择改动文件"
            }))),
            Some(p) if p.sides.is_some() => detail,
            Some(p) if p.text.is_empty() => detail.child(placeholder().child(tr("没有差异"))),
            Some(_) => detail.child(div().flex_1().min_h_0().child(g.view.view.clone())),
        };
        let busy =
            g.writing || g.loading || !repo.status.paths_complete() || repo.status.conflicts() > 0;
        let commit_enabled =
            !busy && g.has_message && repo.status.changes.iter().any(|c| c.staged());
        let left = div().flex().flex_col().child(list).child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .p(px(8.))
                .gap(px(6.))
                .border_t_1()
                .border_color(theme::rule())
                // The query view includes three points of padding above and below.
                .child(Git::message_box(&g.message, g.height, 3.).px(px(6.)))
                .child(
                    div()
                        .flex()
                        .line_height(line)
                        .items_center()
                        .when(
                            repo.status.oid.is_some()
                                && repo.status.branch.is_some()
                                && repo.active_operation().is_none(),
                            |d| {
                                d.child(
                                    action("amend", "修订…", !busy, Op::Amend)
                                        .tooltip(finder::help("查看并修订上次未发布的提交")),
                                )
                            },
                        )
                        .child(div().flex_1())
                        .child(action("commit", "提交", commit_enabled, Op::CommitGit)),
                ),
        );
        self.git_split(page, left, detail, g.selected.is_some(), cx)
    }
}
