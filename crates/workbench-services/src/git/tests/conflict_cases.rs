use super::*;
use conflict::Resolution;

fn divergent(versions: [&[u8]; 3]) -> tempfile::TempDir {
    let temp = project();
    let dir = temp.path();
    for (index, body) in versions.into_iter().enumerate() {
        if index == 1 {
            git(dir, &["switch", "-c", "topic"]).unwrap();
        }
        if index == 2 {
            git(dir, &["switch", "main"]).unwrap();
        }
        fs::write(dir.join("data"), body).unwrap();
        git(dir, &["add", "data"]).unwrap();
        git(dir, &["commit", "-m", ["base", "topic", "main"][index]]).unwrap();
    }
    temp
}

#[test]
fn binary_choice_preserves_exact_staged_bytes() {
    let temp = divergent([b"\0base", b"\0\xfftheirs", b"\0ours"]);
    let dir = temp.path();
    assert!(git(dir, &["merge", "topic"]).is_err());
    let repo = open(dir);
    let c = repo.conflict("data").unwrap();
    assert!(c.document.is_none());
    assert!(
        c.versions
            .iter()
            .all(|v| v.as_ref().is_some_and(|v| v.text.is_none()))
    );
    assert!(repo.resolve(&c, Resolution::Edit("no".into())).is_err());
    assert!(repo.resolve(&c, Resolution::Delete).is_err());
    assert_eq!(fs::read(dir.join("data")).unwrap(), b"\0ours");
    repo.resolve(&c, Resolution::Theirs).unwrap();
    assert_eq!(git(dir, &["show", ":data"]).unwrap(), b"\0\xfftheirs");
    assert_eq!(fs::read(dir.join("data")).unwrap(), b"\0\xfftheirs");
    assert!(git(dir, &["ls-files", "-u"]).unwrap().is_empty());
}

#[test]
fn continue_cherry_pick_rebase_and_mail_patch() {
    for kind in ["cherry-pick", "rebase", "am"] {
        let temp = divergent([b"base\n", b"topic\n", b"main\n"]);
        let dir = temp.path();
        let attempt = match kind {
            "am" => {
                let patch = git(dir, &["format-patch", "--stdout", "-1", "topic"]).unwrap();
                let file = dir.join(".git/input.patch");
                fs::write(&file, patch).unwrap();
                git(dir, &["am", "-3", file.to_str().unwrap()])
            }
            "rebase" => {
                git(dir, &["switch", "topic"]).unwrap();
                git(dir, &["rebase", "main"])
            }
            _ => git(dir, &[kind, "topic"]),
        };
        assert!(attempt.is_err());
        let repo = open(dir);
        assert_eq!(repo.active_operation(), Some(kind));
        assert!(repo.finish_operation(false).is_err());
        let c = repo.conflict("data").unwrap();
        assert_eq!(
            c.versions[1].as_ref().unwrap().text.as_deref(),
            Some("main\n")
        );
        assert_eq!(
            c.versions[2].as_ref().unwrap().text.as_deref(),
            Some("topic\n")
        );
        repo.resolve(&c, Resolution::Edit("合并😀\n".into()))
            .unwrap();
        assert!(repo.finish_operation(true).is_err());
        open(dir).finish_operation(false).unwrap();
        let done = open(dir);
        assert_eq!(done.active_operation(), None);
        assert!(done.status.changes.is_empty());
        assert_eq!(
            git(dir, &["show", "HEAD:data"]).unwrap(),
            "合并😀\n".as_bytes()
        );
    }
}

#[test]
fn oversized_conflict_checks_bytes_beyond_preview() {
    use std::io::{Seek, SeekFrom, Write};
    let mut content = vec![b'a'; LIMIT + 65];
    content[0] = 0;
    let temp = divergent([b"\0base", b"\0other", &content]);
    let dir = temp.path();
    assert!(git(dir, &["merge", "topic"]).is_err());
    let repo = open(dir);
    let c = repo.conflict("data").unwrap();
    assert!(c.document.is_none() && c.versions[1].as_ref().unwrap().truncated);
    let index = git(dir, &["ls-files", "-u"]).unwrap();
    let mut file = fs::OpenOptions::new()
        .write(true)
        .open(dir.join("data"))
        .unwrap();
    file.seek(SeekFrom::End(-1)).unwrap();
    file.write_all(b"x").unwrap();
    drop(file);
    assert!(repo.resolve(&c, Resolution::Theirs).is_err());
    assert_eq!(git(dir, &["ls-files", "-u"]).unwrap(), index);
    let last = content.len() - 1;
    content[last] = b'x';
    assert_eq!(fs::read(dir.join("data")).unwrap(), content);
    let fresh = repo.conflict("data").unwrap();
    repo.resolve(&fresh, Resolution::Theirs).unwrap();
    assert_eq!(git(dir, &["show", ":data"]).unwrap(), b"\0other");
}

