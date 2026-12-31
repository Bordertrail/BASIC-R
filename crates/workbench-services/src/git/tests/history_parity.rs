use super::*;

#[test]
fn history_returns_to_all_files_after_literal_selection() -> Result<()> {
    let tmp = project();
    let dir = tmp.path();
    for i in 0..7 {
        fs::write(
            dir.join(format!("context-{i}.md")),
            format!("section {i}\n"),
        )?;
    }
    let literal = "中文 文件[0].txt";
    fs::write(dir.join(literal), "只包含这个文件\n")?;
    fs::write(dir.join("中文 文件0.txt"), "另一个文件\n")?;
    git(dir, &["add", "-A"])?;
    git(dir, &["commit", "-qm", "逐文件查看 9 个文件"])?;
    let repo = open(dir);
    let revision = &repo.history("", 100)?.entries[0];
    let first = file::ReadToken::default();
    let paths = repo.revision_paths_with(revision, Some(&first))?;
    assert_eq!(paths.len(), 9);
    assert_eq!(paths.last().map(String::as_str), Some(literal));
    let single = repo.revision_preview_with(revision, Some(literal), Some(&first))?;
    assert!(!single.truncated && single.text.contains("+只包含这个文件"));
    assert!(!single.text.contains("+另一个文件"));

    first.cancel();
    let next = file::ReadToken::default();
    assert_eq!(repo.revision_paths_with(revision, Some(&next))?, paths);
    let all = repo.revision_preview_with(revision, None, Some(&next))?;
    assert!(!all.truncated);
    assert_eq!(all.text.matches("diff --git ").count(), 9);
    assert!(all.text.contains("+只包含这个文件") && all.text.contains("+另一个文件"));
    Ok(())
}

#[test]
fn marks_staged_and_unstaged_paths() -> Result<()> {
    let tmp = project();
    let dir = tmp.path();
    for (name, text) in [
        ("edited.java", "Initial content"),
        ("old name.md", "Rename me"),
        ("deleted.txt", "Remove me"),
    ] {
        fs::write(dir.join(name), text)?;
    }
    git(dir, &["add", "--all"])?;
    git(dir, &["commit", "-qm", "Initial"])?;
    fs::write(dir.join("edited.java"), "New content")?;
    git(dir, &["mv", "--", "old name.md", "new name.md"])?;
    git(dir, &["rm", "--", "deleted.txt"])?;
    fs::write(dir.join("added.js"), "Staged")?;
    git(dir, &["add", "--", "added.js"])?;
    fs::write(dir.join("added.js"), "Changed after staging")?;
    fs::write(dir.join("new.env"), "Untracked")?;
    let repo = open(dir);
    let marks = repo
        .status
        .changes
        .iter()
        .map(|ch| (repo.root.join(&ch.path), ch.tree_mark()))
        .collect::<std::collections::BTreeMap<_, _>>();
    for (name, mark) in [
        ("edited.java", 'M'),
        ("new name.md", 'R'),
        ("deleted.txt", 'D'),
        ("added.js", 'A'),
        ("new.env", '?'),
    ] {
        assert_eq!(
            marks.get(&repo.root.join(name)),
            Some(&Some(mark)),
            "{name}"
        );
    }
    assert!(!marks.contains_key(&repo.root.join("old name.md")));
    assert!(!marks.contains_key(&repo.root.with_extension("other").join("edited.java")));
    Ok(())
}

#[test]
fn file_preview_caps_bytes_and_retains_indicator() -> Result<()> {
    let tmp = project();
    let root = tmp.path();
    let name = root.join("large.txt");
    fs::write(&name, "A line added in this commit.\n".repeat(10_000))?;
    git(root, &["add", "large.txt"])?;
    git(root, &["commit", "-qm", "Add large file"])?;
    let file = file::File::resolve(&name)?.unwrap();
    let rows = file.revisions("", 1)?;
    let diff = file.preview(&rows[0], &file::ReadToken::default())?;
    assert!(diff.truncated);
    assert_eq!(diff.text.len(), 180_000);
    assert!(diff.text.contains("+A line added in this commit."));
    Ok(())
}

