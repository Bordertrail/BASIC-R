use super::*;

fn change(repo: &Repository, name: &str) -> Change {
    repo.status
        .changes
        .iter()
        .find(|c| c.path == name)
        .unwrap()
        .clone()
}

#[test]
fn restore_review_covers_the_hidden_tail_and_rechecks_branch_and_index() {
    let temp = project();
    let dir = temp.path();
    let path = ":(glob)*.txt";
    let file = dir.join(path);
    fs::write(&file, "head").unwrap();
    fs::write(dir.join("other.txt"), "other").unwrap();
    git(dir, &["add", "-A"]).unwrap();
    open(dir).commit("base").unwrap();
    fs::write(&file, "staged").unwrap();
    git(dir, &["add", "--", path]).unwrap();
    let worktree = format!("{}\n末尾甲\n", "a".repeat(PREVIEW + 48));
    fs::write(&file, &worktree).unwrap();
    let repo = open(dir);
    let preview = repo.preview(&change(&repo, path), false).unwrap();
    assert!(preview.truncated && preview.raw.len() == PREVIEW + 1 && preview.hunks().is_empty());
    assert!(!preview.text.contains("末尾"));
    let review = repo.review_restore(&preview, None, false).unwrap();
    assert!(review.text().ends_with("+末尾甲\n"));
    assert!(review.affects(&file) && !review.affects(&dir.join("other.txt")));
    let changed = worktree.replace('甲', "乙");
    fs::write(&file, &changed).unwrap();
    assert!(matches!(
        Issue::from_error(&repo.restore_reviewed(&review).unwrap_err()),
        Some(Issue::RestoreChanged)
    ));
    assert!(repo.toggle_stage(&preview).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);
    assert_eq!(git(dir, &["show", &format!(":{path}")]).unwrap(), b"staged");
    let refreshed = repo.review_restore(&preview, None, false).unwrap();
    assert!(refreshed.text().ends_with("+末尾乙\n"));
    git(dir, &["switch", "-qc", "other"]).unwrap();
    assert!(repo.restore_reviewed(&refreshed).is_err());
    assert!(open(dir).restore_reviewed(&refreshed).is_err());
    git(dir, &["switch", "-q", "main"]).unwrap();
    let other = project();
    assert!(open(other.path()).restore_reviewed(&refreshed).is_err());
    git(dir, &["restore", "--staged", "--", path]).unwrap();
    assert!(repo.restore_reviewed(&refreshed).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);
    let repo = open(dir);
    let review = repo.review_restore(&preview, None, false).unwrap();
    repo.restore_reviewed(&review).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "head");
    assert_eq!(fs::read_to_string(dir.join("other.txt")).unwrap(), "other");
    assert!(matches!(
        Issue::from_error(&repo.review_restore(&preview, None, false).unwrap_err()),
        Some(Issue::NoRestore)
    ));
}

#[test]
fn restore_after_staged_rename_and_worktree_deletion_only_changes_the_new_path() {
    let temp = project();
    let dir = temp.path();
    fs::write(dir.join("旧"), "原始").unwrap();
    git(dir, &["add", "旧"]).unwrap();
    open(dir).commit("base").unwrap();
    git(dir, &["mv", "旧", "新"]).unwrap();
    fs::write(dir.join("旧"), "同名新文件").unwrap();
    fs::remove_file(dir.join("新")).unwrap();
    let repo = open(dir);
    let change = change(&repo, "新");
    let preview = repo.preview(&change, false).unwrap();
    let review = repo.review_restore(&preview, None, false).unwrap();
    assert!(review.affects(&dir.join("新")));
    assert!(!review.affects(&dir.join("旧")));
    assert!(review.text().contains("deleted file mode"));
    repo.restore_reviewed(&review).unwrap();
    assert_eq!(fs::read_to_string(dir.join("旧")).unwrap(), "同名新文件");
    assert_eq!(fs::read_to_string(dir.join("新")).unwrap(), "原始");
    assert_eq!(git(dir, &["show", ":新"]).unwrap(), "原始".as_bytes());
    assert!(git(dir, &["show", ":旧"]).is_err());
}

