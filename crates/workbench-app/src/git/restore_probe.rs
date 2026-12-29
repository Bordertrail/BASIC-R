use super::*;
use std::fs;

const TEXT: &str = "大文件-还原.txt";
const BINARY: &str = "图像.bin";

fn content(last: char) -> String {
    let mut out = String::from("待还原的工作区内容\n");
    for n in 1..=6300 {
        out.push_str(&format!("第 {n:04} 行   保留暂存区的版本，逐行核对。\n"));
    }
    out.push_str(&format!("末行 {last} 😀\n"));
    out
}

impl Workbench {
    pub(super) fn restore_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
        git: &impl Fn(&[&str]) -> String,
    ) -> bool {
        let root = self.session.root.clone();
        let text = root.join(TEXT);
        let binary = root.join(BINARY);
        let staged = "暂存区内容\n";
        let check = |s: &Self, marker: &str, cx: &mut App| {
            let Some(Modal::Restore(r)) = &s.modal else {
                return false;
            };
            s.review_ready(cx)
                && r.hunk().is_none()
                && r.text().contains(marker)
                && !r.text().contains("GIT binary patch")
                && !r.text().contains("差异预览已截断")
                && s.restore_contents(cx).as_deref() == Some(r.text())
        };
        let ok = match n {
            1 => {
                fs::write(&text, "原始提交\n").unwrap();
                fs::write(&binary, b"base\0data").unwrap();
                git(&["add", "--", TEXT, BINARY]);
                git(&["commit", "-qm", "还原审查数据", "--", TEXT, BINARY]);
                fs::write(&text, staged).unwrap();
                git(&["add", "--", TEXT]);
                fs::write(&text, content('A')).unwrap();
                fs::write(&binary, b"updated\0file").unwrap();
                self.refresh_git(cx);
                true
            }
            3 | 15 => {
                let path = if n == 3 { TEXT } else { BINARY };
                if let Some(i) = self.git.repo.as_ref().and_then(|repo| {
                    repo.status
                        .changes
                        .iter()
                        .position(|c| c.path == path && c.unstaged())
                }) {
                    self.select_git(i, false, cx);
                    true
                } else {
                    false
                }
            }
            4 | 10 | 16 => {
                let valid = self.git.preview.as_ref().is_some_and(|p| {
                    !p.staged
                        && if n == 16 {
                            p.change.path == BINARY
                        } else {
                            p.change.path == TEXT
                                && p.truncated
                                && p.hunks().is_empty()
                                && !p.text.contains("末行")
                        }
                });
                self.act(Op::GitAction(Action::Restore(false)), w, cx);
                valid && self.git.writing && self.modal.is_none()
            }
            5 | 11 | 17 => check(
                self,
                match n {
                    5 => "末行 A 😀",
                    11 => "末行 B 😀",
                    _ => "二进制内容存在差异",
                },
                cx,
            ),
            6 | 18 => {
                self.capture_review(
                    if n == 6 {
                        c"restore-large"
                    } else {
                        c"restore-binary"
                    },
                    cx,
                );
                true
            }
            7 | 12 | 19 => {
                if n == 7 {
                    self.act(Op::Confirm, w, cx);
                    if self.modal.is_none() {
                        return false;
                    }
                    fs::write(&text, content('B')).unwrap();
                }
                self.act(Op::RestoreApproved, w, cx);
                self.git.writing && self.modal.is_none()
            }
            9 => {
                self.git
                    .failure
                    .as_deref()
                    .is_some_and(|e| e.contains("差异已改变"))
                    && fs::read_to_string(&text).unwrap() == content('B')
                    && git(&["show", &format!(":{TEXT}")]) == staged
            }
            14 => {
                fs::read_to_string(&text).unwrap() == staged
                    && git(&["show", &format!(":{TEXT}")]) == staged
                    && git(&["show", &format!("HEAD:{TEXT}")]) == "原始提交\n"
            }
            21 => {
                let valid = fs::read(&binary).unwrap() == b"base\0data"
                    && self.git.error.is_none()
                    && self.git.failure.is_none();
                if valid {
                    git(&["commit", "-qm", "保留暂存区", "--", TEXT]);
                    eprintln!(
                        "Git restore full=true tail_checked=true stale_blocked=true index_preserved=true binary=true"
                    );
                }
                valid
            }
            _ => true,
        };
        if !ok {
            eprintln!(
                "Git restore failed n={n} loading={} writing={} error={:?} failure={:?} selected={:?} modal={} text={:?}",
                self.git.loading,
                self.git.writing,
                self.git.error,
                self.git.failure,
                self.git.selected,
                self.modal.is_some(),
                self.restore_contents(cx).map(|t| t.len())
            );
        }
        ok
    }
}
