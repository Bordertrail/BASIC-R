use super::*;

pub(super) struct Grab {
    image: Option<ghostty_host::transfer::DragImage>,
    source: usize,
    position: Point<Pixels>,
}
impl Deck {
    fn zone(&self, grab: &Grab) -> Option<(usize, Side, Rect)> {
        let frame = self.frame.get();
        let pos = grab.position - frame.origin;
        self.geometry
            .borrow()
            .drop_zone(grab.source, f32::from(pos.x), f32::from(pos.y))
    }
    pub(super) fn preview(&self, body: Div) -> Div {
        let Some(r) = self
            .grab
            .as_ref()
            .and_then(|g| self.zone(g))
            .map(|(_, _, r)| r)
            .or_else(|| {
                self.incoming
                    .as_ref()
                    .and_then(|(ticket, r)| ticket.upgrade().map(|_| *r))
            })
        else {
            return body;
        };
        body.child(
            div()
                .absolute()
                .left(px(r.x))
                .top(px(r.y))
                .w(px(r.w))
                .h(px(r.h))
                .bg(rgb(ghostty_host::system_accent()).opacity(0.3)),
        )
    }
    pub(super) fn handle(&self, id: usize, body: Div, cx: &Context<Workbench>) -> Div {
        let Some((_, visible)) = self.handles.iter().find(|(i, _)| *i == id) else {
            return body;
        };
        let pane = self.panes[&id].view.focus_handle(cx);
        body.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id(("grab-terminal", id))
                        .group("split-grab")
                        .occlude()
                        .cursor(CursorStyle::OpenHand)
                        .w(px(80.))
                        .h(px(12.))
                        .flex()
                        .justify_center()
                        .child(
                            chrome::icon("ellipsis", INK, 10)
                                .relative()
                                .top(px(-3.))
                                .opacity(
                                    if *visible
                                        || self.grab.as_ref().is_some_and(|g| g.source == id)
                                    {
                                        0.3
                                    } else {
                                        0.
                                    },
                                )
                                .group_hover("split-grab", |d| d.opacity(0.8)),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                if s.modal.is_some() {
                                    return;
                                }
                                let Some(d) = s.deck_mut() else { return };
                                if !d
                                    .panes
                                    .get(&id)
                                    .is_some_and(|p| p.view.focus_handle(cx) == pane)
                                {
                                    return;
                                }
                                d.grab = Some(Grab {
                                    image: None,
                                    source: id,
                                    position: e.position,
                                });
                                d.drag = None;
                                s.modal_focus.focus(w, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                ),
        )
    }
}
impl Deck {
    /// Ordinary windows share the app's expiring history. Avoid treating an
    /// older split edit as newer than a window or tab closure.
    pub(crate) fn undo_timestamp(&self, redo: bool) -> Option<Instant> {
        if self
            .exchange
            .as_ref()
            .is_some_and(|e| e.valid() && e.redo == redo)
        {
            return Some(Instant::now());
        }
        self.moves.undo_timestamp(redo)
    }
}
impl Moves {
    pub(super) fn undo_timestamp(&self, redo: bool) -> Option<Instant> {
        let list = if redo { &self.redo } else { &self.undo };
        list.iter()
            .rev()
            .find(|s| s.at.elapsed() < s.timeout)
            .map(|s| s.at)
    }
}
impl Workbench {
    pub(super) fn poll_handles(&mut self, cx: &mut Context<Self>) {
        let modal = self.modal.is_some();
        let ordinary = self.mode == Mode::Ordinary;
        let solo = self.solo_service();
        let Some(d) = self.deck_mut() else { return };

        if d.grab.is_none() {
            d.outgoing = None;
        }
        if d.incoming
            .as_ref()
            .is_some_and(|(owner, _)| owner.strong_count() == 0 || modal || d.zoom)
        {
            d.incoming = None;
            cx.notify();
        }
        if modal || solo || (!d.multiple() && !ordinary) || d.zoom {
            if d.grab.take().is_some() || !d.handles.is_empty() {
                d.outgoing = None;
                d.handles.clear();
                cx.notify();
            }
            return;
        }
        let handles = d
            .panes
            .iter()
            .filter_map(|(&id, p)| p.grab_handle(d.multiple()).map(|visible| (id, visible)))
            .collect::<Vec<_>>();
        if d.handles != handles {
            d.handles = handles;
            cx.notify();
        }
    }
    pub(super) fn grab_layer(&self, layout: Div, cx: &Context<Self>) -> Div {
        let follow = cx.listener(|s, e: &MouseMoveEvent, w, cx| {
            if e.pressed_button != Some(MouseButton::Left) {
                s.end_grab(None, w, cx);
            } else if let Some(d) = s.deck_mut()
                && let Some(g) = d.grab.as_mut()
            {
                if let Some(pane) = d.panes.get(&g.source) {
                    let image = g
                        .image
                        .get_or_insert_with(|| ghostty_host::transfer::DragImage::new(pane));
                    image.move_to(w, e.position);
                }
                g.position = e.position;
                let remote = !d.frame.get().contains(&e.position);
                d.outgoing = None;
                if remote
                    && s.mode == Mode::Ordinary
                    && let Some((number, pos)) = ghostty_host::transfer::destination(w, e.position)
                    && number > 0
                {
                    s.preview_remote(number, pos, w, cx);
                }
                cx.notify();
            }
        });
        // A hover listener stops at the window edge. Capture the entire drag.
        layout.child(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .cursor(CursorStyle::ClosedHand)
                .child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, w, _| {
                            w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                                if phase == DispatchPhase::Capture {
                                    follow(e, w, cx);
                                }
                            });
                        },
                    )
                    .size_full(),
                ),
        )
    }
    pub(crate) fn end_grab(
        &mut self,
        at: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(d) = self.deck_mut() else {
            return false;
        };
        let Some(mut g) = d.grab.take() else {
            return false;
        };
        d.outgoing = None;
        g.image = None;
        if let Some(pos) = at {
            g.position = pos;
            if !d.frame.get().contains(&pos)
                && let Some((number, point)) = ghostty_host::transfer::destination(w, pos)
                && self.move_terminal(g.source, number, point, w, cx)
            {
                return true;
            }
            let Some(d) = self.deck_mut() else {
                return false;
            };
            if let Some((target, side, _)) = d.zone(&g)
                && d.move_leaf(g.source, target, side)
            {
                self.split_edited(w, cx);
                self.verified = false;
                self.draft_target = None;
                if self.pages.selected.is_none() && !self.tools.visible {
                    self.finder.input.bind_query(&self.shells[self.active]);
                }
            }
        }
        if self.modal.is_none()
            && let Some(d) = self.deck()
        {
            let focus = d.view.focus_handle(cx);
            self.switch_find(&focus, w, cx);
            focus.focus(w, cx);
        }
        cx.notify();
        true
    }
}
#[cfg(debug_assertions)]
impl Workbench {
    pub(super) fn exercise_grab(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(d) = self.deck_mut() else {
            return false;
        };
        let frame = d.frame.get();
        if d.active != 1 || d.handles.len() != 2 || !d.handles.iter().all(|v| v.1) {
            return false;
        }
        let pid = d.fixture_pid();
        let target = frame.origin + point(frame.size.width * 0.95, frame.size.height * 0.5);
        let grab = || Grab {
            image: None,
            source: 1,
            position: target,
        };
        if !matches!(d.zone(&grab()), Some((0, Side::Right, _))) {
            return false;
        }
        d.grab = Some(grab());
        self.end_grab(None, w, cx);
        let d = self.deck_mut().unwrap();
        let cancel = d.tree.neighbor(1, Side::Right) == Some(0);
        d.grab = Some(grab());
        self.end_grab(Some(target), w, cx);
        let d = self.deck().unwrap();
        let retained = pid > 0
            && pid == d.fixture_pid()
            && d.tree.neighbor(1, Side::Left) == Some(0)
            && d.active == 1
            && d.view.focus_handle(cx).is_focused(w);
        eprintln!("Move split cancel={cancel} retained={retained}");
        let undo = self.undo_move(false, w, cx)
            && self.deck().unwrap().tree.neighbor(1, Side::Right) == Some(0);
        let redo = self.undo_move(true, w, cx)
            && self.deck().unwrap().tree.neighbor(1, Side::Left) == Some(0)
            && self.deck().unwrap().fixture_pid() == pid;
        eprintln!("Move split undo={undo} redo={redo}");
        if !(cancel && retained && undo && redo) {
            return false;
        }
        // Exercise the GPUI hitbox and overlay as well as the model. Return
        // the right-hand terminal to the left edge with actual pointer events.
        let start = frame.origin + point(frame.size.width * 0.75, px(6.));
        let end = frame.origin + point(frame.size.width * 0.05, frame.size.height * 0.5);
        Self::drag_fixture(start, end, None, w, cx);
        true
    }
    pub(super) fn drag_fixture(
        start: Point<Pixels>,
        end: Point<Pixels>,
        dest: Option<WindowHandle<Workbench>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        w.defer(cx, move |w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: start,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: start,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.refresh();
            w.draw(cx).clear(cx);
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            w.refresh();
            w.draw(cx).clear(cx);
            if let Some(h) = dest {
                let shown = h.read(cx).is_ok_and(|s| {
                    s.shells[0]
                        .incoming
                        .as_ref()
                        .is_some_and(|(ticket, _)| ticket.strong_count() > 0)
                });
                eprintln!("Transfer preview={shown}");
            }
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: end,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        });
    }
}