#[test]
fn cancel_blocked_git_reader() -> Result<()> {
    use std::{
        ffi::CString,
        os::unix::fs::OpenOptionsExt,
        time::{Duration, Instant},
    };
    let tmp = project();
    let dir = tmp.path().to_owned();
    let path = dir.join("pending");
    let pipe = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    let writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    let token = file::ReadToken::default();
    let worker = token.clone();
    let handle = std::thread::spawn(move || {
        execute(
            &dir,
            &["config", "--file", "pending", "--get", "status.short"],
            None,
            &[0],
            Some(&worker),
            LIMIT,
        )
    });
    std::thread::sleep(Duration::from_millis(150));
    assert!(!handle.is_finished());
    let start = Instant::now();
    token.cancel();
    while !handle.is_finished() && start.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let elapsed = start.elapsed();
    drop(writer);
    assert_eq!(
        handle.join().unwrap().unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    eprintln!("Cancelled blocked file read in {elapsed:?}");
    assert!(elapsed < Duration::from_secs(3));
    Ok(())
}

#[test]
fn real_history_beyond_output_budget() -> Result<()> {
    let tmp = project();
    let dir = tmp.path();
    // 257 subjects, each 128 KiB, followed in log order by the only match.
    // Repetition keeps the packed fixture small and fast to construct.
    let large = "x".repeat(128 * 1024);
    let mut data = Vec::with_capacity(LIMIT + 256 * 1024);
    for index in 0..=257 {
        let subject = if index == 0 {
            "最早的记录"
        } else {
            &large
        };
        let number = index.to_string();
        writeln!(
            data,
            "commit refs/heads/main\ncommitter Test <test@example.invalid> {} +0000\ndata {}\n{}\nM 100644 inline item.txt\ndata {}\n{}\n",
            1700000000 + index,
            subject.len(),
            subject,
            number.len(),
            number
        )?;
    }
    writeln!(data, "done")?;
    run(dir, &["fast-import", "--quiet"], Some(&data), &[0])?;
    drop(data);
    git(dir, &["checkout", "main", "--", "item.txt"])?;
    let repo = open(dir);
    // The first two records prove the page has a successor. Stop the
    // producer with a full pipe without cancelling another read on the token.
    let token = file::ReadToken::default();
    let first = repo.history_with("xxxxxxxx", 1, &token)?;
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].subject.len(), large.len());
    assert!(first.more && !token.cancelled() && !token.page_ready());
    let result = repo.history_with("最早", 1, &token)?;
    assert_eq!(result.entries.len(), 1);
    assert!(!result.more);
    let file = file::File::resolve(&dir.join("item.txt"))?.unwrap();
    let rows = file.revisions("最早", 1)?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].commit.id, result.entries[0].id);
    assert_eq!(rows[0].paths, ["item.txt"]);
    assert_eq!(result.entries[0].subject, "最早的记录");
    Ok(())
}

