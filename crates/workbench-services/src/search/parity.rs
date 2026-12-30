// Observable contracts from ProjectSearchTests.swift, using the pinned helper.
use super::*;
use std::{fs, os::unix::fs::symlink};

struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
}
impl Project {
    fn new() -> io::Result<Self> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        Ok(Self { _dir: tmp, root })
    }
    fn file(&self, p: &str, data: impl AsRef<[u8]>) -> io::Result<()> {
        let path = self.root.join(p);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)
    }
    fn query(&self, q: &Query, prior: &[PathBuf]) -> io::Result<Vec<Hit>> {
        Ok(q.run(&self.root, prior, &AtomicBool::new(false))?.hits)
    }
    fn find(&self, pattern: &str) -> io::Result<Vec<Hit>> {
        self.query(&literal(pattern), &[])
    }
}
fn literal(pattern: &str) -> Query {
    Query {
        text: true,
        pattern: pattern.into(),
        ..Default::default()
    }
}
fn selected(hit: &Hit, text: &str) -> String {
    let (at, len) = hit.selection(text);
    String::from_utf16(&text.encode_utf16().skip(at).take(len).collect::<Vec<_>>()).unwrap()
}
#[test]
fn bounded_context() -> io::Result<()> {
    let p = Project::new()?;
    let lines = (1..=13)
        .map(|n| {
            if n == 7 {
                "  中文🙂 Port42".to_owned()
            } else {
                format!("line {n}")
            }
        })
        .collect::<Vec<_>>()
        .join("\r\n");
    p.file("Example.ts", format!("\u{feff}{lines}"))?;
    let hits = p.query(
        &Query {
            regex: true,
            ..literal("Port[0-9]+$")
        },
        &[],
    )?;
    let ctx = hits[0].context(&p.root)?;
    assert!(ctx.iter().map(|v| v.number).eq(3..=11));
    assert_eq!(ctx[0].text, "line 3");
    let line = &ctx[4];
    assert_eq!(&line.text[..line.highlight.start], "  中文🙂 ");
    assert_eq!(&line.text[line.highlight.clone()], "Port42");
    assert_eq!(line.highlight.end, line.text.len());
    Ok(())
}
#[test]
fn literal_priority_case() -> io::Result<()> {
    let p = Project::new()?;
    let first = PathBuf::from("src/preferred.txt");
    p.file("src/preferred.txt", "Port\nPORT\n")?;
    p.file("src/other.txt", "Port\n")?;
    p.file("src-copy/outside.txt", "Port")?;
    let mut q = Query {
        case: true,
        folder: "src".into(),
        ..literal("Port")
    };
    let hits = p.query(&q, std::slice::from_ref(&first))?;
    assert_eq!(
        hits.iter().map(|h| h.path.clone()).collect::<Vec<_>>(),
        [first, "src/other.txt".into()]
    );
    assert_eq!(hits[0].selection("PORT\nPort\n").1, 0);
    q.case = false;
    assert_eq!(p.query(&q, &[])?.len(), 3);
    Ok(())
}
#[test]
fn scoped_regex() -> io::Result<()> {
    let p = Project::new()?;
    let path = "src with spaces/中文/priority.ts";
    p.file(path, "\u{feff}中文🙂 Port42\r\nOther\r\n中文🙂 port17\r\n")?;
    p.file("src with spaces/中文/remaining.ts", "Port11")?;
    p.file("src with spaces/中文-extra/other.ts", "Port99")?;
    let mut q = Query {
        case: true,
        regex: true,
        folder: "src with spaces/中文".into(),
        ..literal(r"\bPort[0-9]+$")
    };
    let hits = p.query(&q, &[path.into()])?;
    assert_eq!(hits.len(), 2);
    let h = &hits[0];
    assert_eq!(h.path, Path::new(path));
    assert_eq!((h.line, h.column), (1, 5));
    let text = Document::read(&p.root, &h.path)?.text;
    assert_eq!(selected(h, &text), "Port42");
    assert_eq!(h.selection(&text.replace("42", "88")).1, 0);
    q.case = false;
    assert!(
        p.query(&q, &[path.into()])?
            .iter()
            .map(|v| v.line)
            .eq([1, 3, 1])
    );
    Ok(())
}
#[test]
fn regex_errors_and_blank_lines() -> io::Result<()> {
    let p = Project::new()?;
    let text = "value\n\nother\n";
    p.file("file.txt", text)?;
    let mut q = Query {
        regex: true,
        ..literal("^$")
    };
    let hits = p.query(&q, &[])?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 2);
    assert_eq!(hits[0].selection(text), (6, 0));
    q.pattern = "(".into();
    assert!(
        p.query(&q, &[])
            .unwrap_err()
            .to_string()
            .contains("unclosed group")
    );
    Ok(())
}
#[test]
fn folder_components_and_names() -> io::Result<()> {
    let p = Project::new()?;
    for path in [
        "README.md",
        "guides/README.md",
        "guides-extra/README.md",
        "guides/.env",
    ] {
        p.file(path, "x")?;
    }
    let mut q = Query {
        pattern: "readme".into(),
        ..Default::default()
    };
    assert_eq!(p.query(&q, &[])?[0].path, Path::new("README.md"));
    q.pattern = "rdme".into();
    q.folder = "./guides/".into();
    let hits = p.query(&q, &[])?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, Path::new("guides/README.md"));
    q.folder.clear();
    q.pattern = ".env".into();
    assert_eq!(p.query(&q, &[])?[0].path, Path::new("guides/.env"));
    Ok(())
}
#[test]
fn literal_crlf() -> io::Result<()> {
    let p = Project::new()?;
    p.file("docs/项目说明.md", "\r\n中文🙂 (Port)\r\n\r\n(port)\r\n")?;
    for path in [".git/config", "node_modules/readme.txt"] {
        p.file(path, "(port)")?;
    }
    p.file("binary", "\0(port)")?;
    let hits = p.find("(port)")?;
    assert!(hits.iter().map(|h| h.line).eq([2, 4]));
    assert_eq!(
        selected(&hits[0], &Document::read(&p.root, &hits[0].path)?.text),
        "(Port)"
    );
    assert_eq!(hits[0].selection("\nchanged\n").1, 0);
    Ok(())
}
#[test]
fn hidden_literal_scope() -> io::Result<()> {
    let p = Project::new()?;
    for tail in [
        "new\nline\t.txt",
        ".env",
        ".git",
        "node_modules.txt",
        "node_modules/foo.txt",
    ] {
        p.file(&format!("Guide [x]/中文/{tail}"), "NEEDLE")?;
    }
    p.file("Guide [x]/中文-extra/sibling.txt", "NEEDLE")?;
    p.file("nested/.git/config", "NEEDLE")?;
    p.file(".gitignore", ".env\n")?;
    for (scope, n) in [
        ("./guide [X]/中文/", 4),
        ("", 5),
        ("Guide", 0),
        ("nested/.git", 0),
    ] {
        let q = Query {
            folder: scope.into(),
            ..literal("needle")
        };
        assert_eq!(p.query(&q, &[])?.len(), n, "{scope}");
    }
    Ok(())
}
#[test]
fn literal_full_folds() -> io::Result<()> {
    let p = Project::new()?;
    let text = "Straße\nSTRASSE\n中文🙂oﬃce\rLine\u{2028}--x[.*]\\$";
    p.file("example", text)?;
    for (word, expect, lines) in [
        ("STRASSE", "Straße", vec![1, 2]),
        ("straße", "Straße", vec![1, 2]),
        ("office", "oﬃce", vec![3]),
        (r"--x[.*]\$", r"--x[.*]\$", vec![5]),
    ] {
        let hits = p.find(word)?;
        assert!(hits.iter().map(|v| v.line).eq(lines));
        assert_eq!(selected(&hits[0], text), expect);
    }
    assert!(p.find("of\nfice")?.is_empty());
    Ok(())
}
#[test]
fn fresh_text_only() -> io::Result<()> {
    let p = Project::new()?;
    let word = "project-search-fresh";
    for byte in [0, 255] {
        p.file(&byte.to_string(), [word.as_bytes(), &[byte]].concat())?;
    }
    p.file("large", format!("{word}{}", "x".repeat(files::MAX_TEXT)))?;
    let target = p.root.join("new.txt");
    symlink(&target, p.root.join("alias.txt"))?;
    symlink(&p.root, p.root.join("self"))?;
    assert!(p.find(word)?.is_empty());
    p.file("new.txt", format!("\u{feff}🙂{word}"))?;
    let hits = p.find(word)?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].column, 2);
    p.file("new.txt", "edited")?;
    assert!(p.find(word)?.is_empty());
    p.file("new.txt", word)?;
    fs::remove_file(target)?;
    assert!(p.find(word)?.is_empty());
    Ok(())
}
#[test]
fn exact_cap_and_dense_line() -> io::Result<()> {
    let p = Project::new()?;
    let dense = "match match\n".repeat(200);
    for (data, more) in [(dense.clone(), false), (dense + "match", true)] {
        p.file("dense", data)?;
        let out = literal("match").run(&p.root, &[], &AtomicBool::new(false))?;
        assert_eq!((out.hits.len(), out.more), (200, more));
    }
    let text = "a".repeat(files::MAX_TEXT);
    p.file("long", &text)?;
    let hits = p.find(&"a".repeat(8192))?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].selection(&text), (0, 8192));
    assert!(hits[0].snippet.encode_utf16().count() <= 181);
    Ok(())
}
#[test]
fn near_misses_and_ligatures() -> io::Result<()> {
    let p = Project::new()?;
    let pattern = "a".repeat(8192) + "Z";
    let almost = "a".repeat(files::MAX_TEXT - 1);
    p.file("long", format!("{almost}y"))?;
    assert!(p.find(&pattern)?.is_empty());
    p.file("long", format!("{almost}z"))?;
    let h = &p.find(&pattern)?[0];
    assert_eq!(
        (h.column, h.width),
        (files::MAX_TEXT - pattern.len(), pattern.len())
    );
    let ligatures = "ﬀ".repeat(512);
    let text = format!("中文😀ß {ligatures}");
    p.file("unicode", &text)?;
    assert_eq!(selected(&p.find(&"f".repeat(1024))?[0], &text), ligatures);
    assert!(p.find(&"f".repeat(1023))?.is_empty());
    Ok(())
}
#[test]
fn many_distinct_paths() -> io::Result<()> {
    let p = Project::new()?;
    for n in 0..220 {
        p.file(&format!("{}-{n}.txt", "路".repeat(25)), "query")?;
    }
    let out = literal("query").run(&p.root, &[], &AtomicBool::new(false))?;
    assert!(out.more && out.hits.iter().all(|h| h.line == 1));
    assert_eq!(
        out.hits
            .iter()
            .map(|h| &h.path)
            .collect::<HashSet<_>>()
            .len(),
        200
    );
    Ok(())
}
#[test]
fn recheck_duplicate_prior() -> io::Result<()> {
    let p = Project::new()?;
    let path = "docs/旧 [*]? .md";
    p.file(path, "old query")?;
    p.file("docs-extra/neighbor.md", "old query\nnew term")?;
    let mut prior = p
        .find("old query")?
        .into_iter()
        .map(|h| h.path)
        .collect::<Vec<_>>();
    prior.push(path.into());
    p.file(path, "changed\n中文🙂 NEW term\n")?;
    p.file("docs/a.md", "new term")?;
    p.file("docs/旧 x .md", "new term")?;
    let mut first = None;
    let out = Query {
        folder: "./DOCS/".into(),
        ..literal("new term")
    }
    .run_with(&p.root, &prior, &AtomicBool::new(false), |r| {
        first.get_or_insert(r.hits.clone());
    })?;
    let first = first.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].path, Path::new(path));
    assert_eq!((first[0].line, first[0].column), (2, 5));
    assert_eq!(out.hits.len(), 3);
    assert!(!out.more && out.hits.iter().all(|h| h.path.starts_with("docs")));
    Ok(())
}
#[test]
fn both_phases_publish_before_return() -> io::Result<()> {
    let p = Project::new()?;
    p.file("preferred", "keyword")?;
    p.file("remaining\nfile.txt", "keyword")?;
    let mut sizes = Vec::new();
    let r = literal("keyword").run_with(
        &p.root,
        &["preferred".into()],
        &AtomicBool::new(false),
        |r| sizes.push(r.hits.len()),
    )?;
    assert_eq!(r.hits.len(), 2);
    assert_eq!(r.hits[0].path, Path::new("preferred"));
    assert_eq!(sizes, [1, 2]);
    Ok(())
}
#[test]
fn cancel_inside_progress() -> io::Result<()> {
    let p = Project::new()?;
    p.file("single", "hit")?;
    let stop = AtomicBool::new(false);
    let mut count = 0;
    let r = literal("hit").run_with(&p.root, &[], &stop, |_| {
        count += 1;
        stop.store(true, Ordering::Relaxed);
    });
    assert!(matches!(r,Err(e) if e.kind()==io::ErrorKind::Interrupted));
    assert_eq!(count, 1);
    Ok(())
}
#[test]
fn missing_root_is_not_no_results() -> io::Result<()> {
    let p = Project::new()?;
    assert!(p.find("missing")?.is_empty());
    for folder in ["", "docs"] {
        let q = Query {
            folder: folder.into(),
            ..literal("missing")
        };
        assert!(
            q.run(&p.root.join("deleted"), &[], &AtomicBool::new(false))
                .is_err(),
            "{folder}"
        );
    }
    Ok(())
}

