mod viewer;
use regex::Regex;
use std::{fmt::Write, path::Path, sync::LazyLock};
pub use viewer::{Sheet, Viewer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Html,
    Markdown,
    Csv,
    Svg,
    Image,
    Excel,
}
impl Format {
    pub fn detect(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "html" | "htm" => Some(Self::Html),
            "markdown" | "md" => Some(Self::Markdown),
            "csv" => Some(Self::Csv),
            "svg" => Some(Self::Svg),
            "jpg" | "jpeg" | "jpe" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic"
            | "heif" | "avif" | "ico" => Some(Self::Image),
            "xls" | "xlsx" | "xlsm" => Some(Self::Excel),
            _ => None,
        }
    }
    pub fn render(self, source: String, english: bool) -> Option<String> {
        self.render_if(source, english, || true)
    }
    pub fn render_if(
        self,
        source: String,
        english: bool,
        current: impl Fn() -> bool,
    ) -> Option<String> {
        if !current() {
            return None;
        }
        if self == Self::Html {
            return Some(source);
        }
        if self != Self::Markdown {
            return None;
        }
        use std::ffi::{CStr, c_char};
        unsafe extern "C" {
            fn wb_render_markdown(bytes: *const c_char, len: usize) -> *mut c_char;
            fn wb_free_markdown(html: *mut c_char);
        }
        static PARSER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let guard = PARSER.lock().ok()?;
        // The previous request may have been superseded while waiting for cmark.
        if !current() {
            return None;
        }
        // SAFETY: cmark takes a counted source buffer and returns either null
        // or owned, NUL-terminated UTF-8. Release with cmark's own allocator.
        let fragment = unsafe {
            let html = wb_render_markdown(source.as_ptr().cast(), source.len());
            if html.is_null() {
                return None;
            }
            let text = CStr::from_ptr(html).to_str().ok().map(str::to_owned);
            wb_free_markdown(html);
            text?
        };
        drop(guard);
        current().then(|| outline(&fragment, english))
    }
}

fn outline(fragment: &str, english: bool) -> String {
    // Only inspect renderer-produced elements. Raw HTML is disabled.
    static HEADING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<h([1-6])>(.*?)</h[1-6]>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
    let mut html = String::from(include_str!("markdown.html"));
    let mut body = String::with_capacity(fragment.len());
    let mut cursor = 0;
    let mut started = false;
    for (i, c) in HEADING.captures_iter(fragment).take(200).enumerate() {
        let cut = c.get(0).unwrap().start() + 3;
        body.push_str(&fragment[cursor..cut]);
        cursor = cut;
        let id = i + 1;
        write!(body, " id=\"ghostty-heading-{id}\"").unwrap();
        let title = TAG.replace_all(&c[2], "");
        let title = title.trim();
        if title.is_empty() {
            continue;
        }
        if !started {
            html.push_str("<details class=\"outline\"><summary>");
            html.push_str(if english { "Contents" } else { "目录" });
            html.push_str("</summary><nav>");
            started = true;
        }
        let padding = (c[1].as_bytes()[0] - b'1') * 12;
        writeln!(html,"<a href=\"#ghostty-heading-{id}\" style=\"padding-inline-start:{padding}px\">{title}</a>").unwrap();
    }
    if started {
        html.push_str("</nav></details>\n");
    } else {
        html.push_str(fragment);
        html.push_str("</body></html>");
        return html;
    }
    html.push_str(&body);
    html.push_str(&fragment[cursor..]);
    html.push_str("</body></html>");
    html
}

