use super::*;

/// A service is a role assigned to a leaf, not a separate owner of a terminal.
/// Filtering the console must preserve all other leaves and their geometry.
#[derive(Default)]
pub(crate) struct Services {
    deck: Option<Deck>,
    slots: [Option<usize>; 2],
    pub(super) vacant: grab::Moves,
}

impl Services {
    pub(crate) fn get(&self, role: usize) -> Option<&Pane> {
        self.deck.as_ref()?.panes.get(&self.slots[role]?)
    }

    pub(crate) fn role_of(&self, id: usize) -> Option<usize> {
        self.slots.iter().position(|slot| *slot == Some(id))
    }

    pub(crate) fn panes(&self) -> impl Iterator<Item = &Pane> {
        self.deck.iter().flat_map(Deck::leaves)
    }

    pub(crate) fn raw_mut(&mut self) -> Option<&mut Deck> {
        self.deck.as_mut()
    }

    pub(crate) fn can_restore(&self, redo: bool) -> bool {
        match self.deck.as_ref() {
            Some(d) => d.grab.is_none() && d.exchange.is_none() && d.undo_timestamp(redo).is_some(),
            None => self.vacant.undo_timestamp(redo).is_some(),
        }
    }

    pub(super) fn restore(&mut self, redo: bool) -> bool {
        if self
            .deck
            .as_ref()
            .is_some_and(|d| d.grab.is_some() || d.exchange.is_some())
        {
            return false;
        }
        self.vacant.service_history(&mut self.deck, redo)
    }

    pub(crate) fn find_owners(&self) -> impl Iterator<Item = &Pane> {
        self.deck
            .iter()
            .flat_map(Deck::find_owners)
            .chain(self.vacant.parked.values())
    }

    pub(super) fn owned_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.deck
            .iter_mut()
            .flat_map(|d| d.panes.values_mut().chain(d.moves.parked.values_mut()))
            .chain(self.vacant.parked.values_mut())
    }

    pub(crate) fn filter(&self, requested: Option<usize>) -> Option<usize> {
        requested.filter(|_| {
            self.deck
                .as_ref()
                .is_none_or(|d| d.panes.len() == self.slots.iter().flatten().count())
        })
    }

    fn hidden(&self, requested: Option<usize>) -> bool {
        self.filter(requested)
            .is_some_and(|i| self.slots[i].is_none())
    }

    pub(crate) fn displayed(&self, requested: Option<usize>) -> Option<&Deck> {
        if self.hidden(requested) {
            None
        } else {
            self.deck.as_ref()
        }
    }

    pub(crate) fn displayed_mut(&mut self, requested: Option<usize>) -> Option<&mut Deck> {
        if self.hidden(requested) {
            None
        } else {
            self.deck.as_mut()
        }
    }

    pub(crate) fn select(&mut self, role: Option<usize>) {
        if let Some(d) = &mut self.deck {
            if let Some(id) = role.and_then(|i| self.slots[i]) {
                d.active = id;
            }
            d.zoom = false;
            d.grab = None;
            d.drag = None;
        }
    }

    pub(crate) fn show(&mut self, visible: bool, requested: Option<usize>) {
        let role = self.filter(requested);
        let Some(d) = &mut self.deck else { return };
        if !visible || role.is_some() {
            d.drag = None;
            d.grab = None;
            d.handles.clear();
        }
        if let Some(i) = role {
            if let Some(id) = self.slots[i] {
                d.active = id;
            }
            for (&id, p) in &d.panes {
                p.show(visible && self.slots[i] == Some(id));
            }
        } else {
            d.show(visible);
        }
    }

    pub(crate) fn insert(&mut self, role: usize, pane: Pane, focus: bool) {
        let side = if role == 0 { Side::Up } else { Side::Down };
        let Some(d) = &mut self.deck else {
            let id = self.vacant.next_id();
            self.slots[role] = Some(id);
            let mut d = Deck::single(pane, id);
            d.moves = std::mem::take(&mut self.vacant);
            d.moves.insert_service(id, id, side);
            self.deck = Some(d);
            return;
        };
        pane.allow_host_actions();
        let id = if let Some(id) = self.slots[role] {
            // Keep the existing slot, even after a pane has been dragged.
            id
        } else {
            let target = self.slots[1 - role].unwrap_or_else(|| d.tree.layout().panes[0].0);
            let id = d.next;
            assert!(d.tree.split(target, id, side));
            d.next += 1;
            // Inserting a new split reveals it, even when the new service
            // starts in the background and another pane keeps focus.
            d.zoom = false;
            self.slots[role] = Some(id);
            // A service insertion is not a user split operation. Carry the
            // new role through both sides of the user's split history.
            d.moves.insert_service(target, id, side);
            id
        };
        d.drag = None;
        d.grab = None;
        d.exchange = None;
        d.panes.insert(id, pane);
        // Zoom belongs to the split slot. Replacing its terminal keeps that
        // slot visible, even when focus transfers from its old search field.
        if focus && d.active != id {
            d.active = id;
            d.zoom = false;
        }
    }

    pub(crate) fn remove(&mut self, id: usize, undoable: bool) {
        let role = self.role_of(id);
        let Some(d) = &mut self.deck else { return };
        if !d.panes.contains_key(&id) {
            return;
        }
        if d.multiple() {
            d.remove_leaf(
                id,
                if undoable && role.is_none() {
                    Removal::Park
                } else {
                    Removal::RetireServicePane
                },
            );
        } else {
            let mut last = self.deck.take().unwrap();
            if undoable && role.is_none() {
                last.record_change();
                last.park_leaf(id);
            } else {
                last.moves.retire_service_pane(id, None);
            }
            self.vacant = last.moves;
            self.vacant.prune(std::time::Instant::now());
        }
        if let Some(i) = role {
            self.slots[i] = None;
        }
    }

    pub(crate) fn focused(&self, w: &Window, cx: &App) -> Option<usize> {
        self.deck.as_ref()?.focus_id(w, cx)
    }

    pub(crate) fn expired(&self) -> Option<(usize, &Pane)> {
        self.deck.as_ref()?.panes.iter().find_map(|(&id, pane)| {
            (self.role_of(id).is_none() && pane.close_requested()).then_some((id, pane))
        })
    }

    pub(crate) fn id(&self, role: usize) -> Option<usize> {
        self.slots[role]
    }

    pub(crate) fn pane(&self, id: usize) -> Option<&Pane> {
        self.deck.as_ref()?.panes.get(&id)
    }

    pub(crate) fn role_for_focus(&self, focus: &FocusHandle, cx: &App) -> Option<Option<usize>> {
        self.deck.as_ref()?.panes.iter().find_map(|(&id, pane)| {
            (pane.view.focus_handle(cx) == *focus).then(|| self.role_of(id))
        })
    }
}
