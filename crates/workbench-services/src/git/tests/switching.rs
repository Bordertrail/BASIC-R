use super::*;
use Destination::*;
use Preparation::*;

struct Fixture(tempfile::TempDir);
impl Fixture {
    fn new() -> Self {
        let f = Self(project());
        f.write("tracked", "base");
        f.write(".gitignore", "protected.env\n");
        f.run(&["add", "."]);
        f.run(&["commit", "-m", "Base"]);
        f.run(&["switch", "-c", "target"]);
        f.write("protected.env", "target tracked");
        f.run(&["add", "-f", "protected.env"]);
        f.run(&["commit", "-m", "Target"]);
        f.run(&["switch", "main"]);
        f
    }
    fn run(&self, args: &[&str]) -> String {
        String::from_utf8(git(self.0.path(), args).unwrap())
            .unwrap()
            .trim_end()
            .into()
    }
    fn write(&self, name: &str, value: &str) {
        fs::write(self.0.path().join(name), value).unwrap();
    }
    fn repo(&self) -> Repository {
        open(self.0.path())
    }
    fn branch(&self, name: &str) -> Branch {
        self.repo()
            .branches()
            .unwrap()
            .into_iter()
            .find(|b| b.name == name)
            .unwrap()
    }
    fn target(&self) -> Destination {
        Existing(self.branch("target"))
    }
    fn perform(&self, to: Destination, how: Preparation) -> Result<()> {
        let repo = self.repo();
        repo.switch(&repo.review_switch(to)?, how)
    }
    fn remote(&self) {
        self.run(&["remote", "add", "origin", "."]);
        self.run(&["fetch", "origin"]);
    }
}
#[test]
fn invalid_path_still_counts_and_only_stash_can_prepare_the_switch() -> Result<()> {
    let f = Fixture::new();
    let root = f.0.path();
    let oid = f.run(&["rev-parse", "HEAD:tracked"]);
    let mut input = format!("100644 {oid}\t").into_bytes();
    let invisible = b"opaque-\xff.bin";
    input.extend_from_slice(invisible);
    input.push(0);
    run(
        root,
        &["update-index", "-z", "--index-info"],
        Some(&input),
        &[0],
    )?;
    f.write("visible.txt", "keep this too");
    let repo = f.repo();
    let review = repo.review_switch(f.target())?;
    assert!(!review.can_commit() && review.can_stash());
    assert_eq!(review.status.counts(), [1, 1, 1, 0]);
    assert_eq!(review.status.changes.len(), 1);
    assert_eq!(review.status.changes[0].path, "visible.txt");
    assert!(!review.status.is_clean());
    assert!(repo.switch(&review, Clean).is_err());
    assert!(repo.switch(&review, Commit("refuse".into())).is_err());
    assert!(repo.commit("refuse").is_err());
    assert!(repo.review_amend().is_err());
    assert_eq!(f.run(&["log", "-1", "--format=%s"]), "Base");
    repo.switch(&review, Stash)?;
    assert_eq!(f.run(&["branch", "--show-current"]), "target");
    let staged = git(root, &["ls-tree", "--name-only", "-z", "stash@{0}^2"])?;
    assert!(staged.split(|b| *b == 0).any(|p| p == invisible));
    assert_eq!(f.run(&["show", "stash@{0}^3:visible.txt"]), "keep this too");
    Ok(())
}

