#[cfg(debug_assertions)]
mod close_probe;
mod close_requests;
#[cfg(debug_assertions)]
mod drop_probe;
#[cfg(debug_assertions)]
mod fullscreen_probe;
pub(super) mod restore;
#[cfg(debug_assertions)]
mod style_probe;
pub(super) mod undo;
#[cfg(debug_assertions)]
mod undo_probe;
use super::*;
use ghostty_host::ChildContext;
// Check the actual parent before allocating a new window or starting a shell.
// The Dock, service menu, Apple events and terminal bindings share this rule.
pub(super) fn allow_tab(w: &Window) -> bool {
    if ghostty_host::titles::quick_host(w) {
        ghostty_host::titles::quick_no_tabs(w, tr("无法新建标签页"), tr("快速终端不支持标签页。"));
        return false;
    }
    if !ghostty_host::titles::window_preferences::decorations_enabled() {
        let labels = if language::english_enabled() {
            ["Tabs are disabled", "Enable window decorations to use tabs"]
        } else {
            ["标签页已停用", "启用窗口装饰以使用标签页"]
        };
        ghostty_host::titles::quick_no_tabs(w, labels[0], labels[1]);
        return false;
    }
    allow_tab_in_fullscreen(w)
}

pub(super) fn allow_tab_in_fullscreen(w: &Window) -> bool {
    if ghostty_host::fullscreen::blocks_tabs(w) {
        ghostty_host::titles::quick_no_tabs(
            w,
            tr("无法新建标签页"),
            if language::english_enabled() {
                "New tabs are unsupported while in non-native fullscreen. Exit fullscreen and try again."
            } else {
                "非原生全屏模式不支持新建标签页，请退出全屏后重试。"
            },
        );
        return false;
    }
    true
}

