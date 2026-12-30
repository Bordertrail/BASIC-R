use super::transfer_history::Exchange;
use super::*;
use ghostty_host::{titles, transfer::Transfer};

impl Workbench {
    fn receiving_zone(&self, pos: Point<Pixels>, w: &Window) -> Option<(usize, Side, Rect)> {
        if self.mode != Mode::Ordinary || self.modal.is_some() || titles::quick_host(w) {
            return None;
        }
        let d = &self.shells[0];
        if d.grab.is_some() || d.drag.is_some() || d.zoom {
            return None;
        }
        let frame = d.frame.get();
        let local = pos - frame.origin;
        d.geometry
            .borrow()
            .drop_zone(usize::MAX, f32::from(local.x), f32::from(local.y))
    }
    pub(super) fn preview_remote(
        &mut self,
        number: isize,
        pos: Point<Pixels>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let ticket = Rc::new(());
        for h in projects::all_windows(cx) {
            if h.window_id() == w.window_handle().window_id() {
                continue;
            }
            if h.update(cx, |s, w, cx| {
                if titles::parent(w) != Some(number) {
                    return false;
                }
                let Some((_, _, region)) = s.receiving_zone(pos, w) else {
                    return false;
                };
                let d = &mut s.shells[0];
                if d.incoming.as_ref().map(|(_, r)| *r) != Some(region) {
                    cx.notify();
                }
                d.incoming = Some((Rc::downgrade(&ticket), region));
                true
            })
            .unwrap_or(false)
            {
                self.shells[0].outgoing = Some(ticket);
                return;
            }
        }
    }
    fn take_split(
        &mut self,
        token: &Transfer,
        reverse: Option<&Rc<Exchange>>,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (layout, id) = if let Some(step) = reverse {
            if !step.available(self) {
                return false;
            }
            let Some((_, layout, id)) = &step.restore else {
                return false;
            };
            let d = &self.shells[0];
            if d.grab.is_some()
                || d.drag.is_some()
                || d.panes.contains_key(id)
                || layout.layout().panes.len() != d.panes.len() + 1
                || !d.panes.keys().all(|id| layout.contains(*id))
            {
                return false;
            }
            (layout.clone(), *id)
        } else {
            let Some((target, side, _)) = self.receiving_zone(pos, w) else {
                return false;
            };
            let d = &self.shells[0];
            let mut layout = d.tree.clone();
            let id = d.next;
            if !layout.split(target, id, side) {
                return false;
            }
            (layout, id)
        };
        let Some(mut pane) = token.attach(w, cx) else {
            return false;
        };
        terminals::configure(&pane);
        pane.view.reserve_action::<Info>();
        self.switch_find(&pane.view.focus_handle(cx), w, cx);
        let d = &mut self.shells[0];
        pane.set_tab_title(d.titles.custom_tab().unwrap_or_default());
        d.panes.insert(id, pane);
        d.incoming = None;
        d.tree = layout;
        d.next = d.next.max(id + 1);
        d.zoom = false;
        d.exchange = None;
        d.active = id;
        d.moves = Default::default();
        d.show(true);
        d.publish_tab(w);
        d.view.focus_handle(cx).focus(w, cx);
        w.activate_window();
        cx.notify();
        true
    }
    pub(crate) fn move_terminal(
        &mut self,
        id: usize,
        number: isize,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.start_transfer(id, number, pos, None, w, cx)
    }
    pub(super) fn start_transfer(
        &mut self,
        id: usize,
        number: isize,
        pos: Point<Pixels>,
        reverse: Option<Rc<Exchange>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mode != Mode::Ordinary
            || self.modal.is_some()
            || titles::quick_host(w)
            || number < 0
        {
            return false;
        }
        let d = &self.shells[0];
        if number == 0 && !d.multiple() {
            return false;
        }
        let Some(p) = d.panes.get(&id) else {
            return false;
        };
        let owner = w.window_handle().downcast::<Workbench>().unwrap();
        let restore = d.multiple().then(|| (owner, d.tree.clone(), id));
        let anchor = ghostty_host::transfer::anchor(w).unwrap_or(pos);
        let target = if number == 0 {
            None
        } else {
            let Some(h) = projects::all_windows(cx).into_iter().find(|h| {
                h.window_id() != owner.window_id()
                    && h.update(cx, |s, w, _| {
                        s.mode == Mode::Ordinary
                            && s.modal.is_none()
                            && titles::parent(w) == Some(number)
                    })
                    .unwrap_or(false)
            }) else {
                return false;
            };
            Some(h)
        };
        let dir = p
            .directory()
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| self.session.root.clone());
        let root = self.session.root.clone();
        let engine = self.engine.for_directory(&dir);
        let origin = p.view.focus_handle(cx);
        let Some(token) = self.shells[0]
            .panes
            .get_mut(&id)
            .and_then(|p| p.begin_transfer(&self.source))
        else {
            return false;
        };
        self.modal_focus.focus(w, cx);
        let mut moving = self.take_moving_find(&origin, w, cx);
        self.modal = Some(Modal::Moving);
        titles::publish_script_tab(w, None, std::iter::empty());
        cx.notify();
        w.defer(cx, |w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            w.refresh();
        });
        cx.spawn(async move |_, cx| {
            while !token.ready()
                || moving
                    .as_ref()
                    .is_some_and(|find| !find.field.native_detached())
            {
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
            let mut receiver = target;
            if let Some(h) = target {
                cx.update(|cx| {
                    let _ = h.update(cx, |s, w, cx| {
                        s.take_split(&token, reverse.as_ref(), pos, w, cx)
                    });
                });
            } else if let Ok(session) = Session::open(Some(dir), root, None) {
                let pending = cx.update(|cx| {
                    ordinary::open(
                        session,
                        Some(ordinary::Initial::Moved(token.clone(), pos)),
                        engine,
                        None,
                        cx,
                    )
                });
                receiver = pending.await.ok();
            }
            cx.update(|cx| {
                let history = receiver.filter(|_| token.attached()).and_then(|h| {
                    if let Some(find) = moving.take() {
                        let _ = h.update(cx, |s, w, cx| {
                            let origin = s.shells[0].view.focus_handle(cx);
                            s.restore_moving_find(find, origin, w, cx);
                        });
                    }
                    Exchange::install(
                        h,
                        restore,
                        anchor,
                        reverse.as_ref().is_some_and(|r| !r.redo),
                        cx,
                    )
                });
                let _ = owner.update(cx, |s, w, cx| {
                    let d = &mut s.shells[0];
                    if token.attached() {
                        if !d.multiple() {
                            s.close_authorized(w, cx);
                            return;
                        }
                        d.remove_leaf(id, Removal::Discard);
                        d.exchange = history;
                    } else if let Some(pane) = token.attach(w, cx) {
                        terminals::configure(&pane);
                        pane.view.reserve_action::<Info>();
                        d.panes.insert(id, pane);
                    }
                    s.modal = None;
                    d.show(true);
                    d.publish_tab(w);
                    let focus = d.view.focus_handle(cx);
                    if let Some(find) = moving
                        && let Some(pane) = d.panes.get(&id)
                    {
                        let origin = pane.view.focus_handle(cx);
                        s.restore_moving_find(find, origin, w, cx);
                    }
                    s.switch_find(&focus, w, cx);
                    focus.focus(w, cx);
                    cx.notify();
                });
            });
        })
        .detach();
        true
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn transfer_check(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        thread_local! {static PID:Cell<u64>=const{Cell::new(0)};}
        let peers = projects::all_windows(cx)
            .into_iter()
            .filter(|h| h.window_id() != w.window_handle().window_id())
            .collect::<Vec<_>>();
        for h in peers.iter().filter(|_| {
            matches!(
                n,
                3 | 6 | 7 | 13 | 14 | 18 | 19 | 23 | 24 | 28 | 29 | 33 | 34 | 38 | 39
            )
        }) {
            let _ = h.update(cx, |s, w, cx| {
                w.refresh();
                s.shells[0].request_test_frame();
                w.defer(cx, |w, cx| {
                    w.draw(cx).clear(cx);
                    w.refresh();
                });
            });
        }
        let pid = PID.get();
        let moved = peers
            .iter()
            .find(|h| h.read(cx).is_ok_and(|s| s.shells[0].fixture_pid() == pid));
        let ok = match n {
            1 => {
                self.new_window(false, w, cx);
                true
            }
            5 | 8 | 11 | 21 | 31 => {
                peers.len() == 1
                    && peers[0]
                        .update(cx, |s, w, cx| {
                            let d = &s.shells[0];
                            let id = d.active;
                            eprintln!(
                                "Transfer {n} pid={} count={} focus={} pending={}",
                                d.fixture_pid(),
                                d.panes.len(),
                                d.view.focus_handle(cx).is_focused(w),
                                s.modal.is_some()
                            );
                            match n {
                                5 => {
                                    eprintln!("M0 pid={}", d.fixture_pid());
                                    d.view.focus_handle(cx).focus(w, cx);
                                    s.split(Operation::Add(Side::Right), w, cx);
                                    s.shells[0].multiple()
                                }
                                8 => {
                                    PID.set(d.fixture_pid());
                                    eprintln!("M0 pid={}", PID.get());
                                    PID.get() > 1 && d.probe(c"转移窗口", c"", true)
                                }
                                11 => {
                                    d.probe(c"转移窗口", c"", false)
                                        && d.fixture_binding(c"select_all")
                                        && s.move_terminal(id, 0, point(px(520.), px(650.)), w, cx)
                                }
                                21 | 31 => {
                                    let valid = d.multiple()
                                        && d.fixture_pid() == pid
                                        && d.view.focus_handle(cx).is_focused(w)
                                        && d.probe(c"转移窗口", c"", false)
                                        && d.has_terminal_selection();
                                    eprintln!(
                                        "Transfer merged={valid} selection={}",
                                        d.has_terminal_selection()
                                    );
                                    if n == 31 {
                                        eprintln!("Transfer undo_redo={valid}");
                                    }
                                    valid && s.undo_move(false, w, cx)
                                }
                                _ => false,
                            }
                        })
                        .unwrap_or(false)
            }
            35 => {
                peers.len() == 2
                    && moved.is_some_and(|h| {
                        let dest = peers
                            .iter()
                            .find(|p| p.window_id() != h.window_id())
                            .unwrap();
                        let changed = dest
                            .update(cx, |s, w, cx| {
                                let d = &s.shells[0];
                                d.view.focus_handle(cx).focus(w, cx);
                                s.split(Operation::Add(Side::Down), w, cx);
                                s.shells[0].multiple()
                            })
                            .unwrap_or(false);
                        let rejected = h
                            .update(cx, |s, w, cx| !s.undo_move(true, w, cx))
                            .unwrap_or(false);
                        let valid = changed && rejected;
                        eprintln!("Transfer stale_rejected={valid}");
                        valid
                    })
            }
            16 | 26 | 36 => {
                peers.len() == 2
                    && moved.is_some_and(|h| {
                        let dest = peers
                            .iter()
                            .find(|peer| peer.window_id() != h.window_id())
                            .unwrap();
                        let number = dest
                            .update(cx, |_, w, _| titles::parent(w).unwrap())
                            .unwrap();
                        let valid = h
                            .update(cx, |s, w, cx| {
                                let d = &s.shells[0];
                                let id = d.active;
                                let ready = d.probe(c"转移窗口", c"", false)
                                    && d.has_terminal_selection()
                                    && d.view.focus_handle(cx).is_focused(w);
                                eprintln!(
                                    "Transfer detached={ready} selection={} focus={} pid={}",
                                    d.has_terminal_selection(),
                                    d.view.focus_handle(cx).is_focused(w),
                                    d.fixture_pid()
                                );
                                if n == 26 {
                                    return ready && s.undo_move(true, w, cx);
                                }
                                if n == 16 && ready {
                                    let Some(end) =
                                        ghostty_host::transfer::fixture_point(w, number)
                                    else {
                                        eprintln!("Transfer no visible drop point");
                                        return false;
                                    };
                                    let frame = d.frame.get();
                                    let start =
                                        frame.origin + point(frame.size.width * 0.5, px(6.));
                                    Self::drag_fixture(start, end, Some(*dest), w, cx);
                                    return true;
                                }
                                ready && s.move_terminal(id, number, point(px(40.), px(80.)), w, cx)
                            })
                            .unwrap_or(false);
                        if n == 36 {
                            let _ = dest.update(cx, |s, w, cx| {
                                s.modal = Some(Modal::Close);
                                s.close_authorized(w, cx)
                            });
                        }
                        valid
                    })
            }
            40 => {
                peers.len() == 1
                    && moved.is_some_and(|h| {
                        h.update(cx, |s, w, cx| {
                            let d = &s.shells[0];
                            let valid = s.modal.is_none()
                                && d.probe(c"转移窗口", c"", false)
                                && d.view.focus_handle(cx).is_focused(w)
                                && d.probe(c"回退", c"", true);
                            eprintln!("Transfer rollback={valid}");
                            valid
                        })
                        .unwrap_or(false)
                    })
            }
            43 => {
                if let Some(h) = moved {
                    let _ = h.update(cx, |s, w, cx| {
                        if s.shells[0].probe(c"回退", c"", false) {
                            eprintln!("Transfer input=true");
                        }
                        s.close_authorized(w, cx);
                    });
                }
                true
            }
            45 => {
                w.remove_window();
                true
            }
            _ => true,
        };
        if !ok {
            eprintln!("Transfer failed step={n} peers={}", peers.len());
            cx.quit();
        }
    }
}

