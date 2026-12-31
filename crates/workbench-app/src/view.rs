//! Main GPUI composition and layout gestures for a workbench window.
use super::*;

impl Workbench {
    pub(super) fn button(
        &self,
        id: &'static str,
        label: &'static str,
        selected: bool,
        op: Op,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        Self::widget(id, label, selected, op, cx, Self::act)
    }
    pub(super) fn widget<T: 'static, A: Copy + 'static>(
        id: &'static str,
        label: &'static str,
        selected: bool,
        op: A,
        cx: &Context<T>,
        dispatch: fn(&mut T, A, &mut Window, &mut Context<T>),
    ) -> gpui::Stateful<Div> {
        div()
            .control_id(id)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .px(px(8.))
            .h(px(26.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(theme::foreground(if selected { MINT } else { DIM }))
            .when(selected, |d| d.bg(theme::surface(0x223c3c)))
            .hover(|d| {
                d.bg(theme::surface(0x303743))
                    .text_color(theme::foreground(INK))
            })
            .child(tr(label))
            .on_click(cx.listener(move |s, _, w, cx| dispatch(s, op, w, cx)))
    }
    pub(super) fn bar() -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(38.))
            .bg(theme::surface(0x242831))
            .gap(px(4.))
            .px(px(8.))
            .border_b_1()
            .border_color(theme::rule())
    }
    pub(super) fn panel() -> Div {
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .rounded(px(RADIUS))
            .overflow_hidden()
            .bg(theme::surface(PANEL))
    }
    pub(super) fn persist_layout(&mut self) {
        self.session.save(ViewState {
            layout: self.layout,
            collapsed: false,
        });
    }

    pub(super) fn resize_at(&mut self, point: Point<Pixels>, w: &Window, cx: &mut Context<Self>) {
        let Some((axis, start)) = &mut self.drag else {
            return;
        };
        if !start.moved(point) {
            return;
        }
        let axis = *axis;
        let size = w.viewport_size();
        let (p, total) = match axis {
            Drag::Width => (
                f32::from(point.x) - BODY_X,
                f32::from(size.width) - BODY_X - GAP,
            ),
            Drag::Height => {
                let offset =
                    self.header_height(cx) + GAP + if self.has_global_find() { 36. } else { 0. };
                (
                    f32::from(point.y) - offset,
                    f32::from(size.height) - offset - GAP,
                )
            }
        };
        if self.git.visible && axis == Drag::Width {
            self.git.split.resize(self.git.page, p, total);
        } else {
            self.layout.resize(axis, p, total);
        }
        if self.mode == Mode::HandsOn {
            eprintln!("KEY drag={axis:?} pos={p}");
        }
        cx.notify();
    }
    fn finish_drag(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.button == MouseButton::Left && self.finish_tree_drag(e, w, cx) {
            cx.stop_propagation();
            return;
        }
        if e.button == MouseButton::Left && self.end_grab(Some(e.position), w, cx) {
            cx.stop_propagation();
            return;
        }
        self.finish_split(e, cx);
        self.finish_find_drag(e, cx);
        if e.button == MouseButton::Left && self.drag.is_some() {
            self.resize_at(e.position, w, cx);
            self.persist_layout();
            self.drag = None;
            cx.stop_propagation();
            cx.notify();
        }
    }
}

