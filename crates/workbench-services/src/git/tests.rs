use super::*;
mod change_actions;
mod round_cases;
use std::fs;
pub(super) fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-b", "main"]).unwrap();
    dir
}
fn open(dir: &Path) -> Repository {
    Repository::open(dir).unwrap().unwrap()
}
#[test]
fn literal_path_unborn_stage_undo_and_stale() {
    let temp = project();
    let dir = temp.path();
    let p = ":(glob)*\n中文";
    fs::write(dir.join(p), "一\n").unwrap();
    fs::write(dir.join("other"), "other").unwrap();
    let repo = open(dir);
    assert_eq!(repo.status.branch.as_deref(), Some("main"));
    assert!(repo.status.oid.is_none());
    let review = repo
        .preview(
            repo.status.changes.iter().find(|c| c.path == p).unwrap(),
            false,
        )
        .unwrap();
    assert!(review.text.contains("+一"));
    fs::write(dir.join(p), "二\n").unwrap();
    assert!(repo.toggle_stage(&review).is_err());
    fs::write(dir.join(p), "一\n").unwrap();
    repo.toggle_stage(&review).unwrap();
    let repo = open(dir);
    assert_eq!(repo.status.changes.iter().filter(|c| c.staged()).count(), 1);
    let staged = repo
        .preview(
            repo.status.changes.iter().find(|c| c.path == p).unwrap(),
            true,
        )
        .unwrap();
    repo.toggle_stage(&staged).unwrap();
    assert!(open(dir).status.changes.iter().all(|c| c.untracked));
    assert_eq!(fs::read_to_string(dir.join(p)).unwrap(), "一\n");
}
#[test]
fn rename_both_sides_and_changed_branch() {
    let temp = project();
    let dir = temp.path();
    fs::write(dir.join(" old"), "原文\n").unwrap();
    git(dir, &["add", "--", " old"]).unwrap();
    git(dir, &["commit", "-m", "init"]).unwrap();
    git(dir, &["mv", "--", " old", "-new"]).unwrap();
    fs::write(dir.join("-new"), "修改\n").unwrap();
    let repo = open(dir);
    let change = &repo.status.changes[0];
    assert_eq!(change.original.as_deref(), Some(" old"));
    assert!(change.staged() && change.unstaged());
    let index = repo.preview(change, true).unwrap();
    let work = repo.preview(change, false).unwrap();
    assert!(index.text.contains("rename") && work.text.contains("+修改"));
    git(dir, &["switch", "-c", "parallel"]).unwrap();
    assert!(repo.toggle_stage(&index).is_err());
    let current = open(dir);
    current.toggle_stage(&index).unwrap();
    assert!(open(dir).status.changes.iter().all(|c| !c.staged()));
    assert_eq!(fs::read_to_string(dir.join("-new")).unwrap(), "修改\n");
}

#[test]
fn partial_stage_undo_commit_and_stale_index() {
    let temp = project();
    let dir = temp.path();
    let path = dir.join("变更.md");
    let base = (0..40).map(|n| format!("第 {n} 行\n")).collect::<String>();
    fs::write(&path, &base).unwrap();
    git(dir, &["add", "--", "变更.md"]).unwrap();
    open(dir).commit("初始版本").unwrap();
    let text = base.replace("第 1 行", "首段").replace("第 35 行", "尾段");
    fs::write(&path, &text).unwrap();
    let repo = open(dir);
    let preview = repo.preview(&repo.status.changes[0], false).unwrap();
    assert_eq!(preview.hunks().len(), 2);
    assert!(preview.excerpt(Some(1)).contains("+尾段"));
    repo.stage_hunk(&preview, 1).unwrap();
    let partial = open(dir);
    let index = partial.preview(&partial.status.changes[0], true).unwrap();
    assert!(index.text.contains("尾段") && !index.text.contains("首段"));
    assert!(partial.commit("  ").is_err());
    partial.stage_hunk(&index, 0).unwrap();
    let fresh = open(dir);
    assert!(!fresh.status.changes[0].staged());
    fresh.stage_hunk(&preview, 0).unwrap();
    assert!(partial.commit("过期索引").is_err());
    open(dir).commit("仅首段\n\n说明😀").unwrap();
    let committed = value(git(dir, &["show", "HEAD:变更.md"]).unwrap()).unwrap();
    assert!(committed.contains("首段") && !committed.contains("尾段"));
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert!(
        value(git(dir, &["log", "-1", "--format=%B"]).unwrap())
            .unwrap()
            .contains("说明😀")
    );
}

#[test]
fn batch_and_ignore_paths_as_literals() {
    let temp = project();
    let dir = temp.path();
    for name in ["中文 *.txt", "中文 a.txt", "a\nb", "-file"] {
        fs::write(dir.join(name), "x").unwrap()
    }
    let repo = open(dir);
    let selected = repo
        .status
        .changes
        .iter()
        .filter(|c| c.path.is_ascii())
        .cloned()
        .collect::<Vec<_>>();
    repo.batch_stage(&selected, false).unwrap();
    let staged = open(dir);
    let changes = staged
        .status
        .changes
        .iter()
        .filter(|c| c.staged())
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(changes.len(), 2);
    staged.batch_stage(&changes, true).unwrap();
    let repo = open(dir);
    assert!(repo.ignore(&selected).is_err());
    assert!(!dir.join(".gitignore").exists());
    let change = repo
        .status
        .changes
        .iter()
        .find(|c| c.path == "中文 *.txt")
        .unwrap();
    repo.ignore(std::slice::from_ref(change)).unwrap();
    let fresh = open(dir);
    assert!(!fresh.status.changes.contains(change));
    assert!(fresh.status.changes.iter().any(|c| c.path == "中文 a.txt"));
    fs::create_dir(dir.join("nested")).unwrap();
    fs::write(dir.join("nested/.gitignore"), "!file\n").unwrap();
    fs::write(dir.join("nested/file"), "keep").unwrap();
    let repo = open(dir);
    let nested = repo
        .status
        .changes
        .iter()
        .find(|c| c.path == "nested/file")
        .unwrap();
    assert!(repo.ignore(std::slice::from_ref(nested)).is_err());
}
#[test]
fn restore_preserves_index_and_rejects_replaced_text() {
    let temp = project();
    let dir = temp.path();
    let file = dir.join("a");
    fs::write(&file, "base").unwrap();
    git(dir, &["add", "a"]).unwrap();
    open(dir).commit("base").unwrap();
    let base = "line\n".repeat(40);
    fs::write(&file, &base).unwrap();
    git(dir, &["add", "a"]).unwrap();
    let both = format!("first\n{base}last\n");
    fs::write(&file, &both).unwrap();
    let repo = open(dir);
    let preview = repo.preview(&repo.status.changes[0], false).unwrap();
    let review = repo.review_restore(&preview, None, false).unwrap();
    fs::write(&file, "external").unwrap();
    assert!(repo.restore_reviewed(&review).is_err());
    assert!(repo.review_restore(&preview, Some(1), false).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "external");
    fs::write(&file, &both).unwrap();
    let review = repo.review_restore(&preview, Some(1), false).unwrap();
    repo.restore_reviewed(&review).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("first\n{base}"));
    let repo = open(dir);
    let review = repo.review_restore(&preview, None, false).unwrap();
    assert!(!review.text().contains("+last"));
    repo.restore_reviewed(&review).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), base);
    assert!(open(dir).status.changes[0].staged());
}

