//! BASIC declaration queries and editor color roles. TextKit consumes UTF-16 ranges.
pub mod environment;
mod lex;
use std::{path::Path, sync::LazyLock};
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
pub struct ParseCache(Option<(Syntax, std::sync::Arc<str>, tree_sitter::Tree)>);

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
        let tree = match previous {
            Some((language, old, tree)) if language == self && &*old == source => tree,
            Some((language, old, mut tree)) if language == self => {
                tree.edit(&edit(&old, source));
                let Some(parsed) = parser.parse(source, Some(&tree)) else {
                    return result;
                };
                parsed
            }
            _ => {
                let Some(parsed) = parser.parse(source, None) else {
                    return result;
                };
                parsed
            }
        };
        let offsets = utf16_offsets(source);
        for (query, symbols) in [(&rules.colors, false), (&rules.symbols, true)] {
            let mut cursor = QueryCursor::new();
            let mut matches = cursor.captures(query, tree.root_node(), source.as_bytes());
            while let Some((found, index)) = matches.next() {
                let cap = found.captures[*index];
                let role = query.capture_names()[cap.index as usize];
                let range = cap.node.byte_range();
                let start = offsets[range.start];
                let end = offsets[range.end];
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
        cache.0 = Some((self, source.into(), tree));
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
