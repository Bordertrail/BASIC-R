use super::*;
use conflict::Resolution;

const MODULE: &str = "deps/依赖, module";
struct Merge {
    parent: tempfile::TempDir,
    ours: String,
    theirs: String,
}
fn head(dir: &Path) -> Result<String> {
    value(git(dir, &["rev-parse", "HEAD"])?)
}
fn conflict_fixture(delete: bool) -> Result<Merge> {
    let source = project();
    let child = source.path();
    let commit = |message: &str| -> Result<String> {
        fs::write(child.join("data"), message)?;
        git(child, &["add", "data"])?;
        git(child, &["commit", "-m", message])?;
        head(child)
    };
    let base = commit("base")?;
    git(child, &["switch", "-c", "topic"])?;
    let theirs = commit("topic")?;
    git(child, &["switch", "main"])?;
    let ours = commit("main")?;
    let parent = project();
    let root = parent.path();
    // Use a real local submodule with a .git file and its own object database.
    git(
        root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--name",
            "child",
            "--",
            child.to_str().unwrap(),
            MODULE,
        ],
    )?;
    let checkout = root.join(MODULE);
    let record = |id: &str| -> Result<()> {
        git(&checkout, &["switch", "--detach", id])?;
        git(root, &["add", "--", MODULE])?;
        git(root, &["commit", "-m", id])?;
        Ok(())
    };
    record(&base)?;
    git(root, &["switch", "-c", "topic"])?;
    if delete {
        git(root, &["rm", "--cached", "--", MODULE])?;
        git(root, &["commit", "-m", "removed"])?;
    } else {
        record(&theirs)?;
    }
    git(root, &["switch", "main"])?;
    record(&ours)?;
    assert!(git(root, &["merge", "topic"]).is_err());
    assert!(!git(root, &["ls-files", "-u"])?.is_empty());
    assert!(git(root, &["cat-file", "-e", &theirs]).is_err());
    Ok(Merge {
        parent,
        ours,
        theirs,
    })
}

#[test]
fn select_each_pointer_and_continue_without_touching_child() -> Result<()> {
    for choice in [Resolution::Ours, Resolution::Theirs] {
        let Merge {
            parent,
            ours,
            theirs,
        } = conflict_fixture(false)?;
        let dir = parent.path();
        let selected = if matches!(choice, Resolution::Ours) {
            &ours
        } else {
            &theirs
        };
        let child = dir.join(MODULE);
        fs::write(child.join("data"), "child staged")?;
        git(&child, &["add", "data"])?;
        fs::write(child.join("data"), "child unsaved")?;
        fs::write(child.join("local"), "untracked")?;
        fs::write(dir.join("other"), "parent staged")?;
        git(dir, &["add", "other"])?;
        let repo = open(dir);
        let change = repo.status.changes.iter().find(|c| c.conflict).unwrap();
        assert!(change.submodule);
        let preview = repo.preview(change, false)?;
        let sides = preview.sides.unwrap();
        let snapshot = repo.conflict(MODULE)?;
        assert!(snapshot.is_submodule() && snapshot.document.is_none());
        for (i, id) in [&ours, &theirs].into_iter().enumerate() {
            assert_eq!(sides[i], snapshot.versions[i + 1]);
            assert_eq!(
                sides[i].as_ref().unwrap().text.as_ref().unwrap(),
                &format!("Subproject commit {id}\n")
            );
        }
        assert!(
            repo.resolve(&snapshot, Resolution::Edit("bad".into()))
                .is_err()
        );
        assert!(repo.resolve(&snapshot, Resolution::Delete).is_err());
        repo.resolve(&snapshot, choice)?;
        assert!(git(dir, &["ls-files", "-u"])?.is_empty());
        let pointer = format!(":{MODULE}");
        assert_eq!(&value(git(dir, &["rev-parse", &pointer])?)?, selected);
        assert_eq!(git(dir, &["show", ":other"])?, b"parent staged");
        assert!(repo.resolve(&snapshot, Resolution::Theirs).is_err());
        open(dir).finish_operation(false)?;
        assert_eq!(
            &value(git(dir, &["rev-parse", &format!("HEAD:{MODULE}")])?)?,
            selected
        );
        assert_eq!(head(&child)?, ours);
        assert_eq!(git(&child, &["show", ":data"])?, b"child staged");
        assert_eq!(fs::read(child.join("data"))?, b"child unsaved");
        assert_eq!(fs::read(child.join("local"))?, b"untracked");
    }
    Ok(())
}

#[test]
fn keep_deletion_only_in_parent_index() -> Result<()> {
    let Merge { parent, ours, .. } = conflict_fixture(true)?;
    let dir = parent.path();
    let child = dir.join(MODULE);
    let repo = open(dir);
    let c = repo.conflict(MODULE)?;
    assert!(c.versions[1].is_some() && c.versions[2].is_none());
    assert!(repo.resolve(&c, Resolution::Theirs).is_err());
    repo.resolve(&c, Resolution::Delete)?;
    assert!(git(dir, &["ls-files", "-s", "--", MODULE])?.is_empty());
    assert_eq!(head(&child)?, ours);
    assert_eq!(fs::read(child.join("data"))?, b"main");
    Ok(())
}