impl Workbench {
    pub(super) fn new_window(&mut self, tab: bool, w: &Window, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            return;
        }
        if tab && !allow_tab(w) {
            return;
        }
        let child = self.deck().map(|d| {
            d.inherited_shell(if tab {
                ChildContext::Tab
            } else {
                ChildContext::Window
            })
        });
        let dir = match &child {
            // A session needs a valid root even when Ghostty will choose the
            // actual working directory from the user's terminal config.
            Some(child) => child
                .directory()
                .map(PathBuf::from)
                .or_else(std::env::home_dir),
            None => self.deck().and_then(|d| d.directory()),
        }
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| self.session.root.clone());
        let session = match Session::open(Some(dir), self.session.root.clone(), None) {
            Ok(session) => session,
            Err(e) => {
                self.notice = e.to_string();
                cx.notify();
                return;
            }
        };
        let engine = self.engine.for_directory(&session.root);
        let parent = tab.then(|| ghostty_host::titles::parent(w)).flatten();
        let pending = open_window(
            session,
            child.map(Initial::Child),
            engine,
            parent,
            w.is_fullscreen(),
            cx,
        );
        cx.spawn(async move |this, cx| {
            if let Err(error) = pending.await {
                let _ = this.update(cx, |s, cx| {
                    s.notice = error.to_string();
                    cx.notify()
                });
            }
        })
        .detach()
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn ordinary_check(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        #[derive(Default, Clone, Copy)]
        struct Pending {
            offset: u32,
            step: u32,
            polls: u32,
        }
        impl Global for Pending {}
        fn wait_for_event(cx: &mut App, step: u32) -> bool {
            let mut state = cx.try_global::<Pending>().copied().unwrap_or_default();
            if state.step != step {
                state.step = step;
                state.polls = 0;
            }
            if state.polls >= 24 {
                eprintln!("Ordinary event timed out step={step}");
                return false;
            }
            state.polls += 1;
            state.offset += 1;
            cx.set_global(state);
            true
        }
        let n = n.saturating_sub(cx.try_global::<Pending>().map_or(0, |v| v.offset));
        const CWD_COMMAND: &str =
            "command = /bin/sh -c 'pwd -P; echo WB-PWD-DONE; exec /bin/cat'\n";
        fn keys(cx: &App, custom: bool) -> bool {
            let mut ok = true;
            for (key, action, expected) in [
                ("cmd-n", &menu::NewWindow as &dyn gpui::Action, true),
                ("cmd-shift-y", &menu::NewWindow, custom),
                ("cmd-t", &menu::NewPage, !custom),
                ("cmd-shift-u", &menu::NewPage, custom),
                ("cmd-f", &Find, true),
                ("cmd-g", &NextMatch, true),
                ("cmd-w", &CloseWindow, true),
                ("cmd-1", &First, true),
                ("cmd-v", &menu::PasteText, true),
                ("cmd-c", &menu::CopyText, !custom),
                ("cmd-d", &menu::SplitRight, true),
                ("cmd-q", &Quit, true),
            ] {
                let entries = cx.all_bindings_for_input(&[gpui::Keystroke::parse(key).unwrap()]);
                let found = entries
                    .iter()
                    .filter(|b| b.action().partial_eq(action))
                    .count();
                if found != usize::from(expected) {
                    eprintln!("Key mismatch {key} expected={expected} found={found}");
                    ok = false;
                }
            }
            eprintln!("Ordinary GPUI keys custom={custom} valid={ok}");
            ok
        }
        if n == 1 {
            let file = cx
                .global::<fonts::SettingsStore>()
                .0
                .as_ref()
                .unwrap()
                .terminal_config()
                .unwrap();
            std::fs::write(&file, "window-inherit-working-directory = false\nwindow-step-resize = true\nmacos-window-shadow = false\nmacos-window-buttons = hidden\nnotify-on-command-finish = always\nnotify-on-command-finish-action = bell,notify\nnotify-on-command-finish-after = 2s\nbell-features = title,border\nvt-window-resize-allowed = true\nbackground-opacity = 0.82\nkeybind = global:ctrl+cmd+backquote=new_window\nkeybind = super+shift+y=new_window\nkeybind = super+c=text:REBOUND\nkeybind = super+t=unbind\nkeybind = super+shift+u=new_tab\n").unwrap();
            self.terminal_config(false, cx);
            if self.notice != "已重新载入终端配置" || !ghostty_host::titles::fixture_global()
            {
                eprintln!("Ordinary global failed");
                cx.quit();
            }
            return;
        }
        if (2..=8).contains(&n) {
            let pane = &self.shells[0];
            if n == 5 {
                // The notification test below exercises a focused terminal.
                // The preceding theme probe can have changed the key window.
                w.activate_window();
                if ghostty_host::titles::fixture_window_occluded(w) {
                    crate::request_fixture_frame(w, cx);
                }
            }
            if n == 6 {
                eprintln!(
                    "Decorations existing={}",
                    ghostty_host::titles::test_decorations(w, false, false)
                );
                eprintln!("Notice gate and cleanup={}", pane.fixture_notice());
            }
            let (expected, action) = match n {
                2 => (0, Some(c"set_window_theme:light")),
                3 => (2, Some(c"set_window_theme:dark")),
                4 => (3, Some(c"set_window_theme:system")),
                5 => (1, Some(c"set_window_theme:config")),
                6 => (0, Some(c"set_window_theme:light")),
                7 => (2, None),
                _ => (2, Some(c"set_window_theme:config")),
            };
            if matches!(n, 3 | 5 | 7) {
                let opaque = n == 5;
                let matched = ghostty_host::titles::fixture_opaque(w, opaque);
                let toggle = n == 7 || pane.fixture_binding(c"toggle_background_opacity");
                eprintln!("Opacity step={n} opaque={opaque} matched={matched} toggle={toggle}");
            }
            let valid = ghostty_host::titles::fixture_theme(w, expected);
            let sent = action.is_none_or(|action| pane.fixture_binding(action));
            eprintln!("Theme step={n} expected={expected} valid={valid} sent={sent}");
        }
        let peers = projects::all_windows(cx)
            .into_iter()
            .filter(|h| h.window_id() != w.window_handle().window_id())
            .collect::<Vec<_>>();
        if n == 112 {
            if peers.is_empty()
                && projects::windows(cx).len() == 1
                && self.shells[0].probe(c"", c"SECOND", false)
            {
                eprintln!(
                    "Ordinary isolated=true tabs=true switched=true split=true closed=true project=true"
                );
            }
            w.remove_window();
            return;
        }
        let index = match n {
            4 | 5 | 6 | 7 | 8 | 52 | 53 | 54 | 56 | 58 | 60 | 61 | 64 | 72 | 75 | 79 | 81 | 83
            | 86 | 90 | 109 => 0,
            9 | 11 | 13 | 15 | 16 | 17 | 18 | 19 | 20 | 21 | 22 | 35 | 36 | 37 | 38 | 39 | 40
            | 41 | 43 | 46 | 47 => 2,
            23 | 27 | 28 | 31 | 49 | 96 | 102 | 106 => 1,
            104 => 4,
            93 | 99 => 2,
            25 | 32 | 33 => 2,
            _ => return,
        };
        let ok = peers.iter().any(|h| {
            h.update(cx, |s, w, cx| {
                let tab = ghostty_host::titles::tab_index(w);
                if index != tab {
                    return false;
                }
                eprintln!("Ordinary step={n} index={tab}");
                if matches!(n,11|13|15|17|19){
                    eprintln!("Inline stage={n} valid={}",ghostty_host::titles::test_inline_title(w,n));
                }
                let p = &s.shells[0];
                let reported = std::path::Path::new("/private/tmp");
                let configured = self.session.root.join(".git/prefs");
                if matches!(n, 19 | 38 | 61 | 72 | 93 | 104) {
                    let all_off = matches!(n, 61 | 72);
                    let expected = if all_off || n == 104 { configured.as_path() } else { reported };
                    let context = if n < 61 { ChildContext::Tab } else { ChildContext::Window };
                    // Window attachment can precede the first PTY read. Only
                    // wait for the child's completion marker. A wrong path
                    // after that marker is a failed check, never a retry.
                    if n >= 61 && !p.probe(c"WB-PWD-DONE", c"pwd: ", false) {
                        eprintln!("Ordinary waiting for physical pwd step={n}");
                        return wait_for_event(cx, n);
                    }
                    let actual = p.inherited_shell(context);
                    let cwd = p.directory();
                    let restored = p.restore_directory();
                    // The signed system cat often denies proc_pidinfo. Check
                    // physical pwd in the new PTY before sending any input.
                    if n >= 61 {
                        let path = std::ffi::CString::new(expected.as_os_str().as_encoded_bytes()).unwrap();
                        let printed = p.probe(&path, c"pwd: ", false);
                        eprintln!("Inherited shell physical_pwd step={n} valid={printed}");
                        if !printed {
                            eprintln!(
                                "Ordinary pwd mismatch step={n} restore_match={} cwd_match={:?}",
                                restored.as_deref() == Some(expected),
                                cwd.as_deref().map(|path| path == expected)
                            );
                            return false;
                        }
                    }
                    // With all three inheritance switches off, restoration
                    // still needs the child's own configured directory.
                    let inherited = if all_off {
                        actual.directory().is_none()
                            && p.inherited_shell(ChildContext::Tab).directory().is_none()
                            && p.inherited_shell(ChildContext::Split).directory().is_none()
                    } else {
                        actual.directory() == Some(expected)
                    };
                    // A disabled inheritance value is 0. Verify the child
                    // actually loaded its configured font via CoreText too.
                    let rendered = p.surface_font().map(|(_, points)| points);
                    let valid = inherited
                        && restored.as_deref() == Some(expected)
                        && cwd.as_deref().is_none_or(|path| path == expected)
                        && match n {
                            93 => actual.fixture_font_size() == 17.5 && rendered == Some(17.5),
                            104 => actual.fixture_font_size() == 0. && rendered == Some(15.),
                            _ => actual.fixture_font_size() > 0.,
                        };
                    eprintln!("Inherited shell step={n} valid={valid} points={} all_off={all_off} rendered={rendered:?} pid_cwd={} restored={restored:?} actual={:?} expected={expected:?} cwd={cwd:?}", actual.fixture_font_size(), cwd.is_some(), actual.directory());
                    if !valid {return false;}
                }
                if matches!(n, 19 | 38 | 46 | 52) {
                    let valid = p.fixture_dictionary(n);
                    eprintln!("Script objects {n} valid={valid}");
                    if !valid {
                        return false;
                    }
                }
                match n {
                    4 => {
                        eprintln!("Decorations new={}", ghostty_host::titles::test_decorations(w,true,false));
                        if ghostty_host::titles::fixture_default_size(w, p, true) {
                            w.defer(cx, |w, cx| {
                                w.refresh();
                                w.draw(cx).clear(cx);
                                w.dispatch_action(Box::new(menu::DefaultSize), cx);
                            });
                        }
                        w.dispatch_action(Box::new(menu::FloatWindow), cx);
                        p.probe(c"FIRST", c"SECOND", true)
                            && p.fixture_binding(c"text:\\x1b]7;file://localhost/private/tmp\\x07\\r")
                    }
                    5 => {
                        w.dispatch_action(Box::new(menu::SaveLevel), cx);
                        p.fixture_terminal_equivalent() && ghostty_host::titles::floating(Some(w))
                    }
                    7 => {
                        s.terminal_config(false, cx);
                        let ok = s.notice == "已重新载入终端配置"
                            && s.shells[0].probe(c"REBOUND", c"SECOND", false);
                        eprintln!("Ordinary global=true reload={ok}");
                        ok && keys(cx, true)
                            && ghostty_host::titles::default_floating()
                            && ghostty_host::titles::check_equivalent(tr("新建窗口"), true)
                    }
                    6 => {
                        eprintln!("Geometry active={}",p.test_geometry(true,true));
                        if ghostty_host::titles::fixture_default_size(w, p, false) {
                            eprintln!("Window size absent=true unchanged=true restored=true");
                        }
                        crate::prepare_snapshot(w,cx);
                        s.engine.fixture_screenshot(p, c"ordinary");
                        p.probe(c"FIRST", c"SECOND", false)
                            && p.fixture_binding(c"text:\\x1b[8;0;96t\\r")
                    }
                    8 => {
                        let disabled = p.inherited_shell(ChildContext::Window);
                        let tab = p.inherited_shell(ChildContext::Tab);
                        let split = p.inherited_shell(ChildContext::Split);
                        let valid = disabled.directory().is_none()
                            && tab.directory() == Some(reported)
                            && split.directory() == Some(reported)
                            && disabled.fixture_font_size() > 0.;
                        eprintln!("Inherited shell window_off={valid} tab={:?} split={:?}",tab.directory(),split.directory());
                        if !valid {return false;}
                        eprintln!(
                            "VT resize width={:?} height={:?}",
                            w.bounds().size.width,
                            w.bounds().size.height
                        );
                        w.defer(cx, |w, cx| {
                            let handled = w.dispatch_keystroke(
                                gpui::Keystroke::parse("cmd-shift-u").unwrap(),
                                cx,
                            );
                            eprintln!("Ordinary custom tab dispatched={handled}");
                        });
                        true
                    }
                    #[cfg(debug_assertions)]
                    9 | 11 | 13 | 15 => updates::accessory_test(n, w, cx),
                    17=>true,
                    16 => {
                        eprintln!("Tab style routed={}",ghostty_host::titles::fixture_tab_style(w,true));
                        let level = ghostty_host::titles::floating(Some(w));
                        w.dispatch_action(Box::new(menu::FloatWindow), cx);
                        level
                    }
                    18=>{
                        p.probe(c"SECOND", c"FIRST", true)
                            && p.fixture_binding(c"text:\\x1b[8;0;120t\\r")
                    }
                    19 => {
                        eprintln!("Tab style isolated={}",ghostty_host::titles::fixture_tab_style(w,false));
                        eprintln!(
                            "Ordinary accessory={}",
                            ghostty_host::titles::restore_tabs(w)
                        );
                        crate::prepare_snapshot(w,cx);
                        s.engine.fixture_screenshot(p, c"ordinary-tabs");
                        p.probe(c"SECOND", c"FIRST", false)
                    }
                    20 => {
                        w.dispatch_action(Box::new(menu::CloseGroup), cx);
                        true
                    }
                    21 => {
                        if !p.probe(c"脚本输入", c"FIRST", false)
                            || p.titles.custom() != Some("脚本终端")
                        {
                            return false;
                        }
                        let ok =
                            matches!(&s.modal,Some(Modal::CloseGroup { all:false, ids,.. }) if ids.len()==2);
                        s.act(Op::Escape, w, cx);
                        ok
                    }
                    22 => {
                        w.dispatch_action(Box::new(First), cx);
                        true
                    }
                    23 | 25 | 32 => {
                        let action = match n {
                            23 => "move_tab:1",
                            25 => "move_tab:-1",
                            _ => "close_tab:other",
                        };
                        let handle = *h;
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |s, w, cx| {
                                let ok = s.palette_binding(action, w, cx);
                                eprintln!("Palette native={action} dispatched={ok}");
                            });
                        });
                        true
                    }
                    27 => {
                        let edge = !ghostty_host::titles::shift_tab(w, -1);
                        if edge && p.probe(c"FIRST", c"SECOND", false) {
                            eprintln!("Palette tab_roundtrip=true boundary=true");
                        }
                        edge
                    }
                    33 => {
                        let prompt = matches!(&s.modal,Some(Modal::NativeTabs(page_close::Scope::Others,q,_)) if q.len()==2);
                        if prompt {
                            ghostty_host::titles::close_prompt(w,ghostty_host::titles::ClosePrompt::TestCancel);
                        }
                        prompt
                    }
                    28 => p.probe(c"THIRD", c"SECOND", true),
                    31 => {
                        w.dispatch_action(Box::new(Second), cx);
                        p.probe(c"THIRD", c"SECOND", false)
                    }
                    35 => {
                        if s.modal.is_none() && p.probe(c"SECOND",c"FIRST",false){
                            eprintln!("Palette close_others=true cancel=true");
                        }
                        w.dispatch_action(Box::new(menu::SplitRight), cx);
                        true
                    }
                    36 | 37 => {
                        w.refresh();
                        p.request_test_frame();
                        true
                    }
                    38 => {
                        crate::prepare_snapshot(w,cx);
                        s.engine.fixture_screenshot(p, c"ordinary-split");
                        p.multiple() && p.probe(c"RIGHT", c"FIRST", true)
                    }
                    39 => {
                        s.split(splits::Operation::Zoom,w,cx);
                        s.shells[0].zoom
                    }
                    40 => {
                        s.poll_tab_style(w,cx);
                        ghostty_host::titles::fixture_tab_reset(w)
                    }
                    41 => {
                        s.poll_tab_style(w,cx);
                        let p=&s.shells[0];
                        if !p.zoom && p.multiple() && !p.primary() {
                            eprintln!("Tab reset clicked=true retained_split=true");
                        }
                        s.act(Op::Close, w, cx);
                        matches!(s.modal, Some(Modal::CloseSplit(_)))
                    }
                    43 => {
                        s.act(Op::Confirm, w, cx);
                        !s.shells[0].multiple()
                    }
                    46 => {
                        s.request_close(false, w, cx);
                        matches!(s.modal, Some(Modal::CloseGroup { all:false, .. }))
                    }
                    47 => {
                        s.act(Op::ReviewWindows, w, cx);
                        let path = cx
                            .global::<fonts::SettingsStore>()
                            .0
                            .as_ref()
                            .unwrap()
                            .terminal_config()
                            .unwrap();
                        std::fs::write(
                            path,
                            format!("{CWD_COMMAND}background = 192e47\nmacos-titlebar-proxy-icon = hidden\nmacos-applescript = false\nmaximize = true\nwindow-inherit-working-directory = false\ntab-inherit-working-directory = false\nsplit-inherit-working-directory = false\nworking-directory = \"{}\"\n",configured.display()),
                        )
                        .unwrap();
                        s.modal.is_none()
                            && theme::effective() != Some(0x192e47)
                            && ghostty_host::titles::fixture_signal()
                    }
                    49 => {
                        let ok = matches!(&s.modal,Some(Modal::ReviewTab(q)) if q.len()==1);
                        s.act(Op::Confirm, w, cx);
                        ok
                    }
                    52 => {
                        let ok = matches!(&s.modal,Some(Modal::ReviewTab(q)) if q.is_empty());
                        use ghostty_host::titles::{self,ClosePrompt};
                        titles::close_prompt(w,ClosePrompt::TestCancel);
                        if ghostty_host::titles::fixture_opaque(w, true) {
                            eprintln!("Opacity default_restored=true");
                        }
                        eprintln!("Decorations restored={}",ghostty_host::titles::test_decorations(w,true,true));
                        s.shells[0].fixture_binding(c"text:\\x1b]7;file://localhost/private/tmp\\x07\\r");
                        let signal = theme::effective() == Some(0x192e47);
                        eprintln!("Ordinary signal={signal} theme={:?}", theme::effective());
                        signal
                            && keys(cx, false)
                            && ghostty_host::titles::check_equivalent(tr("新建窗口"), false)
                            && ok
                            && s.shells[0].probe(c"SECOND", c"FIRST", false)
                    }
                    53 => {
                        // AppKit finishes ending the sheet on a later turn.
                        // The default-size command is disabled during the sheet.
                        if s.modal.is_some() || ghostty_host::titles::attached_sheet(w) {
                            return wait_for_event(cx, n);
                        }
                        w.defer(cx, |w, cx| {
                            w.refresh();
                            w.draw(cx).clear(cx);
                            let available=w.is_action_available(&menu::DefaultSize, cx);
                            eprintln!("Default size sheet_closed=true available={available}");
                            if available { w.dispatch_action(Box::new(menu::DefaultSize), cx); }
                        });
                        true
                    }
                    54 => {
                        eprintln!("Geometry hidden={}", p.test_geometry(false,false));
                        let [width, height] = ghostty_host::titles::visible_size(w);
                        let size = w.bounds().size;
                        eprintln!("Window maximized bounds={size:?} visible={width}x{height}");
                        if (size.width - px(width)).abs() < px(1.)
                            && (size.height - px(height)).abs() < px(1.)
                            && !ghostty_host::titles::default_size(w, p, false)
                        {
                            eprintln!("Window maximize=true reloaded=true unchanged=true");
                        }
                        s.split(
                            splits::Operation::Add(workbench_core::split::Side::Right),
                            w,
                            cx,
                        );
                        true
                    }
                    56 => {
                        if !p.multiple() || p.primary() {return false;}
                        s.split(splits::Operation::Zoom,w,cx);
                        s.poll_tab_style(w,cx);
                        s.shells[0].zoom
                    }
                    58 => ghostty_host::titles::fixture_tab_reset(w),
                    60 => {
                        s.poll_tab_style(w,cx);
                        let active=&s.shells[0];
                        let valid=!active.zoom && active.multiple() && !active.primary();
                        eprintln!("Standalone reset clicked={valid} retained_split={valid}");
                        valid
                    }
                    79 | 81 => {
                        if n==79 {w.activate_window();}
                        w.refresh();
                        p.request_test_frame();
                        true
                    }
                    61 | 72 | 83 => {
                        eprintln!("Split ready={}",p.ready());
                        eprintln!("M0 pid={}",p.fixture_pid());
                        if !p.multiple() || p.primary() || !p.fixture_binding(c"text:\\x04") {
                            return false;
                        }
                        if n == 61 {
                            s.split(splits::Operation::Cycle(true), w, cx);
                        }
                        true
                    }
                    64 | 75 => {
                        eprintln!("EOF panes={:?} primary={} focus={:?}", p.leaves().map(|leaf|(leaf.exited(),leaf.close_requested())).collect::<Vec<_>>(),p.primary(),p.focus_id(w,cx));
                        let alive = !p.multiple()
                            && p.primary()
                            && p.focused_pane(w, cx).is_some()
                            && p.probe(c"SECOND", c"RIGHT", false);
                        eprintln!("Split EOF background={} survivor={alive}", n == 64);
                        if !alive {
                            return false;
                        }
                        if n == 64 {
                            s.split(
                                splits::Operation::Add(workbench_core::split::Side::Right),
                                w,
                                cx,
                            );
                            return true;
                        }
                        let file=cx.global::<fonts::SettingsStore>().0.as_ref().unwrap().terminal_config().unwrap();
                        std::fs::write(file, "macos-titlebar-proxy-icon = hidden\nmacos-applescript = false\n").unwrap();
                        s.terminal_config(false,cx);
                        s.split(splits::Operation::Add(workbench_core::split::Side::Right),w,cx);
                        true
                    }
                    86=>{
                        let waiting=p.multiple() && !p.primary() && p.exited() && !p.close_requested();
                        eprintln!("Exit banner={:?}",p.status().exit);
                        eprintln!("Split wait retained={waiting}");
                        waiting && p.probe(c"WAIT-END",c"",true)
                    }
                    90=>{
                        if p.multiple() || !p.primary() || !p.probe(c"SECOND",c"WAIT-END",false){return false;}
                        eprintln!("Split wait key_closed=true");
                        let file=cx.global::<fonts::SettingsStore>().0.as_ref().unwrap().terminal_config().unwrap();
                        std::fs::write(file,format!("{CWD_COMMAND}macos-titlebar-proxy-icon = hidden\nmacos-applescript = false\n")).unwrap();
                        s.terminal_config(false,cx);
                        if s.notice!="已重新载入终端配置" || !s.shells[0].fixture_binding(c"set_font_size:17.5") {return false;}
                        s.new_window(true,w,cx);
                        true
                    }
                    104 => {
                        ghostty_host::titles::select(w,0);
                        true
                    }
                    106 => {
                        s.request_native_tabs(page_close::Scope::Others,w,cx);
                        if !matches!(&s.modal,Some(Modal::NativeTabs(page_close::Scope::Others,ids,_)) if ids.len()==4){return false;}
                        s.act(Op::Confirm,w,cx);
                        eprintln!("Ordinary close_three=true");
                        true
                    }
                    109 => {
                        s.act(Op::Close,w,cx);
                        if matches!(s.modal,Some(Modal::CloseGroup { all:false, .. })){s.act(Op::Confirm,w,cx);}
                        true
                    }
                    93 | 99 => {
                        ghostty_host::titles::select(w,0);
                        true
                    }
                    96 | 102 => {
                        if n==102 {
                            let file=cx.global::<fonts::SettingsStore>().0.as_ref().unwrap().terminal_config().unwrap();
                            // Deliberately start more slowly than two probe ticks.
                            let delayed = CWD_COMMAND.replace("pwd -P", "/bin/sleep 0.8; pwd -P");
                            std::fs::write(file,format!("{delayed}window-new-tab-position = end\ntab-inherit-working-directory = false\nwindow-inherit-font-size = false\nfont-size = 15\nworking-directory = \"{}\"\n",configured.display())).unwrap();
                            s.terminal_config(false,cx);
                            if s.notice!="已重新载入终端配置"{return false;}
                        }
                        s.new_window(true,w,cx);
                        true
                    }
                    _ => false,
                }
            })
            .unwrap_or(false)
        });
        if !ok || projects::windows(cx).len() != 1 {
            eprintln!("Ordinary failed step={n} peers={}", peers.len());
            cx.quit()
        }
    }
}
impl Workbench {
    pub(super) fn close_tab_action(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() || self.git.writing {
            return;
        }
        if self.mode == Mode::Ordinary {
            self.request_native_tabs(page_close::Scope::Single, w, cx);
        } else {
            let slot = self
                .pages
                .selected
                .map_or(usize::from(self.tools.visible), |i| i + 2);
            self.request_pages(slot, page_close::Scope::Single, w, cx);
        }
    }
    fn native_targets(
        scope: page_close::Scope,
        ids: &[WindowId],
        current: WindowId,
    ) -> Vec<WindowId> {
        let Some(index) = ids.iter().position(|&id| id == current) else {
            return vec![];
        };
        ids.iter()
            .enumerate()
            .filter_map(|(i, &id)| {
                match scope {
                    page_close::Scope::Single => i == index,
                    page_close::Scope::Others => i != index,
                    page_close::Scope::Right => i > index,
                }
                .then_some(id)
            })
            .collect()
    }
    pub(super) fn request_native_tabs(
        &mut self,
        scope: page_close::Scope,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !ghostty_host::titles::quick_host(w) {
            self.request_target_tab(scope, w.window_handle().window_id(), w, cx);
        }
    }
    pub(super) fn poll_tab_style(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.sync_undo_menu(w, cx);
        let (action, index, color) = ghostty_host::titles::tab_style(w, self.shells[0].zoom);
        self.pages.tab_color = color;
        if let Some(title) = ghostty_host::titles::take_inline_title(w) {
            self.shells[0].set_tab_title(&title);
            cx.notify();
        }
        if action == 0 || self.modal.is_some() {
            return;
        }
        if action == 5 {
            if self.shells[0].zoom {
                self.split(splits::Operation::Zoom, w, cx);
            }
            return;
        }
        let ids = Self::group_ids(false, w, cx);
        let Some(&target) = ids.get(index) else {
            return;
        };
        let scope = match action {
            1 => page_close::Scope::Single,
            2 => page_close::Scope::Others,
            3 => page_close::Scope::Right,
            4 => {
                if target == w.window_handle().window_id() {
                    self.change_title(true, w, cx);
                } else if let Some(h) = projects::all_windows(cx)
                    .into_iter()
                    .find(|h| h.window_id() == target)
                {
                    let _ = h.update(cx, |s, w, cx| {
                        if s.mode == Mode::Ordinary && s.modal.is_none() {
                            w.activate_window();
                            s.change_title(true, w, cx);
                        }
                    });
                }
                return;
            }
            _ => return,
        };
        self.request_target_tab(scope, target, w, cx);
    }
    fn request_target_tab(
        &mut self,
        scope: page_close::Scope,
        target: WindowId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = Self::group_ids(false, w, cx);
        if self.mode == Mode::Ordinary
            && self.modal.is_none()
            && !Self::native_targets(scope, &ids, target).is_empty()
        {
            self.open_modal(Modal::NativeTabs(scope, ids, target), w, cx);
        }
    }
    pub(super) fn finish_native_tabs(
        &mut self,
        scope: page_close::Scope,
        ids: Vec<WindowId>,
        target: WindowId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(Op::Escape, w, cx);
        if self.mode != Mode::Ordinary || Self::group_ids(false, w, cx) != ids {
            return;
        }
        let mut targets = Self::native_targets(scope, &ids, target);
        let close_self = targets.contains(&w.window_handle().window_id());
        targets.retain(|id| *id != w.window_handle().window_id());
        let peers = projects::all_windows(cx)
            .into_iter()
            .filter(|h| targets.contains(&h.window_id()))
            .collect::<Vec<_>>();
        if peers.len() != targets.len()
            || !peers.iter().all(|h| {
                h.read(cx)
                    .is_ok_and(|s| s.mode == Mode::Ordinary && s.modal.is_none())
            })
        {
            return;
        }
        if !undo::confirmed(self, w, cx) {
            let kind = undo::Close::tabs(scope, ids.len());
            let focus = (scope != page_close::Scope::Single).then_some(target);
            undo::capture(self, w, cx, &peers, close_self, kind, focus);
        }
        for h in peers {
            let _ = h.update(cx, |s, w, cx| s.close_authorized(w, cx));
        }
        if close_self {
            self.close_authorized(w, cx);
        }
    }
    pub(super) fn group_ids(all: bool, w: &Window, cx: &App) -> Vec<WindowId> {
        let mut ids: Vec<_> = if all {
            projects::all_windows(cx)
                .iter()
                .map(|h| h.window_id())
                .collect()
        } else {
            w.tabbed_windows()
                .unwrap_or_default()
                .iter()
                .map(|t| t.id)
                .collect()
        };
        if !ids.contains(&w.window_handle().window_id()) {
            ids.push(w.window_handle().window_id())
        }
        if all {
            ids.sort()
        }
        ids
    }
    pub(super) fn request_close(&mut self, all: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some()
            || self.git.writing
            || self.tools.config_pending
            || self.guard_edit(
                if all {
                    Intent::CloseAll
                } else {
                    Intent::CloseWindow
                },
                w,
                cx,
            )
        {
            return;
        }
        if !all && ghostty_host::titles::quick_host(w) {
            ghostty_host::titles::quick_present(w, false);
            cx.defer(menu::refresh);
            return;
        }
        let ids = Self::group_ids(all, w, cx);
        let running = self.running_tabs(&ids, w, cx);
        if !running.is_empty() {
            self.open_modal(Modal::CloseGroup { all, ids, running }, w, cx)
        } else {
            self.finish_close(all, ids, w, cx)
        }
    }
    pub(super) fn finish_close(
        &mut self,
        all: bool,
        ids: Vec<WindowId>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() {
            self.act(Op::Escape, w, cx)
        }
        if ids != Self::group_ids(all, w, cx)
            || self.tools.config_pending
            || self.git.writing
            || self.guard_edit(
                if all {
                    Intent::CloseAll
                } else {
                    Intent::CloseWindow
                },
                w,
                cx,
            )
        {
            return;
        }
        let peers = projects::all_windows(cx)
            .into_iter()
            .filter(|h| {
                h.window_id() != w.window_handle().window_id() && ids.contains(&h.window_id())
            })
            .collect::<Vec<_>>();
        if peers.len() + 1 != ids.len() {
            return;
        }
        for h in &peers {
            let Ok(v) = h.read(cx) else { return };
            if v.unsaved()
                || v.source.composing()
                || v.editor.saving
                || v.tools.config_pending
                || v.modal.is_some()
                || v.git.writing
            {
                let _ = h.update(cx, |s, w, cx| {
                    w.activate_window();
                    if s.modal.is_none() && !s.git.writing && !s.tools.config_pending && all {
                        s.guard_edit(Intent::CloseAll, w, cx);
                    }
                });
                return;
            }
        }
        if let Some(current) = self.take_window_undo() {
            if all || !current || !peers.is_empty() || !undo::park_launch(self, w, cx) {
                return;
            }
        } else if !undo::confirmed(self, w, cx) {
            let kind = if all {
                undo::Close::All
            } else {
                undo::Close::Window
            };
            undo::capture(self, w, cx, &peers, true, kind, None);
        }
        for h in peers {
            let _ = h.update(cx, |s, w, cx| s.close_authorized(w, cx));
        }
        self.close_authorized(w, cx)
    }
}