#[test]
fn amend_message_staged_and_unpublished_checks() {
    let temp = project();
    let dir = temp.path();
    let file = dir.join("tracked");
    fs::write(&file, "base").unwrap();
    git(dir, &["add", "tracked"]).unwrap();
    open(dir).commit("initial").unwrap();
    fs::write(&file, "second").unwrap();
    git(dir, &["add", "tracked"]).unwrap();
    let repo = open(dir);
    let review = repo.review_amend().unwrap();
    assert_eq!(repo.check_publication(&review).unwrap(), 0);
    assert!(review.staged && review.diff.contains("+second"));
    fs::write(&file, "third").unwrap();
    git(dir, &["add", "tracked"]).unwrap();
    assert!(repo.amend(&review, "new", true).is_err());
    repo.amend(&review, "仅修改说明😀", false).unwrap();
    assert_eq!(git(dir, &["show", "HEAD:tracked"]).unwrap(), b"base");
    assert_eq!(git(dir, &["show", ":tracked"]).unwrap(), b"third");
    let repo = open(dir);
    let review = repo.review_amend().unwrap();
    assert_eq!(review.message, "仅修改说明😀");
    repo.amend(&review, &review.message, true).unwrap();
    assert_eq!(git(dir, &["show", "HEAD:tracked"]).unwrap(), b"third");
    assert!(repo.amend(&review, "stale", false).is_err());
}
#[test]
fn remote_descendant_blocks_amend_without_updating_tracking_refs() {
    let temp = project();
    let dir = temp.path();
    fs::write(dir.join("f"), "original").unwrap();
    git(dir, &["add", "f"]).unwrap();
    open(dir).commit("base").unwrap();
    let peer = project();
    git(peer.path(), &["fetch", dir.to_str().unwrap(), "main"]).unwrap();
    git(peer.path(), &["switch", "-C", "main", "FETCH_HEAD"]).unwrap();
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "--bare", "-b", "main"]).unwrap();
    git(
        dir,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    )
    .unwrap();
    let repo = open(dir);
    let review = repo.review_amend().unwrap();
    assert_eq!(repo.check_publication(&review).unwrap(), 1);
    git(
        peer.path(),
        &["commit", "--allow-empty", "-m", "descendant"],
    )
    .unwrap();
    git(
        peer.path(),
        &["push", remote.path().to_str().unwrap(), "main"],
    )
    .unwrap();
    let before = git(dir, &["show-ref"]).unwrap();
    let e = repo.amend(&review, "禁止", false).unwrap_err();
    assert!(
        e.to_string() == "此提交已发布。请另建一个提交来修正。",
        "{e}"
    );
    assert_eq!(git(dir, &["show-ref"]).unwrap(), before);
    assert!(!dir.join(".git/FETCH_HEAD").exists());
}

#[test]
fn graph_search_path_inspection_cherry_pick_and_revert() {
    let temp = project();
    let dir = temp.path();
    assert!(open(dir).history("", 100).unwrap().entries.is_empty());
    git(dir, &["commit", "--allow-empty", "-m", "base"]).unwrap();
    git(dir, &["switch", "-c", "feature"]).unwrap();
    fs::write(dir.join("目录 文件"), "one").unwrap();
    fs::write(dir.join("two"), "two").unwrap();
    git(dir, &["add", "-A"]).unwrap();
    open(dir).commit("增加文件 Test").unwrap();
    git(dir, &["switch", "main"]).unwrap();
    let repo = open(dir);
    let graph = repo.history("", 1).unwrap();
    assert!(
        graph.more
            && graph.entries[0]
                .graph
                .iter()
                .flatten()
                .any(|run| run.text.contains('*'))
    );
    let token = file::ReadToken::default();
    token.cancel();
    assert_eq!(
        repo.history_with("增加文件 test", 100, &token)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::Interrupted
    );
    let result = repo.history("增加文件 test", 100).unwrap();
    let rev = &result.entries[0];
    assert!(rev.refs.contains("feature") && rev.graph.is_empty());
    assert_eq!(repo.revision_paths(rev).unwrap().len(), 2);
    let diff = repo.revision_diff(rev, Some("目录 文件")).unwrap();
    assert!(diff.contains("+one") && !diff.contains("+two"));
    repo.apply_revision(rev, RevisionAction::Pick).unwrap();
    assert!(dir.join("two").exists());
    open(dir)
        .apply_revision(rev, RevisionAction::Revert)
        .unwrap();
    assert!(!dir.join("two").exists());
}
#[test]
fn stashes_track_untracked_and_check_reordering() {
    let temp = project();
    let dir = temp.path();
    git(dir, &["commit", "--allow-empty", "-m", "base"]).unwrap();
    let file = dir.join("a");
    fs::write(&file, "untracked").unwrap();
    open(dir).save_stash("中文暂存", true).unwrap();
    assert!(!file.exists());
    let repo = open(dir);
    let rev = repo.stashes().unwrap().entries.remove(0);
    assert!(
        rev.subject.contains("中文暂存")
            && repo
                .revision_diff(&rev, None)
                .unwrap()
                .contains("+untracked")
    );
    repo.apply_revision(&rev, RevisionAction::Apply).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "untracked");
    open(dir).save_stash("next", true).unwrap();
    let changed = open(dir)
        .apply_revision(&rev, RevisionAction::Drop)
        .unwrap_err();
    assert!(matches!(
        Issue::from_error(&changed),
        Some(Issue::StashListChanged)
    ));
    open(dir)
        .apply_revision(&rev, RevisionAction::Apply)
        .unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "untracked");
    let now = open(dir);
    let list = now.stashes().unwrap();
    assert_eq!(list.entries.len(), 2);
    now.apply_revision(&list.entries[1], RevisionAction::Drop)
        .unwrap();
    assert_eq!(now.stashes().unwrap().entries.len(), 1);
}