#[test]
fn stale_child_checkout_dirty_file_and_parent_stages_are_rejected() -> Result<()> {
    let Merge { parent, theirs, .. } = conflict_fixture(false)?;
    let dir = parent.path();
    let child = dir.join(MODULE);
    let repo = open(dir);
    let index = git(dir, &["ls-files", "-u", "-z"])?;
    let c = repo.conflict(MODULE)?;
    git(&child, &["switch", "--detach", &theirs])?;
    assert!(repo.resolve(&c, Resolution::Theirs).is_err());
    assert_eq!(git(dir, &["ls-files", "-u", "-z"])?, index);
    fs::write(child.join("data"), "dirty1")?;
    let c = repo.conflict(MODULE)?;
    fs::write(child.join("data"), "dirty2")?;
    assert!(repo.resolve(&c, Resolution::Ours).is_err());
    assert_eq!(git(dir, &["ls-files", "-u", "-z"])?, index);
    let c = repo.conflict(MODULE)?;
    git(dir, &["add", "--", MODULE])?;
    assert!(repo.resolve(&c, Resolution::Ours).is_err());
    assert_eq!(
        value(git(dir, &["rev-parse", &format!(":{MODULE}")])?)?,
        theirs
    );
    assert_eq!(fs::read(child.join("data"))?, b"dirty2");
    Ok(())
}

#[test]
fn uninitialised_checkout_uses_index_without_fetch() -> Result<()> {
    let Merge { parent, theirs, .. } = conflict_fixture(false)?;
    let dir = parent.path();
    let child = dir.join(MODULE);
    fs::rename(&child, dir.join(".git/saved-child"))?;
    fs::create_dir(&child)?;
    let repo = open(dir);
    let c = repo.conflict(MODULE)?;
    assert!(c.is_submodule());
    repo.resolve(&c, Resolution::Theirs)?;
    assert_eq!(
        value(git(dir, &["rev-parse", &format!(":{MODULE}")])?)?,
        theirs
    );
    assert!(child.read_dir()?.next().is_none());
    Ok(())
}

#[test]
fn missing_nested_directory_is_not_created_by_index_resolution() -> Result<()> {
    let Merge { parent, ours, .. } = conflict_fixture(false)?;
    let dir = parent.path();
    fs::rename(dir.join("deps"), dir.join(".git/saved-deps"))?;
    let repo = open(dir);
    let snapshot = repo.conflict(MODULE)?;
    repo.resolve(&snapshot, Resolution::Ours)?;
    assert!(!dir.join("deps").exists());
    assert_eq!(
        value(git(dir, &["rev-parse", &format!(":{MODULE}")])?)?,
        ours
    );
    Ok(())
}

#[test]
fn changed_merge_or_stage_and_busy_index_do_not_apply_reviewed_pointer() -> Result<()> {
    let Merge { parent, ours, .. } = conflict_fixture(false)?;
    let dir = parent.path();
    let repo = open(dir);
    let snapshot = repo.conflict(MODULE)?;
    let before = git(dir, &["ls-files", "-u", "-z"])?;
    let lock = dir.join(".git/index.lock");
    fs::write(&lock, "another writer")?;
    assert!(repo.resolve(&snapshot, Resolution::Theirs).is_err());
    assert_eq!(fs::read(&lock)?, b"another writer");
    assert_eq!(git(dir, &["ls-files", "-u", "-z"])?, before);
    fs::remove_file(lock)?;
    // A new operation may have exactly the same parent, branch and stages.
    open(dir).finish_operation(true)?;
    assert!(git(dir, &["merge", "topic"]).is_err());
    assert_eq!(git(dir, &["ls-files", "-u", "-z"])?, before);
    assert!(repo.resolve(&snapshot, Resolution::Theirs).is_err());
    let current = repo.conflict(MODULE)?;
    let replace = format!("160000 {ours} 3\t{MODULE}\0");
    run(
        dir,
        &["update-index", "-z", "--index-info"],
        Some(replace.as_bytes()),
        &[0],
    )?;
    let after = git(dir, &["ls-files", "-u", "-z"])?;
    assert_ne!(before, after);
    assert!(repo.resolve(&current, Resolution::Theirs).is_err());
    assert_eq!(git(dir, &["ls-files", "-u", "-z"])?, after);
    Ok(())
}

#[test]
fn status_classifies_unmerged_gitlink_from_index_modes() -> Result<()> {
    for modes in [
        "160000 000000 160000",
        "000000 160000 160000",
        "160000 160000 000000",
    ] {
        let record = format!("u UU N... {modes} 000000 a b c 路径\0");
        let status = Status::parse(record.as_bytes())?;
        let change = &status.changes[0];
        assert!(change.conflict && change.submodule && !change.restorable());
    }
    Ok(())
}
