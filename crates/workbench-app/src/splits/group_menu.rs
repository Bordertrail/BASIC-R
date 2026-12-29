use super::group::{Destination, MovingTabs, Reunion};
use super::*;
use ghostty_host::titles::{self, WindowPageCommand};

// Only a companion split from this live owner may return. Two workspaces
// can have identical display names, and a reopened root has a new owner.
impl Workbench {
    fn group_peers(
        &self,
        root: WindowHandle<Self>,
        current: WindowHandle<Self>,
        cx: &App,
    ) -> Vec<WindowHandle<Self>> {
        let tools_free = if root.window_id() == current.window_id() {
            self.pages.closed[1] && !self.tools.busy() && self.tools.can_move_window()
        } else {
            let Ok(owner) = root.read(cx) else {
                return vec![];
            };
            if owner.pages.owner.is_some()
                || owner.session.root != self.session.root
                || !owner.project_commands_available()
                || owner.pages.reunion.is_some()
            {
                return vec![];
            }
            owner.pages.closed[1] && !owner.tools.busy() && owner.tools.can_move_window()
        };
        projects::all_windows(cx)
            .into_iter()
            .filter(|h| {
                let valid = |peer: &Self| {
                    peer.pages
                        .owner
                        .is_some_and(|o| o.window_id() == root.window_id())
                        && peer.session.root == self.session.root
                        && peer.project_commands_available()
                        && peer.pages.reunion.is_none()
                        && (peer.pages.closed[1] || tools_free)
                        && !peer.pages.visible_slots().is_empty()
                };
                if h.window_id() == current.window_id() {
                    valid(self)
                } else {
                    h.read(cx).is_ok_and(valid)
                }
            })
            .collect()
    }

    pub(crate) fn poll_window_pages(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !w.is_window_active() {
            return;
        }
        let slots = self.project_group(w);
        let Some(active) = slots
            .iter()
            .position(|&slot| slot == self.active_page_slot())
        else {
            return;
        };
        let labels = slots
            .iter()
            .map(|&slot| page_close::Plan::page_title(self, slot, w, cx).unwrap_or_default())
            .collect::<Vec<_>>();
        let Some(current) = w.window_handle().downcast::<Self>() else {
            return;
        };
        let root = self.pages.owner.unwrap_or(current);
        let blocked = !self.project_commands_available() || self.pages.reunion.is_some();
        let allow_move =
            !blocked && !w.is_fullscreen() && !ghostty_host::fullscreen::blocks_tabs(w);
        let peers = if allow_move && cx.windows().len() > 1 {
            self.group_peers(root, current, cx)
        } else {
            vec![]
        };
        let movable = allow_move
            && slots.len() > 1
            && MovingTabs::fullscreen(self).is_some_and(|tabs| tabs.can_move(self));
        let Some(command) = titles::window_pages(
            w,
            self.pages.epoch,
            &labels,
            active,
            blocked,
            movable,
            !peers.is_empty(),
        ) else {
            return;
        };
        use WindowPageCommand::*;
        match command {
            Overview => self.page_overview(slots, active, labels, w, cx),
            Previous => self.select_visible((active + slots.len() - 1) % slots.len(), w, cx),
            Next => self.select_visible((active + 1) % slots.len(), w, cx),
            Select(index) => self.select_visible(index, w, cx),
            Detach if movable => {
                // Unlike an independent Terminal window, this tab stays
                // associated with its project and may subsequently be merged.
                if let Some(tabs) = MovingTabs::fullscreen(self) {
                    self.move_tabs(tabs, Destination::MenuDetach, w, cx);
                }
            }
            Merge if !peers.is_empty() => cx.defer(move |cx| {
                for peer in peers {
                    let _ = peer.update(cx, |s, w, cx| {
                        if !s.project_commands_available()
                            || s.pages.reunion.is_some()
                            || w.is_fullscreen()
                            || ghostty_host::fullscreen::blocks_tabs(w)
                            || titles::attached_sheet(w)
                            || s.pages
                                .owner
                                .is_none_or(|h| h.window_id() != root.window_id())
                        {
                            return;
                        }
                        let join = Reunion::manual(
                            root,
                            s.active_page_slot(),
                            peer.window_id() == current.window_id(),
                        );
                        s.pages.reunion = Some(join);
                        s.poll_reunion(w, cx);
                        // A rejected manual operation must not fire later on
                        // its own when a sheet, inspector or task goes away.
                        s.pages.reunion = None;
                    });
                }
            }),
            _ => {}
        }
    }
}
