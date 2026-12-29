use super::{Analysis, Syntax, utf16_offsets};
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};

macro_rules! words {
    ($file:literal) => {
        LazyLock::new(|| include_str!($file).split_whitespace().collect())
    };
}
static KEYWORDS: LazyLock<HashSet<&str>> = words!("keywords.txt");
static TYPES: LazyLock<HashSet<&str>> = words!("types.txt");
static FUNCTIONS: LazyLock<HashSet<&str>> = words!("functions.txt");

struct Paint {
    offsets: Vec<usize>,
    result: Analysis,
}
impl Paint {
    fn add(&mut self, start: usize, end: usize, role: usize) {
        if start < end && !self.offsets.is_empty() {
            let location = self.offsets[start];
            self.result
                .spans
                .push([location, self.offsets[end] - location, role]);
        }
    }
}
pub(super) fn analyze(lang: Syntax, source: &str) -> Analysis {
    let mut p = Paint {
        offsets: utf16_offsets(source),
        result: Analysis::default(),
    };
    match lang {
        Syntax::Sql => sql(source, &mut p),
        Syntax::Vue => vue(source, &mut p),
        Syntax::Env => env(source, &mut p),
        _ => {}
    }
    p.result
}

fn sql(s: &str, p: &mut Paint) {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)--[^\r\n]*|#[^\r\n]*|/\*.*?(?:\*/|\z)|['"`]|\$(?:[A-Za-z_][A-Za-z0-9_]*)?\$|[0-9]+|\.[0-9]|[\pL_][\pL\pN_$]*"#).unwrap()
    });
    // Match the right boundary in the same expression. Checking it afterward
    // would miss a shorter valid prefix, e.g. the integer in "1.2name".
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A(0[xX][0-9a-fA-F]+|(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)(?:[^\pL\pN_$]|\z)").unwrap()
    });
    static UNICODE_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\pL\pN]").unwrap());
    let is_word = |c: char| {
        c.is_ascii_alphanumeric()
            || matches!(c, '_' | '$')
            || (!c.is_ascii() && UNICODE_WORD.is_match(c.encode_utf8(&mut [0; 4])))
    };
    let mut i = 0;
    while let Some(m) = TOKENS.find_at(s, i) {
        let token = m.as_str();
        i = m.end();
        let role = match token.as_bytes()[0] {
            b'-' | b'#' | b'/' => 0,
            b'$' => {
                i = s[i..].find(token).map_or(s.len(), |n| i + n + token.len());
                2
            }
            quote @ (b'\'' | b'"' | b'`') => {
                let bytes = s.as_bytes();
                while i < bytes.len() {
                    let c = bytes[i];
                    i += 1;
                    if c == quote {
                        if bytes.get(i) == Some(&quote) {
                            i += 1
                        } else {
                            break;
                        }
                    } else if c == b'\\' && quote == b'\'' && i < bytes.len() {
                        i += 1
                    }
                }
                if quote != b'\'' {
                    continue;
                }
                2
            }
            b'0'..=b'9' | b'.' => {
                // A preceding identifier blocks the dot but not the digits
                // after it. A failed integer can't restart inside a digit run.
                if token.starts_with('.') {
                    i = m.start() + 1;
                }
                if s[..m.start()].chars().next_back().is_some_and(is_word) {
                    continue;
                }
                let Some(captures) = NUMBER.captures(&s[m.start()..]) else {
                    continue;
                };
                i = m.start() + captures.get(1).unwrap().end();
                1
            }
            _ => {
                let word = token.to_lowercase();
                if FUNCTIONS.contains(word.as_str()) && s[i..].trim_start().starts_with('(') {
                    4
                } else if KEYWORDS.contains(word.as_str()) {
                    5
                } else if TYPES.contains(word.as_str()) {
                    6
                } else {
                    continue;
                }
            }
        };
        p.add(m.start(), i, role);
    }
}

fn vue(s: &str, p: &mut Paint) {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"//[^\n]*|<!--|"[^"\n]*"|'[^'\n]*'|`[^`\n]*`|</?[\w.-]+|[:@]?[\w$-]+"#)
            .unwrap()
    });
    static END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"-->|\n").unwrap());
    let (mut i, mut unclosed_until) = (0, 0);
    while let Some(m) = TOKENS.find_at(s, i) {
        i = m.end();
        let role = match m.as_str().as_bytes()[0] {
            b'/' => 0,
            b'<' if m.as_str() == "<!--" => {
                // A missing terminator must not cost a scan to the end of the
                // line for every additional opener. Fall back to normal tokens
                // after '<' as the Foundation pattern does.
                if i > unclosed_until {
                    match END.find_at(s, i) {
                        Some(end) if end.as_str() == "-->" => {
                            i = end.end();
                            p.add(m.start(), i, 0);
                            continue;
                        }
                        end => unclosed_until = end.map_or(s.len(), |m| m.end()),
                    }
                }
                i = m.start() + 1;
                continue;
            }
            b'<' => 6,
            b'"' | b'\'' | b'`' => 2,
            _ => {
                vue_names(s, m, p);
                continue;
            }
        };
        p.add(m.start(), i, role);
    }
}