/// Resolve a WebKit subresource relative to the same canonical root as the editor.
/// A false return from the receiver cancels this resource without another read.
/// A valid empty resource still sends one empty slice so the host can send headers.
pub fn stream_asset(
    root: &Path,
    path: &Path,
    mut receive: impl FnMut(&[u8]) -> bool,
) -> std::io::Result<()> {
    use std::{
        fs::OpenOptions,
        io::{Error, Read},
        os::unix::fs::OpenOptionsExt,
    };
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(super::files::checked(root, path)?)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(Error::other("只支持普通文件"));
    }
    let mut left = metadata.len();
    let mut file = file;
    let mut buffer = vec![0u8; 65536];
    loop {
        let count = left.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..count])?;
        if !receive(&buffer[..count]) {
            return Err(Error::new(std::io::ErrorKind::Interrupted, "预览已取消"));
        }
        left -= count as u64;
        if left == 0 {
            return Ok(());
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markdown_skips_stale_requests_and_releases_parser() {
        for stop in 1..=3 {
            let checks = std::cell::Cell::new(0);
            let stale = Format::Markdown.render_if("# 旧的内容".into(), false, || {
                let n = checks.get() + 1;
                checks.set(n);
                n < stop
            });
            assert!(stale.is_none());
            assert_eq!(checks.get(), stop);
        }
        let html = Format::Markdown.render("# 新的内容".into(), false).unwrap();
        assert!(html.contains("新的内容"));
    }

    #[test]
    fn streaming_cancel_and_empty() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let path = Path::new("图.png");
        std::fs::write(root.join(path), vec![17; 131074]).unwrap();
        let mut chunks = vec![];
        stream_asset(&root, path, |part| {
            chunks.push(part.len());
            true
        })
        .unwrap();
        assert_eq!(chunks, [65536, 65536, 2]);
        let mut calls = 0;
        let err = stream_asset(&root, path, |_| {
            calls += 1;
            false
        })
        .unwrap_err();
        assert_eq!(calls, 1);
        assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
        std::fs::write(root.join(path), []).unwrap();
        stream_asset(&root, path, |part| {
            calls += 1;
            part.is_empty()
        })
        .unwrap();
        assert_eq!(calls, 2);
    }
    #[test]
    fn local_only() {
        let asset = |root: &Path, path: &Path| {
            let mut result = Vec::new();
            stream_asset(root, path, |bytes| {
                result.extend_from_slice(bytes);
                true
            })
            .map(|()| result)
        };
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("本地.css"), "body{}").unwrap();
        std::os::unix::fs::symlink(root.join("本地.css"), root.join("alias.css")).unwrap();
        assert_eq!(asset(&root, Path::new("本地.css")).unwrap(), b"body{}");
        for path in ["alias.css", "../other.css", "/other.css", ""] {
            assert!(asset(&root, Path::new(path)).is_err());
        }
    }
    #[test]
    fn markdown_parsed_outline_and_extensions() {
        let page=Format::Markdown.render("# **中文** & 😀\n\n~~~\n## 假标题\n~~~\n\n- [x] ok\n\n~~old~~\n\n|a|b|\n|-|-|\n|1|2|\n\n<script>alert(1)</script>\n".into(),false).unwrap();
        for needle in [
            "中文 &amp; 😀</a>",
            "<table>",
            "<del>old</del>",
            "checkbox",
            "<h1 id=\"ghostty-heading-1\">",
        ] {
            assert!(page.contains(needle), "{needle}");
        }
        assert!(!page.contains("heading-2") && !page.contains("<script>"));
    }
    #[test]
    fn gfm_notes_empty_headings_and_literal_html() {
        let md = Format::Markdown;
        let html = md.render("#\n\n##\n".into(), true).unwrap();
        assert!(!html.contains("id=\"ghostty-heading-"));
        let page = md
            .render(
                "# 例\n\nwww.example.org\n\n正文[^1]\n\n[^1]: 备注".into(),
                true,
            )
            .unwrap();
        assert!(page.contains("<summary>Contents</summary>"));
        assert!(page.contains("href=\"http://www.example.org\""));
        assert!(page.contains("data-footnotes") && page.contains("备注"));
        let raw = "<pre>无转换</pre>";
        assert_eq!(Format::Html.render(raw.into(), false).as_deref(), Some(raw));
    }
    #[test]
    fn limits_outline_only() {
        let page = Format::Markdown
            .render("# section\n".repeat(202), false)
            .unwrap();
        assert_eq!(page.matches("<h1 ").count(), 200);
        assert_eq!(page.matches("</h1>").count(), 202);
        assert_eq!(Format::detect(Path::new("例.HTM")), Some(Format::Html));
        assert_eq!(Format::detect(Path::new("例.md.txt")), None);
    }
}