#[test]
fn restore_hunk_rejects_an_identical_excerpt_with_a_changed_header() {
    let temp = project();
    let dir = temp.path();
    let file = dir.join("a");
    let base = "line\n".repeat(48);
    fs::write(&file, &base).unwrap();
    git(dir, &["add", "a"]).unwrap();
    open(dir).commit("base").unwrap();
    fs::write(&file, format!("preserve\n{base}old\n")).unwrap();
    let repo = open(dir);
    let change = change(&repo, "a");
    let preview = repo.preview(&change, false).unwrap();
    let review = repo.review_restore(&preview, Some(0), true).unwrap();
    assert_eq!(review.text(), preview.excerpt(Some(0)));
    fs::write(&file, format!("preserve\n{base}new\n")).unwrap();
    let next = repo.preview(&change, false).unwrap();
    assert_eq!(next.excerpt(Some(0)), preview.excerpt(Some(0)));
    assert!(repo.review_restore(&preview, Some(0), true).is_err());
    assert!(repo.restore_reviewed(&review).is_err());
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("preserve\n{base}new\n")
    );
}

#[test]
fn restore_binary_payload_is_hidden_but_bound_to_the_review() {
    let temp = project();
    let dir = temp.path();
    let f = dir.join("a.bin");
    fs::write(&f, b"\0base").unwrap();
    git(dir, &["add", "a.bin"]).unwrap();
    open(dir).commit("base").unwrap();
    fs::write(&f, b"\0newA").unwrap();
    let repo = open(dir);
    let preview = repo.preview(&change(&repo, "a.bin"), false).unwrap();
    assert!(preview.hunks().is_empty());
    assert!(preview.text.contains("Binary files ") && !preview.text.contains("GIT binary patch"));
    let review = repo.review_restore(&preview, None, true).unwrap();
    assert_eq!(review.preview().as_ref(), &preview);
    assert!(review.text().ends_with("Binary content differs"));
    assert!(!review.text().contains("literal ") && !review.text().contains("GIT binary patch"));
    fs::write(&f, b"\0newB").unwrap();
    assert!(repo.toggle_stage(&preview).is_err());
    assert!(repo.restore_reviewed(&review).is_err());
    assert_eq!(fs::read(&f).unwrap(), b"\0newB");
    let review = repo.review_restore(&preview, None, false).unwrap();
    assert!(review.text().ends_with("二进制内容存在差异"));
    repo.restore_reviewed(&review).unwrap();
    assert_eq!(fs::read(&f).unwrap(), b"\0base");
}

#[test]
fn ignore_retry_is_idempotent_and_keeps_bom_crlf_and_literal_paths() {
    let temp = project();
    let dir = temp.path();
    let ignore = dir.join(".gitignore");
    let first = ":(glob)*.txt";
    let last = "a #?![x]\\ ";
    fs::write(&ignore, "\u{feff}# 中文\r\n# 末行").unwrap();
    for name in [first, last, "other.txt"] {
        fs::write(dir.join(name), "keep").unwrap();
    }
    let repo = open(dir);
    let a = change(&repo, first);
    let b = change(&repo, last);
    repo.ignore(&[]).unwrap();
    repo.ignore(std::slice::from_ref(&a)).unwrap();
    let before = fs::metadata(&ignore).unwrap().modified().unwrap();
    repo.ignore(std::slice::from_ref(&a)).unwrap();
    assert_eq!(before, fs::metadata(&ignore).unwrap().modified().unwrap());
    repo.ignore(&[b.clone(), a.clone(), b.clone()]).unwrap();
    let bytes = fs::read_to_string(&ignore).unwrap();
    assert_eq!(
        bytes,
        format!(
            "\u{feff}# 中文\r\n# 末行\r\n/:(glob)\\*.txt\r\n{}\r\n",
            r"/a\ \#\?\!\[x\]\\\ "
        )
    );
    repo.ignore(&[b, a]).unwrap();
    assert_eq!(fs::read_to_string(&ignore).unwrap(), bytes);
    let now = open(dir);
    assert!(
        !now.status
            .changes
            .iter()
            .any(|c| c.path == first || c.path == last)
    );
    assert!(change(&now, "other.txt").untracked);
    for name in [first, last, "other.txt"] {
        assert_eq!(fs::read(dir.join(name)).unwrap(), b"keep");
    }
}