// A run may contain several keywords (if-else), or just the suffix may
// qualify as a method (x-load(), $t()). Eligibility for a call or attribute
// only depends on the end of this run. Never rescan an entire long name.
fn vue_names(s: &str, run: regex::Match<'_>, p: &mut Paint) {
    static KEYWORD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A(import|export|default|from|const|let|var|function|return|await|async|if|else|new|type|interface)(?:[^\w\p{Cf}]|\z)").unwrap()
    });
    static IGNORED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{Mn}\p{Me}\p{Cf}]").unwrap());
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w").unwrap());
    let ignored = |c: char| !c.is_ascii() && IGNORED.is_match(c.encode_utf8(&mut [0; 4]));
    // Like Foundation's word boundary, skip nonspacing marks and format
    // characters at word edges, but keep them in the original UTF-16 range.
    let mut previous = s[..run.start()]
        .chars()
        .rev()
        .find(|&c| !ignored(c))
        .is_some_and(|c| {
            c.is_ascii_alphanumeric()
                || c == '_'
                || (!c.is_ascii() && WORD.is_match(c.encode_utf8(&mut [0; 4])))
        });
    let value = run.as_str();
    let tail = &s[run.end()..];
    let suffix = |idx: Option<usize>| idx.map_or(0, |n| n + 1);
    let method = tail
        .trim_start()
        .starts_with('(')
        .then(|| suffix(value.rfind(['-', ':', '@'])));
    let attribute = tail.starts_with('=').then(|| suffix(value.rfind('$')));
    let mut consumed = 0;
    for (offset, c) in value.char_indices() {
        if offset < consumed {
            continue;
        }
        let word = !matches!(c, '-' | ':' | '@' | '$');
        let skip = ignored(c);
        let boundary = !skip && word != previous;
        if !skip {
            previous = word;
        }
        let start = run.start() + offset;
        if boundary {
            if c.is_ascii_lowercase()
                && let Some(keyword) = KEYWORD.captures(&s[start..])
            {
                let end = keyword.get(1).unwrap().end();
                p.add(start, start + end, 5);
                consumed = offset + end;
                continue;
            }
            if method.is_some_and(|i| offset >= i) {
                p.add(start, run.end(), 4);
                return;
            }
        }
        if attribute.is_some_and(|i| offset >= i) {
            p.add(start, run.end(), 3);
            return;
        }
    }
}
pub(super) fn environment(s: &str, colors: bool) -> Analysis {
    if colors {
        return analyze(Syntax::Env, s);
    }
    // Oversized environment files and examples need key locations, not a
    // byte-to-UTF16 map and color ranges for every value in the file.
    let mut p = Paint {
        offsets: Vec::new(),
        result: Analysis::default(),
    };
    env(s, &mut p);
    p.result
}
fn env(s: &str, p: &mut Paint) {
    static KEY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[\p{Zs}\t]*(?:(export)[\p{Zs}\t]+)?([A-Za-z_][A-Za-z0-9_.-]*)[\p{Zs}\t]*=[\p{Zs}\t]*").unwrap()
    });
    let mut quote = None;
    let mut base = 0;
    let mut units = 0;
    for (row, raw) in crate::text::lines(s).enumerate() {
        let line = raw.trim_end_matches(crate::text::LINE_END);
        let row_start = units;
        if p.offsets.is_empty() {
            units += raw.encode_utf16().count();
        }
        let offset = base;
        base += raw.len();
        let mut start = 0;
        let mut skip = 0;
        if quote.is_none() {
            let Some(cap) = KEY.captures(line) else {
                let trimmed = line.trim_start();
                if trimmed.starts_with('#') {
                    p.add(offset + line.len() - trimmed.len(), offset + line.len(), 0)
                }
                continue;
            };
            if let Some(m) = cap.get(1) {
                p.add(offset + m.start(), offset + m.end(), 5)
            }
            let key = cap.get(2).unwrap();
            p.add(offset + key.start(), offset + key.end(), 6);
            p.result.symbols.push(super::Symbol {
                name: key.as_str().to_owned(),
                line: row + 1,
                location: p
                    .offsets
                    .get(offset + key.start())
                    .copied()
                    .unwrap_or_else(|| row_start + line[..key.start()].encode_utf16().count()),
                is_type: false,
            });
            start = cap.get(0).unwrap().end();
            if let Some(c @ ('\'' | '"' | '`')) = line[start..].chars().next() {
                quote = Some(c);
                skip = 1
            }
        }
        let mut escaped = false;
        let mut whitespace = true;
        let mut end = line.len();
        for (j, c) in line[start + skip..].char_indices() {
            if escaped {
                escaped = false;
                whitespace = false;
                continue;
            }
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                    whitespace = true
                } else if c == '\\' && q != '\'' {
                    escaped = true
                }
            } else {
                if c == '#' && whitespace {
                    end = start + skip + j;
                    break;
                }
                escaped = c == '\\';
                whitespace = c.is_whitespace();
            }
        }
        p.add(
            offset + start,
            offset + start + line[start..end].trim_end().len(),
            2,
        );
        p.add(offset + end, offset + line.len(), 0);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sql_quoted_and_comments() {
        let source = "SELECT count(*), $tag$ -- 😀 SELECT $tag$, 'it''s', `from`, 0xff /* from */";
        let a = Syntax::Sql.analyze(source);
        assert_eq!(
            a.spans.iter().map(|x| x[2]).collect::<Vec<_>>(),
            [5, 4, 2, 2, 1, 0]
        );
    }
    #[test]
    fn env_keys_skip_multiline_and_values() {
        let a = Syntax::Env.analyze("export A='foo\nB=test\n' # hi\nA=123\n");
        assert_eq!(a.symbols.len(), 2);
        assert_eq!(a.symbols[1].line, 4);
        assert_eq!(a.symbols[1].name, "A");
    }
    #[test]
    fn vue_tags() {
        let a = Syntax::Vue.analyze("<p :key=\"id\">{{ f() }}</p>");
        assert_eq!(
            a.spans.iter().map(|x| x[2]).collect::<Vec<_>>(),
            [6, 3, 2, 4, 6]
        );
    }
}
