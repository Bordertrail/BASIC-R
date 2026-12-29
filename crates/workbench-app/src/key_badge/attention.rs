//! A terminal can ring and be presented at the same time. Both effects
//! belong to the surface, even when the selected tab changes.
use super::*;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Effects {
    bells: Vec<(FocusHandle, Entity<Border>)>,
    highlights: Vec<(FocusHandle, Entity<Highlight>)>,
    #[cfg(debug_assertions)]
    pub(super) expected: Option<FocusHandle>,
}

struct Border {
    since: Instant,
    from: f32,
    on: bool,
}
impl Border {
    fn level(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.since).as_secs_f32() / 0.3;
        let target = f32::from(self.on);
        self.from + (target - self.from) * terminals::ease_in_out(t)
    }
}
impl Render for Border {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let level = if cx.reduce_motion() {
            f32::from(self.on)
        } else {
            if self.since.elapsed() < Duration::from_millis(300) {
                w.request_animation_frame();
            }
            self.level(Instant::now())
        };
        div()
            .absolute()
            .inset_0()
            .border(px(3.))
            .border_color(rgb(0xffcc00).opacity(level * 0.5))
    }
}

impl Effects {
    #[cfg(debug_assertions)]
    pub(super) fn check(&self, focus: &FocusHandle, on: bool, highlight: bool, cx: &App) -> bool {
        (self.bells.is_empty() && !on
            || self.bells.len() == 1
                && on
                && self.bells[0].0 == *focus
                && self.bells[0].1.read(cx).level(Instant::now()) == 1.)
            && (self.highlights.is_empty() && !highlight
                || self.highlights.len() == 1
                    && highlight
                    && self.highlights[0].0 == *focus
                    && self.highlights[0].1.read(cx).painted.get())
    }
    pub(super) fn decorate(&self, surface: Div, focus: &FocusHandle) -> Div {
        let bell = self.bells.iter().find(|p| &p.0 == focus);
        let pulse = self.highlights.iter().find(|p| &p.0 == focus);
        surface
            .when_some(bell, |d, b| d.child(b.1.clone()))
            .when_some(pulse, |d, p| d.child(p.1.clone()))
    }
    pub(super) fn sync(&mut self, mut ringing: Vec<FocusHandle>, cx: &mut Context<Workbench>) {
        let now = Instant::now();
        let old = self.bells.len() + self.highlights.len();
        self.highlights
            .retain(|(_, h)| h.read(cx).start.elapsed() < Duration::from_millis(800));
        self.bells.retain(|(f, b)| {
            let on = ringing
                .iter()
                .position(|p| p == f)
                .map(|i| ringing.swap_remove(i))
                .is_some();
            if !on
                && (cx.reduce_motion()
                    || (!b.read(cx).on && b.read(cx).since.elapsed() >= Duration::from_millis(300)))
            {
                return false;
            }
            if b.read(cx).on != on {
                b.update(cx, |s, cx| {
                    *s = Border {
                        since: now,
                        from: s.level(now),
                        on,
                    };
                    cx.notify();
                });
            }
            true
        });
        if old != self.bells.len() + self.highlights.len() || !ringing.is_empty() {
            cx.notify();
        }
        for f in ringing {
            self.bells.push((
                f,
                cx.new(|_| Border {
                    since: now,
                    from: 0.,
                    on: true,
                }),
            ));
        }
    }
}
impl Workbench {
    pub(crate) fn highlight_terminal(&mut self, f: FocusHandle, cx: &mut Context<Self>) {
        let highlights = &mut self.badges.attention.highlights;
        highlights.retain(|p| p.0 != f);
        let accent = ghostty_host::system_accent();
        let pulse = cx.new(|_| Highlight {
            start: Instant::now(),
            accent,
            glow: radial(accent),
            #[cfg(debug_assertions)]
            painted: Default::default(),
        });
        highlights.push((f, pulse));
        cx.notify();
    }
}

struct Highlight {
    start: Instant,
    accent: u32,
    glow: Arc<RenderImage>,
    #[cfg(debug_assertions)]
    painted: std::rc::Rc<std::cell::Cell<bool>>,
}

fn radial(accent: u32) -> Arc<RenderImage> {
    let [_, r, g, b] = accent.to_be_bytes();
    // GPUI uploads BGRA. The 4000 pt gradient is centered on the pane
    // without stretching when the user changes the split ratio.
    let data = image::RgbaImage::from_fn(160, 160, |x, y| {
        let d = ((x as f32 - 79.5).hypot(y as f32 - 79.5) / 80.).min(1.);
        let a = if d < 0.5 {
            0.12 - 0.18 * d
        } else {
            0.06 * (1. - d)
        };
        image::Rgba([b, g, r, (255. * a).round() as u8])
    });
    Arc::new(RenderImage::new(vec![image::Frame::new(data)]))
}

