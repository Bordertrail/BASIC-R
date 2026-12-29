//! Logical dimensions in macOS points. Fractions address divider centers.
pub mod split;
pub const GAP: f32 = 5.;
pub const RADIUS: f32 = 9.;
pub const RAIL: f32 = 44.;
pub const BODY_X: f32 = RAIL + 2. * GAP;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Drag {
    Width,
    Height,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub sidebar: f32,
    pub top: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            sidebar: 0.27,
            top: 0.60,
        }
    }
}

fn bounded_top(fraction: f32, height: f32) -> f32 {
    let height = height.max(2.);
    fraction.clamp((200. / height).min(0.55), 1. - (144. / height).min(0.4))
}

impl Layout {
    pub fn restored(sidebar: f32, top: f32) -> Self {
        if !sidebar.is_finite() || !top.is_finite() {
            return Self::default();
        }
        Self {
            sidebar: sidebar.clamp(0.1, 0.8),
            top: top.clamp(0.1, 0.85),
        }
    }

    pub fn equalize(&mut self, axis: Drag) {
        match axis {
            Drag::Width => self.sidebar = Self::default().sidebar,
            Drag::Height => self.top = 0.5,
        }
    }

    pub fn resize(&mut self, axis: Drag, pointer: f32, extent: f32) {
        if !pointer.is_finite() || !extent.is_finite() || extent < 20. {
            return;
        }
        let fraction = pointer.clamp(10., extent - 10.) / extent;
        match axis {
            Drag::Width => self.sidebar = fraction,
            Drag::Height => self.top = bounded_top(fraction, extent),
        }
    }

    /// Visible fraction after reserving the original minimum pane heights.
    pub fn top_for(self, extent: f32) -> f32 {
        bounded_top(self.top, extent)
    }

    pub fn sizes(self, width: f32, height: f32) -> (f32, f32) {
        let width = (width - BODY_X - GAP).max(0.);
        let height = (height - 2. * GAP).max(0.);
        let leading = |extent: f32, fraction: f32| {
            (extent * fraction - GAP / 2.)
                .floor()
                .clamp(0., (extent - GAP).max(0.))
        };
        (
            leading(width, self.sidebar),
            leading(height, self.top_for(height)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divider_is_centered_before_rounding() {
        assert_eq!(Layout::default().sizes(1059., 710.), (267., 417.));
        let mut layout = Layout::default();
        layout.resize(Drag::Width, 650., 1000.);
        layout.resize(Drag::Height, 280., 700.);
        assert_eq!(layout.sizes(1059., 710.), (647., 277.));
        layout.equalize(Drag::Height);
        assert_eq!(layout.sizes(1059., 710.), (647., 347.));
        layout.equalize(Drag::Width);
        assert_eq!(layout.sizes(1059., 710.), (267., 347.));
    }

    #[test]
    fn drag_and_restore_have_distinct_limits() {
        let mut l = Layout::default();
        l.resize(Drag::Width, f32::NAN, 500.);
        l.resize(Drag::Height, 20., 0.);
        assert_eq!(l, Layout::default());
        l.resize(Drag::Width, 999., 1000.);
        l.resize(Drag::Height, 999., 1000.);
        assert_eq!((l.sidebar, l.top), (0.99, 0.856));
        assert_eq!(
            Layout::restored(l.sidebar, l.top),
            Layout {
                sidebar: 0.8,
                top: 0.85
            }
        );
        l.resize(Drag::Height, -20., 700.);
        assert_eq!(l.sizes(1059., 710.).1, 197.);
    }

    #[test]
    fn shrinking_window_does_not_destroy_preference() {
        let l = Layout::restored(0.5, 0.8);
        for w in [0., 20., 320., 840., 1400.] {
            for h in [0., 10., 240., 600., 1100.] {
                let (side, top) = l.sizes(w, h);
                assert!((0.0..=(w - BODY_X - 2. * GAP).max(0.)).contains(&side));
                assert!((0.0..=(h - 3. * GAP).max(0.)).contains(&top));
            }
        }
        assert_eq!(l.sizes(1059., 510.).1, 353.);
        assert_eq!(l.sizes(1059., 1010.).1, 797.);
    }
}
pub mod navigation;
