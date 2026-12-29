//! Consume Ghostty's close callbacks in both visible and parked project tabs.
//! A process-exited banner alone must remain alive for wait-after-command.
use super::*;
#[cfg(debug_assertions)]
mod probe;

impl Deck {
    pub(in crate::splits) fn reviewed_root(&self) -> bool {
        self.close_reviewed == Some(self.active) && !self.multiple()
    }

    pub(crate) fn may_restart(&self) -> bool {
        self.reviewed_root() && self.close_requested()
    }

    fn ended_leaf(&self) -> Option<usize> {
        if self.reviewed_root()
            || self.grab.is_some()
            || self.outgoing.is_some()
            || self.needs_launch()
        {
            return None;
        }
        self.panes
            .iter()
            .find_map(|(&id, p)| p.close_requested().then_some(id))
    }
}

impl Workbench {
    pub(super) fn reap_project_terminal(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        // Close one surface at a time. A simultaneous tab close can change
        // every following index, and a new selection can change the deck.
        if !self.pages.closed[0]
            && self.shells.len() == self.terminals.tabs.len()
            && let Some((index, leaf)) = self
                .shells
                .iter()
                .enumerate()
                .find_map(|(i, d)| Some((i, d.ended_leaf()?)))
        {
            let id = self.terminals.tabs[index].id;
            let visible =
                self.pages.selected.is_none() && !self.tools.visible && self.active == index;
            let deck = &self.shells[index];
            // TerminalController sends the selected tree's root to the
            // project tab close path. Only parked roots retire in place.
            if !deck.multiple() && self.active == index {
                if self.git.writing || self.editor.saving || self.source.composing() {
                    return false;
                }
                self.shells[index].close_reviewed = Some(leaf);
                self.close_project_surface(w, cx);
                return true;
            }
            if !deck.multiple() && id != 0 {
                self.remove_terminal(id, w, cx);
                return true;
            }
            let selected = deck.active == leaf;
            let focus =
                visible && self.release_leaf_find(deck.panes[&leaf].view.focus_handle(cx), w, cx);
            if self.shells[index].multiple() {
                self.shells[index].remove_leaf(leaf, Removal::Discard);
            } else {
                // Parked primary slots remain available for the launcher.
                self.reset_main_terminal(index, w, cx);
            }
            if self.active == index && selected {
                self.verified = false;
                self.draft_target = None;
                self.refresh_terminal(focus, w, cx);
            }
            self.remember_files();
            cx.notify();
            return true;
        }
        let Some((index, leaf)) = self
            .pages
            .extra
            .iter()
            .enumerate()
            .find_map(|(i, d)| Some((i, d.ended_leaf()?)))
        else {
            return false;
        };
        let visible = self.pages.selected == Some(index);
        if self.pages.extra[index].multiple() {
            let deck = &self.pages.extra[index];
            let focus =
                visible && self.release_leaf_find(deck.panes[&leaf].view.focus_handle(cx), w, cx);
            let deck = &mut self.pages.extra[index];
            deck.remove_leaf(leaf, Removal::Discard);
            if visible {
                deck.show(true);
                if self.mode == Mode::Interactive {
                    self.finder.input.bind_query(deck);
                }
                if focus {
                    deck.view.focus_handle(cx).focus(w, cx);
                }
            }
        } else if visible {
            if self.git.writing || self.editor.saving || self.source.composing() {
                return false;
            }
            if let Some(plan) = self.pages.plan(index + 2, page_close::Scope::Single) {
                self.finish_pages(plan, w, cx);
            }
        } else {
            self.pages.remove_extra(index);
            self.pages.epoch += 1;
            if let Some(i) = &mut self.pages.selected
                && *i > index
            {
                *i -= 1;
            }
        }
        cx.notify();
        true
    }
}
