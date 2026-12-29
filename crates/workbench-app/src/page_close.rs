use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scope {
    Single,
    Others,
    Right,
}

#[derive(Clone, PartialEq)]
pub(super) struct Plan {
    epoch: u64,
    targets: Vec<usize>,
    scope: Scope,
}
impl Scope {
    fn prompt(self, target: Option<&str>) -> (String, &'static str) {
        let (title, detail) = match self {
            Scope::Single => ("关闭标签页？", "此标签页内运行中的进程将终止。"),
            Scope::Others => ("关闭其他标签页？", "其他标签页内运行中的进程将终止。"),
            Scope::Right => ("关闭右侧标签页？", "右侧标签页内运行中的进程将终止。"),
        };
        let title = match target {
            Some(name) if self == Scope::Single && !name.is_empty() => {
                tr("关闭“{}”？").replace("{}", name)
            }
            _ => tr(title).to_owned(),
        };
        (title, tr(detail))
    }
}
impl Plan {
    // Storage slots are stable across moves. AppKit keeps the current tab
    // when possible, then prefers the next visible tab before looking left.
    fn successor(&self, slots: &[usize], active: usize) -> Option<usize> {
        let at = slots.iter().position(|&s| s == active).unwrap_or(0);
        slots[at..]
            .iter()
            .chain(slots[..at].iter().rev())
            .copied()
            .find(|s| !self.targets.contains(s))
    }

    fn target_title(&self, s: &Workbench, w: &Window, cx: &App) -> Option<String> {
        if self.scope != Scope::Single {
            return None;
        }
        let &slot = self.targets.first()?;
        Self::page_title(s, slot, w, cx)
    }
    pub(crate) fn page_title(s: &Workbench, slot: usize, w: &Window, cx: &App) -> Option<String> {
        let active = s
            .pages
            .selected
            .map_or(usize::from(s.tools.visible), |i| i + 2);
        if slot == active && !w.window_title().is_empty() {
            return Some(w.window_title().to_string());
        }
        Some(match slot {
            0 => s
                .shells
                .get(s.active)?
                .titles
                .custom_tab()
                .map(str::to_owned)
                .unwrap_or_else(|| projects::name(&s.session.root)),
            1 => s
                .tools
                .service_target(w, cx)
                .and_then(|p| p.titles.custom_tab())
                .map(str::to_owned)
                .unwrap_or_else(|| s.tools.title()),
            _ => s
                .pages
                .extra
                .get(slot - 2)?
                .titles
                .display(true, "Shell")
                .to_owned(),
        })
    }
}

impl Modal {
    // The displayed title belongs to the tab being closed, even when the
    // currently selected window is presenting a sibling's alert.
    pub(super) fn begin_close_alert(&self, s: &Workbench, w: &Window, cx: &App) -> bool {
        use ghostty_host::titles;
        let cancel = tr("取消");
        let close = tr("关闭");
        let confirm = |title, detail, action| {
            titles::begin_confirm_prompt(w, [title, detail, cancel, action])
        };
        let (title, body) = match self {
            Self::CloseGroup { all: true, .. } => {
                return confirm(
                    tr("关闭所有窗口？"),
                    tr("所有终端会话都将终止。"),
                    tr("关闭所有窗口"),
                );
            }
            Self::CloseGroup {
                all: false,
                running,
                ..
            } if running.len() > 1 => {
                let title = tr("有 {} 个窗口中仍有进程在运行。要在关闭前检查这些窗口吗？")
                    .replace("{}", &running.len().to_string());
                return titles::begin_review_prompt(
                    w,
                    [
                        &title,
                        tr("如果跳过窗口检查，所有运行中的进程都将终止。"),
                        cancel,
                        tr("检查窗口…"),
                    ],
                    close,
                );
            }
            Self::ReviewTab(_) | Self::CloseGroup { .. } | Self::Close => {
                return confirm(
                    tr("关闭窗口？"),
                    tr("此窗口中的所有终端会话都将终止。"),
                    close,
                );
            }
            Self::CloseSplit(_) => {
                return confirm(
                    tr("关闭终端？"),
                    tr("终端内还有进程在运行。关闭终端将终止该进程。"),
                    close,
                );
            }
            Self::NativeTabs(scope, _, target) => {
                let name = if *target == w.window_handle().window_id() {
                    Some(w.window_title().to_string())
                } else {
                    w.tabbed_windows()
                        .unwrap_or_default()
                        .into_iter()
                        .find(|t| t.id == *target)
                        .map(|t| t.title.to_string())
                };
                scope.prompt(name.as_deref())
            }
            Self::ClosePages(plan) => plan.scope.prompt(plan.target_title(s, w, cx).as_deref()),
            Self::CloseTerminal(..) => (
                tr("关闭终端标签页？").to_owned(),
                tr("此标签页内运行中的进程将终止。"),
            ),
            _ => return true,
        };
        titles::begin_close_prompt(w, [&title, body, cancel, close])
    }
}

