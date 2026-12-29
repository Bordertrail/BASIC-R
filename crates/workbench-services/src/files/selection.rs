use super::Row;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub fn visible(rows: &[Row], filter: &str) -> Vec<usize> {
    let query = crate::collation::Needle::new(filter.trim());
    if query.is_empty() {
        return (0..rows.len()).collect();
    }
    let mut included = vec![false; rows.len()];
    // Rows are depth first. Keep the parent's match separate from its
    // visibility: one matching child must not expose all its siblings.
    let mut parents: Vec<(usize, bool)> = vec![];
    for (i, row) in rows.iter().enumerate() {
        parents.truncate(row.depth);
        let matched = parents.last().is_some_and(|p| p.1)
            || row
                .path
                .file_name()
                .is_some_and(|name| query.matches(&name.to_string_lossy()));
        if matched {
            for &(parent, _) in parents.iter().rev() {
                if included[parent] {
                    break;
                }
                included[parent] = true
            }
            included[i] = true;
        }
        if row.folder {
            parents.push((i, matched))
        }
    }
    included
        .iter()
        .enumerate()
        .filter_map(|(i, show)| show.then_some(i))
        .collect()
}
pub fn top_level(paths: &[PathBuf]) -> Vec<PathBuf> {
    let all = paths.iter().map(PathBuf::as_path).collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    paths
        .iter()
        .filter(|p| seen.insert(p.as_path()) && !p.ancestors().skip(1).any(|a| all.contains(a)))
        .cloned()
        .collect()
}

#[derive(Default)]
pub struct Selection {
    pub anchor: Option<PathBuf>,
    pub items: BTreeSet<PathBuf>,
}
impl Selection {
    /// The tree remembers hidden selections. Commands operate only on
    /// visible entries, in display order rather than lexical path order.
    pub fn visible_entries<'a>(&self, rows: &'a [Row], shown: &[usize]) -> Vec<&'a Row> {
        if self.items.is_empty() {
            return Vec::new();
        }
        shown
            .iter()
            .filter_map(|&i| rows.get(i))
            .filter(|r| self.items.contains(&r.path))
            .collect()
    }
    pub fn one(&mut self, path: PathBuf) {
        self.items = BTreeSet::from([path.clone()]);
        self.anchor = Some(path);
    }
    pub fn click(
        &mut self,
        rows: &[Row],
        visible: &[usize],
        path: &Path,
        cmd: bool,
        shift: bool,
    ) -> bool {
        if shift && let Some(anchor) = &self.anchor {
            let index = |path: &Path| visible.iter().position(|i| rows[*i].path == path);
            if let (Some(a), Some(b)) = (index(anchor), index(path)) {
                if !cmd {
                    self.items.clear()
                }
                self.items.extend(
                    visible[a.min(b)..=a.max(b)]
                        .iter()
                        .map(|i| rows[*i].path.clone()),
                );
                return false;
            }
        }
        if cmd {
            if !self.items.remove(path) {
                self.items.insert(path.to_owned());
            }
            self.anchor = Some(path.to_owned());
            return false;
        }
        self.one(path.to_owned());
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn localized_filter_and_visible_selection_keep_natural_order() {
        let rows = [
            "数据",
            "数据/2",
            "数据/2/E\u{301}cole",
            "数据/2/other",
            "数据/10",
            "数据/10/中文😀",
            "第二组",
        ]
        .map(|s| Row {
            path: s.into(),
            depth: s.matches('/').count(),
            folder: s == "数据" || s.ends_with('2') || s.ends_with('0'),
            expanded: true,
        });
        let mut selection = Selection::default();
        selection.one(rows[2].path.clone());
        selection.items.extend([
            rows[1].path.clone(),
            rows[4].path.clone(),
            rows[5].path.clone(),
        ]);
        let subset = visible(&rows, "  ÉCOLE  ");
        assert_eq!(subset, [0, 1, 2]);
        assert_eq!(visible(&rows, "ECOLE"), Vec::<usize>::new());
        assert_eq!(visible(&rows, "😀"), [0, 4, 5]);
        assert_eq!(visible(&rows, "数据"), [0, 1, 2, 3, 4, 5]);
        assert_eq!(visible(&rows, "2"), [0, 1, 2, 3]);
        let selected = |shown: &[usize]| {
            selection
                .visible_entries(&rows, shown)
                .iter()
                .map(|r| r.path.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            selected(&subset),
            [rows[1].path.clone(), rows[2].path.clone()]
        );
        assert_eq!(
            top_level(&selected(&visible(&rows, ""))),
            [rows[1].path.clone(), rows[4].path.clone()]
        );
        assert_eq!(selection.anchor, Some(rows[2].path.clone()));
    }
    #[test]
    fn filtered_ranges_and_parent_dedup() {
        let rows = ["src", "src/child", "src/note", "src2"].map(|s| Row {
            path: s.into(),
            depth: usize::from(s.contains('/')),
            folder: s == "src",
            expanded: s == "src",
        });
        assert_eq!(visible(&rows, "CHILD"), [0, 1]);
        assert_eq!(visible(&rows, "src"), [0, 1, 2, 3]);
        let shown = visible(&rows, "");
        let mut sel = Selection::default();
        assert!(sel.click(&rows, &shown, &rows[0].path, false, false));
        assert!(!sel.click(&rows, &shown, &rows[2].path, false, true));
        assert!(!sel.click(&rows, &shown, &rows[3].path, true, false));
        assert_eq!(sel.items.len(), 4);
        assert_eq!(
            top_level(&sel.items.into_iter().collect::<Vec<_>>()),
            [PathBuf::from("src"), PathBuf::from("src2")]
        );
    }
}
