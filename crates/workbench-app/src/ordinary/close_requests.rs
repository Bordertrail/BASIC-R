//! NSWindow delivers one should-close callback per tab for the red button.
//! BASIC collects these for 100 ms to distinguish a tab from a whole window.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[derive(Default)]
struct Batch {
    generation: Rc<()>,
    requested: BTreeSet<WindowId>,
}
#[derive(Default)]
struct Requests(BTreeMap<Vec<WindowId>, Batch>);
impl Global for Requests {}

fn finish(group: Vec<WindowId>, generation: Rc<()>, cx: &mut App) {
    let pending = &mut cx.global_mut::<Requests>().0;
    if !pending
        .get(&group)
        .is_some_and(|b| Rc::ptr_eq(&b.generation, &generation))
    {
        return;
    }
    let Some(batch) = pending.remove(&group) else {
        return;
    };
    let peers = projects::all_windows(cx)
        .into_iter()
        .filter(|h| group.contains(&h.window_id()))
        .collect::<Vec<_>>();
    if peers.len() != group.len()
        || peers.iter().any(|h| {
            !h.read(cx)
                .is_ok_and(|s| s.mode == Mode::Ordinary && s.modal.is_none())
        })
    {
        return;
    }
    let Some(host) = peers.iter().find(|h| {
        h.update(cx, |_, w, _| ghostty_host::titles::selected_terminal(w))
            .unwrap_or(false)
    }) else {
        return;
    };
    // Invalidate callbacks if a tab was detached, joined, or reordered while
    // AppKit was dispatching events. Never broaden a stale close request.
    let _ = host.update(cx, |s, w, cx| {
        if Workbench::group_ids(false, w, cx) != group {
            return;
        }
        if batch.requested.len() == group.len() {
            s.request_close(false, w, cx);
        } else if let Some(&target) = group.iter().find(|id| batch.requested.contains(*id)) {
            s.request_target_tab(page_close::Scope::Single, target, w, cx);
        }
    });
}
impl Workbench {
    pub(crate) fn native_close_request(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            return;
        }
        let group = Self::group_ids(false, w, cx);
        if group.len() == 1 {
            self.request_close(false, w, cx);
            return;
        }
        if !cx.has_global::<Requests>() {
            cx.set_global(Requests::default());
        }
        let pending = cx
            .global_mut::<Requests>()
            .0
            .entry(group.clone())
            .or_default();
        let generation = Rc::new(());
        pending.generation = generation.clone();
        pending.requested.insert(w.window_handle().window_id());
        if pending.requested.len() == group.len() {
            cx.defer(move |cx| finish(group, generation, cx));
        } else {
            cx.spawn(async move |_, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                cx.update(move |cx| finish(group, generation, cx));
            })
            .detach();
        }
    }
    pub(crate) fn close_terminal_surface(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            return;
        }
        let group = Self::group_ids(false, w, cx);
        if group.len() == 1 {
            self.request_close(false, w, cx);
        } else if self.shells[0].busy() {
            self.request_native_tabs(page_close::Scope::Single, w, cx);
        } else {
            self.finish_native_tabs(
                page_close::Scope::Single,
                group,
                w.window_handle().window_id(),
                w,
                cx,
            );
        }
    }
}
