use super::*;

struct Reopen {
    engine: ghostty_host::WeakEngine,
    last: Option<PathBuf>,
    busy: bool,
    mode: Mode,
}
impl Global for Reopen {}

pub(super) fn remember(s: &Workbench, cx: &mut App) {
    if s.mode != Mode::Ordinary && cx.try_global::<Reopen>().is_some() {
        cx.global_mut::<Reopen>().last = Some(s.session.root.clone());
    }
}

pub(super) fn reopen(cx: &mut App) {
    let Some(state) = cx.try_global::<Reopen>() else {
        return;
    };
    if state.busy
        || projects::all_windows(cx)
            .iter()
            .any(|h| !quick_terminal::hidden(h, cx))
    {
        return;
    }
    let Some(engine) = state.engine.upgrade() else {
        return;
    };
    let mode = state.mode;
    let Some(root) = cx.global_mut::<Reopen>().last.take() else {
        if mode == Mode::Interactive {
            launcher::initial(engine, cx);
        }
        return;
    };
    cx.global_mut::<Reopen>().busy = true;
    cx.spawn(async move |cx| {
        let loaded = cx
            .background_executor()
            .spawn(async move {
                if root.canonicalize()? != root {
                    return Err(std::io::Error::other("已关闭的项目目录已移动"));
                }
                Session::open(
                    Some(root),
                    PathBuf::new(),
                    if mode == Mode::Interactive {
                        projects::store()
                    } else {
                        None
                    },
                )
                .map(|s| s.prepare(mode == Mode::Interactive, Some(true)))
            })
            .await;
        let result = match loaded {
            Ok(session) => projects::launch(session, engine.clone(), mode, cx).await,
            Err(error) => Err(error.to_string()),
        };
        cx.update(|cx| {
            cx.global_mut::<Reopen>().busy = false;
            if let Err(error) = result {
                log::warn!("重新打开项目失败 {error}");
                if mode == Mode::Interactive {
                    launcher::initial(engine, cx);
                }
            }
        });
    })
    .detach();
}