fn pulse(seconds: f32) -> (f32, f32) {
    if seconds < 0.4 {
        (
            terminals::ease_out(seconds / 0.4),
            terminals::ease_in_out(seconds / 0.4),
        )
    } else {
        let a = 1. - terminals::ease_out((seconds - 0.4) / 0.4);
        (a, a)
    }
}
impl Render for Highlight {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.start.elapsed().as_secs_f32();
        let (alpha, level) = if cx.reduce_motion() {
            (1., 0.)
        } else {
            if t < 0.8 {
                w.request_animation_frame();
            }
            pulse(t)
        };
        let c = rgb(self.accent);
        let glow = self.glow.clone();
        #[cfg(debug_assertions)]
        let painted = self.painted.clone();
        let stroke = px(2. + level * 2.);
        div()
            .absolute()
            .inset_0()
            .opacity(alpha)
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        if alpha <= 0.
                            || b.size.width <= stroke * 2.
                            || b.size.height <= stroke * 2.
                        {
                            return;
                        }
                        let image_bounds = Bounds::new(
                            b.center() - point(px(2000.), px(2000.)),
                            size(px(4000.), px(4000.)),
                        );
                        let result =
                            w.paint_image(b, image_bounds, Default::default(), glow, 0, false);
                        #[cfg(debug_assertions)]
                        painted.set(result.is_ok());
                        if result.is_err() {
                            log::warn!("Terminal highlight gradient unavailable");
                        }
                        // Clipped inner halves of the two blurred strokes.
                        let radius = 8. + 4. * level;
                        for i in 0..32 {
                            let x = i as f32;
                            let edge = b.inset(stroke + px(x));
                            if edge.size.width <= px(1.) || edge.size.height <= px(1.) {
                                break;
                            }
                            let blur = |r: f32| {
                                (2. + 2. * level) / r
                                    * 0.79
                                    * (-2. * ((x + 1. + level) / r).powi(2)).exp()
                            };
                            let a = blur(radius) * (0.6 + 0.2 * level)
                                + blur(radius * 2.) * (0.3 + 0.2 * level);
                            if a < 0.001 {
                                break;
                            }
                            w.paint_quad(outline(edge, c.opacity(a), BorderStyle::Solid));
                        }
                        let mid = linear_color_stop(c.opacity(0.5), 1.);
                        let end = linear_color_stop(c.opacity(0.8), 0.);
                        let (x, y) = (b.origin.x, b.origin.y);
                        let (width, height) = (b.size.width, b.size.height);
                        for (offset, sz, angle) in [
                            (point(x, y), size(width, stroke), 90.),
                            (point(x, y + height - stroke), size(width, stroke), 270.),
                            (
                                point(x, y + stroke),
                                size(stroke, height - stroke * 2.),
                                180.,
                            ),
                            (
                                point(x + width - stroke, y + stroke),
                                size(stroke, height - stroke * 2.),
                                0.,
                            ),
                        ] {
                            w.paint_quad(fill(
                                Bounds::new(offset, sz),
                                linear_gradient(angle, end, mid),
                            ));
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
    }
}
#[core::prelude::v1::test]
fn attention_reverses_smoothly_and_finishes() {
    let now = Instant::now();
    let mut s = Border {
        since: now,
        from: 0.,
        on: true,
    };
    assert_eq!(s.level(now), 0.);
    let half = now + Duration::from_millis(150);
    assert!((s.level(half) - 0.5).abs() < 0.001);
    s = Border {
        since: half,
        from: s.level(half),
        on: false,
    };
    assert!((s.level(half) - 0.5).abs() < 0.001);
    assert_eq!(s.level(half + Duration::from_millis(300)), 0.);
    assert_eq!(pulse(0.), (0., 0.));
    assert_eq!(pulse(0.4), (1., 1.));
    assert_eq!(pulse(0.8), (0., 0.));
    let image = radial(0x2170b3);
    let data = image.as_bytes(0).unwrap();
    let center = (80 * 160 + 80) * 4;
    assert_eq!(&data[center..center + 4], &[0xb3, 0x70, 0x21, 30]);
    assert_eq!(&data[..4], &[0xb3, 0x70, 0x21, 0]);
}
