use super::*;
use workbench_services::workspace::ordinary::{Tab, Tree};

// Unlike a launch-time Tab, an undo captures live surfaces. A close never
// serializes terminal input, restarts a command or duplicates a PTY.
pub(crate) struct RetainedDeck {
    tree: Node,
    active: usize,
    next: usize,
    zoom: bool,
    panes: BTreeMap<usize, Rc<ghostty_host::transfer::Transfer>>,
    // A tab moves with its existing undo manager. A window closed for
    // later reopening does not acquire another window's undo history.
    moving: std::cell::RefCell<Option<grab::Moves>>,
    finds: std::cell::RefCell<Option<find_bar::MovingFinds>>,
}
impl Deck {
    pub(super) fn retain_for_move(&mut self, hidden: &Pane) -> Option<RetainedDeck> {
        let mut tree = self.retain_for_undo()?;
        let mut history = std::mem::take(&mut self.moves);
        for pane in history.parked.values_mut() {
            pane.view = hidden.view.clone();
        }
        *tree.moving.get_mut() = Some(history);
        Some(tree)
    }
    pub(crate) fn retain_for_undo(&self) -> Option<RetainedDeck> {
        self.retain_surfaces(Pane::retain_terminal)
    }
    pub(crate) fn retain_launch(&self) -> Option<RetainedDeck> {
        self.retain_surfaces(Pane::retain_launch_surface)
    }
    fn retain_surfaces(
        &self,
        retain: fn(&Pane) -> Option<Rc<ghostty_host::transfer::Transfer>>,
    ) -> Option<RetainedDeck> {
        let panes = self
            .panes
            .iter()
            .map(|(&id, pane)| Some((id, retain(pane)?)))
            .collect::<Option<BTreeMap<_, _>>>()?;
        for pane in self.panes.values() {
            pane.set_parked(true);
            pane.show(false);
        }
        Some(RetainedDeck {
            tree: self.tree.clone(),
            active: self.active,
            next: self.next,
            zoom: self.zoom,
            panes,
            moving: Default::default(),
            finds: Default::default(),
        })
    }
}
impl RetainedDeck {
    pub(crate) fn keep_finds(&mut self, finds: find_bar::MovingFinds) {
        *self.finds.get_mut() = Some(finds);
    }
    pub(super) fn restore_finds(
        &self,
        view: &mut Workbench,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        if let Some(mut finds) = self.finds.take() {
            view.restore_page_finds(&mut finds, w, cx);
        }
    }
    pub(crate) fn available(&self) -> bool {
        self.panes.values().any(|p| !p.close_requested())
    }
    pub(crate) fn reap(&mut self) -> bool {
        let ended = self
            .panes
            .iter()
            .filter_map(|(&id, p)| p.close_requested().then_some(id))
            .collect::<Vec<_>>();
        for id in ended {
            if self.panes.len() == 1 {
                return false;
            }
            if self.active == id {
                let Some(next) = self.tree.focus_after_close(id) else {
                    return false;
                };
                self.active = next;
                self.zoom = false;
            }
            if !self.tree.close(id) {
                return false;
            }
            self.panes.remove(&id);
        }
        true
    }
    pub(super) fn ready_finds(&self) -> bool {
        self.finds
            .borrow()
            .as_ref()
            .is_none_or(find_bar::MovingFinds::ready)
    }
    pub(crate) fn ready(&self) -> bool {
        self.ready_finds()
            && self.panes.values().all(|p| p.ready())
            && self
                .moving
                .borrow()
                .as_ref()
                .is_none_or(|h| h.parked.values().all(Pane::ready_for_window_move))
    }
    pub(crate) fn first(&self) -> Rc<ghostty_host::transfer::Transfer> {
        self.panes[&self.active].clone()
    }
    pub(crate) fn attached(&self) -> bool {
        self.moving.borrow().is_none() && self.panes.values().all(|p| p.attached())
    }
    pub(super) fn restore_history(&self, deck: &mut Deck, w: &mut Window, cx: &mut App) -> bool {
        let mut moving = self.moving.borrow_mut();
        let Some(history) = moving.as_mut() else {
            return true;
        };
        // Preserve the original deadlines even when a Space change delays
        // handoff. On failure keep ownership until the source rolls back.
        history.prune(std::time::Instant::now());
        if !group::reattach_panes(history.parked.values_mut(), w, cx) {
            return false;
        }
        deck.moves = moving.take().unwrap();
        true
    }
    pub(crate) fn attach(
        &self,
        view: &mut Workbench,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) -> bool {
        if !self.first().attached() {
            return false;
        }
        let deck = &mut view.shells[0];
        let mut additional = BTreeMap::new();
        for (&id, token) in &self.panes {
            if id == self.active {
                continue;
            }
            let Some(pane) = token.attach(w, cx) else {
                return false;
            };
            terminals::configure(&pane);
            pane.view.reserve_action::<Info>();
            pane.allow_host_actions();
            additional.insert(id, pane);
        }
        if !deck.panes.contains_key(&0) || !self.restore_history(deck, w, cx) {
            return false;
        }
        let first = deck.panes.remove(&0).unwrap();
        additional.insert(self.active, first);
        deck.panes = additional;
        deck.tree = self.tree.clone();
        deck.active = self.active;
        deck.next = self.next;
        deck.zoom = self.zoom;
        for pane in deck.panes.values() {
            pane.set_parked(false);
        }
        deck.show(true);
        deck.publish_tab(w);
        deck.view.focus_handle(cx).focus(w, cx);
        // Mount both fields during window construction, before the first
        // frame can accept a Find Next event.
        self.restore_finds(view, w, cx);
        cx.notify();
        true
    }
}

