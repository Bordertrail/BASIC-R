//! AppKit owns attachment and dismissal. Each GPUI child exclusively owns
//! its native controls. The originating workbench owns the draft and commit.
use super::*;
#[cfg(debug_assertions)]
#[path = "probe.rs"]
mod probe;
use ghostty_host::titles::{self, SheetAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    Colors,
    Fonts,
    Background,
    Custom,
}

impl Section {
    fn initial(self) -> Size<Pixels> {
        let (w, h) = match self {
            Self::Colors => (490., 294.),
            Self::Fonts => (535., 240.),
            Self::Background => (240., 114.),
            Self::Custom => (310., 133.),
        };
        size(px(w), px(h))
    }
}

#[derive(Default)]
pub(super) struct Sheets {
    pub(super) epoch: u64,
    outer: Option<Presentation>,
    custom: Option<Presentation>,
    original: Option<Box<(Pane, [Pane; 2])>>,
}

#[derive(Clone, Copy)]
struct Presentation {
    child: WindowHandle<StyleWindow>,
    owner: WindowHandle<Workbench>,
}
struct StyleWindow {
    parent: isize,
    owner: WeakEntity<Workbench>,
    section: Section,
    focus: FocusHandle,
}
impl StyleWindow {
    fn dispatch(&self, op: Op, w: &Window, cx: &mut App) {
        let _ = self.owner.update(cx, |s, cx| s.route_appearance(op, w, cx));
    }
}
impl Render for StyleWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = self.section;
        let base = fonts::apply(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .text_size(px(13.))
                .line_height(px(fonts::interface_height(cx)))
                .text_color(theme::foreground(INK))
                .bg(sheet_fill()),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.dispatch(Op::Escape, w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.dispatch(Op::Escape, w, cx)))
        .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
            if e.keystroke.key == "enter"
                && s.focus.is_focused(w)
                && !e.is_held
                && e.keystroke.modifiers == Modifiers::default()
            {
                s.dispatch(Op::Confirm, w, cx)
            }
        }));
        let Some(owner) = self.owner.upgrade() else {
            return base;
        };
        if !owner.read(cx).settings.sheets.owns(section, w) {
            return base;
        }
        let content = owner.update(cx, |s, cx| match section {
            Section::Colors => s.colors_sheet(cx),
            Section::Fonts => s.font_sheet(cx),
            Section::Background | Section::Custom => {
                s.background_sheet(section == Section::Custom, cx)
            }
        });
        // The sample, custom interface font, and inline errors affect height.
        // Measure the real non-shrinking card with its configured text metrics.
        base.on_children_prepainted(move |frames, w, cx| {
            let Some(frame) = frames.first() else {
                return;
            };
            let mut wanted = frame.size;
            wanted.height = wanted.height.ceil();
            if wanted.height > px(0.) && (wanted.height - w.viewport_size().height).abs() >= px(1.)
            {
                w.defer(cx, move |w, _| w.resize(wanted));
            }
        })
        .child(content.flex_none())
    }
}

