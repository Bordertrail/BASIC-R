use super::*;
use ghostty_host::key_state::Keys;
mod attention;
mod help;
mod link;
#[cfg(debug_assertions)]
mod positions;
#[cfg(debug_assertions)]
mod probe;
#[derive(Default)]
pub(super) struct Badges {
    keys: Vec<(FocusHandle, Entity<Badge>)>,
    progress: Vec<(FocusHandle, Entity<ProgressBar>)>,
    attention: attention::Effects,
    sizes: Vec<(FocusHandle, ghostty_host::resize_overlay::Overlay)>,
    status: Vec<(FocusHandle, ghostty_host::status::Status)>,
    links: Vec<(FocusHandle, Entity<link::Banner>)>,
}
struct Badge {
    keys: Keys,
    top: bool,
    generation: u64,
    pending: bool,
    help: Option<WindowHandle<help::Help>>,
    anchor: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    height: std::rc::Rc<std::cell::Cell<Pixels>>,
    appeared: Instant,
    paused: f32,
    leaving: Option<Instant>,
    settling: Option<(Instant, Pixels)>,
    drag: Option<(Pixels, Pixels)>,
}
fn terminal_error(surface: Div, pane: &Pane, renderer: bool) -> Div {
    let [ink, _, _] = pane.overlay_colors();
    let message = if renderer {
        "The renderer has failed. This is usually due to exhausting available GPU memory. Please free up available resources."
    } else {
        "The terminal failed to initialize. Please check the logs for more information. This is usually a bug."
    };
    surface.child(
        div()
            .control_id(if renderer {
                "renderer-error"
            } else {
                "terminal-error"
            })
            .role(Role::Alert)
            .aria_label(message)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.))
            .gap(px(8.))
            .bg(rgb(pane.surface_background()))
            .text_color(rgb(ink))
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .child(chrome::icon("workbench.icon", 0, 124))
            .child(
                div()
                    .max_w(px(350.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_size(px(22.)).child(tr("出了点问题。😭")))
                    .child(message),
            ),
    )
}
fn exit_banner(exit: ghostty_host::status::Exit, colors: [u32; 3]) -> impl IntoElement {
    let [ink, background, red] = colors;
    let base = TextStyle {
        color: rgb(ink).into(),
        ..Default::default()
    };
    let (message, runs) = if let Some(ms) = exit.early_ms {
        let duration = ghostty_host::status::exit_duration(ms);
        let monospace = TextStyle {
            font_family: "Menlo".into(),
            font_weight: FontWeight::BOLD,
            ..base.clone()
        };
        let start = "Process exited after ";
        let end = ". Press any key to close the terminal.";
        (
            format!("{start}{duration}{end}"),
            vec![
                base.to_run(start.len()),
                monospace.to_run(duration.len()),
                base.to_run(end.len()),
            ],
        )
    } else {
        let message = "Process exited. Press any key to close the terminal.";
        (message.to_owned(), vec![base.to_run(message.len())])
    };
    div()
        .id("terminal-exit")
        .role(Role::Status)
        .aria_label(message.clone())
        .w_full()
        .px(px(8.))
        .py(px(4.))
        .text_center()
        .truncate()
        .text_size(px((exit.cell_height as f32 * 0.8).clamp(1., 30.)))
        .bg(if exit.error {
            rgb(red).opacity(0.5)
        } else {
            rgb(background)
        })
        .hover(|d| d.opacity(0.))
        .child(StyledText::new(message).with_runs(runs))
}

