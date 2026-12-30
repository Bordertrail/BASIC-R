use regex::Regex;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};
use unicode_segmentation::UnicodeSegmentation;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Log {
    pub text: String,
    pub links: Vec<Location>,
    // UTF-8 and UTF-16 lengths up to the last complete LF. Computed off
    // the UI thread alongside the file link offsets.
    complete: (usize, usize),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
    pub range: std::ops::Range<usize>,
}
use crate::text::{LINE_END, lines};
impl Location {
    pub fn caret(&self, text: &str) -> usize {
        let mut offset = 0;
        for (i, line) in lines(text).enumerate() {
            if i + 1 == self.line.max(1) {
                let mut col = 1;
                for g in line.trim_end_matches(LINE_END).graphemes(true) {
                    let len = g.encode_utf16().count();
                    if col + len > self.column {
                        break;
                    }
                    col += len;
                }
                return offset + col - 1;
            }
            offset += line.encode_utf16().count();
        }
        offset
    }
}
static ANSI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1B(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1B]*(?:\x07|\x1B\\))").unwrap()
});
static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^[\t\p{Zs}]*(?:\[[^\]\n]+\][\t\p{Zs}]*|(?:file:|[ew]:|[Ee]rror:|at)[\t\p{Zs}]+)*["'\x60(]?"#).unwrap()
});
static EXTENSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\.[A-Za-z][A-Za-z0-9]{0,11}").unwrap());

fn skip_spaces(s: &str) -> &str {
    s.trim_start_matches(|c: char| {
        c == '\t' || (c.is_whitespace() && !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}'))
    })
}

// Swift Regex \d in grapheme mode tests Character.isNumber. Its numeric
// characters also include Han ideographs outside the Unicode N categories.
// Cross-checked over all scalars with the macOS 15.5 SDK.
fn numeric(c: char) -> bool {
    const HAN: &str = "㐅㒃㠪㭍一七万三两九二五亖京亿什仟仨伍佰俩倆億兆兩八六十千卄卅卌叁参參叄四壱壹幺廾廿弌弍弎弐拐拾捌柒洞漆玖百皕秭肆萬貮貳贰鈎钩阡陆陌陸零參拾兩零六陸什𠀁𠁤𠃢𠄡𠤪𠦃𠦌𠦜𠫪𠫽𠬙𢎐𢦘𣬛𦉭廾";
    c.is_numeric() || (!c.is_ascii() && HAN.contains(c))
}
fn number(s: &str) -> Option<(&str, &str)> {
    let mut end = 0;
    for (n, g) in s.graphemes(true).enumerate() {
        if !g.starts_with(numeric) {
            break;
        }
        if n == 9 {
            return None;
        }
        end += g.len();
    }
    (end > 0).then(|| s.split_at(end))
}

// The optional column in :line[:column] can backtrack to a line-only
// link. The two bracketed forms require a complete line/column pair.
fn position(suffix: &str) -> Option<(usize, usize, usize)> {
    let s = suffix.strip_prefix(['"', '\'']).unwrap_or(suffix);
    let (row, col, tail) = if let Some(s) = s
        .strip_prefix(':')
        .filter(|s| !skip_spaces(s).starts_with('['))
    {
        let (row, tail) = number(s)?;
        let (col, tail) = tail
            .strip_prefix(':')
            .and_then(number)
            .unwrap_or(("", tail));
        (row, col, tail)
    } else {
        let (s, close) = if let Some(s) = s.strip_prefix(':') {
            (skip_spaces(s).strip_prefix('[')?, ']')
        } else {
            (skip_spaces(s).strip_prefix('(')?, ')')
        };
        let (row, tail) = number(s)?;
        let tail = if close == ']' {
            tail.strip_prefix(',')?
        } else {
            tail.strip_prefix([',', ':'])?
        };
        let (col, tail) = number(skip_spaces(tail))?;
        let tail = tail.strip_prefix(close)?;
        if tail.starts_with(numeric) {
            return None;
        }
        (row, col, tail)
    };
    let row = row.parse().ok().filter(|n| *n > 0)?;
    Some((row, col.parse().unwrap_or(1), suffix.len() - tail.len()))
}
fn resolve(raw: &str, root: &Path, cwd: &Path) -> Option<PathBuf> {
    if raw.len() > 4096 {
        return None;
    }
    let path = if raw.starts_with("file://") {
        let uri = url::Url::parse(raw).ok()?;
        if uri.host_str().is_some_and(|v| v != "localhost") {
            return None;
        }
        uri.to_file_path().ok()?
    } else {
        raw.into()
    };
    [cwd, root].into_iter().find_map(|dir| {
        let file = dir.join(&path).canonicalize().ok()?;
        let relative = file.strip_prefix(root).ok()?;
        if relative
            .parent()?
            .iter()
            .any(|p| p == ".git" || p == "node_modules")
            || !file.is_file()
        {
            return None;
        }
        Some(relative.to_owned())
    })
}
impl Log {
    pub fn complete_lines(&self) -> (&str, usize) {
        (&self.text[..self.complete.0], self.complete.1)
    }