use std::time::{Duration, Instant};
struct Snapshot {
    // Project Tools stays open with no terminals. Only history can represent
    // an empty tree; a live Deck always has a valid active pane.
    layout: Option<Node>,
    zoom: bool,
    active: usize,
    at: Instant,
    timeout: Duration,
}
#[derive(Default)]
pub(super) struct Moves {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    pub(super) parked: BTreeMap<usize, Pane>,
    primary: Option<workbench_services::workspace::TerminalTab>,
}
impl Snapshot {
    fn contains(&self, id: usize) -> bool {
        self.layout.as_ref().is_some_and(|tree| tree.contains(id))
    }
    fn capture(deck: Option<&Deck>) -> Self {
        Self {
            layout: deck.map(|d| d.tree.clone()),
            zoom: deck.is_some_and(|d| d.zoom),
            active: deck.map_or(0, |d| d.active),
            at: Instant::now(),
            timeout: Duration::from_millis(ghostty_host::status::undo_timeout_ms()),
        }
    }
}
impl Moves {
    pub(super) fn insert_service(&mut self, target: usize, id: usize, side: Side) {
        for stack in [&mut self.undo, &mut self.redo] {
            stack.retain_mut(|snap| {
                // An older layout can predate the currently leftmost user
                // leaf. Fall back to the first leaf of that layout.
                snap.zoom = false;
                let Some(tree) = &mut snap.layout else {
                    snap.layout = Some(Node::Leaf(id));
                    snap.active = id;
                    return true;
                };
                let anchor = if tree.contains(target) {
                    target
                } else {
                    tree.layout().panes[0].0
                };
                tree.split(anchor, id, side)
            });
        }
        self.prune(Instant::now());
    }
    pub(super) fn retire_service_pane(&mut self, id: usize, current: Option<&Node>) {
        for stack in [&mut self.undo, &mut self.redo] {
            stack.retain_mut(|snap| {
                let Some(tree) = &mut snap.layout else {
                    return true;
                };
                if !tree.contains(id) {
                    return true;
                }
                let next = tree.focus_after_close(id);
                if !tree.close(id) {
                    return false;
                }
                if snap.active == id {
                    snap.zoom = false;
                    snap.active = next.expect("surviving split");
                }
                true
            });
            // Removing a service can make consecutive moves identical.
            // Keep the newer entry, preserving its original expiry.
            stack.reverse();
            stack.dedup_by(|a, b| a.layout == b.layout);
            stack.reverse();
            while stack.last().is_some_and(|s| s.layout.as_ref() == current) {
                stack.pop();
            }
        }
        self.prune(Instant::now());
    }
    pub(super) fn prune(&mut self, now: Instant) {
        for list in [&mut self.undo, &mut self.redo] {
            list.retain(|s| {
                now.saturating_duration_since(s.at) < s.timeout
                    && !self
                        .parked
                        .iter()
                        .any(|(id, p)| p.close_requested() && s.contains(*id))
            });
        }
        self.parked
            .retain(|id, _| self.undo.iter().chain(&self.redo).any(|s| s.contains(*id)));
        if !self.parked.contains_key(&0) {
            self.primary = None;
        }
    }
}
impl Deck {
    pub(super) fn record_change(&mut self) {
        let snapshot = self.snapshot();
        self.exchange = None;
        self.moves.redo.clear();
        if !snapshot.timeout.is_zero() {
            self.moves.undo.push(snapshot);
        }
        self.moves.prune(Instant::now());
    }
    pub(super) fn park_leaf(&mut self, id: usize) {
        if let Some(pane) = self.panes.remove(&id) {
            pane.set_parked(true);
            pane.show(false);
            self.moves.parked.insert(id, pane);
        }
    }
    pub(super) fn remember_primary(&mut self, tab: workbench_services::workspace::TerminalTab) {
        if self.moves.parked.contains_key(&0) {
            self.moves.primary = Some(tab);
        }
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot::capture(Some(self))
    }
    fn move_leaf(&mut self, source: usize, target: usize, side: Side) -> bool {
        let snapshot = self.snapshot();
        if !self.tree.relocate(source, target, side) {
            return false;
        }
        self.exchange = None;
        self.moves.redo.clear();
        if !snapshot.timeout.is_zero() {
            self.moves.undo.push(snapshot);
        }
        self.active = source;
        true
    }
    fn restore_move(&mut self, redo: bool) -> bool {
        self.moves.prune(Instant::now());
        let Some(old) = self.moves.swap_snapshot(redo, self.snapshot()) else {
            return false;
        };
        self.apply_snapshot(old)
    }
    fn apply_snapshot(&mut self, old: Snapshot) -> bool {
        let Some(layout) = old.layout else {
            return false;
        };
        let incoming = layout.layout().panes;
        if incoming
            .iter()
            .any(|(id, _)| !self.panes.contains_key(id) && !self.moves.parked.contains_key(id))
        {
            self.moves = Default::default();
            return false;
        }
        let title = self.titles.custom_tab().unwrap_or_default().to_owned();
        self.tree = layout;
        self.active = old.active;
        self.zoom = old.zoom;
        for (id, _) in incoming {
            if let Some(mut p) = self.moves.parked.remove(&id) {
                p.set_parked(false);
                p.set_tab_title(&title);
                self.panes.insert(id, p);
            }
        }
        let leaving = self
            .panes
            .keys()
            .filter(|id| !self.tree.contains(**id))
            .copied()
            .collect::<Vec<_>>();
        for id in leaving {
            self.park_leaf(id);
        }
        self.drag = None;
        self.show(true);
        true
    }
}
impl Moves {
    fn swap_snapshot(&mut self, redo: bool, current: Snapshot) -> Option<Snapshot> {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let previous = from.pop()?;
        if !current.timeout.is_zero() {
            to.push(current);
        }
        Some(previous)
    }