pub(super) fn install(engine: &Engine, mode: Mode, cx: &mut App) {
    let dock_test = cfg!(debug_assertions)
        && mode == Mode::EditTest
        && std::env::var_os("WB_DOCK_TEST").is_some();
    if mode == Mode::Interactive || dock_test {
        cx.set_global(Reopen {
            engine: engine.downgrade(),
            last: None,
            busy: false,
            mode: if dock_test { Mode::Secondary } else { mode },
        });
        cx.on_action(|_: &Quit, cx| cx.defer(projects::quit::dispatch));
    }
    cx.on_window_closed(move |cx, _| {
        if cx.windows().is_empty()
            && !benchmarking(cx)
            && !dock_test
            && (mode != Mode::Interactive || ghostty_host::titles::quit_after_last())
        {
            cx.quit();
        }
    })
    .detach();
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn dock_check(&self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        if step != 5 {
            return;
        }
        let root = self.session.root.clone();
        ordinary::install_dock(&self.engine, root.clone(), cx);
        let keep_alive = self.engine.clone();
        let id = w.window_handle().window_id();
        cx.spawn(async move |_, cx| {
            let mut empty = false;
            for _ in 0..50 {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if cx.update(|cx| cx.windows().is_empty())
                    && ghostty_host::titles::fixture_windowless_ready()
                {
                    empty = true;
                    break;
                }
            }
            if !empty {
                eprintln!("Dock native window did not resign");
                return cx.update(|cx| cx.quit());
            }
            let matched = ghostty_host::titles::fixture_windowless();
            eprintln!("Dock no_window_binding={matched}");
            if !matched {
                return cx.update(|cx| cx.quit());
            }
            cx.update(reopen);
            cx.update(reopen);
            for _ in 0..40 {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if cx.update(|cx| {
                    let windows = projects::windows(cx);
                    if windows.len() != 1 || windows[0].window_id() == id {
                        return false;
                    }
                    windows[0]
                        .update(cx, |s, _, _| s.session.root == root && s.shells[0].ready())
                        .unwrap_or(false)
                }) {
                    eprintln!("Dock empty=true restored=true deduplicated=true");
                    break;
                }
            }
            #[cfg(debug_assertions)]
            cx.update(menu::check_rebuild);
            for tab in [false, true] {
                if !ghostty_host::titles::dock_select(tab) {
                    break;
                }
                for _ in 0..40 {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    if cx.update(|cx| {
                        let mut indices = projects::all_windows(cx)
                            .into_iter()
                            .filter_map(|h| {
                                h.update(cx, |s, w, _| {
                                    (s.mode == Mode::Ordinary
                                        && s.shells[0].ready()
                                        && s.session.root == root)
                                        .then(|| ghostty_host::titles::tab_index(w))
                                })
                                .ok()
                                .flatten()
                            })
                            .collect::<Vec<_>>();
                        indices.sort();
                        if tab {
                            indices == [1, 2]
                        } else {
                            indices == [0]
                        }
                    }) {
                        eprintln!("Dock menu new_tab={tab} grouped=true");
                        break;
                    }
                }
            }
            #[cfg(debug_assertions)]
            for hidden in [true, false] {
                let changed = cx.update(|cx| {
                    let path = cx
                        .global::<fonts::SettingsStore>()
                        .0
                        .as_ref()
                        .unwrap()
                        .terminal_config()
                        .unwrap();
                    let visibility = if hidden { "always" } else { "never" };
                    std::fs::write(&path, format!("macos-hidden = {visibility}\n")).unwrap();
                    fonts::reload_config(&keep_alive, &path, cx) == "已重新载入终端配置"
                });
                cx.background_executor()
                    .timer(Duration::from_millis(350))
                    .await;
                let applied = cx.update(|cx| {
                    ghostty_host::titles::test_visibility(hidden)
                        && projects::all_windows(cx).len() == 3
                });
                eprintln!("Dock hidden={hidden} retained={}", changed && applied);
            }
            #[cfg(debug_assertions)]
            {
                let file=std::env::current_exe().unwrap().parent().unwrap().join("../Resources/icons/retro.png").canonicalize().unwrap();
                let mut cases=vec![
                    format!("macos-icon = custom\nmacos-custom-icon = {}\n",file.display()),
                    format!("macos-icon = custom\nmacos-custom-icon = {}/missing.png\n",root.display()),
                    "macos-icon = custom-style\nmacos-icon-frame = aluminum\n".to_owned()
                ];
                for frame in ["aluminum","beige","chrome","plastic"] {
                    cases.push(format!("macos-icon = custom-style\nmacos-icon-frame = {frame}\nmacos-icon-ghost-color = 57c589\nmacos-icon-screen-color = 231044, 25ad6a, 9aeeef\n"));
                }
                cases.push("macos-icon = official\n".into());
                for config in cases {
                    cx.update(|cx| {
                        let path=cx.global::<fonts::SettingsStore>().0.as_ref().unwrap().terminal_config().unwrap();
                        std::fs::write(&path,config).unwrap();
                        assert_eq!(fonts::reload_config(&keep_alive,&path,cx),"已重新载入终端配置");
                    });
                    // Do not replace an in-flight image. Production deliberately
                    // drops outdated renders when a newer config arrives.
                    let start=std::time::Instant::now();
                    loop {
                        cx.background_executor().timer(Duration::from_millis(50)).await;
                        if ghostty_host::titles::fixture_icon_applied() { break; }
                        if start.elapsed() > Duration::from_secs(10) {
                            eprintln!("Dock icon application timed out");
                            break;
                        }
                    }
                }
            }
            #[cfg(debug_assertions)]
            {
                // Run the global File > New Tab route with no remaining host.
                cx.update(|cx| {
                    for h in projects::all_windows(cx) {
                        let _ = h.update(cx, |_, w, _| w.remove_window());
                    }
                });
                for _ in 0..50 {
                    cx.background_executor().timer(Duration::from_millis(50)).await;
                    if cx.update(|cx| cx.windows().is_empty()) && ghostty_host::titles::fixture_windowless_ready() {
                        cx.update(|cx| cx.dispatch_action(&menu::NewPage));
                        break;
                    }
                }
                for _ in 0..60 {
                    cx.background_executor().timer(Duration::from_millis(50)).await;
                    if cx.update(|cx| {
                        let hosts = projects::all_windows(cx);
                        hosts.len() == 1 && hosts[0].update(cx, |s,w,_| {
                            s.mode == Mode::Ordinary && s.session.root == root && s.shells[0].ready()
                                && ghostty_host::titles::tab_index(w) == 0
                        }).unwrap_or(false)
                    }) {
                        eprintln!("Dock windowless_menu=true standalone=true");
                        break;
                    }
                }
            }
            ghostty_host::titles::prepare_termination();
            drop(keep_alive);
            cx.update(|cx| cx.quit());
        })
        .detach();
        self.close_authorized(w, cx);
    }
}
