use super::*;
use ghostty_host::FileAction;
use std::{os::unix::fs::MetadataExt, path::Path};
use workbench_core::navigation::rebase;
use workbench_services::files::{
    operations as ops,
    selection::{Selection, top_level},
};

mod transfer;
mod trash;
pub(super) use trash::TrashRequest;
#[derive(Default)]
struct FileClipboard(Option<CutItems>);
impl Global for FileClipboard {}
#[derive(Clone)]
struct CutItems {
    root: PathBuf,
    version: isize,
    items: Vec<(PathBuf, u64, u64)>,
}
#[derive(Default)]
pub(super) struct Actions {
    pub move_plan: Option<workbench_services::files::relocate::Plan>,
    pub pinned: Vec<PathBuf>,
    pub prompt: Option<ghostty_host::titles::FilePrompt>,
    pub selection: Selection,
    targets: Vec<PathBuf>,
    reviewed: Vec<ops::ReviewedEntry>,
    pub scroll: UniformListScrollHandle,
    pub scrolling: bool,
    pub tree_bar: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub drag: Option<relocate::TreeDrag>,
    pub locate: bool,
    pub reveal: Option<(PathBuf, String)>,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Locate,
    New,
    Folder,
    Rename,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Compress,
    Extract,
    Trash,
    Pin,
    Name,
    Absolute,
    Relative,
    Reveal,
    Chrome,
    Collect,
    Draft,
}
use self::Action::*;
impl Action {
    pub(super) fn title(self) -> &'static str {
        match self {
            Locate => "定位当前文件",
            New => "新建文件…",
            Folder => "新建文件夹…",
            Rename => "重命名…",
            Copy => "复制",
            Cut => "剪切",
            Paste => "粘贴",
            Duplicate => "重复",
            Compress => "压缩为 ZIP",
            Extract => "解压到当前目录",
            Trash => "移到废纸篓",
            Pin => "固定文件",
            Name => "复制名称",
            Absolute => "复制路径",
            Relative => "复制相对路径",
            Reveal => "在访达中显示",
            Chrome => "在 Chrome 中打开",
            Collect => "将文件引用加入 Codex 上下文",
            Draft => "将文件引用填入 Codex",
        }
    }
}
fn folder(path: &Path, dir: bool) -> &Path {
    if dir {
        path
    } else {
        path.parent().unwrap_or(Path::new(""))
    }
}
impl Workbench {
    pub(super) fn tree_available(&self) -> bool {
        self.modal.is_none()
            && !self.git.visible
            && !self.git.writing
            && !self.tools.visible
            && self.pages.selected.is_none()
            && !self.top_hidden
    }
    pub(super) fn tree_selection(&self) -> Vec<&workbench_services::files::Row> {
        self.files
            .selection
            .visible_entries(&self.browser.rows, &self.browser.visible)
    }
    /// For keyboard and toolbar commands, use the first visible row.
    /// A context click has its own destination even in a multiple selection.
    pub(super) fn tree_target(&self) -> (PathBuf, bool, usize) {
        let selected = self.tree_selection();
        selected.first().map_or_else(
            || (PathBuf::new(), true, 0),
            |row| {
                (
                    row.path.clone(),
                    row.folder && selected.len() == 1,
                    selected.len(),
                )
            },
        )
    }
    pub(super) fn tree_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.tree_focus.is_focused(w) || !self.tree_available() {
            return;
        }
        let key = &e.keystroke;
        let m = key.modifiers;
        if m.shift || m.alt || m.control {
            return;
        }
        if e.is_held {
            if m.platform
                && matches!(
                    key.key.as_str(),
                    "a" | "c" | "x" | "v" | "d" | "backspace" | "delete"
                )
            {
                cx.stop_propagation();
            }
            return;
        }
        let action = match (m.platform, key.key.as_str()) {
            (true, "a") => return self.tree_edit(None, w, cx),
            (true, "c") => Copy,
            (true, "x") => Cut,
            (true, "v") => Paste,
            (true, "d") => Duplicate,
            (true, "backspace" | "delete") => Trash,
            (false, "enter") => Rename,
            _ => return,
        };
        self.tree_edit(Some(action), w, cx)
    }
    pub(super) fn tree_edit(
        &mut self,
        action: Option<Action>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tree_focus.is_focused(w) || !self.tree_available() {
            cx.propagate();
            return;
        }
        let Some(action) = action else {
            self.files.selection.items = self
                .browser
                .visible
                .iter()
                .map(|i| self.browser.rows[*i].path.clone())
                .collect();
            cx.notify();
            cx.stop_propagation();
            return;
        };
        let (path, dir, count) = self.tree_target();
        if (action == Rename && count != 1)
            || (count == 0 && action != Paste)
            || (action == Paste && self.engine.clipboard_files().1.is_empty())
        {
            return;
        }
        self.file_action(path, dir, action, w, cx);
        cx.stop_propagation();
    }
    pub(super) fn expand_parents(&mut self, path: &Path) {
        for ancestor in path
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
        {
            self.browser.expanded.insert(ancestor.to_owned());
        }
    }
    pub(super) fn locate_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.expand_parents(&path);
        self.files.selection.one(path);
        self.clear_filter();
        self.files.reveal = None;
        self.files.locate = true;
        self.refresh_tree(cx);
    }
    pub(super) fn select_destinations(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if let Some(first) = paths.first() {
            for path in &paths {
                self.expand_parents(path);
            }
            self.files.locate = false;
            self.files.reveal = Some((first.clone(), self.browser.filter.clone()));
            self.files.selection.anchor = Some(first.clone());
            self.files.selection.items = paths.into_iter().collect();
        }
        self.quick.invalidate(false);
        self.refresh_tree(cx);
    }
    pub(super) fn apply_move(&mut self, path: &Path, new: Option<&Path>, cx: &mut Context<Self>) {
        self.browser.reading += 1;
        self.browser.navigation.rebase(path, new);
        let folder = rebase(&self.git.folder, path, new)
            .unwrap_or_else(|| path.parent().unwrap_or(Path::new("")).into());
        self.git_folder(folder, cx);
        self.files.pinned = self
            .files
            .pinned
            .iter()
            .filter_map(|p| rebase(p, path, new))
            .collect();
        self.browser.expanded = self
            .browser
            .expanded
            .iter()
            .filter_map(|p| rebase(p, path, new))
            .collect();
        if let Some(doc) = &mut self.browser.document
            && doc.path.starts_with(path)
        {
            if let Some(next) = rebase(&doc.path, path, new) {
                // Keep an editor already showing Markdown/HTML source on
                // a path-only move. A newly previewable file uses its format.
                let keep_source = !self.preview
                    && workbench_services::preview::Format::detect(&doc.path).is_some();
                doc.path = next;
                self.rebase_edit_checkpoint();
                self.reset_document_preview(cx);
                self.schedule_highlight(cx);
                if !keep_source {
                    self.render_preview(cx);
                }
            } else {
                self.reset_document_preview(cx);
                self.clear_edit_checkpoint();
                self.browser.document = None;
                self.schedule_highlight(cx);
                self.browser.external = None;
                self.source.load("");
                self.editor = Editor::default();
            }
        }
        self.remember_files();
    }
    pub(super) fn file_action(
        &mut self,
        path: PathBuf,
        dir: bool,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() {
            self.act(Op::Escape, w, cx);
        }
        let raw = if action != Pin && self.files.selection.items.contains(&path) {
            self.tree_selection()
                .into_iter()
                .map(|row| row.path.clone())
                .collect::<Vec<_>>()
        } else {
            vec![path.clone()]
        };
        let items = top_level(&raw);
        if items.is_empty() {
            return;
        }
        self.files.targets = items.clone();
        self.files.reviewed.clear();
        let root = &self.session.root;
        let paths = items
            .iter()
            .map(|p| {
                if p.as_os_str().is_empty() {
                    root.clone()
                } else {
                    root.join(p)
                }
            })
            .collect::<Vec<_>>();
        let full = root.join(&path);
        let mut copied = true;
        match action {
            Locate => {
                if let Some(doc) = &self.browser.document {
                    self.locate_file(doc.path.clone(), cx);
                    self.tree_focus.focus(w, cx);
                }
            }
            New | Folder | Rename | Trash => {
                if self.editor.saving || self.source.composing() {
                    self.browser.error = Some("请先完成编辑并保存文件".into());
                    cx.notify();
                    return;
                }
                if matches!(action, Rename | Trash) {
                    let selected = if action == Rename {
                        std::slice::from_ref(&path)
                    } else {
                        items.as_slice()
                    };
                    self.files.reviewed = match selected
                        .iter()
                        .map(|p| ops::ReviewedEntry::capture(root, p))
                        .collect()
                    {
                        Ok(entries) => entries,
                        Err(e) => {
                            self.browser.error = Some(format!("{e}"));
                            cx.notify();
                            return;
                        }
                    };
                }
                let initial = if action == Rename {
                    projects::name(&path)
                } else {
                    String::new()
                };
                let (title, ok) = if action == Trash {
                    let title = if items.len() > 1 {
                        tr("将 {} 项移到废纸篓？").replace("{}", &items.len().to_string())
                    } else {
                        tr("将 {} 移到废纸篓？").replace("{}", &projects::name(&path))
                    };
                    (title, tr("移到废纸篓"))
                } else {
                    (
                        tr(action.title()).trim_end_matches('…').to_owned(),
                        tr("确定"),
                    )
                };
                self.files.prompt = ghostty_host::titles::FilePrompt::show(
                    w,
                    [&title, tr("名称"), ok, tr("取消")],
                    (action != Trash).then_some(&initial),
                );
                if self.files.prompt.is_some() {
                    self.open_modal(Modal::FilePrompt(path, dir, action), w, cx);
                } else {
                    self.browser.error = Some(tr("无法打开文件操作对话框。").into());
                    cx.notify();
                }
            }
            Pin => {
                if self.files.pinned.contains(&path) {
                    self.files.pinned.retain(|p| p != &path)
                } else if self.files.pinned.len() < 32 {
                    self.files.pinned.push(path)
                } else {
                    self.browser.error = Some("最多固定 32 个文件".into());
                }
                self.remember_files();
            }
            Collect => {
                let files = self
                    .browser
                    .rows
                    .iter()
                    .filter(|row| !row.folder)
                    .map(|row| &row.path)
                    .collect::<std::collections::HashSet<_>>();
                let paths = raw
                    .into_iter()
                    .filter(|p| files.contains(p))
                    .collect::<Vec<_>>();
                for file in paths {
                    if !self.collect_item(basket::Item::file(&file, "", None), cx) {
                        break;
                    }
                }
            }
            Draft => {
                self.notice.clear();
                self.draft = codex::reference(&path, "", None);
                self.open_modal(Modal::Draft, w, cx);
            }
            Name => {
                copied = self.engine.copy(
                    &raw.iter()
                        .map(|p| projects::name(&root.join(p)))
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
            }
            Absolute | Relative => {
                let list = if action == Absolute { &paths } else { &items };
                copied = self.engine.copy(
                    &list
                        .iter()
                        .map(|p| {
                            if p.as_os_str().is_empty() {
                                ".".to_owned()
                            } else {
                                p.display().to_string()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            Chrome => {
                if !self.engine.file_action(&full, FileAction::Chrome) {
                    self.browser.error = Some("未找到 Google Chrome".into());
                }
            }
            Reveal => {
                if !self.engine.file_list(&paths, true) {
                    self.browser.error = Some("无法在访达中显示".into());
                }
            }
            Copy | Cut => {
                cx.set_global(FileClipboard(None));
                copied = self.engine.file_list(&paths, false);
                if copied && action == Cut {
                    let records = items
                        .into_iter()
                        .map(|p| {
                            root.join(&p)
                                .symlink_metadata()
                                .map(|m| (p, m.dev(), m.ino()))
                        })
                        .collect::<Result<Vec<_>, _>>();
                    if let Ok(items) = records {
                        cx.set_global(FileClipboard(Some(CutItems {
                            root: root.clone(),
                            version: self.engine.clipboard_version(),
                            items,
                        })))
                    }
                }
            }
            Compress
                if self
                    .browser
                    .document
                    .as_ref()
                    .is_some_and(|doc| items.iter().any(|item| doc.path.starts_with(item)))
                    && self.unsaved() =>
            {
                self.browser.error = Some(tr("所选文件有未保存的更改，请先保存再压缩。").into());
            }
            Compress | Extract | Duplicate | Paste => {
                self.perform_operation(path, dir, action, String::new(), w, cx)
            }
        }
        if !copied {
            self.browser.error = Some("无法写入剪贴板".into());
        }
        cx.notify();
    }
    pub(super) fn poll_file_prompt(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = &self.files.prompt else {
            self.act(Op::Escape, w, cx);
            return;
        };
        if let Some(response) = prompt.poll() {
            self.finish_file_prompt(response, w, cx);
        }
    }
    fn finish_file_prompt(
        &mut self,
        response: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::FilePrompt(path, dir, action)) = &self.modal else {
            return;
        };
        let (path, dir, action) = (path.clone(), *dir, *action);
        self.files.prompt = None;
        self.act(Op::Escape, w, cx);
        if let Some(name) = response {
            self.perform_operation(path, dir, action, name, w, cx);
        } else {
            self.files.reviewed.clear();
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn test_file_answer(&self, value: Option<&str>, image: Option<&std::ffi::CStr>) {
        assert!(
            self.files
                .prompt
                .as_ref()
                .is_some_and(|p| p.answer(value, image))
        );
    }
    fn perform_operation(
        &mut self,
        path: PathBuf,
        dir: bool,
        action: Action,
        name: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.saving || self.source.composing() {
            return;
        }
        let root = self.session.root.clone();
        self.browser.error = None;
        let items = self.files.targets.clone();
        let reviewed = std::mem::take(&mut self.files.reviewed);
        if action == Trash {
            self.request_trash(items, reviewed, w, cx);
            return;
        }
        if action == Rename && projects::name(&path) == name {
            return;
        }
        let mut paste = vec![];
        if action == Paste {
            let (version, urls) = self.engine.clipboard_files();
            if let Some(records) = cx.default_global::<FileClipboard>().0.clone() {
                if records.version == version
                    && records
                        .items
                        .iter()
                        .map(|v| records.root.join(&v.0))
                        .eq(urls.iter().cloned())
                {
                    self.paste_cut(records, folder(&path, dir).to_owned(), w, cx);
                    return;
                }
                cx.set_global(FileClipboard(None));
            }
            paste = top_level(&urls);
            if paste.is_empty() {
                self.browser.error = Some("剪贴板中没有文件".into());
                cx.notify();
                return;
            }
        }
        self.begin_files(w, cx);
        let moved = (action == Rename).then(|| path.clone());
        let names = if language::english_enabled() {
            ops::CopyNames::English
        } else {
            ops::CopyNames::Chinese
        };
        cx.spawn_in(w, async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    let parent = folder(&path, dir);
                    if action == Paste {
                        return paste
                            .into_iter()
                            .map(|item| {
                                names.paste(&root, &item, parent).map_err(|e| {
                                    std::io::Error::other(format!("{}: {e}", projects::name(&item)))
                                })
                            })
                            .collect();
                    }
                    if action == Compress {
                        return vec![ops::archive::compress(&root, &items, tr("归档"))];
                    }
                    if action == Extract {
                        return items
                            .iter()
                            .map(|item| {
                                ops::archive::extract(&root, item).map_err(|err| {
                                    std::io::Error::other(format!(
                                        "{}: {err}",
                                        projects::name(item)
                                    ))
                                })
                            })
                            .collect();
                    }
                    if action == Duplicate {
                        return items
                            .iter()
                            .map(|p| {
                                names.duplicate(&root, p).map_err(|e| {
                                    std::io::Error::other(format!("{}: {e}", projects::name(p)))
                                })
                            })
                            .collect();
                    }
                    vec![match action {
                        New | Folder => ops::create(&root, parent, &name, action == Folder),

                        Rename => reviewed
                            .first()
                            .ok_or_else(|| {
                                std::io::Error::other(tr("所选文件已变化，请重新确认。"))
                            })
                            .and_then(|entry| entry.rename(&root, &path, &name)),
                        _ => unreachable!(),
                    }]
                })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.end_files(w, cx);
                let mut created = Vec::new();
                let mut errors = vec![];
                for result in results {
                    match result {
                        Ok(dest) => {
                            if let Some(old) = moved.as_ref() {
                                s.apply_move(old, Some(&dest), cx);
                            }
                            created.push(dest);
                        }
                        Err(e) => errors.push(e.to_string()),
                    }
                }
                if !errors.is_empty() {
                    s.browser.error = Some(errors.join("\n"))
                }
                s.select_destinations(created, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
#[cfg(debug_assertions)]
impl Workbench {
    pub(super) fn probe_trash_change(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use std::fs;
        let scratch = tempfile::Builder::new()
            .prefix(".file-confirm-")
            .tempdir_in(&self.session.root)
            .unwrap();
        let first = scratch.path().join("first.txt");
        fs::write(&first, "original").unwrap();
        let relative = first.strip_prefix(&self.session.root).unwrap().to_owned();
        self.file_action(relative, false, Action::Trash, w, cx);
        assert!(matches!(
            self.modal,
            Some(Modal::FilePrompt(_, _, Action::Trash))
        ));
        fs::rename(&first, scratch.path().join("backup")).unwrap();
        fs::write(&first, "replacement").unwrap();
        self.finish_file_prompt(Some(String::new()), w, cx);
        assert_eq!(
            self.browser.error.as_deref(),
            Some(tr("所选文件已变化，请重新确认。"))
        );
        assert_eq!(fs::read_to_string(&first).unwrap(), "replacement");
        assert_eq!(
            fs::read_to_string(scratch.path().join("backup")).unwrap(),
            "original"
        );
        self.browser.error = None;
        eprintln!("Trash stale=true original=true replacement=true");
    }
}
