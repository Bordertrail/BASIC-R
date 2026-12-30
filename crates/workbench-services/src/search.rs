//! Project search does not invoke a shell or honor per-user ignore files.
use crate::files::{self, Document};
use sha2::{Digest, Sha256};
mod index;
mod literal;
#[cfg(test)]
mod parity;
mod process;
mod scanner;
pub use index::FileIndex;
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const LIMIT: usize = 200;
pub fn scope_folder(root: &Path, folder: &Path) -> Result<String, &'static str> {
    let invalid = "请选择此项目内的文件夹。";
    // Foundation's standardizedFileURL expresses /private/var and /private/tmp
    // without /private. Only translate a system alias of the *root*. Resolving
    // the selected directory itself would silently allow interior symlinks.
    let relative = if let Ok(relative) = folder.strip_prefix(root) {
        relative
    } else {
        let system = root.strip_prefix("/private").map_err(|_| invalid)?;
        if !["var", "tmp", "etc"]
            .iter()
            .any(|alias| system.starts_with(alias))
        {
            return Err(invalid);
        }
        let alias = Path::new("/").join(system);
        let relative = folder.strip_prefix(&alias).map_err(|_| invalid)?;
        if alias.canonicalize().as_deref().ok() != Some(root) {
            return Err(invalid);
        }
        relative
    };
    if !files::checked(root, relative).is_ok_and(|p| p.is_dir()) {
        return Err(invalid);
    }
    if relative.iter().any(|p| p == ".git" || p == "node_modules") {
        return Err("项目搜索已排除此文件夹。");
    }
    relative.to_str().map(str::to_owned).ok_or(invalid)
}
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Query {
    pub text: bool,
    pub pattern: String,
    pub folder: String,
    pub case: bool,
    pub regex: bool,
}
#[derive(Clone, Debug)]
pub struct Hit {
    diagnostic: Option<crate::tasks::Location>,
    pub path: PathBuf,
    pub line: usize,
    pub snippet: String,
    column: usize,
    width: usize,
    folded: bool,
    signature: [u8; 32],
    regex: bool,
}
#[derive(Default, Clone)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub more: bool,
}

// Swift String matches whole extended grapheme clusters. The keys have
// canonical composition, but the path stored in a Hit keeps its spelling.
fn contains_token(value: &str, token: &str) -> Option<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    if value.is_ascii() {
        return value.find(token);
    }
    if !value.contains(token) {
        return None;
    }
    value.grapheme_indices(true).find_map(|(i, _)| {
        let suffix = value[i..].strip_prefix(token)?;
        let end = value.len() - suffix.len();
        (end == value.len()
            || value[i..]
                .grapheme_indices(true)
                .any(|(j, _)| j == token.len()))
        .then_some(i)
    })
}

fn rank(token: &str, name: &str, path: &str) -> Option<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    if name == token {
        return Some(0);
    }
    if let Some(i) = contains_token(name, token) {
        return Some(if i == 0 { 1 } else { 2 });
    }
    if contains_token(path, token).is_some() {
        return Some(3);
    }
    if name.is_ascii() {
        let mut letters = name.bytes();
        return (token.is_ascii()
            && token.len() > 1
            && token.bytes().all(|c| letters.any(|v| v == c)))
        .then_some(5);
    }
    let mut letters = name.graphemes(true);
    let mut needle = token.graphemes(true);
    let first = needle.next()?;
    let second = needle.next()?;
    (letters.any(|c| c == first)
        && letters.any(|c| c == second)
        && needle.all(|c| letters.any(|v| v == c)))
    .then_some(5)
}
fn scope_key(value: &str) -> String {
    crate::collation::display_key(&literal::fold(value))
}
fn in_scope(path: &Path, folder: &[String]) -> bool {
    let mut parents = path.parent().unwrap_or(Path::new("")).iter();
    folder.iter().all(|f| {
        parents
            .next()
            .is_some_and(|part| scope_key(&part.to_string_lossy()) == *f)
    })
}
fn lines(text: &str, regex: bool) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        if at >= text.len() {
            return None;
        }
        let start = at;
        let rest = &text[at..];
        let len = if regex {
            rest.find('\n')
        } else {
            rest.find(crate::text::LINE_END)
        }
        .unwrap_or(rest.len());
        at += len;
        if let Some(c) = text[at..].chars().next() {
            at += c.len_utf8();
            if c == '\r' && text[at..].starts_with('\n') {
                at += 1
            }
        }
        Some((
            start,
            rest[..len].strip_suffix('\r').unwrap_or(&rest[..len]),
        ))
    })
}
pub struct PreviewLine {
    pub number: usize,
    pub text: String,
    pub highlight: std::ops::Range<usize>,
}

