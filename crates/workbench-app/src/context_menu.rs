use super::*;
use file_menu::Action;
use ghostty_host::titles::ContextMenu;
use workbench_core::navigation::Scope;

#[derive(Clone, PartialEq)]
enum Choice {
    File(Action),
    Open(PathBuf),
    Unpin(PathBuf),
    Close(Scope),
}
#[derive(Default)]
struct Menu {
    entries: Vec<(String, u8)>,
    choices: Vec<Option<Choice>>,
}
impl Menu {
    fn push(&mut self, label: String, flag: u8, choice: Option<Choice>) {
        self.entries.push((label, flag));
        self.choices.push(choice);
    }
    fn divider(&mut self) {
        self.push(String::new(), 1, None)
    }
    fn file(&mut self, a: Action, enabled: bool) {
        let flag = if !enabled {
            8
        } else if a == Action::Trash {
            3
        } else {
            0
        };
        self.push(
            tr(a.title()).into(),
            flag,
            enabled.then_some(Choice::File(a)),
        )
    }
    fn tabs(tabs: &[PathBuf], path: &PathBuf) -> Self {
        let mut m = Self::default();
        for (label, scope, enabled) in [
            ("关闭标签页", Scope::Single, true),
            ("关闭其他标签页", Scope::Others, tabs.len() > 1),
            ("关闭所有标签页", Scope::All, true),
            ("关闭左侧标签页", Scope::Left, tabs.first() != Some(path)),
            ("关闭右侧标签页", Scope::Right, tabs.last() != Some(path)),
        ] {
            if scope == Scope::Left {
                m.divider();
            }
            m.push(
                tr(label).into(),
                if enabled { 0 } else { 8 },
                enabled.then_some(Choice::Close(scope)),
            );
        }
        m
    }
    fn pins(items: &[PathBuf]) -> Self {
        let mut m = Self::default();
        for path in items {
            m.push(
                path.display().to_string(),
                0,
                Some(Choice::Open(path.clone())),
            );
        }
        m.divider();
        m.push(tr("取消固定").into(), 2, None);
        for path in items {
            m.push(
                path.display().to_string(),
                0,
                Some(Choice::Unpin(path.clone())),
            );
        }
        m
    }
}
// The tree can be replaced while AppKit tracks a popup. Keep the identity
// of the rendered rows, not the scan number (a scan can already be running).
struct MenuSelection {
    filter: String,
    rows: std::sync::Weak<Vec<workbench_services::files::Row>>,
    selected: Vec<(PathBuf, bool)>,
    target: Option<bool>,
}
impl MenuSelection {
    fn capture(s: &Workbench, path: &std::path::Path) -> Self {
        Self {
            filter: s.browser.filter.clone(),
            rows: std::sync::Arc::downgrade(&s.browser.rows),
            selected: s
                .tree_selection()
                .into_iter()
                .map(|r| (r.path.clone(), r.folder))
                .collect(),
            target: Self::folder(s, path),
        }
    }
    fn folder(s: &Workbench, path: &std::path::Path) -> Option<bool> {
        if path.as_os_str().is_empty() {
            return Some(true);
        }
        s.browser
            .visible
            .iter()
            .map(|&i| &s.browser.rows[i])
            .find(|r| r.path == path)
            .map(|r| r.folder)
    }
    fn valid(&self, s: &Workbench, path: &std::path::Path) -> bool {
        if !s.tree_available() || self.filter != s.browser.filter || self.target.is_none() {
            return false;
        }
        self.rows
            .ptr_eq(&std::sync::Arc::downgrade(&s.browser.rows))
            || (self.target == Self::folder(s, path)
                && s.tree_selection()
                    .into_iter()
                    .map(|r| (&r.path, r.folder))
                    .eq(self.selected.iter().map(|(path, folder)| (path, *folder))))
    }
}