impl Workbench {
    // Retain tab order for Review. Checking a busy flag alone would let a
    // cancelled task's replacement inherit the original close decision.
    pub(super) fn running_tabs(
        &self,
        ids: &[WindowId],
        w: &Window,
        cx: &App,
    ) -> Vec<(WindowId, projects::quit::Activity)> {
        use projects::quit::Activity;
        let handles = projects::all_windows(cx);
        ids.iter()
            .copied()
            .filter_map(|id| {
                let state = if id == w.window_handle().window_id() {
                    Activity::read(self)
                } else {
                    Activity::read(
                        handles
                            .iter()
                            .find(|h| h.window_id() == id)?
                            .read(cx)
                            .ok()?,
                    )
                };
                state.busy().then_some((id, state))
            })
            .collect()
    }
    pub(super) fn poll_window_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        use ghostty_host::titles::{self, EditChoice};
        let overview = match &self.modal {
            Some(Modal::CloseGroup {
                all: false,
                running,
                ..
            }) => running.len() > 1,
            Some(Modal::CloseGroup { .. } | Modal::Close | Modal::ReviewTab(_)) => false,
            _ => return false,
        };
        let Some(choice) = titles::edit_choice(w) else {
            return false;
        };
        let action = match choice {
            EditChoice::Cancel => Op::Escape,
            EditChoice::Save if overview => Op::ReviewWindows,
            EditChoice::Save | EditChoice::Discard => Op::Confirm,
        };
        self.act(action, w, cx);
        true
    }
    pub(super) fn review_tabs(
        &mut self,
        ids: Vec<WindowId>,
        running: Vec<(WindowId, projects::quit::Activity)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(Op::Escape, w, cx);
        if self.mode != Mode::Ordinary || Self::group_ids(false, w, cx) != ids {
            return;
        }
        let queue = self
            .running_tabs(&ids, w, cx)
            .into_iter()
            .filter_map(|(id, _)| {
                running
                    .iter()
                    .any(|(original, _)| *original == id)
                    .then_some(id)
            })
            .collect();
        self.next_review(queue, w, cx)
    }
    pub(super) fn next_review(
        &mut self,
        mut queue: Vec<WindowId>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = Self::group_ids(false, w, cx);
        queue.retain(|id| current.contains(id));
        let Some((&id, rest)) = queue.split_first() else {
            return;
        };
        let prompt = Modal::ReviewTab(rest.to_vec());
        if id == w.window_handle().window_id() {
            self.open_modal(prompt, w, cx);
        } else if let Some(h) = projects::all_windows(cx)
            .into_iter()
            .find(|h| h.window_id() == id)
        {
            let _ = h.update(cx, |s, w, cx| {
                if s.mode == Mode::Ordinary && s.modal.is_none() {
                    w.activate_window();
                    s.open_modal(prompt, w, cx);
                }
            });
        }
    }
}