// AppKit offsets count UTF-16 units. Round starts down to a scalar boundary.
// Search snippets also expand to include complete graphemes at both edges.
fn bounds(line: &str, at: usize, before: usize, size: usize) -> std::ops::Range<usize> {
    let mut start = at;
    let mut units = 0;
    for (index, c) in line[..at].char_indices().rev() {
        start = index;
        units += c.len_utf16();
        if units >= before {
            break;
        }
    }
    units = 0;
    for (offset, c) in line[start..].char_indices() {
        units += c.len_utf16();
        if units > size {
            return start..start + offset;
        }
    }
    start..line.len()
}
fn snippet(line: &str, at: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let range = bounds(line, at, 45, 180);
    let mut start = 0;
    let mut end = line.len();
    for (i, _) in line.grapheme_indices(true) {
        if i <= range.start {
            start = i
        }
        if i >= range.end {
            end = i;
            break;
        }
    }
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        line[start..end].trim(),
        if end < line.len() { "…" } else { "" }
    )
}
fn byte_offset(text: &str, units: usize) -> Option<usize> {
    let mut remaining = units;
    for (i, c) in text.char_indices() {
        if remaining == 0 {
            return Some(i);
        }
        remaining = remaining.checked_sub(c.len_utf16())?;
    }
    (remaining == 0).then_some(text.len())
}

fn signature(text: &str, folded: bool) -> [u8; 32] {
    if folded {
        Sha256::digest(literal::fold(text)).into()
    } else {
        Sha256::digest(text).into()
    }
}
impl Hit {
    fn verified(&self, line: &str) -> Option<std::ops::Range<usize>> {
        let start = byte_offset(line, self.column)?;
        let end = start + byte_offset(&line[start..], self.width)?;
        (signature(&line[start..end], self.folded) == self.signature).then_some(start..end)
    }
    pub fn diagnostic(at: crate::tasks::Location) -> Self {
        Self {
            path: at.path.clone(),
            line: at.line,
            column: 0,
            width: 0,
            folded: false,
            signature: [0; 32],
            snippet: String::new(),
            regex: false,
            diagnostic: Some(at),
        }
    }

    pub fn selection(&self, text: &str) -> (usize, usize) {
        if let Some(at) = &self.diagnostic {
            return (at.caret(text), 0);
        }
        let Some((offset, line)) = lines(text, self.regex).nth(self.line.saturating_sub(1)) else {
            return (text.encode_utf16().count(), 0);
        };
        let start = text[..offset].encode_utf16().count();
        if self.verified(line).is_some() {
            (start + self.column, self.width)
        } else {
            (start, 0)
        }
    }
    pub fn context(&self, root: &Path) -> io::Result<Vec<PreviewLine>> {
        let doc = Document::read(root, &self.path)?;
        Ok(self.context_in(&doc.text, 0))
    }
    fn context_in(&self, text: &str, base: usize) -> Vec<PreviewLine> {
        let first = self.line.saturating_sub(5);
        let context: Vec<_> = lines(text, self.regex)
            .enumerate()
            .skip(first - base)
            .take(self.line.saturating_add(4) - first)
            .map(|(i, (_, line))| {
                let i = i + base;
                let verified = if i + 1 == self.line {
                    self.verified(line)
                } else {
                    None
                };
                let at = verified.as_ref().map_or(0, |r| r.start);
                let range = bounds(line, at, 36, 240);
                let prefix = if range.start > 0 { "…" } else { "" };
                let start = prefix.len() + at - range.start;
                let length = verified.map_or(0, |r| r.end.min(range.end) - at);
                PreviewLine {
                    number: i + 1,
                    text: format!(
                        "{}{}{}",
                        prefix,
                        &line[range.clone()],
                        if range.end < line.len() { "…" } else { "" }
                    ),
                    highlight: start..start + length,
                }
            })
            .collect();
        if context.iter().any(|line| line.number == self.line) {
            context
        } else {
            Vec::new()
        }
    }
}