#[test]
fn switch_rechecks_dirty_files_commits_and_stashes() {
    let temp = project();
    let dir = temp.path();
    let file = dir.join("a");
    fs::write(&file, "base").unwrap();
    git(dir, &["add", "a"]).unwrap();
    open(dir).commit("first").unwrap();
    let repo = open(dir);
    let main = repo.branches().unwrap().remove(0);
    let create = repo
        .review_switch(Destination::New("feature".into(), main.clone()))
        .unwrap();
    repo.switch(&create, Preparation::Clean).unwrap();
    fs::write(&file, "one").unwrap();
    let feature = open(dir);
    let target = Destination::Existing(main.clone());
    let before = feature.review_switch(target.clone()).unwrap();
    assert!(feature.switch(&before, Preparation::Clean).is_err());
    fs::write(&file, "two changed").unwrap();
    assert!(feature.switch(&before, Preparation::Stash).is_err());
    let review = feature.review_switch(target.clone()).unwrap();
    feature
        .switch(&review, Preparation::Commit("feature commit".into()))
        .unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "base");
    let repo = open(dir);
    let source = repo
        .branches()
        .unwrap()
        .into_iter()
        .find(|b| b.name == "feature")
        .unwrap();
    let integrate = repo
        .review_switch(Destination::Merge(source.clone(), main))
        .unwrap();
    repo.switch(&integrate, Preparation::Clean).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "two changed");
    fs::write(dir.join("untracked"), "local").unwrap();
    let repo = open(dir);
    let save = repo.review_switch(Destination::Existing(source)).unwrap();
    repo.switch(&save, Preparation::Stash).unwrap();
    assert!(!dir.join("untracked").exists());
    assert!(
        repo.stashes().unwrap().entries[0]
            .subject
            .contains("Ghostty branch switch to feature")
    );
}
#[test]
fn fetch_and_resolve_tracking_by_ref() {
    let upstream = project();
    git(upstream.path(), &["commit", "--allow-empty", "-m", "base"]).unwrap();
    let temp = project();
    let dir = temp.path();
    git(
        dir,
        &["remote", "add", "origin", upstream.path().to_str().unwrap()],
    )
    .unwrap();
    open(dir).fetch("origin").unwrap();
    git(dir, &["switch", "-c", "local", "--track", "origin/main"]).unwrap();
    git(dir, &["branch", "main"]).unwrap();
    let repo = open(dir);
    let branches = repo.branches().unwrap();
    let remote = branches.iter().find(|b| b.remote).unwrap();
    assert_eq!(remote.checkout(&branches).name, "local");
    let target = branches.iter().find(|b| b.name == "main").unwrap().clone();
    let review = repo.review_switch(Destination::Existing(target)).unwrap();
    repo.switch(&review, Preparation::Clean).unwrap();
    assert_eq!(open(dir).status.branch.as_deref(), Some("main"));
}
#[test]
fn returning_stash_requires_clean_worktree_and_keeps_entry() {
    let temp = project();
    let dir = temp.path();
    fs::write(dir.join("f"), "base").unwrap();
    git(dir, &["add", "f"]).unwrap();
    open(dir).commit("base").unwrap();
    fs::write(dir.join("f"), "staged").unwrap();
    git(dir, &["add", "f"]).unwrap();
    fs::write(dir.join("f"), "unstaged").unwrap();
    open(dir)
        .save_stash("Ghostty branch switch to other", true)
        .unwrap();
    let repo = open(dir);
    let stash = repo.returning(&[]).unwrap().remove(0);
    assert!(repo.original_index(&stash).unwrap().contains("+staged"));
    let all = repo.stash_preview(&stash, false).unwrap();
    let staged = repo.stash_preview(&stash, true).unwrap();
    assert!(all.text.contains("+unstaged") && !all.text.contains("+staged"));
    assert!(staged.text.contains("+staged") && !staged.text.contains("+unstaged"));
    assert!(!staged.truncated && !all.truncated);
    let state = tempfile::tempdir().unwrap();
    let store = crate::workspace::Store::new(state.path().into());
    repo.apply_returning(&stash, true).unwrap();
    assert_eq!(git(dir, &["show", ":f"]).unwrap(), b"staged");
    assert_eq!(fs::read_to_string(dir.join("f")).unwrap(), "unstaged");
    assert!(repo.apply_returning(&stash, false).is_err());
    store.record_stash(dir, stash.id).unwrap();
    assert!(
        repo.returning(&store.restored_stashes(dir).unwrap())
            .unwrap()
            .is_empty()
    );
    assert_eq!(repo.stashes().unwrap().entries.len(), 1);
}
#[test]
fn untracked_ignore_reveals_additional_files_after_stash() {
    let temp = project();
    let dir = temp.path();
    git(dir, &["commit", "--allow-empty", "-m", "base"]).unwrap();
    fs::write(dir.join(".gitignore"), "/空白.md\n").unwrap();
    fs::write(dir.join("空白.md"), "preserve").unwrap();
    let repo = open(dir);
    let review = repo
        .review_switch(Destination::New(
            "next".into(),
            repo.branches().unwrap().remove(0),
        ))
        .unwrap();
    let error = repo.switch(&review, Preparation::Stash).unwrap_err();
    let cause = Issue::from_error(&error).unwrap();
    assert_eq!(
        cause.message(false),
        "改动已保存到储藏。Git 未能完成分支切换。\n工作区仍有本地改动。"
    );
    assert_eq!(
        cause.message(true),
        "The changes were saved in Stash. Git did not complete the branch switch.\nThe working tree still has local changes."
    );
    let now = open(dir);
    assert_eq!(now.status.branch.as_deref(), Some("main"));
    assert_eq!(now.stashes().unwrap().entries.len(), 1);
    assert_eq!(now.status.changes[0].path, "空白.md");
    assert_eq!(fs::read_to_string(dir.join("空白.md")).unwrap(), "preserve");
}
#[test]
fn tag_guard_branch_rename_and_changed_push_url() {
    let temp = project();
    let dir = temp.path();
    git(dir, &["commit", "--allow-empty", "-m", "first"]).unwrap();
    let repo = open(dir);
    repo.new_branch("local").unwrap();
    let find = |name: &str| {
        repo.branches()
            .unwrap()
            .into_iter()
            .find(|b| b.name == name)
            .unwrap()
    };
    repo.rename_branch(&find("local"), "改名").unwrap();
    assert!(repo.delete_branch(&find("main")).is_err());
    repo.delete_branch(&find("改名")).unwrap();
    repo.create_tag("light", None, "").unwrap();
    repo.create_tag("v1", repo.status.oid.as_deref(), "中文说明")
        .unwrap();
    let tag = repo.tag("v1").unwrap();
    assert_eq!(tag.annotation, "中文说明");
    assert_eq!(tag.subject, "first");
    assert_eq!(repo.tags().unwrap(), ["light", "v1"]);
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "--bare"]).unwrap();
    git(
        dir,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    )
    .unwrap();
    let preview = repo.preview_tag_push(&tag, "origin").unwrap();
    let other = tempfile::tempdir().unwrap();
    git(other.path(), &["init", "--bare"]).unwrap();
    git(
        dir,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            other.path().to_str().unwrap(),
        ],
    )
    .unwrap();
    assert_eq!(
        repo.push_tag(&preview).unwrap_err().to_string(),
        "远程标签或推送目标已更改。请刷新预览。"
    );
    for bare in [&remote, &other] {
        assert!(git(bare.path(), &["tag", "-l"]).unwrap().is_empty());
    }
    let preview = repo.preview_tag_push(&tag, "origin").unwrap();
    repo.push_tag(&preview).unwrap();
    assert_eq!(git(other.path(), &["tag", "-l"]).unwrap(), b"v1\n");
    assert!(repo.push_tag(&preview).is_err());
    repo.delete_tag(&tag).unwrap();
    repo.create_tag("v1", None, "").unwrap();
    assert_eq!(
        repo.delete_tag(&tag).unwrap_err().to_string(),
        "本地标签已变更。请重新选择并检查新值。"
    );
    assert_eq!(repo.tag("v1").unwrap().target, tag.target);
}

#[test]
fn one_destination_rejecting_tag_or_branch_requires_new_review() -> Result<()> {
    let temp = project();
    let dir = temp.path();
    git(dir, &["commit", "--allow-empty", "-m", "one"])?;
    let primary = tempfile::tempdir()?;
    let mirror = tempfile::tempdir()?;
    let first = primary.path().to_str().unwrap();
    let second = mirror.path().to_str().unwrap();
    git(dir, &["remote", "add", "both", first])?;
    for url in [first, second] {
        git(dir, &["init", "--bare", url])?;
        git(dir, &["remote", "set-url", "--add", "--push", "both", url])?;
    }
    let repo = open(dir);
    repo.create_tag("版本", None, "说明")?;
    let tag = repo.tag("版本")?;
    let preview = repo.preview_tag_push(&tag, "both")?;
    let branch = repo.preview_push("both")?;
    assert_eq!(preview.destination_count(), 2);
    assert_eq!(branch.destinations(), 2);
    // No network access or hooks. The second local repository refuses
    // writes after both previews were approved.
    git(mirror.path(), &["config", "receive.hideRefs", "refs/"])?;
    for e in [
        repo.push_tag(&preview).unwrap_err(),
        repo.push_reviewed(&branch).unwrap_err(),
    ] {
        let reason = e.to_string();
        assert!(
            reason.contains("remote rejected") && reason.contains("hidden ref"),
            "{reason}"
        );
    }
    assert_eq!(
        tag.object,
        value(git(primary.path(), &["rev-parse", "refs/tags/版本"])?)?
    );
    assert_eq!(
        repo.status.oid.as_deref(),
        Some(value(git(primary.path(), &["rev-parse", "refs/heads/main"])?)?.as_str())
    );
    assert!(git(mirror.path(), &["for-each-ref"])?.is_empty());
    assert!(open(dir).upstream()?.is_none());
    git(mirror.path(), &["config", "--unset", "receive.hideRefs"])?;
    // Retrying a stale preview may not write to the missing destination.
    for e in [
        repo.push_tag(&preview).unwrap_err(),
        repo.push_reviewed(&branch).unwrap_err(),
        repo.preview_tag_push(&tag, "both").err().unwrap(),
        repo.preview_push("both").err().unwrap(),
    ] {
        assert!(
            matches!(Issue::from_error(&e), Some(Issue::DifferentEndpoints)),
            "{e}"
        );
    }
    assert!(git(mirror.path(), &["for-each-ref"])?.is_empty());
    // Review the absent destination on its own, then check the shared tip.
    git(dir, &["remote", "add", "missing", second])?;
    let retry = repo.preview_tag_push(&tag, "missing")?;
    assert_eq!(retry.destination_count(), 1);
    repo.push_tag(&retry)?;
    assert_eq!(
        repo.preview_tag_push(&tag, "both")?.existing,
        Some(tag.object)
    );
    assert!(repo.push_tag(&preview).is_err());
    assert!(open(dir).upstream()?.is_none());
    Ok(())
}

