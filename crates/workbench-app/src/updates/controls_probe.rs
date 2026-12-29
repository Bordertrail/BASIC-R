//! Real GPUI controls and one-shot driver callbacks. No feed or transfer.
use super::*;
use std::ffi::CStr;

// (driver event, phase, control index, resulting callback token, snapshot)
type Case = (i32, Phase, usize, i32, Option<&'static CStr>);
const CASES: [Case; 10] = [
    (1, Permission, 0, 12, Some(c"update-permission")),
    (1, Permission, 1, 11, None),
    (2, Checking, 0, 12, Some(c"update-checking")),
    (3, Available, 0, 20, Some(c"update-offer")),
    (3, Available, 1, 22, None),
    (3, Available, 2, 21, None),
    (6, Download, 0, 22, Some(c"update-download")),
    (4, Current, 0, 23, Some(c"update-current")),
    (5, Failed, 0, 24, Some(c"update-error")),
    (5, Failed, 1, 25, None),
];
impl Workbench {
    pub(crate) fn update_control_ready(&self, n: u32, cx: &mut App) -> bool {
        let Some(step) = n.checked_sub(86) else {
            return true;
        };
        let control = (step < 40 && matches!(step % 4, 1 | 2)) || matches!(step, 47 | 50);
        if !control {
            return true;
        }
        if let Some(h) = popup(cx) {
            return h
                .read(cx)
                .is_ok_and(|p| p.epoch == cx.global::<Session>().epoch);
        }
        // A transient popover closes on loss of activation. Reopen only
        // when the same pending request has actually received that event.
        let state = cx.global_mut::<Session>();
        if state.lost_activation.take() == Some(state.epoch) && state.snapshot.phase != Idle {
            eprintln!(
                "Update popup reopen after resignation step={step} epoch={}",
                state.epoch
            );
            show(cx);
        }
        false
    }
    pub(crate) fn update_button_check(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let phase = |cx: &App| cx.global::<Session>().snapshot.phase;
        let event = |id, cx: &mut App| {
            driver::probe(cx, id);
            poll(cx);
        };
        if let Some(&(id, state, index, expected, label)) = CASES.get(step as usize / 4) {
            match step % 4 {
                0 => {
                    assert_eq!(phase(cx), Idle);
                    event(id, cx);
                    if state == Download {
                        event(9, cx);
                    }
                    assert_eq!(phase(cx), state);
                    show(cx);
                }
                1 | 2 => {
                    assert_eq!(phase(cx), state);
                    let host =
                        popup(cx).unwrap_or_else(|| panic!("Update popup missing at {step}"));
                    host.update(cx, |p, win, cx| {
                        assert_eq!(p.epoch, cx.global::<Session>().epoch);
                        assert_eq!(win.viewport_size().width, px(300.));
                        if step % 4 == 1 {
                            if let Some(label) = label {
                                crate::prepare_snapshot(win, cx);
                                self.engine.fixture_window(win, label);
                            }
                        } else {
                            crate::fixture::control_at("update-action", Some(index), win, cx);
                        }
                    })
                    .unwrap();
                }
                _ => {
                    assert!(popup(cx).is_none(), "Update popup not closed {step}");
                    assert_eq!(driver::probe(cx, 0), expected, "Update callback {step}");
                    if state == Failed && index == 1 {
                        assert_eq!(phase(cx), Failed);
                        respond(cx.global::<Session>().epoch, Decision::Dismiss, cx);
                    }
                    assert_eq!(phase(cx), Idle);
                }
            }
            return;
        }
        match step {
            40 => {
                event(3, cx);
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
            }
            41 | 44 => {
                self.toggle_palette(w, cx);
                assert!(self.modal == Some(Modal::Palette));
                assert_eq!(commands(cx).len(), 2);
            }
            42 => fixture::control_at("command-item", Some(0), w, cx),
            43 => {
                assert!(self.modal.is_none() && cx.global::<Session>().approved);
                assert_eq!(driver::probe(cx, 0), 21);
                event(6, cx);
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
            }
            45 => fixture::control_at("command-item", Some(1), w, cx),
            46 => {
                assert_eq!(phase(cx), Idle);
                assert_eq!(driver::probe(cx, 0), 22);
                assert!(self.modal.is_none() && !cx.global::<Session>().approved);
                event(1, cx);
                show(cx);
            }
            47 | 50 => {
                let key = if step == 47 { "escape" } else { "enter" };
                popup(cx)
                    .unwrap()
                    .update(cx, |_, win, cx| {
                        win.defer(cx, move |win, cx| {
                            win.refresh();
                            win.draw(cx).clear(cx);
                            win.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                        })
                    })
                    .unwrap();
            }
            48 => {
                assert_eq!(phase(cx), Idle);
                assert_eq!(driver::probe(cx, 0), 12);
            }
            49 => {
                event(1, cx);
                show(cx);
            }
            51 => {
                assert_eq!(phase(cx), Idle);
                assert_eq!(driver::probe(cx, 0), 11);
                assert!(popup(cx).is_none());
                eprintln!(
                    "Update controls=10 callbacks=true palette_mouse=true escape=true enter=true offline=true"
                );
                event(11, cx);
                assert_eq!(phase(cx), Installing);
                w.dispatch_action(Box::new(menu::CheckUpdates), cx);
            }
            54 => assert!(driver::restart_action(w, 2)),
            59 | 67 => {
                assert!(!cx.global::<Session>().asking_restart);
                assert_eq!(phase(cx), Installing);
                assert_eq!(driver::probe(cx, 0), 11);
                if step == 67 {
                    event(12, cx);
                    assert_eq!(commands(cx)[0].title, tr("重启以完成更新"));
                }
                w.dispatch_action(Box::new(menu::CheckUpdates), cx);
            }
            62 => assert!(driver::restart_action(w, 1)),
            70 => assert!(driver::restart_action(w, 0)),
            75 => {
                assert_eq!(phase(cx), Idle);
                assert_eq!(driver::probe(cx, 0), 12);
                assert!(!cx.global::<Session>().asking_restart);
                event(2, cx);
                w.dispatch_action(Box::new(menu::CheckUpdates), cx);
            }
            79 => {
                assert_eq!(phase(cx), Failed);
                assert_eq!(driver::probe(cx, 0), 13);
                respond(cx.global::<Session>().epoch, Decision::Dismiss, cx);
                eprintln!(
                    "Update restart escape=true later=true now=true once=true check_again=true"
                );
                cx.quit();
            }
            _ => (),
        }
    }
}
