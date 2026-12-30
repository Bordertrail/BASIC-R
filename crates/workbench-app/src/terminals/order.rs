use super::*;
use std::time::Instant;
type Frame = Bounds<Pixels>;
type Frames = Vec<(usize, Frame)>;

fn target(at: Point<Pixels>, frames: &[(usize, Frame)]) -> Option<usize> {
    frames.iter().find_map(|(id, f)| {
        (at.x >= f.left() - px(2.)
            && at.x < f.right() + px(2.)
            && at.y >= f.top() - px(5.)
            && at.y < f.bottom() + px(5.))
        .then_some(*id)
    })
}
fn slot(frames: &[(usize, Frame)], id: usize) -> Option<Frame> {
    frames.iter().find_map(|(k, f)| (*k == id).then_some(*f))
}
fn shift(frames: &[(usize, Frame)], id: usize, source: usize, to: Option<usize>) -> Pixels {
    let (Some(a), Some(b), Some(tab)) = (
        slot(frames, source),
        to.and_then(|i| slot(frames, i)),
        slot(frames, id),
    ) else {
        return px(0.);
    };
    let distance = a.size.width + px(4.);
    let x = tab.center().x;
    if a.center().x < x && x <= b.center().x {
        -distance
    } else if b.center().x <= x && x < a.center().x {
        distance
    } else {
        px(0.)
    }
}
pub(super) fn indices(tabs: &[TerminalTab], source: usize, dest: usize) -> Option<(usize, usize)> {
    let at = |id| tabs.iter().position(|t| t.id == id);
    if source == dest {
        return None;
    }
    Some((at(source)?, at(dest)?))
}

// SwiftUI .easeOut over 150 ms, cubic Bézier (0,0) (0.58,1).
pub(crate) fn ease_out(progress: f32) -> f32 {
    ease(progress, 0.)
}
pub(crate) fn ease_in_out(progress: f32) -> f32 {
    ease(progress, 0.42)
}
fn ease(progress: f32, x1: f32) -> f32 {
    if progress >= 1. {
        return 1.;
    }
    if progress <= 0. {
        return 0.;
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let u = (lo + hi) * 0.5;
        if u * u * (1.74 - 0.74 * u) + 3. * x1 * u * (1. - u) * (1. - u) < progress {
            lo = u
        } else {
            hi = u
        }
    }
    let u = (lo + hi) * 0.5;
    u * u * (3. - 2. * u)
}
fn progress(start: Instant) -> f32 {
    ease_out(start.elapsed().as_secs_f32() / 0.15)
}

// The ordered model changes on mouse-up. Translate the new layout back to
// each tab's actual visual position for the first frame, then ease to zero.
pub(super) struct Settle {
    start: Instant,
    offsets: Vec<(usize, Point<Pixels>)>,
}
fn destination(frames: &[(usize, Frame)], source: usize, to: Option<usize>) -> Pixels {
    let Some(a) = slot(frames, source) else {
        return px(0.);
    };
    let Some(b) = to.and_then(|v| slot(frames, v)) else {
        return px(0.);
    };
    if a.left() < b.left() {
        b.right() - a.right()
    } else {
        b.left() - a.left()
    }
}
impl Settle {
    fn after(d: &Drag, cx: &App) -> Option<Self> {
        let delta = d.delta?;
        if cx.reduce_motion() {
            return None;
        }
        let offsets = d
            .frames
            .iter()
            .map(|&(i, _)| {
                let offset = if i == d.id {
                    point(delta - destination(&d.frames, d.id, d.to), px(-2.))
                } else {
                    point(d.offset(i, cx) - shift(&d.frames, i, d.id, d.to), px(0.))
                };
                (i, offset)
            })
            .collect();
        Some(Self {
            start: Instant::now(),
            offsets,
        })
    }
    pub(super) fn fraction(&self) -> f32 {
        progress(self.start)
    }
    pub(super) fn offset(&self, id: usize, f: f32) -> Point<Pixels> {
        if f >= 1. {
            return Point::default();
        }
        self.offsets
            .iter()
            .find(|(i, _)| *i == id)
            .map_or(Point::default(), |(_, p)| {
                point(p.x * (1. - f), p.y * (1. - f))
            })
    }
}

