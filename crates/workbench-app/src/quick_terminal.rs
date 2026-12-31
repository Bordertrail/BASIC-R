use super::*;
use ghostty_host::titles;
#[cfg(debug_assertions)]
mod fixture;
mod persistence;
pub(super) use persistence::{refresh_policy, save_before_quit};

#[derive(Default)]
struct QuickWindow {
    window: Option<WindowHandle<Workbench>>,
    opening: bool,
    restore: bool,
    saved: bool,
    #[cfg(debug_assertions)]
    expected_size: [f32; 2],
}
impl Global for QuickWindow {}

pub(super) fn hidden(h: &WindowHandle<Workbench>, cx: &App) -> bool {
    !titles::quick_visible()
        && cx
            .try_global::<QuickWindow>()
            .and_then(|q| q.window)
            .is_some_and(|q| q.window_id() == h.window_id())
}

static ACTIONS: std::sync::OnceLock<async_channel::Sender<()>> = std::sync::OnceLock::new();

pub(crate) extern "C" fn wake() {
    if let Some(tx) = ACTIONS.get() {
        let _ = tx.try_send(());
    }
}
pub(super) fn install(engine: Engine, directory: PathBuf, cx: &mut App) {
    let (tx, rx) = async_channel::bounded(1);
    let _ = ACTIONS.set(tx);
    titles::set_action_wakeup(wake);
    cx.set_global(QuickWindow::default());
    if !titles::watch_reload() {
        log::error!("无法订阅 SIGUSR2 配置重载信号");
    }
    let open = engine.downgrade();
    cx.on_action(move |_: &menu::OpenTerminalConfig, cx| {
        if let Some(engine) = open.upgrade()
            && let Some(store) = &cx.global::<fonts::SettingsStore>().0
        {
            match store.terminal_config() {
                Ok(path) => {
                    if !engine.file_action(&path, ghostty_host::FileAction::TextEditor) {
                        log::error!("无法打开终端配置");
                    }
                }
                Err(e) => log::error!("读取终端配置失败 {e}"),
            }
        }
    });
    let reload = engine.downgrade();
    cx.on_action(move |_: &menu::ReloadConfig, cx| {
        if let Some(engine) = reload.upgrade() {
            fonts::reload_requested(&engine, cx);
        }
    });
    let listener = engine.downgrade();
    let base = directory.clone();
    cx.spawn(async move |cx| {
        let mut pending_reload = false;
        loop {
            // Native commands, reload and system quit wake immediately.
            // Appearance and update state still have a periodic fallback.
            let delay = if pending_reload { 60 } else { 300 };
            activity::wait_for_activity(
                &rx,
                cx.background_executor().timer(Duration::from_millis(delay)),
            )
            .await;
            let Some(engine) = listener.upgrade() else {
                break;
            };
            cx.update(|cx| {
                fonts::sync_appearance(&engine, cx);
                menu::sync_keys(cx);
                updates::poll(cx);
            });
            pending_reload |= titles::take_reload();
            if pending_reload {
                pending_reload = cx.update(|cx| !fonts::reload_requested(&engine, cx));
            }
            if projects::quit::take_system_request() {
                cx.update(projects::quit::dispatch);
            }
            while let Some(action) = titles::next_action() {
                use titles::AppCommand;
                cx.update(|cx| match action {
                    AppCommand::Quick => toggle(engine.clone(), base.clone(), cx),
                    AppCommand::NewWindow => ordinary::standalone(&engine, base.clone(), cx),
                    AppCommand::Quit => cx.dispatch_action(&Quit),
                    AppCommand::CloseAll => cx.dispatch_action(&menu::CloseAll),
                    AppCommand::OpenConfig => cx.dispatch_action(&menu::OpenTerminalConfig),
                    AppCommand::ReloadConfig => cx.dispatch_action(&menu::ReloadConfig),
                    AppCommand::Undo => cx.dispatch_action(&menu::UndoEdit),
                    AppCommand::CheckUpdates => updates::check(cx),
                    AppCommand::Redo => cx.dispatch_action(&menu::RedoEdit),
                });
            }
        }
    })
    .detach();
    let engine = engine.downgrade();
    cx.on_action(move |_: &menu::QuickTerminal, cx| {
        let Some(engine) = engine.upgrade() else {
            return;
        };
        let directory = directory.clone();
        cx.defer(move |cx| toggle(engine, directory, cx));
    });
}