#[test]
fn omitted_names_keep_rename_alignment_and_conflicts() -> Result<()> {
    let data=b"2 R. N... 100644 100644 100644 a b R100 new\0old-\xfe\0? \xff\0u UU N... 100644 100644 100644 100644 a b c hidden-\xfe\0? visible\0";
    let status = Status::parse(data)?;
    assert_eq!(status.counts(), [1, 0, 2, 1]);
    assert_eq!(status.conflicts(), 1);
    assert_eq!(status.changes.len(), 1);
    assert_eq!(status.changes[0].path, "visible");
    assert!(!status.paths_complete());
    let mut changed = data.to_vec();
    let hidden = changed.iter().position(|b| *b == 0xff).unwrap();
    changed[hidden] = 0xfe;
    assert_ne!(status, Status::parse(&changed)?);
    Ok(())
}
#[test]
fn clean_and_dirty_preparations() {
    let f = Fixture::new();
    f.perform(f.target(), Clean).unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "target");
    f.run(&["switch", "main"]);
    f.write("notes", "untracked");
    assert!(f.perform(f.target(), Clean).is_err());
    assert_eq!(f.run(&["branch", "--show-current"]), "main");
}
#[test]
fn commit_latest_and_literal_untracked_on_original() {
    let f = Fixture::new();
    f.write("tracked", "staged");
    f.run(&["add", "tracked"]);
    f.write("tracked", "latest");
    f.write(":(literal) name.txt", "new file");
    f.perform(f.target(), Commit("Save reviewed changes".into()))
        .unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "target");
    assert_eq!(
        f.run(&["log", "-1", "--format=%s", "main"]),
        "Save reviewed changes"
    );
    assert_eq!(f.run(&["show", "main:tracked"]), "latest");
    assert_eq!(f.run(&["show", "main::(literal) name.txt"]), "new file");
    assert_eq!(f.run(&["show", "target:tracked"]), "base");
}
#[test]
fn stash_keeps_tracked_and_untracked() {
    let f = Fixture::new();
    f.write("tracked", "dirty");
    f.write("notes", "untracked");
    f.perform(f.target(), Stash).unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "target");
    assert_eq!(f.run(&["status", "--porcelain"]), "");
    assert_eq!(f.run(&["show", "refs/stash^3:notes"]), "untracked");
    assert_eq!(f.run(&["show", "refs/stash:tracked"]), "dirty");
}
#[test]
fn hook_and_stash_lock_failures_keep_files() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    f.write("tracked", "tracked edit");
    f.write("notes", "untracked edit");
    let hook = f.0.path().join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    f.write(".git/hooks/pre-commit", "#!/bin/sh\nexit 1\n");
    fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    let head = f.run(&["rev-parse", "HEAD"]);
    assert!(
        f.perform(f.target(), Commit("Will fail".into()))
            .unwrap_err()
            .to_string()
            .contains("提交失败")
    );
    assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
    f.write(".git/refs/stash.lock", "");
    assert!(
        f.perform(f.target(), Stash)
            .unwrap_err()
            .to_string()
            .contains("储藏失败")
    );
    assert_eq!(f.run(&["branch", "--show-current"]), "main");
    for (name, expected) in [("tracked", "tracked edit"), ("notes", "untracked edit")] {
        assert_eq!(fs::read_to_string(f.0.path().join(name)).unwrap(), expected);
    }
}
#[test]
fn late_changes_and_ignored_destination_are_protected() {
    let f = Fixture::new();
    let repo = f.repo();
    let review = repo.review_switch(f.target()).unwrap();
    f.write("late", "arrived later");
    assert!(repo.switch(&review, Commit("unsafe".into())).is_err());
    assert_eq!(f.run(&["diff", "--cached"]), "");
    f.write("protected.env", "local ignored");
    assert!(
        f.perform(f.target(), Stash)
            .unwrap_err()
            .to_string()
            .contains("改动已保存到储藏。Git 未能完成分支切换。")
    );
    assert_eq!(f.run(&["branch", "--show-current"]), "main");
    assert_eq!(
        fs::read_to_string(f.0.path().join("protected.env")).unwrap(),
        "local ignored"
    );
    assert_eq!(f.run(&["show", "refs/stash^3:late"]), "arrived later");
}
#[test]
fn create_only_after_stash() {
    let f = Fixture::new();
    f.write("tracked", "pending");
    let to = New("feature/new".into(), f.branch("main"));
    assert!(f.perform(to.clone(), Clean).is_err());
    f.perform(to, Stash).unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "feature/new");
    assert_eq!(f.run(&["show", "refs/stash:tracked"]), "pending");
}
#[test]
fn remote_base_without_tracking_and_existing_checkout() {
    let f = Fixture::new();
    f.remote();
    f.run(&["branch", "--set-upstream-to=origin/target", "target"]);
    let remote = f.branch("origin/target");
    f.perform(New("feature/report".into(), remote.clone()), Clean)
        .unwrap();
    assert_eq!(
        f.run(&["rev-parse", "HEAD"]),
        f.run(&["rev-parse", "target"])
    );
    assert!(f.branch("feature/report").upstream.is_none());
    assert_eq!(
        remote.checkout(&f.repo().branches().unwrap()).name,
        "target"
    );
}
#[test]
fn protect_changes_before_other_local_merge() {
    let f = Fixture::new();
    f.run(&["branch", "release"]);
    f.write("draft", "draft");
    let to = Merge(f.branch("target"), f.branch("release"));
    assert!(f.perform(to.clone(), Clean).is_err());
    assert_eq!(f.run(&["branch", "--show-current"]), "main");
    f.perform(to, Stash).unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "release");
    assert_eq!(
        f.run(&["rev-parse", "HEAD"]),
        f.run(&["rev-parse", "target"])
    );
    assert_eq!(f.run(&["show", "refs/stash^3:draft"]), "draft");
}
#[test]
fn moved_source_and_remote_destination_rejected() {
    let f = Fixture::new();
    f.remote();
    let repo = f.repo();
    let review = repo
        .review_switch(Merge(f.branch("target"), f.branch("main")))
        .unwrap();
    f.run(&["branch", "-f", "target", "main"]);
    assert!(repo.switch(&review, Clean).is_err());
    assert!(
        repo.review_switch(Merge(f.branch("main"), f.branch("origin/target")))
            .is_err()
    );
}
#[test]
fn merge_remote_into_current() {
    let f = Fixture::new();
    f.remote();
    f.perform(Merge(f.branch("origin/target"), f.branch("main")), Clean)
        .unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "main");
    assert_eq!(
        f.run(&["rev-parse", "HEAD"]),
        f.run(&["rev-parse", "origin/target"])
    );
    assert_ne!(
        f.run(&["rev-parse", "HEAD"]),
        f.run(&["rev-parse", "origin/main"])
    );
}
#[test]
fn merge_includes_source_commit() {
    let f = Fixture::new();
    f.write("tracked", "pending");
    f.perform(
        Merge(f.branch("main"), f.branch("target")),
        Commit("Save first".into()),
    )
    .unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "target");
    assert_eq!(f.run(&["show", "HEAD:tracked"]), "pending");
    assert_eq!(
        f.run(&["rev-parse", "HEAD^2"]),
        f.run(&["rev-parse", "main"])
    );
}
#[test]
fn track_remote_only_nested_name() {
    let f = Fixture::new();
    f.run(&["branch", "feature/remote", "target"]);
    f.remote();
    f.run(&["branch", "-D", "feature/remote"]);
    let remote = f.branch("origin/feature/remote");
    f.perform(Existing(remote.clone()), Clean).unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "feature/remote");
    assert_eq!(
        remote.checkout(&f.repo().branches().unwrap()).reference(),
        "refs/heads/feature/remote"
    );
}
#[test]
fn conflict_keeps_index_stages() {
    let f = Fixture::new();
    for (branch, version) in [("target", "incoming"), ("main", "local")] {
        f.run(&["switch", branch]);
        f.write("tracked", version);
        f.run(&["commit", "-am", version]);
    }
    assert!(
        f.perform(Merge(f.branch("target"), f.branch("main")), Clean)
            .is_err()
    );
    assert_eq!(f.run(&["show", ":2:tracked"]), "local");
    assert_eq!(f.run(&["show", ":3:tracked"]), "incoming");
}