#[cfg(debug_assertions)]
#[derive(Default)]
struct TravelProbe {
    pid: u64,
    joined: [u32; 2],
    detached: [u32; 2],
    scrolled_step: u32,
}
#[cfg(debug_assertions)]
impl Global for TravelProbe {}

#[cfg(debug_assertions)]
impl Workbench {
    // The parent driver does not require a foreground window. The source
    // and destination are both real ordinary windows with their own PTYs.
    pub(crate) fn transfer_find_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let peers = projects::all_windows(cx)
            .into_iter()
            .filter(|h| h.window_id() != w.window_handle().window_id())
            .collect::<Vec<_>>();
        for peer in &peers {
            let _ = peer.update(cx, |_, w, cx| request_fixture_frame(w, cx));
        }
        if n == 1 {
            cx.set_global(TravelProbe::default());
            self.surface_config("undo-timeout = 20s\n", cx);
            self.new_window(false, w, cx);
            return true;
        }
        if n == 16 {
            if !peers.is_empty() {
                return false;
            }
            w.remove_window();
            return true;
        }
        let joined = matches!(n, 2..=8 | 11 | 15);
        if peers.len() != if joined { 1 } else { 2 }
            || peers
                .iter()
                .any(|h| !h.read(cx).is_ok_and(|s| s.modal.is_none()))
        {
            return false;
        }
        let pid = cx.global::<TravelProbe>().pid;
        let mut receiver = None;
        let moving = if joined {
            peers[0]
        } else {
            let Some(&h) = peers
                .iter()
                .find(|h| h.read(cx).is_ok_and(|s| s.shells[0].fixture_pid() == pid))
            else {
                return false;
            };
            let Some(other) = peers.iter().find(|p| p.window_id() != h.window_id()) else {
                return false;
            };
            if n == 13 {
                receiver = other.update(cx, |_, w, _| titles::parent(w)).ok().flatten();
            }
            let base = other.read(cx).unwrap();
            if !base.shells[0].exchange.as_ref().is_some_and(|x| x.valid()) {
                return false;
            }
            if !base.search.fixture_attached() {
                return false;
            }
            eprintln!(
                "Transfer find source{n}={} counts={:?}",
                base.search_origin == Some(base.shells[0].view.focus_handle(cx))
                    && base.search.fixture_needle(c"原窗查询")
                    && base.search.search_counts() == [-1, 2],
                base.search.search_counts()
            );
            h
        };
        moving
            .update(cx, |s, w, cx| {
                let d = &s.shells[0];
                if n >= 9 && (!s.search.fixture_attached() || !d.ready() || d.exchange.is_none()) {
                    return false;
                }
                let [cols, rows, _, _] = d.metrics();
                let grid = [cols, rows];
                if n >= 9 {
                    eprintln!(
                        "Transfer find step={n} grid={grid:?} counts={:?}",
                        s.search.search_counts()
                    );
                }
                // The restored donor can be taller than the detached window.
                // Shrinking the PTY moves its first lines into scrollback.
                // Bring those lines into the viewport for the same positive
                // and negative text checks, without changing the selection.
                let travel = cx.global::<TravelProbe>();
                if matches!(n, 9 | 12)
                    && rows < travel.joined[1]
                    && travel.scrolled_step != n
                    && !d.probe(c"移出查询", c"", false)
                {
                    if d.fixture_binding(c"scroll_to_top") {
                        cx.global_mut::<TravelProbe>().scrolled_step = n;
                        eprintln!("Transfer find scrollback{n}=true");
                    }
                    return false;
                }
                // Both BASIC builds invalidate the selection on terminal
                // reflow. A rejected drop at the same size must retain it.
                let valid = |selected| {
                    let origin = s.search_origin == Some(d.view.focus_handle(cx));
                    let query = s.search.fixture_needle(c"移出查询");
                    let session = d.fixture_pid() == pid;
                    let content = d.probe(c"移出查询", c"原窗查询", false);
                    if !(origin && query && session && content) {
                        eprintln!("Transfer find pending origin={origin} query={query} session={session} content={content}");
                    }
                    origin && query && session && content && s.search.search_counts() == [selected, 2]
                };
                match n {
                    2 if d.ready() => return d.probe(c"原窗查询", c"", true),
                    3 if d.probe(c"原窗查询", c"", false) => {
                        s.open_search_with(true, "原窗查询", w, cx)
                    }
                    4 if s.search.search_counts() == [-1, 2] => {
                        d.view.focus_handle(cx).focus(w, cx);
                        s.split(Operation::Add(Side::Right), w, cx);
                    }
                    5 if d.multiple() && d.ready() => return d.probe(c"移出查询", c"", true),
                    6 if d.probe(c"移出查询", c"原窗查询", false) => {
                        s.open_search_with(true, "移出查询", w, cx)
                    }
                    7 if s.search.search_counts() == [-1, 2]
                        && s.parked_counts(&d.panes[&0], true, cx) == Some([-1, 2]) =>
                    {
                        s.act(Op::Match(false), w, cx);
                    }
                    8 if s.search.search_counts() == [0, 2] => {
                        let pid = d.fixture_pid();
                        eprintln!("M0 pid={pid}");
                        cx.set_global(TravelProbe {
                            pid,
                            joined: grid,
                            ..Default::default()
                        });
                        eprintln!(
                            "Transfer find start grid={grid:?} counts={:?}",
                            s.search.search_counts()
                        );
                        d.view.focus_handle(cx).focus(w, cx);
                        return s.move_terminal(d.active, 0, point(px(520.), px(650.)), w, cx);
                    }
                    9 | 12 if grid != cx.global::<TravelProbe>().joined && valid(-1) => {
                        eprintln!("Transfer find detached{n}=true");
                        s.act(Op::Match(false), w, cx);
                    }
                    10 | 13 | 14 if valid(0) => {
                        eprintln!("Transfer find next{n}=true");
                        if n == 13 {
                            let Some(number) = receiver else {
                                return false;
                            };
                            cx.global_mut::<TravelProbe>().detached = grid;
                            return s.move_terminal(
                                d.active,
                                number,
                                point(px(-100.), px(-100.)),
                                w,
                                cx,
                            );
                        }
                        if n == 14 {
                            eprintln!(
                                "Transfer find rollback={}",
                                grid == cx.global::<TravelProbe>().detached
                            );
                        }
                        return s.undo_move(false, w, cx);
                    }
                    11 | 15
                        if d.multiple()
                            && grid == cx.global::<TravelProbe>().joined
                            && valid(-1) =>
                    {
                        let other = d.panes[&0].view.focus_handle(cx);
                        if !s.split_finds.iter().any(|f| {
                            f.origin == other
                                && f.field.fixture_attached()
                                && f.field.fixture_needle(c"原窗查询")
                                && f.field.search_counts() == [-1, 2]
                        }) {
                            return false;
                        }
                        eprintln!("Transfer find joined{n}=true");
                        if n == 11 {
                            return s.undo_move(true, w, cx);
                        }
                        s.close_authorized(w, cx);
                    }
                    _ => return false,
                }
                true
            })
            .unwrap_or(false)
    }
}