#[test]
fn applying_a_conflicting_stash_leaves_resolvable_stages_and_the_stash() -> Result<()> {
    let temp = project();
    let dir = temp.path();
    let file = dir.join("冲突.txt");
    fs::write(&file, "base\n")?;
    git(dir, &["add", "--", "冲突.txt"])?;
    open(dir).commit("base")?;
    fs::write(&file, "saved\n")?;
    open(dir).save_stash("临时修改", false)?;
    let stash = open(dir).stashes()?.entries.remove(0);
    fs::write(&file, "current\n")?;
    git(dir, &["add", "--", "冲突.txt"])?;
    open(dir).commit("current")?;
    let issue = open(dir)
        .apply_revision(&stash, RevisionAction::Apply)
        .unwrap_err();
    assert!(issue.to_string().contains("CONFLICT"), "{issue}");
    let now = open(dir);
    assert_eq!(now.status.conflicts(), 1);
    assert_eq!(now.stashes()?.entries, [stash]);
    for (stage, expected) in [(1, "base"), (2, "current"), (3, "saved")] {
        assert_eq!(
            value(git(dir, &["show", &format!(":{stage}:冲突.txt")])?)?,
            expected
        );
    }
    Ok(())
}

fn conflicting_merge() -> tempfile::TempDir {
    let temp = project();
    let dir = temp.path();
    let commit = |body: &str| {
        fs::write(dir.join("冲突.txt"), body).unwrap();
        git(dir, &["add", "--", "冲突.txt"]).unwrap();
        git(dir, &["commit", "-m", body]).unwrap();
    };
    commit("base");
    git(dir, &["switch", "-c", "topic"]).unwrap();
    commit("theirs");
    git(dir, &["switch", "main"]).unwrap();
    commit("ours");
    assert!(git(dir, &["merge", "topic"]).is_err());
    temp
}
#[test]
fn operation_abort_and_continue_recheck_conflicts() {
    let temp = conflicting_merge();
    let dir = temp.path();
    let repo = open(dir);
    assert_eq!(repo.active_operation(), Some("merge"));
    assert!(repo.finish_operation(false).is_err());
    fs::write(dir.join("冲突.txt"), "resolution").unwrap();
    assert!(repo.finish_operation(true).is_err());
    git(dir, &["add", "--", "冲突.txt"]).unwrap();
    open(dir).finish_operation(false).unwrap();
    assert_eq!(open(dir).active_operation(), None);
    assert_eq!(git(dir, &["show", "HEAD:冲突.txt"]).unwrap(), b"resolution");
    let other = conflicting_merge();
    let repo = open(other.path());
    repo.finish_operation(true).unwrap();
    assert!(repo.finish_operation(true).is_err());
    assert_eq!(fs::read(other.path().join("冲突.txt")).unwrap(), b"ours");
}
#[test]
fn diff3_blocks_custom_size_and_unicode() {
    use conflict::*;
    let draft = "前😀\r\n<<<< 本地\r\n本地\r\n|||| 基线\r\n旧\r\n====\r\n远端\r\n>>>>\r\n尾";
    let (items, remaining) = blocks(draft, 4);
    assert!(remaining);
    assert_eq!(items.len(), 1);
    let mut text = draft.to_owned();
    text.replace_range(
        items[0].range.clone(),
        &items[0].replacement(draft, Choice::Both),
    );
    assert_eq!(text, "前😀\r\n本地\r\n远端\r\n尾");
    assert!(!blocks(&text, 4).1);
    assert!(!blocks("=======\n<<<<<<<<\n<<<<<<<word", 7).1);
    assert!(blocks(">>>>>>> end", 7).1);
}
#[test]
fn resolve_conflict_refuses_stale_worktree_and_markers() {
    use conflict::*;
    let temp = conflicting_merge();
    let dir = temp.path();
    let repo = open(dir);
    let path = "冲突.txt";
    let c = repo.conflict(path).unwrap();
    assert_eq!(
        c.versions[0].as_ref().unwrap().text.as_deref(),
        Some("base")
    );
    assert!(repo.resolve(&c, Resolution::Delete).is_err());
    assert!(
        repo.resolve(
            &c,
            Resolution::Edit(c.document.as_ref().unwrap().text.clone())
        )
        .is_err()
    );
    fs::write(dir.join(path), "external").unwrap();
    assert!(repo.resolve(&c, Resolution::Theirs).is_err());
    assert_eq!(fs::read(dir.join(path)).unwrap(), b"external");
    let c = repo.conflict(path).unwrap();
    repo.resolve(&c, Resolution::Edit("已合并😀".into()))
        .unwrap();
    assert_eq!(
        git(dir, &["show", ":冲突.txt"]).unwrap(),
        "已合并😀".as_bytes()
    );
    assert!(repo.resolve(&c, Resolution::Ours).is_err());
    open(dir).finish_operation(false).unwrap();
}

#[test]
fn resolve_entire_version_or_keep_deletion() {
    use conflict::*;
    for (choice, expected) in [(Resolution::Ours, "ours"), (Resolution::Theirs, "theirs")] {
        let temp = conflicting_merge();
        let repo = open(temp.path());
        let c = repo.conflict("冲突.txt").unwrap();
        repo.resolve(&c, choice).unwrap();
        assert_eq!(
            git(temp.path(), &["show", ":冲突.txt"]).unwrap(),
            expected.as_bytes()
        );
        assert!(!open(temp.path()).status.changes.iter().any(|v| v.conflict));
    }
    let temp = project();
    let dir = temp.path();
    let name = ":(glob)*";
    fs::write(dir.join(name), "base").unwrap();
    fs::write(dir.join("other"), "safe").unwrap();
    git(dir, &["add", "--", name, "other"]).unwrap();
    git(dir, &["commit", "-m", "base"]).unwrap();
    git(dir, &["switch", "-c", "deleted"]).unwrap();
    git(dir, &["rm", "--", name]).unwrap();
    git(dir, &["commit", "-m", "deleted"]).unwrap();
    git(dir, &["switch", "main"]).unwrap();
    fs::write(dir.join(name), "changed").unwrap();
    git(dir, &["commit", "-am", "modify"]).unwrap();
    assert!(git(dir, &["merge", "deleted"]).is_err());
    let repo = open(dir);
    let c = repo.conflict(name).unwrap();
    assert!(repo.resolve(&c, Resolution::Theirs).is_err());
    repo.resolve(&c, Resolution::Delete).unwrap();
    assert!(!dir.join(name).exists());
    assert_eq!(fs::read(dir.join("other")).unwrap(), b"safe");
}