#[test]
fn whole_file_anchors_and_newline_paths() -> io::Result<()> {
    let p = Project::new()?;
    let file = "code\nsnippet.txt";
    let q = Query {
        regex: true,
        ..literal(r"\Afirst")
    };
    // ripgrep 15.2 emits a match record with no submatches for
    // interior lines. Its final unterminated record has a real span.
    for (ending, expected) in [("\n", vec![1]), ("", vec![1, 3])] {
        p.file(file, format!("\u{feff}first\r\nfirst\nfirst{ending}"))?;
        for prior in [vec![], vec![PathBuf::from(file)]] {
            let hits = p.query(&q, &prior)?;
            assert_eq!(hits.iter().map(|h| h.line).collect::<Vec<_>>(), expected);
            assert!(
                hits.iter()
                    .all(|h| h.path == Path::new(file) && (h.column, h.width) == (0, 5))
            );
        }
    }
    Ok(())
}
#[test]
fn missing_helper_and_prestart_cancellation() -> io::Result<()> {
    let p = Project::new()?;
    let q = literal("new");
    for (cancel, kind) in [
        (true, io::ErrorKind::Interrupted),
        (false, io::ErrorKind::NotFound),
    ] {
        let err = scanner::run(
            &p.root.join("missing"),
            &p.root,
            &q,
            &[],
            &AtomicBool::new(cancel),
            |_| panic!(),
        )
        .err()
        .unwrap();
        assert_eq!(err.kind(), kind);
    }
    Ok(())
}

