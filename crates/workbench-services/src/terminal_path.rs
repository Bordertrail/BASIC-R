//! A terminal path is resolved only under the pointer and inside this project.
use crate::{files, tasks::Location};
use objc2_foundation::{NSString, NSURL};
use regex::Regex;
use std::{
    path::{Component, Path, PathBuf},
    sync::LazyLock,
};

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"[\x60]([^\x60\r\n]+)[\x60]|"([^"\r\n]+)"|'([^'\r\n]+)'|[^\s\x60"'< >\[\](){}，。；（）【】《》“”‘’：！？、,;|]+"#
).unwrap()
});
static POSITION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?::|#L)([0-9]+)(?:[:C]([0-9]+))?$").unwrap());

/// The prefix read through the clicked Ghostty cell gives a UTF-8 end
/// offset, so double-width glyphs need no cell-to-character approximation.
pub fn clicked(root: &Path, cwd: Option<&Path>, text: &str, end: usize) -> Option<Location> {
    let index = end.checked_sub(1)?;
    let token = TOKENS
        .captures_iter(text)
        .find(|m| m.get(0).unwrap().range().contains(&index))?;
    resolve(
        root,
        cwd,
        (1..4)
            .find_map(|n| token.get(n))
            .unwrap_or(token.get(0)?)
            .as_str(),
    )
}

pub fn resolve(root: &Path, cwd: Option<&Path>, token: &str) -> Option<Location> {
    if token.len() > 4096 || token.contains('\0') {
        return None;
    }
    let mut name = token.trim_end_matches(['.', ':']);
    let (mut line, mut column) = (0, 1);
    if let Some(m) = POSITION.captures(name) {
        // The bridge reserves zero for an absent line. An explicit ":0"
        // opens source at the first line, just like ProjectTaskLocation.
        let number = |digits: &str| digits.parse::<isize>().ok().map(|n| n.max(1) as usize);
        line = number(&m[1]).unwrap_or(0);
        if let Some(col) = m.get(2) {
            column = number(col.as_str()).unwrap_or(1);
        }
        name = &name[..m.get(0)?.start()];
    }
    let path = if name.starts_with("file://") {
        objc2::rc::autoreleasepool(|_| {
            let url = NSURL::URLWithString(&NSString::from_str(name))?;
            let host = url.host().map(|name| name.to_string()).unwrap_or_default();
            if !url.isFileURL() || !matches!(host.as_str(), "" | "localhost") {
                return None;
            }
            let path = url.path()?.to_string();
            (path.starts_with('/') && !path.contains('\0')).then(|| PathBuf::from(path))
        })?
    } else if let Some(relative) = name.strip_prefix("~/") {
        std::env::home_dir()?.join(relative)
    } else {
        if name.contains("://") || !name.contains(['/', '.']) {
            return None;
        }
        PathBuf::from(name)
    };
    cwd.filter(|p| p.starts_with(root) && *p != root)
        .into_iter()
        .chain([root])
        .find_map(|base| {
            let full = standardized(root, base.join(&path))?;
            let path = full.strip_prefix(root).ok()?.to_owned();
            files::checked(root, &path)
                .ok()?
                .is_file()
                .then_some(Location {
                    path,
                    line,
                    column,
                    range: 0..0,
                })
        })
}

// Foundation resolves existing parent components differently from a lexical
// pop. Validate the standardized result with the same project and link checks
// as every other editor open. Direct symlink tokens remain invalid.
fn standardized(root: &Path, path: PathBuf) -> Option<PathBuf> {
    if !path.components().any(|c| c == Component::ParentDir) {
        return Some(path.components().collect());
    }
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
        let full = PathBuf::from(url.URLByStandardizingPath()?.path()?.to_string());
        if full.starts_with(root) {
            return Some(full);
        }
        // Foundation can remove /private from a temporary project root.
        let alias = Path::new("/").join(root.strip_prefix("/private").ok()?);
        let relative = full.strip_prefix(&alias).ok()?;
        (alias.canonicalize().ok()? == root).then(|| root.join(relative))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn only_pointer_token_with_wide_glyphs_quotes_and_positions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let docs = root.join("docs");
        fs::create_dir(&docs).unwrap();
        for file in ["记录.md", "other report.md"] {
            fs::write(docs.join(file), "").unwrap();
        }
        let output = "✅ 查看（./docs/记录.md:23:8）\n  \x60docs/other report.md\x60";
        let click = |s: &str| clicked(&root, None, output, output.find(s).unwrap() + s.len());
        let loc = click("录").unwrap();
        assert_eq!(
            (loc.path, loc.line, loc.column),
            ("docs/记录.md".into(), 23, 8)
        );
        assert_eq!(
            click("report").unwrap().path,
            Path::new("docs/other report.md")
        );
        assert!(click("）").is_none() && click("查看").is_none());
        let uri = url::Url::from_file_path(docs.join("other report.md")).unwrap();
        assert_eq!(
            resolve(&root, None, &format!("{uri}#L42C9"))
                .unwrap()
                .column,
            9
        );
        fs::write(root.join("记录.md"), "").unwrap();
        assert_eq!(
            resolve(&root, Some(&docs), "记录.md").unwrap().path,
            Path::new("docs/记录.md")
        );
        assert_eq!(
            resolve(&root, Some(&docs), "../记录.md").unwrap().path,
            Path::new("记录.md")
        );
    }
    #[test]
    fn explicit_zero_and_overflow_follow_swift_optional_positions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::write(root.join("a.md"), "一行\n😀中文").unwrap();
        assert_eq!(
            resolve(&root, None, "./a.md").unwrap().path.as_os_str(),
            "a.md"
        );
        for (suffix, line, col) in [
            ("", 0, 1),
            (":0:3", 1, 3),
            ("#L0C2", 1, 2),
            (":2:0", 2, 1),
            (":9223372036854775808", 0, 1),
            (":18446744073709551616:3", 0, 3),
            (":2:18446744073709551616", 2, 1),
        ] {
            let at = resolve(&root, None, &format!("a.md{suffix}")).unwrap();
            assert_eq!((at.line, at.column), (line, col), "{suffix}");
        }
    }

    #[test]
    fn standardizes_parent_components_before_project_validation() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().canonicalize().unwrap();
        let root = parent.join("project");
        let dir = root.join("目录");
        fs::create_dir_all(&dir).unwrap();
        fs::write(root.join("inside.txt"), "").unwrap();
        fs::write(parent.join("outside.txt"), "").unwrap();
        symlink("inside.txt", root.join("local.txt")).unwrap();
        symlink("../outside.txt", root.join("remote.txt")).unwrap();
        assert_eq!(
            resolve(&root, Some(&dir), "../local.txt").unwrap().path,
            Path::new("inside.txt")
        );
        for token in [
            "local.txt",
            "../remote.txt",
            "../../outside.txt",
            "file://remote/a.md",
            "file:///tmp/a%00.txt",
        ] {
            assert!(resolve(&root, Some(&dir), token).is_none(), "{token}");
        }
    }
    #[test]
    fn rejects_remote_urls_links_and_other_projects() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().canonicalize().unwrap();
        let root = parent.join("project");
        fs::create_dir(&root).unwrap();
        fs::write(parent.join("outside.md"), "").unwrap();
        symlink(parent.join("outside.md"), root.join("link.md")).unwrap();
        for name in [
            "../outside.md",
            "link.md",
            "missing.md",
            "./",
            "https://test.invalid/a.md",
            "file://remote/a.md",
            "outside.md",
        ] {
            assert!(resolve(&root, Some(&parent), name).is_none(), "{name}");
        }
    }
}
