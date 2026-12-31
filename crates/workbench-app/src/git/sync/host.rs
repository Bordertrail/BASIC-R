use super::*;
use ghostty_host::titles::{self, SheetAction};

fn minimum_size() -> Size<Pixels> {
    size(px(530.), px(340.))
}
fn review_size(available: Option<Size<Pixels>>) -> Size<Pixels> {
    let min = minimum_size();
    let ideal = size(px(900.), px(530.));
    available.map_or(ideal, |screen| {
        size(
            (screen.width - px(32.)).clamp(min.width, ideal.width),
            (screen.height - px(80.)).clamp(min.height, ideal.height),
        )
    })
}

// These two sheets share a window lifecycle. Only construct the native
// controls for the requested sheet, in the window that will display them.
enum Surface {
    Review(Pane),
    Remotes(Box<[Pane; 3]>),
}
pub(super) struct Presentation {
    error: selectable::Label,
    pub(super) metadata: selectable::Label,
    pub(super) detail_error: selectable::Label,
    pub(super) extra_urls: std::cell::RefCell<Vec<selectable::Label>>,
    owner: WindowHandle<Workbench>,
    pub(super) handle: WindowHandle<SyncHost>,
    surface: Surface,
    focus: FocusHandle,
}
pub(super) struct SyncHost {
    pub(super) parent: isize,
    owner: WeakEntity<Workbench>,
    focus: FocusHandle,
}
impl Render for SyncHost {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base = fonts::apply(
            div()
                .size_full()
                .text_size(px(13.))
                .text_color(theme::foreground(INK))
                .bg(theme::surface(PANEL)),
            cx,
            0,
        )
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.cancel(w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.cancel(w, cx)));
        let Some(owner) = self.owner.upgrade() else {
            return base;
        };
        if !owner.read(cx).sync.owns(w) {
            return base;
        }
        owner.update(cx, |s, cx| {
            let remote = s.modal == Some(Modal::Remotes);
            let (inset, height) = if remote { (9., 70.) } else { (8., 88.) };
            let error = s.sync.host.as_ref().unwrap().error.sheet_error(
                s.sync.error.as_deref(),
                s,
                w,
                cx,
                inset,
                height,
            );
            let sheet = if remote {
                s.remote_sheet(w, error, cx)
            } else {
                s.sync_sheet(w, error, cx)
            };
            base.child(sheet.track_focus(&self.focus))
        })
    }
}
impl SyncHost {
    fn cancel(&self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |s, cx| s.act(Op::Escape, w, cx));
    }
}
impl Sync {
    #[cfg(debug_assertions)]
    pub(in crate::git) fn error_label(&self) -> Option<&selectable::Label> {
        self.host.as_ref().map(|p| &p.error)
    }
    #[cfg(debug_assertions)]
    pub(in crate::git) fn refresh_fixture(&self, cx: &mut App) {
        if let Some(h) = &self.host {
            let _ = h
                .handle
                .update(cx, |_, w, cx| crate::request_fixture_frame(w, cx));
        }
    }
    pub(super) fn review_view(&self) -> Option<&Pane> {
        match &self.host.as_ref()?.surface {
            Surface::Review(view) => Some(view),
            Surface::Remotes(_) => None,
        }
    }
    pub(super) fn remote_fields(&self) -> Option<&[Pane; 3]> {
        match &self.host.as_ref()?.surface {
            Surface::Review(_) => None,
            Surface::Remotes(inputs) => Some(inputs),
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn remote_ready(&self, cx: &mut App) -> bool {
        self.remote_fields().is_some() && self.ready(cx)
    }
    fn owns(&self, w: &Window) -> bool {
        self.host
            .as_ref()
            .is_some_and(|f| Some(f.handle) == w.window_handle().downcast::<SyncHost>())
    }
    pub(super) fn list_focused(&self, w: &Window) -> bool {
        self.owns(w) && self.host.as_ref().is_some_and(|f| f.focus.is_focused(w))
    }
    pub(super) fn focus_list(&self, cx: &mut App) {
        if let Some(f) = &self.host {
            let _ = f.handle.update(cx, |h, w, cx| h.focus.focus(w, cx));
        }
    }
    pub(crate) fn ready(&self, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |h, w, _| {
                    titles::config_sheet(w, h.parent, SheetAction::Attached)
                })
                .unwrap_or(false)
        })
    }
    pub(crate) fn close_host(&mut self, cx: &mut App) {
        self.epoch = self.epoch.wrapping_add(1);
        self.cancel_diff();
        self.push = None;
        self.ranges.clear();
        if let Some(f) = self.host.take() {
            let _ = f.handle.update(cx, |h, w, cx| {
                h.focus.focus(w, cx);
                crate::sheet::dismiss(h.parent, w, cx);
            });
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn probe_key(&self, key: &'static str, repeats: usize, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |h, w, cx| {
                    if !self.list_focused(w)
                        || !titles::config_sheet(w, h.parent, SheetAction::Attached)
                    {
                        return false;
                    }
                    w.defer(cx, move |w, cx| {
                        for _ in 0..repeats {
                            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                        }
                    });
                    true
                })
                .unwrap_or(false)
        })
    }
}
#[cfg(debug_assertions)]
impl Sync {
    pub(in crate::git) fn diff_rendered(&self) -> bool {
        self.review_view().is_some_and(Pane::fixture_attached)
            && self.host.as_ref().is_some_and(|p| p.metadata.visible())
    }
    pub(in crate::git) fn probe_text(&self) -> Option<String> {
        self.review_view()?.text()
    }
    pub(in crate::git) fn probe_attachment(&self, parent: &Window, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle.update(cx, |h, w, _| {
                let size = w.viewport_size();
                let attached = titles::config_sheet(w, h.parent, SheetAction::Attached)
                    && titles::parent(parent) == Some(h.parent)
                    && titles::parent(w).is_some_and(|id| id != h.parent);
                let focus = self.list_focused(w);
                let visible = self.review_view().is_some_and(Pane::fixture_attached);
                let metadata = self.ranges.get(self.side).and_then(|range|range.entries.get(self.index)).is_some_and(|rev| {
                    f.metadata.copied(&format!("{}  {}  {:.10}",&rev.id[..12],rev.author,rev.date))
                });
                eprintln!("Sync review sheet size={size:?} attached={attached} focus={focus} visible={visible} metadata_copy={metadata}");
                attached && focus && visible && metadata && size.width >= px(530.) && size.height >= px(340.)
            }).unwrap_or(false)
        })
    }
    pub(in crate::git) fn review_click(&self, id: &'static str, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            if id == "sync-more" {
                self.commit_scroll.scroll_to_bottom();
            }
            f.handle
                .update(cx, |h, w, cx| {
                    if !titles::config_sheet(w, h.parent, SheetAction::Attached) {
                        return false;
                    }
                    crate::fixture::control(id, w, cx);
                    true
                })
                .unwrap_or(false)
        })
    }
    pub(in crate::git) fn probe_close_from_diff(&self, cx: &mut App) -> bool {
        let Some(view) = self.review_view() else {
            return false;
        };
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |_, w, cx| {
                    let focus = view.view.focus_handle(cx);
                    focus.focus(w, cx);
                    w.defer(cx, |w, cx| {
                        // Dispatch through the active sheet's current focus tree.
                        w.refresh();
                        w.draw(cx).clear(cx);
                        w.dispatch_action(Box::new(CloseWindow), cx);
                    });
                    focus.is_focused(w)
                })
                .unwrap_or(false)
        })
    }
}
impl Workbench {
    #[cfg(debug_assertions)]
    pub(crate) fn capture_remotes(&self, label: &std::ffi::CStr, cx: &mut App) {
        if self.sync.remote_fields().is_some() {
            self.capture_sync(label, cx);
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn capture_sync(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(f) = &self.sync.host {
            let _ = f.handle.update(cx, |_, w, cx| {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            });
        }
    }
    // Return to the originating workbench window for mutations, focus
    // restoration and endSheet. A queued action must never reach a new sheet.
    pub(crate) fn route_sync(&self, op: Op, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(child) = w.window_handle().downcast::<SyncHost>() else {
            return false;
        };
        let Some(f) = self.sync.host.as_ref().filter(|f| f.handle == child) else {
            return true;
        };
        let owner = f.owner;
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if matches!(s.modal, Some(Modal::Sync | Modal::Remotes))
                    && s.sync.host.as_ref().is_some_and(|f| f.handle == child)
                {
                    s.act(op, w, cx);
                }
            });
        });
        true
    }
    fn sync_unavailable(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal == Some(Modal::Remotes) {
            self.git.loading = false;
            self.close_remotes(w, cx);
            self.notice = if language::english_enabled() {
                "Could not open Manage Remotes."
            } else {
                "无法打开远程仓库管理窗口。"
            }
            .into();
            cx.notify();
            return;
        }
        self.git.error = Some(
            if language::english_enabled() {
                "Could not open the sync review."
            } else {
                "无法打开同步审查窗口。"
            }
            .into(),
        );
        self.act(Op::Escape, w, cx);
    }
    pub(crate) fn poll_sync_host(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &self.sync.host else { return };
        let outside = titles::sheet_outside(w, false) == 1;
        if self.git.writing {
            return;
        }
        let ended = f
            .handle
            .update(cx, |h, sheet, _| {
                titles::config_sheet(sheet, h.parent, SheetAction::Finished)
            })
            .unwrap_or(true);
        if ended {
            self.sync_unavailable(w, cx);
        } else if outside {
            self.act(Op::Escape, w, cx);
        }
    }
    pub(super) fn open_sync_host(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = titles::parent(w) else {
            return self.sync_unavailable(w, cx);
        };
        let owner = cx.entity();
        let host = w.window_handle().downcast::<Workbench>().unwrap();
        self.sync.epoch = self.sync.epoch.wrapping_add(1);
        let epoch = self.sync.epoch;
        self.git.loading = true;
        let dims = w.display(cx).map(|d| d.visible_bounds().size);
        let remote = self.modal == Some(Modal::Remotes);
        let modal = if remote { Modal::Remotes } else { Modal::Sync };
        let remote_size = size(px(675.), px(330.));
        let bounds = crate::sheet::centered(
            if remote {
                remote_size
            } else {
                review_size(dims)
            },
            cx,
        );
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(if remote { remote_size } else { minimum_size() }),
                is_resizable: !remote,
                titlebar: None,
                show: false,
                focus: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |sheet, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(sheet, cx);
                    crate::sheet::bind_to_parent(host.into(), parent, sheet, cx);
                    cx.observe(&owner, |_, _, cx| cx.notify()).detach();
                    SyncHost {
                        parent,
                        owner: owner.downgrade(),
                        focus,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            if let Ok(handle) = pending.await {
                // A previous sheet may still be finishing its closing animation.
                for _ in 0..90 {
                    let status = cx.update(|cx| {
                        host.update(cx, |s, w, cx| {
                            if s.sync.epoch != epoch || s.modal.as_ref() != Some(&modal) {
                                return None;
                            }
                            let form = handle
                                .update(cx, |h, sheet, cx| {
                                    if !titles::config_sheet(sheet, parent, SheetAction::Begin) {
                                        return None;
                                    }
                                    let surface = if remote {
                                        Surface::Remotes(Box::new(std::array::from_fn(|_| {
                                            let input = s.engine.pane(Kind::Query, sheet, cx);
                                            input.plain_field();
                                            input.view.reserve_action::<CloseWindow>();
                                            input
                                        })))
                                    } else {
                                        let view = s.engine.pane(Kind::Source, sheet, cx);
                                        view.inherit_editor_face(&s.source);
                                        view.diff_style();
                                        view.set_editable(false);
                                        view.view.reserve_action::<Escape>();
                                        view.view.reserve_action::<CloseWindow>();
                                        Surface::Review(view)
                                    };
                                    Some(Presentation {
                                        error: Default::default(),
                                        metadata: Default::default(),
                                        detail_error: Default::default(),
                                        extra_urls: Default::default(),
                                        owner: host,
                                        handle,
                                        surface,
                                        focus: h.focus.clone(),
                                    })
                                })
                                .ok()
                                .flatten();
                            let Some(form) = form else { return Some(false) };
                            s.sync.host = Some(form);
                            s.git.loading = false;
                            if remote {
                                s.load_remotes(None, cx);
                            } else {
                                s.sync_op(SyncOp::Review(s.sync.request), w, cx);
                            }
                            cx.notify();
                            Some(true)
                        })
                        .ok()
                        .flatten()
                    });
                    match status {
                        Some(true) => return,
                        None => break,
                        Some(false) => {}
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                }
                cx.update(|cx| {
                    let _ = handle.update(cx, |_, sheet, _| sheet.remove_window());
                });
            }
            cx.update(|cx| {
                let _ = host.update(cx, |s, w, cx| {
                    if s.sync.epoch == epoch && s.modal.as_ref() == Some(&modal) {
                        s.sync_unavailable(w, cx);
                    }
                });
            });
        })
        .detach();
    }
}

#[::core::prelude::v1::test]
fn review_sheet_uses_the_available_display_between_minimum_and_ideal() {
    let ideal = size(px(900.), px(530.));
    assert_eq!(review_size(None), ideal);
    assert_eq!(review_size(Some(size(px(1800.), px(1000.)))), ideal);
    assert_eq!(
        review_size(Some(size(px(650.), px(500.)))),
        size(px(618.), px(420.))
    );
    assert_eq!(
        review_size(Some(size(px(550.), px(400.)))),
        size(px(530.), px(340.))
    );
}
