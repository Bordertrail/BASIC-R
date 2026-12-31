//! Coalesce editing bursts before crossing into AppKit for the complete text.
//! Do not copy an IME marked range or write from the main thread.
use super::*;
use std::{sync::Arc, time::Instant};
use workbench_services::files::recovery::Slot;

#[derive(Default)]
pub(super) struct Checkpoint {
    slot: Option<Arc<Slot>>,
    pending: Option<(Instant, Instant)>,
}

impl Workbench {
    pub(crate) fn attach_recovered_edit(&mut self, slot: Arc<Slot>) {
        self.editor.dirty = true;
        self.editor.revision = self.source.revision();
        self.editor.checkpoint.slot = Some(slot);
        self.notice = tr("已恢复未保存的更改，原文件未改动。").into();
    }

    pub(crate) fn clear_edit_checkpoint(&mut self) {
        let old = std::mem::take(&mut self.editor.checkpoint);
        if let Some(slot) = old.slot {
            self.session.checkpoint_edit(slot, None, None);
        }
    }

    pub(crate) fn rebase_edit_checkpoint(&mut self) {
        if self.unsaved() {
            self.request_edit_checkpoint();
        } else {
            self.clear_edit_checkpoint();
        }
    }

    // The editor poll can consume the most recent revision while Cmd-S has
    // temporarily disabled writes. Do not wait for another keystroke after a
    // refused save or snapshot text still being composed by the input method.
    pub(super) fn checkpoint_after_save(&mut self) {
        if !self.editor.dirty {
            self.clear_edit_checkpoint();
        } else {
            self.request_edit_checkpoint();
        }
    }

    // An asynchronous move can finish during composition. Cancelling the
    // marked text may not advance the revision, so queue the move itself.
    fn request_edit_checkpoint(&mut self) {
        let now = Instant::now();
        self.editor.checkpoint.pending = Some((now, now));
        if !self.editor.saving && !self.source.composing() {
            self.persist_edit();
        }
    }

    fn persist_edit(&mut self) {
        let Some(doc) = self
            .browser
            .document
            .as_ref()
            .filter(|d| d.viewer.is_none())
        else {
            return;
        };
        let state = &mut self.editor.checkpoint;
        let Some(slot) = state
            .slot
            .as_ref()
            .filter(|s| s.relative_path() == doc.path)
            .cloned()
            .or_else(|| self.session.editor_slot(&doc.path))
        else {
            return;
        };
        let Some(text) = self.source.text() else {
            self.notice = tr("无法读取编辑内容，未保存").into();
            return;
        };
        // Retire the previous file only after writing the new one. Reusing
        // the same slot for a later revision must never clear it.
        let old = state
            .slot
            .replace(slot.clone())
            .filter(|previous| !Arc::ptr_eq(previous, &slot));
        self.session
            .checkpoint_edit(slot, Some((doc.baseline(), text)), old);
        state.pending = None;
    }

    pub(super) fn poll_edit_checkpoint(&mut self, changed: bool) {
        if self.editor.saving || self.editor.composing {
            return;
        }
        if !self.editor.dirty {
            if changed || self.editor.checkpoint.pending.is_some() {
                self.clear_edit_checkpoint();
            }
            return;
        }
        if self.session.settings.is_none() {
            return;
        }
        let pending = &mut self.editor.checkpoint.pending;
        if changed {
            let now = Instant::now();
            pending.get_or_insert((now, now)).1 = now;
        }
        if pending.is_some_and(|(first, last)| {
            last.elapsed() >= Duration::from_millis(350)
                || first.elapsed() >= Duration::from_secs(2)
        }) {
            self.persist_edit();
        }
    }
}
