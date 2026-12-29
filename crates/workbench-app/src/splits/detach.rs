//! Move a project Shell tab with its complete split tree, without replacing
//! its sessions. The source slots stay reserved until the destination owns
//! all the native views. AppKit can refuse a window during a Space change.
use super::*;
use ghostty_host::titles;

impl Workbench {
    pub(crate) fn detach_shell_page(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.pages.selected else {
            return;
        };
        let visible = self.pages.visible_slots();
        let Some(at) = visible.iter().position(|&id| id == index + 2) else {
            return;
        };
        if self.modal.is_some() || self.source.composing() || visible.len() < 2 {
            return;
        }
        let source = &self.pages.extra[index];
        if source.grab.is_some()
            || source.drag.is_some()
            || source.find_owners().any(|p| !p.can_move_group())
        {
            return;
        }
        let directory = source
            .directory()
            .filter(|d| d.is_dir())
            .unwrap_or_else(|| self.session.root.clone());
        let session = match Session::open(Some(directory), self.session.root.clone(), None) {
            Ok(session) => session,
            Err(e) => {
                self.notice = e.to_string();
                cx.notify();
                return;
            }
        };
        let engine = self.engine.for_directory(&session.root);
        let owner = w.window_handle().downcast::<Self>().unwrap();
        let mut bounds = w.window_bounds().get_bounds();
        bounds.origin += point(px(20.), px(20.));
        let origins = source
            .find_owners()
            .map(|p| (p.view_identity(), p.view.focus_handle(cx)))
            .collect();
        let Some(mut tree) = self.pages.extra[index].retain_for_move(&self.source) else {
            return;
        };
        tree.keep_finds(self.take_page_finds(origins, w, cx));
        let tree = Rc::new(tree);
        self.modal_focus.focus(w, cx);
        titles::publish_script_tab(w, None, std::iter::empty());
        self.modal = Some(Modal::Moving);
        for pane in self.pages.extra[index].panes.values_mut() {
            pane.view = self.source.view.clone();
        }
        cx.notify();
        w.defer(cx, |w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            w.refresh();
        });
        #[cfg(debug_assertions)]
        let refused = cx.try_global::<DetachProbe>().is_some_and(|p| p.phase == 1);
        cx.spawn(async move |_, cx| {
            let mut pending = None;
            for _ in 0..120 {
                if tree.ready() {
                    #[cfg(debug_assertions)]
                    if refused {
                        break;
                    }
                    pending = Some(cx.update(|cx| {
                        ordinary::open(
                            session,
                            Some(ordinary::Initial::Reopen(tree.clone(), 0, bounds)),
                            engine,
                            None,
                            cx,
                        )
                    }));
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                if !cx.update(|cx| {
                    owner
                        .update(cx, |s, w, _| {
                            w.refresh();
                            s.modal == Some(Modal::Moving)
                        })
                        .unwrap_or(false)
                }) {
                    return;
                }
            }
            let moved = match pending {
                Some(open) => open.await.is_ok() && tree.attached(),
                None => false,
            };
            let mut restored = Vec::new();
            loop {
                let finished = cx.update(|cx| {
                    owner
                        .update(cx, |s, w, cx| {
                            if s.modal != Some(Modal::Moving) || s.pages.selected != Some(index) {
                                return true;
                            }
                            if moved {
                                s.pages.selected = None;
                                s.pages.remove_extra(index);
                                s.pages.epoch += 1;
                                s.modal = None;
                                s.select_visible(at.min(visible.len() - 2), w, cx);
                            } else {
                                let page = &mut s.pages.extra[index];
                                for (&id, p) in &mut page.panes {
                                    if !restored.contains(&id) && p.reattach_after_move(w, cx) {
                                        terminals::configure(p);
                                        p.view.reserve_action::<Info>();
                                        p.set_parked(false);
                                        restored.push(id);
                                    }
                                }
                                if restored.len() != page.panes.len()
                                    || !tree.ready_finds()
                                    || !tree.restore_history(page, w, cx)
                                {
                                    w.refresh();
                                    return false;
                                }
                                s.modal = None;
                                s.notice = tr("无法移动终端标签页").into();
                                s.select_page(index + 2, w, cx);
                                tree.restore_finds(s, w, cx);
                            }
                            cx.notify();
                            true
                        })
                        .unwrap_or(true)
                });
                if finished {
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

#[cfg(debug_assertions)]
#[derive(Default)]
struct DetachProbe {
    phase: u8,
    pids: Vec<u64>,
    active: u64,
    closed: u64,
}
#[cfg(debug_assertions)]
impl Global for DetachProbe {}
#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn probe_detach(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        let pids = |d: &Deck| d.leaves().map(Pane::fixture_pid).collect::<Vec<_>>();
        if n >= 220 {
            eprintln!(
                "Detach timeout phase={:?} moving={}",
                cx.try_global::<DetachProbe>().map(|p| p.phase),
                self.modal == Some(Modal::Moving)
            );
            return cx.quit();
        }
        if self.modal == Some(Modal::Moving) {
            return;
        }
        let Some(test) = cx.try_global::<DetachProbe>() else {
            assert_eq!(self.pages.visible_slots(), [0, 1, 2, 3, 4]);
            assert_eq!(self.active_page_slot(), 4);
            if !self.pages.extra[2].ready() || projects::all_windows(cx).len() != 1 {
                return;
            }
            eprintln!("Project strip menu_once=true dock_selected=true no_extra_window=true");
            self.split(Operation::Add(Side::Right), w, cx);
            assert!(self.pages.extra[2].multiple());
            cx.set_global(DetachProbe::default());
            return;
        };
        match test.phase {
            0 => {
                let page = &mut self.pages.extra[2];
                if !page.ready() || page.leaves().any(|p| p.fixture_pid() == 0) {
                    return;
                }
                if !page.probe(c"右侧查询", c"", true) {
                    return;
                }
                cx.global_mut::<DetachProbe>().phase = 4;
            }
            4 => {
                if !self.pages.extra[2].probe(c"右侧查询", c"", false) {
                    return;
                }
                self.open_search_with(true, "右侧查询", w, cx);
                cx.global_mut::<DetachProbe>().phase = 5;
            }
            5 => {
                let page = &self.pages.extra[2];
                if !self.probe_owns_find(page, c"右侧查询", cx) {
                    return;
                }
                page.panes[&0].view.focus_handle(cx).focus(w, cx);
                cx.global_mut::<DetachProbe>().phase = 6;
            }
            6 => {
                let page = &self.pages.extra[2];
                if !page.primary() || !page.ready() || !page.probe(c"左侧查询", c"", true) {
                    return;
                }
                cx.global_mut::<DetachProbe>().phase = 7;
            }
            7 => {
                if !self.pages.extra[2].probe(c"左侧查询", c"", false) {
                    return;
                }
                self.open_search_with(true, "左侧查询", w, cx);
                cx.global_mut::<DetachProbe>().phase = 8;
            }
            8 => {
                let page = &self.pages.extra[2];
                if !self.probe_owns_find(page, c"左侧查询", cx) {
                    return;
                }
                page.panes[&1].view.focus_handle(cx).focus(w, cx);
                cx.global_mut::<DetachProbe>().phase = 9;
            }
            9 => {
                let page = &mut self.pages.extra[2];
                if page.primary() || !page.ready() {
                    return;
                }
                self.split(Operation::Add(Side::Right), w, cx);
                cx.global_mut::<DetachProbe>().phase = 10;
            }
            10 => {
                let d = &self.pages.extra[2];
                if d.active != 2
                    || !d.ready()
                    || d.fixture_pid() == 0
                    || !d.probe(c"撤销查询", c"", true)
                {
                    return;
                }
                cx.global_mut::<DetachProbe>().phase = 11;
            }
            11 => {
                let d = &self.pages.extra[2];
                if !d.probe(c"撤销查询", c"", false) {
                    return;
                }
                self.open_search_with(true, "撤销查询", w, cx);
                cx.global_mut::<DetachProbe>().phase = 12;
            }
            12 => {
                let d = &self.pages.extra[2];
                if !self.probe_owns_find(d, c"撤销查询", cx) {
                    return;
                }
                let closed = d.fixture_pid();
                d.view.focus_handle(cx).focus(w, cx);
                self.split(Operation::Remove, w, cx);
                self.pages.extra[2].panes[&1]
                    .view
                    .focus_handle(cx)
                    .focus(w, cx);
                let probe = cx.global_mut::<DetachProbe>();
                probe.closed = closed;
                probe.phase = 13;
            }
            13 => {
                let page = &mut self.pages.extra[2];
                if page.active != 1 || !page.ready() {
                    return;
                }
                assert_eq!(page.moves.parked[&2].fixture_pid(), test.closed);
                page.set_tab_title("拆分工作区😀");
                let pids = pids(page);
                assert!(pids.len() == 2 && !pids.contains(&0) && pids[0] != pids[1]);
                cx.set_global(DetachProbe {
                    phase: 1,
                    pids,
                    active: page.fixture_pid(),
                    closed: test.closed,
                });
                assert!(self.host_binding("move_tab_to_new_window", w, cx));
                assert!(self.modal == Some(Modal::Moving));
            }
            1 => {
                assert_eq!(self.pages.visible_slots(), [0, 1, 2, 3, 4]);
                let d = &self.pages.extra[2];
                if !d.ready() {
                    return;
                }
                eprintln!(
                    "Shell queries rollback={} peer={}",
                    self.probe_owns_find(d, c"右侧查询", cx),
                    self.probe_owns_find(&d.panes[&0], c"左侧查询", cx)
                );
                eprintln!(
                    "Shell queries parked={}",
                    d.moves
                        .parked
                        .get(&2)
                        .is_some_and(|p| p.fixture_pid() == test.closed
                            && self.probe_owns_find(p, c"撤销查询", cx))
                );
                assert_eq!(test.pids, pids(d));
                assert_eq!(test.active, d.fixture_pid());
                assert_eq!(d.titles.custom_tab(), Some("拆分工作区😀"));
                assert!(d.focus_id(w, cx).is_some());
                assert_eq!(projects::all_windows(cx).len(), 1);
                assert_eq!(self.notice, tr("无法移动终端标签页"));
                cx.global_mut::<DetachProbe>().phase = 2;
                assert!(self.host_binding("move_tab_to_new_window", w, cx));
                assert!(self.modal == Some(Modal::Moving));
            }
            2 | 3 | 14 => {
                assert_eq!(self.pages.visible_slots(), [0, 1, 2, 3]);
                assert_eq!(self.active_page_slot(), 3);
                let peer = projects::all_windows(cx)
                    .into_iter()
                    .find(|h| h.window_id() != w.window_handle().window_id())
                    .unwrap();
                let step = test.phase;
                let expected = test.pids.clone();
                let focus = test.active;
                let closed = test.closed;
                let ok = peer
                    .update(cx, |s, other, cx| {
                        request_fixture_frame(other, cx);
                        assert!(s.mode == Mode::Ordinary);
                        let d = &s.shells[0];
                        if step == 14 {
                            if !d.ready()
                                || d.fixture_pid() != closed
                                || !s.probe_owns_find(d, c"撤销查询", cx)
                                || s.search_origin != Some(d.view.focus_handle(cx))
                            {
                                return false;
                            }
                            assert!(s.undo_move(true, other, cx));
                            let d = &s.shells[0];
                            eprintln!(
                                "Shell queries undo=true redo={} focus={}",
                                expected == pids(d) && d.moves.parked[&2].fixture_pid() == closed,
                                d.fixture_pid() == focus
                                    && s.probe_owns_find(d, c"右侧查询", cx)
                                    && s.search_origin == Some(d.view.focus_handle(cx))
                            );
                            other.remove_window();
                            return true;
                        }
                        assert_eq!(expected, pids(d));
                        assert_eq!(focus, d.fixture_pid());
                        assert!(d.multiple());
                        assert!(
                            d.leaves()
                                .all(|p| p.titles.custom_tab() == Some("拆分工作区😀"))
                        );
                        if !d.ready() {
                            return false;
                        }
                        if step == 2 {
                            eprintln!(
                                "Shell queries moved={} peer={}",
                                s.probe_owns_find(d, c"右侧查询", cx)
                                    && s.search_origin == Some(d.view.focus_handle(cx)),
                                s.probe_owns_find(&d.panes[&0], c"左侧查询", cx)
                            );
                            return d.probe(c"DETACHED", c"NOT-HERE", true);
                        }
                        let valid = d.probe(c"DETACHED", c"NOT-HERE", false);
                        if valid && !s.undo_move(false, other, cx) {
                            eprintln!("Shell queries undo=false");
                            other.remove_window();
                            w.remove_window();
                            return false;
                        }
                        valid
                    })
                    .unwrap();
                if !ok {
                    return;
                }
                if step == 2 {
                    cx.global_mut::<DetachProbe>().phase = 3;
                } else if step == 3 {
                    cx.global_mut::<DetachProbe>().phase = 14;
                } else {
                    eprintln!(
                        "Project detach rollback=true grouped=true pids=true title=true active=true input=true"
                    );
                    w.remove_window();
                }
            }
            _ => unreachable!(),
        }
    }
}