impl Workbench {
    pub(super) fn sync_badges(&mut self, cx: &mut Context<Self>) {
        for p in self.inspector_panes() {
            p.view.set_background(rgb(p.surface_background()), cx);
        }
        self.sync_link_banners(cx);
        let status = self
            .inspector_panes()
            .filter_map(|p| {
                let status = p.status();
                (status.unhealthy || status.exit.is_some())
                    .then(|| (p.view.focus_handle(cx), status))
            })
            .collect::<Vec<_>>();
        if status != self.badges.status {
            self.badges.status = status;
            cx.notify();
        }
        let sizes = self
            .inspector_panes()
            .filter_map(|p| p.resize_overlay().map(|o| (p.view.focus_handle(cx), o)))
            .collect::<Vec<_>>();
        if sizes != self.badges.sizes {
            self.badges.sizes = sizes;
            cx.notify();
        }
        let bells = self
            .inspector_panes()
            .filter(|p| p.bell().border())
            .map(|p| p.view.focus_handle(cx))
            .collect::<Vec<_>>();
        self.badges.attention.sync(bells, cx);
        let reports = self
            .inspector_panes()
            .filter_map(|p| p.progress().map(|r| (p.view.focus_handle(cx), r)))
            .collect::<Vec<_>>();
        let count = self.badges.progress.len();
        self.badges
            .progress
            .retain(|(focus, _)| reports.iter().any(|(f, _)| f == focus));
        if count != self.badges.progress.len() {
            cx.notify();
        }
        for (focus, report) in reports {
            if let Some((_, bar)) = self.badges.progress.iter().find(|v| v.0 == focus) {
                if bar.read(cx).report != report {
                    bar.update(cx, |s, cx| {
                        s.update(report);
                        cx.notify();
                    });
                }
            } else {
                self.badges.progress.push((
                    focus,
                    cx.new(|_| ProgressBar {
                        report,
                        start: Instant::now(),
                        from: report.percent.unwrap_or(0) as f32 / 100.,
                    }),
                ));
                cx.notify();
            }
        }
        let active = self
            .inspector_panes()
            .filter_map(|p| p.keys().map(|k| (p.view.focus_handle(cx), k)))
            .collect::<Vec<_>>();
        let count = self.badges.keys.len();
        self.badges.keys.retain(|(f, badge)| {
            if active.iter().any(|v| v.0 == *f) {
                return true;
            }
            if cx.reduce_motion() {
                return false;
            }
            if let Some(start) = badge.read(cx).leaving {
                return start.elapsed() < Duration::from_millis(400);
            }
            badge.update(cx, |s, cx| {
                s.close_help(cx);
                s.leaving = Some(Instant::now());
                s.drag = None;
                cx.notify();
            });
            true
        });
        if count != self.badges.keys.len() {
            cx.notify();
        }
        for (focus, keys) in active {
            if let Some((_, badge)) = self.badges.keys.iter().find(|v| v.0 == focus) {
                let current = badge.read(cx);
                if current.keys != keys || current.leaving.is_some() || current.help.is_some() {
                    badge.update(cx, |s, cx| {
                        if s.keys != keys || s.leaving.is_some() {
                            s.leaving = None;
                            s.appeared = Instant::now();
                            s.keys = keys;
                            cx.notify();
                        }
                        s.poll_help(cx);
                    });
                }
                continue;
            }
            let entity = cx.new(|cx| Badge::new(keys, cx));
            self.badges.keys.push((focus, entity));
            cx.notify();
        }
    }
    pub(super) fn key_badge(&self, surface: Div, pane: &Pane, cx: &App) -> Div {
        let focus = pane.view.focus_handle(cx);
        if pane.initialization_failed() {
            return terminal_error(surface, pane, false);
        }
        let status = self
            .badges
            .status
            .iter()
            .find(|(f, _)| *f == focus)
            .map(|v| &v.1);
        if status.is_some_and(|s| s.unhealthy) {
            return terminal_error(surface, pane, true);
        }
        let exit = status.and_then(|s| s.exit);
        let link = self
            .badges
            .links
            .iter()
            .find(|(f, _)| *f == focus)
            .map(|(_, b)| b.clone());
        let surface = surface.when(link.is_some() || exit.is_some(), |d| {
            d.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .children(link)
                    .when_some(exit, |d, exit| {
                        d.child(exit_banner(exit, pane.overlay_colors()))
                    }),
            )
        });
        let surface = if let Some((_, size)) = self.badges.sizes.iter().find(|(f, _)| *f == focus) {
            let pos = size.position;
            let [ink, background, _] = pane.overlay_colors();
            let badge = div();
            #[cfg(debug_assertions)]
            let (surface, badge) = positions::measure(surface, badge, focus.clone(), pos);
            surface.child(
                badge
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .when(pos == 0, |d| d.justify_center())
                    .when(pos >= 4, |d| d.justify_end())
                    .when(matches!(pos, 0 | 2 | 5), |d| d.items_center())
                    .when(matches!(pos, 1 | 4), |d| d.items_start())
                    .when(matches!(pos, 3 | 6), |d| d.items_end())
                    .child(
                        div()
                            .p(px(5.))
                            .rounded(px(4.))
                            .shadow_sm()
                            .bg(rgb(background))
                            .text_color(rgb(ink))
                            .font_family(".SystemUIFont")
                            .text_size(px(13.))
                            .whitespace_nowrap()
                            .truncate()
                            .child(format!("{} ⨯ {}", size.columns, size.rows)),
                    ),
            )
        } else {
            surface
        };
        let surface = self.badges.attention.decorate(surface, &focus);
        let surface = match self.badges.progress.iter().find(|(f, _)| *f == focus) {
            Some((_, bar)) => surface.child(bar.clone()),
            None => surface,
        };
        match self.badges.keys.iter().find(|(f, _)| *f == focus) {
            Some((_, badge)) => surface.child(badge.clone()),
            None => surface,
        }
    }
}
impl Badge {
    fn new(keys: Keys, cx: &mut Context<Self>) -> Self {
        cx.on_release(|s, cx| s.close_help(cx)).detach();
        Self {
            keys,
            top: false,
            drag: None,
            settling: None,
            appeared: Instant::now(),
            leaving: None,
            paused: 0.,
            pending: false,
            generation: 0,
            help: None,
            anchor: Default::default(),
            height: Default::default(),
        }
    }
    fn align(top: bool, dy: Pixels) -> bool {
        if top { dy <= px(50.) } else { dy < px(-50.) }
    }
    fn release(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.button != MouseButton::Left {
            return;
        }
        if let Some((start, _)) = self.drag.take() {
            let dy = e.position.y - start;
            if dy.abs() < px(5.) {
                self.toggle_help(w, cx);
            } else {
                self.close_help(cx);
                let top = Self::align(self.top, dy);
                let travel =
                    (self.height.get() - self.anchor.get().size.height - px(16.)).max(px(0.));
                let offset = if self.top == top {
                    dy
                } else if top {
                    dy + travel
                } else {
                    dy - travel
                };
                self.top = top;
                self.settling = (!cx.reduce_motion()).then(|| (Instant::now(), offset));
            }
            cx.notify();
            cx.stop_propagation();
        }
    }
    fn dot(t: f32, i: u8) -> f32 {
        0.65 + 0.35 * ((t + i as f32 / 3.) * std::f32::consts::TAU).sin()
    }
    // SwiftUI spring(response: 0.3, dampingFraction: 0.8).
    fn spring(elapsed: f32) -> f32 {
        if elapsed >= 0.4 {
            return 1.;
        }
        let t = elapsed * std::f32::consts::TAU / 0.3;
        1. - (-0.8 * t).exp() * ((0.6 * t).cos() + 4. / 3. * (0.6 * t).sin())
    }
}
impl Render for Badge {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let default_dark = theme::current().is_none() && chrome::dark();
        let material = if default_dark {
            rgb(0x27292c)
        } else {
            theme::surface(PANEL)
        };
        let secondary = if default_dark {
            0x888c92
        } else {
            chrome::muted()
        };
        // SurfaceView uses strokeBorder, which draws inside the padding.
        let mut pill = div()
            .id("terminal-keys")
            .role(Role::Button)
            .aria_label(if self.keys.tables.is_empty() {
                tr("按键序列")
            } else {
                tr("键位表")
            })
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(11.))
            .py(px(5.))
            .rounded_full()
            .border_1()
            .border_color(theme::foreground(INK).opacity(0.15))
            .bg(material)
            .shadow_md()
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .line_height(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .when(self.leaving.is_none(), |d| {
                d.occlude().cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, e: &MouseDownEvent, _, cx| {
                        s.drag = Some((e.position.y, px(0.)));
                        s.settling = None;
                        s.paused = s.appeared.elapsed().as_secs_f32();
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
            });
        if !self.keys.tables.is_empty() {
            let mut tables =
                div().flex().items_center().gap(px(5.)).child(
                    div().flex().items_center().w(px(20.)).h(px(16.)).child(
                        chrome::icon("keyboard.badge.ellipsis", secondary, 13).size(px(21.)),
                    ),
                );
            for (i, table) in self.keys.tables.iter().enumerate() {
                if i != 0 {
                    tables = tables.child(chrome::icon("chevron.right", chrome::muted(), 10));
                }
                tables = tables.child(table.clone());
            }
            pill = pill.child(tables);
            if !self.keys.sequence.is_empty() {
                pill = pill.child(div().w(px(1.)).h(px(14.)).bg(theme::rule()));
            }
        }
        let animate = !cx.reduce_motion();
        let mut moving = false;
        if !self.keys.sequence.is_empty() {
            let mut sequence = div().flex().items_center().gap(px(4.));
            for key in &self.keys.sequence {
                sequence = sequence.child(
                    div()
                        .px(px(4.5))
                        .py(px(1.5))
                        .rounded(px(4.))
                        .text_size(px(12.))
                        .line_height(px(15.))
                        .bg(if default_dark {
                            rgb(0x1e1e1e)
                        } else {
                            theme::surface(BG)
                        })
                        .border(px(0.5))
                        .border_color(theme::foreground(INK).opacity(0.15))
                        .child(key.clone()),
                );
            }
            let t = if self.drag.is_some() {
                self.paused
            } else {
                self.appeared.elapsed().as_secs_f32()
            };
            moving = animate && self.drag.is_none();
            let dots = div().flex().gap(px(2.)).children((0..3).map(|i| {
                div()
                    .size(px(4.))
                    .rounded_full()
                    .bg(rgb(secondary).opacity(if animate { Self::dot(t, i) } else { 0.65 }))
            }));
            pill = pill.child(sequence.child(dots));
        }
        let mut dy = self.drag.map_or(px(0.), |d| d.1);
        let mut alpha = 1.;
        if animate {
            if let Some((start, offset)) = self.settling {
                let t = start.elapsed().as_secs_f32() / 0.2;
                if t < 1. {
                    dy += offset * (1. - terminals::ease_out(t));
                    moving = true;
                } else {
                    self.settling = None;
                }
            }
            let elapsed = self
                .leaving
                .unwrap_or(self.appeared)
                .elapsed()
                .as_secs_f32();
            if elapsed < 0.4 || self.leaving.is_some() {
                let k = Self::spring(elapsed);
                let a = if self.leaving.is_some() { 1. - k } else { k };
                dy += px(if self.top { -32. } else { 32. }) * (1. - a);
                alpha = a.clamp(0., 1.);
                moving |= elapsed < 0.4;
            }
        }
        if moving {
            w.request_animation_frame();
        }
        let anchor = self.anchor.clone();
        let height = self.height.clone();
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .p(px(8.))
            .text_color(theme::foreground(INK))
            .when(!self.top, |d| d.justify_end())
            .when(self.drag.is_some(), |d| {
                d.occlude()
                    .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                        if e.pressed_button != Some(MouseButton::Left) {
                            s.drag = None;
                        } else if let Some((start, offset)) = &mut s.drag {
                            *offset = e.position.y - *start;
                        }
                        cx.notify();
                    }))
            })
            .capture_any_mouse_up(cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .on_children_prepainted(move |frames, _, _| {
                if let [frame, button, ..] = frames.as_slice() {
                    height.set(frame.size.height);
                    anchor.set(*button);
                }
            })
            .child(div().absolute().inset_0())
            .child(pill.relative().top(dy).opacity(alpha))
    }
}