pub(super) enum Initial {
    Reopen(
        std::rc::Rc<splits::restore::RetainedDeck>,
        u8,
        Bounds<Pixels>,
    ),
    Untracked(Option<ghostty_host::ChildShell>),
    Child(ghostty_host::ChildShell),
    Restore(workbench_services::workspace::ordinary::Tab, Bounds<Pixels>),
    Moved(std::rc::Rc<ghostty_host::transfer::Transfer>, Point<Pixels>),
    Input(String),
    Script(ghostty_host::scripting::Request),
}
pub(super) fn open(
    session: Session,
    initial: Option<Initial>,
    engine: Engine,
    parent: Option<isize>,
    cx: &mut App,
) -> impl Future<Output = gpui::Result<WindowHandle<Workbench>>> + use<> {
    open_window(session, initial, engine, parent, false, cx)
}

fn open_window(
    session: Session,
    initial: Option<Initial>,
    engine: Engine,
    parent: Option<isize>,
    from_native: bool,
    cx: &mut App,
) -> impl Future<Output = gpui::Result<WindowHandle<Workbench>>> + use<> {
    let bounds = match &initial {
        Some(Initial::Restore(_, b)) => *b,
        Some(Initial::Reopen(_, _, bounds)) => *bounds,
        _ => Bounds::centered(None, size(px(840.), px(530.)), cx),
    };
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(220.), px(120.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Shell".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |w, cx| {
            let parent = ghostty_host::titles::window_preferences::prepare(w, parent);
            if let Some(id) = parent {
                w.defer(cx, move |w, _| ghostty_host::titles::join(w, id))
            }
            let position = match &initial {
                Some(Initial::Moved(_, point)) => Some(*point),
                _ => None,
            };
            let recipe = match &initial {
                None => Some(None),
                Some(Initial::Child(shell)) => Some(Some(shell.clone())),
                _ => None,
            };
            let initial = match initial {
                Some(Initial::Untracked(child)) => child.map(Initial::Child),
                Some(Initial::Reopen(deck, color, bounds)) => {
                    return cx.new(|cx| {
                        let first = Initial::Moved(deck.first(), bounds.origin);
                        let mut view =
                            Workbench::new(w, cx, session, engine, Mode::Ordinary, Some(first));
                        ghostty_host::titles::restored_color(w, color);
                        if !deck.attach(&mut view, w, cx) {
                            log::warn!("无法恢复已关闭的终端分屏");
                            w.on_next_frame(|w, _| w.remove_window());
                        }
                        view
                    });
                }
                Some(Initial::Restore(tab, _)) => {
                    return cx.new(|cx| {
                        let mut view = Workbench::new(w, cx, session, engine, Mode::Ordinary, None);
                        view.restore_tab(tab, w, cx);
                        view
                    });
                }
                initial => initial,
            };
            let view = cx.new(|cx| Workbench::new(w, cx, session, engine, Mode::Ordinary, initial));
            if let Some(options) = recipe {
                let (root, source) =
                    view.read_with(cx, |s, _| (s.session.root.clone(), s.engine.clone()));
                undo::opened(root, source, w, parent, options, from_native, cx);
            }
            if parent.is_none() {
                let weak = view.downgrade();
                w.on_next_frame(move |w, cx| {
                    if let Some(view) = weak.upgrade() {
                        let s = view.read(cx);
                        ghostty_host::titles::default_size(w, &s.shells[s.active], true);
                        if let Some(pos) = position {
                            ghostty_host::transfer::position(w, pos);
                        } else {
                            ghostty_host::titles::window_preferences::place(w);
                            ghostty_host::fullscreen::initial(w, from_native);
                        }
                    }
                });
            }
            view
        },
    )
}