impl Workbench {
    fn contextual(&self, path: &std::path::Path, dir: bool) -> Menu {
        use Action::*;
        let mut m = Menu::default();
        let selected = !path.as_os_str().is_empty();
        let entries = self.tree_selection();
        let grouped = entries.iter().any(|r| r.path == path);
        let single = selected && (!grouped || entries.len() == 1);
        m.file(Locate, self.browser.document.is_some());
        m.divider();
        m.file(New, true);
        m.file(Folder, true);
        m.divider();
        m.file(Cut, selected);
        m.file(Copy, selected);
        m.file(Paste, !self.engine.clipboard_files().1.is_empty());
        m.file(Duplicate, selected);
        m.file(Rename, single);
        if selected {
            use workbench_services::files::operations::archive::is_zip;
            m.divider();
            let archives_only = if grouped {
                entries.iter().all(|r| !r.folder && is_zip(&r.path))
            } else {
                !dir && is_zip(path)
            };
            if archives_only {
                m.file(Extract, true);
            }
            m.file(Compress, true);
        }
        m.divider();
        for a in [Name, Absolute, Relative, Reveal] {
            m.file(a, true);
        }
        if selected
            && if grouped {
                entries.iter().any(|row| !row.folder)
            } else {
                !dir
            }
        {
            m.file(Collect, true)
        }
        if single && !dir {
            if workbench_services::preview::Format::detect(path)
                == Some(workbench_services::preview::Format::Html)
            {
                m.file(Chrome, true)
            }
            if self.files.pinned.iter().any(|p| p == path) {
                m.push(
                    tr("取消固定文件").into(),
                    0,
                    Some(Choice::Unpin(path.to_owned())),
                );
            } else {
                m.file(Pin, true);
            }
            m.file(Draft, true)
        }
        m.divider();
        m.file(Trash, selected);
        m
    }
    pub(super) fn tree_menu(
        &mut self,
        path: PathBuf,
        dir: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tree_available() {
            return;
        }
        self.track_menu(self.contextual(&path, dir), path, dir, w, cx)
    }
    pub(super) fn pins_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.track_menu(Menu::pins(&self.files.pinned), PathBuf::new(), false, w, cx)
    }
    pub(super) fn editor_menu(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        self.track_menu(
            Menu::tabs(self.browser.navigation.tabs(), &path),
            path,
            false,
            w,
            cx,
        )
    }
    fn track_menu(
        &mut self,
        menu: Menu,
        path: PathBuf,
        dir: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() {
            return;
        }
        let Some(native) = ContextMenu::open(w, &menu.entries, None) else {
            return;
        };
        let selection = self.files.selection.items.clone();
        let tree_menu = menu
            .choices
            .iter()
            .any(|item| matches!(item, Some(Choice::File(_))))
            .then(|| MenuSelection::capture(self, &path));
        let tabs = self.browser.navigation.tabs().to_vec();
        let pins = self.files.pinned.clone();
        let version = self.engine.clipboard_version();
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let index = loop {
                cx.background_executor()
                    .timer(Duration::from_millis(35))
                    .await;
                if let Some(result) = native.poll() {
                    break result;
                }
            };
            let Some(choice) = index.and_then(|i| menu.choices.get(i).cloned().flatten()) else {
                return;
            };
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                if s.modal.is_some()
                    || s.git.writing
                    || s.files.selection.items != selection
                    || s.browser.navigation.tabs() != tabs
                    || s.files.pinned != pins
                {
                    return;
                }
                if tree_menu.is_some_and(|menu| !menu.valid(s, &path)) {
                    return;
                }
                match choice {
                    Choice::File(a) => {
                        if a == Action::Paste && s.engine.clipboard_version() != version {
                            return;
                        }
                        s.file_action(path, dir, a, w, cx);
                    }
                    Choice::Open(file) => s.read_file(file, w, cx),
                    Choice::Unpin(file) => s.file_action(file, false, Action::Pin, w, cx),
                    Choice::Close(scope) => s.close_tabs(&path, scope, w, cx),
                }
            });
        })
        .detach();
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn check_context(
        &mut self,
        file: &std::path::Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        fn select(w: &Window, menu: &Menu, i: usize) -> Option<usize> {
            ContextMenu::open(w, &menu.entries, Some(i))
                .unwrap()
                .poll()
                .unwrap()
        }
        let root = self.contextual(std::path::Path::new(""), true);
        if select(w, &root, 5).is_some() || select(w, &root, root.entries.len() - 1).is_some() {
            return false;
        }
        let path = file.to_owned();
        let menu = self.contextual(file, false);
        let Some(pin) = menu
            .choices
            .iter()
            .position(|c| *c == Some(Choice::File(Action::Pin)))
        else {
            return false;
        };
        if select(w, &menu, pin) != Some(pin) {
            return false;
        }
        self.file_action(path.clone(), false, Action::Pin, w, cx);
        let list = Menu::pins(&self.files.pinned);
        let Some(i) = select(w, &list, 3) else {
            return false;
        };
        let Some(Choice::Unpin(p)) = list.choices[i].clone() else {
            return false;
        };
        self.file_action(p, false, Action::Pin, w, cx);
        let tabs = Menu::tabs(&[path.clone(), "second".into()], &path);
        if !self.files.pinned.is_empty()
            || select(w, &tabs, 4).is_some()
            || select(w, &tabs, 5) != Some(5)
        {
            return false;
        }
        eprintln!("Context root=true pin=true submenu=true tabs=true");
        true
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(super) fn probe_zip_menu(
        &mut self,
        path: &str,
        dir: bool,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = self.contextual(path.as_ref(), dir);
        let index = menu
            .choices
            .iter()
            .position(|choice| *choice == Some(Choice::File(action)))
            .unwrap();
        let picked = ContextMenu::open(w, &menu.entries, Some(index))
            .unwrap()
            .poll()
            .unwrap()
            .unwrap();
        assert_eq!(picked, index);
        self.file_action(path.into(), dir, action, w, cx);
    }
    pub(super) fn check_tree_actions(
        &self,
        path: &std::path::Path,
        dir: bool,
        single: bool,
        files: bool,
    ) {
        let menu = self.contextual(path, dir);
        let enabled = |a| menu.choices.contains(&Some(Choice::File(a)));
        assert_eq!(enabled(Action::Compress), !path.as_os_str().is_empty());
        assert!(!enabled(Action::Extract));
        assert_eq!(enabled(Action::Rename), single);
        assert_eq!(enabled(Action::Collect), files);
        assert_eq!(enabled(Action::Draft), single && !dir);
        assert_eq!(enabled(Action::Trash), !path.as_os_str().is_empty());
        let state = MenuSelection::capture(self, path);
        assert!(state.valid(self, path));
        let filtered = MenuSelection {
            filter: "different".into(),
            ..state
        };
        assert!(!filtered.valid(self, path));
    }
}
