// Discover executables only. Never run a project-supplied script as a probe.
use std::{
    env,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

fn executable(path: &Path) -> bool {
    path.is_absolute()
        && path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
pub fn discover() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/bin"));
    }
    for dir in dirs {
        let cli = dir.join("codex");
        if !executable(&cli) {
            continue;
        }
        let Ok(real) = cli.canonicalize() else {
            continue;
        };
        if real.ends_with("bin/codex.js") {
            // Use npm's native package so Finder launch does not depend on a login-shell PATH.
            let native = real.parent()?.parent()?.join(
                "node_modules/@openai/codex-darwin-arm64/vendor/aarch64-apple-darwin/bin/codex",
            );
            if executable(&native) {
                return native.canonicalize().ok();
            }
        }
        return Some(cli);
    }
    None
}

pub fn draft(name: &str, body: &str, selection: Option<(usize, usize)>) -> String {
    let lines: Vec<_> = body.lines().collect();
    let (start, end) = selection
        .filter(|(a, b)| *a > 0 && a <= b && *b <= lines.len())
        .unwrap_or((1, lines.len().min(4)));
    let excerpt = lines[start - 1..end].join("\n");
    let mut text: String = excerpt.chars().take(280).collect();
    if excerpt.chars().count() > 280 {
        text.push_str("…（已截断）");
    }
    format!("请检查以下内容并提出建议。\nresources/{name} · 第 {start}–{end} 行\n{text}")
}

/// Match ProjectCodexDraft's reflected Swift strings, including controls
/// that otherwise look like line breaks or bidirectional text in a terminal.
pub(super) fn quoted(text: &str) -> String {
    use icu_properties::{CodePointMapData, props::GeneralCategory};
    use std::fmt::Write;
    let categories = CodePointMapData::<GeneralCategory>::new();
    let mut result = String::with_capacity(text.len() + 2);
    result.push('"');
    for c in text.chars() {
        match c {
            '\0' => result.push_str("\\0"),
            '\t' => result.push_str("\\t"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '"' | '\'' | '\\' => {
                result.push('\\');
                result.push(c);
            }
            _ if c.is_control() => write!(result, "\\u{{{:02X}}}", c as u32).unwrap(),
            '\u{2028}' | '\u{2029}' => write!(result, "\\u{{{:x}}}", c as u32).unwrap(),
            _ if c >= '\u{ad}' && categories.get(c) == GeneralCategory::Format => {
                write!(result, "\\u{{{:x}}}", c as u32).unwrap()
            }
            _ => result.push(c),
        }
    }
    result.push('"');
    result
}

fn escaped(text: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let end = text
        .grapheme_indices(true)
        .nth(3000)
        .map_or(text.len(), |(i, _)| i);
    quoted(&text[..end])
}

pub(super) fn failure_log(text: &str) -> &str {
    use unicode_segmentation::UnicodeSegmentation;
    let start = text
        .grapheme_indices(true)
        .rev()
        .nth(2999)
        .map_or(0, |(i, _)| i);
    &text[start..]
}

pub fn task_failure(name: &str, status: Option<i32>, output: &str) -> String {
    let result = status.map(|v| format!(" (exit {v})")).unwrap_or_default();
    format!(
        "Task failed: {}{result}  Output: {}",
        escaped(name),
        escaped(output)
    )
}

pub fn reference(path: &Path, text: &str, range: Option<(usize, usize)>) -> String {
    let (location, excerpt) = selection(path, text, range);
    let mut draft = format!("File: {}", escaped(&location));
    if !excerpt.is_empty() {
        draft.push_str(&format!("  Selected text: {}", escaped(excerpt)));
    }
    draft
}

pub fn selection<'a>(
    path: &Path,
    text: &'a str,
    range: Option<(usize, usize)>,
) -> (String, &'a str) {
    let path = path.display().to_string();
    let file = || (path.clone(), "");
    let Some((start, end)) = range.filter(|(a, b)| a <= b) else {
        return file();
    };
    let mut offset = 0;
    let mut from = None;
    for (byte, ch) in text
        .char_indices()
        .chain(std::iter::once((text.len(), '\0')))
    {
        if offset == start {
            from = Some(byte);
        }
        if offset == end {
            let Some(from) = from else { return file() };
            let line = 1 + text[..from].bytes().filter(|&c| c == b'\n').count();
            let location = format!("{path}:{line}");
            return (location, &text[from..byte]);
        }
        offset += ch.len_utf16();
        if offset > end {
            break;
        }
    }
    file()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_utf16_reference_never_adds_neighboring_text() {
        let file = Path::new("目录/a.rs");
        let text = "😀\n前中文\n后";
        let draft = reference(file, text, Some((4, 7)));
        assert!(
            draft.contains("a.rs:2")
                && draft.contains("中文")
                && !draft.contains(['前', '后', '\n'])
        );
        assert_eq!(
            reference(file, text, Some((1, 2))),
            reference(file, text, None)
        );
        assert!(!reference(file, text, Some((4, 4))).contains("Selected"));
    }
    #[test]
    fn both_draft_sources_escape_controls() {
        let selection = "one\r\ntwo\x1b[0m";
        let text = format!("{}{selection}", "\n".repeat(16));
        let file = reference(
            Path::new("docs/指南.md"),
            &text,
            Some((16, text.encode_utf16().count())),
        );
        let job = task_failure("Tests", Some(1), "error\ncheck");
        assert!(file.contains("docs/指南.md:17") && file.contains("Selected text"));
        assert!(job.contains("exit 1") && job.contains("error"));
        for draft in [file, job] {
            assert!(!draft.chars().any(char::is_control));
        }
    }
    #[test]
    fn no_relative_executable() {
        assert!(!executable(Path::new("./codex")))
    }
    #[test]
    fn draft_is_bounded_and_has_no_terminal_return() {
        let s = draft("示例", "一\n二\n三", Some((2, 3)));
        assert!(s.ends_with("二\n三") && s.contains("2–3"));
        assert!(draft("示例", &"中".repeat(301), None).ends_with("（已截断）"));
    }
    #[test]
    fn draft_matches_reflected_swift_and_foundation() {
        assert_eq!(
            quoted(
                "a'b\"\\\0\t\n\r\u{1}\u{1b}\u{7f}\u{85}\u{ad}\u{200b}\u{2028}\u{2029}\u{202e}\u{feff}e\u{301}👨‍👩‍👧‍👦"
            ),
            r#""a\'b\"\\\0\t\n\r\u{01}\u{1B}\u{7F}\u{85}\u{ad}\u{200b}\u{2028}\u{2029}\u{202e}\u{feff}é👨\u{200d}👩\u{200d}👧\u{200d}👦""#
        );
    }
    #[test]
    fn draft_limits_count_extended_graphemes() {
        for unit in ["e\u{301}", "👩🏽‍💻", "🇨🇳", "\r\n"] {
            let body = unit.repeat(3000);
            assert_eq!(failure_log(&format!("前{body}")), body);
            assert_eq!(escaped(&format!("{body}后")), quoted(&body));
        }
    }
}