pub(super) fn install(engine: Engine, cx: &mut App) {
    let launcher = engine.clone();
    cx.on_action(move |_: &menu::OpenProject, cx| launcher::open(launcher.clone(), None, cx));
    cx.on_action(move |_: &menu::NewWindow, cx| {
        let Some(home) = std::env::home_dir() else {
            return;
        };
        standalone(&engine, home, cx);
    });
}
pub(super) fn standalone(engine: &Engine, home: PathBuf, cx: &mut App) {
    open_shell(engine, home, None, true, cx)
}
pub(super) fn initial(engine: &Engine, home: PathBuf, cx: &mut App) {
    open_shell(engine, home, None, false, cx)
}
pub(super) fn install_dock(engine: &Engine, home: PathBuf, cx: &mut App) {
    let win = engine.downgrade();
    let dir = home.clone();
    cx.on_action(move |_: &menu::DockWindow, cx| {
        if let Some(engine) = win.upgrade() {
            standalone(&engine, dir.clone(), cx);
        }
    });
    let add = |engine: ghostty_host::WeakEngine, home: PathBuf| {
        move |cx: &mut App| {
            let Some(engine) = engine.upgrade() else {
                return;
            };
            let home = home.clone();
            cx.defer(move |cx| open_menu_tab(&engine, home, cx));
        }
    };
    let dock = add(engine.downgrade(), home.clone());
    let menu = add(engine.downgrade(), home);
    cx.on_action(move |_: &menu::DockTab, cx| dock(cx));
    // A window's NewPage handler consumes the action first. This fallback
    // also works while the launcher is frontmost or no windows are open.
    cx.on_action(move |_: &menu::NewPage, cx| menu(cx));
}
fn open_menu_tab(engine: &Engine, home: PathBuf, cx: &mut App) {
    match documents::parent(cx) {
        Ok(documents::TabTarget::Native(parent)) => open_shell(engine, home, parent, true, cx),
        Ok(documents::TabTarget::Project(h)) => {
            let _ = h.update(cx, |s, w, cx| {
                w.activate_window();
                s.open_page(false, w, cx);
            });
        }
        Err(()) => (),
    }
}
fn open_shell(
    engine: &Engine,
    home: PathBuf,
    parent: Option<isize>,
    user_action: bool,
    cx: &mut App,
) {
    let pending = match launch_shell(engine, home, parent, user_action, cx) {
        Ok(pending) => pending,
        Err(error) => {
            log::error!("打开终端目录失败 {error}");
            return;
        }
    };
    cx.spawn(async move |_| {
        if let Err(e) = pending.await {
            log::error!("新建窗口失败 {e}")
        }
    })
    .detach();
}

pub(super) fn configured_shell(
    engine: &Engine,
    home: PathBuf,
    parent: Option<isize>,
    cx: &mut App,
) -> std::io::Result<impl Future<Output = gpui::Result<WindowHandle<Workbench>>> + use<>> {
    // Cancelling the initial picker opens BASIC's initial terminal, just
    // like launching directly. Neither is an undoable New Window action.
    launch_shell(engine, home, parent, false, cx)
}
fn launch_shell(
    engine: &Engine,
    home: PathBuf,
    parent: Option<isize>,
    user_action: bool,
    cx: &mut App,
) -> std::io::Result<impl Future<Output = gpui::Result<WindowHandle<Workbench>>> + use<>> {
    let session = Session::open(Some(home.clone()), home, None)?;
    let shell = engine.for_directory(&session.root);
    let options = ghostty_host::ChildShell::configured(if parent.is_some() {
        ChildContext::Tab
    } else {
        ChildContext::Window
    });
    Ok(open(
        session,
        Some(if user_action {
            Initial::Child(options)
        } else {
            Initial::Untracked(Some(options))
        }),
        shell,
        parent,
        cx,
    ))
}
