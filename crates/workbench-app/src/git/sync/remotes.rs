use super::*;
use ghostty_host::titles::{self, ClosePrompt, SheetAction};
mod form;
#[cfg(debug_assertions)]
mod probe;

fn localized(zh: &'static str, en: &'static str) -> &'static str {
    if language::english_enabled() { en } else { zh }
}

impl Sync {
    pub(super) fn select(&mut self, i: Option<usize>) {
        self.selected = i;
        if let Some(index) = i {
            self.scroll.scroll_to_item(index);
        }
        self.error = None;
        self.saved = false;
        let remote = i.and_then(|i| self.remotes.get(i));
        self.form = match remote {
            Some(r) => [
                r.name.clone(),
                r.fetch.first().cloned().unwrap_or_default(),
                r.push.first().cloned().unwrap_or_default(),
            ],
            None => [
                if self.remotes.is_empty() {
                    "origin".into()
                } else {
                    String::new()
                },
                String::new(),
                String::new(),
            ],
        };
        self.populate();
    }
    fn populate(&self) {
        let Some(inputs) = self.remote_fields() else {
            return;
        };
        let name = if self.selected.is_none() {
            "例如 origin"
        } else {
            localized("远程仓库名称", "Remote name")
        };
        for (((input, value), label), accessibility) in inputs
            .iter()
            .zip(&self.form)
            .zip([
                name,
                localized("Git 地址或本地路径", "Git URL or local path"),
                "使用抓取地址",
            ])
            .zip(["名称", "抓取地址", "推送地址"])
        {
            input.set_query(tr(label), Some(value));
            input.query_accessibility_label(tr(accessibility));
        }
    }
    fn enabled(&self, on: bool) {
        let Some(inputs) = self.remote_fields() else {
            return;
        };
        for input in inputs {
            input.query_enabled(on);
        }
    }
    fn allowed(&self, edit: Edit) -> bool {
        let [name, fetch, push] = self
            .form
            .each_ref()
            .map(|s| workbench_services::collation::trim(s));
        if !self.loaded {
            return false;
        }
        let Some(r) = self.selected_remote() else {
            return edit == Edit::Add && !name.is_empty() && !fetch.is_empty();
        };
        match edit {
            Edit::Add => false,
            Edit::Rename => !name.is_empty() && name != r.name,
            Edit::Fetch => !fetch.is_empty() && Some(fetch) != r.fetch.first().map(String::as_str),
            Edit::Push => !push.is_empty() && Some(push) != r.push.first().map(String::as_str),
            Edit::Reset => r.push.len() == 1,
            Edit::Remove => true,
        }
    }
    fn read_inputs(&mut self) -> Option<(bool, i32)> {
        let [Some((n, a)), Some((f, b)), Some((p, c))] =
            self.remote_fields()?.each_ref().map(Pane::query)
        else {
            return None;
        };
        let next = [n, f, p];
        let changed = next != self.form;
        self.form = next;
        Some((changed, a.max(b).max(c)))
    }

