//! A snapshot of searchable paths. No open handles or document contents.
use super::*;
use crate::{collation::Name, watch::Names};
use std::{cmp::Reverse, collections::BinaryHeap, sync::Arc};

struct Entry {
    path: PathBuf,
    lower: String,
    basename: usize,
    depth: usize,
}

pub struct FileIndex(Vec<Arc<Entry>>);

fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}

fn collect(
    root: &Path,
    mut stack: Vec<PathBuf>,
    files: &mut Vec<PathBuf>,
    cancel: &AtomicBool,
) -> io::Result<()> {
    while let Some(dir) = stack.pop() {
        check(cancel)?;
        let rows = match files::unsorted_entries(root, &dir, 0, || cancel.load(Ordering::Relaxed)) {
            Ok(rows) => rows,
            Err(error)
                if dir.as_os_str().is_empty() || error.kind() == io::ErrorKind::Interrupted =>
            {
                return Err(error);
            }
            Err(_) => continue,
        };
        for row in rows {
            if row.folder {
                stack.push(row.path)
            } else {
                files.push(row.path)
            }
        }
    }
    Ok(())
}

fn ordered(files: Vec<PathBuf>, cancel: &AtomicBool) -> io::Result<Vec<Arc<Entry>>> {
    // Sort bounded runs, then merge. A cancelled job never has to wait
    // for a whole-project Foundation sort or key conversion.
    const RUN: usize = 1024;
    objc2::rc::autoreleasepool(|_| {
        let mut keys = Vec::with_capacity(files.len());
        for path in files {
            check(cancel)?;
            keys.push((Name::path(&path), path));
        }
        let mut queues = Vec::new();
        let mut heap = BinaryHeap::new();
        for (i, run) in keys.chunks_mut(RUN).enumerate() {
            check(cancel)?;
            run.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut stream = run.iter_mut();
            if let Some((key, _)) = stream.next() {
                heap.push(Reverse((&*key, i, 0usize)))
            }
            queues.push(stream);
        }
        let mut order = Vec::new();
        while let Some(Reverse((_, i, j))) = heap.pop() {
            check(cancel)?;
            order.push(i * RUN + j);
            if let Some((key, _)) = queues[i].next() {
                heap.push(Reverse((&*key, i, j + 1)))
            }
        }
        let mut entries = Vec::with_capacity(keys.len());
        for index in order {
            check(cancel)?;
            let path = std::mem::take(&mut keys[index].1);
            let lower = crate::collation::display_key(&path.to_string_lossy().to_lowercase());
            let basename = lower.rfind('/').map_or(0, |i| i + 1);
            let depth = path.iter().count();
            entries.push(Arc::new(Entry {
                path,
                lower,
                basename,
                depth,
            }));
        }
        Ok(entries)
    })
}
impl FileIndex {
    pub fn build(root: &Path, cancel: &AtomicBool) -> io::Result<Self> {
        let mut paths = vec![];
        collect(root, vec![PathBuf::new()], &mut paths, cancel)?;
        ordered(paths, cancel).map(Self)
    }

    pub fn refresh(&self, root: &Path, names: &Names, cancel: &AtomicBool) -> io::Result<Self> {
        check(cancel)?;
        let Some(changes) = names.paths() else {
            return Self::build(root, cancel);
        };
        let mut pending = Vec::new();
        let mut directories = Vec::new();
        for path in changes {
            check(cancel)?;
            if path
                .ancestors()
                .skip(1)
                .any(|parent| changes.contains(parent))
            {
                continue;
            }
            let Ok(full) = files::checked(root, path) else {
                // Lost names, non-canonical event spelling and symlink
                // substitutions must never add a foreign path.
                if root.join(path).exists() {
                    return Self::build(root, cancel);
                }
                continue;
            };
            if let Ok(m) = full.symlink_metadata() {
                if m.is_file() {
                    pending.push(path.clone())
                } else if m.is_dir() && !path.ends_with(".git") && !path.ends_with("node_modules") {
                    directories.push(path.clone())
                }
            }
        }
        collect(root, directories, &mut pending, cancel)?;
        let mut unchanged = Vec::with_capacity(self.0.len());
        for entry in &self.0 {
            check(cancel)?;
            if !entry.path.ancestors().any(|dir| changes.contains(dir)) {
                unchanged.push(entry.clone());
            }
        }
        // Keep the original order and matching keys of all unaffected
        // entries. Only changed paths require localized comparisons.
        let added = ordered(pending, cancel)?;
        objc2::rc::autoreleasepool(|_| {
            let mut merged = Vec::with_capacity(unchanged.len() + added.len());
            let mut prior = unchanged.into_iter();
            for entry in added {
                check(cancel)?;
                let key = Name::path(&entry.path);
                let n = prior.as_slice().partition_point(|e| {
                    Name::path(&e.path)
                        .cmp(&key)
                        .then(e.path.cmp(&entry.path))
                        .is_lt()
                });
                merged.extend(prior.by_ref().take(n));
                merged.push(entry);
            }
            merged.extend(prior);
            Ok(Self(merged))
        })
    }

