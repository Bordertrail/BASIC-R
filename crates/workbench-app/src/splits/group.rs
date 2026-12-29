//! The editor and its file monitor stay with the project owner. When the
//! editor tab is torn off, move the complementary tabs as a group. This
//! preserves virtual terminal IDs, service state and the only disk writer.
use super::*;
use ghostty_host::fullscreen::{self, Mode as FullMode};

// Owned by the temporary window, never the project catalog. The original
// handle identifies the exact group even if the same folder is reopened.
#[derive(Clone, Copy)]
pub(crate) struct Reunion {
    original: WindowHandle<Workbench>,
    slot: usize,
    position: usize,
    entered: bool,
    deadline: std::time::Instant,
    // Manual merges keep the initiating window's selection.
    manual_focus: Option<bool>,
}
impl Reunion {
    pub(super) fn manual(original: WindowHandle<Workbench>, slot: usize, focus: bool) -> Self {
        Self {
            original,
            slot,
            position: usize::MAX,
            entered: true,
            deadline: std::time::Instant::now(),
            manual_focus: Some(focus),
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum Destination {
    Detached,
    MenuDetach,
    Fullscreen(FullMode),
    Original(Reunion),
}

// AppKit suspends display ticks as soon as fullscreen covers another
// window. Commit its new scene (including the native terminal attachment)
// once, outside the Workbench update, before leaving it in the background.
fn present_background(w: &mut Window, cx: &mut App) {
    w.defer(cx, |w, cx| {
        w.refresh();
        let arena = w.draw(cx);
        w.present_if_needed();
        arena.clear(cx);
    });
}

#[cfg(debug_assertions)]
pub(super) struct RejectedWindow(pub WindowHandle<Workbench>);
#[cfg(debug_assertions)]
impl Global for RejectedWindow {}
pub(super) fn reattach_panes<'a>(
    panes: impl Iterator<Item = &'a mut Pane>,
    w: &mut Window,
    cx: &mut App,
) -> bool {
    let mut panes = panes.collect::<Vec<_>>();
    if !Pane::attach_group(&mut panes, w, cx) {
        return false;
    }
    for pane in panes {
        terminals::configure(pane);
        pane.view.reserve_action::<Info>();
    }
    true
}

#[derive(Clone, Copy)]
pub(super) struct MovingTabs {
    tools: bool,
    extras: bool,
    single: Option<usize>,
    selected: usize,
    remaining: usize,
}
impl MovingTabs {
    fn plan(s: &Workbench) -> Option<Self> {
        let slots = s.pages.visible_slots();
        if slots.len() < 2 || s.pages.selected.is_some() {
            return None;
        }
        let active = s.active_page_slot();
        let index = slots.iter().position(|&i| i == active)?;
        let other = slots
            .get(index + 1)
            .copied()
            .unwrap_or_else(|| slots[index - 1]);
        let project = active == 0;
        Some(Self {
            tools: !s.pages.closed[1],
            extras: project,
            single: None,
            selected: if project { other } else { 1 },
            remaining: if project { 0 } else { other },
        })
    }
    pub(super) fn fullscreen(s: &Workbench) -> Option<Self> {
        let Some(index) = s.pages.selected else {
            return Self::plan(s);
        };
        let slots = s.pages.visible_slots();
        let other = slots.iter().position(|&i| i == index + 2).and_then(|at| {
            slots
                .get(at + 1)
                .or_else(|| at.checked_sub(1).and_then(|i| slots.get(i)))
        })?;
        Some(Self {
            tools: false,
            extras: false,
            single: Some(index),
            selected: 2,
            remaining: if *other > index + 2 {
                *other - 1
            } else {
                *other
            },
        })
    }
    fn extra_decks<'a>(&self, extras: &'a mut [Deck]) -> impl Iterator<Item = &'a mut Deck> {
        extras
            .iter_mut()
            .enumerate()
            .filter_map(|(i, d)| (self.extras || self.single == Some(i)).then_some(d))
    }
    fn decks<'a>(&self, s: &'a mut Workbench) -> impl Iterator<Item = &'a mut Deck> {
        s.tools
            .tree
            .raw_mut()
            .into_iter()
            .filter(|_| self.tools)
            .chain(self.extra_decks(&mut s.pages.extra))
    }
    fn panes<'a>(&self, s: &'a mut Workbench) -> impl Iterator<Item = &'a mut Pane> {
        s.tools.tree.owned_mut().filter(|_| self.tools).chain(
            self.extra_decks(&mut s.pages.extra)
                .flat_map(|d| d.panes.values_mut().chain(d.moves.parked.values_mut())),
        )
    }
    pub(super) fn can_move(&self, s: &mut Workbench) -> bool {
        (!self.tools || s.tools.can_move_window())
            && self.decks(s).all(|d| d.drag.is_none() && d.grab.is_none())
            && self.panes(s).all(|p| p.can_move_group())
    }
    fn reattach(&self, s: &mut Workbench, w: &mut Window, cx: &mut App) -> bool {
        reattach_panes(self.panes(s), w, cx)
    }
    fn handoff(
        &self,
        s: &mut Workbench,
        target: &mut Workbench,
        destination: Destination,
        finds: &mut find_bar::MovingFinds,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) -> bool {
        #[cfg(debug_assertions)]
        if s.mode == Mode::EditTest && s.session.root.join(".reject-destination").exists() {
            cx.set_global(RejectedWindow(
                w.window_handle().downcast::<Workbench>().unwrap(),
            ));
            return false;
        }
        let returning = if let Destination::Original(join) = destination {
            // Never overwrite a reopened tools page or an unrelated group.
            if !target.can_rejoin(s, w, self.tools)
                || (join.slot == 0 && !target.pages.extra.is_empty())
            {
                return false;
            }
            Some(join)
        } else {
            if target.modal != Some(Modal::Moving) {
                return false;
            }
            None
        };
        if !self.reattach(s, w, cx) {
            return false;
        }
        let mut selected = self.selected;
        if let Some(index) = self.single {
            s.pages.selected = None;
            s.pages.order.remove(index + 2);
            let shell = s.pages.extra.remove(index);
            selected = target.pages.extra.len() + 2;
            target.pages.order.insert(0, true);
            target.pages.extra.push(shell);
        } else if self.extras {
            if let Some(join) = returning
                && join.slot != 0
            {
                // A single Shell joined a live group. Its storage index can
                // differ after another tab closed in the background.
                if join.slot >= 2 {
                    selected = merged_slot(
                        target.pages.extra.len(),
                        join.slot,
                        join.manual_focus.is_some(),
                    );
                }
                for deck in s.pages.extra.drain(..) {
                    target.pages.order.insert(0, true);
                    target.pages.extra.push(deck);
                }
            } else {
                target.pages.order = std::mem::take(&mut s.pages.order);
                target.pages.extra = std::mem::take(&mut s.pages.extra);
            }
        }
        let mut scan = false;
        if self.tools {
            scan = s.tools.move_to(&mut target.tools);
            target.session.start_services = s.session.start_services.take();
            s.pages.closed[1] = true;
            target.pages.closed[1] = false;
        }
        target.pages.epoch += 1;
        target.modal = None;
        if let Some(join) = returning
            && join.manual_focus.is_none()
        {
            target.pages.place_at(selected, join.position);
        }
        let background =
            returning.is_some_and(|join| join.manual_focus == Some(false) || selected == 0);
        if !background {
            target.select_page(selected, w, cx);
        }
        if background {
            target.restore_background_finds(finds, w, cx);
        } else {
            target.restore_page_finds(finds, w, cx);
        }
        if scan {
            target.refresh_artifacts(cx);
        }
        if !matches!(destination, Destination::Fullscreen(_)) {
            w.activate_window();
        }
        cx.notify();
        true
    }
}
impl Workbench {
    // Commands issued from the tools window operate on the editor that
    // owns this workspace. Never fall back to whichever window is frontmost.
    // A companion may outlive its original window. Resolve before borrowing
    // the companion mutably, and never route by display name or key window.
    pub(crate) fn project_receiver(
        &self,
    ) -> impl FnOnce(&App) -> Option<WindowHandle<Self>> + use<> {
        let root = self.session.root.clone();
        let original = self.pages.owner;
        move |cx| {
            let original = original?;
            let matches = |h: &WindowHandle<Self>| {
                h.read(cx).is_ok_and(|s| {
                    s.pages.owner.is_none() && s.mode != Mode::Ordinary && s.session.root == root
                })
            };
            if matches(&original) {
                Some(original)
            } else {
                projects::all_windows(cx).into_iter().find(matches)
            }
        }
    }
    pub(crate) fn in_project(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let resolve = self.project_receiver();
        let receiver = cx.weak_entity();
        cx.defer(move |cx| {
            let owner = resolve(cx);
            let _ = receiver.update(cx, move |this, cx| {
                let Some(owner) = owner else {
                    this.notice = tr("无法打开工作区。").into();
                    cx.notify();
                    return;
                };
                this.pages.owner = Some(owner);
                let opened = owner
                    .update(cx, |s, w, cx| {
                        if s.modal.is_some()
                            || s.source.composing()
                            || s.editor.saving
                            || s.git.writing
                            || s.pages.owner.is_some()
                            || s.session.root != this.session.root
                        {
                            return false;
                        }
                        s.select_page(0, w, cx);
                        w.activate_window();
                        f(s, w, cx);
                        true
                    })
                    .unwrap_or(false);
                if !opened {
                    this.notice = tr("无法打开工作区。").into();
                    cx.notify();
                }
            });
        });
    }
    pub(crate) fn detach_active_page(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if ghostty_host::fullscreen::blocks_tabs(w) {
            return;
        }
        if self.pages.selected.is_some() {
            return self.detach_shell_page(w, cx);
        }
        if let Some(tabs) = MovingTabs::plan(self) {
            self.move_tabs(tabs, Destination::Detached, w, cx);
        }
    }

