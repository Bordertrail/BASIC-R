use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Single,
    Others,
    Left,
    Right,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Back,
    Forward,
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub start: usize,
    pub end: usize,
    pub scroll_y: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub path: PathBuf,
    /// A preview has no source caret. Offset zero is a real editor position.
    pub position: Option<Position>,
}

#[derive(Default)]
pub struct Navigation {
    tabs: Vec<PathBuf>,
    recent: Vec<PathBuf>,
    positions: BTreeMap<PathBuf, Position>,
    back: Vec<Location>,
    forward: Vec<Location>,
}

fn push(history: &mut Vec<Location>, location: Location) {
    if history.last() != Some(&location) {
        history.push(location);
    }
    if history.len() > 40 {
        history.remove(0);
    }
}

pub fn rebase(path: &Path, old: &Path, new: Option<&Path>) -> Option<PathBuf> {
    match path.strip_prefix(old) {
        Ok(suffix) => new.map(|p| {
            if suffix.as_os_str().is_empty() {
                p.to_owned()
            } else {
                p.join(suffix)
            }
        }),
        Err(_) => Some(path.to_owned()),
    }
}
impl Navigation {
    pub fn rebase(&mut self, old: &Path, new: Option<&Path>) {
        for paths in [&mut self.tabs, &mut self.recent] {
            *paths = paths.iter().filter_map(|p| rebase(p, old, new)).collect();
        }
        for list in [&mut self.back, &mut self.forward] {
            list.retain_mut(|item| {
                if let Some(next) = rebase(&item.path, old, new) {
                    item.path = next;
                    true
                } else {
                    false
                }
            });
        }
        self.positions = std::mem::take(&mut self.positions)
            .into_iter()
            .filter_map(|(p, v)| rebase(&p, old, new).map(|next| (next, v)))
            .collect();
    }

    pub fn restore(&mut self, recent: &[PathBuf], opened: Option<(&Path, Position)>) {
        self.recent = recent.iter().take(20).cloned().collect();
        if let Some((path, position)) = opened {
            self.positions.insert(path.to_owned(), position);
        }
    }

    pub fn tabs(&self) -> &[PathBuf] {
        &self.tabs
    }
    pub fn recent(&self) -> &[PathBuf] {
        &self.recent
    }
    pub fn target(&self, direction: Direction) -> Option<&Location> {
        match direction {
            Direction::Back => self.back.last(),
            Direction::Forward => self.forward.last(),
        }
    }
    pub fn skip(&mut self, direction: Direction) {
        match direction {
            Direction::Back => self.back.pop(),
            Direction::Forward => self.forward.pop(),
        };
    }

    /// Commit only after the file read succeeded. A failed open keeps the current tab.
    pub fn visit(
        &mut self,
        path: PathBuf,
        origin: Option<Location>,
        direction: Option<Direction>,
    ) -> Option<Position> {
        if let Some(origin) = &origin {
            if let Some(position) = origin.position {
                self.positions.insert(origin.path.clone(), position);
            } else {
                self.positions.remove(&origin.path);
            }
        }
        let mut position = self.positions.get(&path).copied();
        if let Some(direction) = direction {
            if let Some(target) = self.target(direction).filter(|target| target.path == path) {
                position = target.position;
                self.skip(direction);
                if let Some(origin) = origin {
                    match direction {
                        Direction::Back => push(&mut self.forward, origin),
                        Direction::Forward => push(&mut self.back, origin),
                    }
                }
            }
        } else if let Some(origin) = origin
            && origin.path != path
        {
            push(&mut self.back, origin);
            self.forward.clear();
        }
        if !self.tabs.contains(&path) {
            self.tabs.push(path.clone());
        }
        self.recent.retain(|other| *other != path);
        self.recent.insert(0, path);
        self.recent.truncate(20);
        position
    }

    /// A source jump can stay in the same file. Scrolling alone is not a jump.
    pub fn jump(&mut self, origin: Location, start: usize, end: usize) {
        if origin.position.map(|p| (p.start, p.end)) != Some((start, end)) {
            push(&mut self.back, origin);
            self.forward.clear()
        }
    }

