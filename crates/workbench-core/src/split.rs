//! Terminal split geometry. Logical layout is normalized; measured layout
//! uses macOS points for rendering, divider dragging, and drop targets.
mod placement;
pub use placement::Spacing;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}
impl Side {
    pub fn horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
    pub fn before(self) -> bool {
        matches!(self, Self::Left | Self::Up)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub const FULL: Self = Self {
        x: 0.,
        y: 0.,
        w: 1.,
        h: 1.,
    };
    fn divide(self, horizontal: bool, ratio: f32) -> [Self; 2] {
        if horizontal {
            let width = self.w * ratio;
            [
                Self { w: width, ..self },
                Self {
                    x: self.x + width,
                    w: self.w - width,
                    ..self
                },
            ]
        } else {
            let height = self.h * ratio;
            [
                Self { h: height, ..self },
                Self {
                    y: self.y + height,
                    h: self.h - height,
                    ..self
                },
            ]
        }
    }
    fn accepts(self, other: Self, dir: Side) -> bool {
        match dir {
            Side::Left => other.x + other.w <= self.x + f32::EPSILON,
            Side::Right => other.x + f32::EPSILON >= self.x + self.w,
            Side::Up => other.y + other.h <= self.y + f32::EPSILON,
            Side::Down => other.y + f32::EPSILON >= self.y + self.h,
        }
    }
    fn distance(self, b: Self) -> f32 {
        (self.x - b.x).powi(2) + (self.y - b.y).powi(2)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Divider {
    pub id: usize,
    pub horizontal: bool,
    pub ratio: f32,
    pub bounds: Rect,
}
#[derive(Default)]
pub struct Layout {
    pub panes: Vec<(usize, Rect)>,
    pub dividers: Vec<Divider>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(usize),
    Pair {
        divider: usize,
        horizontal: bool,
        ratio: f32,
        children: Box<[Node; 2]>,
    },
}
impl Node {
    pub fn contains(&self, id: usize) -> bool {
        match self {
            Self::Leaf(i) => *i == id,
            Self::Pair { children, .. } => children.iter().any(|c| c.contains(id)),
        }
    }
    pub fn split(&mut self, at: usize, id: usize, dir: Side) -> bool {
        if self.contains(id) {
            return false;
        }
        self.insert_with_divider(at, id, dir, id)
    }
    fn insert_with_divider(&mut self, at: usize, id: usize, dir: Side, divider: usize) -> bool {
        match self {
            Self::Leaf(i) if *i == at => {
                let mut children = [Self::Leaf(at), Self::Leaf(id)];
                if dir.before() {
                    children.swap(0, 1)
                }
                *self = Self::Pair {
                    divider,
                    horizontal: dir.horizontal(),
                    ratio: 0.5,
                    children: Box::new(children),
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Pair { children, .. } => children
                .iter_mut()
                .any(|c| c.insert_with_divider(at, id, dir, divider)),
        }
    }
    pub fn close(&mut self, id: usize) -> bool {
        let Self::Pair { children, .. } = self else {
            return false;
        };
        if let Some(i) = children
            .iter()
            .position(|c| matches!(c,Self::Leaf(v) if *v==id))
        {
            *self = std::mem::replace(&mut children[1 - i], Self::Leaf(id));
            true
        } else {
            children.iter_mut().any(|c| c.close(id))
        }
    }
    pub fn layout(&self) -> Layout {
        let mut out = Layout::default();
        self.collect(Rect::FULL, &mut out);
        out
    }
    fn collect(&self, bounds: Rect, out: &mut Layout) {
        match self {
            Self::Leaf(id) => out.panes.push((*id, bounds)),
            Self::Pair {
                divider,
                horizontal,
                ratio,
                children,
            } => {
                out.dividers.push(Divider {
                    id: *divider,
                    horizontal: *horizontal,
                    ratio: *ratio,
                    bounds,
                });
                for (child, rect) in children.iter().zip(bounds.divide(*horizontal, *ratio)) {
                    child.collect(rect, out)
                }
            }
        }
    }
    /// Closing a terminal selects its predecessor, except that closing the
    /// first terminal selects the next one. Only explicit navigation wraps.
    pub fn focus_after_close(&self, id: usize) -> Option<usize> {
        let panes = self.layout().panes;
        let current = panes.iter().position(|p| p.0 == id)?;
        panes.get(current.checked_sub(1).unwrap_or(1)).map(|p| p.0)
    }
    pub fn next(&self, id: usize, back: bool) -> Option<usize> {
        let panes = self.layout().panes;
        let current = panes.iter().position(|p| p.0 == id)?;
        let shift = if back { panes.len() - 1 } else { 1 };
        Some(panes[(current + shift) % panes.len()].0)
    }
    // Arrow navigation uses the tree's logical grid, independently of the
    // window's aspect ratio. A single normalized square changes which pane
    // is nearest in an asymmetric grid.
    fn dimensions(&self) -> (f32, f32) {
        match self {
            Self::Leaf(_) => (1., 1.),
            Self::Pair {
                horizontal,
                children,
                ..
            } => {
                let (a, b) = children[0].dimensions();
                let (c, d) = children[1].dimensions();
                if *horizontal {
                    (a + c, b.max(d))
                } else {
                    (a.max(c), b + d)
                }
            }
        }
    }
    pub fn neighbor(&self, id: usize, side: Side) -> Option<usize> {
        let mut layout = Layout::default();
        let (w, h) = self.dimensions();
        self.collect(Rect { x: 0., y: 0., w, h }, &mut layout);
        let start = layout.panes.iter().find(|p| p.0 == id)?.1;
        layout
            .panes
            .iter()
            .filter(|(i, r)| *i != id && start.accepts(*r, side))
            .min_by(|a, b| start.distance(a.1).total_cmp(&start.distance(b.1)))
            .map(|v| v.0)
    }
    fn weight(&self, axis: bool) -> usize {
        match self {
            Self::Pair {
                horizontal,
                children,
                ..
            } if axis == *horizontal => children.iter().map(|c| c.weight(axis)).sum(),
            _ => 1,
        }
    }
    pub fn equalize(&mut self) {
        if let Self::Pair {
            horizontal,
            ratio,
            children,
            ..
        } = self
        {
            let a = children[0].weight(*horizontal);
            *ratio = a as f32 / (a + children[1].weight(*horizontal)) as f32;
            for c in children.iter_mut() {
                c.equalize()
            }
        }
    }
    // The pointer may move to within ten points of an edge. Only
    // keyboard-driven resizing uses the 10% to 90% limits.
    pub fn drag(&mut self, id: usize, position: f32, span: f32) -> bool {
        if !position.is_finite() || !span.is_finite() || span <= 0. {
            return false;
        }
        let margin = 10.0_f32.min(span * 0.5);
        let ratio = position.clamp(margin, span - margin) / span;
        self.set_ratio(id, ratio)
    }
    pub fn set_ratio(&mut self, id: usize, fraction: f32) -> bool {
        if !(0. < fraction && fraction < 1.) {
            return false;
        }
        let Self::Pair {
            divider,
            ratio,
            children,
            ..
        } = self
        else {
            return false;
        };
        if id == *divider {
            *ratio = fraction;
            true
        } else {
            children.iter_mut().any(|c| c.set_ratio(id, fraction))
        }
    }
    pub fn resize(&mut self, id: usize, dir: Side, points: f32, span: f32) -> bool {
        let Self::Pair {
            horizontal,
            ratio,
            children,
            ..
        } = self
        else {
            return false;
        };
        if span <= 0. || !span.is_finite() || !points.is_finite() {
            return false;
        }
        let Some(i) = children.iter().position(|c| c.contains(id)) else {
            return false;
        };
        let same = *horizontal == dir.horizontal();
        let inner = if !same {
            span
        } else if i == 0 {
            span * *ratio
        } else {
            span * (1. - *ratio)
        };
        if children[i].resize(id, dir, points, inner) {
            return true;
        }
        if !same {
            return false;
        }
        let delta = points / span;
        *ratio = (*ratio + if dir.before() { -delta } else { delta }).clamp(0.1, 0.9);
        true
    }
}
impl Node {
    /// Move the existing leaf without replacing its session. Removing a leaf can
    /// leave a divider with the same id higher in the tree, so reuse the one
    /// divider that disappeared, independent of the surface id.
    pub fn relocate(&mut self, source: usize, target: usize, side: Side) -> bool {
        if source == target || !self.contains(target) {
            return false;
        }
        let mut next = self.clone();
        if !next.close(source) {
            return false;
        }
        let kept = next.layout().dividers;
        let Some(free) = self
            .layout()
            .dividers
            .into_iter()
            .find(|d| !kept.iter().any(|k| k.id == d.id))
        else {
            return false;
        };
        if !next.insert_with_divider(target, source, side, free.id) {
            return false;
        }
        *self = next;
        true
    }
    pub fn drop_zone(&self, source: usize, x: f32, y: f32) -> Option<(usize, Side, Rect)> {
        self.layout().drop_zone(source, x, y)
    }
}

impl Layout {
    /// Same normalized diagonals and deterministic tie order as the macOS host.
    pub fn drop_zone(&self, source: usize, x: f32, y: f32) -> Option<(usize, Side, Rect)> {
        let (id, r) = self
            .panes
            .iter()
            .copied()
            .find(|(_, r)| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h)?;
        if id == source {
            return None;
        }
        let a = (x - r.x) / r.w;
        let b = (y - r.y) / r.h;
        let edge = a.min(1. - a).min(b).min(1. - b);
        let side = if edge == a {
            Side::Left
        } else if edge == 1. - a {
            Side::Right
        } else if edge == b {
            Side::Up
        } else {
            Side::Down
        };
        let preview = r.divide(side.horizontal(), 0.5)[usize::from(!side.before())];
        Some((id, side, preview))
    }
}
#[test]
fn diagonal_drop_and_reused_dividers() {
    let mut t = Node::Leaf(0);
    assert!(t.split(0, 1, Side::Right));
    assert!(t.split(1, 2, Side::Down));
    for (x, y, side) in [
        (0.25, 0.5, Side::Left),
        (0.47, 0.5, Side::Right),
        (0.25, 0.05, Side::Up),
        (0.25, 0.95, Side::Down),
    ] {
        let (id, actual, r) = t.drop_zone(1, x, y).unwrap();
        assert_eq!((id, actual, r.w * r.h), (0, side, 0.25));
    }
    assert!(t.drop_zone(1, 0.7, 0.2).is_none());
    assert!(t.drop_zone(2, f32::NAN, 1.).is_none());
    assert!(!t.relocate(0, 0, Side::Right));
    assert!(!t.relocate(2, 4, Side::Down));
    for (a, b) in [(1, 0), (0, 1), (0, 2), (1, 2)] {
        assert!(t.relocate(a, b, Side::Up));
        let layout = t.layout();
        assert_ne!(layout.dividers[0].id, layout.dividers[1].id);
        assert_eq!(layout.panes.len(), 3);
        assert_eq!(t.neighbor(a, Side::Down), Some(b));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn close_focus_uses_tree_order_without_wrapping() {
        let mut tree = Node::Leaf(7);
        assert_eq!(tree.focus_after_close(7), None);
        assert!(tree.split(7, 3, Side::Left));
        assert!(tree.split(7, 9, Side::Up));
        assert_eq!(tree.next(3, true), Some(7));
        assert_eq!(tree.focus_after_close(3), Some(9));
        assert_eq!(tree.focus_after_close(9), Some(3));
        assert_eq!(tree.focus_after_close(7), Some(9));
        assert_eq!(tree.focus_after_close(5), None);
        assert!(tree.close(3));
        assert_eq!(tree.focus_after_close(9), Some(7));
    }
    #[test]
    fn nested_navigation_and_removal() {
        let mut tree = Node::Leaf(0);
        assert!(tree.split(0, 1, Side::Right));
        assert!(tree.split(1, 2, Side::Up));
        assert!(!tree.split(1, 2, Side::Down));
        assert_eq!(tree.next(0, true), Some(1));
        assert_eq!(tree.next(1, false), Some(0));
        assert_eq!(tree.neighbor(0, Side::Right), Some(2));
        assert_eq!(tree.neighbor(2, Side::Down), Some(1));
        assert_eq!(tree.neighbor(1, Side::Down), None);
        assert!(tree.close(2));
        assert!(tree.close(0));
        assert!(!tree.close(1));
        assert_eq!(tree.layout().panes, vec![(1, Rect::FULL)]);
    }
    #[test]
    fn nearest_divider_clamps_and_equalizes_by_axis() {
        let mut t = Node::Leaf(0);
        t.split(0, 1, Side::Left);
        t.split(0, 2, Side::Right);
        t.split(2, 3, Side::Down);
        assert!(t.resize(3, Side::Right, 10., 1000.));
        assert_eq!(t.layout().dividers[1].ratio, 0.52);
        assert!(t.drag(3, -1., 1000.));
        assert_eq!(t.layout().dividers[2].ratio, 0.01);
        assert!(!t.drag(3, f32::NAN, 1000.));
        assert!(t.resize(3, Side::Up, 20., 1000.));
        assert_eq!(t.layout().dividers[2].ratio, 0.1);
        t.equalize();
        let layout = t.layout();
        assert_eq!(layout.dividers[0].ratio, 1. / 3.);
        assert!((layout.panes.iter().map(|(_, r)| r.w * r.h).sum::<f32>() - 1.).abs() < 1e-6);
    }
}