#[test]
fn invalid_message_leaves_index_untouched() {
    let f = Fixture::new();
    f.write("tracked", "dirty");
    for invalid in ["  ", "draft\0tail"] {
        assert!(f.perform(f.target(), Commit(invalid.into())).is_err());
        assert_eq!(f.run(&["diff", "--cached"]), "");
        assert_eq!(f.run(&["branch", "--show-current"]), "main");
    }
}
#[test]
fn reports_successful_commit_when_checkout_is_blocked() {
    let f = Fixture::new();
    f.write("tracked", "new");
    f.write("protected.env", "protected");
    let error = f
        .perform(f.target(), Commit("saved first".into()))
        .unwrap_err();
    assert!(error.to_string().contains("已创建提交"), "{error}");
    assert_eq!(f.run(&["branch", "--show-current"]), "main");
    assert_eq!(f.run(&["show", "main:tracked"]), "new");
    assert_eq!(
        fs::read_to_string(f.0.path().join("protected.env")).unwrap(),
        "protected"
    );
}

#[test]
fn stash_switch_preserves_existing_entries() {
    let f = Fixture::new();
    f.write("tracked", "earlier");
    f.run(&["stash", "push", "-m", "earlier"]);
    let first = f.run(&["rev-parse", "refs/stash"]);
    f.write("tracked", "later");
    f.perform(f.target(), Stash).unwrap();
    assert_eq!(f.run(&["rev-parse", "stash@{1}"]), first);
    assert_eq!(f.run(&["show", "refs/stash:tracked"]), "later");
}

#[test]
fn detached_merge_keeps_head_detached_and_rejects_moved_refs() {
    let f = Fixture::new();
    let target = f.branch("target");
    assert!(f.repo().merge_detached(&target).is_err());
    f.run(&["switch", "--detach", "main"]);
    let repo = f.repo();
    f.run(&["branch", "-f", "target", "main"]);
    assert!(repo.merge_detached(&target).is_err());
    f.run(&["branch", "-f", "target", &target.oid]);
    repo.merge_detached(&target).unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "");
    assert_eq!(f.run(&["rev-parse", "HEAD"]), target.oid);
}

#[test]
fn create_at_head_handles_detached_and_unborn_branches() {
    let f = Fixture::new();
    f.run(&["switch", "--detach", "target"]);
    f.write("note", "kept");
    f.perform(NewAtHead("from-detached".into()), Commit("save".into()))
        .unwrap();
    assert_eq!(f.run(&["branch", "--show-current"]), "from-detached");
    assert_eq!(f.run(&["show", "HEAD:note"]), "kept");
    assert_eq!(f.run(&["rev-parse", "HEAD^"]), f.branch("target").oid);
    assert!(f.perform(NewAtHead("target".into()), Clean).is_err());
    let empty = Fixture(project());
    empty.perform(NewAtHead("empty".into()), Clean).unwrap();
    assert_eq!(empty.run(&["branch", "--show-current"]), "empty");
}
