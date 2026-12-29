use super::*;
use std::{fs, path::Path};

// Only reached from --gitlists in its private --edit-check worktree.
const FILE: &str = "轮次审查.txt";
const UPDATED: &str = "初稿😀\n甲\n乙\n丙\n新内容\n";

impl Round {
    fn copied_failure(&self, index: usize) -> bool {
        let msg = if index == 0 {
            &self.error
        } else {
            &self.detail_error
        };
        self.host
            .as_ref()
            .zip(msg.as_deref())
            .is_some_and(|(h, msg)| !msg.is_empty() && h.errors[index].copied(msg))
    }
}
impl Workbench {
    pub(in crate::git) fn round_failures(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use RoundOp::*;
        const FOLDER: &str = "轮次临时仓库";
        let repo = self.session.root.join(FOLDER);
        let moved = self.session.root.join("暂时移走的轮次仓库");
        match n {
            225 => {
                assert!(!repo.exists());
                self.act(Op::Round(Show), w, cx);
                self.modal == Some(Modal::Round) && self.round.baseline.is_none()
            }
            227 => {
                self.round.folder = PathBuf::from(FOLDER);
                self.act(Op::Round(Start), w, cx);
                self.round.loading
            }
            229 => {
                self.capture_round(c"round-start-error", cx);
                self.round.baseline.is_none() && self.round.copied_failure(0)
            }
            230 => {
                fs::create_dir(&repo).unwrap();
                assert!(
                    std::process::Command::new("/usr/bin/git")
                        .current_dir(&repo)
                        .args(["init", "-q", "-b", "main"])
                        .status()
                        .unwrap()
                        .success()
                );
                fs::write(repo.join(FILE), "原始内容\n").unwrap();
                self.act(Op::Round(Start), w, cx);
                self.round.error.is_none()
            }
            232 => {
                fs::write(repo.join(FILE), UPDATED).unwrap();
                self.act(Op::Round(Compare), w, cx);
                self.round.baseline.is_some()
            }
            234 => {
                assert_eq!(self.round.entries.len(), 1);
                assert_eq!(self.round.entries[0].path, FILE);
                fs::rename(&repo, &moved).unwrap();
                self.act(Op::Round(Select(0)), w, cx);
                self.round.loading
            }
            236 => {
                self.capture_round(c"round-detail-error", cx);
                self.round.detail.is_none() && self.round.copied_failure(1)
            }
            237 => {
                fs::rename(&moved, &repo).unwrap();
                self.act(Op::Round(Compare), w, cx);
                self.round.detail_error.is_none()
            }
            239 => {
                self.act(Op::Round(Select(0)), w, cx);
                self.round.loading
            }
            241 => {
                let ok = self
                    .round
                    .detail
                    .as_ref()
                    .is_some_and(|d| !d.truncated && d.diff.contains("+新内容"))
                    && self.round.probe_attachment(w, cx);
                self.act(Op::Escape, w, cx);
                ok && self.modal.is_none()
                    && fs::read_to_string(repo.join(FILE)).unwrap() == UPDATED
            }
            243 => {
                // Changing the Git workbench's current folder must not replace
                // the previous baseline when the round is reopened.
                fs::write(self.session.root.join("outer-round.txt"), "outer only\n").unwrap();
                fs::write(repo.join("file-10.txt"), [0, 255]).unwrap();
                fs::write(repo.join("file-2.txt"), "中文😀\n".repeat(23000)).unwrap();
                self.act(Op::Round(Show), w, cx);
                self.modal == Some(Modal::Round)
            }
            245 => {
                let r = &self.round;
                let names = r
                    .entries
                    .iter()
                    .map(|e| e.path.as_str())
                    .collect::<Vec<_>>();
                eprintln!(
                    "Round nested rows={names:?} error={:?} target={}",
                    r.error,
                    r.baseline.as_ref().is_some_and(|b| b.root == repo)
                );
                let mut expected = ["file-2.txt", "file-10.txt", FILE];
                expected.sort_by_cached_key(|n| workbench_services::collation::Name::new(n));
                let row = |name| names.iter().position(|n| *n == name);
                let pinned = r.baseline.as_ref().is_some_and(|b| b.root == repo)
                    && names == expected
                    && row("file-2.txt") < row("file-10.txt");
                if pinned {
                    self.act(Op::Round(Select(row("file-2.txt").unwrap())), w, cx);
                }
                pinned && self.round.loading
            }
            247 => {
                self.capture_round(c"round-truncated", cx);
                self.round.detail.as_ref().is_some_and(|d| {
                    d.truncated && d.diff.len() <= 180000 && d.diff.contains("+中文😀")
                }) && self.round.probe_attachment(w, cx)
            }
            248 => {
                let index = self
                    .round
                    .entries
                    .iter()
                    .position(|e| e.path == "file-10.txt")
                    .unwrap();
                self.act(Op::Round(Select(index)), w, cx);
                self.round.loading
            }
            250 => {
                self.capture_round(c"round-binary", cx);
                let before = self.basket.items.len();
                self.act(Op::Round(Collect), w, cx);
                before == self.basket.items.len()
                    && self.round.detail.as_ref().is_some_and(|d| {
                        d.diff.is_empty()
                            && d.summary == Some(workbench_services::git::round::Summary::Binary)
                    })
            }
            251 => {
                let index = self
                    .round
                    .entries
                    .iter()
                    .position(|e| e.path == FILE)
                    .unwrap();
                self.act(Op::Round(Select(index)), w, cx);
                let reading = self.round.reading.clone().unwrap();
                self.act(Op::Round(Compare), w, cx);
                let compare = self.round.reading.clone().unwrap();
                self.act(Op::Escape, w, cx);
                reading.cancelled()
                    && compare.cancelled()
                    && self.round.reading.is_none()
                    && self.modal.is_none()
                    && self.round.baseline.is_some()
            }
            253 => {
                self.act(Op::Round(Show), w, cx);
                self.modal == Some(Modal::Round)
            }
            255 => {
                let r = &self.round;
                if r.entries.len() != 3 || r.selected.is_some() || r.detail.is_some() {
                    return false;
                }
                fs::rename(&repo, &moved).unwrap();
                super::super::list_probe::git_text(
                    &self.session.root,
                    &["init", "-qb", "main", FOLDER],
                );
                fs::write(repo.join(FILE), "外部仓库\n").unwrap();
                self.act(Op::Round(Compare), w, cx);
                self.round.loading
            }
            257 => {
                self.capture_round(c"round-replaced", cx);
                let r = &self.round;
                r.entries.len() == 3
                    && r.detail.is_none()
                    && r.selected.is_none()
                    && r.error.as_deref() == Some("Git 仓库位置已变更。请重新打开工作台。")
                    && r.copied_failure(0)
            }
            258 => {
                fs::rename(&repo, self.session.root.join("另一仓库")).unwrap();
                fs::rename(&moved, &repo).unwrap();
                fs::write(repo.join(FILE), "原始内容\n").unwrap();
                for name in ["file-2.txt", "file-10.txt"] {
                    fs::remove_file(repo.join(name)).unwrap();
                }
                self.act(Op::Round(Compare), w, cx);
                self.round.loading
            }
            260 => {
                self.capture_round(c"round-empty", cx);
                self.round.error.is_none() && self.round.compared && self.round.entries.is_empty()
            }
            261 => {
                self.act(Op::Round(End), w, cx);
                self.round.confirming
            }
            263 => self.round.answer_prompt(true, cx),
            265 => {
                let released = self.round.baseline.is_none() && self.round.ready(cx);
                self.act(Op::Escape, w, cx);
                let safe = released
                    && self.modal.is_none()
                    && fs::read_to_string(repo.join(FILE)).unwrap() == "原始内容\n"
                    && fs::read_to_string(self.session.root.join("另一仓库").join(FILE)).unwrap()
                        == "外部仓库\n";
                if safe {
                    eprintln!(
                        "Round nested=true numeric=true truncated=true binary=true detail_cancel=true compare_cancel=true replaced=true recovered=true empty=true"
                    );
                }
                safe
            }
            _ => true,
        }
    }
    pub(in crate::git) fn round_probe(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use RoundOp::*;
        let file = self.session.root.join(FILE);
        let other = self.session.root.join("round-other.txt");
        let ok =
            match step {
                1 => {
                    fs::write(&file, "初稿😀\n甲\n乙\n丙\n旧内容\n").unwrap();
                    fs::write(&other, "first").unwrap();
                    self.act(Op::Round(Show), w, cx);
                    self.modal == Some(Modal::Round)
                }
                3 => {
                    let ready = self.round.ready(cx) && self.round.baseline.is_none();
                    self.act(Op::Round(Start), w, cx);
                    ready && self.round.loading
                }
                5 => {
                    let outside = ghostty_host::titles::fixture_outside(w);
                    self.poll_round(w, cx);
                    fs::write(&file, UPDATED).unwrap();
                    fs::write(&other, "second").unwrap();
                    outside && self.modal.is_none() && self.round.baseline.is_some()
                }
                7 => {
                    self.act(Op::Round(Show), w, cx);
                    self.modal == Some(Modal::Round)
                }
                9 => {
                    let row = |name| {
                        self.round
                            .entries
                            .iter()
                            .position(|e| e.path == name && e.kind == 'M')
                    };
                    if let (Some(first), Some(last)) = (row("round-other.txt"), row(FILE)) {
                        self.act(Op::Round(Select(first)), w, cx);
                        let first_request = self.round.reading.clone().unwrap();
                        self.act(Op::Round(Select(last)), w, cx);
                        first_request.cancelled()
                            && self.round.reading.as_ref().is_some_and(|r| !r.cancelled())
                            && self.round.selected == Some(last)
                    } else {
                        false
                    }
                }
                12 => {
                    self.round.probe_attachment(w, cx)
                        && self.round.links == [2]
                        && self.round.detail.as_ref().is_some_and(|d| {
                            d.diff.contains("-旧内容") && d.diff.contains("+新内容")
                        })
                }
                13 => {
                    let before = self.basket.items.len();
                    self.act(Op::Round(Collect), w, cx);
                    self.basket.items.len() == before + 1
                }
                14 => {
                    let clicked = self.round.click_header();
                    self.poll_round(w, cx);
                    clicked && self.modal.is_none()
                }
                17 => {
                    let opened = self.source.caret() == [2, 1]
                        && self
                            .browser
                            .document
                            .as_ref()
                            .is_some_and(|d| d.path == Path::new(FILE));
                    self.act(Op::Round(Show), w, cx);
                    opened && self.modal == Some(Modal::Round)
                }
                19 | 24 => {
                    let ready = self.round.baseline.is_some() && !self.round.confirming;
                    self.act(Op::Round(End), w, cx);
                    ready && self.round.confirming
                }
                21 => {
                    self.capture_round(c"round-end", cx);
                    self.round.confirming
                }
                22 => self.round.answer_prompt(false, cx),
                27 => self.round.answer_prompt(true, cx),
                30 => {
                    let empty = self.round.baseline.is_none()
                        && self.round.entries.is_empty()
                        && !self.round.confirming
                        && self.round.ready(cx);
                    self.act(Op::Escape, w, cx);
                    empty
                        && self.modal.is_none()
                        && fs::read_to_string(file).unwrap() == UPDATED
                        && fs::read_to_string(other).unwrap() == "second"
                }
                _ => true,
            };
        if !ok {
            eprintln!(
                "Round probe step={step} rows={} error={:?} diff={:?} confirming={}",
                self.round.entries.len(),
                self.round.error,
                self.round.detail_error,
                self.round.confirming
            );
        }
        ok
    }
}