    pub fn parse(output: &str, root: &Path, cwd: &Path) -> Self {
        LogParser::new(root, cwd).finish(output)
    }
}

// One run owns a bounded 128 KiB tail. Reuse only a byte-identical prefix
// ending at LF, never a partial code point, escape, or CR update. A rolling
// tail can still reuse path resolutions for lines that moved.
#[derive(Default)]
struct Prefix {
    raw: String,
    normalized: Log,
    utf16: usize,
}

pub struct LogParser<'a> {
    root: &'a Path,
    cwd: &'a Path,
    checked: std::time::Instant,
    prefix: Prefix,
    paths: std::collections::HashMap<Box<str>, Option<PathBuf>>,
    path_bytes: usize,
}

impl<'a> LogParser<'a> {
    pub fn new(root: &'a Path, cwd: &'a Path) -> Self {
        Self {
            root,
            cwd,
            checked: std::time::Instant::now(),
            prefix: Default::default(),
            paths: Default::default(),
            path_bytes: 0,
        }
    }

    pub fn update(&mut self, output: &str) -> Log {
        if self.checked.elapsed() >= std::time::Duration::from_secs(1) {
            *self = Self::new(self.root, self.cwd);
        }
        let mut prefix = std::mem::take(&mut self.prefix);
        if !output.starts_with(&prefix.raw) {
            prefix = Prefix::default();
        }
        let tail = &output[prefix.raw.len()..];
        // An OSC sequence can contain newlines. Never split such a sequence
        // across snapshots or let a partial OSC poison a later prefix.
        let cut = if tail.contains("\x1b]") || output.len() > super::MAX_OUTPUT * 3 {
            0
        } else {
            tail.rfind('\n').map_or(0, |i| i + 1)
        };
        if cut != 0 {
            self.append(&tail[..cut], &mut prefix.normalized, &mut prefix.utf16);
            prefix.raw.push_str(&tail[..cut]);
        }
        let mut log = prefix.normalized.clone();
        let mut offset = prefix.utf16;
        self.prefix = prefix;
        self.append(&tail[cut..], &mut log, &mut offset);
        log
    }

    // Revalidate every distinct path at EOF, even for a short build that
    // replaced an output file within the cache's one-second lifetime.
    pub fn finish(self, output: &str) -> Log {
        let mut parser = Self::new(self.root, self.cwd);
        drop(self);
        let mut log = Log::default();
        let mut offset = 0;
        parser.append(output, &mut log, &mut offset);
        log
    }

    fn append(&mut self, output: &str, log: &mut Log, offset: &mut usize) {
        if output.is_empty() {
            return;
        }
        let start = log.text.len();
        let clean = ANSI.replace_all(output, "");
        if clean.contains('\0') {
            log.text.push_str(&clean.replace('\0', "�"));
        } else {
            log.text.push_str(&clean);
        }
        let mut bytes = start;
        for raw in lines(&log.text[start..]) {
            let line = raw.trim_end_matches(LINE_END);
            if line.as_bytes().contains(&b'.')
                && let Some(mut link) = self.location(line)
            {
                link.range.start += *offset;
                link.range.end += *offset;
                log.links.push(link);
            }
            *offset += raw.encode_utf16().count();
            bytes += raw.len();
            if raw.ends_with('\n') {
                log.complete = (bytes, *offset);
            }
        }
    }

    fn resolve(&mut self, file: &str) -> Option<PathBuf> {
        if let Some(path) = self.paths.get(file) {
            return path.clone();
        }
        let path = resolve(file, self.root, self.cwd);
        let bytes = file.len() + path.as_ref().map_or(0, |p| p.as_os_str().len());
        if self.paths.len() >= 4096 || self.path_bytes + bytes > super::MAX_OUTPUT * 4 {
            self.paths.clear();
            self.path_bytes = 0;
        }
        self.path_bytes += bytes;
        self.paths.insert(file.into(), path.clone());
        path
    }

    fn location(&mut self, line: &str) -> Option<Location> {
        let start = PREFIX.find(line).unwrap().end();
        for ext in EXTENSION.find_iter(line) {
            if ext.start() <= start {
                continue;
            }
            let Some((row, column, span)) = position(&line[ext.end()..]) else {
                continue;
            };
            let file = &line[start..ext.end()];
            if file.len() > 4096 {
                break;
            }
            let Some(path) = self.resolve(file) else {
                continue;
            };
            return Some(Location {
                path,
                line: row,
                column,
                range: line[..start].encode_utf16().count()
                    ..line[..ext.end() + span].encode_utf16().count(),
            });
        }
        None
    }
}