    fn selected_remote(&self) -> Option<&Remote> {
        self.selected.and_then(|i| self.remotes.get(i))
    }
    fn request_removal(&mut self, repo: Arc<Repository>, cx: &mut App) {
        let Some(remote) = self.selected_remote().cloned() else {
            return;
        };
        let message = if language::english_enabled() {
            format!(
                "Remove {} and its remote-tracking refs from this repository? The remote repository will be kept.",
                remote.name
            )
        } else {
            format!(
                "从本地仓库移除 {} 及其远程跟踪引用？远程仓库本身会保留。",
                remote.name
            )
        };
        let shown = self.host.as_ref().is_some_and(|h| {
            h.handle
                .update(cx, |_, w, _| {
                    titles::begin_destructive_prompt(
                        w,
                        [
                            localized("移除远程仓库？", "Remove Remote?"),
                            &message,
                            tr("取消"),
                            localized("移除", "Remove"),
                        ],
                    )
                })
                .unwrap_or(false)
        });
        self.saved = false;
        if shown {
            self.pending_remove = Some((repo, remote));
            self.enabled(false);
        } else {
            self.error = Some(localized("无法显示移除确认。", "Could not confirm removal.").into());
        }
    }
}
impl Workbench {
    #[cfg(not(debug_assertions))]
    #[cfg(debug_assertions)]
    pub(crate) fn check_remote_step(
        &mut self,
        _: u32,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> bool {
        false
    }
    pub(super) fn open_remotes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal == Some(Modal::Remotes) {
            return self.load_remotes(None, cx);
        }
        if self.modal.is_some() {
            return;
        }
        self.sync.loaded = false;
        self.sync.remotes.clear();
        self.sync.scroll = Default::default();
        self.sync.select(None);
        self.open_modal(Modal::Remotes, w, cx);
        self.open_sync_host(w, cx);
    }
    pub(crate) fn close_remotes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.writing || self.git.loading || self.sync.pending_remove.is_some() {
            return;
        }
        self.sync.close_host(cx);
        self.sync.loaded = false;
        self.sync.saved = false;
        self.sync.error = None;
        self.sync.form = Default::default();
        self.modal = None;
        if let Some(previous) = self.previous.take() {
            previous.focus(w, cx);
        }
        self.refresh_git(cx);
        cx.notify();
    }
    pub(crate) fn poll_remotes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(h) = &self.sync.host else { return };
        let outside = titles::sheet_outside(w, false) == 1;
        if self.git.loading || self.git.writing {
            return;
        }
        let status = h
            .handle
            .update(cx, |host, child, _| {
                if titles::config_sheet(child, host.parent, SheetAction::Finished) {
                    return None;
                }
                let response = if self.sync.pending_remove.is_some() {
                    let response = titles::close_prompt(child, ClosePrompt::Poll);
                    if response.is_some() {
                        titles::close_prompt(child, ClosePrompt::Clear);
                    }
                    response
                } else {
                    None
                };
                Some(response)
            })
            .ok()
            .flatten();
        let Some(status) = status else {
            self.sync.pending_remove = None;
            #[cfg(debug_assertions)]
            {
                self.sync.responding = false;
            }
            self.close_remotes(w, cx);
            return;
        };
        if self.sync.pending_remove.is_some() {
            if let Some(approved) = status {
                #[cfg(debug_assertions)]
                {
                    self.sync.responding = false;
                }
                let Some((repo, remote)) = self.sync.pending_remove.take() else {
                    return;
                };
                self.sync.enabled(self.sync.loaded);
                // Bind approval to the exact displayed repository and remote.
                // The service revalidates the configured URLs before editing.
                if approved {
                    if self
                        .git
                        .repo
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(&repo, current))
                        && self.sync.selected_remote() == Some(&remote)
                    {
                        self.load_remotes(Some(Edit::Remove), cx);
                    } else {
                        self.sync.error = Some(
                            localized(
                                "远程仓库已变更，请刷新。",
                                "Remote changed. Refresh before retrying.",
                            )
                            .into(),
                        );
                    }
                }
                cx.notify();
            }
            return;
        }
        if outside {
            return self.close_remotes(w, cx);
        }
        if !self.sync.loaded {
            return;
        }
        if let Some((changed, command)) = self.sync.read_inputs() {
            if changed {
                cx.notify()
            }
            if command == 3 {
                self.close_remotes(w, cx);
            } else if command == 2 && self.sync.allowed(Edit::Add) {
                self.edit_remote(Edit::Add, cx);
            }
        }
    }
    pub(super) fn edit_remote(&mut self, edit: Edit, cx: &mut Context<Self>) {
        if self.modal != Some(Modal::Remotes)
            || self.sync.pending_remove.is_some()
            || self.sync.read_inputs().is_none()
            || !self.sync.allowed(edit)
        {
            return;
        }
        if edit == Edit::Remove {
            if let Some(repo) = self.git.repo.clone() {
                self.sync.request_removal(repo, cx);
                cx.notify();
            }
            return;
        }
        self.load_remotes(Some(edit), cx);
    }
    pub(super) fn load_remotes(&mut self, edit: Option<Edit>, cx: &mut Context<Self>) {
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let s = &mut self.sync;
        let old = s.selected_remote().cloned();
        s.enabled(false);
        s.saved = false;
        let draft = s.form.clone();
        let name = workbench_services::collation::trim(&draft[0]).to_owned();
        let url = workbench_services::collation::trim(
            &draft[if edit == Some(Edit::Push) { 2 } else { 1 }],
        )
        .to_owned();
        let preferred = if matches!(edit, Some(Edit::Rename | Edit::Add)) {
            Some(name.clone())
        } else if s.loaded {
            old.as_ref().map(|r| r.name.clone())
        } else {
            self.git.board.remotes.get(self.git.board.remote).cloned()
        };
        // The form's selection is local. Refreshing it, adding a remote, or
        // editing a different URL must not redirect a later fetch or push.
        let renamed = if edit == Some(Edit::Rename) {
            old.as_ref().map(|r| (r.name.clone(), name.clone()))
        } else {
            None
        };
        s.error = None;
        self.git.writing = edit.is_some();
        self.git.loading = true;
        self.git.generation += 1;
        let gen_id = self.git.generation;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(edit) = edit {
                        repo.edit_remote(edit, old.as_ref(), &name, &url)?;
                    }
                    Ok::<_, std::io::Error>(repo.configured_remotes())
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if gen_id != s.git.generation || s.modal != Some(Modal::Remotes) {
                    return;
                }
                s.git.writing = false;
                s.git.loading = false;
                if edit.is_some() && result.is_ok() {
                    s.git.error = None;
                    let b = &mut s.git.board;
                    if let Some((old, new)) = renamed
                        && let Some(current) = b.remotes.get_mut(b.remote)
                        && *current == old
                    {
                        *current = new;
                    }
                }
                match result.flatten() {
                    Ok(remotes) => {
                        let selected = remotes
                            .iter()
                            .position(|v| Some(&v.name) == preferred.as_ref())
                            .unwrap_or(0);
                        s.sync.loaded = true;
                        s.sync.remotes = remotes;
                        s.sync
                            .select((!s.sync.remotes.is_empty()).then_some(selected));
                        if let Some(edit) = edit {
                            let changed = match edit {
                                Edit::Rename => Some(0),
                                Edit::Fetch => Some(1),
                                Edit::Push | Edit::Reset => Some(2),
                                _ => None,
                            };
                            if let Some(changed) = changed
                                && s.sync.selected.is_some()
                                && s.sync.selected_remote().map(|r| &r.name) == preferred.as_ref()
                            {
                                for (i, value) in draft.into_iter().enumerate() {
                                    if i != changed {
                                        s.sync.form[i] = value;
                                    }
                                }
                                s.sync.populate();
                            }
                            s.sync.saved = true;
                        }
                    }
                    Err(e) => s.sync.error = Some(language::git_error(e)),
                }
                s.sync.enabled(s.sync.loaded);
                cx.notify();
            });
        })
        .detach();
    }
}