use ghostty_host::progress::{Progress, State};
use std::time::Instant;
struct ProgressBar {
    report: Progress,
    start: Instant,
    from: f32,
}
impl ProgressBar {
    fn position(&self, now: Instant) -> (f32, f32, bool) {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        Self::frame(self.report.percent, self.from, elapsed)
    }
    fn frame(percent: Option<u8>, from: f32, elapsed: f32) -> (f32, f32, bool) {
        let ease = |t: f32| 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
        match percent {
            Some(p) => {
                let width = from + (p as f32 / 100. - from) * ease((elapsed / 0.2).min(1.));
                (0., width, elapsed < 0.2)
            }
            None => (0.75 * ease(elapsed / 1.2), 0.25, true),
        }
    }
    fn update(&mut self, report: Progress) {
        let now = Instant::now();
        if report.percent != self.report.percent {
            self.from = self.position(now).1;
            self.start = now;
        }
        self.report = report;
    }
}
#[core::prelude::v1::test]
fn terminal_progress_interpolates_and_stops_requesting_frames() {
    let frame = ProgressBar::frame;
    let near = |v: f32, expected: f32| assert!((v - expected).abs() < 0.00001, "{v} != {expected}");
    let (left, first, moving) = frame(Some(80), 0.2, 0.1);
    assert!(moving && left == 0.);
    near(first, 0.5);
    near(frame(Some(15), first, 0.).1, first);
    near(frame(Some(15), first, 0.1).1, 0.325);
    for t in [0.2, 0.3, 5., 15.] {
        let (left, w, moving) = frame(Some(15), first, t);
        assert!(!moving && left == 0.);
        near(w, 0.15);
    }
    for (t, x) in [(0., 0.), (0.6, 0.375), (1.2, 0.75), (1.8, 0.375), (2.4, 0.)] {
        let (left, w, moving) = frame(None, 0.5, t);
        assert!(moving && w == 0.25 && left + w <= 1.);
        near(left, x);
    }
}