fn snapshot_directory(directory: Option<PathBuf>, root: &std::path::Path) -> PathBuf {
    let Some(path) = directory.filter(|p| p.is_absolute()) else {
        return root.to_owned();
    };
    // Save the physical location of a live directory (e.g. /tmp on macOS).
    // Keep stale paths stale so load_windows can reject unavailable tabs.
    path.canonicalize()
        .ok()
        .filter(|p| p.is_dir() && p.to_str().is_some_and(|s| !s.chars().any(char::is_control)))
        .unwrap_or(path)
}

impl Deck {
    fn capture_tree(&self, node: &Node, root: &std::path::Path) -> Tree {
        match node {
            Node::Leaf(id) => {
                let p = &self.panes[id];
                Tree::Shell {
                    directory: snapshot_directory(p.restore_directory(), root),
                    title: p.titles.custom().unwrap_or_default().into(),
                    focused: *id == self.active,
                }
            }
            Node::Pair {
                horizontal,
                ratio,
                children,
                ..
            } => Tree::Pair {
                horizontal: *horizontal,
                ratio: *ratio,
                children: Box::new(children.each_ref().map(|c| self.capture_tree(c, root))),
            },
        }
    }
    pub(crate) fn capture_tab(&self, root: &std::path::Path, w: &Window) -> Tab {
        Tab {
            tree: self.capture_tree(&self.tree, root),
            title: self.titles.custom_tab().unwrap_or_default().into(),
            color: ghostty_host::titles::restored_color(w, 0),
            zoom: self.zoom,
        }
    }
}

#[::core::prelude::v1::test]
fn snapshot_directory_resolves_aliases_and_rejects_later_redirection() -> std::io::Result<()> {
    use std::{fs, os::unix::fs::symlink};
    use workbench_services::workspace::{Store, ordinary::Group};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let target = root.join("开发 目录");
    let alias = root.join("alias");
    fs::create_dir(&target)?;
    symlink(&target, &alias)?;
    let captured = snapshot_directory(Some(alias.clone()), &root);
    assert_eq!(captured, target);
    assert_eq!(fs::read_link(alias)?, target);
    let group = Group {
        tabs: vec![Tab {
            tree: Tree::Shell {
                directory: captured,
                title: String::new(),
                focused: true,
            },
            title: String::new(),
            color: 0,
            zoom: false,
        }],
        selected: 0,
        frame: [0., 0., 840., 530.],
        fullscreen: false,
        fullscreen_mode: None,
    };
    let store = Store::new(root.join("prefs"));
    store.save_windows(std::slice::from_ref(&group))?;
    assert_eq!(store.load_windows()?, [group]);
    let moved = root.join("moved");
    fs::rename(&target, &moved)?;
    assert_eq!(snapshot_directory(Some(target.clone()), &root), target);
    symlink(&moved, &target)?;
    assert!(store.load_windows()?.is_empty());
    assert_eq!(snapshot_directory(Some(".".into()), &root), root);
    assert_eq!(snapshot_directory(None, &root), root);
    Ok(())
}

