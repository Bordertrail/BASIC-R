use super::{Divider, Layout, Node, Rect};

/// The default line straddles the leading terminal. Project services use
/// the full seven-point separator between two rounded panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spacing {
    Terminal,
    Workspace,
}

impl Spacing {
    pub fn line(self) -> f32 {
        match self {
            Self::Terminal => 1.,
            Self::Workspace => 7.,
        }
    }
    fn trailing(self) -> f32 {
        match self {
            Self::Terminal => 0.5,
            Self::Workspace => 7.,
        }
    }
    fn leading(self, span: f32, ratio: f32) -> f32 {
        (span * ratio - self.line() * 0.5).max(0.).floor()
    }
}

impl Divider {
    /// Center of the visible line, in the coordinate system of the root.
    pub fn center(self, spacing: Spacing) -> f32 {
        let bounds = self.bounds;
        let (base, span) = if self.horizontal {
            (bounds.x, bounds.w)
        } else {
            (bounds.y, bounds.h)
        };
        let offset = if spacing == Spacing::Workspace {
            spacing.line() * 0.5
        } else {
            0.
        };
        base + spacing.leading(span, self.ratio) + offset
    }
}

impl Node {
    pub fn measured(&self, width: f32, height: f32, spacing: Spacing) -> Layout {
        let mut layout = Layout::default();
        let extent = |size: f32| if size.is_finite() { size.max(0.) } else { 0. };
        self.place(
            Rect {
                x: 0.,
                y: 0.,
                w: extent(width),
                h: extent(height),
            },
            spacing,
            &mut layout,
        );
        layout
    }
    fn place(&self, bounds: Rect, spacing: Spacing, layout: &mut Layout) {
        match self {
            Self::Leaf(id) => layout.panes.push((*id, bounds)),
            Self::Pair {
                divider,
                horizontal,
                ratio,
                children,
            } => {
                layout.dividers.push(Divider {
                    id: *divider,
                    horizontal: *horizontal,
                    ratio: *ratio,
                    bounds,
                });
                let mut left = bounds;
                let mut right = bounds;
                let span = if *horizontal { bounds.w } else { bounds.h };
                let first = spacing.leading(span, *ratio).min(span);
                let start = (first + spacing.trailing()).min(span);
                if *horizontal {
                    left.w = first;
                    right.x += start;
                    right.w -= start;
                } else {
                    left.h = first;
                    right.y += start;
                    right.h -= start;
                }
                children[0].place(left, spacing, layout);
                children[1].place(right, spacing, layout);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split::Side;

    #[test]
    fn focus_uses_logical_dimensions_of_asymmetric_grid() {
        for (horizontal, vertical, back) in [
            (Side::Right, Side::Down, Side::Left),
            (Side::Down, Side::Right, Side::Up),
        ] {
            let mut tree = Node::Leaf(0);
            assert!(tree.split(0, 2, vertical));
            assert!(tree.split(0, 1, horizontal));
            assert!(tree.split(2, 4, horizontal));
            assert!(tree.split(2, 3, horizontal));
            // On a 3 by 2 grid the lower middle pane is 1.25 units
            // away and the upper left is 1.5, despite the apparent row.
            assert_eq!(tree.neighbor(1, back), Some(3));
            assert_eq!(tree.next(1, true), Some(0));
            assert_eq!(tree.next(1, false), Some(2));
        }
    }

    #[test]
    fn measured_panes_snap_each_level_and_leave_divider_out_of_drop_target() {
        let mut tree = Node::Leaf(1);
        tree.split(1, 2, Side::Right);
        tree.split(2, 3, Side::Down);
        let service = tree.measured(801., 400., Spacing::Workspace);
        assert_eq!(
            service.panes[0].1,
            Rect {
                x: 0.,
                y: 0.,
                w: 397.,
                h: 400.
            }
        );
        assert_eq!(
            service.panes[2].1,
            Rect {
                x: 404.,
                y: 203.,
                w: 397.,
                h: 197.
            }
        );
        assert_eq!(service.dividers[0].center(Spacing::Workspace), 400.5);
        assert_eq!(service.dividers[1].center(Spacing::Workspace), 199.5);
        assert!(service.drop_zone(1, 402., 88.).is_none());
        assert!(service.drop_zone(1, 600., 201.).is_none());
        assert_eq!(
            service.drop_zone(1, 407., 300.).unwrap(),
            (
                3,
                Side::Left,
                Rect {
                    x: 404.,
                    y: 203.,
                    w: 198.5,
                    h: 197.
                }
            )
        );
        let terminal = tree.measured(801., 400., Spacing::Terminal);
        assert_eq!(terminal.panes[0].1.w, 400.);
        assert_eq!(
            terminal.panes[2].1,
            Rect {
                x: 400.5,
                y: 199.5,
                w: 400.5,
                h: 200.5
            }
        );
        assert_eq!(terminal.dividers[0].center(Spacing::Terminal), 400.);
    }

    #[test]
    fn pointer_margin_is_in_points_of_the_selected_split() {
        let mut tree = Node::Leaf(0);
        tree.split(0, 1, Side::Right);
        tree.split(1, 2, Side::Right);
        assert!(tree.drag(2, 2000., 500.));
        assert_eq!(tree.layout().dividers[1].ratio, 0.98);
        assert_eq!(tree.layout().dividers[0].ratio, 0.5);
        assert!(!tree.drag(2, 0., f32::NAN));
        assert!(!tree.drag(2, 0., 0.));
        assert!(tree.drag(2, -1., 14.));
        assert_eq!(tree.layout().dividers[1].ratio, 0.5);
        for (_, rect) in tree.measured(2., 5., Spacing::Workspace).panes {
            assert!(rect.x + rect.w <= 2. && rect.w >= 0. && rect.h >= 0.);
        }
    }
}
