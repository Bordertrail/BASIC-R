use super::*;
use std::path::Path;

pub(super) fn configure(s: &Workbench, stage: u32, cx: &mut App) -> bool {
    let root = &s.session.root;
    let (path, size) = match stage {
        1 => (root.clone(), "40%,80%"),
        26 => {
            let directory = root.join("第二个分屏");
            std::fs::create_dir(&directory).unwrap();
            (directory, "40%,80%")
        }
        _ => (root.join(".git"), "60%,65%"),
    };
    let file = root.join("quick-test.conf");
    std::fs::write(
        &file,
        format!(
            "keybind = global:ctrl+cmd+backquote=toggle_quick_terminal\n\
             keybind = ctrl+cmd+f12=toggle_quick_terminal\n\
             quick-terminal-autohide = false\n\
             quick-terminal-position = right\n\
             quick-terminal-size = {size}\n\
             window-save-state = always\n\
             window-inherit-working-directory = false\n\
             split-inherit-working-directory = false\n\
             env = GHOSTTY_QUICK_TERMINAL=ordinary-test\n\
             env = WB_QUICK_BASE=kept\n\
             input = raw:ordinary-input\\n\n\
             working-directory = \"{}\"\n",
            path.display()
        ),
    )
    .unwrap();
    if s.engine
        .update_style(&Default::default(), None, Some(&file))
        .is_none()
    {
        return false;
    }
    refresh_policy(titles::save_terminal_windows(), cx);
    cx.global::<QuickWindow>().restore
}

pub(super) fn verified(p: &Pane, expected: &Path) -> bool {
    let path = std::ffi::CString::new(expected.as_os_str().as_encoded_bytes()).unwrap();
    let valid = !p.exited()
        && p.probe(c"QUICK-ENV", c"unexpected", false)
        && p.probe(&path, c"pwd: ", false)
        && p.restore_directory().as_deref() == Some(expected);
    eprintln!(
        "Quick child environment_pwd={valid} expected={expected:?} restored={:?}",
        p.restore_directory()
    );
    valid
}

pub(super) fn check(project: &Workbench, step: u32, parent: &Window, cx: &mut App) -> bool {
    let root = &project.session.root;
    match step {
        26 if !configure(project, step, cx) => return false,
        36 => {
            if !ghostty_host::fixture_quick_resize(false) {
                return false;
            }
            save_before_quit(cx);
            if !cx.global::<QuickWindow>().saved {
                return false;
            }
        }
        41 => {
            if projects::all_windows(cx).len() != 1 {
                return false;
            }
            let expected_size = titles::quick_size();
            // Drop the controller and its cache, then use only the file for
            // restoration. Change the configured size and default directory.
            cx.set_global(QuickWindow {
                expected_size,
                ..Default::default()
            });
            ghostty_host::restore_quick_screens(Default::default());
            if !configure(project, step, cx) || titles::quick_size() == expected_size {
                return false;
            }
            show(project.engine.clone(), root.clone(), cx);
            return true;
        }
        61 => refresh_policy(false, cx),
        68 => {
            let store = cx.global::<fonts::SettingsStore>().0.as_ref().unwrap();
            let valid = projects::all_windows(cx).len() == 1
                && store.load_quick_terminal().unwrap().is_none()
                && store.load_windows().unwrap().is_empty()
                && project.shells[0].probe(c"", c"QTERM", false);
            eprintln!("Quick restored split_focus_zoom={valid} separate={valid} cleared={valid}");
            if valid {
                // Reuse the same configuration without reloading it. Surface
                // overrides must not replace the next ordinary shell's data.
                ordinary::standalone(&project.engine, root.clone(), cx);
            }
            return valid;
        }
        76 => {
            return projects::all_windows(cx)
                .into_iter()
                .find(|h| h.window_id() != parent.window_handle().window_id())
                .is_some_and(|h| {
                    h.update(cx, |s, w, cx| {
                        if s.mode != Mode::Ordinary || titles::quick_host(w) {
                            return false;
                        }
                        let p = &s.shells[0];
                        eprintln!("M0 pid={}", p.fixture_pid());
                        let valid = !p.exited() && p.probe(c"ORDINARY-ENV", c"QUICK-ENV", false);
                        eprintln!("Quick ordinary_env={valid} ordinary_input={valid}");
                        s.close_tab_action(w, cx);
                        if s.modal.is_some() {
                            s.act(Op::Confirm, w, cx);
                        }
                        valid
                    })
                    .unwrap_or(false)
                });
        }
        82 => {
            return projects::all_windows(cx).len() == 1
                && project.shells[0].probe(c"", c"ORDINARY-ENV", false);
        }
        26 | 30 | 34 | 49 | 53 | 56 | 59 => {}
        _ => return true,
    }
    let Some(h) = cx.global::<QuickWindow>().window else {
        return false;
    };
    h.update(cx, |s, w, cx| {
        let p = &s.shells[0];
        eprintln!(
            "Quick restore step={step} split={} primary={} zoom={} visible={}",
            p.multiple(),
            p.primary(),
            p.zoom,
            titles::quick_visible()
        );
        if !titles::quick_host(w) || !titles::quick_visible() {
            return false;
        }
        match step {
            26 => {
                p.view.focus_handle(cx).focus(w, cx);
                s.split(
                    splits::Operation::Add(workbench_core::split::Side::Right),
                    w,
                    cx,
                );
                crate::request_fixture_frame(w, cx);
                s.shells[0].multiple()
            }
            30 => p.multiple() && !p.primary() && p.probe(c"QTERM-2", c"unexpected", true),
            34 => {
                if !verified(p, &root.join("第二个分屏")) {
                    return false;
                }
                s.shells[0].set_tab_title("快速恢复 🌱");
                s.split(splits::Operation::Zoom, w, cx);
                crate::request_fixture_frame(w, cx);
                s.shells[0].zoom && ghostty_host::fixture_quick_resize(true)
            }
            36 | 61 => {
                // A quick terminal has no close-tab command. Recreate its controller
                // only for this restoration test, after checking it rejects that action.
                if w.is_action_available(&menu::CloseTab, cx) {
                    return false;
                }
                s.close_tab_action(w, cx);
                if s.modal.is_some() {
                    return false;
                }
                s.close_authorized(w, cx);
                true
            }
            49 => {
                for leaf in p.leaves() {
                    eprintln!("M0 pid={}", leaf.fixture_pid());
                }
                p.multiple()
                    && !p.primary()
                    && p.zoom
                    && p.titles.custom_tab() == Some("快速恢复 🌱")
                    && titles::quick_size() == cx.global::<QuickWindow>().expected_size
                    && ghostty_host::fixture_quick_resize(false)
                    && p.probe(c"", c"QTERM", false)
                    && p.probe(c"RESTORED-R", c"unexpected", true)
            }
            53 => {
                if !verified(p, &root.join("第二个分屏")) {
                    return false;
                }
                s.split(splits::Operation::Zoom, w, cx);
                s.split(splits::Operation::Cycle(true), w, cx);
                crate::request_fixture_frame(w, cx);
                true
            }
            56 => p.primary() && !p.zoom && p.probe(c"RESTORED-L", c"unexpected", true),
            59 => verified(p, root),
            _ => false,
        }
    })
    .unwrap_or(false)
}