#[test]
fn switching_git_rows_interrupts_running_inspectors_without_touching_the_index() -> Result<()> {
    use std::{
        ffi::CString,
        os::unix::fs::OpenOptionsExt,
        time::{Duration, Instant},
    };
    let tmp = project();
    let dir = tmp.path();
    let path = dir.join("改动.txt");
    fs::write(&path, "base\n")?;
    git(dir, &["add", "--all"])?;
    git(dir, &["commit", "-qm", "base"])?;
    git(dir, &["tag", "-am", "tag text", "v1"])?;
    git(dir, &["branch", "other"])?;
    fs::write(&path, "selected\n")?;
    git(dir, &["add", "--all"])?;
    fs::write(&path, "newer\n")?;
    let repo = open(dir);
    let other = repo
        .branches()?
        .into_iter()
        .find(|b| b.name == "other")
        .unwrap();
    let index = fs::read(dir.join(".git/index"))?;
    // Block the real Git children on a config include in this fixture alone.
    let pending = dir.join(".git/reader");
    let pipe = CString::new(pending.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    let writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&pending)?;
    let config = dir.join(".git/config");
    let original = fs::read(&config)?;
    fs::OpenOptions::new()
        .append(true)
        .open(&config)?
        .write_all(b"\n[include]\n path = reader\n")?;
    std::thread::scope(|scope| {
        let token = file::ReadToken::default();
        let reads = (0..4)
            .map(|i| {
                let read = &repo;
                let branch = &other;
                let worker = token.clone();
                scope.spawn(move || {
                    let cancel = Some(&worker);
                    match i {
                        0 | 1 => read
                            .preview_with(&read.status.changes[0], i == 1, cancel)
                            .map(drop),
                        2 => read.tag_with("v1", cancel).map(drop),
                        _ => read.compare_branch_with(branch, None, cancel).map(drop),
                    }
                })
            })
            .collect::<Vec<_>>();
        std::thread::sleep(Duration::from_millis(150));
        let blocked = reads.iter().all(|h| !h.is_finished());
        let start = Instant::now();
        token.cancel();
        while reads.iter().any(|h| !h.is_finished()) && start.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let elapsed = start.elapsed();
        drop(writer);
        assert!(blocked);
        for reader in reads {
            assert_eq!(
                reader.join().unwrap().unwrap_err().kind(),
                std::io::ErrorKind::Interrupted
            );
        }
        eprintln!("Cancelled 4 inspector reads in {elapsed:?}");
        assert!(elapsed < Duration::from_secs(3));
    });
    fs::write(&config, original)?;
    assert_eq!(index, fs::read(dir.join(".git/index"))?);
    assert_eq!(fs::read_to_string(&path)?, "newer\n");
    let token = file::ReadToken::default();
    let change = &repo.status.changes[0];
    assert!(
        repo.preview_with(change, false, Some(&token))?
            .text
            .contains("+newer")
    );
    assert!(
        repo.preview_with(change, true, Some(&token))?
            .text
            .contains("+selected")
    );
    assert_eq!(repo.tag_with("v1", Some(&token))?.annotation, "tag text");
    assert!(
        repo.compare_branch_with(&other, None, Some(&token))?
            .0
            .is_empty()
    );
    Ok(())
}

#[test]
fn preview_boundary_never_introduces_an_invalid_scalar() {
    for scalar in ["é", "界", "😀"] {
        for keep in 0..=scalar.len() {
            let mut bytes = vec![b'x'; PREVIEW - keep];
            bytes.extend(scalar.as_bytes());
            bytes.push(b'!');
            // A large diff only retains PREVIEW + 1 bytes, even in the
            // middle of a four-byte scalar. Keep a whole character if it fits.
            bytes.truncate(PREVIEW + 1);
            let diff = file::FileDiff::from_bytes(&bytes);
            assert!(diff.truncated);
            assert_eq!(
                diff.text.len(),
                if keep == scalar.len() {
                    PREVIEW
                } else {
                    PREVIEW - keep
                }
            );
            assert!(!diff.text.contains('�'));
            assert_eq!(diff.text.ends_with(scalar), keep == scalar.len());
            assert_eq!(
                preview_text(&bytes),
                format!("{}\n… 差异预览已截断", diff.text)
            );
        }
    }
    let invalid = file::FileDiff::from_bytes(&[0xff, 0, 0xe4]);
    assert_eq!(invalid.text, "���");
    assert!(!invalid.truncated);
    let expanded = file::FileDiff::from_bytes(&vec![0xff; PREVIEW]);
    assert!(expanded.truncated && expanded.text.len() <= PREVIEW);
}
