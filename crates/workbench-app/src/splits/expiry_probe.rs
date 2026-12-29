use super::*;
use std::time::Instant;

#[derive(Default)]
struct TimedMove {
    pid: u64,
    closed: Option<Instant>,
}
impl Global for TimedMove {}
fn alive(pid: u64) -> bool {
    assert!(pid > 1);
    std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .output()
        .is_ok_and(|out| out.status.success())
}
impl Workbench {
    pub(crate) fn expiry_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut peers = projects::all_windows(cx);
        peers.retain(|h| h.window_id() != w.window_handle().window_id());
        if n == 1 {
            cx.set_global(TimedMove::default());
            self.surface_config("undo-timeout = 1s 400ms\n", cx);
            assert_eq!(ghostty_host::status::undo_timeout_ms(), 1400);
            self.new_window(false, w, cx);
            return true;
        }
        if n == 13 {
            if !peers.is_empty() {
                return false;
            }
            eprintln!(
                "Expiry retained=true detached=true disabled=true released=true notification_isolated=true"
            );
            self.close_authorized(w, cx);
            return true;
        }
        if n >= 10 {
            if peers.len() != 2 {
                return false;
            }
            for h in &peers {
                if !h
                    .read(cx)
                    .is_ok_and(|v| v.modal.is_none() && !v.shells[0].multiple())
                {
                    return false;
                }
            }
            let pid = cx.global::<TimedMove>().pid;
            assert_eq!(
                peers
                    .iter()
                    .filter(|h| h.read(cx).unwrap().shells[0].fixture_pid() == pid)
                    .count(),
                1
            );
            match n {
                10 => {
                    for h in &peers {
                        assert!(
                            h.read(cx).unwrap().shells[0]
                                .exchange
                                .as_ref()
                                .is_some_and(|e| e.valid())
                        );
                    }
                    cx.global_mut::<TimedMove>().closed = Some(Instant::now());
                    // A reload must not extend an already running undo interval.
                    self.surface_config("undo-timeout = 10s\n", cx);
                }
                11 => {
                    let elapsed = cx.global::<TimedMove>().closed.unwrap().elapsed();
                    if elapsed < Duration::from_millis(1450) {
                        return false;
                    }
                    for h in &peers {
                        if !h
                            .update(cx, |s, w, cx| {
                                s.shells[0].exchange.is_none()
                                    && !s.undo_move(false, w, cx)
                                    && !s.undo_move(true, w, cx)
                                    && alive(s.shells[0].fixture_pid())
                            })
                            .unwrap()
                        {
                            return false;
                        }
                    }
                    eprintln!("Expiry cross_window_ms={}", elapsed.as_millis());
                }
                12 => {
                    for h in peers {
                        h.update(cx, |s, w, cx| s.close_authorized(w, cx)).unwrap();
                    }
                }
                _ => unreachable!(),
            }
            return true;
        }
        if peers.len() != 1 {
            return false;
        }
        if n == 6 {
            self.surface_config("undo-timeout = 0s\n", cx);
            assert_eq!(ghostty_host::status::undo_timeout_ms(), 0);
        }
        if n == 8 {
            if alive(cx.global::<TimedMove>().pid) {
                return false;
            }
            self.surface_config("undo-timeout = 1s 400ms\n", cx);
        }
        peers[0]
            .update(cx, |s, w, cx| {
                request_fixture_frame(w, cx);
                let d = &s.shells[0];
                if s.modal.is_some() || !d.ready() || d.fixture_pid() < 2 {
                    return false;
                }
                match n {
                    2 | 6 | 8 => {
                        d.view.focus_handle(cx).focus(w, cx);
                        s.split(Operation::Add(Side::Right), w, cx);
                        assert!(s.shells[0].multiple());
                    }
                    3 | 7 => {
                        let pid = d.fixture_pid();
                        eprintln!("M0 pid={pid}");
                        cx.set_global(TimedMove {
                            pid,
                            closed: Some(Instant::now()),
                        });
                        s.split(Operation::Remove, w, cx);
                        let d = &s.shells[0];
                        assert!(!d.multiple());
                        if n == 3 {
                            let parked = d.moves.parked.values().next().unwrap();
                            assert_eq!(parked.fixture_pid(), pid);
                            assert!(!parked.fixture_present(true) && !parked.fixture_ring(true));
                            assert!(parked.take_present().is_none() && alive(pid));
                            assert!(s.undo_move(false, w, cx));
                            assert_eq!(s.shells[0].fixture_pid(), pid);
                        } else {
                            assert!(d.moves.parked.is_empty());
                            assert!(!s.undo_move(false, w, cx));
                        }
                    }
                    4 => {
                        let pid = cx.global::<TimedMove>().pid;
                        assert_eq!(d.fixture_pid(), pid);
                        assert!(d.fixture_present(true) && d.take_present().is_some());
                        assert!(s.undo_move(true, w, cx));
                        assert!(alive(pid));
                        cx.global_mut::<TimedMove>().closed = Some(Instant::now());
                    }
                    5 => {
                        let record = cx.global::<TimedMove>();
                        let elapsed = record.closed.unwrap().elapsed();
                        if !d.moves.parked.is_empty() || alive(record.pid) {
                            return false;
                        }
                        assert!(elapsed >= Duration::from_millis(1380));
                        eprintln!("Expiry local_ms={}", elapsed.as_millis());
                        assert!(!s.undo_move(false, w, cx));
                    }
                    9 => {
                        let pid = d.fixture_pid();
                        eprintln!("M0 pid={pid}");
                        cx.global_mut::<TimedMove>().pid = pid;
                        assert!(s.move_terminal(d.active, 0, point(px(360.), px(380.)), w, cx));
                    }
                    _ => unreachable!(),
                }
                true
            })
            .unwrap_or(false)
    }
}

