//! BASIC declaration queries and editor color roles. TextKit consumes UTF-16 ranges.
pub mod environment;
mod lex;
use std::{
    ops::Range,
    path::Path,
    sync::{Arc, LazyLock},
};
use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator};

pub const MAX_BYTES: usize = 256 * 1024;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Syntax {
    Java,
    Js,
    Ts,
    Tsx,
    Sql,
    Vue,
    Env,
}
#[derive(Default, Debug, PartialEq)]
pub struct Analysis {
    pub spans: Vec<[usize; 3]>,
    pub symbols: Vec<Symbol>,
}
#[derive(Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub line: usize,
    pub location: usize,
    pub is_type: bool,
}

#[derive(Clone, Default)]
pub struct ParseCache(Option<Parsed>);

#[derive(Clone)]
struct Parsed {
    language: Syntax,
    source: Arc<str>,
    tree: tree_sitter::Tree,
    // Compact UTF-16 spans, shared while an edit is being processed.
    colors: Arc<[[u32; 3]]>,
}

struct PaintEdit {
    bytes: Range<usize>,
    prefix: usize,
    suffix: usize,
    shift: isize,
    previous: Arc<[[u32; 3]]>,
}

// The bundled color patterns never combine two top-level statements.
// Restrict a query only when both parses agree on the enclosing statement
// and Tree-sitter reports no structural changes outside it. Symbols always
// get a fresh query (including the 300-symbol cutoff and line numbers).
fn enclosing(tree: &tree_sitter::Tree, start: usize, end: usize) -> Option<Range<usize>> {
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let mut node = root.descendant_for_byte_range(start, end)?;
    while let Some(parent) = node.parent() {
        if parent == root {
            return (node.start_byte() < start && end < node.end_byte()).then(|| node.byte_range());
        }
        node = parent;
    }
    None
}
fn units(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.encode_utf16().count()
    }
}
impl Parsed {
    fn paint_edit(
        &self,
        old: Range<usize>,
        source: &str,
        tree: &tree_sitter::Tree,
        change: &tree_sitter::InputEdit,
    ) -> Option<PaintEdit> {
        let bytes = enclosing(tree, change.start_byte, change.new_end_byte)?;
        if old.start != bytes.start
            || self.source.len() - old.end != source.len() - bytes.end
            || self
                .tree
                .changed_ranges(tree)
                .any(|r| r.start_byte < bytes.start || r.end_byte > bytes.end)
        {
            return None;
        }
        let start = units(&source[..bytes.start]);
        let end = start + units(&self.source[old]);
        let prefix = self.colors.partition_point(|s| (s[0] as usize) < start);
        let suffix = self.colors.partition_point(|s| (s[0] as usize) < end);
        let shift = (units(&source[bytes.clone()]) + start) as isize - end as isize;
        Some(PaintEdit {
            bytes,
            prefix,
            suffix,
            shift,
            previous: self.colors.clone(),
        })
    }
}
impl PaintEdit {
    fn restore(&self, output: &mut Analysis, which: Range<usize>, shift: isize) {
        output
            .spans
            .extend(self.previous[which].iter().map(|&[start, len, role]| {
                [
                    (start as usize)
                        .checked_add_signed(shift)
                        .expect("span after edited statement"),
                    len as usize,
                    role as usize,
                ]
            }));
    }
}

fn point(text: &str) -> tree_sitter::Point {
    let row = text.bytes().filter(|&b| b == b'\n').count();
    let col = text
        .rsplit_once('\n')
        .map_or(text.len(), |(_, tail)| tail.len());
    tree_sitter::Point::new(row, col)
}

