mod detach;
#[cfg(debug_assertions)]
mod expiry_probe;
mod grab;
mod group;
mod group_menu;
pub(crate) use group::Reunion;
mod placement;
#[cfg(debug_assertions)]
mod press_probe;
mod project_exit;
#[cfg(debug_assertions)]
mod service_probe;
mod services;
pub(crate) use services::Services;
pub(super) mod restore;
mod transfer;
mod transfer_history;
use super::*;
use std::{cell::Cell, collections::BTreeMap, ops::Deref, rc::Rc};
use workbench_core::split::{Divider, Node, Rect, Side};
#[derive(PartialEq, Eq, Clone, Copy)]
enum Removal {
    Park,
    Discard,
    RetireServicePane,
}
pub(super) struct Deck {
    tree: Node,
    panes: BTreeMap<usize, Pane>,
    next: usize,
    active: usize,
    pub(super) zoom: bool,
    pub(super) restored_tab: bool,
    // When the user cancels a save prompt after EOF, that single callback
    // must not present the same sheet again at every tick.
    close_reviewed: Option<usize>,
    frame: Rc<Cell<Bounds<Pixels>>>,
    geometry: Rc<std::cell::RefCell<workbench_core::split::Layout>>,
    drag: Option<Divider>,
    moves: grab::Moves,
    grab: Option<grab::Grab>,
    handles: Vec<(usize, bool)>,
    outgoing: Option<Rc<()>>,
    exchange: Option<Rc<transfer_history::Exchange>>,
    incoming: Option<(std::rc::Weak<()>, Rect)>,
}
impl From<Pane> for Deck {
    fn from(p: Pane) -> Self {
        Self::single(p, 0)
    }
}
impl Deck {
    fn single(p: Pane, id: usize) -> Self {
        p.allow_host_actions();
        Self {
            tree: Node::Leaf(id),
            panes: BTreeMap::from([(id, p)]),
            next: id + 1,
            active: id,
            zoom: false,
            restored_tab: false,
            close_reviewed: None,
            frame: Default::default(),
            geometry: Default::default(),
            drag: None,
            moves: Default::default(),
            grab: None,
            handles: Vec::new(),
            exchange: None,
            incoming: None,
            outgoing: None,
        }
    }
}
impl Deref for Deck {
    type Target = Pane;
    fn deref(&self) -> &Pane {
        &self.panes[&self.active]
    }
}
impl Deck {
    pub(super) fn publish_tab(&self, w: &Window) {
        if self.multiple() {
            let layout = self.tree.layout();
            ghostty_host::titles::publish_script_tab(
                w,
                Some(self),
                layout.panes.iter().map(|(id, _)| &self.panes[id]),
            );
        } else {
            ghostty_host::titles::publish_script_tab(w, Some(self), self.leaves());
        }
    }
    pub fn leaves(&self) -> impl Iterator<Item = &Pane> {
        self.panes.values()
    }
    // A closed split can still own a search while an undo or redo entry
    // retains its PTY. Keep it out of normal event and notification routing.
    pub(super) fn find_owners(&self) -> impl Iterator<Item = &Pane> {
        self.leaves().chain(self.moves.parked.values())
    }
    // Focus comes first, then the visible tree order, which can differ
    // from creation order after left/up splits and drag-and-drop.
    pub(super) fn checkpoint_order(&self) -> impl Iterator<Item = &Pane> {
        let rest = self
            .multiple()
            .then(|| self.tree.layout().panes)
            .into_iter()
            .flatten()
            .filter(|(id, _)| *id != self.active)
            .map(|(id, _)| &self.panes[&id]);
        std::iter::once(&**self).chain(rest)
    }
    pub fn select_focus(&mut self, focus: &FocusHandle, cx: &App) -> bool {
        if let Some((id, _)) = self
            .panes
            .iter()
            .find(|(_, p)| &p.view.focus_handle(cx) == focus)
        {
            self.active = *id;
            self.zoom = false;
            true
        } else {
            false
        }
    }
    pub(crate) fn leftmost(&self) -> &Pane {
        let mut node = &self.tree;
        loop {
            match node {
                Node::Leaf(id) => return &self.panes[id],
                Node::Pair { children, .. } => node = &children[0],
            }
        }
    }
    pub fn primary(&self) -> bool {
        self.active == 0 && !self.needs_launch()
    }
    pub fn busy(&self) -> bool {
        self.panes.values().any(Pane::busy)
    }
    pub fn show(&self, show: bool) {
        for (id, p) in &self.panes {
            p.show(show && (!self.zoom || *id == self.active))
        }
    }
    pub fn poll_titles(&mut self) -> bool {
        let mut changed = false;
        let mut override_title = None;
        for p in self.panes.values_mut() {
            let before = p.titles.custom_tab().map(str::to_owned);
            if p.poll_titles() {
                changed = true;
                if before.as_deref() != p.titles.custom_tab() {
                    override_title = Some(p.titles.custom_tab().unwrap_or_default().to_owned());
                }
            }
        }
        if let Some(title) = override_title {
            self.set_tab_title(&title);
        }
        changed
    }
    pub(super) fn set_tab_title(&mut self, title: &str) {
        for pane in self.panes.values_mut() {
            pane.set_tab_title(title);
        }
    }
    pub fn multiple(&self) -> bool {
        self.panes.len() > 1
    }
    pub fn focused_pane(&self, w: &Window, cx: &App) -> Option<&Pane> {
        self.panes.get(&self.focus_id(w, cx)?)
    }
    pub fn focus_id(&self, w: &Window, cx: &App) -> Option<usize> {
        self.panes
            .iter()
            .find_map(|(id, p)| p.view.focus_handle(cx).is_focused(w).then_some(*id))
    }
    fn remove_leaf(&mut self, id: usize, removal: Removal) -> bool {
        let next = self.tree.focus_after_close(id);
        if !self.multiple() || !self.panes.contains_key(&id) {
            return false;
        }
        if removal == Removal::Park {
            self.record_change();
        }
        if !self.tree.close(id) {
            return false;
        }
        self.exchange = None;
        self.grab = None;
        self.drag = None;
        match removal {
            Removal::Park => {
                self.park_leaf(id);
                self.moves.prune(std::time::Instant::now());
            }
            Removal::Discard | Removal::RetireServicePane => {
                if removal == Removal::RetireServicePane {
                    self.moves.retire_service_pane(id, Some(&self.tree));
                } else {
                    self.moves = Default::default();
                }
                self.panes.remove(&id);
            }
        }
        if self.active == id {
            self.active = next.expect("remaining leaf");
            self.zoom = false;
        }
        true
    }
    fn resize(&mut self, point: Point<Pixels>) {
        let Some(d) = self.drag else { return };
        let frame = self.frame.get();
        let offset = point - frame.origin;
        let (position, span) = if d.horizontal {
            (f32::from(offset.x) - d.bounds.x, d.bounds.w)
        } else {
            (f32::from(offset.y) - d.bounds.y, d.bounds.h)
        };
        if self.tree.drag(d.id, position, span) {
            self.exchange = None;
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum Operation {
    Add(Side),
    Move(Side),
    Cycle(bool),
    Resize(Side, u16),
    Equal,
    Zoom,
    Remove,
}
impl Workbench {
    pub(super) fn deck(&self) -> Option<&Deck> {
        if let Some(i) = self.pages.selected {
            self.pages.extra.get(i)
        } else if !self.tools.visible {
            self.shells.get(self.active).filter(|p| !p.needs_launch())
        } else {
            self.tools.deck()
        }
    }
    pub(super) fn deck_mut(&mut self) -> Option<&mut Deck> {
        if let Some(i) = self.pages.selected {
            self.pages.extra.get_mut(i)
        } else if !self.tools.visible {
            self.shells
                .get_mut(self.active)
                .filter(|p| !p.needs_launch())
        } else {
            self.tools.deck_mut()
        }
    }
    // A find field can own keyboard focus on behalf of the exiting PTY.
    // Detach only that field, leaving file search and sibling queries live.
    fn release_leaf_find(&mut self, owner: FocusHandle, w: &Window, cx: &App) -> bool {
        let searching =
            self.search_terminal == Some(true) && self.search_origin.as_ref() == Some(&owner);
        let focused =
            owner.is_focused(w) || (searching && self.search.view.focus_handle(cx).is_focused(w));
        if searching {
            self.end_active_find();
        }
        focused
    }

    // Only consume a close callback. An exited child may still be displaying
    // its last output while wait-after-command waits for a key.
    fn reap_ordinary_split(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let d = &self.shells[0];
        if !d.multiple() {
            return;
        }
        let Some(id) = d
            .panes
            .iter()
            .find_map(|(&id, p)| p.close_requested().then_some(id))
        else {
            return;
        };
        let focused = self.release_leaf_find(d.panes[&id].view.focus_handle(cx), w, cx);
        let d = &mut self.shells[0];
        if d.remove_leaf(id, Removal::Discard) {
            d.publish_tab(w);
            d.show(true);
            if focused {
                let target = d.view.focus_handle(cx);
                self.switch_find(&target, w, cx);
                target.focus(w, cx);
            }
            cx.notify();
        }
    }
    pub(super) fn poll_split(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let now = std::time::Instant::now();
        for d in self
            .shells
            .iter_mut()
            .chain(&mut self.pages.extra)
            .chain(self.tools.tree.raw_mut())
        {
            d.moves.prune(now);
            if d.exchange.as_ref().is_some_and(|e| !e.valid()) {
                d.exchange = None;
            }
        }
        self.tools.tree.vacant.prune(now);
        self.poll_handles(cx);
        if self.clip.is_some() {
            self.poll_clip(w, cx);
            return;
        }
        if let Some(d) = self.deck()
            && d.grab.is_none()
        {
            for (&id, pane) in &d.panes {
                if pane.take_hover_focus()
                    && (id == d.active || !self.solo_service())
                    && self.modal.is_none()
                    && !self.source.composing()
                {
                    pane.view.focus_handle(cx).focus(w, cx);
                }
            }
        }
        if self.mode == Mode::Ordinary {
            let deck = &self.shells[0];
            for p in deck.panes.values() {
                ghostty_host::titles::poll_resize(p, !deck.multiple() && self.modal.is_none());
            }
        }
        if self.modal.is_some() {
            return;
        }
        if self.mode == Mode::Ordinary {
            self.sync_split(w, cx);
            self.reap_ordinary_split(w, cx);
        } else if self.mode.dynamic() && self.reap_project_terminal(w, cx) {
            return;
        }
        self.present_requested(w, cx);
        self.poll_clip(w, cx);
        if self.modal.is_some() {
            return;
        }
        self.sync_badges(cx);
        self.poll_inspectors(w, cx);
        self.sync_split(w, cx);
        for _ in 0..64 {
            let Some(action) = self
                .deck()
                .and_then(|d| d.focused_pane(w, cx))
                .and_then(Pane::take_host_action)
            else {
                break;
            };
            if !self.host_binding(&action, w, cx) || self.modal.is_some() {
                break;
            }
        }
    }
    fn solo_service(&self) -> bool {
        self.tools.visible && !self.tools.tasks_visible && self.tools.displayed_role().is_some()
    }
    pub(super) fn sync_split(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.solo_service() {
            return;
        }
        let Some(d) = self.deck() else { return };
        let focus = d
            .focused_pane(w, cx)
            .map(|p| p.view.focus_handle(cx))
            .or_else(|| {
                self.split_finds
                    .iter()
                    .find(|f| f.field.view.focus_handle(cx).is_focused(w))
                    .map(|f| f.origin.clone())
            });
        if let Some(focus) = focus {
            self.select_split_find(&focus, w, cx);
        } else if self.file_find_available()
            && (self.parked_document.is_some() || self.search_terminal == Some(true))
        {
            let doc = self.doc().view.focus_handle(cx);
            if doc.is_focused(w)
                || self
                    .parked_document
                    .as_ref()
                    .is_some_and(|p| p.field.view.focus_handle(cx).is_focused(w))
            {
                self.switch_find(&doc, w, cx);
            }
        }
    }

    pub(super) fn select_split_find(
        &mut self,
        focus: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.deck_mut() else { return };
        if &d.view.focus_handle(cx) != focus {
            if !d.select_focus(focus, cx) {
                return;
            }
            self.verified = false;
            self.draft_target = None;
            if self.mode == Mode::Interactive
                && self.pages.selected.is_none()
                && !self.tools.visible
            {
                self.finder.input.bind_query(&self.shells[self.active])
            }
            if self.search_terminal == Some(false) && !self.file_find_available() {
                self.clear_find();
            }
            cx.notify();
        }
        self.switch_find(focus, w, cx);
    }
    pub(super) fn split(&mut self, op: Operation, w: &mut Window, cx: &mut Context<Self>) {
        self.split_configured(op, None, w, cx)
    }
    pub(super) fn split_configured(
        &mut self,
        op: Operation,
        script: Option<&ghostty_host::scripting::Request>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() {
            return;
        }
        self.sync_split(w, cx);
        let Some(d) = self.deck() else { return };
        if d.focus_id(w, cx).is_none() {
            return;
        }
        if self.tools.visible {
            if matches!(op, Operation::Remove) {
                self.close_service(true, w, cx);
                return;
            }
            if self.solo_service() && !matches!(op, Operation::Add(_)) {
                return;
            }
        }
        let removed_primary = matches!(op, Operation::Remove)
            && d.primary()
            && self.pages.selected.is_none()
            && !self.tools.visible;
        let new = if matches!(op, Operation::Add(_)) {
            let pane = if self.mode == Mode::Ordinary && script.is_none() {
                let child = d.inherited_shell(ghostty_host::ChildContext::Split);
                self.engine.child_shell(&child, w, cx)
            } else {
                let engine = script
                    .and_then(|r| r.details()?.directory)
                    .or_else(|| d.directory())
                    .filter(|p| p.is_dir())
                    .map(|p| self.engine.for_directory(&p))
                    .unwrap_or_else(|| self.engine.clone());
                match script {
                    Some(r) => r.shell(&engine, w, cx),
                    None => engine.shell(w, cx),
                }
            };
            let Some(p) = pane else {
                self.notice = "无法启动 Shell".into();
                cx.notify();
                return;
            };
            terminals::configure(&p);
            p.allow_host_actions();
            // A tools console or standalone page has no project browser.
            if self.mode != Mode::Ordinary && !self.tools.visible && self.pages.selected.is_none() {
                p.enable_paths(&self.session.root);
            }
            Some(p)
        } else {
            None
        };
        if self.search_terminal == Some(false) && !self.file_find_available() {
            self.end_active_find();
        }
        let d = self.deck_mut().unwrap();
        let id = d.active;
        d.grab = None;
        d.drag = None;
        match op {
            Operation::Add(side) => {
                let number = d.next;
                d.record_change();
                if !d.tree.split(id, number, side) {
                    return;
                }
                let mut pane = new.unwrap();
                if let Some(title) = d.titles.custom_tab() {
                    pane.set_tab_title(title);
                }
                d.panes.insert(number, pane);
                d.active = number;
                d.next += 1;
                d.zoom = false;
            }
            Operation::Move(side) => {
                if let Some(n) = d.tree.neighbor(id, side) {
                    d.active = n;
                    d.zoom &= ghostty_host::keep_zoom_on_navigation()
                }
            }
            Operation::Cycle(back) => {
                d.active = d.tree.next(id, back).unwrap_or(id);
                d.zoom &= ghostty_host::keep_zoom_on_navigation()
            }
            Operation::Resize(side, amount) => {
                let size = d.frame.get().size;
                if !d.tree.resize(
                    id,
                    side,
                    amount.into(),
                    f32::from(if side.horizontal() {
                        size.width
                    } else {
                        size.height
                    }),
                ) {
                    // No divider on this axis. Keep zoom and focus intact.
                    return;
                }
                d.exchange = None;
                d.zoom = false;
            }
            Operation::Equal => {
                d.exchange = None;
                d.tree.equalize()
            }
            Operation::Zoom => d.zoom = d.multiple() && !d.zoom,
            Operation::Remove => {
                if !d.remove_leaf(id, Removal::Park) {
                    return;
                }
            }
        }
        d.show(true);
        d.publish_tab(w);
        let focus = d.view.focus_handle(cx);
        focus.focus(w, cx);
        self.switch_find(&focus, w, cx);
        if matches!(op, Operation::Add(_) | Operation::Remove) {
            self.split_edited(w, cx);
        }
        if removed_primary && let Some(tab) = self.terminals.tabs.get_mut(self.active) {
            self.shells[self.active].remember_primary(tab.clone());
            tab.codex = false;
            tab.session = None;
            if let Some(directory) = self.shells[self.active].directory() {
                tab.directory = directory
            }
            self.remember_files();
        }
        self.verified = false;
        self.draft_target = None;
        if self.mode == Mode::Interactive && self.pages.selected.is_none() && !self.tools.visible {
            self.finder.input.bind_query(&self.shells[self.active])
        }
        cx.notify();
    }
    fn split_leaf(&self, d: &Deck, id: usize, shade: Option<Rgba>, cx: &Context<Self>) -> Div {
        // The inspector and service header sit outside the terminal's focus
        // overlay. Keep the drag handle above it even in an inactive pane.
        let surface = self.terminal_surface(&d.panes[&id], cx, |content| {
            let content = content.when_some(shade, |content, color| {
                content.child(div().absolute().inset_0().bg(color))
            });
            if d.zoom || self.solo_service() || (!d.multiple() && self.mode != Mode::Ordinary) {
                content
            } else {
                d.handle(id, content, cx)
            }
        });
        if !self.tools.visible {
            return surface;
        }
        Self::panel()
            .flex_1()
            .when_some(self.tools.tree.role_of(id), |leaf, role| {
                leaf.child(self.service_toolbar(role, cx))
                    .child(div().h(px(1.)).flex_none().bg(theme::rule()))
            })
            .child(surface)
    }
    pub(super) fn split_view(&self, d: &Deck, cx: &Context<Self>) -> Div {
        if (!d.multiple() && self.mode != Mode::Ordinary) || d.zoom || self.solo_service() {
            return self.split_leaf(d, d.active, None, cx);
        }
        self.placed_splits(d, cx)
    }
    pub(super) fn drag_split(&self, layout: Div, cx: &Context<Self>) -> Div {
        if self.deck().is_some_and(|d| d.grab.is_some()) {
            return self.grab_layer(layout, cx);
        }
        if let Some(drag) = self.inspector_drag.clone() {
            return layout.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor_row_resize()
                    .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
                        if e.pressed_button == Some(MouseButton::Left) {
                            drag.resize(e.position.y)
                        } else {
                            s.inspector_drag = None;
                        }
                        cx.notify();
                    })),
            );
        }
        if !self.deck().is_some_and(|d| d.drag.is_some()) {
            return layout;
        }
        layout.child(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                    if let Some(d) = s.deck_mut() {
                        if e.pressed_button == Some(MouseButton::Left) {
                            d.resize(e.position)
                        } else {
                            d.drag = None
                        }
                    }
                    cx.notify();
                })),
        )
    }
    pub(super) fn finish_split(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some(drag) = self.inspector_drag.take() {
            drag.resize(e.position.y);
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if let Some(d) = self.deck_mut()
            && d.drag.is_some()
        {
            d.resize(e.position);
            d.drag = None;
            cx.notify();
            cx.stop_propagation()
        }
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn split_check(
        &mut self,
        n: u32,
        origin_pid: &mut u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        macro_rules! fire {
            ($a:expr) => {{
                w.dispatch_action(Box::new($a), cx);
                true
            }};
        }
        let Some(d) = self.deck() else {
            return cx.quit();
        };
        if n >= 108 {
            return self.resize_positions(n - 108, w, cx);
        }
        if n < 100 {
            w.refresh();
            self.shells[0].request_test_frame();
        }
        let ok = match n {
            1 => {
                let file = cx
                    .global::<fonts::SettingsStore>()
                    .0
                    .as_ref()
                    .unwrap()
                    .terminal_config()
                    .unwrap();
                std::fs::write(file, "drag-handle = always\nsplit-preserve-zoom = navigation\nresize-overlay-position = bottom-right\nresize-overlay-duration = 3s\nsplit-divider-color = 112233\nunfocused-split-fill = 445566\nunfocused-split-opacity = 0.65\n").unwrap();
                self.terminal_config(false, cx);
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            // Cursor-home can put the next progress report on top of LEFT.
            // Verify the rendered inverse run (not just the PTY echo of its
            // escape sequence) before typing the persistent pane marker.
            3 => {
                d.fixture_binding(c"text:\\x1b[?1000h\\x1b[1;1H\\x1b[7m中文Search\\x1b[0m plain\\r")
            }
            4 => d.fixture_pointer(5) && d.probe(c"LEFT", c"RIGHT", true),
            5 => d.fixture_binding(c"text:\\x1b[?1000l\\r") && fire!(menu::SplitRight),
            9 => {
                let c = ghostty_host::status::split_colors();
                let valid =
                    c.divider == 0x112233 && c.fill == 0x445566 && (c.opacity - 0.35).abs() < 0.001;
                eprintln!("Split colors={c:?} valid={valid}");
                valid && d.active == 1 && d.probe(c"RIGHT", c"LEFT", true)
            }
            10 | 12 => d.fixture_pointer(n),
            14 => {
                if d.active != 2 || !d.ready() {
                    return cx.quit();
                }
                let pid = d.fixture_pid();
                let valid = pid > 0
                    && self.undo_move(false, w, cx)
                    && self.deck().unwrap().panes.len() == 2
                    && self.undo_move(true, w, cx)
                    && self.deck().unwrap().fixture_pid() == pid;
                eprintln!("New split undo_redo={valid}");
                valid
            }
            16 => d.active == 2 && d.probe(c"BELOW", c"RIGHT", true),
            17 => {
                let active = d.view.focus_handle(cx);
                let other = &d.panes[&1];
                if !d.fixture_binding(c"toggle_window_float_on_top") {
                    return cx.quit();
                }
                other.view.focus_handle(cx).focus(w, cx);
                active.focus(w, cx);
                true
            }
            19 => {
                let isolated = !ghostty_host::titles::floating(Some(w));
                if isolated {
                    eprintln!("Binding stale_focus=true");
                }
                isolated && d.active == 2 && d.fixture_modifiers(&d.panes[&0], &d.panes[&1], false)
            }
            20 => {
                *origin_pid = d.panes[&0].fixture_pid();
                let ok = d.panes.len() == 3
                    && *origin_pid > 0
                    && d.panes[&0].probe(c"LEFT", c"RIGHT", false)
                    && d.panes[&1].probe(c"RIGHT", c"BELOW", false)
                    && d.panes[&2].probe(c"BELOW", c"LEFT", false);
                eprintln!(
                    "Split capture active={} frame={:?} colors={:?}",
                    d.active,
                    d.frame.get(),
                    ghostty_host::status::split_colors()
                );
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(d, c"nested-split");
                ok
            }
            21 => {
                let first = d.panes[&0].view.focus_handle(cx);
                let bottom = d.view.focus_handle(cx);
                first.focus(w, cx);
                self.act(Op::Find, w, cx);
                let routed = self.search_origin.as_ref() == Some(&first)
                    && self.search_terminal == Some(true);
                self.act(Op::Close, w, cx);
                let restored =
                    self.search_terminal.is_none() && first.is_focused(w) && self.modal.is_none();
                bottom.focus(w, cx);
                routed && restored && fire!(menu::SelectUp)
            }
            22 => {
                d.panes[&0].fixture_binding(c"text:\\x1b]9;4;1;37\\x07\\r")
                    && d.panes[&1].fixture_binding(c"text:\\x1b]9;4;3\\x07\\r")
                    && d.panes[&2].fixture_binding(c"text:\\x1b]9;4;4\\x07\\r")
            }
            25 => {
                use ghostty_host::progress::State;
                let isolated = d.panes[&0]
                    .progress()
                    .is_some_and(|p| p.state == State::Normal && p.percent == Some(37))
                    && d.panes[&1]
                        .progress()
                        .is_some_and(|p| p.state == State::Indeterminate && p.percent.is_none())
                    && d.panes[&2]
                        .progress()
                        .is_some_and(|p| p.state == State::Paused && p.percent == Some(100));
                let accessible = (0..3).all(|i| d.panes[&i].fixture_accessible(i as u32));
                eprintln!("AX progress={accessible}");
                let isolated = isolated && accessible;
                eprintln!("Progress isolated={isolated}");
                isolated
                    && d.panes[&0].probe(c"LEFT", c"RIGHT", false)
                    && d.panes[&1].fixture_binding(c"text:\\x1b]9;4;2;56\\x07\\r")
            }
            28 => {
                let overlay = d.panes[&0].resize_overlay();
                let [columns, rows, _, _] = d.panes[&0].metrics();
                let sized = overlay
                    .is_some_and(|o| o.position == 6 && o.columns == columns && o.rows == rows);
                eprintln!("Resize overlay={overlay:?} matched={sized}");
                if !sized {
                    return cx.quit();
                }
                let error = d.panes[&1].progress().is_some_and(|p| {
                    p.state == ghostty_host::progress::State::Error && p.percent == Some(56)
                });
                eprintln!("Progress error={error}");
                error
                    && d.leaves()
                        .all(|p| p.fixture_binding(c"text:\\x1b]9;4;0\\x07\\r"))
            }
            32 => {
                let cleared = d.leaves().all(|p| p.progress().is_none());
                eprintln!("Progress cleared={cleared}");
                cleared && d.panes[&0].probe(c"LEFT", c"RIGHT", false)
            }
            24 => d.active == 1 && d.fixture_binding(c"resize_split:left,17"),
            26 => d.tree.layout().dividers[0].ratio < 0.5 && d.fixture_binding(c"equalize_splits"),
            29 => d.tree.layout().dividers[0].ratio == 0.5 && fire!(menu::ZoomSplit),
            33 => {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(d, c"split-zoom");
                d.zoom
                    && d.active == 1
                    && d.fixture_modifiers(&d.panes[&0], &d.panes[&2], true)
                    && d.probe(c"RIGHT", c"BELOW", false)
            }
            34 => d.fixture_binding(c"goto_split:next"),
            37 => {
                eprintln!("Zoom navigation retained={}", d.zoom && d.active == 2);
                d.zoom && d.active == 2 && d.fixture_binding(c"toggle_split_zoom")
            }
            40 => !d.zoom && d.active == 2 && d.fixture_binding(c"close_surface"),
            43 => {
                let ok = matches!(self.modal, Some(Modal::CloseSplit(_)))
                    && ghostty_host::titles::fixture_terminal_alert(w, false);
                eprintln!("Binding close_review={ok}");
                ghostty_host::titles::close_prompt(
                    w,
                    ghostty_host::titles::ClosePrompt::TestCancel,
                );
                ok
            }
            46 => d.panes.len() == 3 && fire!(CloseWindow),
            48 => {
                ghostty_host::titles::close_prompt(w, ghostty_host::titles::ClosePrompt::TestClose);
                true
            }
            49 => d.panes.len() == 2 && fire!(menu::UndoEdit),
            50 => {
                let retained =
                    d.panes.len() == 3 && d.active == 2 && d.probe(c"BELOW", c"RIGHT", false);
                eprintln!("Close split undo={retained}");
                retained && fire!(menu::RedoEdit)
            }
            51 => d.panes.len() == 2 && d.active == 1 && fire!(CloseWindow),
            53 => {
                ghostty_host::titles::close_prompt(w, ghostty_host::titles::ClosePrompt::TestClose);
                true
            }
            56 => {
                let same = d.fixture_pid() == *origin_pid;
                let left = d.probe(c"LEFT", c"RIGHT", false);
                eprintln!("Split before tab same_pid={same} left_visible={left}");
                d.primary() && !d.multiple() && same && left && d.fixture_binding(c"new_tab")
            }
            60 => {
                self.pages.selected == Some(0)
                    && self.pages.visible_slots() == [0, 2, 1]
                    && self.host_binding("move_tab:1", w, cx)
                    && self.pages.visible_slots() == [0, 1, 2]
                    && fire!(menu::SplitLeft)
            }
            65 => {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(d, c"page-split");
                d.multiple() && d.active == 1 && self.exercise_grab(w, cx)
            }
            66 => {
                let moved =
                    d.active == 1 && d.tree.neighbor(1, Side::Right) == Some(0) && d.grab.is_none();
                eprintln!("Move split pointer={moved}");
                moved
                    && d.fixture_binding(c"clear_screen")
                    && d.probe(c"双击Shift😀e\u{301}🇨🇳", c"LEFT", true)
            }
            68 => {
                if !d.fixture_binding(c"select_all") || !d.fixture_accessible(68) {
                    return cx.quit();
                }
                let seed = self.finder.input.fixture_shift(d).unwrap_or_default();
                let cleared = !d.has_terminal_selection();
                eprintln!("Shift seed_length={} cleared={cleared}", seed.len());
                if !cleared || !seed.contains("双击Shift") {
                    return cx.quit();
                }
                self.open_finder(seed, w, cx);
                self.modal == Some(Modal::Finder)
                    && self.finder.query.text
                    && self.pages.selected.is_none()
            }
            71 => {
                let ok = self.finder.query.pattern.contains("双击Shift") && self.search_probe(cx);
                self.act(Op::Escape, w, cx);
                if ok {
                    eprintln!("Shift retained=true workspace=true focused=true");
                }
                ok && self.modal.is_none()
            }
            73 => {
                let project = self.pages.selected.is_none() && !self.tools.visible;
                let split = self.pages.extra.first().is_some_and(Deck::multiple);
                let same = d.fixture_pid() == *origin_pid;
                let ready = d.ready();
                let left = d.probe(c"LEFT", c"RIGHT", false);
                eprintln!(
                    "Split after search project={project} extra_split={split} same_pid={same} ready={ready} left_visible={left}"
                );
                project && split && same && ready && left && fire!(menu::NewPage)
            }
            75 => {
                if self.pages.selected != Some(1) || self.pages.visible_slots() != [0, 3, 1, 2] {
                    return cx.quit();
                }
                let stale = self.pages.plan(3, page_close::Scope::Right).unwrap();
                if !self.host_binding("move_tab:2", w, cx) {
                    return cx.quit();
                }
                self.finish_pages(stale, w, cx);
                let ok = self.pages.visible_slots() == [0, 1, 2, 3]
                    && self.pages.selected == Some(1)
                    && self.pages.extra[0].multiple();
                eprintln!("Project tabs current=true moved=true stale_close_rejected={ok}");
                ok && self.deck().unwrap().fixture_binding(c"goto_tab:3")
            }
            78 => {
                if self.pages.selected == Some(0) {
                    eprintln!("Binding new_tab=true goto_tab=true");
                }
                self.request_pages(2, page_close::Scope::Right, w, cx);
                let prompted = matches!(self.modal, Some(Modal::ClosePages(_)));
                self.act(Op::Escape, w, cx);
                prompted && self.pages.extra.len() == 2
            }
            80 => {
                self.request_pages(2, page_close::Scope::Right, w, cx);
                matches!(self.modal, Some(Modal::ClosePages(_)))
            }
            81 => {
                ghostty_host::titles::close_prompt(w, ghostty_host::titles::ClosePrompt::TestClose);
                true
            }
            84 => {
                if self.modal.is_some()
                    || self.pages.extra.len() != 1
                    || self.pages.selected != Some(0)
                {
                    return cx.quit();
                }
                eprintln!("Native tabs right_confirm=true");
                self.request_pages(2, page_close::Scope::Others, w, cx);
                self.act(Op::Confirm, w, cx);
                self.pages.visible_slots() == [2]
                    && self.shells.iter().all(|d| d.exited())
                    && self.pages.extra[0].multiple()
            }
            85 => {
                self.open_search(true, w, cx);
                true
            }
            86 => {
                let _ = d.fixture_binding(c"end_search");
                self.search_terminal == Some(true)
            }
            88 => {
                eprintln!(
                    "Terminal search callback closed={}",
                    self.search_terminal.is_none()
                );
                self.search_terminal.is_none() && fire!(First)
            }
            92 => self.pages.selected == Some(0) && d.probe(c"STILL-LIVE", c"LEFT", true),
            96 => {
                if !d.probe(c"STILL-LIVE", c"LEFT", false) {
                    return cx.quit();
                }
                self.select_page(0, w, cx);
                self.pages.visible_slots() == [0, 2]
            }
            101 => {
                if !d.exited() && d.ready() && self.pages.extra[0].multiple() {
                    eprintln!(
                        "Page scope right=true others=true cancel=true isolated=true reopen=true"
                    );
                    eprintln!(
                        "Splits nested=true isolated=true navigate=true resize=true equal=true zoom=true cancel=true close=true page=true"
                    );
                }
                true
            }
            _ => true,
        };
        if !ok {
            eprintln!("Split failed step={n}");
            cx.quit()
        }
    }
}

impl Workbench {
    pub(super) fn inspector_panes(&self) -> impl Iterator<Item = &Pane> {
        self.deck()
            .filter(|_| !self.tools.visible)
            .into_iter()
            .flat_map(Deck::leaves)
            .chain(self.tools.service_panes())
    }
    pub(super) fn inspector_target(&self, w: &Window, cx: &App) -> Option<&Pane> {
        self.inspector_panes()
            .find(|p| p.inspector_focused(w, cx))
            .or_else(|| self.focused_terminal(w, cx))
    }
    pub(super) fn poll_inspectors(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut error = None;
        for p in self.inspector_panes() {
            match p.poll_inspector(w, cx) {
                Ok(true) => cx.notify(),
                Err(e) => error = Some(e),
                _ => {}
            }
        }
        if let Some(e) = error {
            self.notice = e.into();
            cx.notify();
        }
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn inspector_check(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.shells[0];
        w.refresh();
        pane.request_test_frame();
        if std::env::var_os("WB_EXPORT_TEST").is_some() {
            match step {
                3 | 18 => {
                    if !pane.fixture_export() {
                        eprintln!("Export sheet failed step={step}");
                        cx.quit();
                    }
                }
                34 => self.close_authorized(w, cx),
                _ => {}
            }
            return;
        }
        let ok = match step {
            1 => {
                pane.view.focus_handle(cx).focus(w, cx);
                true
            }
            4 => {
                self.fonts.metrics = pane.metrics();
                w.dispatch_action(Box::new(menu::Inspector), cx);
                pane.ready()
            }
            9 => {
                let exported = pane.fixture_export();
                eprintln!("Inspector export={exported}");
                let drawn = pane.inspector_drawn() && exported;
                let h = pane.metrics()[1];
                let size = self.fonts.metrics[1];
                eprintln!(
                    "Inspector visible={} drawn={drawn} rows={h}/{size} focused={} error={}",
                    pane.inspector_view().is_some(),
                    pane.inspector_focused(w, cx),
                    self.notice
                );
                if let Some((_, layout)) = pane.inspector_view() {
                    let b = layout.bounds.get();
                    layout.resize(b.origin.y + b.size.height * 0.72);
                    cx.notify();
                }
                drawn && h > 0 && h < size && self.shells[1].inspector_view().is_none()
            }
            15 => {
                let h = pane.metrics()[1];
                eprintln!("Inspector adjusted rows={h}");
                w.dispatch_action(Box::new(menu::Inspector), cx);
                h * 10 > self.fonts.metrics[1] * 6 && h < self.fonts.metrics[1]
            }
            22 => {
                eprintln!(
                    "Inspector restored={:?} ready={}",
                    pane.metrics(),
                    pane.ready()
                );
                w.dispatch_action(Box::new(menu::Inspector), cx);
                pane.inspector_view().is_none()
                    && pane.metrics() == self.fonts.metrics
                    && pane.ready()
            }
            30 => {
                if pane.inspector_drawn() {
                    eprintln!(
                        "Inspector metal=true resize=true isolated=true restored=true reopened=true"
                    );
                }
                self.close_authorized(w, cx);
                return;
            }
            _ => true,
        };
        if !ok {
            eprintln!("Inspector failed step={step}");
            cx.quit();
        }
    }
}