#[test]
fn linked_worktree_locked_detached_status_and_prunable() {
    let temp = project();
    let dir = temp.path();
    git(dir, &["commit", "--allow-empty", "-m", "base"]).unwrap();
    let other = tempfile::tempdir().unwrap();
    let linked = other
        .path()
        .canonicalize()
        .unwrap()
        .join("目录 空格\n下一行");
    let path = linked.to_str().unwrap();
    git(dir, &["worktree", "add", "--detach", path]).unwrap();
    git(dir, &["worktree", "lock", "--reason", "test", path]).unwrap();
    let repo = open(dir);
    let trees = repo.worktrees().unwrap();
    assert_eq!(trees.len(), 2);
    let tree = trees.iter().find(|t| t.directory == linked).unwrap();
    assert!(tree.locked && tree.available && tree.branch.is_none());
    fs::write(linked.join("one"), "a").unwrap();
    fs::write(linked.join("two"), "b").unwrap();
    git(&linked, &["add", "--", "one"]).unwrap();
    let status = repo.worktree_status(tree).unwrap();
    assert_eq!(status.changes.len(), 2);
    assert!(status.changes.iter().any(Change::staged));
    assert!(status.changes.iter().any(|v| v.untracked));
    git(dir, &["worktree", "unlock", path]).unwrap();
    fs::rename(&linked, other.path().join("moved")).unwrap();
    assert!(repo.worktree_status(tree).is_err());
    assert!(
        repo.worktrees()
            .unwrap()
            .iter()
            .any(|t| t.prunable && !t.available)
    );
}

#[test]
fn remote_primary_only_duplicates_and_changes() {
    use remotes::Edit::*;
    let temp = project();
    let dir = temp.path();
    let repo = open(dir);
    let read = || repo.configured_remotes().unwrap().remove(0);
    assert!(repo.edit_remote(Add, None, "-f", "repo").is_err());
    assert!(repo.edit_remote(Add, None, "base", "repo\nother").is_err());
    repo.edit_remote(Add, None, "base", "./local [one]")
        .unwrap();
    repo.edit_remote(Rename, Some(&read()), "origin", "")
        .unwrap();
    let old = read();
    git(dir, &["config", "--add", "remote.origin.url", "./two"]).unwrap();
    assert!(repo.edit_remote(Remove, Some(&old), "", "").is_err());
    repo.edit_remote(Fetch, Some(&read()), "", "./three")
        .unwrap();
    assert_eq!(read().fetch, ["./three", "./two"]);
    repo.edit_remote(Push, Some(&read()), "", "./push").unwrap();
    assert_eq!(read().push, ["./push"]);
    repo.edit_remote(Reset, Some(&read()), "", "").unwrap();
    assert!(read().push.is_empty());
    git(dir, &["config", "--add", "remote.origin.url", "./three"]).unwrap();
    assert!(
        repo.edit_remote(Fetch, Some(&read()), "", "./four")
            .is_err()
    );
    repo.edit_remote(Remove, Some(&read()), "", "").unwrap();
    assert!(repo.remotes().unwrap().is_empty());
}