fn edit(old: &str, new: &str) -> tree_sitter::InputEdit {
    // Compare scalars so identical leading bytes of different emoji never
    // produce a split code point. Tree-sitter columns here count UTF-8 bytes.
    let start_byte = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let tail = old[start_byte..]
        .chars()
        .rev()
        .zip(new[start_byte..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let old_end_byte = old.len() - tail;
    let new_end_byte = new.len() - tail;
    tree_sitter::InputEdit {
        start_byte,
        old_end_byte,
        new_end_byte,
        start_position: point(&old[..start_byte]),
        old_end_position: point(&old[..old_end_byte]),
        new_end_position: point(&new[..new_end_byte]),
    }
}

struct Rules {
    language: Language,
    colors: Query,
    symbols: Query,
}
impl Rules {
    fn new(language: Language, colors: &str, symbols: &str) -> Self {
        let colors = Query::new(&language, colors).expect("bundled color query");
        let symbols = Query::new(&language, symbols).expect("bundled symbol query");
        Self {
            language,
            colors,
            symbols,
        }
    }
}
macro_rules! query {
    ($($part:literal),+) => {concat!($(include_str!(concat!("syntax/",$part,".scm"))),+)};
}
static JAVA: LazyLock<Rules> = LazyLock::new(|| {
    Rules::new(
        tree_sitter_java::LANGUAGE.into(),
        query!("java"),
        query!("javaSymbols"),
    )
});
static JS: LazyLock<Rules> = LazyLock::new(|| {
    Rules::new(
        tree_sitter_javascript::LANGUAGE.into(),
        query!("javaScript", "jsx"),
        query!("scriptSymbols"),
    )
});
static TS: LazyLock<Rules> = LazyLock::new(|| {
    Rules::new(
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        query!("javaScript", "typeScript"),
        query!("scriptSymbols", "typedSymbols"),
    )
});
static TSX: LazyLock<Rules> = LazyLock::new(|| {
    Rules::new(
        tree_sitter_typescript::LANGUAGE_TSX.into(),
        query!("javaScript", "typeScript", "jsx"),
        query!("scriptSymbols", "typedSymbols"),
    )
});

impl Syntax {
    pub fn detect(file: &Path) -> Option<Self> {
        let name = file.file_name()?.to_str()?;
        if name == ".env" || name.starts_with(".env.") {
            return Some(Self::Env);
        }
        match file.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "java" => Some(Self::Java),
            "js" | "jsx" | "mjs" | "cjs" => Some(Self::Js),
            "ts" | "mts" | "cts" => Some(Self::Ts),
            "tsx" => Some(Self::Tsx),
            "sql" => Some(Self::Sql),
            "vue" => Some(Self::Vue),
            "env" => Some(Self::Env),
            _ => None,
        }
    }
    pub fn has_symbols(self) -> bool {
        matches!(self, Self::Java | Self::Js | Self::Ts | Self::Tsx)
    }
    pub fn analyze(self, source: &str) -> Analysis {
        self.update(source, &mut ParseCache::default())
    }
    pub fn update(self, source: &str, cache: &mut ParseCache) -> Analysis {
        let previous = cache.0.take();
        let mut result = Analysis::default();
        if source.is_empty() || source.len() > MAX_BYTES {
            return result;
        }
        let rules = match self {
            Self::Java => &*JAVA,
            Self::Js => &*JS,
            Self::Ts => &*TS,
            Self::Tsx => &*TSX,
            _ => return lex::analyze(self, source),
        };
        let mut parser = Parser::new();
        if parser.set_language(&rules.language).is_err() {
            return result;
        }
        let mut paint = None;
        let tree = match previous {
            Some(old) if old.language == self && &*old.source == source => old.tree,
            Some(mut old) if old.language == self => {
                let change = edit(&old.source, source);
                let range = if old.colors.is_empty() {
                    None
                } else {
                    enclosing(&old.tree, change.start_byte, change.old_end_byte)
                };
                old.tree.edit(&change);
                let Some(parsed) = parser.parse(source, Some(&old.tree)) else {
                    return result;
                };
                paint = range.and_then(|r| old.paint_edit(r, source, &parsed, &change));
                parsed
            }
            _ => {
                let Some(parsed) = parser.parse(source, None) else {
                    return result;
                };
                parsed
            }
        };
        let offsets = (!source.is_ascii()).then(|| utf16_offsets(source));
        let offset = |i: usize| offsets.as_ref().map_or(i, |v| v[i]);
        for (query, symbols) in [(&rules.colors, false), (&rules.symbols, true)] {
            let mut cursor = QueryCursor::new();
            if !symbols && let Some(edit) = &paint {
                result.spans.reserve(edit.previous.len());
                edit.restore(&mut result, 0..edit.prefix, 0);
                cursor.set_byte_range(edit.bytes.clone());
            }
            let mut matches = cursor.captures(query, tree.root_node(), source.as_bytes());
            while let Some((found, index)) = matches.next() {
                let cap = found.captures[*index];
                let role = query.capture_names()[cap.index as usize];
                let range = cap.node.byte_range();
                let start = offset(range.start);
                let end = offset(range.end);
                if end <= start {
                    continue;
                }
                if symbols {
                    if result.symbols.last().is_some_and(|s| s.location == start) {
                        continue;
                    }
                    let Some(name) = source.get(range) else {
                        continue;
                    };
                    let name = String::from_utf16_lossy(
                        &name.encode_utf16().take(160).collect::<Vec<_>>(),
                    );
                    result.symbols.push(Symbol {
                        name,
                        line: cap.node.start_position().row + 1,
                        location: start,
                        is_type: role == "type",
                    });
                    if result.symbols.len() == 300 {
                        break;
                    }
                } else {
                    let color = match role {
                        "keyword" => 5,
                        "modifier" | "annotation" => 3,
                        "type" => 6,
                        "method" => 4,
                        "string" => 2,
                        "number" => 1,
                        "comment" => 0,
                        _ => continue,
                    };
                    result.spans.push([start, end - start, color]);
                }
            }
        }
        if let Some(edit) = paint {
            edit.restore(&mut result, edit.suffix..edit.previous.len(), edit.shift);
        }
        let colors = if source.len() >= 16 * 1024 && result.spans.len() <= 32768 {
            result.spans.iter().map(|s| s.map(|n| n as u32)).collect()
        } else {
            Arc::default()
        };
        cache.0 = Some(Parsed {
            language: self,
            source: source.into(),
            tree,
            colors,
        });
        result
    }
}
fn utf16_offsets(source: &str) -> Vec<usize> {
    let mut offsets = vec![0; source.len() + 1];
    let mut index = 0;
    for (i, c) in source.char_indices() {
        offsets[i] = index;
        index += c.len_utf16();
    }
    offsets[source.len()] = index;
    offsets
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incremental_unicode_multiline_and_grammar_changes() {
        let mut cache = ParseCache::default();
        let original = "/* 😀 */\r\nclass 示例 { void run() { done(); } }\n";
        let changed = original.replace('😀', "😁");
        for text in [
            String::new(),
            original.into(),
            changed.clone(),
            changed.replace('😁', "🨁"),
            changed.replace("*/", "new line\n"),
            changed.replace("done()", "结束()"),
            original.into(),
            String::new(),
        ] {
            assert_eq!(
                Syntax::Java.update(&text, &mut cache),
                Syntax::Java.analyze(&text)
            );
        }
        for (lang, text) in [
            (Syntax::Js, "const f=()=>42"),
            (Syntax::Ts, "const f=()=>42"),
            (
                Syntax::Tsx,
                "const wrap=<T,>(v:T)=><Panel title=\"标题\">{format<T>(v)}<Icon /></Panel>",
            ),
            (
                Syntax::Tsx,
                "const wrap=<T,>(v:T)=><Panel title=\"标题\">{format<T>(v)}<Badge /></Panel>",
            ),
        ] {
            assert_eq!(lang.update(text, &mut cache), lang.analyze(text));
            assert!(cache.0.is_some());
        }
    }
    #[test]
    fn incremental_colors_match_fresh_queries_at_boundaries_and_after_parse_errors() {
        for (lang, body) in [
            (Syntax::Java, "class 示例 { void run() { done(1); } }\n"),
            (Syntax::Js, "export function test() { return fn(1); }\n"),
            (
                Syntax::Ts,
                "export function test(): number { return fn(1); }\n",
            ),
            (
                Syntax::Tsx,
                "const Test = () => <View title=\"😀\">{fn(1)}</View>;\n",
            ),
        ] {
            let text = body.repeat(530);
            let mut cache = ParseCache::default();
            lang.update(&text, &mut cache);
            assert!(!cache.0.as_ref().unwrap().colors.is_empty());
            for (line, insert) in [
                (0, "12345"),
                (201, "'😀e\u{301}'"),
                (350, "\n变量"),
                (529, ""),
                (5, "/*"),
                (10, "3*/"),
                (90, "42"),
            ] {
                let mut next = text.clone();
                let i = line * body.len() + body.find('1').unwrap();
                next.replace_range(i..i + 1, insert);
                for source in [&next, &text] {
                    assert_eq!(lang.update(source, &mut cache), lang.analyze(source));
                }
            }
        }
    }
    #[test]
    fn all_grammars_and_unicode() {
        for (lang, body, name) in [
            (Syntax::Java, "class Demo { void run() {} }", "Demo"),
            (Syntax::Js, "function demo() {return 1}", "demo"),
            (Syntax::Ts, "interface User { x:number }", "User"),
            (Syntax::Tsx, "const View=()=> <p/>", "View"),
        ] {
            let source = format!("// 😀\n{body}");
            let result = lang.analyze(&source);
            assert_eq!(result.spans[0], [0, 5, 0]);
            assert_eq!(result.symbols[0].name, name);
            assert_eq!(result.symbols[0].line, 2);
            assert_eq!(
                result.symbols[0].location,
                source[..source.find(name).unwrap()].encode_utf16().count()
            );
        }
    }
    #[test]
    fn bounds() {
        assert!(
            Syntax::Java
                .analyze(&" ".repeat(MAX_BYTES + 1))
                .spans
                .is_empty()
        );
        assert_eq!(
            Syntax::Js
                .analyze(&"function a(){}\n".repeat(310))
                .symbols
                .len(),
            300
        );
    }
}

#[cfg(test)]
mod parity;
