use super::*;
use ghostty_host::titles;
use workbench_services::workspace::ordinary::Group;

pub(crate) fn capture(cx: &mut App) -> Vec<Group> {
    let mut tabs = std::collections::BTreeMap::new();
    for h in projects::all_windows(cx) {
        if let Ok(Some(snapshot)) = h.update(cx, |s, w, cx| {
            if s.mode != Mode::Ordinary || titles::quick_host(w) {
                return None;
            }
            let b = w.window_bounds().get_bounds();
            let mut frame = [
                b.origin.x.into(),
                b.origin.y.into(),
                b.size.width.into(),
                b.size.height.into(),
            ];
            let full = ghostty_host::fullscreen::saved(w, &mut frame);
            Some((
                Workbench::group_ids(false, w, cx),
                s.shells[0].capture_tab(&s.session.root, w),
                titles::selected_terminal(w),
                frame,
                full,
            ))
        }) {
            tabs.insert(h.window_id(), snapshot);
        }
    }
    let mut groups = Vec::new();
    while let Some((_, (ids, ..))) = tabs.first_key_value() {
        let ids = ids.clone();
        let mut group = Group {
            tabs: Vec::new(),
            selected: 0,
            frame: [0.; 4],
            fullscreen: false,
            fullscreen_mode: None,
        };
        for id in ids {
            if let Some((_, tab, selected, frame, full)) = tabs.remove(&id) {
                if group.tabs.is_empty() || selected {
                    group.selected = group.tabs.len();
                    group.frame = frame;
                    group.fullscreen = full.is_some();
                    group.fullscreen_mode =
                        full.filter(|m| *m != ghostty_host::fullscreen::Mode::Native);
                }
                group.tabs.push(tab);
            }
        }
        groups.push(group);
    }
    groups
}

struct Pending {
    groups: Option<Vec<Group>>,
    enabled: bool,
    kept_once: bool,
    keep_on_exit: bool,
}
impl Global for Pending {}
pub(crate) fn reopen_windows(cx: &App) -> bool {
    cx.try_global::<Pending>()
        .is_some_and(|p| p.kept_once || p.enabled)
}
// Only apply an alternate Quit after every required confirmation. Cancel
// and a fresh Quit must never inherit the previous request's option.
pub(crate) fn apply_quit_policy(op: Op, cx: &mut App) {
    if !cx.has_global::<Pending>() {
        return;
    }
    let pending = cx.global_mut::<Pending>();
    if matches!(op, Op::AlternateQuit) {
        pending.enabled = !pending.enabled && titles::window_restore_allowed();
        pending.keep_on_exit = pending.enabled;
    }
    let enabled = pending.enabled;
    quick_terminal::refresh_policy(enabled, cx);
}
pub(crate) fn quit(cx: &mut App) {
    quit_with_groups(None, cx);
}
pub(crate) fn quit_with_groups(before: Option<Vec<Group>>, cx: &mut App) {
    // Collect after GPUI returns the active window, before AppKit detaches tabs.
    cx.defer(move |cx| {
        quick_terminal::save_before_quit(cx);
        if cx.try_global::<Pending>().is_some_and(|p| p.enabled) {
            let groups = before.unwrap_or_else(|| capture(cx));
            cx.global_mut::<Pending>().groups = Some(groups);
        }
        projects::quit::authorize();
        titles::prepare_termination();
        cx.quit();
    });
}
pub(crate) fn refresh_policy(cx: &mut App) {
    if !cx.has_global::<Pending>() {
        return;
    }
    // A windowless launch may drop the engine before GPUI runs quit observers.
    // Read its config only on startup and after a successful reload.
    let enabled = titles::save_terminal_windows();
    let restore = enabled || (cx.global::<Pending>().kept_once && titles::window_restore_allowed());
    quick_terminal::refresh_policy(restore, cx);
    cx.global_mut::<Pending>().enabled = enabled;
    if !restore
        && let Some(store) = &cx.global::<fonts::SettingsStore>().0
        && let Err(error) = store.save_windows(&[])
    {
        log::warn!("无法清除旧终端窗口记录 {error}");
    }
}

