use super::*;
use ghostty_host::titles::overview::{self, Choice};

pub(super) struct Overview {
    epoch: u64,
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
        let owner = cx.entity();
        let epoch = self.pages.epoch;
        self.pages.overview = Some(Overview {
            epoch,
            slots: slots.clone(),
            active,
            result: None,
        });
        // Render the dormant pages without selecting them, changing the
        // current find owner or launching any new terminal sessions.
        w.defer(cx, move |w, cx| {
            let mut ready = owner.read(cx).pages.epoch == epoch;
            let focus = w.focused(cx);
            for (position, slot) in slots.iter().copied().enumerate() {
                if !ready {
                    break;
                }
                let current = position == active;
                if !current {
                    owner.update(cx, |s, _| s.pages.preview = Some(slot));
                    w.refresh();
                    w.draw(cx).clear(cx);
                }
                ready = overview::page(
                    w,
                    &labels[position],
                    current,
                    owner.read(cx).header_height(cx),
                );
            }
            if owner.read(cx).pages.preview.is_some() {
                owner.update(cx, |s, _| s.pages.preview = None);
                w.refresh();
                w.draw(cx).clear(cx);
                if let Some(focus) = focus {
                    focus.focus(w, cx);
                }
            }
            overview::present(w, ready);
        });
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