    // The empty console keeps only the history. A live Deck always has an
    // active pane, including when we restore from the parked PTYs.
    pub(super) fn service_history(&mut self, live: &mut Option<Deck>, redo: bool) -> bool {
        let current = Snapshot::capture(live.as_ref());
        let moves = live.as_mut().map_or(&mut *self, |d| &mut d.moves);
        moves.prune(Instant::now());
        let Some(previous) = moves.swap_snapshot(redo, current) else {
            return false;
        };
        if previous.layout.is_none() {
            let Some(mut deck) = live.take() else {
                return false;
            };
            for id in deck.panes.keys().copied().collect::<Vec<_>>() {
                deck.park_leaf(id);
            }
            *self = deck.moves;
            self.prune(Instant::now());
            return true;
        }
        if live.is_none() {
            let id = previous.active;
            let next = self.next_id();
            let Some(pane) = self.parked.remove(&id) else {
                return false;
            };
            pane.set_parked(false);
            let mut deck = Deck::single(pane, id);
            deck.next = next;
            deck.moves = std::mem::take(self);
            *live = Some(deck);
        }
        live.as_mut()
            .is_some_and(|deck| deck.apply_snapshot(previous))
    }

    pub(super) fn next_id(&self) -> usize {
        self.parked.keys().next_back().map_or(0, |id| id + 1)
    }
}
impl Workbench {
    pub(crate) fn undo_move(&mut self, redo: bool, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.modal.is_some() {
            return false;
        }
        // The service selector can hide every remaining terminal. Its
        // history belongs to the entire tree, even on an empty console.
        if self.tools.visible && !self.tools.tasks_visible {
            if !self.tools.tree.restore(redo) {
                return false;
            }
            self.tools.sync_visibility();
            if let Some(deck) = self.tools.deck() {
                deck.publish_tab(w);
            }
            self.verified = false;
            self.draft_target = None;
            let target = self.tools.deck().map_or(&self.tools.view, |d| &**d);
            self.focus_page_target(target.view.focus_handle(cx), w, cx);
            cx.notify();
            return true;
        }
        let Some(d) = self.deck_mut() else {
            return false;
        };
        if d.exchange.is_some() {
            return self.undo_transfer(redo, w, cx);
        }
        let had_primary = d.panes.contains_key(&0);
        if d.grab.is_some() || !d.restore_move(redo) {
            return false;
        }
        d.publish_tab(w);
        let has_primary = d.panes.contains_key(&0);
        let saved = d.moves.primary.take();
        if self.pages.selected.is_none()
            && !self.tools.visible
            && had_primary != has_primary
            && let Some(tab) = self.terminals.tabs.get_mut(self.active)
        {
            if has_primary {
                if let Some(saved) = saved.filter(|t| t.id == tab.id) {
                    *tab = saved;
                }
            } else {
                self.shells[self.active].remember_primary(tab.clone());
                tab.session = None;
                tab.codex = false;
                if let Some(dir) = self.shells[self.active].directory() {
                    tab.directory = dir;
                }
            }
            self.remember_files();
        } else if let Some(saved) = saved
            && let Some(d) = self.deck_mut()
        {
            d.remember_primary(saved);
        }
        self.verified = false;
        self.draft_target = None;
        if self.pages.selected.is_none() && !self.tools.visible {
            self.finder.input.bind_query(&self.shells[self.active]);
        }
        let target = self.deck().map_or(&self.tools.view, |d| &**d);
        let focus = target.view.focus_handle(cx);
        self.switch_find(&focus, w, cx);
        focus.focus(w, cx);
        cx.notify();
        true
    }
}
#[core::prelude::v1::test]
fn service_role_changes_rewrite_both_history_stacks_without_reviving_closed_services() {
    let at = Instant::now();
    let snapshot = |layout, active| Snapshot {
        layout: Some(layout),
        active,
        zoom: true,
        at,
        timeout: Duration::from_secs(30),
    };
    let mut with_user = Node::Leaf(0);
    assert!(with_user.split(0, 1, Side::Right));
    let mut history = Moves {
        undo: vec![snapshot(Node::Leaf(0), 0), snapshot(with_user.clone(), 0)],
        redo: vec![snapshot(with_user.clone(), 1)],
        ..Default::default()
    };
    history.insert_service(0, 2, Side::Up);
    let order = |s: &Snapshot| {
        s.layout
            .as_ref()
            .unwrap()
            .layout()
            .panes
            .iter()
            .map(|v| v.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&history.undo[0]), [2, 0]);
    assert_eq!(order(&history.undo[1]), [2, 0, 1]);
    assert_eq!(order(&history.redo[0]), [2, 0, 1]);
    assert!(history.undo.iter().chain(&history.redo).all(|s| !s.zoom));
    history.retire_service_pane(0, Some(&Node::Leaf(2)));
    for stack in [&history.undo, &history.redo] {
        assert_eq!(order(stack.last().unwrap()), [2, 1]);
        assert!(
            stack
                .iter()
                .all(|s| s.contains(s.active) && s.at == at && !s.contains(0))
        );
    }
    assert_eq!(history.undo[1].active, 2);
    assert_eq!(history.redo[0].active, 1);
    history.retire_service_pane(2, Some(&Node::Leaf(1)));
    assert!(history.undo.is_empty() && history.redo.is_empty());
}
#[core::prelude::v1::test]
fn service_insertion_survives_older_history_without_the_current_user_leaf() {
    let mut history = Moves {
        undo: vec![Snapshot {
            layout: Some(Node::Leaf(2)),
            zoom: false,
            active: 2,
            at: Instant::now(),
            timeout: Duration::from_secs(30),
        }],
        ..Default::default()
    };
    history.insert_service(4, 5, Side::Down);
    let snap = &history.undo[0];
    assert!(snap.contains(5) && snap.contains(2));
    assert_eq!(snap.active, 2);
}

