use super::*;
use round::{Baseline, Entry, Summary};

#[test]
fn round_pins_the_nested_repo_sorts_like_finder_and_tracks_mode_and_links() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let tmp = project();
    let workspace = tmp.path().canonicalize()?;
    let root = workspace.join("子项目");
    git(&workspace, &["init", "-qb", "main", "子项目"])?;
    fs::create_dir(root.join("来源"))?;
    fs::write(workspace.join("outer"), "outer")?;
    fs::write(root.join("execute"), "unaltered")?;
    fs::set_permissions(root.join("execute"), fs::Permissions::from_mode(0o644))?;
    symlink("not there", root.join("link"))?;
    let base = Baseline::capture(&workspace, Path::new("子项目/来源"))?;
    assert_eq!(base.root, root);
    fs::write(workspace.join("outer"), "outside")?;
    assert!(base.changes()?.is_empty());
    for name in ["file-10", "file-2", "file-1"] {
        fs::write(root.join(name), name)?;
    }
    fs::set_permissions(root.join("execute"), fs::Permissions::from_mode(0o755))?;
    fs::remove_file(root.join("link"))?;
    symlink("still not there", root.join("link"))?;
    let changes = base.changes()?;
    assert_eq!(
        changes
            .iter()
            .map(|e| (e.path.as_str(), e.kind))
            .collect::<Vec<_>>(),
        [
            ("execute", 'M'),
            ("file-1", 'A'),
            ("file-2", 'A'),
            ("file-10", 'A'),
            ("link", 'M')
        ]
    );
    assert_eq!(base.detail(&changes[0])?.summary, Some(Summary::NoHunks));
    assert_eq!(
        base.detail(&changes[4])?.summary,
        Some(Summary::Unavailable)
    );
    assert!(base.detail(&changes[2])?.diff.contains("+file-2"));
    fs::remove_file(root.join("file-2"))?;
    assert_eq!(base.detail(&changes[2])?.summary, Some(Summary::Matches));
    fs::rename(&root, workspace.join("移走的仓库"))?;
    git(&workspace, &["init", "-qb", "main", "子项目"])?;
    fs::write(root.join("execute"), "another checkout")?;
    for error in [
        base.changes().err().unwrap(),
        base.detail(&changes[0]).err().unwrap(),
    ] {
        assert!(matches!(
            Issue::from_error(&error),
            Some(Issue::RepositoryMoved)
        ));
    }
    fs::rename(&root, workspace.join("另一个仓库"))?;
    fs::rename(workspace.join("移走的仓库"), &root)?;
    assert_eq!(base.changes()?.len(), 4);
    let err = Baseline::capture(&root.join("来源"), Path::new(""))
        .err()
        .unwrap();
    assert!(matches!(
        Issue::from_error(&err),
        Some(Issue::RoundRepository)
    ));
    Ok(())
}

#[test]
fn round_parent_keeps_untracked_nested_repository_opaque() -> Result<()> {
    let tmp = project();
    let outer = tmp.path().canonicalize()?;
    git(&outer, &["init", "-qb", "inner", "嵌套"])?;
    fs::write(outer.join("嵌套/only.txt"), "inner")?;
    fs::write(outer.join("轮次.txt"), "保存前\n")?;
    let report = git(
        &outer,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ],
    )?;
    assert!(String::from_utf8_lossy(&report).contains("? 嵌套/"));
    let base = Baseline::capture(&outer, Path::new(""))?;
    fs::write(outer.join("嵌套/only.txt"), "inner changed")?;
    assert!(base.changes()?.is_empty());
    fs::write(outer.join("轮次.txt"), "保存后\n")?;
    let changes = base.changes()?;
    assert_eq!(changes.len(), 1);
    assert_eq!(
        (changes[0].path.as_str(), changes[0].kind),
        ("轮次.txt", 'M')
    );
    assert!(base.detail(&changes[0])?.diff.contains("+保存后"));
    fs::rename(outer.join("嵌套"), tmp.path().join("已移动"))?;
    fs::write(outer.join("嵌套"), "now a regular file\n")?;
    let changes = base.changes()?;
    let regular = changes.iter().find(|e| e.path == "嵌套").unwrap();
    assert_eq!(regular.kind, 'A');
    assert!(base.detail(regular)?.diff.contains("+now a regular file"));
    Ok(())
}

