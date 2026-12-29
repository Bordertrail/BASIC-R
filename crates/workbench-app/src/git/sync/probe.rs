use super::*;

impl Workbench {
    // The peer is created by this fixture under the temporary .git folder.
    // Advance that branch by one commit with an unchanged tree so the later
    // file history checks can run against the same filenames and contents.
    fn advance_peer(&self) -> bool {
        let peer = self.session.root.join(".git/测试远端");
        let command = |args: &[&str]| {
            let output = std::process::Command::new("/usr/bin/git")
                .current_dir(&peer)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
            String::from_utf8(output.stdout).unwrap().trim().to_string()
        };
        let old = command(&["rev-parse", "HEAD"]);
        if self.git.repo.as_ref().and_then(|r| r.status.oid.as_ref()) != Some(&old) {
            return false;
        }
        let next = command(&[
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            &old,
            "-m",
            "同步 · 快进",
        ]);
        command(&["update-ref", "refs/heads/main", &next, &old]);
        true
    }
    pub(crate) fn check_sync_controls(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let peer = self.session.root.join(".git/测试远端");
        let click = |id, w: &mut Window, cx: &mut Context<Self>| {
            crate::fixture::control(id, w, cx);
            true
        };
        match step {
            370 | 395 => self.modal.is_none() && click("manage-remotes", w, cx),
            371 => self.modal == Some(Modal::Remotes),
            375 => {
                let ok = self.sync.remotes.len() == 1
                    && self.sync.remotes[0].name == "origin"
                    && self.sync.remotes[0].fetch == [peer.to_str().unwrap()];
                self.act(Op::Escape, w, cx);
                ok
            }
            376 => click("git-reload", w, cx),
            378 | 381 => self.modal.is_none() && click("push-review", w, cx),
            379 => self.modal == Some(Modal::Sync) && self.sync.probe_key("down", 1, cx),
            380 => {
                if self.sync.index != 1 {
                    return false;
                }
                eprintln!("Git review_keys=true");
                self.act(Op::Escape, w, cx);
                !peer.join("refs/heads/main").exists() && self.modal.is_none()
            }
            384 => {
                self.sync
                    .push
                    .as_ref()
                    .is_some_and(|p| p.can_push() && p.previous.is_none() && p.commits.total > 1)
                    && self.sync.review_click("review-push", cx)
            }
            388 => {
                self.sync
                    .upstream
                    .as_ref()
                    .is_some_and(|u| u.remote == "origin")
                    && peer.join("refs/heads/main").is_file()
                    && self.advance_peer()
                    && click("sync-fetch", w, cx)
            }
            389 => {
                self.git.board.last_fetch.contains_key("origin")
                    && self
                        .git
                        .repo
                        .as_ref()
                        .is_some_and(|r| r.status.ahead == 0 && r.status.behind == 1)
                    && click("sync-outgoing", w, cx)
            }
            390 | 392 => {
                let incoming = step == 392;
                let ok = self.modal == Some(Modal::Sync)
                    && self.sync.request
                        == if incoming {
                            Review::Incoming
                        } else {
                            Review::Outgoing
                        }
                    && self.sync.ranges.first().is_some_and(|r| {
                        if incoming {
                            r.total == 1 && r.entries[0].subject == "同步 · 快进"
                        } else {
                            r.total == 0
                        }
                    });
                self.act(Op::Escape, w, cx);
                ok && self.modal.is_none()
            }
            391 => click("sync-incoming", w, cx),
            393 => click("pull", w, cx),
            394 => {
                let head = std::fs::read_to_string(peer.join("refs/heads/main")).unwrap();
                let pulled = self.git.repo.as_ref().is_some_and(|r| {
                    r.status.behind == 0
                        && r.status.ahead == 0
                        && r.status.oid.as_deref() == Some(head.trim())
                });
                eprintln!("Sync controls fetched=true outgoing=0 incoming=1 matched={pulled}");
                pulled && self.git.error.is_none()
            }
            _ => true,
        }
    }
}
