use super::*;
use std::time::Instant;

// Both windows must still own the same move. A subsequent split operation
// invalidates the pair, so undo cannot replace a newer tree or reuse a peer ID.
pub(super) struct Exchange {
    holder: WindowHandle<Workbench>,
    pub(super) pane: usize,
    pub(super) restore: Option<(WindowHandle<Workbench>, Node, usize)>,
    pub(super) position: Point<Pixels>,
    pub(super) redo: bool,
    at: Instant,
    timeout: Duration,
}
impl Exchange {
    pub(super) fn install(
        holder: WindowHandle<Workbench>,
        restore: Option<(WindowHandle<Workbench>, Node, usize)>,
        position: Point<Pixels>,
        redo: bool,
        cx: &mut App,
    ) -> Option<Rc<Self>> {
        let timeout = Duration::from_millis(ghostty_host::status::undo_timeout_ms());
        if timeout.is_zero() {
            return None;
        }
        holder
            .update(cx, |s, _, _| {
                let d = &mut s.shells[0];
                let step = Rc::new(Self {
                    holder,
                    pane: d.active,
                    restore,
                    position,
                    redo,
                    at: Instant::now(),
                    timeout,
                });
                d.exchange = Some(step.clone());
                step
            })
            .ok()
    }
    pub(super) fn valid(&self) -> bool {
        self.at.elapsed() < self.timeout
    }
    pub(super) fn available(self: &Rc<Self>, s: &Workbench) -> bool {
        s.mode == Mode::Ordinary
            && s.modal.is_none()
            && self.valid()
            && s.shells[0]
                .exchange
                .as_ref()
                .is_some_and(|step| Rc::ptr_eq(self, step))
    }
}
impl Workbench {
    pub(super) fn undo_transfer(&self, redo: bool, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(step) = self.deck().and_then(|d| d.exchange.clone()) else {
            return false;
        };
        if step.redo != redo || !step.available(self) {
            return false;
        }
        let current = w.window_handle().window_id();
        if std::iter::once(step.holder)
            .chain(step.restore.as_ref().map(|r| r.0))
            .filter(|h| h.window_id() != current)
            .any(|h| !h.read(cx).is_ok_and(|s| step.available(s)))
        {
            return false;
        }
        cx.defer(move |cx| {
            let number = if let Some((peer, _, _)) = &step.restore {
                let Some(number) = peer
                    .update(cx, |s, w, _| {
                        step.available(s)
                            .then(|| ghostty_host::titles::parent(w))
                            .flatten()
                    })
                    .ok()
                    .flatten()
                else {
                    return;
                };
                number
            } else {
                0
            };
            let _ = step.holder.update(cx, |s, w, cx| {
                if step.available(s) {
                    s.start_transfer(step.pane, number, step.position, Some(step.clone()), w, cx);
                }
            });
        });
        true
    }
}
