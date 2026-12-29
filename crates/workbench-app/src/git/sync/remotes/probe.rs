use super::*;

impl Sync {
    pub(in crate::git) fn probe_remote_visible(&self, index: usize, cx: &mut App) -> bool {
        let Some(remote) = self.remotes.get(index) else {
            return false;
        };
        let Some(row) = self.scroll.bounds_for_item(index) else {
            self.refresh_fixture(cx);
            return false;
        };
        let visible = self.scroll.bounds();
        let y = row.top() + self.scroll.offset().y;
        let selected = self.selected == Some(index)
            && y >= visible.top() - px(1.)
            && y + row.size.height <= visible.bottom() + px(1.)
            && self
                .remote_fields()
                .is_some_and(|f| f[0].query().is_some_and(|v| v.0 == remote.name));
        if !selected {
            self.refresh_fixture(cx);
        }
        eprintln!(
            "Remote scroll selected={:?} expected={index} top={y:?} height={:?} visible={:?}..{:?}",
            self.selected,
            row.size.height,
            visible.top(),
            visible.bottom()
        );
        selected
    }
    pub(crate) fn remote_rendered(&self, cx: &mut App) -> bool {
        let ready = self.loaded
            && self.remote_ready(cx)
            && self.host.as_ref().is_some_and(|h| {
                let labels = h.extra_urls.borrow();
                let expected = self.selected_remote().map_or(0, |r| {
                    r.fetch.len().saturating_sub(1) + r.push.len().saturating_sub(1)
                });
                labels.len() == expected && labels.iter().all(selectable::Label::visible)
            })
            && self.remote_fields().is_some_and(|fields| {
                fields.each_ref().map(Pane::fixture_attached)
                    == [true, true, self.selected.is_some()]
            });
        if !ready {
            self.refresh_fixture(cx);
        }
        ready
    }
    pub(in crate::git) fn probe_remote_attachment(&self, parent: &Window, cx: &mut App) -> bool {
        let Some(inputs) = self.remote_fields() else {
            return false;
        };
        self.host.as_ref().is_some_and(|h| h.handle.update(cx, |host, w, _| {
            let size = w.viewport_size();
            let attached = titles::config_sheet(w, host.parent, SheetAction::Attached)
                && titles::parent(parent) == Some(host.parent)
                && titles::parent(w).is_some_and(|id| id != host.parent);
            let list = self.list_focused(w);
            let fields = inputs.each_ref().map(Pane::fixture_attached);
            eprintln!("Remote sheet size={size:?} attached={attached} list={list} fields={fields:?}");
            attached && list && fields == [true,true,self.selected.is_some()]
                && (size.width - px(675.)).abs() <= px(1.)
                && (size.height - px(330.)).abs() <= px(1.)
        }).unwrap_or(false))
    }
    pub(in crate::git) fn probe_additional_url(&self, value: &str) -> bool {
        self.host.as_ref().is_some_and(|h| {
            let labels = h.extra_urls.borrow();
            let ok = labels.len() == 1 && labels[0].copied(value);
            eprintln!("Remote additional_copy={ok} labels={}", labels.len());
            ok
        })
    }
    pub(in crate::git) fn probe_remove_pending(&self) -> bool {
        self.pending_remove.is_some()
            && self
                .remote_fields()
                .is_some_and(|inputs| !inputs[0].fixture_query_return())
    }
    pub(in crate::git) fn answer_remove(&mut self, approve: bool, cx: &mut App) -> bool {
        if self.responding || self.pending_remove.is_none() {
            return false;
        }
        self.responding = self.host.as_ref().is_some_and(|h| {
            h.handle
                .update(cx, |_, w, _| {
                    titles::close_prompt(
                        w,
                        if approve {
                            ClosePrompt::TestClose
                        } else {
                            ClosePrompt::TestCancel
                        },
                    );
                })
                .is_ok()
        });
        self.responding
    }
    pub(in crate::git) fn probe_remote_close(&self, cx: &mut App) -> bool {
        let Some(fields) = self.remote_fields() else {
            return false;
        };
        self.host.as_ref().is_some_and(|h| {
            h.handle
                .update(cx, |_, w, cx| {
                    let focus = fields[1].view.focus_handle(cx);
                    focus.focus(w, cx);
                    w.defer(cx, |w, cx| {
                        // Dispatch through the active sheet's current focus tree.
                        w.refresh();
                        w.draw(cx).clear(cx);
                        w.dispatch_action(Box::new(CloseWindow), cx);
                    });
                    focus.is_focused(w)
                })
                .unwrap_or(false)
        })
    }
}
impl Workbench {
    pub(crate) fn check_remote_step(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal != Some(Modal::Remotes) || self.sync.remote_fields().is_none() {
            return false;
        }
        if matches!(step, 373 | 396) && !self.sync.probe_remote_attachment(w, cx) {
            return false;
        }
        match step {
            373 => {
                let ok = self.sync.remote_fields().unwrap()[0]
                    .query()
                    .is_some_and(|(n, _)| n == "origin")
                    && self.sync.remote_fields().unwrap()[0].fixture_query_return();
                self.poll_remotes(w, cx);
                let ok = ok && !self.git.loading;
                self.sync.remote_fields().unwrap()[1]
                    .set_query("地址", self.session.root.join(".git/测试远端").to_str());
                let entered = self.sync.remote_fields().unwrap()[1].fixture_query_return();
                self.poll_remotes(w, cx);
                ok && entered && self.git.writing
            }
            396 => {
                for (input, value) in self.sync.remote_fields().unwrap().iter().zip([
                    "mirror",
                    "../抓取目录",
                    "../推送目录",
                ]) {
                    input.set_query("", Some(value));
                }
                self.act(Op::Sync(SyncOp::Edit(Edit::Rename)), w, cx);
                self.git.writing
            }
            397..=400 => {
                let data = self
                    .sync
                    .remote_fields()
                    .unwrap()
                    .each_ref()
                    .map(|p| p.query().unwrap().0);
                let ok = data[0]
                    == if step == 397 {
                        "mirror"
                    } else {
                        "名称草稿"
                    }
                    && data[1]
                        == if step <= 398 {
                            "../抓取目录"
                        } else {
                            "抓取草稿"
                        }
                    && data[2] == if step == 400 { "" } else { "../推送目录" }
                    && self.sync.remotes.first().is_some_and(|r| {
                        r.name == "mirror"
                            && (step < 398 || r.fetch == ["../抓取目录"])
                            && if step == 399 {
                                r.push == ["../推送目录"]
                            } else {
                                r.push.is_empty()
                            }
                    });
                if step == 400 {
                    eprintln!("Remote drafts={ok} reset={ok}");
                    self.act(Op::Sync(SyncOp::Select(None)), w, cx);
                    ok && self.sync.selected.is_none() && self.sync.probe_key("down", 1, cx)
                } else {
                    let action = match step {
                        397 => {
                            self.sync.remote_fields().unwrap()[0].set_query("", Some("名称草稿"));
                            Edit::Fetch
                        }
                        398 => {
                            self.sync.remote_fields().unwrap()[1].set_query("", Some("抓取草稿"));
                            Edit::Push
                        }
                        _ => Edit::Reset,
                    };
                    self.act(Op::Sync(SyncOp::Edit(action)), w, cx);
                    ok && self.git.writing
                }
            }

            401 => {
                let selected = self.sync.selected == Some(0)
                    && self.sync.remote_fields().unwrap()[0]
                        .query()
                        .is_some_and(|(name, _)| name == "mirror");
                eprintln!("Remote keyboard={selected}");
                self.act(Op::Sync(SyncOp::Edit(Edit::Remove)), w, cx);
                selected && self.sync.probe_remove_pending()
            }
            402 => self.sync.answer_remove(false, cx),
            403 => {
                let cancelled = self.sync.pending_remove.is_none() && self.sync.remotes.len() == 1;
                self.act(Op::Sync(SyncOp::Edit(Edit::Remove)), w, cx);
                cancelled && self.sync.probe_remove_pending()
            }
            404 => self.sync.answer_remove(true, cx),
            _ => false,
        }
    }
}
