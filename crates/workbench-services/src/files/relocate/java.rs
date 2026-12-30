use super::*;
static LITERALS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?s)/\*.*?\*/|//[^\r\n]*|""".*?"""|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'"##)
        .unwrap()
});
static PACKAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"\bpackage\s+([\w$.]+)\s*;"##).unwrap());
static IMPORTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"\bimport\s+(?:static\s+)?([\w$.*]+)\s*;"##).unwrap());
static DECLARATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"\b(?:class|record|interface|enum)\s+([\w$]+)"##).unwrap());
static IDENTIFIER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r##"[\p{L}_$][\w$]*"##).unwrap());
use std::collections::BTreeSet;
static VALID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\pL_$][\w$]*$").unwrap());
const RESERVED: &str = "abstract assert boolean break byte case catch char class const continue default do double else enum extends false final finally float for goto if implements import instanceof int interface long native new null package private protected public return short static strictfp super switch synchronized this throw throws transient true try void volatile while _";
fn masked(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    for m in LITERALS.find_iter(text) {
        bytes[m.range()].fill(b' ')
    }
    String::from_utf8(bytes).unwrap()
}
fn boundary(code: &str, i: usize) -> bool {
    !code[..i]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))
}
pub struct Java {
    old: String,
    new: String,
    name: String,
    peers: BTreeSet<String>,
    original: std::sync::Arc<crate::files::FileBytes>,
}
impl Java {
    pub fn new(root: &Path, doc: &Document, to: &Path) -> io::Result<Option<Self>> {
        let code = masked(&doc.text);
        let Some(c) = PACKAGE.captures(&code) else {
            return Ok(None);
        };
        let old = c[1].to_owned();
        let name = stem(&doc.path).to_owned();
        let parent = doc.path.parent().unwrap();
        let mut base = parent;
        let invalid = || Error::other("Java 文件路径与包名或类型声明不匹配");
        for part in old.split('.').rev() {
            if base.file_name().and_then(|s| s.to_str()) != Some(part) {
                return Err(invalid());
            }
            base = base.parent().ok_or_else(invalid)?;
        }
        let parts = to
            .parent()
            .unwrap()
            .strip_prefix(base)
            .map_err(|_| invalid())?
            .iter()
            .map(|v| v.to_str().unwrap_or_default())
            .collect::<Vec<_>>();
        if parts.is_empty()
            || parts
                .iter()
                .any(|v| !VALID.is_match(v) || RESERVED.split_whitespace().any(|word| word == *v))
            || !DECLARATION.captures_iter(&code).any(|c| c[1] == name)
        {
            return Err(invalid());
        }
        let peers = entries(root, parent, 0)?
            .into_iter()
            .filter(|row| {
                !row.folder
                    && row.path != doc.path
                    && row.path.extension().is_some_and(|v| v == "java")
            })
            .map(|row| stem(&row.path).to_owned())
            .collect();
        Ok(Some(Self {
            old,
            new: parts.join("."),
            name,
            peers,
            original: doc.bytes.clone(),
        }))
    }
    pub fn rewrite(&self, root: &Path, doc: &Document, moving: bool) -> io::Result<String> {
        let code = masked(&doc.text);
        let package = PACKAGE.captures(&code);
        let current = package.as_ref().map(|c| &c[1]).unwrap_or_default();
        let imports = IMPORTS
            .captures_iter(&code)
            .map(|c| c[1].to_owned())
            .collect::<BTreeSet<_>>();
        let wildcard = imports.contains(&format!("{}.*", self.old));
        let imported = |name: &str| imports.iter().any(|s| s.ends_with(&format!(".{name}")));
        let mut edits = BTreeMap::new();
        let mut additions = Vec::new();
        let qualified = format!("{}.{}", self.old, self.name);
        let updated = format!("{}.{}", self.new, self.name);
        let names = IDENTIFIER
            .find_iter(&code)
            .filter(|m| boundary(&code, m.start()))
            .map(|m| m.as_str())
            .collect::<BTreeSet<_>>();
        if moving {
            if doc.bytes != self.original {
                return Err(Error::other("Java 文件已在扫描期间更改"));
            }
            let p = package
                .as_ref()
                .and_then(|c| c.get(1))
                .ok_or_else(|| Error::other("Java 包名已改变"))?;
            edits.insert((p.start(), p.end()), self.new.clone());
            for peer in &self.peers {
                if !wildcard && names.contains(peer.as_str()) && !imported(peer) {
                    additions.push(format!("{}.{peer}", self.old))
                }
            }
        } else {
            let declares = DECLARATION.captures_iter(&code).any(|c| c[1] == self.name);
            if declares && (current == self.old || current == self.new) {
                return Err(Error::other("目标包存在同名类型"));
            }
            let local = root
                .join(doc.path.parent().unwrap())
                .join(format!("{}.java", self.name));
            let shadow = wildcard && current != self.old && local.exists();
            if current != self.new
                && !shadow
                && (current == self.old || wildcard)
                && !declares
                && !imported(&self.name)
                && names.contains(self.name.as_str())
            {
                additions.push(updated.clone())
            }
        }
        for (start, _) in code.match_indices(&qualified) {
            let end = start + qualified.len();
            if boundary(&code, start)
                && !code[end..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$')
            {
                edits.insert((start, end), updated.clone());
            }
        }
        if !additions.is_empty() {
            let pos = package.and_then(|c| c.get(0)).map_or(0, |m| m.end());
            let prefix = if pos > 0 { "\n\n" } else { "" };
            edits.insert(
                (pos, pos),
                format!("{prefix}import {};\n", additions.join(";\nimport ")),
            );
        }
        Ok(replace(&doc.text, edits))
    }
}