#[test]
fn sync_review_rejects_replaced_push_url_until_refreshed() -> Result<()> {
    let local = project();
    let dir = local.path();
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    for remote in [&first, &second] {
        git(remote.path(), &["init", "--bare", "-b", "main"])?;
    }
    git(
        dir,
        &["remote", "add", "origin", first.path().to_str().unwrap()],
    )?;
    git(dir, &["commit", "--allow-empty", "-m", "reviewed"])?;
    let repo = open(dir);
    let preview = repo.preview_push("origin")?;
    git(
        dir,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            second.path().to_str().unwrap(),
        ],
    )?;
    assert_eq!(
        repo.push_reviewed(&preview).unwrap_err().to_string(),
        "远程分支或目标已变化。请重新检查推送。"
    );
    assert!(repo.upstream()?.is_none());
    for remote in [&first, &second] {
        assert!(git(remote.path(), &["for-each-ref"])?.is_empty());
    }
    let refreshed = repo.preview_push("origin")?;
    assert_eq!(refreshed.commits.entries, preview.commits.entries);
    repo.push_reviewed(&refreshed)?;
    assert!(git(first.path(), &["for-each-ref"])?.is_empty());
    assert_eq!(
        git(second.path(), &["rev-parse", "main"])?,
        git(dir, &["rev-parse", "HEAD"])?
    );
    Ok(())
}
#[test]
fn publish_review_fetch_compare_pull_and_divergence() {
    let local = project();
    let origin = tempfile::tempdir().unwrap();
    let dir = local.path();
    git(origin.path(), &["init", "--bare", "-b", "main"]).unwrap();
    git(
        dir,
        &["remote", "add", "origin", origin.path().to_str().unwrap()],
    )
    .unwrap();
    git(dir, &["commit", "--allow-empty", "-m", "初次"]).unwrap();
    git(
        dir,
        &["config", "--add", "remote.origin.fetch", "^refs/heads/main"],
    )
    .unwrap();
    assert!(open(dir).preview_push("origin").is_err());
    git(
        dir,
        &[
            "config",
            "--fixed-value",
            "--unset-all",
            "remote.origin.fetch",
            "^refs/heads/main",
        ],
    )
    .unwrap();
    let repo = open(dir);
    let publish = repo.preview_push("origin").unwrap();
    assert!(publish.previous.is_none() && publish.fast_forward);
    assert_eq!(publish.commits.total, 1);
    assert_eq!(publish.commits.entries[0].subject, "初次");
    repo.push_reviewed(&publish).unwrap();
    assert!(repo.push_reviewed(&publish).is_err());
    let upstream = open(dir).upstream().unwrap().unwrap();
    assert_eq!(upstream.tracking, "refs/remotes/origin/main");
    let peer = project();
    let other = peer.path();
    git(
        other,
        &["remote", "add", "origin", origin.path().to_str().unwrap()],
    )
    .unwrap();
    git(other, &["fetch", "origin"]).unwrap();
    git(other, &["switch", "-C", "main", "origin/main"]).unwrap();
    let advance = || {
        git(other, &["commit", "--allow-empty", "-m", "peer"]).unwrap();
        git(other, &["push", "origin", "main"]).unwrap();
    };
    advance();
    open(dir).fetch("origin").unwrap();
    let repo = open(dir);
    assert_eq!(repo.sync_commits(&upstream, true).unwrap().total, 1);
    let remote = repo
        .branches()
        .unwrap()
        .into_iter()
        .find(|b| b.remote)
        .unwrap();
    let ranges = repo.compare_commits(&remote).unwrap();
    assert_eq!((ranges[0].total, ranges[1].total), (1, 0));
    repo.pull(&upstream).unwrap();
    assert_eq!(open(dir).status.oid, open(other).status.oid);
    git(dir, &["commit", "--allow-empty", "-m", "local"]).unwrap();
    let repo = open(dir);
    assert_eq!(repo.sync_commits(&upstream, false).unwrap().total, 1);
    let preview = repo.preview_push("origin").unwrap();
    assert!(preview.fast_forward);
    advance();
    assert!(repo.push_reviewed(&preview).is_err());
    let diverged = repo.preview_push("origin").unwrap();
    assert!(!diverged.fast_forward);
    assert!(repo.push_reviewed(&diverged).is_err());
    assert!(repo.pull(&upstream).is_err());
    assert_eq!(open(dir).status.oid, repo.status.oid);
    assert_eq!(
        git(origin.path(), &["rev-parse", "main"]).unwrap(),
        git(other, &["rev-parse", "main"]).unwrap()
    );
}
#[test]
fn file_follow_renames_scoped_diff_and_unsaved_blame() {
    use file::{Attribution, File};
    let temp = project();
    let dir = temp.path();
    let old = "前\n文.txt";
    let new = ":(glob)*";
    fs::write(dir.join(old), "中文😀\n保留\n").unwrap();
    fs::write(dir.join("other"), "unrelated").unwrap();
    git(dir, &["add", "--", old, "other"]).unwrap();
    git(dir, &["commit", "-m", "first"]).unwrap();
    fs::rename(dir.join(old), dir.join(new)).unwrap();
    git(dir, &["add", "-A"]).unwrap();
    git(dir, &["commit", "-m", "改名"]).unwrap();
    let file = File::resolve(&dir.join(new)).unwrap().unwrap();
    let entries = file.revisions("", 80).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].paths, [old, new]);
    assert_eq!(file.revisions(old, 80).unwrap().len(), 2);
    assert_eq!(file.revisions(new, 80).unwrap().len(), 1);
    assert!(file.revisions("other", 80).unwrap().is_empty());
    assert!(file.diff(&entries[0]).unwrap().contains("rename from"));
    assert!(!file.diff(&entries[1]).unwrap().contains("unrelated"));
    assert_eq!(
        file.revisions("FIRST", 1).unwrap()[0].commit.id,
        entries[1].commit.id
    );
    let draft = "中文😀\n未提交\n";
    assert!(matches!(file.blame(1,draft).unwrap(),Attribution::Commit(v)if v.subject=="first"));
    assert!(matches!(
        file.blame(2, draft).unwrap(),
        Attribution::Uncommitted
    ));
    assert!(matches!(file.blame(3, draft).unwrap(), Attribution::None));
}
#[test]
fn round_keeps_initial_dirty_untracked_and_committed_content() {
    let temp = project();
    let d = temp.path().canonicalize().unwrap();
    for name in ["dirty", "clean", "ignored-index", "gone"] {
        fs::write(d.join(name), "initial\n").unwrap()
    }
    git(&d, &["add", "."]).unwrap();
    git(&d, &["commit", "-m", "base"]).unwrap();
    fs::write(d.join("dirty"), "before\n").unwrap();
    fs::write(d.join("新 文件"), "untracked\n").unwrap();
    std::os::unix::fs::symlink("/dev/null", d.join("link")).unwrap();
    let base = round::Baseline::capture(&d, Path::new("")).unwrap();
    assert!(base.changes().unwrap().is_empty());
    fs::write(d.join("dirty"), "after\n").unwrap();
    fs::write(d.join("clean"), "also\n").unwrap();
    fs::remove_file(d.join("gone")).unwrap();
    fs::remove_file(d.join("link")).unwrap();
    git(&d, &["add", "."]).unwrap();
    git(&d, &["commit", "-m", "after"]).unwrap();
    git(&d, &["rm", "--cached", "ignored-index"]).unwrap();
    let changes = base.changes().unwrap();
    assert_eq!(
        changes
            .iter()
            .map(|v| (&*v.path, v.kind))
            .collect::<Vec<_>>(),
        [("clean", 'M'), ("dirty", 'M'), ("gone", 'D'), ("link", 'D')]
    );
    let detail = base.detail(&changes[1]).unwrap();
    assert!(detail.diff.contains("-before") && detail.diff.contains("+after"));
    assert!(!detail.diff.contains(d.to_str().unwrap()));
    assert!(base.detail(&changes[0]).unwrap().diff.contains("-initial"));
    assert!(base.detail(&changes[3]).unwrap().summary.is_some());
    fs::write(d.join("ignored-index"), "changed\n").unwrap();
    let removed = base
        .changes()
        .unwrap()
        .into_iter()
        .find(|c| c.path == "ignored-index")
        .unwrap();
    assert_eq!(removed.kind, 'M');
    assert!(base.detail(&removed).unwrap().diff.contains("+changed"));
}
#[test]
fn round_truncation_is_metadata_for_both_clean_and_dirty_files() {
    let t = project();
    let d = t.path().canonicalize().unwrap();
    for name in ["已提交", "已有修改"] {
        fs::write(d.join(name), "initial\n").unwrap();
    }
    git(&d, &["add", "."]).unwrap();
    git(&d, &["commit", "-m", "base"]).unwrap();
    fs::write(d.join("已有修改"), "dirty\n").unwrap();
    let base = round::Baseline::capture(&d, Path::new("")).unwrap();
    for name in ["已提交", "已有修改"] {
        fs::write(d.join(name), "中😀文\n".repeat(PREVIEW / 8)).unwrap();
    }
    let changes = base.changes().unwrap();
    assert_eq!(changes.len(), 2);
    for change in changes {
        let detail = base.detail(&change).unwrap();
        assert!(detail.truncated && detail.diff.len() <= PREVIEW);
        assert!(detail.diff.contains("+中😀文"));
        assert!(!detail.diff.contains("差异预览已截断"));
        assert!(detail.diff.contains(if change.path == "已有修改" {
            "-dirty"
        } else {
            "-initial"
        }));
        fs::write(d.join(&change.path), "小文件\n").unwrap();
        let small = base.detail(&change).unwrap();
        assert!(!small.truncated && small.diff.contains("+小文件"));
    }
}
#[test]
fn round_handles_first_commit_and_binary_addition() {
    let t = project();
    let d = t.path().canonicalize().unwrap();
    let base = round::Baseline::capture(&d, Path::new("")).unwrap();
    fs::write(d.join("new"), "hello").unwrap();
    git(&d, &["add", "new"]).unwrap();
    git(&d, &["commit", "-m", "first"]).unwrap();
    fs::write(d.join("x"), [0, 1]).unwrap();
    let changes = base.changes().unwrap();
    assert_eq!(changes.len(), 2);
    assert!(base.detail(&changes[0]).unwrap().diff.contains("+hello"));
    assert!(base.detail(&changes[1]).unwrap().summary.is_some());
    assert!(round::Baseline::capture(&d, Path::new("..")).is_err());
}

mod switching;

mod history_parity;

#[test]
fn conflict_marker_width_crlf_and_unfinished_blocks() {
    let mut source = [
        "前置 😀",
        "<<<<<<<<< HEAD",
        "当前",
        "||||||||| base",
        "原始",
        "=========",
        "传入",
        ">>>>>>>>> topic",
        "保留",
        "",
    ]
    .join("\r\n");
    let (blocks, remaining) = conflict::blocks(&source, 9);
    assert!(remaining && blocks.len() == 1);
    let both = blocks[0].replacement(&source, conflict::Choice::Both);
    source.replace_range(blocks[0].range.clone(), &both);
    assert_eq!(source, "前置 😀\r\n当前\r\n传入\r\n保留\r\n");
    assert!(!conflict::blocks(&source, 9).1);
    assert_eq!(
        conflict::blocks("first\n<<<<<<< HEAD\nunfinished\n", 7),
        (vec![], true)
    );
    assert!(!conflict::blocks("=======\n", 7).1);
}

#[test]
fn amend_keeps_index_worktree_and_hash_prefixed_body() -> Result<()> {
    let tmp = project();
    let root = tmp.path();
    let file = root.join("tracked.txt");
    fs::write(&file, "original\n")?;
    git(root, &["add", "tracked.txt"])?;
    open(root).commit("Initial")?;
    fs::write(&file, "staged\n")?;
    git(root, &["add", "tracked.txt"])?;
    fs::write(&file, "unstaged\n")?;
    let repo = open(root);
    let review = repo.review_amend()?;
    assert!(review.diff.contains("+staged") && !review.diff.contains("+unstaged"));
    assert_eq!(repo.check_publication(&review)?, 0);
    let msg = "修正说明\n\n# Keep this line";
    repo.amend(&review, msg, false)?;
    assert_eq!(
        value(git(root, &["log", "-1", "--format=%B"])?)?.trim_end(),
        msg
    );
    assert_eq!(git(root, &["show", "HEAD:tracked.txt"])?, b"original\n");
    assert_eq!(git(root, &["show", ":tracked.txt"])?, b"staged\n");
    assert!(value(git(root, &["diff", "--", "tracked.txt"])?)?.contains("+unstaged"));
    assert_eq!(value(git(root, &["rev-list", "--count", "HEAD"])?)?, "1");
    Ok(())
}