    pub(crate) fn toggle_page_fullscreen(
        &mut self,
        binding: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mode) = fullscreen::binding_mode(binding) else {
            return;
        };
        // TerminalController.toggleGhosttyFullScreen needs a live surface.
        // An empty tools page has no target for the system shortcut.
        if self.mode != Mode::Ordinary
            && self.deck().is_none()
            && !w.is_fullscreen()
            && !fullscreen::blocks_tabs(w)
        {
            return;
        }
        if self.mode == Mode::Ordinary
            || mode == FullMode::Native
            || w.is_fullscreen()
            || fullscreen::blocks_tabs(w)
            || self.pages.reunion.is_some()
        {
            return fullscreen::toggle_mode(w, mode);
        }
        if let Some(tabs) = MovingTabs::fullscreen(self) {
            self.move_tabs(tabs, Destination::Fullscreen(mode), w, cx);
        } else {
            fullscreen::toggle_mode(w, mode);
        }
    }

    fn can_rejoin(&self, peer: &Self, w: &Window, tools: bool) -> bool {
        self.session.root == peer.session.root
            && self.modal.is_none()
            && !self.source.composing()
            && !self.editor.saving
            && !self.git.writing
            && !fullscreen::blocks_tabs(w)
            && !w.is_fullscreen()
            && !ghostty_host::titles::attached_sheet(w)
            && (!tools
                || self.pages.closed[1] && self.tools.can_move_window() && !self.tools.busy())
    }

    pub(crate) fn poll_reunion(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(mut join) = self.pages.reunion else {
            return;
        };
        if self.modal.is_some()
            || self.source.composing()
            || self.editor.saving
            || self.git.writing
            || ghostty_host::titles::attached_sheet(w)
        {
            return;
        }
        let tools = !self.pages.closed[1];
        let peer_full = fullscreen::blocks_tabs(w);
        let Ok((original_full, can_return, conflict)) = join.original.update(cx, |s, d, _| {
            (
                fullscreen::blocks_tabs(d),
                s.can_rejoin(self, d, tools),
                (tools && !s.pages.closed[1]) || (join.slot == 0 && !s.pages.extra.is_empty()),
            )
        }) else {
            self.pages.reunion = None;
            return;
        };
        let active_full = if join.slot == 0 {
            original_full
        } else {
            peer_full
        };
        if active_full {
            join.entered = true;
            self.pages.reunion = Some(join);
            return;
        }
        if !join.entered && std::time::Instant::now() < join.deadline {
            return;
        }
        if conflict {
            // Both groups still have real jobs; neither may replace the other.
            self.pages.reunion = None;
            return;
        }
        if !can_return || peer_full || w.is_fullscreen() {
            return;
        }
        let tabs = MovingTabs {
            tools,
            extras: true,
            single: None,
            selected: join.slot,
            remaining: 0,
        };
        if !tabs.can_move(self) {
            return;
        }
        self.pages.reunion = None;
        self.move_tabs(tabs, Destination::Original(join), w, cx);
    }

    pub(super) fn move_tabs(
        &mut self,
        tabs: MovingTabs,
        destination: Destination,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some()
            || self.source.composing()
            || self.editor.saving
            || self.git.writing
            || !tabs.can_move(self)
        {
            self.notice = tr("无法移动终端标签页").into();
            cx.notify();
            return;
        }
        let session = if matches!(destination, Destination::Original(_)) {
            None
        } else {
            let mut session =
                match Session::open(Some(self.session.root.clone()), PathBuf::new(), None) {
                    Ok(session) => session,
                    Err(error) => {
                        self.notice = error.to_string();
                        cx.notify();
                        return;
                    }
                };
            session.settings = self.session.settings.clone();
            session
                .browser
                .selected_task
                .clone_from(&self.session.browser.selected_task);
            Some(session)
        };
        let source = w.window_handle().downcast::<Self>().unwrap();
        let project = self.pages.owner.unwrap_or(source);
        let mut bounds = w.window_bounds().get_bounds();
        if matches!(destination, Destination::Detached | Destination::MenuDetach) {
            let offset = if matches!(destination, Destination::MenuDetach) {
                ghostty_host::titles::menu_cascade()
            } else {
                20.
            };
            bounds.origin += point(px(offset), px(offset));
        }
        let mode = self.mode;
        let engine = self.engine.clone();
        let selected = self.active_page_slot();
        let position = self
            .pages
            .visible_slots()
            .iter()
            .position(|&i| i == selected)
            .unwrap_or_default();
        let origins = tabs
            .panes(self)
            .map(|p| (p.view_identity(), p.view.focus_handle(cx)))
            .collect();
        let keep_project = matches!(destination, Destination::Fullscreen(_)) && selected == 0;
        let previous = w.focused(cx);
        let mut finds = if keep_project {
            self.take_background_finds(origins, w, cx)
        } else {
            self.take_page_finds(origins, w, cx)
        };
        self.modal_focus.focus(w, cx);
        self.modal = Some(Modal::Moving);
        ghostty_host::titles::publish_script_tab(w, None, std::iter::empty());
        let hidden = self.source.view.clone();
        for p in tabs.panes(self) {
            p.view = hidden.clone();
        }
        cx.notify();
        w.defer(cx, |w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            w.refresh();
        });
        cx.spawn(async move |_, cx| {
            let mut second = None;
            for _ in 0..120 {
                let ready = cx.update(|cx| {
                    source.update(cx, |s, w, _| {
                        w.refresh();
                        s.modal == Some(Modal::Moving)
                            && finds.ready()
                            && tabs.panes(s).all(|p| p.ready_for_window_move())
                    })
                });
                match ready {
                    Err(_) => return,
                    Ok(true) => {
                        second = if let Destination::Original(join) = destination {
                            Some(join.original)
                        } else {
                            let opening = cx.update(|cx| {
                                open_page_group(
                                    session.unwrap(),
                                    engine,
                                    mode,
                                    Some(project),
                                    bounds,
                                    cx,
                                )
                            });
                            opening.await.ok()
                        };
                        break;
                    }
                    Ok(false) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await
                    }
                }
            }
            if let Some(dest) = second {
                let success = cx.update(|cx| {
                    source
                        .update(cx, |s, w, cx| {
                            if s.modal != Some(Modal::Moving)
                                || !dest
                                    .update(cx, |t, d, c| {
                                        if !tabs.handoff(s, t, destination, &mut finds, d, c) {
                                            return false;
                                        }
                                        if matches!(destination, Destination::MenuDetach)
                                            && selected == 0
                                        {
                                            // The editor must keep its own NSWindow. The
                                            // companion holds the remaining pages, so it
                                            // takes the old frame and the project cascades.
                                            // Both calls capture the source before either
                                            // frame change is applied on the main queue.
                                            ghostty_host::titles::inherit_menu_frame(w, d);
                                            ghostty_host::titles::inherit_menu_frame(d, w);
                                        } else if let Destination::Original(join) = destination
                                            && join.manual_focus == Some(true)
                                        {
                                            ghostty_host::titles::inherit_menu_frame(w, d);
                                        }
                                        if let Destination::Fullscreen(full) = destination {
                                            t.pages.reunion = Some(Reunion {
                                                original: source,
                                                manual_focus: None,
                                                slot: selected,
                                                position,
                                                entered: false,
                                                deadline: std::time::Instant::now()
                                                    + Duration::from_secs(2),
                                            });
                                            if selected != 0 {
                                                d.activate_window();
                                                fullscreen::toggle_mode(d, full);
                                            } else {
                                                present_background(d, c);
                                            }
                                        }
                                        true
                                    })
                                    .unwrap_or(false)
                            {
                                return false;
                            }
                            if matches!(destination, Destination::Original(_)) {
                                s.pages.selected = None;
                                s.tools.visible = false;
                                w.remove_window();
                                return true;
                            }
                            s.modal = None;
                            s.pages.epoch += 1;
                            if keep_project && let Some(focus) = &previous {
                                focus.focus(w, cx);
                            } else {
                                s.select_page(tabs.remaining, w, cx);
                            }
                            if selected == 0 {
                                w.activate_window();
                                if let Destination::Fullscreen(full) = destination {
                                    fullscreen::toggle_mode(w, full);
                                }
                            } else if matches!(destination, Destination::Fullscreen(_)) {
                                present_background(w, cx);
                            }
                            s.remember_files();
                            cx.notify();
                            true
                        })
                        .unwrap_or(false)
                });
                if success {
                    return;
                }
                if !matches!(destination, Destination::Original(_)) {
                    cx.update(|cx| {
                        let _ = dest.update(cx, |_, w, _| w.remove_window());
                    });
                }
            }
            // A Space transition or an unavailable native view can reject a
            // move. Do not close, relaunch or replace any of the original jobs.
            loop {
                let done = cx.update(|cx| {
                    source
                        .update(cx, |s, w, cx| {
                            if s.modal != Some(Modal::Moving) {
                                return true;
                            }
                            if !finds.ready() || !tabs.reattach(s, w, cx) {
                                w.refresh();
                                return false;
                            }
                            s.modal = None;
                            s.notice = tr("无法移动终端标签页").into();
                            s.select_page(selected, w, cx);
                            if s.tools.visible {
                                s.tools.sync_visibility();
                                if let Some(p) = s.tools.service_target(w, cx) {
                                    p.view.focus_handle(cx).focus(w, cx);
                                }
                            }
                            s.restore_page_finds(&mut finds, w, cx);
                            cx.notify();
                            true
                        })
                        .unwrap_or(true)
                });
                if done {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
        })
        .detach();
    }
}

// A single fullscreen Shell returns from peer storage index zero. A
// manual merge may append several Shells and retains the selected offset.
fn merged_slot(existing: usize, slot: usize, manual: bool) -> usize {
    existing + if manual { slot } else { 2 }
}
#[core::prelude::v1::test]
fn selected_shell_survives_background_closes_and_group_merges() {
    assert_eq!(merged_slot(1, 5, false), 3);
    assert_eq!(merged_slot(1, 5, true), 6);
    assert_eq!(merged_slot(0, 2, true), 2);
}