const CONTEXT_STRIDE: usize = 64;
#[derive(Default, Clone)]
pub struct ContextCache(Option<std::sync::Arc<ContextFile>>);
struct ContextFile {
    root: PathBuf,
    stamp: files::operations::ReviewedEntry,
    regex: bool,
    text: String,
    blocks: Vec<u32>,
}
impl ContextCache {
    /// One bounded text file, only for the lifetime of this query. The
    /// document opened for a jump/replace still comes directly from disk.
    pub fn preview(&mut self, root: &Path, hit: &Hit) -> io::Result<Vec<PreviewLine>> {
        let Ok(stamp) = files::operations::ReviewedEntry::capture(root, &hit.path) else {
            self.0 = None;
            return hit.context(root);
        };
        if self
            .0
            .as_ref()
            .is_none_or(|f| f.stamp != stamp || f.regex != hit.regex || f.root != root)
        {
            self.0 = None;
            let text = Document::read(root, &hit.path)?.text;
            if stamp.verify(root, &hit.path).is_err() {
                return hit.context(root);
            }
            let blocks = lines(&text, hit.regex)
                .step_by(CONTEXT_STRIDE)
                .map(|(pos, _)| pos as u32)
                .collect();
            self.0 = Some(std::sync::Arc::new(ContextFile {
                stamp,
                root: root.to_owned(),
                regex: hit.regex,
                text,
                blocks,
            }));
        }
        let file = self.0.as_ref().unwrap();
        let block = hit.line.saturating_sub(5) / CONTEXT_STRIDE;
        let Some(&start) = file.blocks.get(block) else {
            return Ok(vec![]);
        };
        Ok(hit.context_in(&file.text[start as usize..], block * CONTEXT_STRIDE))
    }
}

fn scope_parts(folder: &str) -> Vec<String> {
    folder
        .trim()
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .map(scope_key)
        .collect()
}
impl Hit {
    fn file(path: PathBuf) -> Self {
        Self {
            diagnostic: None,
            path,
            line: 0,
            column: 0,
            width: 0,
            folded: false,
            signature: [0; 32],
            snippet: String::new(),
            regex: false,
        }
    }
}

