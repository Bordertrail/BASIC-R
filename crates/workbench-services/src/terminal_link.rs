//! Resolve terminal links before handing them to Launch Services. OSC 8
//! carries an explicit destination, which can differ from the visible label.
use objc2_foundation::{NSString, NSURL};
use std::{os::unix::fs::PermissionsExt, path::Path};
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Decision {
    Open,
    Confirm,
    Local,
    Text,
    Malformed,
    Invisible,
    InvalidWeb,
    Missing,
    UnsafeFile,
}
#[derive(Debug)]
pub struct Target {
    pub decision: Decision,
    pub url: String,
    pub display: String,
}
fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,0x61c|0x200b..=0x200f|0x2028..=0x202e|0x2060|0x2066..=0x2069|0xfeff)
}
fn escaped(s: &str) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(s.len());
    for c in s.chars() {
        if invisible(c) {
            let _ = write!(result, "\\u{{{:X}}}", c as u32);
        } else {
            result.push(c);
        }
    }
    result
}
/// Convert a hover destination into inert text. Work that may traverse a
/// symlink runs off the UI thread and is never used to open the destination.
pub fn preview(raw: &str, directory: &Path) -> String {
    // Resolve display-only dot segments before escaping, as in
    // UntrustedURL.displayString. A control in a discarded path component
    // must not hide the final name. Never authorize a link using this value.
    if !raw.is_empty()
        && !raw.split_once(':').is_some_and(|(scheme, _)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        })
    {
        let mut display = std::path::PathBuf::new();
        for component in directory.join(raw).components() {
            match component {
                std::path::Component::ParentDir => {
                    display.pop();
                }
                other => display.push(other.as_os_str()),
            }
        }
        return escaped(&display.to_string_lossy());
    }
    if !raw
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("file:"))
    {
        return escaped(raw);
    }
    // Match standardizedFileURL even if this URL will be rejected.
    // Never resolve a non-local host, including for a blocked preview.
    objc2::rc::autoreleasepool(|_| {
        let file = NSURL::URLWithString(&NSString::from_str(raw))?;
        let host = file.host().map(|s| s.to_string()).unwrap_or_default();
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            return None;
        }
        let normalized = file.URLByStandardizingPath()?;
        let resolved = normalized
            .URLByResolvingSymlinksInPath()
            .unwrap_or(normalized);
        Some(escaped(&resolved.path()?.to_string()))
    })
    .unwrap_or_else(|| escaped(raw))
}
fn blocked(decision: Decision, raw: &str) -> Target {
    Target {
        decision,
        url: String::new(),
        display: escaped(raw),
    }
}
fn local(path: &Path, text: bool) -> Target {
    let Ok(real) = path.canonicalize() else {
        return blocked(Decision::Missing, &path.to_string_lossy());
    };
    let display = real.to_string_lossy().into_owned();
    if display.chars().any(invisible) {
        return blocked(Decision::Invisible, &display);
    }
    let Ok(meta) = real.metadata() else {
        return blocked(Decision::Missing, &display);
    };
    if !meta.is_dir() && !meta.is_file() {
        return blocked(Decision::Missing, &display);
    }
    let ext = real
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "action"
            | "app"
            | "applescript"
            | "class"
            | "command"
            | "desktop"
            | "inetloc"
            | "jar"
            | "mobileconfig"
            | "mpkg"
            | "pkg"
            | "scpt"
            | "terminal"
            | "tool"
            | "url"
            | "webloc"
            | "workflow"
    ) || meta.is_file() && meta.permissions().mode() & 0o111 != 0
    {
        return blocked(Decision::UnsafeFile, &display);
    }
    let Ok(url) = Url::from_file_path(&real) else {
        return blocked(Decision::Malformed, &display);
    };
    Target {
        decision: if text {
            Decision::Text
        } else {
            Decision::Local
        },
        url: url.into(),
        display,
    }
}
pub fn target(raw: &str, kind: u8, cwd: &Path) -> Target {
    if raw.is_empty() {
        return blocked(Decision::Malformed, raw);
    }
    if raw.chars().any(invisible) {
        return Target {
            decision: Decision::Invisible,
            url: String::new(),
            display: preview(raw, cwd),
        };
    }
    let scheme = raw.split_once(':').map(|v| v.0.to_ascii_lowercase());
    let web = matches!(scheme.as_deref(), Some("http" | "https"));
    if web
        && !raw.split_once(':').is_some_and(|(_, v)| {
            v.strip_prefix("//")
                .is_some_and(|s| !s.is_empty() && !s.starts_with(['/', '?', '#', '\\']))
        })
    {
        return blocked(Decision::InvalidWeb, raw);
    }
    let url = match Url::parse(raw) {
        Ok(url) => url,
        Err(_) if web => return blocked(Decision::InvalidWeb, raw),
        Err(url::ParseError::RelativeUrlWithoutBase) if kind != 3 => {
            let path = raw
                .strip_prefix("~/")
                .and_then(|p| std::env::home_dir().map(|d| d.join(p)))
                .unwrap_or_else(|| cwd.join(raw));
            return local(&path, kind == 1);
        }
        Err(url::ParseError::RelativeUrlWithoutBase) => {
            return Target {
                decision: Decision::Malformed,
                url: String::new(),
                display: preview(raw, cwd),
            };
        }
        Err(_) => return blocked(Decision::Malformed, raw),
    };
    let decision = match url.scheme() {
        "http" | "https" if url.host_str().is_some_and(|s| !s.is_empty()) => Decision::Open,
        "http" | "https" => return blocked(Decision::InvalidWeb, raw),
        "mailto" if url.path().is_empty() => return blocked(Decision::Malformed, raw),
        "mailto" => Decision::Open,
        "file" => {
            if url.host_str().is_some() {
                return blocked(Decision::Malformed, raw);
            }
            if url.query().is_some() || url.fragment().is_some() {
                return Target {
                    decision: Decision::Malformed,
                    url: String::new(),
                    display: preview(raw, cwd),
                };
            }
            let Ok(path) = url.to_file_path() else {
                return blocked(Decision::Malformed, raw);
            };
            let mut result = local(&path, kind == 1);
            if result.url.is_empty() {
                result.display = preview(raw, cwd);
            }
            return result;
        }
        _ => Decision::Confirm,
    };
    // The URL crate resolves dot segments, even for private application
    // schemes. Give the receiving app the same URL that Foundation shows
    // in the confirmation dialog, preserving handler-specific semantics.
    let destination = if decision == Decision::Confirm {
        let exact = objc2::rc::autoreleasepool(|_| {
            let native = NSURL::URLWithString(&NSString::from_str(raw))?;
            if !native
                .scheme()?
                .to_string()
                .eq_ignore_ascii_case(url.scheme())
            {
                return None;
            }
            Some(native.absoluteString()?.to_string())
        });
        let Some(exact) = exact else {
            return blocked(Decision::Malformed, raw);
        };
        exact
    } else {
        url.into()
    };
    Target {
        decision,
        url: destination,
        display: raw.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn confirmed_destinations_preserve_foundation_path_spelling() {
        for raw in [
            "wblink://fixture/a//b/../c?x=1",
            "wblink://fixture/left/%2E%2E/right",
        ] {
            let link = target(raw, 3, Path::new("/"));
            assert_eq!(link.decision, Decision::Confirm);
            assert_eq!(link.display, raw);
            assert_eq!(link.url, raw);
        }
        let unicode = target("wblink://fixture/路径/文 档#位置", 3, Path::new("/"));
        assert_eq!(
            unicode.url,
            "wblink://fixture/%E8%B7%AF%E5%BE%84/%E6%96%87%20%E6%A1%A3#%E4%BD%8D%E7%BD%AE"
        );
    }
    #[test]
    fn rejected_file_urls_show_the_standardized_path_without_dispatch() {
        for raw in [
            "file:///Volumes/test/A///../文件?x=1",
            "file:///Volumes/test/A///../文件#s",
            "file:///Volumes/test/A\u{200B}///../文件",
        ] {
            let link = target(raw, 3, Path::new("/"));
            assert!(matches!(
                link.decision,
                Decision::Malformed | Decision::Invisible
            ));
            assert!(link.url.is_empty());
            assert_eq!(link.display, "/Volumes/test/文件");
            assert_eq!(preview(raw, Path::new("/")), link.display);
        }
    }
    #[test]
    fn hover_exposes_destination_and_escapes_invisible_scalars() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let path = dir.join("新 文档.md");
        fs::write(&path, b"test").unwrap();
        let link = dir.join("别名");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let shown = preview(Url::from_file_path(link).unwrap().as_str(), &dir);
        // macOS Foundation displays /private/var as /var, including when a
        // symlink's destination was specified using the longer spelling.
        assert_eq!(Path::new(&shown).canonicalize().unwrap(), path);
        assert_eq!(Path::new(&shown).file_name(), path.file_name());
        if path.starts_with("/private/var") {
            assert_eq!(
                Path::new(&shown),
                Path::new("/").join(path.strip_prefix("/private").unwrap())
            );
        }
        assert_eq!(preview("新 文档.md", &dir), path.to_string_lossy());
        assert_eq!(
            preview("https://example.org/a%2Fb", &dir),
            "https://example.org/a%2Fb"
        );
        assert_eq!(
            preview("https://example.org/\u{202e}\n", &dir),
            "https://example.org/\\u{202E}\\u{A}"
        );
        assert!(preview("file:///tmp/%E2%80%8Bhidden", &dir).ends_with("\\u{200B}hidden"));
    }
    #[test]
    fn preview_and_blocked_alert_show_the_same_standardized_path() {
        let root = Path::new("/tmp");
        for separator in ["\u{0085}", "\u{2028}", "\u{2029}"] {
            let raw = format!("/tmp/preview{separator}////../payload.command////");
            assert_eq!(preview(&raw, root), "/tmp/payload.command");
            let alert = target(&raw, 3, root);
            assert_eq!(alert.decision, Decision::Invisible);
            assert!(alert.url.is_empty());
            assert_eq!(alert.display, "/tmp/payload.command");
        }
        let alert = target("目录/../文档.txt", 3, root);
        assert_eq!(alert.decision, Decision::Malformed);
        assert_eq!(alert.display, "/tmp/文档.txt");
        assert_eq!(
            preview("https://example.org/a//../b", root),
            "https://example.org/a//../b"
        );
    }
    #[test]
    fn output_links_require_a_visible_destination() {
        let check = |s| target(s, 3, Path::new("/")).decision;
        assert_eq!(check("https://example.org/中文"), Decision::Open);
        assert_eq!(check("mailto:user@example.org"), Decision::Open);
        assert_eq!(check("mailto:?subject=empty"), Decision::Malformed);
        assert_eq!(check("https:///"), Decision::InvalidWeb);
        assert_eq!(check("document.md"), Decision::Malformed);
        assert_eq!(check("editor://open"), Decision::Confirm);
        for c in [
            '\u{85}', '\u{61c}', '\u{2028}', '\u{202e}', '\u{feff}', '\u{200b}', '\n',
        ] {
            let value = target(&format!("https://example.org/{c}"), 3, Path::new("/"));
            assert_eq!(value.decision, Decision::Invisible);
            assert!(!value.display.contains(c));
        }
    }
    #[test]
    fn local_links_follow_canonical_file_and_type() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let file = root.join("文字 内容.txt");
        fs::write(&file, "local").unwrap();
        let url = Url::from_file_path(&file).unwrap();
        assert_eq!(target(url.as_str(), 3, root).decision, Decision::Local);
        assert_eq!(target("文字 内容.txt", 1, root).decision, Decision::Text);
        assert_eq!(
            target("file://other/test", 3, root).decision,
            Decision::Malformed
        );
        assert_eq!(
            target(&format!("{url}#x"), 3, root).decision,
            Decision::Malformed
        );
        assert_eq!(target("missing.txt", 0, root).decision, Decision::Missing);
        fs::create_dir(root.join("Bundle.App")).unwrap();
        std::os::unix::fs::symlink(root.join("Bundle.App"), root.join("note")).unwrap();
        assert_eq!(target("note", 0, root).decision, Decision::UnsafeFile);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(target(url.as_str(), 3, root).decision, Decision::UnsafeFile);
    }
}