pub(super) fn show(engine: Engine, directory: PathBuf, cx: &mut App) {
    if cx.try_global::<QuickWindow>().is_some() && !titles::quick_visible() {
        toggle(engine, directory, cx);
    }
}
fn toggle(engine: Engine, directory: PathBuf, cx: &mut App) {
    let state = cx.global::<QuickWindow>();
    if state.opening {
        return;
    }
    if let Some(handle) = state.window
        && handle
            .update(cx, |s, w, cx| {
                if s.modal.is_some() {
                    w.activate_window();
                    return;
                }
                let show = !titles::quick_visible();
                titles::quick_present(w, show);
                if show {
                    s.shells[0].view.focus_handle(cx).focus(w, cx);
                    w.refresh();
                    cx.notify();
                }
                cx.defer(menu::refresh);
            })
            .is_ok()
    {
        return;
    }
    let restored = persistence::load(cx);
    let root = restored.as_ref().map(|tab| tab.tree.first().to_owned());
    let session = match Session::open(
        Some(root.clone().unwrap_or_else(|| directory.clone())),
        directory,
        None,
    ) {
        Ok(session) => session,
        Err(e) => {
            log::error!("快速终端目录不可用 {e}");
            return;
        }
    };
    cx.global_mut::<QuickWindow>().opening = true;
    let engine = engine.for_directory(&session.root);
    let [width, height] = titles::quick_size();
    let pending = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            window_min_size: Some(size(px(220.), px(120.))),
            titlebar: None,
            kind: WindowKind::PopUp,
            show: false,
            focus: false,
            ..Default::default()
        },
        move |w, cx| {
            let initial = ordinary::Initial::Child(ghostty_host::ChildShell::quick(
                ghostty_host::ChildContext::Window,
                root.as_deref(),
            ));
            cx.new(|cx| {
                let mut view =
                    Workbench::new(w, cx, session, engine, Mode::Ordinary, Some(initial));
                titles::quick_present(w, true);
                if let Some(tab) = restored {
                    view.restore_tab(tab, w, cx);
                }
                view
            })
        },
    );
    cx.spawn(async move |cx| {
        let result = pending.await;
        cx.update(|cx| {
            let state = cx.global_mut::<QuickWindow>();
            state.opening = false;
            match result {
                Ok(handle) => {
                    state.saved = false;
                    state.window = Some(handle);
                }
                Err(error) => log::error!("快速终端创建失败 {error}"),
            }
            menu::refresh(cx);
        });
    })
    .detach();
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn quick_check(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        if (9..13).contains(&step) {
            let valid = cx.global::<QuickWindow>().window.is_some_and(|h| {
                h.update(cx, |s, w, cx| {
                    use ghostty_host::fullscreen::{self, Mode};
                    if step == 9 {
                        // Fullscreen may hide the Dock and change NSScreen.visibleFrame.
                        // Compare against the layout before changing presentation options.
                        cx.global_mut::<QuickWindow>().expected_size = titles::quick_size();
                        w.dispatch_action(Box::new(ToggleFull), cx);
                    } else if step == 12 {
                        let mut frame = [0.; 4];
                        let mode = fullscreen::saved(w, &mut frame);
                        let normal = cx.global::<QuickWindow>().expected_size;
                        let retained = frame[2..] == normal;
                        let correct = matches!(
                            mode,
                            Some(Mode::NonNative | Mode::VisibleMenu | Mode::PaddedNotch)
                        ) && fullscreen::test(w, &s.shells[0], mode);
                        eprintln!(
                            "Quick fullscreen={correct} normal_size={retained} mode={mode:?} normal={normal:?} saved={frame:?}"
                        );
                        if !correct || !retained {
                            return false;
                        }
                        crate::prepare_snapshot(w, cx);
                        s.engine
                            .fixture_screenshot(&s.shells[0], c"quick-fullscreen");
                    }
                    true
                })
                .unwrap_or(false)
            });
            if !valid {
                cx.quit();
            }
            return;
        }
        let step = if step >= 13 { step - 4 } else { step };
        match step {
            1 => {
                if !fixture::configure(self, 1, cx) || !titles::fixture_global() {
                    eprintln!("Quick global binding failed");
                    cx.quit();
                } else {
                    eprintln!("Quick binding=true local_excluded=true");
                }
                return;
            }
            9 | 16 => {
                w.dispatch_action(Box::new(menu::QuickTerminal), cx);
                return;
            }
            #[cfg(debug_assertions)]
            18 | 20 | 22 | 24 => {
                let h = cx.global::<QuickWindow>().window.unwrap();
                h.update(cx, |_, w, cx| {
                    updates::accessory_test(step - 9, w, cx);
                })
                .unwrap();
                return;
            }
            8 | 15 | 23 => {}
            26.. => {
                if !fixture::check(self, step, w, cx) {
                    eprintln!("Quick restore failed step={step}");
                    cx.quit();
                } else if step == 82 {
                    eprintln!("Quick hidden=true restored=true isolated=true closed=true");
                    w.remove_window();
                }
                return;
            }
            _ => return,
        }
        #[cfg(debug_assertions)]
        if !titles::check_menu([tr("快速终端"), tr("终端检查器"), tr("查找")], step != 15)
        {
            eprintln!("Quick menu failed step={step}");
            return cx.quit();
        }
        let ok =
            cx.global::<QuickWindow>().window.is_some_and(|h| {
                h.update(cx, |s, w, cx| {
                let p = &s.shells[0];
                eprintln!(
                    "Quick step={step} host={} visible={} ready={} size={:?}",
                    titles::quick_host(w),
                    titles::quick_visible(),
                    p.ready(),
                    p.metrics()
                );
                if !titles::quick_host(w) || !titles::quick_check(w, step != 15, p.metrics()) {
                    return false;
                }
                match step {
                    8 => {
                        if !w.is_action_available(&menu::FloatWindow, cx)
                            && !w.is_action_available(&menu::SaveLevel, cx)
                            && !w.is_action_available(&menu::DefaultSize, cx)
                        {
                            eprintln!(
                                "Quick float_disabled=true save_disabled=true size_disabled=true"
                            );
                        }
                        crate::prepare_snapshot(w, cx);
                        s.engine.fixture_screenshot(p, c"quick-terminal");
                        titles::quick_visible() && p.probe(c"QTERM", c"unexpected", true)
                    }
                    15 => !titles::quick_visible() && !p.exited(),
                    23 => titles::quick_visible() && p.probe(c"QTERM", c"unexpected", false)
                        && fixture::verified(p, &self.session.root),
                    _ => false,
                }
            })
            .unwrap_or(false)
            });
        if !ok {
            eprintln!("Quick failed step={step}");
            cx.quit();
        }
    }
}
