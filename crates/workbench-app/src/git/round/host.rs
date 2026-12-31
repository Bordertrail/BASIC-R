use super::*;
use ghostty_host::titles::{self, ClosePrompt, SheetAction};

pub(super) struct Presentation {
    owner: WindowHandle<Workbench>,
    handle: WindowHandle<RoundHost>,
    pub(super) view: Pane,
    pub(super) errors: [selectable::Label; 2],
}
struct RoundHost {
    parent: isize,
    owner: WeakEntity<Workbench>,
    focus: FocusHandle,
    #[cfg(debug_assertions)]
    empty_render: Option<u64>,
}

impl Render for RoundHost {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base = fonts::apply(
            div()
                .size_full()
                .font_family(".SystemUIFont")
                .text_size(px(13.))
                .line_height(px(fonts::interface_height(cx)))
                .text_color(theme::foreground(INK))
                .bg(theme::surface(PANEL)),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.cancel(w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.cancel(w, cx)));
        let Some(owner) = self.owner.upgrade() else {
            return base;
        };
        if !owner
            .read(cx)
            .round
            .host
            .as_ref()
            .is_some_and(|f| Some(f.handle) == w.window_handle().downcast::<Self>())
        {
            return base;
        }
        #[cfg(debug_assertions)]
        {
            let r = &owner.read(cx).round;
            self.empty_render = (r.compared
                && !r.loading
                && r.error.is_none()
                && r.entries.is_empty()
                && r.baseline.is_some())
            .then_some(r.generation);
        }
        owner.update(cx, |s, cx| base.child(s.round_sheet(w, cx)))
    }
}
impl RoundHost {
    fn cancel(&self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |s, cx| s.act(Op::Escape, w, cx));
    }
}
impl Round {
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
    pub(super) fn close_host(&mut self, cx: &mut App) {
        if let Some(f) = self.host.take() {
            let _ = f.handle.update(cx, |h, w, cx| {
                titles::close_prompt(w, ClosePrompt::Clear);
                h.focus.focus(w, cx);
                crate::sheet::dismiss(h.parent, w, cx);
            });
        }
    }
    pub(super) fn begin_prompt(&mut self, cx: &mut App) -> bool {
        self.confirming = self.host.as_ref().is_some_and(|f| {
            f.handle.update(cx, |_, w, _| {
                titles::begin_destructive_prompt(w, [
                    localized("结束本轮？", "End this round?"),
                    localized("将释放审查基线并保留项目文件现状。", "The review baseline will be released. Your project files stay as they are."),
                    tr("取消"),
                    localized("结束本轮", "End Round"),
                ])
            }).unwrap_or(false)
        });
        self.confirming
    }
    fn clear_prompt(&mut self) {
        self.confirming = false;
        #[cfg(debug_assertions)]
        {
            self.responding = false;
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn answer_prompt(&mut self, accepted: bool, cx: &mut App) -> bool {
        #[cfg(debug_assertions)]
        {
            if !self.confirming || self.responding {
                return false;
            }
            self.responding = self.host.as_ref().is_some_and(|f| {
                f.handle
                    .update(cx, |_, sheet, _| {
                        titles::close_prompt(
                            sheet,
                            if accepted {
                                ClosePrompt::TestClose
                            } else {
                                ClosePrompt::TestCancel
                            },
                        );
                    })
                    .is_ok()
            });
            self.responding
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = (accepted, cx);
            false
        }
    }
    #[cfg(debug_assertions)]
    pub(in crate::git) fn empty_waiting(&self, cx: &mut App) -> bool {
        self.host.as_ref().is_none_or(|f| {
            f.handle
                .update(cx, |h, w, cx| {
                    let waiting = h.empty_render != Some(self.generation) || f.errors[0].visible();
                    if waiting {
                        crate::request_fixture_frame(w, cx);
                    }
                    waiting
                })
                .unwrap_or(true)
        })
    }
    #[cfg(debug_assertions)]
    pub(in crate::git) fn fixture_waiting(&self, error: Option<usize>, cx: &mut App) -> bool {
        let Some(host) = &self.host else {
            return true;
        };
        if !self.loading
            && error.map_or_else(
                || self.detail.is_some() && host.view.fixture_attached(),
                |i| host.errors[i].visible(),
            )
        {
            return false;
        }
        let _ = host
            .handle
            .update(cx, |_, w, cx| crate::request_fixture_frame(w, cx));
        true
    }
    #[cfg(debug_assertions)]
    pub(in crate::git) fn probe_attachment(&self, parent: &Window, cx: &mut App) -> bool {
        self.host.as_ref().is_some_and(|f| {
            f.handle
                .update(cx, |h, w, _| {
                    let size = w.viewport_size();
                    let attached = titles::config_sheet(w, h.parent, SheetAction::Attached)
                        && titles::parent(parent) == Some(h.parent)
                        && titles::parent(w).is_some_and(|id| id != h.parent);
                    let visible = f.view.fixture_attached();
                    let text = f.view.text();
                    eprintln!(
                        "Round review sheet size={size:?} attached={attached} visible={visible}"
                    );
                    attached
                        && visible
                        && size.width >= px(750.)
                        && size.height >= px(400.)
                        && self
                            .detail
                            .as_ref()
                            .is_some_and(|detail| text.as_deref() == Some(detail.diff.as_str()))
                })
                .unwrap_or(false)
        })
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(crate) fn capture_round(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(f) = &self.round.host {
            let _ = f.handle.update(cx, |_, w, cx| {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            });
        }
    }
    pub(crate) fn route_round(&self, op: Op, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(child) = w.window_handle().downcast::<RoundHost>() else {
            return false;
        };
        let Some(f) = self.round.host.as_ref().filter(|f| f.handle == child) else {
            return true;
        };
        let owner = f.owner;
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if s.modal == Some(Modal::Round)
                    && s.round.host.as_ref().is_some_and(|f| f.handle == child)
                {
                    s.act(op, w, cx);
                }
            });
        });
        true
    }
    fn round_unavailable(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.notice = localized("无法打开轮次审查窗口。", "Could not open Round Review.").into();
        self.round.clear_prompt();
        self.close_round(w, cx);
    }
    pub(crate) fn poll_round(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &self.round.host else { return };
        let outside = titles::sheet_outside(w, false) == 1;
        let status = f
            .handle
            .update(cx, |h, sheet, _| {
                if titles::config_sheet(sheet, h.parent, SheetAction::Finished) {
                    return None;
                }
                let mut response = None;
                if self.round.confirming {
                    response = titles::close_prompt(sheet, ClosePrompt::Poll);
                    if response.is_some() {
                        titles::close_prompt(sheet, ClosePrompt::Clear);
                    }
                }
                Some(response)
            })
            .ok()
            .flatten();
        let Some(response) = status else {
            return self.round_unavailable(w, cx);
        };
        if self.round.confirming {
            if let Some(confirmed) = response {
                self.round.clear_prompt();
                if confirmed {
                    self.round.reset();
                    self.round.baseline = None;
                }
                cx.notify();
            }
        } else if outside {
            self.close_round(w, cx);
        } else if let Some(i) = f.view.take_link()
            && let Some(&line) = self.round.links.get(i)
        {
            self.round_action(RoundOp::Open(line), w, cx)
        }
    }
    // As with SwiftUI's onDismiss, wait for the sheet to finish before
    // moving focus to the source or presenting a save prompt in its parent.
    pub(super) fn open_after_round(
        &mut self,
        location: workbench_services::tasks::Location,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = &self.round.host else { return };
        let handle = f.handle;
        self.close_round(w, cx);
        let generation = self.round.generation;
        self.round.loading = true;
        cx.spawn_in(w, async move |this, cx| {
            for _ in 0..90 {
                if cx
                    .update(|_, cx| {
                        handle
                            .update(cx, |h, child, _| {
                                titles::config_sheet(child, h.parent, SheetAction::Finished)
                            })
                            .unwrap_or(true)
                    })
                    .unwrap_or(true)
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                if s.round.generation != generation {
                    return;
                }
                s.round.loading = false;
                if s.modal.is_none() {
                    s.select_workspace_pane(false, w, cx);
                    s.open_hit(workbench_services::search::Hit::diagnostic(location), w, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn open_round_host(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = titles::parent(w) else {
            return self.round_unavailable(w, cx);
        };
        let host = w.window_handle().downcast::<Workbench>().unwrap();
        let generation = self.round.generation;
        self.round.loading = true;
        let owner = cx.entity();
        let dims = w.display(cx).map(|d| d.visible_bounds().size);
        let width = px(750.);
        let height = dims.map_or(px(560.), |s| (s.height - px(80.)).clamp(px(400.), px(560.)));
        let bounds = crate::sheet::centered(size(width, height), cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(750.), px(400.))),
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
                    RoundHost {
                        parent,
                        owner: owner.downgrade(),
                        focus,
                        #[cfg(debug_assertions)]
                        empty_render: None,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            if let Ok(handle) = pending.await {
                for _ in 0..90 {
                    let status = cx.update(|cx| {
                        host.update(cx, |s, w, cx| {
                            if s.round.generation != generation || s.modal != Some(Modal::Round) {
                                return None;
                            }
                            let form = handle
                                .update(cx, |_, sheet, cx| {
                                    if !titles::config_sheet(sheet, parent, SheetAction::Begin) {
                                        return None;
                                    }
                                    let view = s.engine.pane(Kind::Source, sheet, cx);
                                    view.inherit_editor_face(&s.source);
                                    view.diff_style();
                                    view.set_editable(false);
                                    view.view.reserve_action::<Escape>();
                                    view.view.reserve_action::<CloseWindow>();
                                    Some(Presentation {
                                        owner: host,
                                        handle,
                                        view,
                                        errors: Default::default(),
                                    })
                                })
                                .ok()
                                .flatten();
                            let Some(form) = form else { return Some(false) };
                            s.round.host = Some(form);
                            s.round.loading = false;
                            if s.round.baseline.is_some() {
                                s.round_action(RoundOp::Compare, w, cx);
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
                    if s.round.generation == generation && s.modal == Some(Modal::Round) {
                        s.round_unavailable(w, cx);
                    }
                });
            });
        })
        .detach();
    }
}