#[test]
fn round_rejects_invalid_git_paths_even_with_other_readable_names() -> Result<()> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let tmp = project();
    let dir = tmp.path().canonicalize()?;
    let base = Baseline::capture(&dir, Path::new(""))?;
    for path in [
        "abc/./p",
        "abc/../x",
        "abc//d",
        "p\0q",
        "/etc",
        "x/.GiT/data",
    ] {
        let err = base
            .detail(&Entry {
                kind: 'M',
                path: path.into(),
            })
            .err()
            .unwrap();
        assert!(
            matches!(Issue::from_error(&err), Some(Issue::RoundEncoding)),
            "{path}"
        );
    }
    // APFS rejects malformed file names. A real Git index can still contain them.
    let oid = value(run(
        &dir,
        &["hash-object", "-w", "--stdin"],
        Some(b"initial\n"),
        &[0],
    )?)?;
    let mut record = format!("100644 {oid}\t").into_bytes();
    let name = OsStr::from_bytes(b"lost-\xff");
    record.extend_from_slice(name.as_bytes());
    record.push(0);
    run(
        &dir,
        &["update-index", "-z", "--index-info"],
        Some(&record),
        &[0],
    )?;
    fs::write(dir.join("valid"), "changed")?;
    for e in [
        base.changes().err().unwrap(),
        Baseline::capture(&dir, Path::new("")).err().unwrap(),
    ] {
        assert!(
            matches!(Issue::from_error(&e), Some(Issue::RoundEncoding)),
            "{e}"
        );
    }
    Ok(())
}

#[test]
fn round_enforces_path_count_on_capture_and_union_without_mutating_the_index() -> Result<()> {
    let tmp = project();
    let dir = tmp.path().canonicalize()?;
    let empty = Baseline::capture(&dir, Path::new(""))?;
    let id = value(run(
        &dir,
        &["hash-object", "-w", "--stdin"],
        Some(b"one\n"),
        &[0],
    )?)?;
    let mut data = Vec::new();
    for i in 0..=4096 {
        write!(data, "100644 {id}\ttracked-{i}\0")?;
    }
    run(
        &dir,
        &["update-index", "-z", "--index-info"],
        Some(&data),
        &[0],
    )?;
    let before = fs::read(dir.join(".git/index"))?;
    for err in [
        Baseline::capture(&dir, Path::new("")).err().unwrap(),
        empty.changes().err().unwrap(),
    ] {
        assert!(
            matches!(Issue::from_error(&err), Some(Issue::RoundPaths)),
            "{err}"
        );
    }
    assert_eq!(fs::read(dir.join(".git/index"))?, before);
    Ok(())
}

#[test]
fn round_hashes_all_dirty_files_after_snapshot_budget_and_never_includes_temp_paths() -> Result<()>
{
    let tmp = project();
    let dir = tmp.path().canonicalize()?;
    let bytes = vec![b'x'; crate::files::MAX_TEXT];
    for i in 0..17 {
        fs::write(dir.join(format!("f{i:02}")), &bytes)?;
    }
    let base = Baseline::capture(&dir, Path::new(""))?;
    fs::write(dir.join("f16"), "末尾\n")?;
    let changes = base.changes()?;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "f16");
    assert_eq!(
        base.detail(&changes[0])?.summary,
        Some(Summary::Unavailable)
    );
    fs::write(dir.join("f16"), bytes)?;
    fs::write(dir.join("f00"), "首项\n")?;
    let changes = base.changes()?;
    assert_eq!(changes.len(), 1);
    let first = base.detail(&changes[0])?;
    assert!(first.diff.starts_with("--- \"a/f00\"\n+++ \"b/f00\"\n@@ ") && first.truncated);
    assert!(!first.diff.contains(dir.to_str().unwrap()));
    Ok(())
}