/// Storage remains stable during a move, so the editor, tools, shell
/// identity and pending callbacks remain attached to their original panes.
/// Slots 0 and 1 keep their places while closed, for explicit reopen.
pub(super) struct PageOrder(Vec<usize>);
impl Default for PageOrder {
    fn default() -> Self {
        Self(vec![0, 1])
    }
}
impl PageOrder {
    pub(super) fn insert(&mut self, after: usize, end: bool) {
        let slot = self.0.len();
        let next = if end {
            slot
        } else {
            self.0
                .iter()
                .position(|&s| s == after)
                .map_or(slot, |i| i + 1)
        };
        self.0.insert(next, slot);
    }
    pub(super) fn remove(&mut self, slot: usize) {
        debug_assert!(slot >= 2);
        self.0.retain(|&s| s != slot);
        for s in &mut self.0 {
            if *s > slot {
                *s -= 1;
            }
        }
    }
}
impl chrome::Pages {
    pub(super) fn place_at(&mut self, slot: usize, position: usize) {
        if let Some(current) = self.visible_slots().iter().position(|&i| i == slot) {
            self.shift(slot, position as i32 - current as i32);
        }
    }
    pub fn visible_slots(&self) -> Vec<usize> {
        self.order
            .0
            .iter()
            .copied()
            .filter(|&i| i >= 2 || !self.closed[i])
            .collect()
    }
    pub(super) fn remove_extra(&mut self, index: usize) {
        self.extra.remove(index);
        self.order.remove(index + 2);
    }
    pub(super) fn shift(&mut self, slot: usize, amount: i32) -> bool {
        let mut slots = self.visible_slots();
        let Some(start) = slots.iter().position(|&s| s == slot) else {
            return false;
        };
        let end = start
            .saturating_add_signed(amount as isize)
            .min(slots.len() - 1);
        if start == end {
            return false;
        }
        slots.remove(start);
        slots.insert(end, slot);
        let mut slots = slots.into_iter();
        for s in &mut self.order.0 {
            if *s >= 2 || !self.closed[*s] {
                *s = slots.next().unwrap();
            }
        }
        self.epoch += 1;
        true
    }
    pub(super) fn plan(&self, slot: usize, scope: Scope) -> Option<Plan> {
        let mut targets = self.visible_slots();
        let at = targets.iter().position(|s| *s == slot)?;
        match scope {
            Scope::Single => targets = vec![slot],
            Scope::Others => {
                targets.remove(at);
            }
            Scope::Right => {
                targets.drain(..=at);
            }
        }
        // Discard shell storage from the highest index down after confirmation.
        targets.sort_unstable();
        (!targets.is_empty()).then_some(Plan {
            epoch: self.epoch,
            targets,
            scope,
        })
    }
}
impl Workbench {
    pub(super) fn active_page_slot(&self) -> usize {
        self.pages
            .selected
            .map_or(usize::from(self.tools.visible), |i| i + 2)
    }
}
impl Workbench {
    // A non-native fullscreen window leaves its tab group until it exits.
    // Keep the underlying slots and their running PTYs in their original order.
    pub(super) fn project_group(&self, w: &Window) -> Vec<usize> {
        if ghostty_host::fullscreen::blocks_tabs(w) {
            vec![self.active_page_slot()]
        } else {
            self.pages.visible_slots()
        }
    }