impl Sheets {
    fn for_section(&self, section: Section) -> Option<Presentation> {
        if section == Section::Custom {
            self.custom
        } else {
            self.outer
        }
    }
    fn owns(&self, section: Section, w: &Window) -> bool {
        self.for_section(section)
            .is_some_and(|p| Some(p.child) == w.window_handle().downcast())
    }
    fn front(&self) -> Option<Presentation> {
        self.custom.or(self.outer)
    }
    fn dismiss(&mut self, custom: bool, cx: &mut App) {
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(p) = if custom {
            self.custom.take()
        } else {
            self.outer.take()
        } {
            let _ = p.child.update(cx, |s, w, cx| {
                s.focus.focus(w, cx);
                crate::sheet::dismiss(s.parent, w, cx);
            });
        }
    }
}
impl Workbench {
    pub(crate) fn route_appearance(&self, op: Op, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(child) = w.window_handle().downcast::<StyleWindow>() else {
            return false;
        };
        let Some(p) = self.settings.sheets.front().filter(|p| p.child == child) else {
            return true;
        };
        cx.defer(move |cx| {
            let _ = p.owner.update(cx, |s, w, cx| {
                if s.settings.sheets.front().is_some_and(|h| h.child == child) {
                    s.act(op, w, cx);
                }
            });
        });
        true
    }
    pub(crate) fn end_appearance_form(&mut self, custom: bool, cx: &mut App) {
        let state = &mut self.settings;
        state.menu = None;
        if let Some(saved) = state.sheets.original.take() {
            (state.input, state.wells) = *saved;
        }
        state.sheets.dismiss(custom, cx);
    }
    fn appearance_failed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.notice = tr("无法打开外观设置窗口").to_owned();
        if self.background.custom {
            self.close_background(w, cx);
        } else if self.modal == Some(Modal::FileColors) {
            self.close_colors(w, cx);
        } else if self.modal == Some(Modal::Fonts) {
            self.close_fonts(w, cx);
        } else {
            self.close_background(w, cx);
        }
        cx.notify();
    }
    pub(crate) fn open_appearance_form(
        &mut self,
        section: Section,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let outer = self.settings.sheets.outer;
        if section == Section::Custom && outer.is_none() && !self.background.direct {
            // The outer background sheet is still opening.
            return;
        }
        let Some(root) = titles::parent(w) else {
            return self.appearance_failed(w, cx);
        };
        let owner = cx.entity();
        let host = w.window_handle().downcast::<Workbench>().unwrap();
        let parent_window = outer.map_or(host.into(), |p| p.child.into());
        let parent = if section == Section::Custom && !self.background.direct {
            let id = outer.and_then(|p| {
                p.child
                    .update(cx, |_, v, _| titles::parent(v))
                    .ok()
                    .flatten()
            });
            let Some(id) = id else {
                return self.appearance_failed(w, cx);
            };
            id
        } else {
            root
        };
        let bounds = crate::sheet::centered(section.initial(), cx);
        self.settings.sheets.epoch = self.settings.sheets.epoch.wrapping_add(1);
        let epoch = self.settings.sheets.epoch;
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                show: false,
                focus: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |child, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(child, cx);
                    crate::sheet::bind_to_parent(parent_window, parent, child, cx);
                    cx.observe(&owner, |_, _, cx| cx.notify()).detach();
                    StyleWindow {
                        parent,
                        owner: owner.downgrade(),
                        section,
                        focus,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            if let Ok(handle) = opening.await {
                // A previously dismissed sheet may still have an end animation.
                for _ in 0..90 {
                    let opened = cx.update(|cx| {
                        host.update(cx, |s, w, cx| {
                            if s.settings.sheets.epoch != epoch {
                                return None;
                            }
                            let attached = handle
                                .update(cx, |_, sheet, cx| {
                                    if !titles::config_sheet(sheet, parent, SheetAction::Begin) {
                                        return false;
                                    }
                                    if matches!(section, Section::Colors | Section::Custom) {
                                        s.mount_style_controls(section, sheet, cx);
                                    }
                                    cx.notify();
                                    true
                                })
                                .unwrap_or(false);
                            if !attached {
                                return Some(false);
                            }
                            let presentation = Presentation {
                                child: handle,
                                owner: host,
                            };
                            if section == Section::Custom {
                                s.settings.sheets.custom = Some(presentation);
                            } else {
                                s.settings.sheets.outer = Some(presentation);
                                if section == Section::Background && s.background.custom {
                                    s.open_appearance_form(Section::Custom, w, cx);
                                }
                            }
                            cx.notify();
                            Some(true)
                        })
                        .ok()
                        .flatten()
                    });
                    match opened {
                        Some(true) => return,
                        None => break,
                        Some(false) => {}
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                }
                cx.update(|cx| {
                    let _ = handle.update(cx, |_, w, _| w.remove_window());
                });
            }
            cx.update(|cx| {
                let _ = host.update(cx, |s, w, cx| {
                    if s.settings.sheets.epoch == epoch {
                        s.appearance_failed(w, cx);
                    }
                });
            });
        })
        .detach();
    }

    fn mount_style_controls(&mut self, section: Section, child: &mut Window, cx: &mut App) {
        let state = &mut self.settings;
        let input = self.engine.pane(Kind::Query, child, cx);
        input.view.reserve_action::<CloseWindow>();
        let wells = std::array::from_fn(|_| self.engine.pane(Kind::Color, child, cx));
        let text = state.input.query().map(|(s, _)| s).unwrap_or_default();
        if section == Section::Colors {
            input.set_query(".ext", Some(&text));
            input.query_help(tr("输入一个扩展名，例如 .md"));
        } else {
            input.set_query("#1E1E2E", Some(&text));
            input.query_hex(tr("十六进制色值"));
        }
        for (new, old) in wells.iter().zip(&state.wells) {
            new.set_color(Some(old.color()));
        }
        input.appearance_field(section == Section::Custom);
        input.view.focus_handle(cx).focus(child, cx);
        state.sheets.original = Some(Box::new((
            std::mem::replace(&mut state.input, input),
            std::mem::replace(&mut state.wells, wells),
        )));
    }

    pub(crate) fn poll_appearance(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.poll_style_picker(w, cx) {
            return;
        }
        let sheets = &self.settings.sheets;
        let Some(outer) = sheets.outer else {
            // Reopened Shell tabs expose the background menu directly.
            if self.background.direct
                && let Some(custom) = sheets.custom
            {
                if titles::sheet_outside(w, false) == 1 || custom.finished(cx) {
                    self.act(Op::Escape, w, cx);
                } else {
                    self.poll_background(w, cx);
                }
            }
            return;
        };
        let mut outside = titles::sheet_outside(w, false) == 1;
        if self.background.custom {
            let Some(nested) = sheets.custom else {
                return;
            };
            outside |= outer
                .child
                .update(cx, |_, v, _| titles::sheet_outside(v, false) == 1)
                .unwrap_or(true);
            outside |= nested.finished(cx);
        } else {
            outside |= outer.finished(cx);
        }
        if outside {
            self.act(Op::Escape, w, cx);
        } else if self.modal == Some(Modal::FileColors) {
            self.poll_colors(w, cx);
        } else if self.modal == Some(Modal::Background) {
            self.poll_background(w, cx);
        }
    }

    #[cfg(debug_assertions)]
    pub(crate) fn style_ready(&self, cx: &mut App) -> bool {
        let Some(p) = self.settings.sheets.front() else {
            return false;
        };
        p.child
            .update(cx, |s, w, cx| {
                let attached = titles::config_sheet(w, s.parent, SheetAction::Attached);
                let controls = match s.section {
                    Section::Colors => {
                        self.settings.input.fixture_attached()
                            && self.settings.wells.iter().all(Pane::fixture_attached)
                    }
                    Section::Custom => {
                        self.settings.input.fixture_attached()
                            && self.settings.wells[0].fixture_attached()
                    }
                    _ => true,
                };
                let ready = attached
                    && controls
                    && (s.section == Section::Custom) == self.background.custom;
                if !ready {
                    crate::request_fixture_frame(w, cx);
                }
                ready
            })
            .unwrap_or(false)
    }
    #[cfg(debug_assertions)]
    pub(crate) fn capture_style(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(p) = self.settings.sheets.front() {
            let _ = p.child.update(cx, |s, w, cx| {
                let size = w.viewport_size();
                let attached = titles::config_sheet(w, s.parent, SheetAction::Attached);
                eprintln!(
                    "Appearance sheet {:?} size={size:?} attached={attached}",
                    s.section
                );
                assert!(attached);
                assert!((size.width - s.section.initial().width).abs() <= px(1.));
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            });
        }
    }
}
impl Presentation {
    fn finished(&self, cx: &mut App) -> bool {
        self.child
            .update(cx, |s, w, _| {
                titles::config_sheet(w, s.parent, SheetAction::Finished)
            })
            .unwrap_or(true)
    }
}
