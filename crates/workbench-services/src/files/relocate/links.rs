use super::*;
static MODULES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?s)/\*.*?\*/|//[^\r\n]*|(?:\b(?:from|import)\s*|\b(?:require|import)\s*\(\s*)['"](\.{1,2}/[^'"\r\n]+)['"]|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\x60[^\x60]*\x60"##).unwrap()
});
static HTML: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?is)<!--.*?-->|\b(?:href|src)\s*=\s*['"]([^'"]+)['"]"##).unwrap()
});
static MARKDOWN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?s)\x60{3}.*?\x60{3}|\x60[^\x60]*\x60|\]\(\s*<?([^)\s>]+)"##).unwrap()
});
static CSS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"(?is)/\*.*?\*/|\burl\(\s*['"]?([^)'" \r\n]+)"##).unwrap());
const SCRIPT: &[&str] = &["js", "jsx", "ts", "tsx", "mjs", "cjs", "vue"];
pub fn supported(ext: &str) -> bool {
    SCRIPT.contains(&ext) || matches!(ext, "md" | "markdown" | "html" | "htm" | "css")
}
fn relative(from: &Path, to: &Path) -> String {
    let common = from.iter().zip(to).take_while(|(a, b)| a == b).count();
    let mut result = PathBuf::new();
    for _ in from.iter().skip(common) {
        result.push("..")
    }
    result.extend(to.iter().skip(common));
    result.to_string_lossy().into_owned()
}
pub fn rewrite(root: &Path, old: &Path, new: &Path, doc: &Document) -> String {
    let ext = extension(&doc.path);
    let moving = doc.path == old;
    let parent = root.join(doc.path.parent().unwrap());
    let from = if moving {
        root.join(new.parent().unwrap())
    } else {
        parent.clone()
    };
    let mut edits = BTreeMap::new();
    for (pattern, enabled, module) in [
        (&*MODULES, SCRIPT.contains(&ext.as_str()), true),
        (
            &*HTML,
            matches!(ext.as_str(), "vue" | "html" | "htm"),
            false,
        ),
        (&*MARKDOWN, matches!(ext.as_str(), "md" | "markdown"), false),
        (&*CSS, matches!(ext.as_str(), "vue" | "css"), false),
    ] {
        if !enabled {
            continue;
        }
        for cap in pattern.captures_iter(&doc.text) {
            let Some(m) = cap.get(1) else { continue };
            let value = m.as_str();
            let path = value.split(['?', '#']).next().unwrap_or_default();
            if path.is_empty()
                || path.starts_with(['/', '@', '~'])
                || path.contains([':', '\\', '{'])
            {
                continue;
            }
            let mut raw = parent.clone();
            for part in Path::new(path).components() {
                match part {
                    Component::Normal(c) => raw.push(c),
                    Component::ParentDir => {
                        raw.pop();
                    }
                    _ => {}
                }
            }
            let target = if raw == root.join(old) {
                root.join(new)
            } else if module
                && old
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| SCRIPT.contains(&ext))
                && raw == root.join(old.with_extension(""))
                && !raw.exists()
            {
                root.join(new.with_extension(""))
            } else if moving {
                raw
            } else {
                continue;
            };
            let mut link = relative(&from, &target);
            if !link.starts_with("../") && (module || path.starts_with("./")) {
                link.insert_str(0, "./")
            }
            link.push_str(&value[path.len()..]);
            edits.insert((m.start(), m.end()), link);
        }
    }
    replace(&doc.text, edits)
}
