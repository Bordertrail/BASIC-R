use super::*;
use ghostty_host::titles::overview::{self, Choice};

pub(super) struct Overview {
    epoch: u64,
    ticket: std::rc::Rc<()>,
    slots: Vec<usize>,
    active: usize,
    result: Option<Choice>,
}

impl Workbench {
    pub(super) fn page_overview(
        &mut self,
        slots: Vec<usize>,
        active: usize,
        labels: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pages.overview.is_some()
            || !self.project_commands_available()
            || !overview::start(w)
        {
            return;
        }
        let owner = cx.weak_entity();
        let ticket = std::rc::Rc::new(());
        let epoch = self.pages.epoch;
        self.pages.overview = Some(Overview {
            epoch,
            ticket: ticket.clone(),
            slots,
            active,
            result: None,
        });
        w.defer(cx, move |w, cx| {
            Self::prepare_overview(owner, ticket, labels, 0, w, cx);
        });
    }

    // Render one dormant page per frame. Restore the live scene before
    // yielding to AppKit, so no intermediate page receives input or focus.
    fn prepare_overview(
        owner: WeakEntity<Self>,
        ticket: std::rc::Rc<()>,
        labels: Vec<String>,
        position: usize,
        w: &mut Window,
        cx: &mut App,
    ) {
        let Some(entity) = owner.upgrade() else {
            return;
        };
        let state = entity.read(cx);
        let Some(session) = state
            .pages
            .overview
            .as_ref()
            .filter(|o| std::rc::Rc::ptr_eq(&o.ticket, &ticket) && o.result.is_none())
        else {
            return;
        };
        if session.epoch != state.pages.epoch
            || state.modal.is_some()
            || session.slots.get(session.active) != Some(&state.active_page_slot())
            || session.slots.len() != labels.len()
            || !overview::preparing(w)
        {
            overview::present(w, false);
            return;
        }
        let Some(&slot) = session.slots.get(position) else {
            overview::present(w, false);
            return;
        };
        let active = position == session.active;
        let focus = w.focused(cx);
        if !active {
            entity.update(cx, |s, _| s.pages.preview = Some(slot));
            w.refresh();
            w.draw(cx).clear(cx);
        }
        let ready = overview::page(
            w,
            &labels[position],
            active,
            entity.read(cx).header_height(cx),
        );
        if !active {
            entity.update(cx, |s, _| s.pages.preview = None);
            w.refresh();
            w.draw(cx).clear(cx);
            if let Some(focus) = focus {
                focus.focus(w, cx);
            }
        }
        let next = position + 1;
        if !ready || next == labels.len() {
            overview::present(w, ready);
        } else if active {
            // The active page uses the original window, no readback.
            Self::prepare_overview(owner, ticket, labels, next, w, cx);
        } else {
            w.on_next_frame(move |w, cx| {
                w.defer(cx, move |w, cx| {
                    Self::prepare_overview(owner, ticket, labels, next, w, cx);
                })
            });
        }
    }

    pub(super) fn poll_overview(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.pages.overview.as_mut() else {
            return false;
        };
        let valid = session.epoch == self.pages.epoch && self.modal.is_none();
        if session.result.is_none() {
            session.result = overview::poll(w, valid);
            // Finish AppKit's tab teardown before opening a shell or sheet.
            return true;
        }
        let mut session = self.pages.overview.take().unwrap();
        if valid {
            match session.result.take().unwrap() {
                Choice::New => self.new_page(w, cx),
                Choice::Select(index) if index != session.active => {
                    if let Some(&slot) = session.slots.get(index) {
                        self.select_page(slot, w, cx);
                    }
                }
                Choice::Close(index) => {
                    if let Some(&slot) = session.slots.get(index) {
                        self.request_pages(slot, page_close::Scope::Single, w, cx);
                    }
                }
                _ => {}
            }
        }
        cx.notify();
        true
    }
}
