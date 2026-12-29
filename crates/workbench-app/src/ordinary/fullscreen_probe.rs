use super::*;
use ghostty_host::fullscreen::{self, Mode as Full};
impl Workbench {
    // Use the global fixture step before removing the nine alert steps.
    // Never dispatch menu actions to another window, nor repeat a toggle
    // while waiting for a Spaces transition.
    pub(crate) fn wait_for_terminal_window(
        &self,
        step: u32,
        attempt: u32,
        parent: &Window,
        cx: &mut App,
    ) -> bool {
        let style = matches!(step, 3..=5) && std::env::var_os("WB_STYLE_TEST").is_some();
        let full = matches!(step, 5 | 8 | 11 | 15 | 29 | 34 | 39 | 45 | 64 | 84)
            && std::env::var_os("WB_FULLSCREEN_TEST").is_some();
        let drop_test =
            matches!(step, 5 | 32 | 36 | 37 | 41) && std::env::var_os("WB_DROP_TEST").is_some();
        if !style && !full && !drop_test {
            return false;
        }
        let Some(h) = projects::all_windows(cx)
            .into_iter()
            .find(|h| h.window_id() != parent.window_handle().window_id())
        else {
            return true;
        };
        h.update(cx,|s,w,cx|{
            let pane=&s.shells[s.active];
            let key=w.is_window_active();
            if drop_test {
                let responder = pane.fixture_key_target_ready();
                let target = step == 5 || (pane.multiple() && pane.primary() == (step != 32));
                if key && target && responder && pane.ready() {
                    return false;
                }
                if attempt.is_multiple_of(20) {
                    eprintln!("Terminal drop pending step={step} attempt={attempt} key={key} responder={responder} target={target} primary={}",pane.primary());
                }
                if !key && attempt==10 {
                    cx.activate(true);
                    w.activate_window();
                }
                if attempt.is_multiple_of(5) {
                    pane.request_test_frame();
                    crate::request_fixture_frame(w,cx);
                }
                return true;
            }
            let focus=ghostty_host::titles::test_terminal_menu(pane,1);
            let native=w.is_fullscreen();
            let state=!(full&&matches!(step,64|84))||native==(step==64);
            if key&&focus&&state{return false;}
            if attempt.is_multiple_of(20) {
                eprintln!("Window pending step={step} attempt={attempt} key={key} responder={focus} native={native} state={state}");
            }
            if !key && !parent.is_window_active() && attempt==10 {
                // The app can resign active as a native Space closes. Only
                // retry activation for this isolated test window, once.
                cx.activate(true);
                w.activate_window();
            } else if !key && parent.is_window_active() && attempt.is_multiple_of(10) {
                w.activate_window();
            }
            if !focus && key && attempt==0 {
                pane.view.focus_handle(cx).focus(w,cx);
            }
            if attempt.is_multiple_of(5){
                pane.request_test_frame();
                crate::request_fixture_frame(w,cx);
            }
            true
        }).unwrap_or(true)
    }
    pub(crate) fn fullscreen_check(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        if n == 1 {
            let file = cx
                .global::<fonts::SettingsStore>()
                .0
                .as_ref()
                .unwrap()
                .terminal_config()
                .unwrap();
            std::fs::write(file,"fullscreen = non-native-visible-menu\nmacos-non-native-fullscreen = padded-notch\n").unwrap();
            self.terminal_config(false, cx);
            assert_eq!(self.notice, "已重新载入终端配置");
            self.new_window(false, w, cx);
            return;
        }
        // Exercise the same parent selection as Dock and Finder services.
        // A blocked tab must not silently create another standalone shell.
        if n == 20 {
            if documents::parent(cx).is_ok() {
                eprintln!("Fullscreen allowed an unsupported native tab");
                cx.quit();
            }
            return;
        }
        if n == 24 {
            let dismissed = projects::all_windows(cx)
                .into_iter()
                .find(|h| h.window_id() != w.window_handle().window_id())
                .and_then(|h| {
                    h.update(cx, |_, w, _| {
                        ghostty_host::titles::window_preferences::dismiss_disabled_tabs_alert(w)
                    })
                    .ok()
                })
                .unwrap_or(false);
            if !dismissed {
                cx.quit();
            }
            return;
        }
        if (20..29).contains(&n) {
            return;
        }
        let n = if n >= 29 { n - 9 } else { n };
        if n == 80 {
            if projects::all_windows(cx).len() == 1 {
                eprintln!(
                    "Fullscreen visible=true padded=true non_native=true native=true restore=true"
                );
            }
            w.remove_window();
            return;
        }
        if !matches!(n, 5 | 8 | 11 | 15 | 20 | 25 | 30 | 36 | 55 | 75) {
            return;
        }
        let Some(h) = projects::all_windows(cx)
            .into_iter()
            .find(|h| h.window_id() != w.window_handle().window_id())
        else {
            eprintln!("Fullscreen no terminal window at {n}");
            cx.quit();
            return;
        };
        let valid = h
            .update(cx, |s, w, cx| {
                let expected = match n {
                    5 => Some(Full::VisibleMenu),
                    11 => Some(Full::PaddedNotch),
                    20 | 30 => Some(Full::NonNative),
                    55 => Some(Full::Native),
                    _ => None,
                };
                let mut frame = [0.; 4];
                let mode = fullscreen::saved(w, &mut frame);
                let checked = fullscreen::test(w, &s.shells[s.active], expected);
                if !checked
                    || mode != expected
                    || (fullscreen::blocks_tabs(w) && (frame[2] < 220. || frame[3] < 120.))
                {
                    eprintln!("Fullscreen check failed step={n} mode={mode:?} frame={frame:?}");
                    return false;
                }
                match n {
                    5 | 11 | 20 | 30 | 55 => fullscreen::toggle(w, "toggle_fullscreen"),
                    8 => w.dispatch_action(Box::new(ToggleFull), cx),
                    15 => {
                        if !s.host_binding("toggle_fullscreen:non-native", w, cx) {
                            return false;
                        }
                    }
                    25 => fullscreen::toggle(w, "toggle_fullscreen:non-native"),
                    36 => fullscreen::toggle(w, "toggle_fullscreen:native"),
                    75 => s.close_authorized(w, cx),
                    _ => unreachable!(),
                }
                true
            })
            .unwrap_or(false);
        if !valid {
            cx.quit();
        }
    }
}