    pub(super) fn page_context(&mut self, slot: usize, w: &Window) {
        if self.modal.is_some() {
            return;
        }
        let pages = self.project_group(w);
        self.pages.context = Some((self.pages.epoch, slot));
        ghostty_host::titles::page_menu(
            w,
            [tr("关闭标签页"), tr("关闭其他标签页"), tr("关闭右侧标签页")],
            pages.len() > 1,
            pages.last() != Some(&slot),
        );
    }
    pub(super) fn poll_page_context(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some((epoch, slot)) = self.pages.context else {
            return;
        };
        let choice = ghostty_host::titles::menu_choice(w);
        if choice == 0 {
            return;
        }
        self.pages.context = None;
        if epoch != self.pages.epoch {
            return;
        }
        let scope = match choice {
            1 => Scope::Single,
            2 => Scope::Others,
            3 => Scope::Right,
            _ => return,
        };
        self.request_pages(slot, scope, w, cx)
    }
    pub(super) fn close_project_surface(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.pages.plan(0, Scope::Single) else {
            return;
        };
        if self.shells.iter().any(Deck::busy) || self.shells[self.active].needs_launch() {
            self.open_modal(Modal::ClosePages(plan), w, cx);
        } else {
            self.finish_pages(plan, w, cx);
        }
    }
    pub(super) fn request_pages(
        &mut self,
        slot: usize,
        scope: Scope,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_none()
            && !self.git.writing
            && (scope == Scope::Single || !ghostty_host::fullscreen::blocks_tabs(w))
            && let Some(plan) = self.pages.plan(slot, scope)
        {
            self.open_modal(Modal::ClosePages(plan), w, cx)
        }
    }
    pub(super) fn finish_pages(&mut self, plan: Plan, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            self.act(Op::Escape, w, cx)
        }
        if self.pages.epoch != plan.epoch
            || self.git.writing
            || self.source.composing()
            || self.editor.saving
        {
            return;
        }
        if plan.targets.contains(&0) && self.guard_edit(Intent::Pages(plan.clone()), w, cx) {
            return;
        }
        let active = self.active_page_slot();
        let Some(next) = plan.successor(&self.pages.visible_slots(), active) else {
            self.close_authorized(w, cx);
            return;
        };
        if plan.scope == Scope::Single
            && plan.targets[0] >= 2
            && self.park_shell(plan.targets[0], next, false, w, cx)
        {
            return;
        }
        if plan.targets.contains(&active) {
            self.clear_find();
        }
        self.remember_files();
        if let Some(i) = self.pages.selected.take() {
            self.pages.extra[i].show(false)
        }
        for &i in plan.targets.iter().rev() {
            match i {
                0 => {
                    self.verified = false;
                    self.draft_target = None;
                    for pane in self.shells.iter().flat_map(Deck::leaves) {
                        pane.end_session()
                    }
                    self.pages.closed[0] = true;
                }
                1 => {
                    self.tools.close_sessions();
                    self.pages.closed[1] = true;
                }
                _ => {
                    self.pages.remove_extra(i - 2);
                }
            }
        }
        self.pages.epoch += 1;
        let shifted = next
            - plan
                .targets
                .iter()
                .filter(|&&slot| slot >= 2 && slot < next)
                .count();
        self.select_page(shifted, w, cx);
    }
    pub(super) fn select_visible(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Ordinary {
            self.select_page(index, w, cx)
        } else if let Some(&slot) = self.project_group(w).get(index) {
            self.select_page(slot, w, cx)
        }
    }
}

#[core::prelude::v1::test]
fn rejoining_tab_uses_visual_position_after_siblings_change() {
    let mut p = chrome::Pages::default();
    p.order.insert(0, false);
    p.order.insert(2, false);
    assert_eq!(p.visible_slots(), [0, 2, 3, 1]);
    // Tab 3 enters fullscreen, then the remaining Shell closes and a
    // different one opens at the end. Its storage slot is now 2.
    p.order.remove(3);
    p.order.remove(2);
    p.order.insert(0, true);
    p.order.insert(0, true);
    p.place_at(3, 2);
    assert_eq!(p.visible_slots(), [0, 1, 3, 2]);
    p.closed[1] = true;
    p.place_at(3, 4);
    assert_eq!(p.visible_slots(), [0, 2, 3]);
    p.place_at(3, 0);
    assert_eq!(p.visible_slots(), [3, 0, 2]);
}