pub(crate) fn install(storage: Store, cx: &mut App) {
    let kept_once = storage.take_kept_windows().unwrap_or_else(|e| {
        log::warn!("无法读取本次窗口恢复选项 {e}");
        false
    }) && titles::window_restore_allowed();
    cx.set_global(Pending {
        groups: None,
        enabled: false,
        kept_once,
        keep_on_exit: false,
    });
    refresh_policy(cx);
    cx.on_app_quit(move |cx| {
        quick_terminal::save_before_quit(cx);
        let groups = if cx.global::<Pending>().enabled {
            cx.global_mut::<Pending>()
                .groups
                .take()
                .unwrap_or_else(|| capture(cx))
        } else {
            Vec::new()
        };
        if let Err(error) = storage.save_windows(&groups) {
            log::warn!("终端窗口记录失败 {error}");
        } else if cx.global::<Pending>().keep_on_exit
            && let Err(error) = storage.keep_windows_once()
        {
            log::warn!("无法保存本次窗口恢复选项 {error}");
        }
        async {}
    })
    .detach();
}

fn visible_frame([x, y, width, height]: [f32; 4], cx: &App) -> Bounds<Pixels> {
    let sz = size(px(width), px(height));
    let b = Bounds::new(point(px(x), px(y)), sz);
    // CGGetActiveDisplayList can be empty while the screen sleeps even
    // though NSScreen still describes the primary window server display.
    let mut screens = cx.displays();
    if screens.is_empty()
        && let Some(primary) = cx.primary_display()
    {
        #[cfg(debug_assertions)]
        eprintln!(
            "Restore using primary display {:?}",
            primary.visible_bounds()
        );
        screens.push(primary);
    }
    let anchor = point(px(x + 48.), px(y + 16.));
    if screens.iter().any(|d| d.visible_bounds().contains(&anchor)) {
        b
    } else {
        Bounds::centered(None, sz, cx)
    }
}

pub(crate) fn reopen(engine: Engine, groups: Vec<Group>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut opened = false;
        for group in groups {
            let mut parent = None;
            let mut chosen = None;
            for (i, tab) in group.tabs.into_iter().enumerate() {
                let root = tab.tree.first().to_owned();
                let Ok(session) = Session::open(Some(root.clone()), PathBuf::new(), None) else {
                    continue;
                };
                if session.root != root {
                    continue;
                }
                let next = engine.for_directory(&root);
                let pending = cx.update(|cx| {
                    let b = visible_frame(group.frame, cx);
                    open(session, Some(Initial::Restore(tab, b)), next, parent, cx)
                });
                match pending.await {
                    Ok(h) => {
                        opened = true;
                        if chosen.is_none() || i == group.selected {
                            chosen = Some(h);
                        }
                        parent = h.update(cx, |_, w, _| titles::parent(w)).ok().flatten();
                    }
                    Err(error) => log::warn!("终端恢复失败 {error}"),
                }
            }
            if let Some(h) = chosen {
                let _ = h.update(cx, move |_, w, cx| {
                    titles::finish_restore(
                        w,
                        visible_frame(group.frame, cx),
                        group.fullscreen.then_some(
                            group
                                .fullscreen_mode
                                .unwrap_or(ghostty_host::fullscreen::Mode::Native),
                        ),
                    );
                    cx.notify();
                });
            }
        }
        if !opened {
            cx.update(|cx| launcher::initial(engine, cx));
        }
    })
    .detach();
}

#[cfg(debug_assertions)]
pub(crate) fn check(expected: Vec<Group>, cx: &mut App) {
    cx.spawn(async move |cx| {
        for n in 0..50 {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let done = cx.update(|cx| {
                let groups = capture(cx);
                let valid = groups.len() == 1
                    && groups[0].fullscreen == expected[0].fullscreen
                    && groups[0].fullscreen_mode == expected[0].fullscreen_mode
                    && groups[0].frame == expected[0].frame
                    && groups[0].tabs == expected[0].tabs
                    && groups[0].selected == expected[0].selected
                    && projects::all_windows(cx).iter().all(|h| {
                        h.update(cx, |s, _, _| {
                            s.shells[0].leaves().all(|p| {
                                p.fixture_pid() > 0
                                    && (p.titles.custom() != Some("右😀")
                                        || p.probe(c"RestoredFileHere", c"missing", false))
                            })
                        })
                        .unwrap_or(false)
                    });
                if n == 49 || valid && n >= 10 {
                    if !valid {
                        eprintln!("Restore mismatch {groups:?} expected={expected:?}");
                    }
                    eprintln!("Terminal restore layout={valid}");
                    quit(cx);
                    return true;
                }
                false
            });
            if done {
                break;
            }
        }
    })
    .detach();
}