#[::core::prelude::v1::test]
fn adding_remote_defaults_to_origin_only_when_empty() {
    let mut sync = Sync::default();
    sync.select(None);
    assert_eq!(sync.form[0], "origin");
    sync.form[1] = "  ../测试远程仓库  ".to_owned();
    assert!(!sync.allowed(Edit::Add));
    sync.loaded = true;
    assert!(sync.allowed(Edit::Add));
    sync.form[1].clear();
    assert!(!sync.allowed(Edit::Add));
    sync.remotes.push(Remote {
        name: "origin".into(),
        fetch: vec![],
        push: vec![],
    });
    sync.select(None);
    assert!(sync.form.iter().all(String::is_empty));
    assert!(!sync.allowed(Edit::Remove));
}

#[::core::prelude::v1::test]
fn remote_actions_compare_trimmed_primary_values_and_preserve_extra_urls() {
    let mut sync = Sync::default();
    sync.loaded = true;
    sync.remotes.push(Remote {
        name: "mirror".into(),
        fetch: vec!["../first".into(), "../second".into()],
        push: vec!["../push".into(), "../alternate".into()],
    });
    sync.select(Some(0));
    assert_eq!(sync.form, ["mirror", "../first", "../push"]);
    for field in &mut sync.form {
        *field = format!("  {field}  ");
    }
    for action in [
        Edit::Add,
        Edit::Rename,
        Edit::Fetch,
        Edit::Push,
        Edit::Reset,
    ] {
        assert!(!sync.allowed(action));
    }
    assert!(sync.allowed(Edit::Remove));
    sync.form[2] = "../new".into();
    assert!(sync.allowed(Edit::Push));
    assert_eq!(sync.remotes[0].push, ["../push", "../alternate"]);
    sync.remotes[0].push.pop();
    assert!(sync.allowed(Edit::Reset));
}