#[core::prelude::v1::test]
fn project_order_tracks_insertions_moves_closures_and_hidden_pages() {
    let mut p = chrome::Pages::default();
    p.order.insert(0, false);
    p.order.insert(0, false);
    p.order.insert(0, true);
    assert_eq!(p.visible_slots(), [0, 3, 2, 1, 4]);
    let plan = p.plan(3, Scope::Right).unwrap();
    assert_eq!(plan.targets, [1, 2, 4]);
    assert!(p.shift(3, i32::MAX));
    assert_ne!(plan.epoch, p.epoch);
    assert_eq!(p.visible_slots(), [0, 2, 1, 4, 3]);
    assert!(!p.shift(3, 1));
    assert!(p.plan(3, Scope::Right).is_none());
    assert_eq!(p.plan(4, Scope::Right).unwrap().targets, [3]);
    assert_eq!(p.plan(4, Scope::Others).unwrap().targets, [0, 1, 2, 3]);
    p.closed[1] = true;
    assert!(p.shift(4, i32::MIN));
    assert!(!p.shift(1, 1));
    assert_eq!(p.visible_slots(), [4, 0, 2, 3]);
    p.order.remove(2);
    assert_eq!(p.visible_slots(), [3, 0, 2]);
    p.closed[1] = false;
    assert_eq!(p.visible_slots(), [3, 0, 1, 2]);
    p.order.remove(3);
    p.order.remove(2);
    assert_eq!(p.visible_slots(), [0, 1]);
}

#[core::prelude::v1::test]
fn closing_a_project_tab_follows_visual_neighbors() {
    let mut pages = chrome::Pages::default();
    pages.order.insert(0, false);
    let slots = pages.visible_slots();
    let close = pages.plan(2, Scope::Single).unwrap();
    assert_eq!(slots, [0, 2, 1]);
    assert_eq!(close.successor(&slots, 2), Some(1));
    assert_eq!(close.successor(&slots, 0), Some(0));
    pages.shift(2, 1);
    assert_eq!(
        pages
            .plan(2, Scope::Single)
            .unwrap()
            .successor(&pages.visible_slots(), 2),
        Some(1)
    );
    assert_eq!(
        pages
            .plan(0, Scope::Right)
            .unwrap()
            .successor(&pages.visible_slots(), 2),
        Some(0)
    );
    pages.closed = [true, true];
    assert_eq!(
        pages
            .plan(2, Scope::Single)
            .unwrap()
            .successor(&pages.visible_slots(), 2),
        None
    );
}

// Keep a live Shell only for the configured undo interval. The parked deck is
// outside normal input, search and notification routing, and never serialized.
struct ClosedShell {
    deck: Deck,
    fields: find_bar::MovingFinds,
    placement: ghostty_host::titles::TabHistory,
    at: std::time::Instant,
    ttl: Duration,
}
struct RestoredShell {
    identity: ghostty_host::transfer::ViewIdentity,
    placement: ghostty_host::titles::TabHistory,
    at: std::time::Instant,
    ttl: Duration,
}
#[derive(Default)]
pub(super) struct ShellHistory {
    closed: Vec<ClosedShell>,
    restored: Vec<RestoredShell>,
    published: bool,
    pending_window: Option<(u64, usize)>,
}
impl ShellHistory {
    pub(super) fn branch(&mut self) {
        self.restored.clear();
    }
    fn prune(&mut self, live: &[Deck]) {
        self.closed
            .retain(|e| e.at.elapsed() < e.ttl && e.deck.leaves().any(|p| !p.close_requested()));
        self.restored.retain(|e| {
            e.at.elapsed() < e.ttl
                && live
                    .iter()
                    .any(|deck| deck.leaves().any(|p| e.identity.matches(p)))
        });
    }
}

