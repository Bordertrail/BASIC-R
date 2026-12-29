use super::*;
use ghostty_host::{fullscreen, titles};
use page_close::Scope;

#[derive(Default)]
struct Probe {
    delay: u32,
    phase: u32,
    eof_step: u32,
    grid: [u32; 4],
    frame: Option<Bounds<Pixels>>,
    new_window: u64,
    new_tab: u64,
    retained: Vec<u64>,
}
impl Global for Probe {}
fn alive(pid: u64) -> bool {
    pid > 1
        && std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .output()
            .is_ok_and(|o| o.status.success())
}
impl Workbench {
    pub(crate) fn window_undo_check(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::EditTest || std::env::var_os("WB_WINDOW_UNDO_TEST").is_none() {
            return;
        }
        let peers = projects::all_windows(cx)
            .into_iter()
            .filter(|h| h.window_id() != w.window_handle().window_id())
            .collect::<Vec<_>>();
        if std::env::var("WB_WINDOW_UNDO_TEST").as_deref() == Ok("find") {
            self.undo_find_probe(n, &peers, w, cx);
            return;
        }
        let mut tabs = Vec::new();
        for h in peers {
            if let Ok((index, pid)) = h.update(cx, |s, w, _| {
                (titles::tab_index(w), s.shells[0].fixture_pid())
            }) {
                tabs.push((index, pid, h));
            }
        }
        tabs.sort_by_key(|t| t.0);
        let delay = cx.try_global::<Probe>().map_or(0, |p| p.delay);
        let n = n.saturating_sub(delay);
        let valid = match n {
            1 => {
                cx.set_global(Probe::default());
                cx.activate(true);
                self.new_window(false, w, cx);
                true
            }
            6 | 45 | 93 | 119 => {
                let valid = tabs.is_empty()
                    && if n == 6 {
                        !alive(cx.global::<Probe>().new_window)
                    } else {
                        cx.global::<Probe>().retained.iter().copied().all(alive)
                    };
                valid && undo::dispatch(n == 6, cx)
            }
            138 => {
                let released = tabs.is_empty() && !alive(cx.global::<Probe>().retained[0]);
                eprintln!("Window undo zero_timeout_released={released}");
                released
            }
            198 => {
                let expired = tabs.is_empty()
                    && !undo::dispatch(false, cx)
                    && !undo::dispatch(true, cx)
                    && cx
                        .global::<Probe>()
                        .retained
                        .iter()
                        .copied()
                        .all(|pid| !alive(pid));
                if expired && self.shells.iter().all(|d| alive(d.fixture_pid())) {
                    eprintln!(
                        "Window undo new=true cancel=true fresh=true tabs=true split=true focus=true group=true right=true others=true expiry=true project=true"
                    );
                    w.remove_window();
                    return;
                }
                false
            }
            _ => {
                let (count, index) = match n {
                    2..=5 | 7 | 10 | 20 | 32 | 61 | 78 | 106 | 113 | 125 | 129 | 132 => (1, 0),
                    8 | 9 | 11 | 12 | 15 | 26 | 27 | 34 | 37 | 38 | 40 | 42 | 51 | 52 => (2, 2),
                    57 | 100 => (3, 1),
                    69 | 72 | 84 | 85 | 87 => (3, 2),
                    _ => return,
                };
                tabs.len() == count
                    && tabs.iter().any(|&(tab, pid, h)| {
                        if tab != index || pid == 0 {
                            return false;
                        }
                        h.update(cx, |s, w, cx| s.probe_undo_tab(n, &tabs, w, cx))
                            .unwrap_or(false)
                    })
            }
        };
        if !valid {
            eprintln!(
                "Window undo failed step={n} tabs={:?}",
                tabs.iter().map(|t| (t.0, t.1)).collect::<Vec<_>>()
            );
            cx.quit();
        }
    }
    fn undo_find_probe(
        &mut self,
        n: u32,
        peers: &[WindowHandle<Workbench>],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !cx.has_global::<Probe>() {
            // A per-surface command would force wait-after-command on EOF.
            self.surface_config("command = /bin/cat\nundo-timeout = 3s\n", cx);
            self.new_window(false, w, cx);
            cx.set_global(Probe {
                phase: 1,
                ..Default::default()
            });
            return;
        }
        let phase = cx.global::<Probe>().phase;
        if n >= 200 {
            eprintln!(
                "Undo find timeout phase={phase} peers={} eof={}",
                peers.len(),
                cx.global::<Probe>().eof_step
            );
            return cx.quit();
        }
        // Exit a foreground child with its search field focused. The
        // restored target must own both the keyboard and its original query.
        let eof = cx.global::<Probe>().eof_step;
        if phase == 8 && eof < 5 && peers.len() == 1 {
            let done = peers[0]
                .update(cx, |s, other, cx| {
                    request_fixture_frame(other, cx);
                    let d = &s.shells[0];
                    if eof == 4 && n.is_multiple_of(10) {
                        eprintln!(
                            "Ordinary EOF remaining={} exited={} close_requested={}",
                            d.leaves().count(),
                            d.exited(),
                            d.close_requested()
                        );
                    }
                    match eof {
                        0 if d.ready() => {
                            s.split(
                                splits::Operation::Add(workbench_core::split::Side::Down),
                                other,
                                cx,
                            );
                            true
                        }
                        1 if d.leaves().count() == 3 && d.ready() && d.fixture_pid() > 1 => {
                            eprintln!("M0 pid={}", d.fixture_pid());
                            d.probe(c"退出丙", c"", true)
                        }
                        2 if d.probe(c"退出丙", c"", false) => {
                            s.open_search_with(true, "退出丙", other, cx);
                            true
                        }
                        3 if s.probe_owns_find(d, c"退出丙", cx)
                            && s.search.view.focus_handle(cx).is_focused(other) =>
                        {
                            d.fixture_binding(c"text:\\x04")
                        }
                        4 if d.leaves().count() == 2 && d.fixture_attached() => {
                            let focus = d.view.focus_handle(cx).is_focused(other)
                                && d.fixture_local_responder();
                            let query = s.search_origin == Some(d.view.focus_handle(cx))
                                && s.probe_owns_find(d, c"窗口乙", cx);
                            eprintln!("Ordinary EOF focus={focus} query={query}");
                            focus && query && s.search.fixture_attached()
                        }
                        _ => false,
                    }
                })
                .unwrap();
            if done {
                eprintln!("Ordinary EOF step={eof} done");
                cx.global_mut::<Probe>().eof_step += 1;
            }
            return;
        }
        let done = match phase {
            9 | 12 | 22 if peers.is_empty() => {
                assert!(cx.global::<Probe>().retained.iter().copied().all(alive));
                undo::dispatch(false, cx)
            }
            11 if peers.len() == 1 => undo::dispatch(true, cx),
            16..=19 | 21 | 23 if peers.len() == 2 => {
                let Some(h) = peers
                    .iter()
                    .find(|h| h.read(cx).is_ok_and(|s| !s.shells[0].multiple()))
                else {
                    return;
                };
                h.update(cx, |s, other, cx| {
                    request_fixture_frame(other, cx);
                    let d = &s.shells[0];
                    if !titles::selected_terminal(other)
                        || Self::group_ids(false, other, cx).len() != 2
                    {
                        return false;
                    }
                    match phase {
                        16 if d.ready() && d.fixture_pid() > 1 => d.probe(c"新页丙", c"", true),
                        17 if d.probe(c"新页丙", c"", false) => {
                            s.open_search_with(true, "新页丙", other, cx);
                            true
                        }
                        18 if s.probe_owns_find(d, c"新页丙", cx) => {
                            cx.global_mut::<Probe>().retained.push(d.fixture_pid());
                            d.view.focus_handle(cx).focus(other, cx);
                            true
                        }
                        19 if d.ready() => {
                            s.request_native_tabs(Scope::Single, other, cx);
                            assert!(matches!(s.modal, Some(Modal::NativeTabs(..))));
                            s.act(Op::Confirm, other, cx);
                            true
                        }
                        21 | 23 if d.ready() => {
                            let pids = &cx.global::<Probe>().retained;
                            let group = peers
                                .iter()
                                .filter(|p| p.window_id() != h.window_id())
                                .any(|p| {
                                    p.read(cx).is_ok_and(|base| {
                                        let d = &base.shells[0];
                                        d.leaves()
                                            .map(Pane::fixture_pid)
                                            .eq(pids[..2].iter().copied())
                                            && base.probe_owns_find(d, c"窗口乙", cx)
                                            && base.probe_owns_find(
                                                d.leaves().next().unwrap(),
                                                c"窗口甲",
                                                cx,
                                            )
                                    })
                                });
                            let selected = d.fixture_pid() == pids[2]
                                && s.probe_owns_find(d, c"新页丙", cx)
                                && s.search_origin == Some(d.view.focus_handle(cx));
                            eprintln!("Undo find tabs={phase} selected={selected} group={group}");
                            if phase == 21 {
                                s.request_close(false, other, cx);
                                assert!(matches!(s.modal, Some(Modal::CloseGroup { .. })));
                                s.act(Op::Confirm, other, cx);
                            }
                            true
                        }
                        _ => false,
                    }
                })
                .unwrap()
            }
            20 if peers.len() == 1 && cx.global::<Probe>().retained.iter().copied().all(alive) => {
                undo::dispatch(false, cx)
            }
            24 if peers.len() == 2 => undo::dispatch(true, cx),
            25 if peers.is_empty()
                && cx
                    .global::<Probe>()
                    .retained
                    .iter()
                    .copied()
                    .all(|pid| !alive(pid)) =>
            {
                eprintln!(
                    "Undo find expired={} project={}",
                    !undo::dispatch(false, cx) && !undo::dispatch(true, cx),
                    self.shells.iter().all(|d| alive(d.fixture_pid()))
                );
                self.close_authorized(w, cx);
                return;
            }
            _ if peers.len() == 1 && phase <= 15 && !matches!(phase, 9 | 12) => peers[0]
                .update(cx, |s, other, cx| {
                    request_fixture_frame(other, cx);
                    let d = &s.shells[0];
                    match phase {
                        1 if d.ready() && d.fixture_pid() > 1 => d.probe(c"窗口甲", c"", true),
                        2 if d.probe(c"窗口甲", c"", false) => {
                            s.open_search_with(true, "窗口甲", other, cx);
                            true
                        }
                        3 if s.probe_owns_find(d, c"窗口甲", cx) => {
                            d.view.focus_handle(cx).focus(other, cx);
                            true
                        }
                        4 if d.ready() => {
                            s.split(
                                splits::Operation::Add(workbench_core::split::Side::Right),
                                other,
                                cx,
                            );
                            true
                        }
                        5 if d.multiple() && !d.primary() && d.ready() && d.fixture_pid() > 1 => {
                            d.probe(c"窗口乙", c"", true)
                        }
                        6 if d.probe(c"窗口乙", c"", false) => {
                            s.open_search_with(true, "窗口乙", other, cx);
                            true
                        }
                        7 if s.probe_owns_find(d, c"窗口乙", cx) => {
                            let left = d.leaves().next().unwrap();
                            assert!(s.probe_owns_find(left, c"窗口甲", cx));
                            cx.global_mut::<Probe>().retained =
                                d.leaves().map(Pane::fixture_pid).collect();
                            d.view.focus_handle(cx).focus(other, cx);
                            true
                        }
                        8 if d.ready() => {
                            cx.global_mut::<Probe>().grid = d.metrics();
                            cx.global_mut::<Probe>().frame =
                                Some(other.window_bounds().get_bounds());
                            s.request_close(false, other, cx);
                            assert!(matches!(s.modal, Some(Modal::CloseGroup { .. })));
                            s.act(Op::Confirm, other, cx);
                            true
                        }
                        10 | 13 if d.ready() && d.multiple() => {
                            let original = cx.global::<Probe>();
                            let stable = original.frame == Some(other.window_bounds().get_bounds())
                                && original.grid == d.metrics()
                                && s.search.fixture_attached();
                            eprintln!("Undo find frame={phase} stable={stable}");
                            let same = d.leaves().map(Pane::fixture_pid).eq(cx
                                .global::<Probe>()
                                .retained
                                .iter()
                                .copied());
                            eprintln!(
                                "Undo find phase={phase} pids={same} active={} hidden={}",
                                !d.primary()
                                    && s.probe_owns_find(d, c"窗口乙", cx)
                                    && s.search_origin == Some(d.view.focus_handle(cx)),
                                s.probe_owns_find(d.leaves().next().unwrap(), c"窗口甲", cx)
                            );
                            if phase == 13 {
                                eprintln!(
                                    "Undo find navigating counts={:?} grid={:?} attached={}",
                                    s.search.search_counts(),
                                    d.metrics(),
                                    s.search.fixture_attached()
                                );
                                s.act(Op::Match(false), other, cx);
                            }
                            true
                        }
                        15 => {
                            s.new_window(true, other, cx);
                            true
                        }
                        14 => {
                            let counts = s.search.search_counts();
                            let tries = cx.global::<Probe>().delay;
                            eprintln!(
                                "Undo find poll={tries} counts={counts:?} grid={:?} attached={}",
                                d.metrics(),
                                s.search.fixture_attached()
                            );
                            if counts != [0, 2] && tries < 10 {
                                cx.global_mut::<Probe>().delay += 1;
                                return false;
                            }
                            eprintln!(
                                "Undo find next={}",
                                counts == [0, 2]
                                    && d.metrics() == cx.global::<Probe>().grid
                                    && s.probe_owns_find(d, c"窗口乙", cx)
                            );
                            true
                        }
                        _ => false,
                    }
                })
                .unwrap(),
            _ => false,
        };
        if done {
            cx.global_mut::<Probe>().phase += 1;
        }
    }
    fn probe_undo_tab(
        &mut self,
        n: u32,
        tabs: &[(isize, u64, WindowHandle<Workbench>)],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = tabs.len();
        let index = titles::tab_index(w);
        let pid = self.shells[0].fixture_pid();
        if matches!(n, 2 | 4 | 8 | 10 | 27)
            && !titles::test_terminal_menu(&self.shells[0], 1)
            && cx.global::<Probe>().delay < 6
        {
            cx.global_mut::<Probe>().delay += 1;
            cx.activate(true);
            w.activate_window();
            self.shells[0].view.focus_handle(cx).focus(w, cx);
            w.refresh();
            return true;
        }
        eprintln!(
            "Window undo step={n} tab={index} pid={pid} selected={} busy={}",
            titles::selected_terminal(w),
            self.shells[0].busy()
        );
        match n {
            2 | 4 | 8 => {
                if n == 2 {
                    cx.global_mut::<Probe>().new_window = pid;
                }
                if n == 4 && pid != cx.global::<Probe>().new_window {
                    return false;
                }
                if n == 8 {
                    cx.global_mut::<Probe>().new_tab = pid;
                }
                titles::test_history(
                    &self.shells[0],
                    if n == 8 { c"New Tab" } else { c"New Window" },
                    false,
                    n == 4,
                )
            }
            3 | 5 | 9 => {
                let confirm = if n == 9 {
                    matches!(self.modal, Some(Modal::NativeTabs(Scope::Single, _, _)))
                } else {
                    matches!(self.modal, Some(Modal::CloseGroup { all: false, .. }))
                };
                if confirm {
                    self.act(if n == 3 { Op::Escape } else { Op::Confirm }, w, cx);
                }
                confirm
            }
            7 => {
                if cx.global::<Probe>().new_window == pid {
                    return false;
                }
                cx.global_mut::<Probe>().retained.push(pid);
                self.new_window(true, w, cx);
                true
            }
            10 => {
                if alive(cx.global::<Probe>().new_tab) {
                    return false;
                }
                titles::test_history(&self.shells[0], c"New Tab", true, true)
            }
            11 => {
                if cx.global::<Probe>().new_tab == pid {
                    return false;
                }
                cx.global_mut::<Probe>().retained.push(pid);
                titles::restored_color(w, 3);
                self.shells[0].set_tab_title("恢复😀");
                self.split(
                    splits::Operation::Add(workbench_core::split::Side::Right),
                    w,
                    cx,
                );
                true
            }
            12 => {
                cx.global_mut::<Probe>().retained.push(pid);
                let d = &self.shells[0];
                d.multiple() && !d.primary() && d.probe(c"UNDO-LIVE", c"SECOND", true)
            }
            15 => {
                if !self.shells[0].probe(c"UNDO-LIVE", c"SECOND", false) {
                    return false;
                }
                self.request_native_tabs(Scope::Single, w, cx);
                self.act(Op::Confirm, w, cx);
                true
            }
            20 | 32 | 61 | 78 => {
                if !cx.global::<Probe>().retained.iter().copied().all(alive) {
                    return false;
                }
                w.dispatch_action(Box::new(menu::UndoEdit), cx);
                true
            }
            26 | 38 | 51 | 69 | 84 => {
                let d = &self.shells[0];
                let retained = &cx.global::<Probe>().retained;
                let order = tabs.iter().map(|t| t.1).eq(retained
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != 1)
                    .map(|(_, p)| *p));
                let selected = if n == 69 {
                    !titles::selected_terminal(w)
                } else {
                    titles::selected_terminal(w)
                };
                let focus = if n == 69 {
                    true
                } else {
                    d.focused_pane(w, cx).is_some()
                };
                let live = d
                    .leaves()
                    .map(Pane::fixture_pid)
                    .eq(retained[1..3].iter().copied());
                let title = d.titles.custom_tab() == Some("恢复😀");
                let color = titles::restored_color(w, 0) == 3;
                if n == 51 {
                    let expected = cx.global::<Probe>().frame;
                    let actual = w.window_bounds().get_bounds();
                    eprintln!("Window undo group_frame={actual:?} expected={expected:?}");
                    if expected != Some(actual) {
                        return false;
                    }
                }
                eprintln!(
                    "Window undo retained order={order} selected={selected} focus={focus} live={live} title={title} color={color}"
                );
                order
                    && selected
                    && focus
                    && live
                    && title
                    && color
                    && !d.primary()
                    && d.probe(c"UNDO-LIVE", c"SECOND", false)
            }
            27 => titles::test_history(&self.shells[0], c"Close Tab", true, false),
            34 => titles::test_close_callbacks(w, false),
            37 => {
                let first = tabs[0].2.window_id();
                let single =
                    matches!(self.modal,Some(Modal::NativeTabs(Scope::Single,_,id)) if id==first);
                if single {
                    self.act(Op::Escape, w, cx);
                }
                eprintln!("Window undo delegate_single={single}");
                single
            }
            40 => {
                cx.global_mut::<Probe>().frame = Some(w.window_bounds().get_bounds());
                titles::test_close_callbacks(w, true)
            }
            42 | 87 => {
                if n == 87 {
                    self.request_close(false, w, cx);
                }
                let valid = matches!(&self.modal,Some(Modal::CloseGroup { all:false, ids,.. }) if ids.len()==count);
                if n == 42 {
                    let only_selected = tabs[0].2.read(cx).is_ok_and(|s| s.modal.is_none());
                    eprintln!(
                        "Window undo delegate_group={valid} single_presenter={only_selected}"
                    );
                    if !only_selected {
                        return false;
                    }
                }
                if valid {
                    self.act(Op::Confirm, w, cx);
                }
                valid
            }
            52 => {
                self.new_window(true, w, cx);
                true
            }
            57 | 72 | 100 => {
                if n == 57 {
                    cx.global_mut::<Probe>().retained.push(tabs[2].1);
                }
                self.request_native_tabs(if n == 57 { Scope::Right } else { Scope::Others }, w, cx);
                let valid = matches!(self.modal, Some(Modal::NativeTabs(_, _, _)));
                if valid {
                    self.act(Op::Confirm, w, cx);
                }
                valid
            }
            85 => {
                // A fresh edit must invalidate Redo Close Other Tabs without
                // destroying the split's own undo history.
                self.split(splits::Operation::Remove, w, cx);
                let clear = !undo::dispatch(true, cx);
                let same = self.undo_terminal(false, w, cx) && self.shells[0].fixture_pid() == pid;
                eprintln!("Window undo split_branch_cleared={clear} restored={same}");
                clear && same
            }
            106 => {
                if pid != cx.global::<Probe>().retained[0] {
                    return false;
                }
                fullscreen::toggle(w, "toggle_fullscreen:visible-menu");
                true
            }
            113 => {
                if !fullscreen::test(w, &self.shells[0], Some(fullscreen::Mode::VisibleMenu)) {
                    return false;
                }
                self.request_close(false, w, cx);
                let confirmed = matches!(self.modal, Some(Modal::CloseGroup { all: false, .. }));
                if confirmed {
                    self.act(Op::Confirm, w, cx);
                }
                confirmed
            }
            125 => {
                pid == cx.global::<Probe>().retained[0]
                    && fullscreen::test(w, &self.shells[0], None)
                    && titles::test_perform_close(w)
            }
            129 => {
                if !matches!(self.modal, Some(Modal::CloseGroup { all: false, .. })) {
                    return false;
                }
                self.act(Op::Escape, w, cx);
                true
            }
            132 => {
                if self.modal.is_some() || pid != cx.global::<Probe>().retained[0] {
                    return false;
                }
                let Ok(file) = tempfile::NamedTempFile::new() else {
                    return false;
                };
                if std::fs::write(file.path(), "undo-timeout = 0s\n").is_err()
                    || fonts::reload_config(&self.engine, file.path(), cx) != "已重新载入终端配置"
                    || ghostty_host::status::undo_timeout_ms() != 0
                {
                    return false;
                }
                self.act(Op::Close, w, cx);
                if !matches!(self.modal, Some(Modal::CloseGroup { all: false, .. })) {
                    return false;
                }
                self.act(Op::Confirm, w, cx);
                eprintln!(
                    "Window undo fullscreen=true red_button_cancel=true close_confirmed=true"
                );
                true
            }
            _ => false,
        }
    }
}
