use super::*;

unsafe extern "C" {
    fn wb_scroll_drive(us: u64, work: u64, top: f32);
    fn wb_drag_ready() -> bool;
}

static RENDERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Workbench {
    pub(crate) fn count_render() {
        RENDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    // Mount every tab before measuring idle memory. A never-attached shell
    // need not have a drawable, so counting processes alone can miss leaks.
    async fn cycle_tabs(owner: &WeakEntity<Self>, cx: &mut AsyncWindowContext, count: usize) {
        for tab in 0..count {
            let start = std::time::Instant::now();
            crate::sheet::update_origin(owner, cx, |s, w, cx| s.switch_terminal(tab, w, cx));
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
                let mut bytes = 0;
                crate::sheet::update_origin(owner, cx, |s, _, _| {
                    assert_eq!(s.active, tab);
                    bytes = s.shells[tab].frame_bytes(true);
                });
                if bytes > 0 {
                    eprintln!(
                        "WBMounted tab={tab} bytes={bytes} ms={:.2}",
                        start.elapsed().as_secs_f64() * 1000.
                    );
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(2),
                    "missing tab frame {tab}"
                );
            }
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
        }
    }

    async fn sample_idle(owner: &WeakEntity<Self>, cx: &mut AsyncWindowContext, count: usize) {
        assert!(matches!(count, 1 | 4 | 8));
        crate::sheet::update_origin(owner, cx, |s, w, cx| {
            for _ in 1..count {
                s.add_terminal(false, Launch::New, w, cx);
            }
        });
        let cycle = std::env::var_os("WB_CYCLE_TABS").is_some();
        if cycle {
            Self::cycle_tabs(owner, cx, count).await;
        }
        // Let the last shell finish mounting before starting the idle clock.
        cx.background_executor().timer(Duration::from_secs(3)).await;
        for index in 0..=60 {
            if index != 0 {
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
            crate::sheet::update_origin(owner, cx, |s, _, _| {
                let pids = s
                    .shells
                    .iter()
                    .map(|d| d.fixture_pid())
                    .collect::<std::collections::BTreeSet<_>>();
                assert_eq!(pids.len(), count);
                assert!(!pids.contains(&0));
                if index == 0 || index == 60 {
                    eprintln!("WBJobs {index} {pids:?}");
                    for d in &s.shells {
                        assert!(d.probe(c"WBReady321", c"WBFailure", false));
                    }
                }
                if cycle && matches!(index, 0 | 5 | 15 | 60) {
                    let hidden: u64 = s
                        .shells
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != s.active)
                        .map(|(_, pane)| pane.frame_bytes(false))
                        .sum();
                    let active = s.shells[s.active].frame_bytes(true);
                    assert!(active > 0);
                    eprintln!("WBFrames n={index} active={active} hidden={hidden}");
                }
                s.shells[s.active]
                    .idle_sample(index, RENDERS.load(std::sync::atomic::Ordering::Relaxed));
            });
        }
        if cycle {
            Self::cycle_tabs(owner, cx, count).await;
        }
    }
    fn scroll_sample(
        &mut self,
        frame: usize,
        dragging: bool,
        origin: std::time::Instant,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shells[self.active].echo_metrics() != 0 {
            return;
        }
        let start = origin.elapsed().as_micros();
        // Read the last completed layout, before requesting the next row.
        let top = if dragging {
            let offset = self.header_height(cx) + GAP;
            let extent = f32::from(w.viewport_size().height) - offset - GAP;
            let previous = (self.layout.top * extent - GAP / 2.).floor();
            // Exercise the same coordinate conversion and layout as a drag.
            // Wait for capture geometry before moving the divider by ±40 pt.
            if unsafe { wb_drag_ready() } {
                let delta = ((frame + 20) % 80).abs_diff(40) as f32 * 2. - 40.;
                let y = offset + extent * Layout::default().top + delta;
                self.drag = Some((Drag::Height, chrome::DragStart::default()));
                self.resize_at(point(px(BODY_X + 100.), px(y)), w, cx);
            }
            previous
        } else {
            let top = -self.files.scroll.0.borrow().base_handle.offset().y;
            let index = 20 + (frame % 300).abs_diff(150);
            self.files
                .scroll
                .scroll_to_item_strict(index, ScrollStrategy::Top);
            let action =
                std::ffi::CString::new(format!("scroll_to_row:{}", 500 + frame % 6000)).unwrap();
            assert!(self.shells[self.active].fixture_binding(&action));
            top.into()
        };
        let work = origin.elapsed().as_micros() - start;
        // SAFETY: AppKit views are sampled on this window's main thread.
        unsafe { wb_scroll_drive(start as u64, work as u64, top) };
        // A suspended display link may never deliver another frame. Holding a
        // strong entity in that callback also keeps its PTY alive at shutdown.
        let owner = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            let _ = owner.update(cx, |s, cx| {
                s.scroll_sample(frame + 1, dragging, origin, w, cx)
            });
        });
        cx.notify();
    }
    pub(crate) fn measure_startup(w: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(w, async move |this, cx| {
            let mut ready = false;
            let mut tree = false;
            let mut expanded = false;
            let stamp = |label: &str| {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap();
                eprintln!("WBStartup {label} {}", now.as_nanos());
            };
            for _ in 0..1500 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(5))
                    .await;
                crate::sheet::update_origin(&this, cx, |s, w, cx| {
                    if !ready && s.shells[s.active].probe(c"WBReady321", c"WBFailure", false) {
                        stamp("prompt");
                        ready = true;
                    }
                    if !tree && s.browser.visible.len() == 100 && !s.browser.loading {
                        tree = true;
                        let owner = cx.weak_entity();
                        w.on_next_frame(move |w, cx| {
                            let _ = owner.update(cx, |s, cx| {
                                let row = s.browser.rows[s.browser.visible[0]].clone();
                                assert_eq!(row.path, Path::new("dir000"));
                                stamp("tree");
                                s.select_row(&row, w, cx);
                            });
                        });
                        cx.notify();
                    }
                    if tree && !expanded && s.browser.visible.len() == 200 && !s.browser.loading {
                        stamp("expanded");
                        expanded = true;
                    }
                });
                if expanded && ready {
                    break;
                }
            }
            if !expanded || !ready {
                // A loaded model can wait indefinitely for its first displayed
                // frame on an occluded window. Diagnose the timeout without
                // forcing a draw or treating that wait as a latency sample.
                crate::sheet::update_origin(&this, cx, |s, w, _| {
                    eprintln!(
                        "WBStartup incomplete rows={} loading={} frame_requested={tree} expanded={expanded} prompt={ready} visible={} active={} renders={}",
                        s.browser.visible.len(),
                        s.browser.loading,
                        w.is_visible(),
                        w.is_window_active(),
                        RENDERS.load(std::sync::atomic::Ordering::Relaxed),
                    );
                });
            }
            if expanded
                && ready
                && let Ok(count) = std::env::var("WB_IDLE_SHELLS")
            {
                Self::sample_idle(&this, cx, count.parse().unwrap()).await;
            }
            if expanded && ready && std::env::var_os("WB_SEARCH_METRICS").is_some() {
                crate::sheet::update_origin(&this, cx, |s, w, cx| {
                    s.open_finder(String::new(), w, cx);
                    s.change_query(finder::Choice::Text, w, cx);
                });
                let mut result = 0;
                for _ in 0..2000 {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    crate::sheet::update_origin(&this, cx, |s, _, _| {
                        result = ghostty_host::search_metrics::poll(&s.finder.input);
                    });
                    if result != 0 {
                        break;
                    }
                }
                eprintln!("WBSearch result={result}");
                crate::sheet::update_origin(&this, cx, |s, w, cx| s.act(Op::Escape, w, cx));
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
            }
            let scrolling = std::env::var_os("WB_SCROLL_METRICS").is_some();
            if expanded && ready && (scrolling || std::env::var_os("WB_ECHO_METRICS").is_some()) {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(600))
                    .await;
                let mut result = 0;
                if scrolling {
                    let drag = std::env::var("WB_SCROLL_METRICS").as_deref() == Ok("drag");
                    crate::sheet::update_origin(&this, cx, |s, w, cx| {
                        s.scroll_sample(0, drag, std::time::Instant::now(), w, cx);
                    });
                }
                for _ in 0..if scrolling { 4000 } else { 1000 } {
                    crate::sheet::update_origin(&this, cx, |s, _, _| {
                        result = s.shells[s.active].echo_metrics();
                    });
                    if result != 0 {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(10))
                        .await;
                }
                eprintln!("WBEcho result={result}");
            }
            if scrolling {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
            }
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
    }
}
