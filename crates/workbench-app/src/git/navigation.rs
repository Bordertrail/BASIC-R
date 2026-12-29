use super::*;

pub(super) trait GitListElement: StatefulInteractiveElement {
    // AXPress may refer to an offscreen row. Dispatch the same command as
    // a click rather than synthesizing a mouse event at a clipped position.
    fn on_git_press(
        self,
        git: &Git,
        cx: &Context<Workbench>,
        action: impl Fn(&mut Workbench, &mut Window, &mut Context<Workbench>) + 'static,
    ) -> Self {
        let page = git.page;
        let repo = git.repo.as_ref().map(Arc::downgrade);
        let press = std::rc::Rc::new(cx.listener(move |s, _: &(), w, cx| {
            if s.modal.is_none()
                && s.git.visible
                && s.git.page == page
                && repo
                    .as_ref()
                    .zip(s.git.repo.as_ref())
                    .is_some_and(|(old, current)| old.as_ptr() == Arc::as_ptr(current))
            {
                action(s, w, cx);
            }
        }));
        self.on_a11y_action(AccessibleAction::Click, {
            let press = press.clone();
            move |_, w, cx| press(&(), w, cx)
        })
        .on_click(move |_, w, cx| press(&(), w, cx))
    }

    // The main ProjectGitList pages keep AX focus on the viewport. The
    // selection is independent, including when a filter owns focus.
    fn git_scroll_area(self, label: &'static str) -> Self {
        self.role(Role::ScrollView).aria_label(label)
    }
    fn git_scroll_row(self, label: impl Into<SharedString>, selected: bool) -> Self {
        self.role(Role::Button)
            .aria_label(label)
            .aria_selected(selected)
    }

    fn git_list(self, label: &'static str) -> Self {
        self.role(Role::List).aria_label(label)
    }
    fn git_row(self, label: impl Into<SharedString>, selected: bool) -> Self {
        let row = self.git_scroll_row(label, selected);
        if selected {
            row.aria_active_descendant()
        } else {
            row
        }
    }
}
impl<E: StatefulInteractiveElement> GitListElement for E {}

pub(super) enum Navigation {
    Select(usize),
    Open,
    Toggle(usize),
}
pub(super) fn navigate(
    event: &KeyDownEvent,
    count: usize,
    selected: Option<usize>,
) -> Option<Navigation> {
    list_key(event, count, selected, ghostty_host::macos_14_or_later())
}