pub(super) struct Drag {
    id: usize,
    start: Point<Pixels>,
    delta: Option<Pixels>,
    frames: Frames,
    to: Option<usize>,
    previous: Vec<(usize, Pixels)>,
    changed: Instant,
}
impl Drag {
    pub(super) fn fraction(&self) -> f32 {
        progress(self.changed)
    }
    pub(super) fn offset(&self, id: usize, cx: &App) -> Pixels {
        let end = shift(&self.frames, id, self.id, self.to);
        let f = self.fraction();
        if cx.reduce_motion() || f >= 1. {
            return end;
        }
        let initial = self
            .previous
            .iter()
            .find(|v| v.0 == id)
            .map_or(px(0.), |v| v.1);
        initial + (end - initial) * f
    }
    pub(super) fn lifted(&self, id: usize) -> bool {
        self.id == id && self.delta.is_some()
    }
    fn update(&mut self, at: Point<Pixels>, cx: &App) {
        let diff = at - self.start;
        if self.delta.is_none() && f32::from(diff.x).hypot(f32::from(diff.y)) < 4. {
            return;
        }
        self.delta = Some(diff.x);
        let next = target(at, &self.frames);
        if next != self.to {
            self.previous = self
                .frames
                .iter()
                .map(|(i, _)| (*i, self.offset(*i, cx)))
                .collect();
            self.to = next;
            self.changed = Instant::now();
        }
    }
}