#[test]
fn pair_detects_a_nul_beyond_preview_while_editor_uses_git_heuristic() {
    let mut content = vec![b'q'; PREVIEW + 100];
    content.push(0);
    let temp = divergent([b"base", b"topic", &content]);
    let dir = temp.path();
    assert!(git(dir, &["merge", "topic"]).is_err());
    let repo = open(dir);
    let change = repo.status.changes.iter().find(|c| c.conflict).unwrap();
    let pair = repo.preview(change, false).unwrap();
    assert!(pair.raw.is_empty());
    let sides = pair.sides.unwrap();
    let first = sides[0].as_ref().unwrap();
    assert!(first.truncated && first.text.is_none());
    assert_eq!(sides[1].as_ref().unwrap().text.as_deref(), Some("topic"));
    let conflict = repo.conflict("data").unwrap();
    let first = conflict.versions[1].as_ref().unwrap();
    assert!(first.truncated && first.text.as_ref().unwrap().starts_with("qqq"));
}

#[test]
fn conflict_blocks_keep_the_original_line_breaks_and_utf8_ranges() {
    use conflict::{Choice, blocks};
    for b in ["\n", "\r\n", "\r", "\u{85}", "\u{2028}", "\u{2029}"] {
        let part = [
            "<<<< 主题",
            "😀e\u{301}",
            "|||| 基准",
            "旧文本",
            "====",
            "传入",
            ">>>>\t来源",
            "",
        ]
        .join(b);
        let text = format!("开头😀{b}{part}中间{b}{part}尾行");
        let (items, pending) = blocks(&text, 4);
        assert_eq!(items.len(), 2);
        assert!(pending);
        for item in &items {
            assert_eq!(&text[item.range.clone()], part);
            assert_eq!(
                item.replacement(&text, Choice::Both),
                format!("😀e\u{301}{b}传入{b}")
            );
            assert_eq!(item.replacement(&text, Choice::Theirs), format!("传入{b}"));
        }
        assert!(!blocks(&text, 7).1);
        assert!(blocks(&format!("中文{b}<<<< 留下{b}未解决"), 4).1);
        assert!(!blocks(&format!("===={b}>>>>> more{b}<<<<word"), 4).1);
    }
}
#[test]
fn conflict_unresolved_markers_and_absent_side_do_not_change_the_index_or_worktree() {
    let temp = divergent([b"base\n", b"theirs\n", b"ours\n"]);
    let dir = temp.path();
    assert!(git(dir, &["merge", "topic"]).is_err());
    let repo = open(dir);
    let conflict = repo.conflict("data").unwrap();
    let index = git(dir, &["ls-files", "-u", "-z"]).unwrap();
    let before = fs::read(dir.join("data")).unwrap();
    let err = repo
        .resolve(
            &conflict,
            Resolution::Edit("中文\u{2029}<<<<<<< HEAD".into()),
        )
        .unwrap_err();
    assert!(matches!(
        Issue::from_error(&err),
        Some(Issue::ConflictMarkers)
    ));
    assert!(
        Issue::from_error(&err)
            .unwrap()
            .message(true)
            .starts_with("Resolve the remaining conflict markers")
    );
    let err = repo.resolve(&conflict, Resolution::Delete).unwrap_err();
    assert!(matches!(
        Issue::from_error(&err),
        Some(Issue::ConflictAbsent)
    ));
    assert_eq!(fs::read(dir.join("data")).unwrap(), before);
    assert_eq!(git(dir, &["ls-files", "-u", "-z"]).unwrap(), index);
    fs::write(dir.join("data"), "外部修改").unwrap();
    let err = repo.resolve(&conflict, Resolution::Theirs).unwrap_err();
    assert!(matches!(
        Issue::from_error(&err),
        Some(Issue::ConflictChanged)
    ));
    assert_eq!(fs::read_to_string(dir.join("data")).unwrap(), "外部修改");
    assert_eq!(git(dir, &["ls-files", "-u", "-z"]).unwrap(), index);
}