// ProjectGitList uses onMoveCommand on Ventura and onKeyPress from Sonoma.
// Only the latter receives Home, End, Return and Space as list commands.
pub(super) fn list_key(
    event: &KeyDownEvent,
    count: usize,
    selected: Option<usize>,
    key_press: bool,
) -> Option<Navigation> {
    let m = event.keystroke.modifiers;
    if m.platform || m.control || m.alt || m.shift {
        return None;
    }
    let last = count.checked_sub(1)?;
    let selected = selected.filter(|&n| n < count);
    use Navigation::*;
    Some(match event.keystroke.key.as_str() {
        "up" => Select(selected.map_or(last, |i| i.saturating_sub(1))),
        "down" => Select(selected.map_or(0, |i| (i + 1).min(last))),
        "right" if !key_press && selected.is_some() => Open,
        "home" if key_press => Select(0),
        "end" if key_press => Select(last),
        "enter" if key_press && selected.is_some() && !event.is_held => Open,
        "space" if key_press && !event.is_held => Toggle(selected?),
        _ => return None,
    })
}
impl Workbench {
    // ProjectGitList draws the system ring around the scroll viewport.
    // Keep it out of the scrolled content and the rounded panel's clip.
    pub(super) fn git_list_viewport(&self, list: Stateful<Div>, w: &Window) -> Div {
        let focused =
            self.modal.is_none() && w.is_window_active() && self.git_list_focus.is_focused(w);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .relative()
            .child(list)
            .when(focused, |d| {
                let color = rgba(ghostty_host::keyboard_focus_color(chrome::dark()));
                d.child(gpui::deferred(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, w, _| {
                            w.paint_quad(gpui::quad(
                                bounds.dilate(px(3.)),
                                px(3.),
                                gpui::transparent_black(),
                                px(3.5),
                                color,
                                gpui::BorderStyle::Solid,
                            ));
                        },
                    )
                    .absolute()
                    .inset_0(),
                ))
            })
    }
    pub(crate) fn focus_git_list(&self, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.visible {
            self.git_list_focus.focus(w, cx);
        }
    }
    pub(super) fn git_list_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let g = &self.git;
        if !self.git_list_focus.is_focused(w) || self.modal.is_some() || g.writing {
            return;
        }
        let (count, selected) = match g.page {
            Page::History | Page::Stash => {
                let t = &g.timeline;
                if t.searching() {
                    return;
                }
                (t.data.entries.len(), t.selected)
            }
            Page::Worktrees => (
                g.trees.entries.len(),
                g.trees
                    .entries
                    .iter()
                    .position(|t| Some(&t.directory) == g.trees.selected.as_ref()),
            ),
            _ => return,
        };
        match navigate(event, count, selected) {
            Some(Navigation::Select(i)) => {
                if selected != Some(i) {
                    if g.page == Page::Worktrees {
                        self.select_worktree(i, cx)
                    } else {
                        self.select_revision(i, None, cx)
                    }
                }
            }
            Some(Navigation::Open) => self.git.split.detail = true,
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{KeyDownEvent, Navigation, list_key};
    use gpui::Keystroke;

    #[test]
    fn move_commands_and_key_presses_have_distinct_open_keys() {
        let run = |key, selected, held, key_press| {
            let event = KeyDownEvent {
                keystroke: Keystroke::parse(key).unwrap(),
                is_held: held,
                prefer_character_input: false,
            };
            list_key(&event, 3, selected, key_press)
        };
        for held in [false, true] {
            assert!(matches!(
                run("right", Some(1), held, false),
                Some(Navigation::Open)
            ));
            assert!(run("right", Some(1), held, true).is_none());
            for selected in [None, Some(3)] {
                assert!(run("right", selected, held, false).is_none());
            }
            for key in [
                "enter",
                "space",
                "home",
                "end",
                "left",
                "shift-right",
                "cmd-right",
            ] {
                assert!(run(key, Some(1), held, false).is_none());
            }
            for modern in [false, true] {
                assert!(matches!(
                    run("up", None, held, modern),
                    Some(Navigation::Select(2))
                ));
                assert!(matches!(
                    run("down", Some(2), held, modern),
                    Some(Navigation::Select(2))
                ));
            }
        }
    }

    #[test]
    fn list_repeats_move_without_triggering_an_action_twice() {
        let navigate =
            |event: &KeyDownEvent, count, selected| list_key(event, count, selected, true);
        let event = |key, is_held| KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held,
            prefer_character_input: false,
        };
        for count in [0usize, 1, 2, 149] {
            for selected in [None, Some(0), count.checked_sub(1), Some(count)] {
                for key in ["enter", "space"] {
                    assert!(navigate(&event(key, true), count, selected).is_none());
                    let pressed = navigate(&event(key, false), count, selected);
                    assert_eq!(pressed.is_some(), selected.is_some_and(|i| i < count));
                }
                for key in ["up", "down", "home", "end"] {
                    for held in [false, true] {
                        let result = navigate(&event(key, held), count, selected);
                        if count == 0 {
                            assert!(result.is_none());
                            continue;
                        }
                        let Some(Navigation::Select(next)) = result else {
                            panic!("{key}")
                        };
                        let index = selected.filter(|&i| i < count);
                        let expected = match key {
                            "home" => 0,
                            "end" => count - 1,
                            "up" => index.map_or(count - 1, |i| i.saturating_sub(1)),
                            _ => index.map_or(0, |i| (i + 1).min(count - 1)),
                        };
                        assert_eq!(next, expected);
                    }
                }
                for key in [
                    "cmd-up",
                    "alt-down",
                    "ctrl-end",
                    "shift-home",
                    "cmd-enter",
                    "shift-space",
                ] {
                    assert!(navigate(&event(key, false), count, selected).is_none());
                }
            }
        }
    }
}
