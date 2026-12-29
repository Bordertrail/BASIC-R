//! Test the GPUI half of a press without delivering a native mouseDown.
//! AppKit can consume that part of the first click while activating a window.
use super::*;

fn activation_press(position: Point<Pixels>, w: &mut Window, cx: &mut App) {
    w.defer(cx, move |w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        // Native view dispatch can precede the platform's first_mouse flag.
        // In an inactive test window, exercise the unflagged path.
        let first_mouse = w.is_window_active();
        let result = w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                first_mouse,
                ..Default::default()
            }),
            cx,
        );
        assert!(
            result.propagate && !result.default_prevented,
            "terminal click was swallowed"
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    });
}

impl Workbench {
    pub(crate) fn split_press_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let deck = &self.shells[0];
        let left = &deck.panes[&0];
        let ready = |id| {
            deck.active == id
                && deck.panes[&id].view.focus_handle(cx).is_focused(w)
                && deck.panes[&id].fixture_local_responder()
        };
        let frame = deck.frame.get();
        let body =
            |frac: f32| frame.origin + point(frame.size.width * frac, frame.size.height * 0.56);
        match n {
            1 => left.view.focus_handle(cx).focus(w, cx),
            2 if ready(0) => return left.probe(c"左叶甲", c"", true),
            3 if left.probe(c"左叶甲", c"右叶乙", false) => {
                self.split(Operation::Add(Side::Right), w, cx);
            }
            4 if ready(1) && frame.size.width > px(100.) => {
                let pid = deck.fixture_pid();
                if pid <= 1 {
                    return false;
                }
                assert_ne!(pid, left.fixture_pid());
                eprintln!("M0 pid={pid}");
                eprintln!(
                    "Press route active={} frame={frame:?}",
                    w.is_window_active()
                );
                activation_press(body(0.25), w, cx);
            }
            5 => {
                eprintln!(
                    "Press route left={} active={} native={}",
                    ready(0),
                    deck.active,
                    left.ready()
                );
                left.view.focus_handle(cx).focus(w, cx);
            }
            6 if ready(0) => self.open_search_with(true, "左叶甲", w, cx),
            7 if self.search.search_counts()[1] == 2 => {
                let Some((start, _)) = self.find_bar.fixture_corner(false, false, cx) else {
                    return false;
                };
                crate::fixture::click(start, 1, w, cx);
            }
            8 => {
                let input =
                    self.search.view.focus_handle(cx).is_focused(w) && self.search.search_focused();
                eprintln!("Press route overlay={input}");
                activation_press(body(0.25), w, cx);
            }
            9 => {
                eprintln!("Press route body={} native={}", ready(0), left.ready());
                activation_press(body(0.75), w, cx);
            }
            10 => {
                eprintln!(
                    "Press route right={} active={} native={}",
                    ready(1),
                    deck.active,
                    deck.panes[&1].ready()
                );
                if !ready(1) {
                    self.close_authorized(w, cx);
                    return true;
                }
                return deck.probe(c"右叶乙", c"", true);
            }
            11 if deck.probe(c"右叶乙", c"左叶甲", false) => {
                let isolated = left.probe(c"左叶甲", c"右叶乙", false)
                    && self
                        .parked_counts(left, true, cx)
                        .is_some_and(|c| c[1] == 2);
                eprintln!("Press route isolated={isolated}");
                self.close_authorized(w, cx);
            }
            _ => return false,
        }
        true
    }
}