impl Render for ProgressBar {
    fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (left, width, running) = self.position(Instant::now());
        if running {
            w.request_animation_frame();
        }
        let color = rgb(match self.report.state {
            State::Error => 0xff3b30,
            State::Paused => 0xff9500,
            _ => ghostty_host::system_accent(),
        });
        let mut track = color;
        track.a = 0.3;
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(2.))
            .overflow_hidden()
            .when(self.report.percent.is_none(), |d| d.bg(track))
            .child(
                div()
                    .absolute()
                    .left(relative(left))
                    .w(relative(width))
                    .h_full()
                    .bg(color),
            )
    }
}

#[core::prelude::v1::test]
fn key_indicator_has_directional_threshold_and_bounded_motion() {
    assert!(!Badge::align(false, px(-50.)));
    assert!(Badge::align(false, px(-51.)));
    assert!(Badge::align(true, px(50.)));
    assert!(!Badge::align(true, px(51.)));
    assert!(Badge::align(true, px(-90.)));
    assert!(!Badge::align(false, px(90.)));
    assert_eq!(Badge::spring(0.), 0.);
    assert_eq!(Badge::spring(0.4), 1.);
    for i in 0..60 {
        let t = i as f32 / 60.;
        let opacity = (0..3).map(|dot| Badge::dot(t, dot)).collect::<Vec<_>>();
        assert!(opacity.iter().all(|n| (0.2999..=1.).contains(n)));
        assert!((opacity.iter().sum::<f32>() - 1.95).abs() < 0.001);
        assert!((Badge::dot(t, 1) - Badge::dot(t + 1., 1)).abs() < 0.001);
    }
}
