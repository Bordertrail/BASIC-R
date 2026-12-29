use super::*;
use ghostty_host::titles::{self, SheetAction};

pub(super) struct ContextSheet {
    owner: WindowHandle<Workbench>,
    // Rendering must not subscribe this window to the Workbench entity.
    // GPUI uses that entity's owning window when finishing asynchronous I/O.
    items: Vec<Item>,
    selected: usize,
    project_primary: bool,
    insertion_error: Option<&'static str>,
    error_color: Rgba,
    input: Option<std::rc::Rc<Pane>>,
    parent: isize,
    epoch: u64,
    focus: FocusHandle,
    review: Pane,
    showing: Option<Item>,
    height: f32,
}
impl Workbench {
    pub(crate) fn show_basket(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = titles::parent(w) else {
            self.basket_error(w, cx);
            return;
        };
        #[cfg(debug_assertions)]
        if self.mode == Mode::Files {
            eprintln!("Basket creating parent={parent}");
        }
        let owner = w.window_handle().downcast::<Workbench>().unwrap();
        self.basket.epoch += 1;
        let epoch = self.basket.epoch;
        let project_primary = self.draft_redirected();
        let error_color = self.git_removed();
        let engine = self.engine.clone();

        let minimum = size(px(710.), px(380.));
        let available = w.display(cx).map(|screen| screen.visible_bounds().size);
        let dimensions = crate::sheet::fit(size(minimum.width, px(520.)), minimum, available);
        let bounds = crate::sheet::centered(dimensions, cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                show: false,
                focus: false,
                is_minimizable: false,
                is_resizable: true,
                window_min_size: Some(minimum),
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);

                    crate::sheet::bind_to_parent(owner.into(), parent, w, cx);
                    let review = engine.pane(Kind::Source, w, cx);
                    review.set_editable(false);
                    review.diff_style();
                    review.view.reserve_action::<Escape>();
                    review.view.reserve_action::<CloseWindow>();
                    ContextSheet {
                        owner,
                        items: vec![],
                        selected: 0,
                        project_primary,
                        insertion_error: None,
                        error_color,
                        input: None,
                        parent,
                        epoch,
                        focus,
                        review,
                        showing: None,
                        height: fonts::interface_height(cx),
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let result = pending.await;
            #[cfg(debug_assertions)]
            if let Err(error) = &result {
                eprintln!("Basket open {error}");
            }
            cx.update(|cx| {
                let Ok(handle) = result else {
                    let _ = owner.update(cx, |s, w, cx| {
                        if s.basket.epoch == epoch {
                            s.basket_error(w, cx);
                        }
                    });
                    return;
                };
                let _ = handle.update(cx, |view, sheet, cx| {
                    let attached = owner
                        .update(cx, |s, w, cx| {
                            if s.basket.epoch != epoch || s.modal != Some(Modal::Basket) {
                                return false;
                            }
                            let input = s.engine.pane(Kind::Query, sheet, cx);
                            input.view.reserve_action::<CloseWindow>();
                            input.set_query(tr("给 Codex 的需求（可选）"), Some(&s.basket.request));
                            input.basket_field();
                            if !titles::config_sheet(sheet, parent, SheetAction::Begin) {
                                s.basket_error(w, cx);
                                return false;
                            }
                            s.basket.input = Some(std::rc::Rc::new(input));
                            view.review.inherit_editor_face(&s.source);
                            view.input = s.basket.input.clone();
                            view.sync(&s.basket);
                            s.basket.sheet = Some(handle);
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    cx.notify();
                    if !attached {
                        sheet.remove_window();
                    } else if let Some(input) = &view.input {
                        input.view.focus_handle(cx).focus(sheet, cx);
                    }
                });
            });
        })
        .detach();
    }
    fn basket_error(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal != Some(Modal::Basket) {
            return;
        }
        self.act(Op::Escape, w, cx);
        self.browser.error = Some(tr("无法打开 Codex 上下文篮子。").into());
        cx.notify();
    }
    pub(crate) fn close_basket(&mut self, cx: &mut App) {
        self.basket.epoch += 1;
        if let Some(input) = self.basket.input.take()
            && let Some((request, _)) = input.query()
        {
            self.basket.request = request;
        }
        if let Some(handle) = self.basket.sheet.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |s, w, cx| s.dismiss(w, cx));
            });
        }
    }
    pub(crate) fn poll_basket(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let outside = titles::sheet_outside(w, false) == 1;
        let Some(handle) = self.basket.sheet else {
            return;
        };
        let Some(input) = &self.basket.input else {
            return;
        };
        // AppKit already bounds the text container to three lines at the
        // actual interface size. An extra pixel cap cuts off large fonts.
        let height = input.field_height().max(fonts::interface_height(cx));
        let ended = handle
            .update(cx, |s, w, cx| {
                if s.sync(&self.basket) || s.height != height {
                    s.height = height;
                    cx.notify();
                }
                titles::config_sheet(w, s.parent, SheetAction::Finished)
            })
            .unwrap_or(true);
        if ended {
            self.basket_error(w, cx);
            return;
        }
        let mut escape = outside;
        if let Some((request, cmd)) = input.query() {
            self.basket.request = request;
            escape |= cmd == 3;
        }
        if escape {
            self.act(Op::Escape, w, cx);
        }
    }
}
#[derive(Clone, Copy)]
enum Action {
    Close,
    Clear,
    Insert,
    Select(usize),
    Remove(usize),
}
impl ContextSheet {
    fn sync(&mut self, b: &Basket) -> bool {
        if self.selected == b.selected
            && self.items == b.items.0
            && self.insertion_error == b.insertion_error
        {
            return false;
        }
        self.items.clone_from(&b.items.0);
        self.selected = b.selected;
        self.insertion_error = b.insertion_error;
        true
    }
    fn act(&self, action: Action, cx: &mut App) {
        let epoch = self.epoch;
        let owner = self.owner;
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if s.modal != Some(Modal::Basket) || s.basket.epoch != epoch {
                    return;
                }
                match action {
                    Action::Close => s.act(Op::Escape, w, cx),
                    Action::Clear => s.act(Op::ClearBasket, w, cx),
                    Action::Insert => s.act(Op::Insert, w, cx),
                    Action::Select(i) => {
                        if i < s.basket.items.len() {
                            s.basket.selected = i;
                        }
                    }
                    Action::Remove(i) => s.basket.remove(i),
                }
                cx.notify();
            });
        });
    }
    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        crate::sheet::dismiss(self.parent, w, cx);
    }
    fn button(
        label: &'static str,
        action: Action,
        enabled: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .control_id(label)
            .role(Role::Button)
            .aria_label(tr(label))
            .flex_none()
            .child(tr(label))
            .when(!enabled, |d| d.opacity(0.45))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|d| d.opacity(0.74))
                    .on_click(cx.listener(move |s, _, _, cx| s.act(action, cx)))
            })
    }
}
impl Render for ContextSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = fonts::apply(
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(theme::surface(PANEL))
                .font_family(".SystemUIFont")
                .text_size(px(13.))
                .line_height(px(fonts::interface_height(cx)))
                .text_color(theme::foreground(INK)),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, _, cx| s.act(Action::Close, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, _, cx| s.act(Action::Close, cx)));
        let Some(input) = &self.input else {
            return panel;
        };
        let items = &self.items;
        let selected = items.get(self.selected);
        if self.showing.as_ref() != selected {
            if let Some(item) = selected {
                let text = if item.excerpt.is_empty() {
                    item.title.clone()
                } else {
                    format!("{}\n\n{}", item.title, item.excerpt)
                };
                if item.kind == "Diff" {
                    git::Git::display_in(&self.review, &text);
                } else {
                    self.review.load(&text.replace('\0', "�"));
                    self.review.highlight(&[]);
                }
                self.review.restore_position(0, 0, 0.);
            } else {
                self.review.load("");
            }
            self.showing = selected.cloned();
        }
        let rule = theme::rule();
        let muted = theme::foreground(DIM);
        let mut list = div()
            .id("basket-items")
            .flex_none()
            .w(px(270.))
            .h_full()
            .overflow_y_scroll()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(3.));
        for (i, item) in items.iter().enumerate() {
            let kind = match item.kind {
                "Code" => "代码",
                "File" => "文件",
                "Task error" => "任务报错",
                _ => "差异",
            };
            list = list.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .p(px(5.))
                    .gap(px(5.))
                    .when(self.selected == i, |d| {
                        d.bg(rgba(if chrome::dark() {
                            0xffffff1f
                        } else {
                            0x0000001f
                        }))
                    })
                    .child(
                        div()
                            .control_row("select-context", i)
                            .role(Role::Button)
                            .aria_label(format!("{} {}", tr(kind), item.title))
                            .aria_selected(self.selected == i)
                            .tooltip(finder::path_help(item.title.clone()))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .cursor_pointer()
                            .child(div().flex_none().text_color(muted).child(tr(kind)))
                            .child(
                                div()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .child(item.title.clone()),
                            )
                            .on_click(cx.listener(move |s, _, _, cx| s.act(Action::Select(i), cx))),
                    )
                    .child(
                        div()
                            .control_row("remove-context", i)
                            .role(Role::Button)
                            .aria_label(tr("移除"))
                            .tooltip(finder::help("移除"))
                            .cursor_pointer()
                            .child(chrome::icon("xmark", chrome::muted(), 10))
                            .on_click(cx.listener(move |s, _, _, cx| s.act(Action::Remove(i), cx))),
                    ),
            );
        }
        panel
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .p(px(10.))
                    .flex_none()
                    .border_b_1()
                    .border_color(rule)
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(tr("Codex 上下文篮子")),
                    )
                    .child(
                        div()
                            .text_color(muted)
                            .child(format!("{}/{LIMIT}", items.len())),
                    )
                    .child(div().flex_1())
                    .child(Self::button(
                        "清空篮子",
                        Action::Clear,
                        !items.is_empty(),
                        cx,
                    ))
                    .child(Self::button("关闭", Action::Close, true, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(items.is_empty(), |d| {
                        d.items_center()
                            .justify_center()
                            .text_color(muted)
                            .child(tr(
                                "从文件面板添加文件或代码，从 Git 添加差异，或从任务面板添加报错。",
                            ))
                    })
                    .when(!items.is_empty(), |d| {
                        d.child(list)
                            .child(div().w(px(1.)).h_full().bg(rule))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(self.review.view.clone()),
                            )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .p(px(10.))
                    .border_t_1()
                    .border_color(rule)
                    .child(div().h(px(self.height)).child(input.view.clone()))
                    .when(self.insertion_error.is_some(), |d| {
                        d.child(
                            div()
                                .text_color(self.error_color)
                                .child(self.insertion_error.unwrap_or_default()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(div().flex_1().text_color(muted).child(tr(
                                if self.project_primary {
                                    "将填入项目主 Codex 标签。请在终端中检查后自行发送。"
                                } else {
                                    "在 Codex 中检查草稿，然后按回车发送。"
                                },
                            )))
                            .child(Self::button(
                                "填入草稿",
                                Action::Insert,
                                !items.is_empty(),
                                cx,
                            )),
                    ),
            )
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn probe_basket(&self, cx: &mut App) {
        self.basket
            .sheet
            .unwrap()
            .update(cx, |s, w, _| {
                assert!(titles::config_sheet(w, s.parent, SheetAction::Attached));
                assert!(s.review.diff_probe());
                assert!(s.review.text().is_some_and(|v| v.ends_with("终端")));
                eprintln!("Basket viewport={:?}", w.viewport_size());
            })
            .unwrap();
    }
}
#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn probe_basket_insert(&self, cx: &mut App) {
        self.basket
            .sheet
            .unwrap()
            .update(cx, |s, w, cx| {
                assert!(titles::config_sheet(w, s.parent, SheetAction::Attached));
                assert!(s.review.diff_probe());
                assert!(s.review.text().is_some_and(|v| v.ends_with("+中文")));
                s.input
                    .as_ref()
                    .unwrap()
                    .set_query("", Some("第二会话草稿84"));
                crate::fixture::control("填入草稿", w, cx);
            })
            .unwrap();
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn basket_frame_pending(&self, step: u32, cx: &mut App) -> bool {
        if self.engine.fixture_pending() {
            return true;
        }
        let Some(count) = (match step {
            9 | 12 | 17 | 23 => Some(1),
            19 | 21 => Some(2),
            25 => Some(0),
            _ => None,
        }) else {
            return false;
        };
        self.basket.sheet.is_none_or(|h| {
            !h.update(cx, |s, w, cx| {
                let ready = titles::config_sheet(w, s.parent, SheetAction::Attached)
                    && s.input.as_ref().is_some_and(|p| p.fixture_attached())
                    && s.items.len() == count
                    && s.insertion_error.is_some() == (step == 12)
                    && s.selected == usize::from(step == 21)
                    && s.showing.as_ref() == s.items.get(s.selected)
                    && (count == 0 || s.review.fixture_attached());
                if !ready {
                    // Showing a new item is committed on the sheet's own
                    // render pass. A redraw of its owner is insufficient.
                    crate::request_fixture_frame(w, cx);
                }
                ready
            })
            .unwrap_or(false)
        })
    }
    pub(crate) fn check_basket(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        const PROMPT: &str = "请检查中文😀\n第二行 e\u{301}\n第三行\n第四行";
        let capture = |s: &Self, name: &'static std::ffi::CStr, cx: &mut App| {
            s.basket
                .sheet
                .unwrap()
                .update(cx, |_, w, cx| {
                    crate::prepare_snapshot(w, cx);
                    s.engine.fixture_window(w, name);
                })
                .unwrap()
        };
        let click = |s: &Self, name, row, cx: &mut App| {
            s.basket
                .sheet
                .unwrap()
                .update(cx, |_, w, cx| crate::fixture::control_at(name, row, w, cx))
                .unwrap();
        };
        match step {
            9 => {
                self.probe_basket(cx);
                capture(self, c"context-selection", cx);
            }
            10 => {
                self.basket
                    .input
                    .as_ref()
                    .unwrap()
                    .set_query("", Some(PROMPT));
                click(self, "填入草稿", None, cx);
            }
            12 => {
                assert!(self.modal == Some(Modal::Basket));
                assert!(
                    self.draft.contains("请检查中文😀")
                        && self.draft.contains("excerpt: \"终端\"")
                        && !self.draft.contains("2. Code")
                        && self.draft_target.is_none()
                );
                capture(self, c"context-refused", cx);
            }
            13 => assert!(titles::fixture_outside(w)),
            15 => {
                assert!(self.modal.is_none());
                self.act(Op::Basket, w, cx);
            }
            17 => {
                self.probe_basket(cx);
                assert_eq!(
                    self.basket.input.as_ref().unwrap().query().unwrap().0,
                    PROMPT
                );
                let path = Path::new("源代码/另一个.txt");
                let text = std::fs::read_to_string(self.session.root.join(path)).unwrap();
                assert!(self.collect_item(Item::file(path, &text, None), cx));
            }
            19 => click(self, "select-context", Some(1), cx),
            21 => {
                let text = self
                    .basket
                    .sheet
                    .unwrap()
                    .update(cx, |s, _, _| s.review.text())
                    .unwrap()
                    .unwrap();
                assert_eq!(text, "源代码/另一个.txt");
                capture(self, c"context-file", cx);
            }
            22 => click(self, "remove-context", Some(1), cx),
            23 => {
                self.probe_basket(cx);
                click(self, "清空篮子", None, cx);
            }
            25 => {
                assert!(self.basket.items.draft("").is_none());
                assert_eq!(
                    self.basket.input.as_ref().unwrap().query().unwrap().0,
                    PROMPT
                );
                capture(self, c"context-empty", cx);
            }
            26 => click(self, "关闭", None, cx),
            28 => {
                assert!(self.modal.is_none() && self.basket.request == PROMPT);
                eprintln!(
                    "Basket selection=true unique=true refused=true preserved=true cleared=true attached=true outside=true"
                );
                eprintln!(
                    "Basket file=true selected=true remove=true fallback=true multiline=true"
                );
            }
            _ => {}
        }
    }
}
