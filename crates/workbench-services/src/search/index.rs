//! A snapshot of searchable paths. No open handles or document contents.
use super::*;

struct Entry {
    path: PathBuf,
    lower: String,
    basename: usize,
    depth: usize,
}

pub struct FileIndex(Vec<Entry>);

impl FileIndex {
    pub fn build(root: &Path, cancel: &AtomicBool) -> io::Result<Self> {
        let mut stack = vec![PathBuf::new()];
        let mut files = Vec::new();
        while let Some(dir) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let rows = match files::entries(root, &dir, 0) {
                Ok(rows) => rows,
                Err(error) if dir.as_os_str().is_empty() => return Err(error),
                Err(_) => continue,
            };
            for row in rows {
                if cancel.load(Ordering::Relaxed) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                if row.folder {
                    stack.push(row.path);
                } else {
                    files.push(row.path);
                }
            }
        }
        objc2::rc::autoreleasepool(|_| {
            files.sort_by_cached_key(|path| crate::collation::Name::path(path))
        });
        Ok(Self(
            files
                .into_iter()
                .map(|path| {
                    let lower =
                        crate::collation::display_key(&path.to_string_lossy().to_lowercase());
                    let basename = lower.rfind('/').map_or(0, |i| i + 1);
                    let depth = path.iter().count();
                    Entry {
                        path,
                        lower,
                        basename,
                        depth,
                    }
                })
                .collect(),
        ))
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