impl Render for Workbench {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(slot) = self.pages.preview else {
            return self.render_page(w, cx);
        };
        let current = (self.pages.selected, self.tools.visible);
        self.pages.selected = slot.checked_sub(2);
        self.tools.visible = slot == 1;
        let frame = self.render_page(w, cx);
        (self.pages.selected, self.tools.visible) = current;
        frame
    }
}
impl Workbench {
    fn render_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
        Self::count_render();
        if self.modal == Some(Modal::Moving) {
            return div().size_full().bg(theme::surface(PANEL));
        }
        if self.pages.preview.is_none()
            && let Some(deck) = self.deck()
        {
            deck.publish_tab(w);
        } else if self.pages.preview.is_none() && self.tools.visible {
            ghostty_host::titles::publish_script_tab(
                w,
                self.tools.service_target(w, cx),
                self.tools.service_panes(),
            );
        }
        let mut layout = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::surface(BG))
            .text_size(px(13.))
            .text_color(theme::foreground(INK))
            .font_family(".SystemUIFont")
            .map(|d| fonts::apply(d, cx, 0))
            // Listen before the drag starts: fast gestures may end before the overlay paints.
            .capture_any_mouse_up(cx.listener(Self::finish_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_drag))
            .map(|d| self.menu_actions(d, w, cx))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                // A native edit and Cmd-S can arrive before the next editor poll
                // has enabled the menu. save_editor compares the live text.
                if event.keystroke.key == "s"
                    && event.keystroke.modifiers == Modifiers::command()
                    && s.can_save_source(w, cx)
                    && s.source.revision() != s.editor.revision
                {
                    s.act(Op::Save, w, cx);
                    cx.stop_propagation();
                    return;
                }
                if !event.is_held
                    && event.keystroke.key == "enter"
                    && event.keystroke.modifiers == Modifiers::default()
                    && s.modal_focus.is_focused(w)
                    && matches!(
                        s.modal,
                        Some(
                            Modal::NativeTabs(..) | Modal::ClosePages(_) | Modal::CloseTerminal(..)
                        )
                    )
                {
                    s.act(Op::Escape, w, cx);
                    cx.stop_propagation();
                    return;
                }
                if !event.is_held
                    && event.keystroke.key == "enter"
                    && event.keystroke.modifiers == Modifiers::default()
                    && s.modal_focus.is_focused(w)
                    && matches!(
                        s.modal,
                        Some(
                            Modal::FileColors
                                | Modal::Fonts
                                | Modal::Background
                                | Modal::Configuration
                        )
                    )
                {
                    s.act(Op::Confirm, w, cx);
                    cx.stop_propagation()
                }
            }))
            .on_action(cx.listener(|s, _: &ToggleFull, w, cx| {
                if s.modal.is_none() {
                    s.toggle_page_fullscreen("toggle_fullscreen", w, cx);
                }
            }))
            .when(self.project_commands_available(), |layout| {
                layout
                    .on_action(
                        cx.listener(|s, _: &ShowFiles, w, cx| {
                            s.select_workspace_pane(false, w, cx)
                        }),
                    )
                    .on_action(
                        cx.listener(|s, _: &ShowGit, w, cx| s.select_workspace_pane(true, w, cx)),
                    )
            })
            .when(self.editor.dirty && self.can_save_source(w, cx), |layout| {
                layout.on_action(cx.listener(|s, _: &SaveDocument, w, cx| {
                    if s.can_save_source(w, cx) {
                        s.act(Op::Save, w, cx);
                    }
                }))
            })
            .on_action(cx.listener(|s, _: &NextMatch, w, cx| s.act(Op::Match(false), w, cx)))
            .on_action(cx.listener(|s, _: &PreviousMatch, w, cx| s.act(Op::Match(true), w, cx)))
            .on_action(cx.listener(|s, _: &Find, w, cx| s.act(Op::Find, w, cx)))
            .on_action(cx.listener(|s, _: &Escape, w, cx| {
                if s.modal.is_none() {
                    s.sync_split(w, cx);
                }
                if s.modal.is_none()
                    && s.search.view.focus_handle(cx).is_focused(w)
                    && s.search_terminal == Some(true)
                    && s.search.has_terminal_needle()
                    && let Some(origin) = &s.search_origin
                {
                    origin.focus(w, cx);
                    return;
                }
                s.act(Op::Escape, w, cx)
            }))
            .on_action(cx.listener(|s, _: &First, w, cx| s.workspace_key(false, w, cx)))
            .on_action(cx.listener(|s, _: &Second, w, cx| s.workspace_key(true, w, cx)))
            .on_action(cx.listener(|s, _: &Info, w, cx| s.act(Op::Info, w, cx)))
            .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.act(Op::Close, w, cx)))
            .on_action(cx.listener(|s, _: &Quit, w, cx| s.act(Op::Quit, w, cx)));
        if self.mode == Mode::Ordinary {
            if !ghostty_host::titles::quick_host(w) {
                layout = layout.child(self.terminal_header(cx));
            }
            layout = layout.child(self.split_view(&self.shells[0], cx));
        } else {
            let viewport = w.viewport_size();
            self.git.split.width = (f32::from(viewport.width) - BODY_X - GAP).max(0.);
            let (width, height) = self.layout.sizes(
                viewport.width.into(),
                f32::from(viewport.height)
                    - self.header_height(cx)
                    - if self.has_global_find() { 36. } else { 0. },
            );
            let gap = || div().flex_1();
            let regular = !cfg!(debug_assertions)
                || self.mode.dynamic()
                || self.mode == Mode::EditTest
                || projects::quit::system_probe(self.mode)
                || projects::window_find_probe(self.mode);
            layout = layout
                .child(if self.pages.preview.is_some() {
                    div().h(px(self.header_height(cx))).flex_none()
                } else if regular {
                    self.project_header(w, cx)
                } else {
                    Self::bar()
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .child(self.session.root.display().to_string()),
                        )
                        .child(self.button(
                            "toggle-top",
                            if self.top_hidden {
                                "显示文件区"
                            } else {
                                "隐藏文件区"
                            },
                            false,
                            Op::ToggleTop,
                            cx,
                        ))
                        .child(self.button("reset", "恢复布局", false, Op::Reset, cx))
                        .child(self.button("probe", "验证面板", false, Op::Info, cx))
                })
                .when(self.has_global_find(), |d| {
                    d.child(self.document_find(w, cx))
                })
                .child(if let Some(page) = self.pages.selected {
                    self.split_view(&self.pages.extra[page], cx)
                } else if self.tools.visible {
                    self.tools_page(w, cx)
                } else {
                    let rail = if regular {
                        self.rail(cx)
                    } else {
                        Self::panel().w(px(RAIL)).h_full().child(self.button(
                            "info",
                            "ⓘ",
                            false,
                            Op::Info,
                            cx,
                        ))
                    };
                    let (tree, doc) = if regular {
                        (
                            self.real_tree(width, cx),
                            self.real_document(self.git.split.width - width - GAP, w, cx),
                        )
                    } else {
                        let mut tree = Self::panel().w(px(width)).flex_none().h_full().child(
                            Self::bar()
                                .child("验证文件")
                                .child(gap())
                                .child(div().text_color(theme::foreground(MINT)).child("M0")),
                        );
                        for (n, (name, _)) in FILES.iter().enumerate() {
                            tree = tree.child(
                                div()
                                    .id(("file", n))
                                    .mx(px(6.))
                                    .mt(px(5.))
                                    .px(px(9.))
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .gap(px(9.))
                                    .cursor_pointer()
                                    .rounded(px(5.))
                                    .when(self.file == n, |d| d.bg(theme::surface(0x263c3e)))
                                    .hover(|d| d.bg(theme::surface(0x2d3440)))
                                    .child(
                                        div()
                                            .text_color(theme::foreground(
                                                [MINT, 0x9fb5f7, 0xd8af83][n],
                                            ))
                                            .child(["<>", "T", "{}"][n]),
                                    )
                                    .child(*name)
                                    .on_click(
                                        cx.listener(move |s, _, w, cx| s.act(Op::File(n), w, cx)),
                                    ),
                            );
                        }
                        let doc = Self::panel()
                            .flex_1()
                            .h_full()
                            .child(
                                Self::bar()
                                    .child(FILES[self.file].0)
                                    .child(gap())
                                    .when(self.file == 0, |d| {
                                        d.child(self.button(
                                            "preview",
                                            "预览",
                                            self.preview,
                                            Op::Preview(true),
                                            cx,
                                        ))
                                        .child(
                                            self.button(
                                                "source",
                                                "源码",
                                                !self.preview,
                                                Op::Preview(false),
                                                cx,
                                            ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_color(theme::foreground(DIM))
                                            .child(crate::tr("只读")),
                                    ),
                            )
                            .child(div().flex_1().min_h_0().child(self.doc().view.clone()));
                        (tree, doc)
                    };
                    let top = div()
                        .flex()
                        .w_full()
                        .flex_none()
                        .h(px(height))
                        .when(self.git.visible, |d| {
                            d.child(chrome::pane_corners(self.git_page(w, cx)))
                        })
                        .when(!self.git.visible, |d| {
                            d.relative()
                                .child(chrome::pane_corners(tree))
                                .gap(px(GAP))
                                .child(chrome::pane_corners(doc))
                                .child(self.divider(Drag::Width, width, self.layout.sidebar, cx))
                                .children(self.open_failure(cx))
                        });
                    let status = if !self.notice.is_empty() {
                        self.notice.clone()
                    } else if self.exited {
                        "已退出 · 点击标签重启".to_string()
                    } else if self.current_codex() {
                        if self.verified {
                            "Codex · 前台已确认".to_owned()
                        } else {
                            "前台进程未确认".to_owned()
                        }
                    } else {
                        format!("{} × {}", self.metrics[0], self.metrics[1])
                    };
                    let terminal = Self::panel()
                        .flex_1()
                        .w_full()
                        .child(if regular {
                            self.terminal_bar(w, cx)
                        } else {
                            Self::bar()
                                .child(
                                    div()
                                        .text_color(theme::foreground(DIM))
                                        .child(crate::tr("终端")),
                                )
                                .child(self.button(
                                    "one",
                                    "Shell 01",
                                    self.active == 0,
                                    Op::Tab(0),
                                    cx,
                                ))
                                .child(self.button(
                                    "two",
                                    "Shell 02",
                                    self.active == 1,
                                    Op::Tab(1),
                                    cx,
                                ))
                                .child(self.button(
                                    "cli",
                                    if self.shells.len() > 2 {
                                        "Codex"
                                    } else {
                                        "+ Codex"
                                    },
                                    self.active == 2,
                                    Op::Tab(2),
                                    cx,
                                ))
                                .when(
                                    !matches!(
                                        self.mode,
                                        Mode::Interactive
                                            | Mode::Files
                                            | Mode::RestoreFiles
                                            | Mode::EditTest
                                    ) || self.browser.document.is_some(),
                                    |bar| {
                                        bar.child(self.button(
                                            "draft",
                                            "草稿",
                                            false,
                                            Op::Draft,
                                            cx,
                                        ))
                                    },
                                )
                                .child(gap())
                                .child(div().text_color(theme::foreground(DIM)).child(status))
                        })
                        .map(|panel| {
                            let pane = &self.shells[self.active];
                            if pane.needs_launch() {
                                panel.child(self.terminal_launcher(cx))
                            } else {
                                panel
                                    .child(self.split_view(pane, cx))
                                    .when(self.mode.dynamic() || self.mode == Mode::EditTest, |d| {
                                        d.child(self.terminal_footer(cx))
                                    })
                            }
                        });
                    // SwiftUI centers the intrinsic terminal stack inside
                    // the lower split and clips the whole workspace. Leave a
                    // live surface between its tab bar and status row even
                    // when shrinking the window past their combined height.
                    let inner_height = f32::from(viewport.height)
                        - self.header_height(cx)
                        - if self.has_global_find() { 36. } else { 0. }
                        - 2. * GAP;
                    let available = inner_height - if self.top_hidden { 0. } else { height + GAP };
                    let bar = (fonts::interface_height(cx) + 10.).max(26.) + 11.;
                    let minimum = bar + 24. + 1.;
                    let compressed =
                        regular && !self.shells[self.active].needs_launch() && available < minimum;
                    let terminal = terminal.when(compressed, |d| {
                        let centered = ((available - minimum) * 0.5).floor();
                        // A completely clipped native view relinquishes the
                        // first responder. Keep the top of its content visible.
                        let offset = centered.min(available - bar - 1.);
                        d.flex_none().h(px(minimum)).mt(px(offset))
                    });
                    let body = div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .when(compressed, |d| d.overflow_hidden())
                        .gap(px(GAP))
                        .when(!self.top_hidden, |d| d.child(top))
                        .child(chrome::pane_corners(terminal))
                        .when(!self.top_hidden, |d| {
                            d.child(self.divider(
                                Drag::Height,
                                height,
                                self.workspace_ratio(Drag::Height, w, cx),
                                cx,
                            ))
                        });
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(px(GAP))
                        .p(px(GAP))
                        .child(chrome::pane_corners(rail))
                        .child(body)
                });
        }
        layout = self.drag_search(layout, cx);
        layout = self.drag_split(layout, cx);
        layout = self.drag_terminal(layout, cx);
        if !self.tree_available() {
            self.files.drag = None;
        }
        layout = self.drag_tree(layout, w, cx);
        if let Some((axis, _)) = self.drag {
            layout = layout.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .when(axis == Drag::Width, |d| d.cursor_col_resize())
                    .when(axis == Drag::Height, |d| d.cursor_row_resize())
                    .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, cx| {
                        if e.pressed_button == Some(MouseButton::Left) {
                            s.resize_at(e.position, w, cx);
                        } else if s.drag.take().is_some() {
                            s.persist_layout();
                            cx.notify();
                        }
                    })),
            );
        }
        if self.modal == Some(Modal::TerminalClipboard) {
            return layout;
        }
        if self.git_review_open() {
            return layout;
        }
        if self.git_sheet_open() {
            return layout;
        }
        if self.git_prompt_open() {
            return layout;
        }
        if matches!(
            self.modal,
            Some(Modal::Appearance | Modal::Fonts | Modal::Background | Modal::FileColors)
        ) {
            return layout;
        }
        if self.modal == Some(Modal::Round) {
            return layout;
        }
        if self.modal == Some(Modal::Quick) {
            return layout;
        }
        if self.modal == Some(Modal::FileHistory) {
            return layout;
        }
        if self.modal == Some(Modal::Remotes) {
            return layout;
        }
        if self.modal == Some(Modal::Configuration) {
            return layout;
        }
        if self.modal == Some(Modal::Sync) {
            return layout;
        }
        if self.modal == Some(Modal::Conflict) {
            return layout;
        }
        if self.modal == Some(Modal::GitPages) {
            return layout;
        }
        if self.modal == Some(Modal::CodexMenu) {
            return layout.child(self.codex_menu(cx));
        }
        if self.modal == Some(Modal::Basket) {
            return layout;
        }
        if self.modal == Some(Modal::UpdateLinks) {
            return layout;
        }
        if matches!(
            self.modal,
            Some(Modal::FilePrompt(..) | Modal::CodexNote(_) | Modal::FileBusy)
        ) {
            return layout;
        }
        if self.modal == Some(Modal::Finder) {
            return layout;
        }
        if self.modal == Some(Modal::Palette) {
            return layout.child(self.palette_sheet(w, cx));
        }
        if self.modal == Some(Modal::Symbols) {
            return layout;
        }
        if self.modal == Some(Modal::Projects) {
            return layout;
        }
        if matches!(
            self.modal,
            Some(
                Modal::Quit
                    | Modal::Close
                    | Modal::CloseGroup { .. }
                    | Modal::ReviewTab(_)
                    | Modal::NativeTabs(..)
                    | Modal::ClosePages(_)
                    | Modal::CloseSplit(_)
                    | Modal::CloseTerminal(..)
                    | Modal::Review
                    | Modal::Restore(..)
                    | Modal::Abort(..)
                    | Modal::Unsaved
                    | Modal::GitSave(_)
            )
        ) {
            return layout;
        }
        if let Some(modal) = &self.modal {
            let draft = *modal == Modal::Draft;
            let (title, body) = match modal {
                Modal::TerminalClipboard
                | Modal::FilePrompt(..)
                | Modal::CodexNote(_)
                | Modal::Amend
                | Modal::Ref(_)
                | Modal::Branch(_)
                | Modal::Switch
                | Modal::FileHistory
                | Modal::Sync
                | Modal::Appearance
                | Modal::Background
                | Modal::Fonts
                | Modal::FileColors
                | Modal::Round
                | Modal::Quick
                | Modal::Configuration
                | Modal::Remotes
                | Modal::Conflict
                | Modal::Returning
                | Modal::GitPages
                | Modal::CodexMenu
                | Modal::Basket
                | Modal::UpdateLinks
                | Modal::FileBusy
                | Modal::Finder
                | Modal::Projects
                | Modal::Palette
                | Modal::Symbols => {
                    unreachable!()
                }
                Modal::Close
                | Modal::ReviewTab(_)
                | Modal::CloseGroup { .. }
                | Modal::NativeTabs(..)
                | Modal::ClosePages(_)
                | Modal::CloseSplit(_)
                | Modal::CloseTerminal(..) => unreachable!(),
                Modal::Restore(..) => unreachable!(),
                Modal::Stash => unreachable!(),
                Modal::Abort(..) => unreachable!(),
                Modal::Revision(..) => unreachable!(),
                Modal::Review | Modal::Moving | Modal::GitSave(_) => unreachable!(),
                Modal::Unsaved => unreachable!(),
                Modal::Quit => unreachable!(),
                Modal::Info if !cfg!(debug_assertions) => unreachable!(),
                Modal::Info => (
                    "运行检查 · M0",
                    format!(
                        "Shell 01    {:?}\nShell 02    {:?}\n列数、行数、像素宽度与高度\nCodex CLI    {}",
                        self.shells[0].metrics(),
                        self.shells.get(1).map(|d| d.metrics()),
                        if self.cli.is_some() {
                            "已发现"
                        } else {
                            "未找到"
                        }
                    ),
                ),
                Modal::Draft => ("Codex 草稿", self.draft.clone()),
            };
            layout = layout.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x080a1088))
                    .flex()
                    .items_center()
                    .justify_center()
                    .track_focus(&self.modal_focus)
                    .child(
                        div()
                            .w(px(500.))
                            .bg(theme::surface(0x242933))
                            .border_1()
                            .border_color(theme::foreground(0x424b58))
                            .rounded(px(12.))
                            .p(px(22.))
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .child(
                                div()
                                    .text_color(theme::foreground(MINT))
                                    .text_size(px(17.))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id("draft-body")
                                    .max_h(px(225.))
                                    .overflow_y_scroll()
                                    .child(body),
                            )
                            .when(draft, |d| {
                                d.child(div().text_color(theme::foreground(DIM)).child(
                                    if !self.notice.is_empty() {
                                        self.notice.clone()
                                    } else if self.draft_target.is_some() && self.verified {
                                        tr(if self.draft_redirected() {"将填入项目主 Codex 标签。请在终端中检查后自行发送。"}else{"确认当前 Codex 标签已进入输入框。填入后请自行检查并发送。"}).to_owned()
                                    } else {
                                        tr("未确认 Codex 前台进程。仅复制到剪贴板，请勿粘贴到 Shell。")
                                            .to_owned()
                                    },
                                ))
                            })
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(px(8.))
                                    .child(self.button(
                                        "dismiss",
                                        if draft
                                        {
                                            "取消"
                                        } else {
                                            "关闭"
                                        },
                                        !draft,
                                        Op::Escape, cx))
                                    .when(draft, |d| d.child(self.button("copy", "复制草稿", true, Op::Copy, cx)))
                                    .when(
                                        draft && self.draft_target.is_some() && self.verified,
                                        |d| d.child(self.button("insert", "确认填入", true, Op::Insert, cx)),
                                    )
,
                            ),
                    ),
            );
        }
        layout
    }
}