#[test]
fn amend_rechecks_index_and_intervening_operation() -> Result<()> {
    let tmp = project();
    let root = tmp.path();
    let file = root.join("tracked.txt");
    let stage = |s: &str| -> Result<()> {
        fs::write(&file, s)?;
        git(root, &["add", "tracked.txt"])?;
        Ok(())
    };
    stage("original\n")?;
    open(root).commit("Initial")?;
    stage("first\n")?;
    let repo = open(root);
    let old = repo.review_amend()?;
    stage("second\n")?;
    assert!(repo.amend(&old, &old.message, true).is_err());
    let fresh = repo.review_amend()?;
    git(root, &["update-ref", "CHERRY_PICK_HEAD", &fresh.head])?;
    assert!(repo.amend(&fresh, &fresh.message, true).is_err());
    assert_eq!(value(git(root, &["rev-parse", "HEAD"])?)?, old.head);
    git(root, &["update-ref", "-d", "CHERRY_PICK_HEAD"])?;
    fs::write(&file, "working copy\n")?;
    repo.amend(&fresh, &fresh.message, true)?;
    assert_eq!(git(root, &["show", "HEAD:tracked.txt"])?, b"second\n");
    assert!(value(git(root, &["diff", "--", "tracked.txt"])?)?.contains("+working copy"));
    Ok(())
}

#[test]
fn amend_refuses_unknown_annotated_tag_at_separate_push_destination() -> Result<()> {
    let tmp = project();
    let root = tmp.path();
    git(root, &["commit", "--allow-empty", "-qm", "Initial"])?;
    let fetch = tempfile::tempdir()?;
    let push = tempfile::tempdir()?;
    for bare in [&fetch, &push] {
        git(bare.path(), &["init", "--bare", "-b", "main"])?;
    }
    git(
        root,
        &["remote", "add", "origin", fetch.path().to_str().unwrap()],
    )?;
    git(
        root,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            push.path().to_str().unwrap(),
        ],
    )?;
    let repo = open(root);
    let review = repo.review_amend()?;
    assert_eq!(repo.check_publication(&review)?, 2);
    let peer = tempfile::tempdir()?;
    let dir = peer.path();
    git(
        dir,
        &["clone", "--no-hardlinks", root.to_str().unwrap(), "."],
    )?;
    git(dir, &["commit", "--allow-empty", "-m", "Descendant"])?;
    git(dir, &["tag", "-a", "published", "-m", "Release"])?;
    let published = value(git(dir, &["rev-parse", "refs/tags/published"])?)?;
    git(
        dir,
        &[
            "push",
            "--",
            push.path().to_str().unwrap(),
            "refs/tags/published",
        ],
    )?;
    assert!(git(root, &["cat-file", "-e", &published]).is_err());
    let error = repo.amend(&review, "refuse", false).unwrap_err();
    assert!(
        error.to_string() == "此提交已发布。请另建一个提交来修正。",
        "{error}"
    );
    git(root, &["cat-file", "-e", &published])?;
    assert!(git(root, &["for-each-ref", "refs/remotes", "refs/tags"])?.is_empty());
    assert!(!root.join(".git/FETCH_HEAD").exists());
    assert_eq!(value(git(root, &["rev-parse", "HEAD"])?)?, review.head);
    Ok(())
}
mod conflict_cases;
mod submodule;

#[test]
fn stash_after_draft_accepts_only_the_reviewed_file_and_index() {
    use crate::files::Document;
    let temp = project();
    let dir = temp.path().canonicalize().unwrap();
    let a = Path::new("草稿.md");
    fs::write(dir.join(a), "base").unwrap();
    fs::write(dir.join("b"), "base").unwrap();
    git(&dir, &["add", "."]).unwrap();
    git(&dir, &["commit", "-m", "base"]).unwrap();
    let original = open(&dir);
    let saved = Document::read(&dir, a)
        .unwrap()
        .save(&dir, "已保存😀")
        .unwrap();
    let fresh = original.after_editor_save(&dir, &saved).unwrap();
    fs::write(dir.join("b"), "foreign").unwrap();
    assert!(original.after_editor_save(&dir, &saved).is_err());
    fs::write(dir.join("b"), "base").unwrap();
    fs::write(dir.join(a), "external").unwrap();
    assert!(original.after_editor_save(&dir, &saved).is_err());
    assert!(original.stashes().unwrap().entries.is_empty());
    assert_eq!(fs::read_to_string(dir.join(a)).unwrap(), "external");
    let saved = Document::read(&dir, a)
        .unwrap()
        .save(&dir, "再次保存")
        .unwrap();
    git(&dir, &["add", "--", "草稿.md"]).unwrap();
    assert!(original.after_editor_save(&dir, &saved).is_err());
    assert!(fresh.save_stash("stale", false).is_err());
    assert!(original.stashes().unwrap().entries.is_empty());
    let current = open(&dir);
    let saved = Document::read(&dir, a)
        .unwrap()
        .save(&dir, "new draft")
        .unwrap();
    current
        .after_editor_save(&dir, &saved)
        .unwrap()
        .save_stash("reviewed", false)
        .unwrap();
    assert_eq!(current.stashes().unwrap().entries.len(), 1);
    assert_eq!(fs::read_to_string(dir.join(a)).unwrap(), "base");
    assert_eq!(
        value(git(&dir, &["show", "stash@{0}:草稿.md"]).unwrap()).unwrap(),
        "new draft"
    );
}

#[test]
fn selected_diff_is_literal_and_truncation_never_becomes_context() {
    let temp = project();
    let root = temp.path();
    git(root, &["commit", "--allow-empty", "-m", "基线"]).unwrap();
    git(root, &["switch", "-c", "changes"]).unwrap();
    let literal = "中文 文件[0].txt";
    fs::write(root.join(literal), "单文件内容\n").unwrap();
    fs::write(root.join("中文 文件0.txt"), "另一个文件\n").unwrap();
    fs::write(root.join("large"), "😀界".repeat(PREVIEW / 5)).unwrap();
    git(root, &["add", "-A"]).unwrap();
    git(root, &["commit", "-m", "路径检查"]).unwrap();
    git(root, &["switch", "main"]).unwrap();
    let repo = open(root);
    let entry = &repo.history("路径检查", 100).unwrap().entries[0];
    let branch = repo
        .branches()
        .unwrap()
        .into_iter()
        .find(|b| b.name == "changes")
        .unwrap();
    let (paths, branch_diff) = repo.compare_branch(&branch, Some(literal)).unwrap();
    assert_eq!(paths, repo.revision_paths(entry).unwrap());
    assert_eq!(paths.len(), 3);
    for data in [
        branch_diff,
        repo.revision_preview(entry, Some(literal)).unwrap(),
    ] {
        assert!(!data.truncated);
        assert!(data.text.contains("+单文件内容"));
        assert!(!data.text.contains("另一个文件"));
    }
    for data in [
        repo.compare_branch(&branch, Some("large")).unwrap().1,
        repo.revision_preview(entry, Some("large")).unwrap(),
    ] {
        assert!(data.truncated && data.text.len() <= PREVIEW);
        assert!(!data.text.contains("差异预览已截断") && !data.text.contains('�'));
    }
}