#[test]
fn ignore_rejects_partial_write_on_nested_inclusion_newline_or_newly_tracked_path() {
    let temp = project();
    let dir = temp.path();
    fs::create_dir(dir.join("目录")).unwrap();
    fs::write(dir.join("目录/.gitignore"), "!important\n").unwrap();
    for name in ["目录/important", "normal", "two\nlines", "new"] {
        fs::write(dir.join(name), "keep").unwrap();
    }
    let repo = open(dir);
    git(dir, &["add", "new"]).unwrap();
    for (name, part) in [
        (
            "目录/important",
            "目录/.gitignore explicitly includes 目录/important",
        ),
        ("two\nlines", "contains a line break"),
        ("new", "no longer untracked"),
    ] {
        let err = repo
            .ignore(&[change(&repo, "normal"), change(&repo, name)])
            .unwrap_err();
        assert!(
            Issue::from_error(&err)
                .unwrap()
                .message(true)
                .contains(part)
        );
        assert!(!dir.join(".gitignore").exists());
    }
}

#[test]
fn restore_can_review_a_single_line_beyond_the_standard_git_output_limit() {
    let temp = project();
    let root = temp.path();
    let path = root.join("大行");
    fs::write(&path, "first\n").unwrap();
    git(root, &["add", "大行"]).unwrap();
    open(root).commit("base").unwrap();
    {
        let mut data = fs::File::create(&path).unwrap();
        let block = [b't'; 65536];
        for _ in 0..LIMIT / block.len() + 1 {
            data.write_all(&block).unwrap();
        }
        data.write_all("行末尾😀\n".as_bytes()).unwrap();
    }
    let repo = open(root);
    let preview = repo.preview(&change(&repo, "大行"), false).unwrap();
    assert!(
        preview.truncated
            && preview.raw.len() == PREVIEW + 1
            && preview.raw.capacity() <= 2 * (PREVIEW + 1)
    );
    let review = repo.review_restore(&preview, None, false).unwrap();
    assert!(review.text().len() > LIMIT && review.text().ends_with("行末尾😀\n"));
    let mut output = fs::OpenOptions::new().append(true).open(&path).unwrap();
    output.write_all(b"external\n").unwrap();
    drop(output);
    assert!(repo.restore_reviewed(&review).is_err());
    assert_ne!(fs::metadata(path).unwrap().len(), 6);
    assert_eq!(git(root, &["show", ":大行"]).unwrap(), b"first\n");
}

#[test]
fn draft_guard_accepts_the_filesystem_spelling_of_a_precomposed_git_path() {
    let temp = project();
    let root = temp.path();
    let name = "café🧰.txt";
    let spelling = "cafe\u{301}🧰.txt";
    fs::write(root.join(name), "original").unwrap();
    git(root, &["add", name]).unwrap();
    open(root).commit("base").unwrap();
    fs::write(root.join(name), "modified").unwrap();
    let repo = open(root);
    let change = &repo.status.changes[0];
    assert!(change.affects_document(Path::new(name)));
    assert!(change.affects_document(Path::new(spelling)));
    assert!(!change.affects_document(Path::new("cafe🧰.txt")));
    let review = repo
        .review_restore(&repo.preview(change, false).unwrap(), None, false)
        .unwrap();
    assert!(review.affects(&root.join(spelling)));
    assert!(review.affects(&root.join(name)));
}
