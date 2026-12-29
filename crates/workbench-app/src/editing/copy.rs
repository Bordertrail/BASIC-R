//! Export a draft without rebasing the open document or resolving a conflict.
use super::*;
use workbench_services::files::Document;

pub(super) struct DraftCopy {
    document: Document,
    text: String,
    revision: u64,
}
impl Workbench {
    pub(crate) fn choose_draft_copy(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.draft_copy() else {
            return;
        };
        let path = self.session.root.join(&draft.document.path);
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut suggestion = format!("{name} {}", tr("副本"));
        if let Some(ext) = path.extension() {
            suggestion.push('.');
            suggestion.push_str(&ext.to_string_lossy());
        }
        let panel = cx.prompt_for_new_path(
            path.parent().unwrap_or(&self.session.root),
            Some(&suggestion),
        );
        self.export_copy(
            draft,
            async move {
                panel
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())
            },
            cx,
        );
    }
    pub(super) fn draft_copy(&self) -> Option<DraftCopy> {
        if !self.tree_available() || self.editor.saving || self.source.composing() {
            return None;
        }
        Some(DraftCopy {
            document: self
                .browser
                .document
                .as_ref()
                .filter(|d| d.viewer.is_none())?
                .clone(),
            text: self.source.text()?,
            revision: self.source.revision(),
        })
    }
    pub(super) fn export_copy(
        &mut self,
        draft: DraftCopy,
        panel: impl Future<Output = Result<Option<PathBuf>, String>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.editor.saving = true;
        self.source.set_editable(false);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result: Result<Option<PathBuf>, String> = async {
                let Some(path) = panel.await? else {
                    return Ok(None);
                };
                let current = this
                    .update(cx, |s, _| {
                        s.editor.saving
                            && !s.git.writing
                            && s.source.revision() == draft.revision
                            && s.source.text().as_ref() == Some(&draft.text)
                            && s.browser
                                .document
                                .as_ref()
                                .is_some_and(|doc| doc.same_baseline(&draft.document))
                    })
                    .unwrap_or(false);
                if !current {
                    return Err(tr("文档已更改，请重新选择副本位置。").into());
                }
                cx.background_executor()
                    .spawn(async move {
                        draft
                            .document
                            .save_copy(&path, &draft.text)
                            .map(|_| Some(path))
                    })
                    .await
                    .map_err(|e| {
                        if e.kind() == std::io::ErrorKind::AlreadyExists {
                            tr("文件已存在。请选择未使用的副本名称。").into()
                        } else {
                            language::document_error(&e)
                        }
                    })
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                s.editor.saving = false;
                s.source.set_editable(true);
                s.editor.dirty = s.unsaved();
                match result {
                    Ok(None) => {}
                    Ok(Some(path)) => {
                        s.browser.error = None;
                        s.notice = tr("已保存副本 {}，当前文件仍保留编辑内容。")
                            .replace("{}", &path.display().to_string());
                        s.refresh_tree(cx);
                    }
                    Err(error) => {
                        s.notice.clear();
                        s.browser.error =
                            Some(tr("未能确认副本保存成功。{}").replace("{}", &error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
