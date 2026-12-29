use super::*;

impl Workbench {
    pub(crate) fn check_board_controls(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let board = &self.git.board;
        match step {
            232 => {
                if !self
                    .git
                    .repo
                    .as_ref()
                    .is_some_and(|r| r.status.changes.iter().all(|c| c.path != ".gitignore"))
                {
                    return false;
                }
                crate::fixture::control("git-board", w, cx);
            }
            233 => {
                if self.git.page != Page::Board || !board.branches.iter().any(|b| b.name == "main")
                {
                    return false;
                }
                crate::fixture::control("new-branch", w, cx);
            }
            234 | 241 => {
                if self.modal != Some(Modal::Branch(false)) {
                    return false;
                }
                self.fill_git_form("中文分支", None);
            }
            235 | 242 => self.form_click("branch-submit", cx),
            238 | 245 => {
                if self.modal != Some(Modal::Switch)
                    || !board
                        .pending
                        .as_ref()
                        .is_some_and(|p| !p.status.changes.is_empty())
                {
                    return false;
                }
                self.form_click(
                    if step == 238 {
                        "dismiss-branch"
                    } else {
                        "switch-stash"
                    },
                    cx,
                );
            }
            240 => {
                if self.modal.is_some()
                    || !self
                        .git
                        .repo
                        .as_ref()
                        .is_some_and(|r| r.status.branch.as_deref() == Some("main"))
                {
                    return false;
                }
                crate::fixture::control("new-here", w, cx);
            }
            249 => {
                if !self.git.repo.as_ref().is_some_and(|r| {
                    r.status.branch.as_deref() == Some("中文分支") && r.status.changes.is_empty()
                }) {
                    return false;
                }
                board
                    .filter
                    .set_query(tr("筛选本地与远程分支"), Some("mai"));
            }
            251 => {
                if self.git.notice.as_deref() != Some(tr("完成"))
                    || board.filter.query().is_none_or(|(q, _)| q != "mai")
                {
                    return false;
                }
                crate::fixture::control("board-reload", w, cx);
            }
            253 => {
                if self.git.notice.as_deref() != Some(tr("完成"))
                    || board.filter.query().is_none_or(|(q, _)| q != "mai")
                    || !board
                        .selected
                        .and_then(|i| board.branches.get(i))
                        .is_some_and(|b| b.name == "main")
                {
                    return false;
                }
                eprintln!("Board refresh notice=true filter=true selection=true");
                crate::fixture::control("switch", w, cx);
            }
            257 => {
                return self
                    .git
                    .repo
                    .as_ref()
                    .is_some_and(|r| r.status.branch.as_deref() == Some("main"))
                    && self.modal == Some(Modal::Returning)
                    && self
                        .git
                        .returning
                        .diff
                        .as_deref()
                        .is_some_and(|d| d.contains("Stash 测试"));
            }
            258 => self.review_click("return-staged", cx),
            260 => {
                if !self.git.returning.staged || self.git.returning.diff.as_deref() != Some("") {
                    return false;
                }
                self.review_click("return-all", cx);
            }
            263 => {
                if self.git.returning.staged
                    || !self
                        .git
                        .returning
                        .diff
                        .as_deref()
                        .is_some_and(|s| s.contains("Stash 测试"))
                {
                    return false;
                }
                self.review_click("return-apply", cx);
            }
            _ => {}
        }
        true
    }
}