    pub fn lookup(&self, pattern: &str, folder: &str, cancel: &AtomicBool) -> io::Result<Results> {
        let scope = scope_parts(folder);
        let query = crate::collation::display_key(&pattern.to_lowercase());
        let tokens = query.split_whitespace().collect::<Vec<_>>();
        // The index already carries the localized path order. Keep only the
        // best LIMIT entries and one bit recording whether more were found.
        let mut best = std::collections::BinaryHeap::new();
        let mut more = false;
        for (i, entry) in self.0.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if !in_scope(&entry.path, &scope) {
                continue;
            }
            let name = &entry.lower[entry.basename..];
            if let Some(score) = tokens
                .iter()
                .map(|token| rank(token, name, &entry.lower))
                .sum::<Option<usize>>()
            {
                best.push((score, entry.depth, i));
                if best.len() > LIMIT {
                    more = true;
                    best.pop();
                }
            }
        }
        let hits = best
            .into_sorted_vec()
            .into_iter()
            .map(|(_, _, i)| Hit::file(self.0[i].path.clone()))
            .collect();
        Ok(Results { hits, more })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incremental_rename_ignores_links_and_matches_a_fresh_index() -> io::Result<()> {
        use crate::watch::Changes;
        use std::fs;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let cancel = AtomicBool::new(false);
        for name in ["资料/原名", "target", "node_modules", "src", ".git"] {
            fs::create_dir_all(root.join(name))?
        }
        for name in [
            "资料/原名/文档9.rs",
            "资料/原名/文档11.rs",
            "node_modules/skip.js",
            ".git/info",
            "target/one",
            "src/main.rs",
        ] {
            fs::write(root.join(name), "")?;
        }
        let initial = FileIndex::build(&root, &cancel)?;
        let untouched = initial
            .0
            .iter()
            .find(|e| e.path == Path::new("src/main.rs"))
            .unwrap();
        fs::rename(root.join("资料/原名"), root.join("资料/新名"))?;
        fs::remove_file(root.join("target/one"))?;
        fs::write(root.join("target/two"), "")?;
        std::os::unix::fs::symlink(root.join("src"), root.join("alias"))?;
        let mut changes = Changes::default();
        for name in [
            "资料/原名",
            "资料/新名",
            "资料/新名/文档9.rs",
            "target/one",
            "target/two",
            "node_modules/skip.js",
            ".git/info",
        ] {
            changes.record(Path::new(name));
        }
        let next = initial.refresh(&root, changes.names(), &cancel)?;
        assert!(next.0.iter().any(|entry| Arc::ptr_eq(untouched, entry)));
        let paths = |idx: &FileIndex| {
            idx.0
                .iter()
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(&next), paths(&FileIndex::build(&root, &cancel)?));
        assert_eq!(paths(&next).len(), 4);
        changes.record(Path::new("alias"));
        assert_eq!(
            paths(&next.refresh(&root, changes.names(), &cancel)?),
            paths(&next)
        );
        fs::write(root.join("new.rs"), "")?;
        changes.rescan();
        assert_eq!(
            paths(&next.refresh(&root, changes.names(), &cancel)?).len(),
            5
        );
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            next.refresh(&root, changes.names(), &cancel)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
        Ok(())
    }
    #[test]
    fn reuses_paths_refreshes_and_bounds_ranked_results() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        std::fs::create_dir(root.join("Src"))?;
        for n in 0..205 {
            std::fs::write(root.join(format!("Src/name{n}.rs")), "")?;
        }
        let cancel = AtomicBool::new(false);
        let index = FileIndex::build(&root, &cancel)?;
        std::fs::write(root.join("name.rs"), "")?;
        let list = index.lookup("name", "src", &cancel)?;
        assert!(list.more);
        assert_eq!(list.hits.len(), LIMIT);
        assert_eq!(list.hits[199].path, Path::new("Src/name199.rs"));
        assert!(
            !index
                .lookup("name.rs", "", &cancel)?
                .hits
                .iter()
                .any(|h| h.path == Path::new("name.rs"))
        );
        let fresh = FileIndex::build(&root, &cancel)?;
        assert_eq!(
            fresh.lookup("name.rs", "", &cancel)?.hits[0].path,
            Path::new("name.rs")
        );
        cancel.store(true, Ordering::Relaxed);
        assert!(fresh.lookup("name", "", &cancel).is_err());
        assert!(FileIndex::build(&root, &cancel).is_err());
        Ok(())
    }
}