#[test]
fn returning_stash_separates_truncated_output_from_both_previews() {
    let temp = project();
    let root = temp.path();
    fs::write(root.join("work"), "base\n").unwrap();
    git(root, &["add", "work"]).unwrap();
    open(root).commit("base").unwrap();
    fs::write(root.join("work"), "stage\n".repeat(PREVIEW / 4)).unwrap();
    git(root, &["add", "work"]).unwrap();
    fs::write(root.join("work"), "work\n".repeat(PREVIEW / 4)).unwrap();
    open(root)
        .save_stash("Ghostty branch switch to other", true)
        .unwrap();
    let repo = open(root);
    let entry = &repo.returning(&[]).unwrap()[0];
    for (staged, expected) in [(true, "+stage"), (false, "+work")] {
        let preview = repo.stash_preview(entry, staged).unwrap();
        assert!(preview.truncated && preview.text.len() <= PREVIEW);
        assert!(preview.text.contains(expected) && !preview.text.contains("预览已截断"));
    }
}

#[test]
fn remote_includes_multiple_urls_and_stale_reviews_never_rewrite_config() -> Result<()> {
    use remotes::Edit::*;
    let project = project();
    let dir = project.path();
    let repo = open(dir);
    let config = dir.join(".git/config");
    let shared = dir.join(".git/shared-config");
    fs::write(
        &shared,
        b"[remote \"origin\"]\n    url = ./first\n    pushurl = ./only\n",
    )?;
    git(dir, &["config", "--local", "include.path", "shared-config"])?;
    let read = || repo.configured_remotes().map(|mut r| r.remove(0));
    let before = read()?;
    assert_eq!(before.fetch, ["./first"]);
    assert_eq!(before.push, ["./only"]);
    let check = |edit, old: &remotes::Remote, expected: &str| -> Result<()> {
        let initial = [fs::read(&config)?, fs::read(&shared)?];
        assert_eq!(
            repo.edit_remote(edit, Some(old), "", "./new")
                .unwrap_err()
                .to_string(),
            expected
        );
        assert_eq!(initial, [fs::read(&config)?, fs::read(&shared)?]);
        Ok(())
    };
    for op in [Fetch, Push] {
        check(
            op,
            &before,
            "此地址来自继承配置或出现多次，请直接编辑 Git 配置。",
        )?;
    }
    check(
        Reset,
        &before,
        "推送地址来自继承配置或有多个值，请直接编辑 Git 配置。",
    )?;
    git(
        dir,
        &[
            "config",
            "--local",
            "--add",
            "remote.origin.pushurl",
            "./extra",
        ],
    )?;
    check(Remove, &before, "远程仓库配置已更改。请刷新后重试。")?;
    check(
        Reset,
        &read()?,
        "推送地址来自继承配置或有多个值，请直接编辑 Git 配置。",
    )?;
    assert_eq!(read()?.push, ["./only", "./extra"]);
    fs::write(&shared, b"[remote \"origin\"]\n    url = ./bad-\xff\n")?;
    assert!(matches!(
        Issue::from_error(&read().err().unwrap()),
        Some(Issue::RemoteEncoding)
    ));
    Ok(())
}

#[test]
fn readonly_path_menus_hide_only_the_unrepresentable_item() -> Result<()> {
    let tmp = project();
    let dir = tmp.path();
    git(dir, &["commit", "--allow-empty", "-qm", "root"])?;
    let blob = value(run(
        dir,
        &["hash-object", "-w", "--stdin"],
        Some(b"opaque body\n"),
        &[0],
    )?)?;
    let mut tree = format!("100644 blob {blob}\topaque-").into_bytes();
    tree.extend_from_slice(b"\xff\0");
    tree.extend_from_slice(format!("100644 blob {blob}\t中文 空格.txt\0").as_bytes());
    let tree = value(run(dir, &["mktree", "-z"], Some(&tree), &[0])?)?;
    let commit = value(git(
        dir,
        &[
            "commit-tree",
            &tree,
            "-p",
            "HEAD",
            "-m",
            "bad path in history",
        ],
    )?)?;
    git(dir, &["branch", "side", &commit])?;
    let repo = open(dir);
    let revision = Revision {
        id: commit,
        ..Default::default()
    };
    let branch = repo
        .branches()?
        .into_iter()
        .find(|b| b.name == "side")
        .unwrap();
    let (paths, diff) = repo.compare_branch(&branch, None)?;
    assert_eq!(paths, ["中文 空格.txt"]);
    assert_eq!(paths, repo.revision_paths(&revision)?);
    for full in [diff, repo.revision_preview(&revision, None)?] {
        assert_eq!(full.text.matches("+opaque body").count(), 2);
    }
    for chosen in [
        repo.compare_branch(&branch, Some(&paths[0]))?.1,
        repo.revision_preview(&revision, Some(&paths[0]))?,
    ] {
        assert_eq!(chosen.text.matches("+opaque body").count(), 1);
        assert!(!chosen.text.contains("opaque-"));
    }
    Ok(())
}

#[test]
fn amend_preview_above_command_limit_preserves_reviewed_tree_and_draft() -> Result<()> {
    let tmp = project();
    let root = tmp.path();
    git(root, &["commit", "--allow-empty", "-qm", "initial"])?;
    git(root, &["config", "--local", "diff.noprefix", "true"])?;
    let file = root.join("long.txt");
    // The raw diff exceeds the general Git command cap. Only the preview
    // prefix should be retained, without splitting a UTF-8 code point.
    let content = "已有改动😀\n".repeat(LIMIT / "已有改动😀\n".len() + 1);
    fs::write(&file, &content)?;
    git(root, &["add", "--", "long.txt"])?;
    let staged = value(git(root, &["write-tree"])?)?;
    fs::write(&file, "unstaged\n")?;
    let repo = open(root);
    let review = repo.review_amend()?;
    assert!(review.staged && review.truncated);
    assert!(
        review
            .diff
            .starts_with("diff --git a/long.txt b/long.txt\n")
    );
    assert!(review.diff.len() <= PREVIEW);
    assert!(matches!(
        Issue::from_error(&repo.amend(&review, "\u{200b}　", true).unwrap_err()),
        Some(Issue::AmendUnchanged)
    ));
    repo.amend(&review, "大文件修订", true)?;
    assert_eq!(value(git(root, &["rev-parse", "HEAD^{tree}"])?)?, staged);
    assert_eq!(value(git(root, &["write-tree"])?)?, staged);
    assert_eq!(fs::read_to_string(file)?, "unstaged\n");
    Ok(())
}

#[test]
fn amend_requires_a_checked_out_branch_and_full_history_with_remotes() -> Result<()> {
    let tmp = project();
    let root = tmp.path();
    assert!(matches!(
        Issue::from_error(&open(root).review_amend().unwrap_err()),
        Some(Issue::AmendNoCommit)
    ));
    git(root, &["commit", "--allow-empty", "-qm", "first"])?;
    git(root, &["commit", "--allow-empty", "-qm", "second"])?;
    git(root, &["switch", "--detach", "-q"])?;
    assert!(matches!(
        Issue::from_error(&open(root).review_amend().unwrap_err()),
        Some(Issue::AmendNoCommit)
    ));
    git(root, &["switch", "-q", "main"])?;
    let shallow = tempfile::tempdir()?;
    git(
        shallow.path(),
        &[
            "clone",
            "--quiet",
            "--depth=1",
            "--no-local",
            root.to_str().unwrap(),
            ".",
        ],
    )?;
    git(
        shallow.path(),
        &["commit", "--allow-empty", "-qm", "unpublished"],
    )?;
    let repo = open(shallow.path());
    let review = repo.review_amend()?;
    let err = repo.check_publication(&review).unwrap_err();
    assert!(
        matches!(Issue::from_error(&err), Some(Issue::AmendShallow)),
        "{err}"
    );
    assert!(repo.amend(&review, "blocked", false).is_err());
    assert_eq!(
        open(shallow.path()).status.oid.as_deref(),
        Some(review.head.as_str())
    );
    Ok(())
}