#[core::prelude::v1::test]
fn service_start_after_undo_keeps_the_new_role_on_redo() {
    let now = Instant::now();
    let mut moves = Moves {
        redo: vec![Snapshot {
            layout: None,
            active: 0,
            at: now,
            zoom: false,
            timeout: Duration::from_secs(30),
        }],
        ..Default::default()
    };
    moves.insert_service(3, 4, Side::Down);
    let next = &moves.redo[0];
    assert_eq!(next.layout, Some(Node::Leaf(4)));
    assert_eq!(next.active, 4);
    assert_eq!(next.at, now);
    moves.retire_service_pane(4, Some(&Node::Leaf(3)));
    assert!(moves.redo.is_empty());
}

#[core::prelude::v1::test]
fn empty_console_timeout_never_creates_an_unbounded_redo() {
    let now = Instant::now();
    let empty = |timeout| Snapshot {
        layout: None,
        active: 0,
        at: now,
        zoom: false,
        timeout,
    };
    let mut history = Moves {
        undo: vec![empty(Duration::from_secs(1))],
        ..Default::default()
    };
    assert!(
        history
            .swap_snapshot(false, empty(Duration::ZERO))
            .is_some()
    );
    assert!(history.redo.is_empty());
    history.redo.push(empty(Duration::from_secs(1)));
    history.prune(now + Duration::from_secs(1));
    assert!(history.redo.is_empty());
}

#[core::prelude::v1::test]
fn individual_expiry() {
    let now = Instant::now();
    let entry = |age: u64| Snapshot {
        layout: Some(Node::Leaf(0)),
        zoom: false,
        active: 0,
        at: now - Duration::from_secs(age),
        timeout: Duration::from_secs(5),
    };
    let mut moves = Moves {
        undo: vec![entry(5), entry(4)],
        redo: vec![entry(6)],
        ..Default::default()
    };
    moves.prune(now);
    assert_eq!(moves.undo.len(), 1);
    assert!(moves.redo.is_empty());
    moves.prune(now + Duration::from_secs(1));
    assert!(moves.undo.is_empty());
}