#[test]
fn composed_file_keys_and_grapheme_boundaries() -> io::Result<()> {
    assert_eq!(rank("👩", "👩‍💻.rs", "src/👩‍💻.rs"), None);
    assert_eq!(rank("e", "e\u{346}.rs", "e\u{346}.rs"), None);
    assert_eq!(rank("👩‍💻t", "👩‍💻-test", "👩‍💻-test"), Some(5));
    assert_eq!(rank("👩", "👩‍💻-👩", "👩‍💻-👩"), Some(2));
    let p = Project::new()?;
    let file = "Cafe\u{301}/Cre\u{300}me👩‍💻.txt";
    p.file(file, "word")?;
    let q = Query {
        pattern: "CRÈME👩‍💻".into(),
        folder: "CAFÉ".into(),
        ..Query::default()
    };
    let hits = p.query(&q, &[])?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, Path::new(file));
    assert_eq!(
        p.query(
            &Query {
                folder: "CAFÉ".into(),
                ..literal("word")
            },
            &[]
        )?
        .len(),
        1
    );
    Ok(())
}

impl Project {
    fn helper(&self, script: &str) -> io::Result<PathBuf> {
        use std::os::unix::fs::PermissionsExt;
        self.file("fixture", format!("#!/bin/sh\nset -eu\n{script}\n"))?;
        let path = self.root.join("fixture");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        Ok(path)
    }
}
#[test]
fn cancelled_before_first_record_reaps_own_pid() -> io::Result<()> {
    use std::time::{Duration, Instant};
    let p = Project::new()?;
    let program = p.helper("echo $$ > started\nexec /bin/sleep 30")?;
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| {
            scanner::run(
                &program,
                &p.root,
                &literal("needle"),
                &[],
                &cancel,
                |_| panic!(),
            )
        });
        let start = Instant::now();
        let pid = loop {
            if let Some(pid) = fs::read_to_string(p.root.join("started"))
                .ok()
                .and_then(|s| s.trim().parse::<i32>().ok())
                .filter(|n| *n > 1)
            {
                break Some(pid);
            }
            if handle.is_finished() || start.elapsed() > Duration::from_secs(4) {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let t = Instant::now();
        cancel.store(true, Ordering::Relaxed);
        let result = handle.join().unwrap();
        assert!(matches!(result,Err(e)if e.kind()==io::ErrorKind::Interrupted));
        assert!(t.elapsed() < Duration::from_secs(2));
        let pid = pid.expect("helper did not write PID");
        // SAFETY: A positive, fixture-owned PID and WNOHANG. No signal
        // is sent. ECHILD proves that the child was already reaped.
        assert_eq!(
            unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) },
            -1
        );
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
    });
    Ok(())
}
#[test]
fn both_phases_publish_while_helper_waits() -> io::Result<()> {
    let p = Project::new()?;
    p.file("preferred.txt", "keyword")?;
    p.file("remaining\nfile.txt", "keyword")?;
    let program = p.helper(
        r#"
test -f priority
excluded=no
for arg do
    if [ "$arg" = '!/preferred.txt' ]; then excluded=yes; fi
done
test "$excluded" = yes
printf './remaining\nfile.txt\000'
/bin/sleep 0.03
printf '1\n'
for n in 1 2 3 4 5 6 7 8 9 10; do
    if [ -f published ]; then exit 0; fi
    /bin/sleep 0.10
done
exit 3"#,
    )?;
    let out = scanner::run(
        &program,
        &p.root,
        &literal("keyword"),
        &["preferred.txt".into()],
        &AtomicBool::new(false),
        |r| {
            p.file(
                if r.hits.len() == 1 {
                    "priority"
                } else {
                    "published"
                },
                "ok",
            )
            .unwrap();
        },
    )?;
    assert_eq!(out.hits.len(), 2);
    assert_eq!(out.hits[1].path, Path::new("remaining\nfile.txt"));
    Ok(())
}
#[test]
fn backend_errors_are_distinct_and_diagnostics_are_drained() -> io::Result<()> {
    let p = Project::new()?;
    for (script, error) in [
        ("exit 1", false),
        ("exit 2", false),
        ("echo failure >&2; exit 2", true),
        (
            "/bin/dd if=/dev/zero bs=65536 count=4 >&2 2>/dev/null; exit 2",
            true,
        ),
        ("printf 'truncated';exit 0", true),
        ("exit 7", true),
    ] {
        let program = p.helper(script)?;
        let result = scanner::run(
            &program,
            &p.root,
            &literal("no result"),
            &[],
            &AtomicBool::new(false),
            |_| panic!(),
        );
        assert_eq!(result.is_err(), error, "script {script}");
    }
    Ok(())
}

