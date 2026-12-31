use super::*;
use ghostty_host::titles::{self, SheetAction};

fn minimum() -> Size<Pixels> {
    size(px(530.), px(325.))
}

fn history_size(available: Option<Size<Pixels>>) -> Size<Pixels> {
    let min = minimum();
    let ideal = size(px(900.), px(535.));
    available.map_or(ideal, |screen| {
        size(
            (screen.width - px(32.)).clamp(min.width, ideal.width),
            (screen.height - px(80.)).clamp(min.height, ideal.height),
        )
    })
}

// Neither native view can move between the document window and its sheet.
// Keep the search field and read-only diff tied to this presentation.
pub(super) struct Presentation {
    owner: WindowHandle<Workbench>,
    pub(super) handle: WindowHandle<HistoryHost>,
    pub(super) input: Pane,
    pub(super) view: Pane,
    pub(super) metadata: selectable::Label,
    pub(super) history_error: selectable::Label,
    pub(super) diff_error: selectable::Label,
    pub(super) focus: FocusHandle,
}
pub(super) struct HistoryHost {
    pub(super) parent: isize,
    owner: WeakEntity<Workbench>,
    focus: FocusHandle,
}

impl Render for HistoryHost {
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
        if !owner.read(cx).file_git.owns(w) {
            return base;
        }
        owner.update(cx, |s, cx| {
            base.child(s.file_history_sheet(w, cx).track_focus(&self.focus))
        })
    }
}
impl HistoryHost {
    fn cancel(&self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |s, cx| s.act(Op::Escape, w, cx));
    }
}
impl FileTools {
    pub(super) fn owns(&self, w: &Window) -> bool {
        self.host
            .as_ref()
            .is_some_and(|f| Some(f.handle) == w.window_handle().downcast::<HistoryHost>())
    }
    pub(super) fn list_focused(&self, w: &Window) -> bool {
        self.owns(w) && self.host.as_ref().is_some_and(|f| f.focus.is_focused(w))
    }
    pub(super) fn focus_list(&self, w: &mut Window, cx: &mut App) {
        if let Some(f) = self.host.as_ref().filter(|_| self.owns(w)) {
            f.focus.focus(w, cx)
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn ready(&self, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |h, w, _| {
                    titles::config_sheet(w, h.parent, SheetAction::Attached)
                })
                .unwrap_or(false)
        })
    }
    pub(super) fn dismissed(&self, w: &Window, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            titles::sheet_outside(w, false) == 1
                || f.handle
                    .update(cx, |h, sheet, _| {
                        titles::config_sheet(sheet, h.parent, SheetAction::Finished)
                    })
                    .unwrap_or(true)
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn split_rendered(&self, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |h, w, cx| {
                    titles::config_sheet(w, h.parent, SheetAction::Attached)
                        && self.dividers.rendered(w, cx)
                })
                .unwrap_or(false)
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn probe_split(&self, step: u32, parent: &Window, cx: &mut App) -> bool {
        cfg!(debug_assertions)
            && self.host.as_ref().is_some_and(|f| {
                f.handle
                    .update(cx, |h, child, cx| {
                        titles::parent(parent) == Some(h.parent)
                            && titles::config_sheet(child, h.parent, SheetAction::Attached)
                            && self.dividers.probe(327 + step - 426, child, cx)
                    })
                    .unwrap_or(false)
            })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn probe_key(&self, key: &'static str, repeats: usize, cx: &mut App) -> bool {
        cfg!(debug_assertions)
            && self.host.as_ref().is_some_and(|f| {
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
    #[cfg(debug_assertions)]
    pub(crate) fn probe_query(&self, query: &str) {
        if cfg!(debug_assertions)
            && let Some(f) = &self.host
        {
            f.input.set_query(tr("搜索文件历史"), Some(query));
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn probe_text(&self) -> Option<String> {
        self.host.as_ref()?.view.text()
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(crate) fn capture_file_history(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(f) = &self.file_git.host {
            let _ = f.handle.update(cx, |_, w, cx| {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            });
        }
    }
    // Dismiss through the owning workbench, ignoring queued events from a
    // retired window if another history request has already been presented.
    pub(crate) fn route_file_history(&self, op: Op, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(child) = w.window_handle().downcast::<HistoryHost>() else {
            return false;
        };
        let Some(f) = self.file_git.host.as_ref().filter(|f| f.handle == child) else {
            return true;
        };
        let owner = f.owner;
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if s.modal == Some(Modal::FileHistory)
                    && s.file_git.host.as_ref().is_some_and(|f| f.handle == child)
                {
                    s.act(op, w, cx);
                }
            });
        });
        true
    }
    pub(crate) fn close_file_history(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let f = &mut self.file_git;
        f.cancel_read();
        f.entries.clear();
        f.query.clear();
        if let Some(host) = f.host.take() {
            let _ = host.handle.update(cx, |h, sheet, cx| {
                h.focus.focus(sheet, cx);
                crate::sheet::dismiss(h.parent, sheet, cx);
            });
        }
        self.modal = None;
        if let Some(previous) = self.previous.take() {
            previous.focus(w, cx);
        }
        cx.notify()
    }
    fn history_unavailable(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.notice = localized("无法打开文件历史窗口。", "Could not open file history.").into();
        self.close_file_history(w, cx);
    }
    pub(super) fn open_history_host(
        &mut self,
        focused: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = titles::parent(w) else {
            return self.history_unavailable(w, cx);
        };
        let owner = cx.entity();
        let host = w.window_handle().downcast::<Workbench>().unwrap();
        let generation = self.file_git.generation;
        self.file_git.loading = true;
        let dims = w.display(cx).map(|d| d.visible_bounds().size);
        let bounds = crate::sheet::centered(history_size(dims), cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(minimum()),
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
                    HistoryHost {
                        parent,
                        owner: owner.downgrade(),
                        focus,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            if let Ok(handle) = pending.await {
                // The preceding native sheet may still be animating away.
                for _ in 0..90 {
                    let status = cx.update(|cx| {
                        host.update(cx, |s, _, cx| {
                            if s.file_git.generation != generation
                                || s.modal != Some(Modal::FileHistory)
                            {
                                return None;
                            }
                            let presentation = handle
                                .update(cx, |h, sheet, cx| {
                                    if !titles::config_sheet(sheet, parent, SheetAction::Begin) {
                                        return None;
                                    }
                                    let input = s.engine.pane(Kind::Query, sheet, cx);
                                    input.set_query(tr("搜索文件历史"), Some(""));
                                    input.view.reserve_action::<CloseWindow>();
                                    let view = s.engine.pane(Kind::Source, sheet, cx);
                                    view.inherit_editor_face(&s.source);
                                    view.diff_style();
                                    view.set_editable(false);
                                    view.view.reserve_action::<Escape>();
                                    view.view.reserve_action::<CloseWindow>();
                                    Some(Presentation {
                                        owner: host,
                                        handle,
                                        input,
                                        view,
                                        metadata: Default::default(),
                                        history_error: Default::default(),
                                        diff_error: Default::default(),
                                        focus: h.focus.clone(),
                                    })
                                })
                                .ok()
                                .flatten();
                            let Some(presentation) = presentation else {
                                return Some(false);
                            };
                            s.file_git.host = Some(presentation);
                            s.file_git.loading = false;
                            s.read_file_history(focused, cx);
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
                    if s.file_git.generation == generation && s.modal == Some(Modal::FileHistory) {
                        s.history_unavailable(w, cx);
                    }
                });
            });
        })
        .detach();
    }
}

#[::core::prelude::v1::test]
fn history_sheet_matches_regular_and_compact_displays() {
    assert_eq!(history_size(None), size(px(900.), px(535.)));
    assert_eq!(
        history_size(Some(size(px(1600.), px(900.)))),
        size(px(900.), px(535.))
    );
    assert_eq!(
        history_size(Some(size(px(665.), px(511.)))),
        size(px(633.), px(431.))
    );
    assert_eq!(
        history_size(Some(size(px(560.), px(400.)))),
        size(px(530.), px(325.))
    );
}
