use super::*;
use workbench_services::git::Revision;

// An incoming commit can shift the selected row on refresh. Never use the old
// row number as the identity, or carry a selection into a newly opened sheet.
fn selected_index(entries: &[Revision], selected: Option<&str>) -> usize {
    selected
        .and_then(|id| entries.iter().position(|entry| entry.id == id))
        .unwrap_or(0)
}

impl Sync {
    pub(super) fn prepare_review(&mut self, request: Review, open: bool) -> Option<String> {
        let refresh = open && self.request == request;
        let selected = self
            .ranges
            .get(self.side)
            .filter(|_| refresh)
            .and_then(|range| range.entries.get(self.index))
            .map(|rev| rev.id.clone());
        if !refresh {
            self.divider = Default::default();
            self.side = 0;
            self.index = 0;
        }
        if !refresh || request == Review::Branch {
            self.ranges.clear();
            self.detail = false;
        }
        self.request = request;
        self.push = None;
        self.error = None;
        selected
    }

    pub(super) fn restored_index(&mut self, selected: Option<&str>) -> usize {
        let Some(range) = self.ranges.get(self.side) else {
            self.detail = false;
            return 0;
        };
        self.detail &= !range.entries.is_empty();
        selected_index(&range.entries, selected)
    }
}

impl Workbench {
    pub(super) fn push_reviewed(
        &mut self,
        repo: Arc<Repository>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal != Some(Modal::Sync)
            || self.sync.request != Review::Push
            || !self.sync.ready(cx)
        {
            return;
        }
        let Some(preview) = self.sync.push.as_ref().filter(|p| p.can_push()).cloned() else {
            return;
        };
        self.git.writing = true;
        self.sync.error = None;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.push_reviewed(&preview) })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.git.writing = false;
                s.refresh_tree(cx);
                if s.modal != Some(Modal::Sync) {
                    match result {
                        Ok(()) => s.refresh_git(cx),
                        Err(e) => s.reload_after_failure(e, cx),
                    }
                } else if let Err(e) = result {
                    // Keep the exact review and target visible. Re-reading the
                    // workbench behind it could replace the selected remote.
                    // The normal refresh resumes as soon as the sheet closes.
                    s.quick.invalidate(false);
                    s.sync.error = Some(language::git_error(e));
                } else {
                    s.act(Op::Escape, w, cx);
                    s.refresh_git(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn refresh_matches_full_commit_id_before_falling_back_to_first_row() {
        let entries = ["01234567a", "01234567b", "01234567c"].map(|id| Revision {
            id: id.into(),
            subject: "same subject".into(),
            ..Default::default()
        });
        assert_eq!(selected_index(&entries[1..], Some("01234567c")), 1);
        assert_eq!(selected_index(&entries, Some("01234567c")), 2);
        assert_eq!(selected_index(&entries, Some("01234567")), 0);
        assert_eq!(selected_index(&entries, None), 0);
        assert_eq!(selected_index(&[], Some("01234567c")), 0);
    }
}
