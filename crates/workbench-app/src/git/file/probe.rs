use super::*;
use ghostty_host::titles::{self, SheetAction};

impl FileTools {
    pub(in crate::git) fn fixture_waiting(&self, compact: Option<bool>, cx: &mut App) -> bool {
        let Some(h) = &self.host else {
            return true;
        };
        let detail = compact != Some(false);
        let list = compact != Some(true);
        if !self.loading
            && !self.diff_loading
            && h.view.fixture_attached() == detail
            && h.input.fixture_attached() == list
            && (compact.is_some() || h.metadata.visible())
        {
            return false;
        }
        let _ = h
            .handle
            .update(cx, |_, w, cx| crate::request_fixture_frame(w, cx));
        true
    }
    pub(in crate::git) fn probe_attachment(&self, parent: &Window, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle.update(cx, |h, w, _| {
                let size = w.viewport_size();
                let attached = titles::config_sheet(w, h.parent, SheetAction::Attached)
                    && titles::parent(parent) == Some(h.parent)
                    && titles::parent(w).is_some_and(|id| id != h.parent);
                let focus = self.list_focused(w);
                let diff = f.view.fixture_attached();
                let input = f.input.fixture_attached();
                let copied = self.entries.get(self.selected).is_some_and(|entry| {
                    let r = &entry.commit;
                    f.metadata.copied(&format!("{}  {}  {:.10}", &r.id[..12], r.author, r.date))
                });
                eprintln!("File history metadata_copy={copied}");
                eprintln!("File history sheet size={size:?} attached={attached} focus={focus} diff={diff} input={input}");
                attached && focus && diff && input && copied && size.width >= px(530.) && size.height >= px(325.)
            }).unwrap_or(false)
        })
    }
    fn probe_compact(&self, detail: bool, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |_, w, _| {
                    let width = w.viewport_size().width;
                    let diff = f.view.fixture_attached();
                    let input = f.input.fixture_attached();
                    eprintln!(
                        "History compact width={width:?} detail={} diff={diff} input={input}",
                        self.detail
                    );
                    width < px(640.) && self.detail == detail && diff == detail && input != detail
                })
                .unwrap_or(false)
        })
    }
}
impl Workbench {
    // Reuse the disposable pages.txt repository from the paging probe.
    pub(in crate::git) fn file_history_probe(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let f = &self.file_git;
        let ok = match step {
            1 => {
                self.file_git.file = File::resolve(&self.session.root.join("pages.txt")).unwrap();
                self.act(Op::FileHistory(false), w, cx);
                self.act(Op::Escape, w, cx);
                self.act(Op::FileHistory(false), w, cx);
                self.modal == Some(Modal::FileHistory)
            }
            3 => f.probe_attachment(w, cx) && f.probe_key("down", 3, cx),
            5 => {
                let newest = f.selected == 3
                    && !f.truncated
                    && f.probe_text().is_some_and(|v| v.contains("+第 142 行"));
                f.probe_query("跨页记录 03");
                self.poll_file_git(w, cx);
                newest && self.file_git.pending.is_some()
            }
            7 => {
                let matched = f.entries.len() == 10
                    && f.selected == 0
                    && f.probe_text().is_some_and(|t| t.contains("+第 039 行"));
                let focused = f.host.as_ref().is_some_and(|h| {
                    h.handle
                        .update(cx, |_, child, cx| {
                            let focus = h.input.view.focus_handle(cx);
                            focus.focus(child, cx);
                            child.defer(cx, |child, cx| {
                                child.dispatch_keystroke(Keystroke::parse("down").unwrap(), cx);
                            });
                            focus.is_focused(child)
                        })
                        .unwrap_or(false)
                });
                matched && focused
            }
            10 => {
                let unchanged = f.selected == 0 && !f.probe_key("down", 1, cx);
                f.probe_query("no-matching-revision");
                self.poll_file_git(w, cx);
                unchanged && self.file_git.pending.is_some()
            }
            12 => {
                let empty = f.error.is_none()
                    && f.entries.is_empty()
                    && f.probe_text().is_none_or(|t| t.is_empty());
                let outside = titles::fixture_outside(w);
                self.poll_file_git(w, cx);
                empty && outside && self.modal.is_none() && !self.file_git.ready(cx)
            }
            14 => {
                self.act(Op::FileHistory(false), w, cx);
                self.modal == Some(Modal::FileHistory)
            }
            16 => {
                f.query.is_empty()
                    && f.truncated
                    && f.entries.len() == PAGE
                    && f.host.as_ref().is_some_and(|h| {
                        h.handle
                            .update(cx, |_, child, _| {
                                child.resize(size(px(585.), px(445.)));
                            })
                            .is_ok()
                    })
            }
            20 => f.probe_compact(false, cx) && f.probe_key("enter", 1, cx),
            23 => {
                f.probe_compact(true, cx)
                    && f.host.as_ref().is_some_and(|h| {
                        h.handle
                            .update(cx, |_, child, cx| {
                                let focus = h.view.view.focus_handle(cx);
                                focus.focus(child, cx);
                                child.defer(cx, |child, cx| {
                                    child.dispatch_action(Box::new(CloseWindow), cx)
                                });
                                focus.is_focused(child)
                            })
                            .unwrap_or(false)
                    })
            }
            25 => {
                let closed = self.modal.is_none() && !f.ready(cx);
                self.act(Op::FileHistory(false), w, cx);
                closed && self.modal == Some(Modal::FileHistory)
            }
            27 => {
                let current = f.probe_attachment(w, cx);
                self.file_diff(1, cx);
                let pending = self.file_git.diff_loading;
                self.act(Op::Escape, w, cx);
                self.act(Op::FileHistory(false), w, cx);
                current && pending && self.modal == Some(Modal::FileHistory)
            }
            30 => {
                let clean = f.probe_attachment(w, cx)
                    && f.selected == 0
                    && f.truncated
                    && f.probe_text().is_some_and(|t| t.contains("+首行😀"));
                self.act(Op::Escape, w, cx);
                clean && self.modal.is_none()
            }
            31 => {
                let path = self.session.root.join("pages.txt");
                let content = std::fs::read_to_string(&path).unwrap();
                let file = File::resolve(&path).unwrap().unwrap();
                let blame = file.blame(1, &content).unwrap();
                let oldest =
                    matches!(&blame, Attribution::Commit(r) if r.subject == "跨页记录 000");
                self.file_git.file = Some(file);
                self.file_git.blame = Some(blame);
                self.act(Op::FileHistory(true), w, cx);
                oldest && self.modal == Some(Modal::FileHistory)
            }
            33 => {
                let focused = f.detail
                    && f.selected == 0
                    && f.entries.len() == PAGE + 1
                    && f.entries[0].commit.subject == "跨页记录 000"
                    && f.probe_text().is_some_and(|v| v.contains("+第 000 行"));
                self.more_file_history(cx);
                focused
            }
            36 => {
                let preserved = f.entries.len() == 146
                    && f.selected == 145
                    && f.probe_text().is_some_and(|v| v.contains("+第 000 行"));
                self.act(Op::Escape, w, cx);
                preserved && self.modal.is_none()
            }
            _ => true,
        };
        if !ok {
            let f = &self.file_git;
            eprintln!(
                "History probe failed step={step} rows={} selection={} loading={} error={:?} diff={:?}",
                f.entries.len(),
                f.selected,
                f.loading,
                f.error,
                f.diff_error
            );
        }
        ok
    }
}
