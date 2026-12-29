//! File store examples from the original macOS workspace, on disposable files.
use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

#[test]
fn review_follows_disk_and_declines_stale_save() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let path = Path::new(".env");
    let file = root.join(path);
    let original = "\u{feff}MODE=before\r\n";
    fs::write(&file, original)?;
    let baseline = Document::read(&root, path)?;
    let draft = "MODE=draft\n";
    let ReviewDiff {
        text: patch,
        changed,
        ..
    } = review(&root, &baseline, draft)?;
    assert!(!changed && patch.contains("-MODE=before\n") && patch.contains("+MODE=draft\n"));
    assert_eq!(fs::read(&file)?, original.as_bytes());
    fs::write(&file, "MODE=external\n")?;
    let ReviewDiff {
        text: patch,
        changed,
        ..
    } = review(&root, &baseline, draft)?;
    assert!(changed && patch.contains("-MODE=external\n"));
    assert!(baseline.save(&root, draft).is_err());
    assert_eq!(fs::read(&file)?, b"MODE=external\n");
    Ok(())
}
#[test]
fn private_dotfile_and_external_link() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?.join("project");
    fs::create_dir(&root)?;
    let outside = tmp.path().join("outside.txt");
    fs::write(&outside, "outside")?;
    symlink(outside, root.join("linked.txt"))?;
    let file = root.join(".env");
    fs::write(&file, "\u{feff}KEY=before\r\n")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
    let rows = tree(&root, &BTreeSet::new())?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].path, Path::new(".env"));
    assert!(Document::read(&root, Path::new("linked.txt")).is_err());
    let doc = Document::read(&root, &rows[0].path)?;
    assert_eq!(doc.text, "KEY=before\n");
    doc.save(&root, "KEY=after\nOTHER=value\n")?;
    assert_eq!(
        fs::read(&file)?,
        "\u{feff}KEY=after\r\nOTHER=value\r\n".as_bytes()
    );
    assert_eq!(file.metadata()?.mode() & 0o777, 0o600);
    Ok(())
}
fn names(rows: &[Row], query: &str) -> Vec<String> {
    selection::visible(rows, query)
        .into_iter()
        .map(|i| {
            rows[i]
                .path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}
#[test]
fn nested_filter_retains_ancestors_and_sibling_expansion() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    fs::create_dir_all(root.join("frontend/docs"))?;
    fs::create_dir(root.join("backend"))?;
    fs::write(root.join("frontend/docs/setup.md"), "")?;
    fs::write(root.join("backend/application.yml"), "")?;
    let mut expanded = BTreeSet::new();
    let rows = refresh_tree(&root, &mut expanded)?;
    assert_eq!(names(&rows, ""), ["backend", "frontend"]);
    assert!(names(&rows, "setup").is_empty());
    expanded.extend(["frontend", "frontend/docs", "backend"].map(PathBuf::from));
    let rows = refresh_tree(&root, &mut expanded)?;
    assert_eq!(
        names(&rows, ""),
        ["backend", "application.yml", "frontend", "docs", "setup.md"]
    );
    assert_eq!(
        rows.iter().map(|r| r.depth).collect::<Vec<_>>(),
        [0, 1, 0, 1, 2]
    );
    assert_eq!(names(&rows, "SETUP"), ["frontend", "docs", "setup.md"]);
    expanded.remove(Path::new("frontend"));
    assert_eq!(
        names(&refresh_tree(&root, &mut expanded)?, ""),
        ["backend", "application.yml", "frontend"]
    );
    expanded.insert("frontend".into());
    assert_eq!(
        names(&refresh_tree(&root, &mut expanded)?, "setup"),
        ["frontend", "docs", "setup.md"]
    );
    Ok(())
}
#[test]
fn refresh_forgets_deleted_subtree() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let dir = root.join("src/config");
    let file = dir.join(".env");
    let moved = dir.join(".env.example");
    fs::create_dir_all(&dir)?;
    fs::write(&file, "")?;
    let mut expanded = BTreeSet::from(["src".into(), "src/config".into()]);
    let mut scan = || refresh_tree(&root, &mut expanded).map(|rows| names(&rows, ""));
    assert_eq!(scan()?, ["src", "config", ".env"]);
    fs::rename(&file, &moved)?;
    assert_eq!(scan()?, ["src", "config", ".env.example"]);
    fs::remove_file(moved)?;
    fs::remove_dir(&dir)?;
    assert_eq!(scan()?, ["src"]);
    fs::create_dir(dir)?;
    fs::write(file, "")?;
    assert_eq!(scan()?, ["src", "config"]);
    Ok(())
}
