//! Only key names, source locations and color ranges leave the parser.
use super::{Analysis, lex};
use crate::files::{Document, operations::ReviewedEntry};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// At most one .env.example per open editor. Never retain values.
#[derive(Clone, Default)]
pub struct ExampleKeys(Option<(ReviewedEntry, Instant, Arc<[String]>)>);

impl ExampleKeys {
    fn read(&mut self, root: &Path, path: &Path) -> Arc<[String]> {
        let stamp = ReviewedEntry::capture(root, path).ok();
        if let Some((old, at, keys)) = &self.0
            && Some(old) == stamp.as_ref()
            && at.elapsed() < Duration::from_secs(3)
        {
            return keys.clone();
        }
        self.0 = None;
        let Ok(doc) = Document::read(root, path) else {
            return Arc::default();
        };
        let keys: Arc<[String]> = lex::environment(&doc.text, false)
            .symbols
            .into_iter()
            .map(|v| v.name)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if let Some(stamp) = stamp
            && stamp.verify(root, path).is_ok()
        {
            self.0 = Some((stamp, Instant::now(), keys.clone()));
        }
        keys
    }
}
use std::{collections::BTreeSet, path::Path};

#[derive(Default)]
pub struct Environment {
    pub duplicates: BTreeSet<String>,
    pub missing: Vec<String>,
}
pub fn is_environment(path: &Path) -> bool {
    path.file_name()
        .and_then(|v| v.to_str())
        .is_some_and(|n| n == ".env" || n.starts_with(".env."))
}
impl Environment {
    pub fn analyze(root: &Path, path: &Path, text: &str) -> (Analysis, Self) {
        Self::analyze_cached(root, path, text, &mut ExampleKeys::default())
    }
    pub fn analyze_cached(
        root: &Path,
        path: &Path,
        text: &str,
        example_keys: &mut ExampleKeys,
    ) -> (Analysis, Self) {
        let analysis = lex::environment(text, text.len() <= super::MAX_BYTES);
        let mut report = Self::default();
        let mut seen = BTreeSet::new();
        for key in &analysis.symbols {
            if !seen.insert(&key.name) {
                report.duplicates.insert(key.name.clone());
            }
        }
        let example = path.with_file_name(".env.example");
        if example != path {
            report.missing = example_keys
                .read(root, &example)
                .iter()
                .filter(|k| !seen.contains(*k))
                .cloned()
                .collect();
        }
        (analysis, report)
    }
}
#[test]
fn keys_only_with_unicode_and_multiline() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::fs::write(root.join(".env.example"), "B=\nA=\nC=\nC=\n").unwrap();
    let prefix = "A='😀\nB=x\n'\nexport ";
    let (a, r) = Environment::analyze(&root, Path::new(".env.local"), &format!("{prefix}A=1"));
    assert_eq!(a.symbols.len(), 2);
    assert_eq!(a.symbols[1].location, prefix.encode_utf16().count());
    assert_eq!(r.missing, ["B", "C"]);
    assert!(r.duplicates.contains("A"));
    assert!(!is_environment(Path::new("example.env")));
}
#[test]
fn example_keys_exclude_multiline_assignments() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::fs::write(root.join(".env.example"), "PORT=\nAPI_KEY=\nCACHE_HOST=\n").unwrap();
    let text = "# 配置🙂\nexport PORT=5178\nPORT=8080\nMESSAGE=\"one\nFAKE_KEY=ignored\ntwo\"\nAPI_KEY='local'";
    let (analysis, report) = Environment::analyze(&root, Path::new(".env"), text);
    let keys = analysis
        .symbols
        .iter()
        .map(|s| (s.name.as_str(), s.line))
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        [("PORT", 2), ("PORT", 3), ("MESSAGE", 4), ("API_KEY", 7)]
    );
    assert_eq!(report.missing, ["CACHE_HOST"]);
    assert_eq!(report.duplicates, BTreeSet::from(["PORT".into()]));
    let at = analysis.symbols[0].location;
    assert_eq!(
        String::from_utf16(&text.encode_utf16().collect::<Vec<_>>()[at..at + 4]).unwrap(),
        "PORT"
    );
}

#[test]
fn report_offsets_match_coloring_across_foundation_lines() {
    let source = "A='😀\rFAKE=7\r'\r\n\u{a0}export\u{2003}B=1\u{85}C=2\u{2028}D=3\u{2029}E=4\n";
    let report = lex::environment(source, false);
    let painted = lex::environment(source, true);
    assert!(report.spans.is_empty());
    assert_eq!(report.symbols, painted.symbols);
    assert_eq!(
        report
            .symbols
            .iter()
            .map(|s| (s.name.as_str(), s.line))
            .collect::<Vec<_>>(),
        [("A", 1), ("B", 4), ("C", 5), ("D", 6), ("E", 7)]
    );
    for s in &report.symbols {
        let start = source.rfind(&format!("{}=", s.name)).unwrap();
        assert_eq!(s.location, source[..start].encode_utf16().count());
    }
}

#[test]
fn large_file_retains_keys_without_painting_or_following_example_link() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::fs::write(root.join("other"), "MISSING=1").unwrap();
    std::os::unix::fs::symlink("other", root.join(".env.example")).unwrap();
    let header = format!("A='{}'\nexport ", "😀".repeat(super::MAX_BYTES / 4));
    let (analysis, report) =
        Environment::analyze(&root, Path::new(".env"), &format!("{header}A=x"));
    assert_eq!(analysis.symbols[1].location, header.encode_utf16().count());
    assert_eq!(report.duplicates, BTreeSet::from(["A".into()]));
    assert!(analysis.spans.is_empty() && report.missing.is_empty());
}

#[test]
fn cached_example_reuses_only_keys_and_invalidates_replace_delete_and_link() -> std::io::Result<()>
{
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let mut cache = ExampleKeys::default();
    let example = Path::new(".env.example");
    let path = root.join(example);
    std::fs::write(&path, "PORT=private\n")?;
    let keys = cache.read(&root, example);
    assert_eq!(keys.as_ref(), ["PORT"]);
    assert!(Arc::ptr_eq(&keys, &cache.read(&root, example)));
    std::fs::write(root.join("next"), "HOST=private\n")?;
    std::fs::rename(root.join("next"), &path)?;
    assert_eq!(cache.read(&root, example).as_ref(), ["HOST"]);
    std::fs::remove_file(&path)?;
    assert!(cache.read(&root, example).is_empty());
    std::fs::write(root.join("other"), "OUTSIDE=x\n")?;
    std::os::unix::fs::symlink(root.join("other"), &path)?;
    assert!(cache.read(&root, example).is_empty());
    Ok(())
}