#[cfg(debug_assertions)]
#[::core::prelude::v1::test]
fn snapshot_directory_uses_process_cwd_only_for_an_unknown_inherited_path() {
    use std::ffi::{CString, c_char};
    unsafe extern "C" {
        fn wb_fixture_launch_cwd(
            inherited: bool,
            known: *const c_char,
            expected: *const c_char,
        ) -> bool;
    }
    let cwd = std::env::current_dir().unwrap();
    let physical = CString::new(cwd.as_os_str().as_encoded_bytes()).unwrap();
    let known = c"/tmp";
    let unknown = std::ptr::null();
    // No shell, environment edits or process-wide chdir are needed.
    unsafe {
        assert!(wb_fixture_launch_cwd(true, unknown, physical.as_ptr()));
        assert!(wb_fixture_launch_cwd(false, unknown, unknown));
        for inherited in [false, true] {
            assert!(wb_fixture_launch_cwd(
                inherited,
                known.as_ptr(),
                known.as_ptr()
            ));
        }
    }
}
fn build(
    tree: Tree,
    leaf: &mut impl FnMut(PathBuf, String, bool) -> Option<usize>,
    divider: &mut usize,
) -> Option<Node> {
    Some(match tree {
        Tree::Shell {
            directory,
            title,
            focused,
        } => Node::Leaf(leaf(directory, title, focused)?),
        Tree::Pair {
            horizontal,
            ratio,
            children,
        } => {
            *divider += 1;
            let [a, b] = *children;
            Node::Pair {
                divider: *divider,
                horizontal,
                ratio,
                children: Box::new([build(a, leaf, divider)?, build(b, leaf, divider)?]),
            }
        }
    })
}
impl Workbench {
    pub(crate) fn restore_tab(&mut self, tab: Tab, w: &mut Window, cx: &mut Context<Self>) {
        let mut extra = BTreeMap::new();
        let mut active = 0;
        let mut first = String::new();
        let mut next = 0;
        let tree = build(
            tab.tree,
            &mut |dir, title, focused| {
                let id = next;
                next += 1;
                if focused {
                    active = id;
                }
                if id == 0 {
                    first = title;
                } else {
                    let mut p = if ghostty_host::titles::quick_host(w) {
                        let options = ghostty_host::ChildShell::quick(
                            ghostty_host::ChildContext::Split,
                            Some(&dir),
                        );
                        self.engine.child_shell(&options, w, cx)?
                    } else {
                        self.engine.for_directory(&dir).shell(w, cx)?
                    };
                    terminals::configure(&p);
                    p.allow_host_actions();
                    p.restore_title(title);
                    extra.insert(id, p);
                }
                Some(id)
            },
            &mut 0,
        );
        let Some(tree) = tree else {
            log::warn!("未能恢复全部分屏");
            return;
        };
        let deck = &mut self.shells[0];
        deck.panes.get_mut(&0).unwrap().restore_title(first);
        deck.panes.extend(extra);
        deck.tree = tree;
        deck.active = active;
        deck.next = next;
        deck.zoom = tab.zoom && deck.multiple();
        deck.set_tab_title(&tab.title);
        ghostty_host::titles::restored_color(w, tab.color);
        deck.show(true);
        deck.view.focus_handle(cx).focus(w, cx);
        cx.notify();
    }
}
