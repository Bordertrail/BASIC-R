use super::*;
use ghostty_host::titles::{
    self,
    window_preferences::{self as preferences, Probe},
};
use std::io::Write;
use workbench_services::appearance::Choice;

struct FocusDelay(u32);
impl Global for FocusDelay {}

fn pane_frame(s: &Workbench, w: &mut Window, cx: &mut App) {
    s.shells[s.active].request_test_frame();
    // A covered AppKit window may not get a display-link tick.
    crate::request_fixture_frame(w, cx);
}

// Load the same application/configuration path as a manual reload, without
// touching the user's settings store. Each file lives for one synchronous
// load. Only process-local test typography is changed.
fn load(engine: &Engine, settings: &str, font: Choice, cx: &mut App) -> std::io::Result<bool> {
    let mut file = tempfile::NamedTempFile::new()?;
    writeln!(file, "{settings}")?;
    file.flush()?;
    cx.global_mut::<fonts::Typography>().0.0[1] = font;
    let message = fonts::reload_config(engine, file.path(), cx);
    if message != "已重新载入终端配置" {
        eprintln!("Style config failed {message}");
        return Ok(false);
    }
    Ok(true)
}

impl Workbench {
    pub(crate) fn style_check(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        let layout = std::env::var_os("WB_STYLE_LAYOUT").is_some()
            && std::env::var_os("WB_STYLE_TEST").is_none();
        if self.mode != Mode::EditTest || (!layout && std::env::var_os("WB_STYLE_TEST").is_none()) {
            return;
        }
        let delay = cx.try_global::<FocusDelay>().map_or(0, |d| d.0);
        let n = n.saturating_sub(delay);
        if !matches!(
            n,
            1..=7
                | 9..=15
                | 19
                | 27
                | 28
                | 30
                | 36
                | 44
                | 46
                | 55
                | 62
                | 71
                | 73
                | 79
                | 84
                | 90
                | 99
                | 101
                | 111
                | 112
                | 114
                | 116
                | 122
                | 130
        ) {
            return;
        }
        let peers = projects::all_windows(cx)
            .into_iter()
            .filter(|h| h.window_id() != w.window_handle().window_id())
            .collect::<Vec<_>>();
        let count = match n {
            1 | 19 | 36 | 62 | 90 | 130 => 0,
            55 | 111 | 112 | 114 | 116 => 2,
            _ => 1,
        };
        if peers.len() != count
            || !peers
                .iter()
                .all(|h| h.read(cx).is_ok_and(|s| s.mode == Mode::Ordinary))
        {
            eprintln!(
                "Window style step={n} expected={count} actual={}",
                peers.len()
            );
            cx.quit();
            return;
        }
        let settings = match n {
            1 => Some(
                "window-position-x = 74\nwindow-position-y = 55\nmacos-titlebar-style = native\nwindow-title-font-family = Menlo\n",
            ),
            // Creation-only settings must stay unchanged in the first window.
            6 => Some(
                "window-position-x = 1\nwindow-position-y = 2\nmacos-titlebar-style = hidden\nwindow-title-font-family = Menlo\n",
            ),
            10 | 130 => Some(""),
            19 => Some(
                "window-position-x = 32767\nwindow-position-y = -32768\nwindow-width = 75\nwindow-height = 20\nbackground = 1d3751\nmacos-titlebar-style = transparent\n",
            ),
            28 => Some(
                "background = 1d3751\nbackground-blur = macos-glass-regular\nmacos-titlebar-style = transparent\n",
            ),
            36 => Some("window-position-x = 49\nmacos-titlebar-style = hidden\n"),
            62 => Some("window-decoration = none\nmacos-titlebar-style = tabs\n"),
            90 => Some(
                "window-decoration = auto\nmacos-titlebar-style = tabs\nwindow-title-font-family = Menlo\n",
            ),
            _ => None,
        };
        if let Some(settings) = settings {
            if n == 1
                && (!w.is_action_available(&ShowFiles, cx)
                    || !w.is_action_available(&ShowGit, cx)
                    || !w.is_action_available(&menu::SearchProject, cx))
            {
                eprintln!("Window style missing project menu");
                cx.quit();
                return;
            }
            let font = if n == 6 {
                Choice {
                    family: Some("Helvetica".into()),
                    size: Some(18),
                }
            } else {
                Choice::default()
            };
            let result = load(&self.engine, settings, font, cx);
            let expected_font = matches!(n, 1 | 90).then_some("Menlo");
            let effective =
                preferences::fallback_family(w, &cx.global::<fonts::Typography>().0.0[1]);
            if !matches!(result, Ok(true))
                || preferences::decorations_enabled() == (n == 62)
                || effective.as_deref() != expected_font
            {
                eprintln!("Window style reload step={n} result={result:?} font={effective:?}");
                cx.quit();
                return;
            }
            if n == 130 {
                if layout {
                    eprintln!(
                        "Window layout position=true font=true native=true transparent=true hidden=true disabled=true tabs=true cleared=true foreground=untested"
                    );
                } else {
                    eprintln!(
                        "Window styles position=true font=true native=true transparent=true hidden=true disabled=true tabs=true cleared=true"
                    );
                }
                w.remove_window();
            } else if count == 0 {
                self.new_window(false, w, cx);
            } else if matches!(n, 6 | 10)
                && peers[0]
                    .update(cx, |s, w, cx| s.change_title(true, w, cx))
                    .is_err()
            {
                eprintln!("Window style rename sheet unavailable step={n}");
                cx.quit();
            }
            return;
        }
        let mut indices = Vec::new();
        let valid = peers.iter().all(|h| {
            h.update(cx, |s, w, cx| {
                let index = titles::tab_index(w);
                indices.push(index);
                let test = match n {
                    5 => Some(Probe::Native),
                    9 => Some(Probe::Override),
                    15 => Some(Probe::Cleared),
                    27 => Some(Probe::Transparent),
                    30 => Some(Probe::Glass),
                    55 if indices.len() == 1 => Some(Probe::Cascade),
                    44 | 55 => Some(Probe::Hidden),
                    71 | 84 => Some(Probe::Borderless),
                    99 | 122 => Some(Probe::Tabs),
                    111 | 114 => Some(Probe::Grouped),
                    _ => None,
                };
                let pane = &s.shells[s.active];
                if n == 2 {
                    if !layout {
                        cx.activate(true);
                        w.activate_window();
                    }
                    pane.view.focus_handle(cx).focus(w, cx);
                    w.refresh();
                    pane.request_test_frame();
                    return true;
                }
                if matches!(n, 3..=5) {
                    let actions = [
                        w.is_action_available(&SaveDocument, cx),
                        w.is_action_available(&ShowFiles, cx),
                        w.is_action_available(&ShowGit, cx),
                        w.is_action_available(&menu::SearchProject, cx),
                        w.is_action_available(&menu::HideFind, cx),
                    ];
                    if actions.iter().any(|v| *v) || (!layout && !titles::test_terminal_menu(pane, n - 1)) {
                        eprintln!(
                            "Window style menus step={n} actions={actions:?} active={} focused={}",
                            w.is_window_active(),
                            pane.view.focus_handle(cx).is_focused(w)
                        );
                        return false;
                    }
                }
                if n == 12 {
                    s.open_search(true, w, cx);
                    w.refresh();
                    pane_frame(s,w,cx);
                    return true;
                }
                if matches!(n,13|14) {
                    let available=w.is_action_available(&menu::HideFind, cx);
                    let visible=n==13;
                    let exact=s.search_terminal==visible.then_some(true);
                    if !exact || available!=visible {
                        eprintln!("Window find waiting step={n} search={:?} menu={available} active={} delay={delay}",s.search_terminal,w.is_window_active());
                        if delay>=24{return false;}
                        cx.set_global(FocusDelay(delay+1));
                        pane_frame(s,w,cx);
                        return true;
                    }
                    if visible {
                        // Dispatch exactly once. Availability for the next
                        // assertion comes from GPUI's next rendered action tree.
                        w.dispatch_action(Box::new(menu::HideFind), cx);
                        pane_frame(s,w,cx);
                    } else {
                        eprintln!("Window find shown=true hidden=true menu_updated=true");
                    }
                    return true;
                }
                if matches!(n, 111 | 114)
                    && titles::selected_terminal(w) != (index == if n == 111 { 2 } else { 1 })
                {
                    eprintln!("Window style wrong selected tab step={n} index={index}");
                    return false;
                }
                // Exercise the native rename sheet twice. A blank title
                // releases the custom override and follows the shell again.
                const LABEL: &std::ffi::CStr = c"项目标题 · 预览";
                if matches!(n, 7 | 11) {
                    return pane.fixture_title(true, if n == 7 { LABEL } else { c"" });
                }
                if matches!(n, 9 | 15) {
                    let expected = (n == 9).then(|| LABEL.to_str().unwrap());
                    if pane.titles.custom_tab() != expected
                        || w.window_title() != pane.titles.display(true, "Shell")
                    {
                        eprintln!("Window style title override mismatch step={n}");
                        return false;
                    }
                }
                if let Some(check) = test
                    && !preferences::test_window(w, pane, check)
                {
                    eprintln!("Window style step={n} check={check:?} index={index} failed");
                    return false;
                }
                let label = match n {
                    5 => Some(c"style-native"),
                    27 => Some(c"style-transparent"),
                    44 => Some(c"style-hidden"),
                    71 => Some(c"style-borderless"),
                    111 if index == 2 => Some(c"style-tabs"),
                    _ => None,
                };
                if let Some(label) = label
                    && std::env::var_os("WB_SCREENSHOTS").is_some()
                {
                    crate::prepare_snapshot(w, cx);
                    s.engine.fixture_screenshot(pane, label);
                }
                match n {
                    15 | 30 | 55 | 84 | 122 => s.close_authorized(w, cx),
                    46 | 73 | 101 => s.new_window(true, w, cx),
                    79 => return preferences::dismiss_disabled_tabs_alert(w),
                    112 if index == 2 => titles::select(w, 0),
                    116 if index == 1 => s.close_authorized(w, cx),
                    _ => (),
                }
                true
            })
            .unwrap_or(false)
        });
        indices.sort_unstable();
        let expected: &[isize] = match n {
            55 => &[0, 0],
            111 | 112 | 114 | 116 => &[1, 2],
            _ => &[0],
        };
        if !valid || indices != expected {
            eprintln!("Window style step={n} indices={indices:?} valid={valid}");
            cx.quit();
        }
    }
}