/// Resolve the folder once, before walking. An existing exact directory
/// wins even on a case-sensitive volume containing a second spelling.
fn search_roots(
    root: &Path,
    folder: &str,
    scope: &[String],
    cancel: &AtomicBool,
) -> io::Result<Vec<PathBuf>> {
    if scope.is_empty() {
        return Ok(vec![PathBuf::new()]);
    }
    let exact = Path::new(folder);
    if !exact.iter().any(|p| p == ".git" || p == "node_modules")
        && files::checked(root, exact).is_ok_and(|p| p.is_dir())
    {
        return Ok(vec![exact.to_owned()]);
    }
    let mut parents = vec![PathBuf::new()];
    for part in scope {
        let mut next = Vec::new();
        for parent in parents {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let entries = match files::entries(root, &parent, 0) {
                Ok(entries) => entries,
                Err(err) if parent.as_os_str().is_empty() => return Err(err),
                Err(_) => continue,
            };
            next.extend(
                entries
                    .into_iter()
                    .filter(|entry| {
                        entry.folder
                            && entry
                                .path
                                .file_name()
                                .is_some_and(|name| scope_key(&name.to_string_lossy()) == *part)
                    })
                    .map(|entry| entry.path),
            );
        }
        if next.is_empty() {
            return Ok(next);
        }
        parents = next;
    }
    Ok(parents)
}
impl Query {
    pub fn run(&self, root: &Path, recent: &[PathBuf], cancel: &AtomicBool) -> io::Result<Results> {
        self.run_with(root, recent, cancel, |_| {})
    }
    pub fn run_with(
        &self,
        root: &Path,
        recent: &[PathBuf],
        cancel: &AtomicBool,
        progress: impl FnMut(&Results),
    ) -> io::Result<Results> {
        process::check(cancel)?;
        if self.text {
            let program = std::env::current_exe()?.with_file_name("basic-r-rg");
            #[cfg(any(debug_assertions, test))]
            let program = if program
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|n| n == "MacOS")
            {
                program
            } else {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/ripgrep/rg")
            };
            return self.search_text_with(&program, root, recent, cancel, progress);
        }
        if !self.pattern.trim().is_empty() || recent.is_empty() {
            return FileIndex::build(root, cancel)?.lookup(&self.pattern, &self.folder, cancel);
        }
        let scope = scope_parts(&self.folder);
        let mut out = Results::default();
        let mut seen = HashSet::new();
        for path in recent {
            process::check(cancel)?;
            if in_scope(path, &scope)
                && !path.parent().is_some_and(|p| {
                    p.iter()
                        .any(|part| part == ".git" || part == "node_modules")
                })
                && seen.insert(path)
                && files::checked(root, path).is_ok_and(|p| p.is_file())
            {
                if out.hits.len() == LIMIT {
                    out.more = true;
                    break;
                }
                out.hits.push(Hit::file(path.clone()));
            }
        }
        Ok(out)
    }
    /// Explicit executable for the standalone benchmark. App queries always
    /// resolve their helper beside the running binary, never from the project.
    #[doc(hidden)]
    pub fn search_text_with(
        &self,
        program: &Path,
        root: &Path,
        recent: &[PathBuf],
        cancel: &AtomicBool,
        progress: impl FnMut(&Results),
    ) -> io::Result<Results> {
        scanner::run(program, root, self, recent, cancel, progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn numeric_paths_follow_finder_but_recent_preserves_order() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let recent = [PathBuf::from("模块10.txt"), PathBuf::from("模块2.txt")];
        for path in &recent {
            fs::write(root.join(path), "sample")?
        }
        fs::create_dir(root.join("目录12"))?;
        let rows = files::entries(&root, Path::new(""), 0)?;
        assert!(rows.last().unwrap().folder);
        assert_eq!(rows[1].path, recent[1]);
        let cancel = AtomicBool::new(false);
        let query = Query {
            pattern: "模块".into(),
            ..Default::default()
        };
        let hits = query.run(&root, &recent, &cancel)?.hits;
        assert_eq!(hits[0].path, recent[1]);
        assert_eq!(
            Query::default().run(&root, &recent, &cancel)?.hits[0].path,
            recent[0]
        );
        Ok(())
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn directory_panel_system_alias_does_not_follow_project_links() -> io::Result<()> {
        let dir = tempfile::tempdir_in("/private/tmp")?;
        let root = dir.path().canonicalize()?;
        let alias = Path::new("/tmp").join(root.file_name().unwrap());
        let sub = "文档 A";
        fs::create_dir(root.join(sub))?;
        fs::create_dir(root.join("node_modules"))?;
        std::os::unix::fs::symlink(root.join(sub), root.join("link"))?;
        assert_eq!(scope_folder(&root, &alias), Ok(String::new()));
        assert_eq!(scope_folder(&root, &alias.join(sub)), Ok(sub.to_owned()));
        assert_eq!(
            scope_folder(&root, &alias.join("node_modules")),
            Err("项目搜索已排除此文件夹。")
        );
        for invalid in [
            alias.join("link"),
            alias.join(".."),
            alias.join("gone"),
            PathBuf::from("/tmp"),
        ] {
            assert!(scope_folder(&root, &invalid).is_err());
        }
        Ok(())
    }
    #[test]
    fn ranked_scope_hidden_and_recent() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        for folder in ["src", ".git", "node_modules"] {
            fs::create_dir(root.join(folder))?;
            fs::write(root.join(folder).join("DataModel.ts"), "A")?;
        }
        fs::write(root.join("dm"), "B")?;
        fs::write(root.join(".hidden"), "C")?;
        std::os::unix::fs::symlink(root.join("src"), root.join("linked"))?;
        assert_eq!(scope_folder(&root, &root), Ok(String::new()));
        assert_eq!(scope_folder(&root, &root.join("src")), Ok("src".into()));
        for rejected in [
            root.join("linked"),
            root.join(".git"),
            root.join("node_modules"),
            root.join("dm"),
            root.parent().unwrap().to_owned(),
        ] {
            assert!(scope_folder(&root, &rejected).is_err());
        }
        let mut q = Query {
            pattern: "dm".into(),
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let hits = q.run(&root, &[], &cancel)?.hits;
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].path, Path::new("dm"));
        q.folder = "SRC/.".into();
        assert_eq!(q.run(&root, &[], &cancel)?.hits.len(), 1);
        let recent = [".hidden".into(), "missing".into()];
        assert_eq!(Query::default().run(&root, &recent, &cancel)?.hits.len(), 1);
        Ok(())
    }
    #[test]
    fn scoped_text_search_excludes_siblings_and_links() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        for subdir in [
            "Straße/模块",
            "sibling/模块",
            "Straße/模块/.git",
            "Straße/模块/node_modules",
        ] {
            fs::create_dir_all(root.join(subdir))?;
            fs::write(root.join(subdir).join("a"), "needle")?;
        }
        std::os::unix::fs::symlink(root.join("sibling"), root.join("linked"))?;
        let cancel = AtomicBool::new(false);
        let recent = [
            "sibling/模块/a".into(),
            "Straße/模块/a".into(),
            "Straße/模块/a".into(),
        ];
        for regex in [false, true] {
            let mut query = Query {
                text: true,
                pattern: "needle".into(),
                regex,
                ..Default::default()
            };
            for scope in ["Straße/模块", "STRASSE/./模块", " Straße/模块/ "] {
                query.folder = scope.into();
                let result = query.run(&root, &recent, &cancel)?;
                assert_eq!(result.hits.len(), 1);
                assert_eq!(result.hits[0].path, recent[1]);
            }
            for scope in [
                "linked",
                "Straße/模块/.git",
                "Straße/模块/node_modules",
                "../sibling",
                "missing",
            ] {
                query.folder = scope.into();
                assert!(query.run(&root, &recent, &cancel)?.hits.is_empty());
            }
        }
        Ok(())
    }
    #[test]
    fn raw_search_preserves_unicode_offsets_and_literal_prefixes() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let file = Path::new("doc");
        fs::write(root.join(file), "\u{feff}first\r\n🙂Straße\r\n")?;
        let doc = Document::read(&root, file)?;
        let cancel = AtomicBool::new(false);
        for (pattern, regex) in [("STRASSE", false), ("Straße$", true)] {
            let q = Query {
                text: true,
                pattern: pattern.into(),
                regex,
                ..Default::default()
            };
            let result = q.run(&root, &[], &cancel)?;
            assert_eq!(result.hits.len(), 1);
            assert_eq!(result.hits[0].selection(&doc.text), (8, 6));
        }
        for pattern in ["ß", "a.*[b]", "(a)|{b}+?", "X # Y"] {
            fs::write(root.join(file), literal::fold(pattern))?;
            let q = Query {
                text: true,
                pattern: pattern.into(),
                ..Default::default()
            };
            assert_eq!(q.run(&root, &[], &cancel)?.hits.len(), 1);
        }
        Ok(())
    }
    #[test]
    fn truncated_hit_does_not_show_unrelated_context() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::write(root.join("file"), "first\nsecond\nneedle")?;
        let query = Query {
            text: true,
            pattern: "needle".into(),
            ..Default::default()
        };
        let results = query.run(&root, &[], &AtomicBool::new(false))?;
        fs::write(root.join("file"), "first\nsecond")?;
        assert!(results.hits[0].context(&root)?.is_empty());
        Ok(())
    }
    #[test]
    fn progress_priority_and_bounded_verified_preview() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let span = "🙂".repeat(150);
        let path = PathBuf::from("旧 [*]?.txt");
        fs::write(root.join(&path), format!("{span} needle {span}"))?;
        fs::write(root.join("a.txt"), "needle")?;
        let q = Query {
            text: true,
            pattern: "needle".into(),
            ..Default::default()
        };
        let mut first = None;
        let hits = q
            .run_with(
                &root,
                std::slice::from_ref(&path),
                &AtomicBool::new(false),
                |results| {
                    first.get_or_insert(results.hits[0].path.clone());
                },
            )?
            .hits;
        assert_eq!(first, Some(path.clone()));
        assert_eq!(hits.len(), 2);
        let line = &hits[0].context(&root)?[0];
        assert_eq!(&line.text[line.highlight.clone()], "needle");
        assert!(
            line.text.starts_with('…')
                && line.text.ends_with('…')
                && line.text.encode_utf16().count() <= 242
        );
        fs::write(root.join(path), "unrelated")?;
        assert!(hits[0].context(&root)?[0].highlight.is_empty());
        Ok(())
    }
    #[test]
    fn offsets_use_utf16_and_revalidate_matching_mode() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::write(root.join("test.txt"), "\u{feff}中文🙂 Port42\r\n\r\n")?;
        let cancel = AtomicBool::new(false);
        let mut q = Query {
            text: true,
            pattern: "Port42".into(),
            ..Default::default()
        };
        let hit = &q.run(&root, &[], &cancel)?.hits[0];
        assert_eq!(hit.selection("AB🙂 PORT42"), (5, 6));
        assert_eq!(hit.selection("ABCD🙂 Port42"), (0, 0));
        q.case = true;
        assert_eq!(
            q.run(&root, &[], &cancel)?.hits[0].selection("AB🙂 PORT42"),
            (0, 0)
        );
        q.regex = true;
        q.pattern = r"\bPort[0-9]+$".into();
        let hit = &q.run(&root, &[], &cancel)?.hits[0];
        assert_eq!(hit.selection("中文🙂 Port42"), (5, 6));
        assert_eq!(hit.selection("中文🙂 Port88"), (0, 0));
        q.pattern = "^$".into();
        let hits = q.run(&root, &[], &cancel)?.hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].selection("value\n\nother\n"), (6, 0));
        Ok(())
    }
    #[test]
    fn unicode_recheck_cap_and_cancel() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::write(
            root.join("note.md"),
            format!("前\r\n{}", "😀Abc abc\r\n".repeat(201)),
        )?;
        let mut q = Query {
            text: true,
            pattern: "abc".into(),
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let results = q.run(&root, &[], &cancel)?;
        assert!(results.more);
        assert_eq!(results.hits.len(), 200);
        let hit = &results.hits[0];
        assert_eq!(hit.selection("前\n😀Abc abc"), (4, 3));
        assert_eq!(hit.selection("前\n😀Xbc abc"), (2, 0));
        assert_eq!(hit.context(&root)?.len(), 6);
        q.regex = true;
        q.case = true;
        q.pattern = "^😀A.c".into();
        assert_eq!(
            q.run(&root, &[], &cancel)?.hits[0].selection("前\n😀Abc"),
            (2, 5)
        );
        q.pattern = "[".into();
        assert!(q.run(&root, &[], &cancel).is_err());
        assert!(
            Query::default()
                .run(&root, &[], &AtomicBool::new(true))
                .is_err()
        );
        Ok(())
    }
}