    pub fn close(&mut self, path: &Path, scope: Scope, active: &Path) -> Option<PathBuf> {
        let Some(index) = self.tabs.iter().position(|p| p == path) else {
            return Some(active.to_owned());
        };
        let mut n = 0;
        self.tabs.retain(|p| {
            let keep = match scope {
                Scope::Single => n != index,
                Scope::Others => n == index,
                Scope::Left => n >= index,
                Scope::Right => n <= index,
                Scope::All => false,
            };
            n += 1;
            if !keep {
                self.positions.remove(p);
            }
            keep
        });
        if self.tabs.iter().any(|p| p == active) {
            return Some(active.to_owned());
        }
        if scope == Scope::Single {
            return self.tabs.get(index).or(self.tabs.last()).cloned();
        }
        self.tabs.iter().find(|p| *p == path).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn location(path: &str) -> Location {
        Location {
            path: path.into(),
            position: Some(Position {
                start: 2,
                end: 4,
                scroll_y: 17.,
            }),
        }
    }
    #[test]
    fn rebases_only_whole_components() {
        let mut n = Navigation::default();
        n.visit("src/a".into(), None, None);
        n.visit("src2/b".into(), Some(location("src/a")), None);
        n.rebase(Path::new("src"), Some(Path::new("lib")));
        assert_eq!(n.target(Direction::Back).unwrap().path, Path::new("lib/a"));
        n.rebase(Path::new("lib"), None);
        assert!(n.target(Direction::Back).is_none());
        assert_eq!(n.tabs(), [PathBuf::from("src2/b")]);
    }
    #[test]
    fn scopes_preserve_order_and_select_neighbor() {
        for (scope, expected, next) in [
            (Scope::Single, "ac", "c"),
            (Scope::Left, "bc", "b"),
            (Scope::Right, "ab", "b"),
            (Scope::Others, "b", "b"),
            (Scope::All, "", ""),
        ] {
            let mut nav = Navigation::default();
            for name in ["a", "b", "c"] {
                nav.visit(name.into(), None, None);
            }
            let selected = nav
                .close(Path::new("b"), scope, Path::new("b"))
                .unwrap_or_default();
            assert_eq!(
                nav.tabs()
                    .iter()
                    .map(|p| p.to_str().unwrap())
                    .collect::<String>(),
                expected
            );
            assert_eq!(selected, Path::new(next));
        }
    }

    #[test]
    fn history_restores_positions_and_branches_only_on_new_visit() {
        let mut nav = Navigation::default();
        nav.visit("a".into(), None, None);
        nav.visit("b".into(), Some(location("a")), None);
        assert_eq!(
            nav.visit("a".into(), Some(location("b")), Some(Direction::Back)),
            location("a").position
        );
        assert_eq!(nav.target(Direction::Forward), Some(&location("b")));
        nav.visit("a".into(), Some(location("a")), None);
        assert!(nav.target(Direction::Forward).is_some());
        nav.visit("c".into(), Some(location("a")), None);
        assert!(nav.target(Direction::Forward).is_none());
        assert_eq!(nav.tabs().len(), 3);
        assert_eq!(nav.recent()[0], Path::new("c"));
    }

    #[test]
    fn same_file_offsets_rebase_and_branch() {
        let point = |path: &str, offset| Location {
            path: path.into(),
            position: Some(Position {
                start: offset,
                end: offset,
                scroll_y: 1400.,
            }),
        };
        let first = point("docs/README.md", 32);
        let second = point("src/service.ts", 95);
        let third = point("src/service.ts", 217);
        let mut n = Navigation::default();
        n.visit(first.path.clone(), None, None);
        n.visit(second.path.clone(), Some(first.clone()), None);
        n.jump(second.clone(), 217, 217);
        assert_eq!(n.target(Direction::Back), Some(&second));
        assert_eq!(
            n.visit(
                second.path.clone(),
                Some(third.clone()),
                Some(Direction::Back)
            ),
            second.position
        );
        assert_eq!(n.target(Direction::Forward), Some(&third));
        n.rebase(&second.path, Some(Path::new("src/routes.ts")));
        assert_eq!(
            n.target(Direction::Forward),
            Some(&point("src/routes.ts", 217))
        );
        n.jump(point("src/routes.ts", 95), 95, 95);
        assert!(n.target(Direction::Forward).is_some());
        n.visit(first.path, Some(point("src/routes.ts", 95)), None);
        assert!(n.target(Direction::Forward).is_none());
        n.restore(&["b".into(), "c".into(), "a".into()], None);
        n.visit("c".into(), None, None);
        assert_eq!(n.recent(), ["c", "b", "a"].map(PathBuf::from));
    }
    #[test]
    fn preview_and_first_source_character_are_different_destinations() {
        let path = PathBuf::from("说明.md");
        let preview = Location {
            path: path.clone(),
            position: None,
        };
        let source = Location {
            path: path.clone(),
            position: Some(Position::default()),
        };
        let mut nav = Navigation::default();
        assert_eq!(nav.visit(path.clone(), None, None), None);
        nav.jump(preview.clone(), 0, 0);
        assert_eq!(nav.target(Direction::Back), Some(&preview));
        assert_eq!(
            nav.visit(path.clone(), Some(source.clone()), Some(Direction::Back)),
            None
        );
        assert_eq!(
            nav.visit(
                path.clone(),
                Some(preview.clone()),
                Some(Direction::Forward)
            ),
            source.position
        );
        nav.visit("a".into(), Some(source.clone()), None);
        assert_eq!(
            nav.visit(path.clone(), Some(location("a")), None),
            source.position
        );
        nav.visit("b".into(), Some(preview), None);
        assert_eq!(nav.visit(path, Some(location("b")), None), None);
    }

    #[test]
    fn clicked_tab_can_differ_from_active() {
        let mut n = Navigation::default();
        for path in ["A", "B", "C", "D"] {
            n.visit(path.into(), None, None);
        }
        for (scope, clicked, active, next, remaining) in [
            (Scope::Left, "B", "D", "D", "BCD"),
            (Scope::Right, "C", "D", "C", "BC"),
            (Scope::Others, "B", "C", "B", "B"),
            (Scope::Single, "A", "B", "B", "B"),
            (Scope::All, "B", "B", "", ""),
        ] {
            assert_eq!(
                n.close(Path::new(clicked), scope, Path::new(active))
                    .unwrap_or_default(),
                Path::new(next)
            );
            assert_eq!(
                n.tabs()
                    .iter()
                    .map(|p| p.to_str().unwrap())
                    .collect::<String>(),
                remaining
            );
        }
    }
}
