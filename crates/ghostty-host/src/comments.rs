//! TextKit selections are UTF-16 offsets. Only the touched logical lines
//! cross the bridge, and TextKit applies the result as one undoable edit.
use super::*;
use std::ops::Range;
use workbench_services::syntax::Syntax;

fn marker(path: &Path) -> Option<&'static CStr> {
    match Syntax::detect(path) {
        Some(Syntax::Env) => return Some(c"#"),
        Some(Syntax::Sql) => return Some(c"--"),
        Some(Syntax::Java | Syntax::Js | Syntax::Ts | Syntax::Tsx) => return Some(c"//"),
        _ => {}
    }
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "dockerfile" | "makefile" | ".gitignore" | ".dockerignore" | ".zshrc" | ".bashrc" | ".env"
    ) || name.starts_with(".env.")
        || name.starts_with("dockerfile.")
    {
        return Some(c"#");
    }
    match name.rsplit_once('.')?.1 {
        "py" | "pyi" | "rb" | "sh" | "zsh" | "bash" | "fish" | "yaml" | "yml" | "toml"
        | "properties" | "conf" | "r" | "pl" | "ps1" => Some(c"#"),
        "rs" | "go" | "kt" | "kts" | "gradle" | "swift" | "zig" | "c" | "h" | "cpp" | "cc"
        | "cxx" | "hpp" | "m" | "mm" | "cs" | "dart" | "jsonc" | "json5" | "scss" | "less"
        | "scala" | "php" => Some(c"//"),
        "lua" | "hs" => Some(c"--"),
        "ini" => Some(c";"),
        _ => None,
    }
}

impl Pane {
    #[cfg(debug_assertions)]
    pub fn fixture_comment(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_comment(ptr: *mut c_void) -> bool;
        }
        self.smoke && unsafe { wb_fixture_comment(self.editor()) }
    }

    pub fn set_comment_syntax(&self, path: Option<&Path>) {
        unsafe extern "C" {
            fn wb_comment_marker(editor: *mut c_void, marker: *const c_char);
        }
        let marker = path.and_then(marker).map_or(std::ptr::null(), CStr::as_ptr);
        unsafe { wb_comment_marker(self.editor(), marker) }
    }
}

fn toggle(text: &str, prefix: &str, selection: Range<usize>) -> (String, Range<usize>) {
    let lines = || text.split_inclusive(['\r', '\n', '\u{2028}', '\u{2029}']);
    fn body(line: &str) -> &str {
        line.trim_start_matches([' ', '\t'])
    }
    let mut nonempty = lines()
        .map(body)
        .filter(|s| !s.trim().is_empty())
        .peekable();
    if nonempty.peek().is_none() {
        let mut out = text.to_owned();
        if selection.is_empty() {
            let indent = text.len() - body(text).len();
            out.insert_str(indent, &format!("{prefix} "));
            let caret = indent + prefix.len() + 1;
            return (out, caret..caret);
        }
        return (out, selection);
    }
    let remove = nonempty.all(|s| s.starts_with(prefix));
    let mut result = String::with_capacity(text.len());
    let mut offsets = [selection.start, selection.end];
    let mut pos = 0;
    for line in lines() {
        let body = body(line);
        let indent = line.len() - body.len();
        if body.trim().is_empty() {
            result.push_str(line);
            pos += line.encode_utf16().count();
            continue;
        }
        let at = pos + indent;
        let before = result.len();
        result.push_str(&line[..indent]);
        if remove {
            let cut = prefix.len() + usize::from(body[prefix.len()..].starts_with(' '));
            result.push_str(&body[cut..]);
            for point in &mut offsets {
                *point -= point.saturating_sub(at).min(cut);
            }
        } else {
            result.push_str(prefix);
            result.push(' ');
            result.push_str(body);
            for (i, point) in offsets.iter_mut().enumerate() {
                if *point > at || (*point == at && (selection.is_empty() || i == 1)) {
                    *point += prefix.len() + 1;
                }
            }
        }
        pos += result[before..].encode_utf16().count();
    }
    (result, offsets[0]..offsets[1])
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wb_toggle_comment(
    prefix: *const c_char,
    bytes: *const u8,
    len: usize,
    start: usize,
    end: usize,
    ctx: *mut c_void,
    apply: extern "C" fn(*mut c_void, *const u8, usize, usize, usize),
) {
    // The AppKit caller owns these strings for the duration of this call.
    let prefix = unsafe { CStr::from_ptr(prefix) }
        .to_str()
        .unwrap_or_default();
    if prefix.is_empty() {
        return;
    }
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(bytes, len) }
    };
    if let Ok(text) = std::str::from_utf8(bytes) {
        let (out, selection) = toggle(text, prefix, start..end);
        if out != text {
            apply(ctx, out.as_ptr(), out.len(), selection.start, selection.end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn by_path() {
        for path in [
            ".env",
            "app/.env.production.local",
            "service.ENV",
            "a.yaml",
            "x.py",
        ] {
            assert_eq!(marker(Path::new(path)), Some(c"#"));
        }
        assert_eq!(marker(Path::new("a.ts")), Some(c"//"));
        assert_eq!(marker(Path::new("a.sql")), Some(c"--"));
        assert_eq!(marker(Path::new("data.json")), None);
    }

    #[test]
    fn caret_and_blank_lines() {
        for (text, caret, expected, after) in [
            ("  KEY=中文\n", 4, "  # KEY=中文\n", 6),
            ("#KEY=x", 1, "KEY=x", 0),
            ("\t# KEY=🐦", 2, "\tKEY=🐦", 1),
            ("", 0, "# ", 2),
            ("  \r\n", 2, "  # \r\n", 4),
        ] {
            assert_eq!(
                toggle(text, "#", caret..caret),
                (expected.into(), after..after)
            );
        }
    }
    #[test]
    fn multiline_round_trip() {
        let input = "  A=🐦\r\n\r\n\t# B=2\nC=e\u{301}\n";
        let len = input.encode_utf16().count();
        for range in [0..len, 2..len - 1, 3..len - 3] {
            let (out, selection) = toggle(input, "#", range.clone());
            assert_eq!(out, "  # A=🐦\r\n\r\n\t# # B=2\n# C=e\u{301}\n");
            assert_eq!(toggle(&out, "#", selection), (input.into(), range));
        }
        assert_eq!(toggle("a\nb\n", "//", 0..4), ("// a\n// b\n".into(), 0..10));
        assert_eq!(toggle("--a\n -- b", "--", 0..9), ("a\n b".into(), 0..4));
    }
}
