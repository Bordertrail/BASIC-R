// Both callers operate in their own --edit-check temporary project.
use super::*;
use crate::git::list_probe::git_text;

const NAME: &str = "核对分支";
impl Quick {
    fn probe_filter(&self, text: &str) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.field.set_query(tr("筛选分支"), Some(text));
            f.field.fixture_attached()
        })
    }
    fn click(&self, id: &'static str, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |_, w, cx| {
                    crate::fixture::control(id, w, cx);
                })
                .is_ok()
        })
    }
    fn send(&self, key: &'static str, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |_, w, cx| {
                    if !f.focus.is_focused(w) {
                        return false;
                    }
                    w.defer(cx, move |w, cx| {
                        w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                    });
                    true
                })
                .unwrap_or(false)
        })
    }
    fn anchored(&self, parent: &Window, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f|f.handle.update(cx,|_,w,_|{
            let size=w.viewport_size();
            let anchor=self.anchor.get();
            let attached=popover::attached(parent,w);
            let input=f.field.fixture_attached();
            let focus=f.focus.is_focused(w);
            eprintln!("Quick popover attached={attached} input={input} focus={focus} size={size:?} anchor={anchor:?}");
            attached&&input&&focus&&size.width==px(385.)&&size.height>px(330.)&&
                anchor.size.width>=px(100.)&&anchor.size.width<=px(300.)&&anchor.size.height>=px(26.)
        }).unwrap_or(false))
    }
    fn kept(&self) -> bool {
        self.query == NAME
            && self.matches.len() == 1
            && self.selection() == Some(0)
            && self.branch(0).is_some_and(|b| !b.remote && b.name == NAME)
            && self
                .host
                .as_ref()
                .and_then(|f| f.field.query())
                .is_some_and(|(text, _)| text == NAME)
    }
}
impl Workbench {
    pub(crate) fn capture_quick(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(f) = &self.quick.host {
            let _ = f.handle.update(cx, |_, w, cx| {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            });
        }
    }
    pub(crate) fn quick_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let q = &self.quick;
        let root = self.session.root.join(&self.git.folder);
        let ok = match n {
            1 => {
                self.select_workspace_pane(false, w, cx);
                git_text(&root, &["branch", NAME]);
                git_text(&root, &["update-ref", "refs/remotes/对照/远程😀", "HEAD"]);
                self.quick.invalidate(false);
                self.act(Op::Quick, w, cx);
                self.modal == Some(Modal::Quick) && !self.git.visible
            }
            2 => {
                q.repo.as_ref().is_some_and(|r| r.root == root)
                    && q.anchored(w, cx)
                    && q.selection().is_none()
                    && q.section(0) == Some("本地分支")
                    && (0..q.matches.len()).any(|i| q.section(i) == Some("远程跟踪分支"))
                    && q.send("end", cx)
            }
            3 => q.selection() == q.matches.len().checked_sub(1) && q.send("shift-home", cx),
            4 => q.selection() == q.matches.len().checked_sub(1) && q.send("home", cx),
            5 => q.selection() == Some(0) && q.probe_filter("无匹配项😀"),
            6 => {
                q.query == "无匹配项😀"
                    && q.matches.is_empty()
                    && q.selection().is_none()
                    && q.probe_filter(NAME)
            }
            7 => q.query == NAME && q.matches.len() == 1 && q.send("down", cx),
            8 => {
                let valid = q.kept() && popover::fixture_outside(w);
                self.poll_quick(w, cx);
                valid && self.modal.is_none() && self.quick.host.is_none()
            }
            9 | 19 => {
                self.act(Op::Quick, w, cx);
                self.modal == Some(Modal::Quick)
            }
            10 => q.kept() && q.anchored(w, cx) && q.send("enter", cx),
            17 => {
                let review = self.modal == Some(Modal::Switch)
                    && self
                        .git
                        .board
                        .pending
                        .as_ref()
                        .is_some_and(|r| r.destination.name() == NAME);
                self.act(Op::Escape, w, cx);
                review
            }
            20 => {
                let valid = q.kept() && q.anchored(w, cx);
                valid && !q.loading && q.click("quick-refresh", cx)
            }
            22 => q.kept() && !q.loading && q.click("quick-open", cx),
            26 => {
                let valid = self.git.visible
                    && self.modal.is_none()
                    && q.host.is_none()
                    && self.git.repo.as_ref().is_some_and(|r| {
                        r.root == root && r.status.branch.as_deref() != Some(NAME)
                    });
                if valid {
                    eprintln!(
                        "Git quick_popover=true anchored=true groups=true keyboard=true modifiers=true empty=true persisted=true outside=true opened=true"
                    );
                }
                valid
            }
            27 => {
                self.select_workspace_pane(false, w, cx);
                self.act(Op::Quick, w, cx);
                self.modal == Some(Modal::Quick)
            }
            29 => {
                let valid = q.kept() && q.anchored(w, cx);
                // The new branch sorts before the selected one. FSEvents must
                // refresh the list without resetting its field or selection.
                git_text(&root, &["branch", "a-核对分支"]);
                valid
            }
            47 => {
                let refreshed = q.query == NAME
                    && q.matches.len() == 2
                    && q.selection() == Some(1)
                    && q.branch(0).is_some_and(|b| b.name == "a-核对分支")
                    && q.branch(1).is_some_and(|b| b.name == NAME)
                    && q.host
                        .as_ref()
                        .and_then(|f| f.field.query())
                        .is_some_and(|(text, _)| text == NAME);
                refreshed && q.send("escape", cx)
            }
            48 => {
                let closed = self.modal.is_none() && q.host.is_none();
                if closed {
                    eprintln!("Git quick_refresh=true input=true moved_selection=true escape=true");
                }
                closed
            }
            49 => {
                self.act(Op::Quick, w, cx);
                self.modal == Some(Modal::Quick)
            }
            51 => {
                let valid = q.anchored(w, cx)
                    && q.selection() == Some(1)
                    && q.host
                        .as_ref()
                        .is_some_and(|f| f.branch.fixture_label_copy("main"));
                // Move the selected target after rendering but before Return.
                // The old target must be rejected before a checkout can begin.
                git_text(&root, &["update-ref", "refs/heads/核对分支", "HEAD^"]);
                valid && q.send("enter", cx)
            }
            59 => {
                let blocked = self.modal == Some(Modal::Quick)
                    && q.anchored(w, cx)
                    && q.error().is_some_and(|message| {
                        message == if language::english_enabled() {
                            "The branch or local changes changed after review. Refresh Git and try again."
                        } else {
                            "审查后，分支或本地改动发生了变化。请刷新 Git 后重试。"
                        }
                            && q.host
                                .as_ref()
                                .is_some_and(|f| f.error.fixture_label_copy(message))
                    })
                    && q.selection() == Some(1)
                    && q.query == NAME
                    && git_text(&root, &["symbolic-ref", "--short", "HEAD"]).trim() == "main";
                blocked && !q.loading && q.click("quick-refresh", cx)
            }
            61 => {
                q.error().is_none()
                    && q.selection() == Some(1)
                    && q.query == NAME
                    && q.send("escape", cx)
            }
            62 => self.modal.is_none() && q.host.is_none(),
            _ => true,
        };
        if !ok {
            let q = &self.quick;
            eprintln!(
                "Quick popover failed n={n} quick={} switch={} host={} error={:?} matches={} selection={:?} query={:?} repo={:?} root={root:?}",
                self.modal == Some(Modal::Quick),
                self.modal == Some(Modal::Switch),
                q.host.is_some(),
                q.error(),
                q.matches.len(),
                q.selection(),
                q.query,
                q.repo.as_ref().map(|r| &r.root)
            );
        }
        ok
    }
}