struct SearchHistory {
    pid: u64,
    field: FocusHandle,
}
impl Global for SearchHistory {}

impl Workbench {
    pub(crate) fn split_find_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let d = &self.shells[0];
        let matches = |id: usize| {
            let p = &d.panes[&id];
            if self.search_origin == Some(p.view.focus_handle(cx)) {
                self.search_terminal == Some(true)
                    && self.search.fixture_attached()
                    && self.search.search_counts()[1] == 2
            } else {
                self.parked_counts(p, true, cx)
                    .is_some_and(|counts| counts[1] == 2)
            }
        };
        let hidden = || {
            d.moves
                .parked
                .get(&1)
                .filter(|p| !p.fixture_attached() && self.parked_counts(p, false, cx).is_some())
        };
        let both = || {
            let old = cx.global::<SearchHistory>();
            d.active == 1
                && d.fixture_pid() == old.pid
                && self.search.view.focus_handle(cx) == old.field
                && matches(0)
                && matches(1)
        };
        match n {
            1 => {
                self.surface_config("drag-handle = always\nundo-timeout = 4s\n", cx);
                self.shells[0].view.focus_handle(cx).focus(w, cx);
            }
            2 if d.ready() => return d.probe(c"左叶甲", c"", true),
            3 if d.probe(c"左叶甲", c"右叶乙", false) => {
                self.open_search_with(true, "左叶甲", w, cx)
            }
            4 if matches(0) => {
                d.view.focus_handle(cx).focus(w, cx);
                self.split(Operation::Add(Side::Right), w, cx);
            }
            5 if d.active == 1 && d.ready() => return d.probe(c"右叶乙", c"", true),
            6 if d.probe(c"右叶乙", c"左叶甲", false) => {
                self.open_search_with(true, "右叶乙", w, cx)
            }
            7 if matches(0) && matches(1) && d.handles.len() == 2 => {
                let pid = d.fixture_pid();
                assert!(pid > 1 && pid != d.panes[&0].fixture_pid());
                eprintln!("M0 pid={pid}");
                cx.set_global(SearchHistory {
                    pid,
                    field: self.search.view.focus_handle(cx),
                });
                d.view.focus_handle(cx).focus(w, cx);
                let frame = d.frame.get();
                let start = frame.origin + point(frame.size.width * 0.75, px(6.));
                let end = frame.origin + point(frame.size.width * 0.05, frame.size.height * 0.5);
                Self::drag_fixture(start, end, None, w, cx);
            }
            8 if d.tree.neighbor(1, Side::Right) == Some(0) && d.grab.is_none() => {
                eprintln!("Split find moved={}", both());
                return self.undo_move(false, w, cx);
            }
            9 if d.tree.neighbor(1, Side::Left) == Some(0) => {
                eprintln!("Split find undo={}", both());
                return self.undo_move(true, w, cx);
            }
            10 if d.tree.neighbor(1, Side::Right) == Some(0) => {
                eprintln!("Split find redo={}", both());
                self.split(Operation::Remove, w, cx);
            }
            11 if !d.multiple()
                && d.ready()
                && let Some(closed) = hidden() =>
            {
                eprintln!(
                    "Split find activation={}",
                    self.split_finds
                        .iter()
                        .any(|f| f.origin == closed.view.focus_handle(cx)
                            && f.field.fixture_terminal_find(7)
                            && f.field.fixture_needle(c"右叶乙"))
                );
                eprintln!(
                    "Split find parked={} survivor={}",
                    self.parked_counts(closed, false, cx) == Some([-1, 2])
                        && closed.fixture_pid() == cx.global::<SearchHistory>().pid,
                    matches(0)
                );
                return self.undo_move(false, w, cx);
            }
            12 if d.multiple() && d.ready() => {
                eprintln!("Split find restored={}", both());
                self.act(Op::Match(false), w, cx);
            }
            13 if d.active == 1 => {
                eprintln!(
                    "Split find next={}",
                    both() && self.search.search_counts() == [0, 2]
                );
                self.surface_config("drag-handle = always\nundo-timeout = 1s 400ms\n", cx);
                assert_eq!(ghostty_host::status::undo_timeout_ms(), 1400);
                return self.undo_move(true, w, cx);
            }
            14 if !d.multiple()
                && d.ready()
                && let Some(closed) = hidden() =>
            {
                let old = cx.global::<SearchHistory>();
                eprintln!(
                    "Split find reclosed={}",
                    alive(old.pid) && self.parked_counts(closed, false, cx) == Some([0, 2])
                );
            }
            15 if d.moves.parked.is_empty()
                && self.split_finds.is_empty()
                && !alive(cx.global::<SearchHistory>().pid) =>
            {
                eprintln!(
                    "Split find expired={} survivor={}",
                    !d.multiple(),
                    matches(0)
                );
                w.remove_window();
            }
            _ => return false,
        }
        true
    }
}