impl Workbench {
    fn park_shell(
        &mut self,
        slot: usize,
        next: usize,
        redo: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ttl = Duration::from_millis(ghostty_host::status::undo_timeout_ms());
        let Some(index) = self.pages.visible_slots().iter().position(|&s| s == slot) else {
            return false;
        };
        let deck = &self.pages.extra[slot - 2];
        if ttl.is_zero() || deck.leaves().all(|p| p.close_requested() || p.exited()) {
            return false;
        }
        let placement = if redo {
            let Some(entry) = self.pages.history.restored.last_mut() else {
                return false;
            };
            if !deck.leaves().any(|p| entry.identity.matches(p)) || !entry.placement.reclose(index)
            {
                return false;
            }
            self.pages.history.restored.pop().unwrap().placement
        } else {
            let Some(record) = ghostty_host::titles::TabHistory::close(index, w) else {
                return false;
            };
            record
        };
        let origins = deck
            .leaves()
            .map(|p| (p.view_identity(), p.view.focus_handle(cx)))
            .collect();
        let fields = self.take_background_finds(origins, w, cx);
        self.remember_files();
        let active = self.active_page_slot() == slot;
        self.pages.selected = None;
        self.pages.order.remove(slot);
        let deck = self.pages.extra.remove(slot - 2);
        deck.show(false);
        for p in deck.leaves() {
            p.set_parked(true);
        }
        if !redo {
            self.pages.history.branch();
        }
        self.pages.history.closed.push(ClosedShell {
            deck,
            fields,
            placement,
            at: std::time::Instant::now(),
            ttl,
        });
        self.pages.epoch += 1;
        let next = next - usize::from(next > slot);
        if active {
            self.select_page(next, w, cx);
        } else {
            self.pages.selected = next.checked_sub(2);
            cx.notify();
        }
        true
    }
    pub(super) fn poll_page_history(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let splits = if self.terminal_history_target(w, cx) {
            [false, true].map(|redo| {
                if self.tools.visible && !self.tools.tasks_visible {
                    self.tools.tree.can_restore(redo)
                } else {
                    self.deck()
                        .is_some_and(|deck| deck.undo_timestamp(redo).is_some())
                }
            })
        } else {
            [false; 2]
        };
        let pages = &mut self.pages;
        if !pages.history.published
            && !splits.contains(&true)
            && pages.history.closed.is_empty()
            && pages.history.restored.is_empty()
        {
            return;
        }
        pages.history.prune(&pages.extra);
        let allowed = self.modal.is_none()
            && !self.git.writing
            && !self.source.composing()
            && !self.editor.saving
            && !ghostty_host::fullscreen::blocks_tabs(w);
        let mut undo = allowed
            && pages
                .history
                .closed
                .last()
                .is_some_and(|e| e.fields.ready());
        let mut redo = allowed && !pages.history.restored.is_empty();
        if let Some(d) = self.deck() {
            if let Some(e) = self.pages.history.closed.last() {
                undo &= d.undo_timestamp(false).is_none_or(|time| time < e.at);
            }
            if let Some(e) = self.pages.history.restored.last() {
                redo &= d.undo_timestamp(true).is_none_or(|time| time < e.at);
            }
        }
        use ghostty_host::titles::PageHistoryAction::*;
        let window = allowed && self.can_undo_restored_window();
        self.pages.history.published = window || undo || redo || splits.contains(&true);
        match ghostty_host::titles::project_history(w, undo, redo, splits, window) {
            Some(UndoWindow) => {
                self.undo_restored_window(w, cx);
            }
            Some(UndoClose) => self.apply_page_history(false, w, cx),
            Some(RedoClose) => self.apply_page_history(true, w, cx),
            None => {}
        }
    }
    pub(crate) fn launch_surface(&self) -> Option<&Deck> {
        let index = self.terminals.tabs.iter().position(|t| t.id == 0)?;
        self.shells
            .get(index)
            .filter(|deck| deck.leaves().all(Pane::can_retain_launch))
    }
    fn can_undo_restored_window(&self) -> bool {
        self.pages.owner.is_none()
            && self.pages.selected.is_some()
            && !self.pages.closed[0]
            && self.pages.history.closed.is_empty()
            && self.launch_surface().is_some()
            && self.pages.history.restored.last().is_some_and(|e| {
                e.at.elapsed() < e.ttl
                    && self.deck().is_some_and(|d| {
                        d.restored_tab
                            && d.leaves().any(|p| e.identity.matches(p))
                            && d.undo_timestamp(false).is_none_or(|time| time < e.at)
                    })
            })
    }
    pub(crate) fn undo_restored_window(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.modal.is_some()
            || self.git.writing
            || self.editor.saving
            || self.source.composing()
            || self.tools.config_pending
            || ghostty_host::fullscreen::blocks_tabs(w)
            || !self.can_undo_restored_window()
        {
            return false;
        }
        self.pages.history.pending_window = Some((self.pages.epoch, self.active_page_slot()));
        self.request_close(false, w, cx);
        if self.modal.is_none() {
            self.pages.history.pending_window = None;
        }
        true
    }
    pub(super) fn take_window_undo(&mut self) -> Option<bool> {
        let target = self.pages.history.pending_window.take()?;
        Some(target == (self.pages.epoch, self.active_page_slot()))
    }
    pub(super) fn take_launch_placement(
        &mut self,
        w: &Window,
    ) -> Option<ghostty_host::titles::TabHistory> {
        let history = &mut self.pages.history.restored;
        if !history.last_mut()?.placement.undo_launch(w) {
            return None;
        }
        history.pop().map(|e| e.placement)
    }
    pub(super) fn cancel_window_undo(&self, cx: &mut Context<Self>) {
        if self.pages.history.pending_window.is_some() {
            // Confirm dismisses the same sheet before finishing the close.
            let handle = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |s, _| {
                    s.pages.history.pending_window = None;
                });
            });
        }
    }
    pub(super) fn redo_restored_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(e) = self.pages.history.restored.last() else {
            return false;
        };
        if self.modal.is_some()
            || self.git.writing
            || self.editor.saving
            || self.source.composing()
            || ghostty_host::fullscreen::blocks_tabs(w)
            || e.at.elapsed() >= e.ttl
            || !self.deck().is_some_and(|d| {
                d.restored_tab
                    && d.leaves().any(|p| e.identity.matches(p))
                    && d.undo_timestamp(true).is_none_or(|at| at < e.at)
            })
        {
            return false;
        }
        let epoch = self.pages.epoch;
        self.apply_page_history(true, w, cx);
        self.pages.epoch != epoch
    }
    fn apply_page_history(&mut self, redo: bool, w: &mut Window, cx: &mut Context<Self>) {
        match redo {
            false => {
                let Some(mut e) = self.pages.history.closed.pop() else {
                    return;
                };
                let Some(index) = e.placement.restore() else {
                    self.pages.history.closed.push(e);
                    return;
                };
                let slot = self.pages.extra.len() + 2;
                for p in e.deck.leaves() {
                    p.set_parked(false);
                }
                let identity = e.deck.view_identity();
                e.deck.restored_tab = true;
                self.pages.extra.push(e.deck);
                self.pages.order.insert(0, true);
                self.pages.place_at(slot, index);
                self.pages.epoch += 1;
                self.pages.history.restored.push(RestoredShell {
                    identity,
                    placement: e.placement,
                    at: std::time::Instant::now(),
                    ttl: e.ttl,
                });
                self.select_page(slot, w, cx);
                self.restore_page_finds(&mut e.fields, w, cx);
            }
            true => {
                let Some(e) = self.pages.history.restored.last() else {
                    return;
                };
                let Some(index) = self
                    .pages
                    .extra
                    .iter()
                    .position(|d| d.leaves().any(|p| e.identity.matches(p)))
                else {
                    return;
                };
                let slot = index + 2;
                if let Some(plan) = self.pages.plan(slot, Scope::Single)
                    && let Some(next) =
                        plan.successor(&self.pages.visible_slots(), self.active_page_slot())
                {
                    self.park_shell(slot, next, true, w, cx);
                }
            }
        }
    }
}