#[test]
fn same_file_preview_offsets_survive_unicode_and_refresh_on_replace() -> io::Result<()> {
    let p = Project::new()?;
    let path = "中文/条目.txt";
    let mut cache = ContextCache::default();
    let text = (0..150)
        .map(|i| format!("第{i}行😀\u{2028}name={i}\r\n"))
        .collect::<String>();
    p.file(path, &text)?;
    for regex in [false, true] {
        let hits = p.query(
            &Query {
                regex,
                ..literal("name")
            },
            &[],
        )?;
        assert!(hits.len() >= 100);
        cache.preview(&p.root, &hits[0])?;
        let saved = cache.0.clone().unwrap();
        for hit in hits.iter().skip(20).take(100) {
            let lines = cache.preview(&p.root, hit)?;
            let old = hit.context(&p.root)?;
            assert_eq!(lines.len(), old.len());
            for (a, b) in lines.iter().zip(old) {
                assert_eq!(
                    (a.number, &a.text, &a.highlight),
                    (b.number, &b.text, &b.highlight)
                );
            }
            assert!(std::sync::Arc::ptr_eq(cache.0.as_ref().unwrap(), &saved));
        }
    }
    let hit = p.find("name")?.remove(0);
    let prior = cache.0.clone().unwrap();
    p.file("other", text.replace("name", "gone"))?;
    fs::rename(p.root.join("other"), p.root.join(path))?;
    let result = cache.preview(&p.root, &hit)?;
    assert!(result.iter().all(|line| line.highlight.is_empty()));
    assert!(!std::sync::Arc::ptr_eq(cache.0.as_ref().unwrap(), &prior));
    Ok(())
}