impl Workbench {
    pub(super) fn start_tab_drag(
        &mut self,
        id: usize,
        start: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let scroll = &self.terminals.scroll;
        let frames = self
            .terminals
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let mut frame = scroll.bounds_for_item(i)?;
                frame.origin += scroll.offset();
                Some((t.id, frame))
            })
            .collect();
        self.terminals.settle = None;
        self.terminals.drag = Some(Drag {
            id,
            start,
            delta: None,
            frames,
            to: None,
            previous: vec![],
            changed: Instant::now(),
        });
        cx.notify();
    }
    fn finish_tab_drag(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.button != MouseButton::Left {
            return;
        }
        let Some(mut d) = self.terminals.drag.take() else {
            return;
        };
        d.update(e.position, cx);
        self.terminals.settle = Settle::after(&d, cx);
        if d.delta.is_none() {
            if let Some(i) = self.terminals.tabs.iter().position(|tab| tab.id == d.id) {
                self.act(Op::Tab(i), w, cx);
            }
        } else if let Some(to) = d.to {
            self.reorder_terminal(d.id, to, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }
    pub(crate) fn drag_terminal(&self, layout: Div, cx: &Context<Self>) -> Div {
        let mut layout = layout
            .capture_any_mouse_up(cx.listener(Self::finish_tab_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_tab_drag));
        let Some(d) = &self.terminals.drag else {
            return layout;
        };
        let mut overlay = div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button != Some(MouseButton::Left) {
                    if let Some(mut d) = s.terminals.drag.take() {
                        d.to = None;
                        s.terminals.settle = Settle::after(&d, cx);
                    }
                } else if let Some(d) = &mut s.terminals.drag {
                    d.update(e.position, cx);
                }
                cx.notify();
            }));
        if let Some(dx) = d.delta
            && let Some(f) = slot(&d.frames, d.id)
            && let Some(i) = self.terminals.tabs.iter().position(|v| v.id == d.id)
        {
            let t = &self.terminals.tabs[i];
            let (title, _) = self
                .terminals
                .labels
                .title(t, self.shells[i].titles.custom());
            overlay = overlay.child(
                div()
                    .absolute()
                    .top(f.top() - px(if cx.reduce_motion() { 0. } else { 2. }))
                    .left(f.left() + dx)
                    .w(f.size.width)
                    .h(f.size.height)
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .px(px(9.))
                    .rounded(px(6.))
                    .bg(theme::surface(0x242831))
                    .border_1()
                    .border_color(rgb(super::project_accent()))
                    .map(|d| fonts::apply(d, cx, 0))
                    .text_color(theme::foreground(if self.active == i { INK } else { DIM }))
                    .child(if t.codex {
                        chrome::icon(
                            "chevron.left.forwardslash.chevron.right",
                            self.git_added(),
                            12,
                        )
                    } else {
                        chrome::icon("terminal", ghostty_host::system_accent(), 12)
                    })
                    .child(title)
                    .when(d.id != 0, |v| {
                        v.child(
                            div()
                                .ml(px(1.))
                                .flex()
                                .size(px(16.))
                                .items_center()
                                .justify_center()
                                .child(chrome::icon("xmark", chrome::muted(), 9)),
                        )
                    }),
            );
        }
        layout = layout.child(overlay);
        layout
    }
    pub(crate) fn cancel_tab_drag(&mut self) -> bool {
        self.terminals.settle = None;
        self.terminals.drag.take().is_some()
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(crate) fn probe_tab_drag(&self, w: &mut Window, cx: &mut App) -> bool {
        if !cfg!(debug_assertions) {
            return false;
        }
        let scroll = &self.terminals.scroll;
        let (Some(first), Some(last)) = (scroll.bounds_for_item(0), scroll.bounds_for_item(2))
        else {
            return false;
        };
        let start = last.center() + scroll.offset() - point(px(8.), px(0.));
        let end = first.center() + scroll.offset();
        eprintln!("Terminal drag {start:?} to {end:?}");
        w.defer(cx, move |w, cx| {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: start,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: start,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.refresh();
            w.draw(cx).clear(cx);
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            w.refresh();
            w.draw(cx).clear(cx);
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: end,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        });
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn frame(x: f32, width: f32) -> Frame {
        Bounds::new(point(px(x), px(0.)), size(px(width), px(26.)))
    }
    #[::core::prelude::v1::test]
    fn settling_uses_the_new_slot_and_swift_easing() {
        let frames = [
            (0, frame(0., 88.)),
            (1, frame(92., 120.)),
            (2, frame(216., 110.)),
        ];
        assert_eq!(destination(&frames, 2, Some(0)), px(-216.));
        assert_eq!(destination(&frames, 0, Some(2)), px(238.));
        assert_eq!(destination(&frames, 0, None), px(0.));
        assert_eq!(ease_out(0.), 0.);
        assert!((ease_out(0.5) - 0.68464).abs() < 0.001);
        assert_eq!(ease_out(1.2), 1.);
        let animation = Settle {
            start: Instant::now(),
            offsets: vec![(2, point(px(30.), px(-2.)))],
        };
        assert_eq!(animation.offset(2, 0.), point(px(30.), px(-2.)));
        assert_eq!(animation.offset(2, 1.), Point::default());
    }
    #[::core::prelude::v1::test]
    fn displacement() {
        let frames = [
            (0, frame(0., 88.)),
            (1, frame(92., 120.)),
            (2, frame(216., 110.)),
        ];
        for (id, source, to, expected) in [
            (1, 0, Some(2), -92.),
            (2, 0, Some(2), -92.),
            (0, 2, Some(0), 114.),
            (2, 0, Some(1), 0.),
            (1, 0, None, 0.),
            (0, 0, Some(2), 0.),
        ] {
            assert_eq!(shift(&frames, id, source, to), px(expected));
        }
    }
    #[::core::prelude::v1::test]
    fn move_primary() {
        let tabs = [0, 3, 7].map(|id| TerminalTab {
            id,
            ..Default::default()
        });
        for (source, dest, expected) in [(0, 7, [3, 7, 0]), (7, 0, [7, 0, 3])] {
            let (from, to) = indices(&tabs, source, dest).unwrap();
            let mut copy = tabs.to_vec();
            let moved = copy.remove(from);
            copy.insert(to, moved);
            assert_eq!(copy.iter().map(|v| v.id).collect::<Vec<_>>(), expected);
        }
        assert_eq!(indices(&tabs, 7, 7), None);
        assert_eq!(indices(&tabs, 2, 7), None);
    }
    #[::core::prelude::v1::test]
    fn drag_restore() -> std::io::Result<()> {
        use workbench_services::workspace::{BrowserState, Store};
        let frames = [(0, frame(-40., 88.)), (1, frame(52., 120.))];
        let to = target(point(px(100.), px(10.)), &frames).unwrap();
        assert_eq!(target(point(px(100.), px(80.)), &frames), None);
        let mut tabs = [0, 1, 2]
            .map(|id| TerminalTab {
                id,
                directory: if id == 2 { "/demo/docs" } else { "/demo" }.into(),
                codex: id != 2,
                note: (id == 1).then(|| "跨项目重排后保留完整的备注👩🏽‍💻".into()),
                session: (id != 2).then(|| format!("12345678-1234-4234-8234-12345678901{id}")),
            })
            .to_vec();
        let original = tabs.clone();
        let (from, to) = indices(&tabs, 0, to).unwrap();
        let tab = tabs.remove(from);
        tabs.insert(to, tab);
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let store = Store::new(root.join("settings"));
        store.save_browser(
            &root,
            BrowserState {
                terminals: tabs,
                terminal: 0,
                ..Default::default()
            },
        )?;
        let saved = store.browser(&root)?;
        assert_eq!(saved.terminal, 0);
        for (v, i) in saved.terminals.iter().zip([1, 0, 2]) {
            assert_eq!(v.id, i);
            assert_eq!(v.session, original[i].session);
            assert_eq!(v.note, original[i].note);
            assert_eq!(v.directory, original[i].directory);
        }
        assert_eq!(saved.terminals.len(), 3);
        Ok(())
    }
}
