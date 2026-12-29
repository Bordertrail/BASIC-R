use super::*;
use std::cell::RefCell;

struct Sample {
    target: FocusHandle,
    position: u8,
    pane: Option<Bounds<Pixels>>,
    label: Option<Bounds<Pixels>>,
}
thread_local! {static ACTIVE:RefCell<Option<Sample>>=const{RefCell::new(None)};}

pub(super) fn measure(surface: Div, badge: Div, focus: FocusHandle, pos: u8) -> (Div, Div) {
    let record = move |frames: &[Bounds<Pixels>], label: bool| {
        ACTIVE.with_borrow_mut(|sample| {
            if let Some(s) = sample
                && s.target == focus
                && pos == s.position
            {
                if label {
                    s.label = frames.first().copied();
                } else {
                    s.pane = frames.first().copied();
                }
            }
        });
    };
    let pane = record.clone();
    (
        surface.on_children_prepainted(move |b, _, _| pane(&b, false)),
        badge.on_children_prepainted(move |b, _, _| record(&b, true)),
    )
}

impl Workbench {
    pub(crate) fn resize_positions(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        let names = [
            ("center", c"resize-center"),
            ("top-left", c"resize-top-left"),
            ("top-center", c"resize-top-center"),
            ("top-right", c"resize-top-right"),
            ("bottom-left", c"resize-bottom-left"),
            ("bottom-center", c"resize-bottom-center"),
            ("bottom-right", c"resize-bottom-right"),
        ];
        let Some(&(name, label)) = names.get(n as usize / 6) else {
            if n == 42 {
                let file = cx
                    .global::<fonts::SettingsStore>()
                    .0
                    .as_ref()
                    .unwrap()
                    .terminal_config()
                    .unwrap();
                std::fs::write(file, "resize-overlay = never\n").unwrap();
                self.terminal_config(false, cx);
                self.layout.top = 0.52;
                cx.notify();
                request_fixture_frame(w, cx);
            } else if n == 46 {
                assert!(self.deck().unwrap().resize_overlay().is_none());
                assert!(self.badges.sizes.is_empty());
                eprintln!("Resize positions=7 measured=true never=true");
                w.remove_window();
            }
            return;
        };
        let pos = (n / 6) as u8;
        match n % 6 {
            0 => {
                let file = cx
                    .global::<fonts::SettingsStore>()
                    .0
                    .as_ref()
                    .unwrap()
                    .terminal_config()
                    .unwrap();
                let mode = if pos.is_multiple_of(2) {
                    "always"
                } else {
                    "after-first"
                };
                std::fs::write(file,format!("resize-overlay = {mode}\nresize-overlay-position = {name}\nresize-overlay-duration = 2s\n")).unwrap();
                self.terminal_config(false, cx);
                assert_eq!(self.engine.config_errors().0, 0);
                ACTIVE.set(Some(Sample {
                    target: self.deck().unwrap().view.focus_handle(cx),
                    position: pos,
                    pane: None,
                    label: None,
                }));
            }
            1 => self.layout.top = if pos.is_multiple_of(2) { 0.45 } else { 0.57 },
            4 => {
                let deck = self.deck().unwrap();
                let overlay = deck
                    .resize_overlay()
                    .unwrap_or_else(|| panic!("Missing overlay: {name}"));
                let [cols, rows, _, _] = deck.metrics();
                assert_eq!(
                    (overlay.position, overlay.columns, overlay.rows),
                    (pos, cols, rows)
                );
                let sample = ACTIVE.take().unwrap();
                let outer = sample.pane.expect("terminal frame");
                let inner = sample.label.expect("resize label");
                let x = match pos {
                    1 | 4 => 0.,
                    3 | 6 => 1.,
                    _ => 0.5,
                };
                let y = match pos {
                    0 => 0.5,
                    1..=3 => 0.,
                    _ => 1.,
                };
                let dx = (outer.origin.x + (outer.size.width - inner.size.width) * x
                    - inner.origin.x)
                    .abs();
                let dy = (outer.origin.y + (outer.size.height - inner.size.height) * y
                    - inner.origin.y)
                    .abs();
                eprintln!(
                    "Resize position={name} outer={outer:?} inner={inner:?} dx={dx:?} dy={dy:?}"
                );
                assert!(
                    inner.size.width > px(30.)
                        && inner.size.height > px(14.)
                        && dx <= px(1.)
                        && dy <= px(1.)
                );
                prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(deck, label);
            }
            _ => {}
        }
        cx.notify();
        request_fixture_frame(w, cx);
    }
}
