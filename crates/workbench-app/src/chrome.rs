use super::*;
mod divider;
pub(crate) use divider::{DragStart, adjusted, resize_grip};
#[cfg(debug_assertions)]
mod strip_probe;
use std::{cell::RefCell, collections::HashMap, sync::Arc};

// Keep the workspace tab the same width when switching between pages.
const SWITCH_GAP: f32 = 4.;
const SWITCH_ARROW: f32 = 12.;
const SWITCH_SPACE: f32 = SWITCH_GAP + SWITCH_ARROW;

type Symbols = HashMap<(&'static str, u32, u8), Arc<Image>>;
thread_local! {static SYMBOLS:RefCell<Symbols>=RefCell::default();}
// Use the same width on each side of a long project path. Keep the original
// title for the tooltip, accessibility label and tab selection tracking.
fn tab_caption(
    label: SharedString,
    width: Pixels,
    selected: bool,
    w: &Window,
    cx: &App,
) -> SharedString {
    if label.contains('\n') {
        return label;
    }
    let font = &cx.global::<fonts::Typography>().0.0[0];
    let mut style = w.text_style();
    if let Some(family) = &font.family {
        style.font_family = family.clone().into();
    }
    if selected {
        style.font_weight = FontWeight::SEMIBOLD;
    }
    let size = px(font.size.unwrap_or(13) as f32);
    let shape = |s: SharedString| {
        w.text_system()
            .shape_line(s.clone(), size, &[style.to_run(s.len())], None)
    };
    let line = shape(label.clone());
    if line.width <= width {
        return label;
    }
    let space = (width - shape("…".into()).width).max(px(0.));
    let half = space / 2.;
    let left = line.index_for_x(half).unwrap_or(0);
    // Give unused space before the ellipsis to the suffix. A strict
    // half-width cutoff can lose an extra letter on proportional faces.
    let cutoff = line.width - (space - line.x_for_index(left));
    let right = line.index_for_x(cutoff).unwrap_or(label.len());
    let right = right + usize::from(line.x_for_index(right) < cutoff);
    shorten_tab(&label, left, right)
}

// Center the title on the same whole-point ascent and descent used by
// the macOS label. GPUI otherwise centers on fractional font metrics.
fn header_label_offset(w: &Window, cx: &App) -> Pixels {
    let choice = &cx.global::<fonts::Typography>().0.0[0];
    let Some(size) = choice.size else {
        return px(0.);
    };
    let mut font = w.text_style().font();
    if let Some(family) = &choice.family {
        font.family = family.clone().into();
    }
    let text = w.text_system();
    let id = text.resolve_font(&font);
    let ascent = text.ascent(id, px(f32::from(size)));
    let descent = text.descent(id, px(f32::from(size))).abs();
    (ascent.round() - descent.round() - (ascent - descent)) / 2.
}

fn shorten_tab(label: &str, left: usize, right: usize) -> SharedString {
    use unicode_segmentation::UnicodeSegmentation;
    let head = label
        .grapheme_indices(true)
        .take_while(|(i, _)| *i <= left)
        .last()
        .map_or(0, |(i, _)| i);
    let tail = label
        .grapheme_indices(true)
        .rev()
        .take_while(|(i, _)| *i >= right)
        .last()
        .map_or(label.len(), |(i, _)| i);
    if head >= tail {
        return label.to_owned().into();
    }
    format!("{}…{}", &label[..head], &label[tail..]).into()
}

pub(super) fn icon(name: &'static str, color: u32, size: u8) -> Div {
    let key = (name, color, size);
    let image = SYMBOLS.with_borrow_mut(|cache| {
        if let Some(img) = cache.get(&key) {
            return Some(img.clone());
        }
        let data = ghostty_host::symbol(name, color, size)?;
        let image = Arc::new(Image::from_bytes(ImageFormat::Png, data));
        cache.insert(key, image.clone());
        Some(image)
    });
    let side = if name.starts_with("project.") {
        15.
    } else {
        size as f32 + 4.
    };
    div()
        .flex_none()
        .size(px(side))
        .when_some(image, |d, image| {
            d.child(img(image).size_full().object_fit(ObjectFit::Contain))
        })
}
// GPUI's overflow mask is rectangular. As in ProjectPaneCorners, cover just
// the four outer arcs after the child views, leaving the content and all
// hit testing alone. Keep each path's bounds small even on a full display.
pub(super) fn pane_corners(panel: Div) -> Div {
    panel.relative().child(
        canvas(
            |_, _, _| (),
            |bounds, _, window, _| {
                let r = px(RADIUS)
                    .min(bounds.size.width / 2.)
                    .min(bounds.size.height / 2.);
                if r <= px(0.) {
                    return;
                }
                let separator = theme::surface(BG);
                for (corner, dx, dy) in [
                    (bounds.origin, 1., 1.),
                    (bounds.top_right(), -1., 1.),
                    (bounds.bottom_left(), 1., -1.),
                    (bounds.bottom_right(), -1., -1.),
                ] {
                    let p = |x: f32, y: f32| corner + point(r * (dx * x), r * (dy * y));
                    let mut path = PathBuilder::fill();
                    path.move_to(corner);
                    path.line_to(p(1., 0.));
                    // Cubic approximation to a quarter circle with axial tangents.
                    path.cubic_bezier_to(p(0., 1.), p(0.44771525, 0.), p(0., 0.44771525));
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, separator);
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}

pub(super) fn dark() -> bool {
    let color = theme::effective().unwrap_or(0x181b21);
    [0, 8, 16].into_iter().all(|n| (color >> n) & 255u32 < 128)
}
pub(super) fn selection() -> u32 {
    if dark() { 0x64cfbd } else { 0x00695e }
}
pub(super) fn base() -> u32 {
    if dark() { 0x222326 } else { 0xf5f5f7 }
}
pub(super) fn muted() -> u32 {
    if dark() { 0xa2a9b9 } else { 0x59616d }
}

// Clip the 2 pt selection stripe to the tab's 9 pt upper arcs. GPUI
// applies a rectangular content mask to children of a rounded div.
fn selected_tab_line() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |b, _, w, _| {
            let left = b.origin + point(px(9.), px(0.));
            let right = b.top_right() - point(px(9.), px(0.));
            let span = px(32_f32.sqrt());
            let mut path = PathBuilder::fill();
            path.move_to(left);
            path.line_to(right);
            path.curve_to(
                right + point(span, px(2.)),
                right + point(span * 0.5625, px(0.)),
            );
            path.line_to(left + point(-span, px(2.)));
            path.curve_to(left, left - point(span * 0.5625, px(0.)));
            path.close();
            if let Ok(path) = path.build() {
                w.paint_path(path, rgb(selection()));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .w_full()
    .h(px(2.))
}

// Follow the selected project page when the window or tab list changes.
// Ordinary redraws must leave the user's horizontal scroll position alone.
#[derive(Default, PartialEq)]
struct PageStrip {
    available: Pixels,
    epoch: u64,
    selected: Option<usize>,
    labels: Vec<(SharedString, Pixels)>,
}
impl PageStrip {
    fn update(&mut self, next: Self) -> Option<usize> {
        if *self == next {
            return None;
        }
        *self = next;
        self.selected
    }
}

#[derive(Default)]
pub(super) struct Pages {
    // Detached tools and Shell tabs share the workspace identity, but never
    // create another writer for its browser, terminals or project catalog.
    pub owner: Option<WindowHandle<Workbench>>,
    pub reunion: Option<splits::Reunion>,
    pub overview: Option<page_overview::Overview>,
    pub preview: Option<usize>,
    pub closed: [bool; 2],
    pub epoch: u64,
    pub context: Option<(u64, usize)>,
    pub extra: Vec<Deck>,
    pub order: page_close::PageOrder,
    pub history: page_close::ShellHistory,
    window_title: String,
    pub tab_color: Option<u32>,
    pub selected: Option<usize>,
    scroll: ScrollHandle,
    strip: PageStrip,
    controls_height: f32,
    native_header: bool,
    #[cfg(debug_assertions)]
    strip_initial_frame: Option<gpui::Bounds<Pixels>>,
}
impl Pages {
    pub fn current(&self) -> Option<&Pane> {
        self.selected.and_then(|i| self.extra.get(i)).map(|d| &**d)
    }
    pub fn busy(&self) -> bool {
        self.extra.iter().any(Deck::busy)
    }
}
impl Workbench {
    pub(super) fn poll_titles(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::Ordinary
            && let Some(deck) = self.shells.get(self.active)
        {
            deck.leftmost().sync_editor_faces(&[
                &self.source,
                &self.git.view,
                &self.git.theirs,
                &self.tools.view,
            ]);
        }
        let mut changed = self.tools.poll_titles();
        for p in self.shells.iter_mut().chain(&mut self.pages.extra) {
            changed |= p.poll_titles()
        }
        let title = if self.mode == Mode::Ordinary {
            self.shells[0].titles.display(true, "Shell").to_owned()
        } else if let Some(p) = self.pages.current() {
            p.titles.display(true, "Shell").to_owned()
        } else if self.tools.visible {
            self.tools
                .service_target(w, cx)
                .and_then(|p| p.titles.custom_tab())
                .map(str::to_owned)
                .unwrap_or_else(|| self.tools.title())
        } else {
            self.shells[self.active]
                .titles
                .custom_tab()
                .map(str::to_owned)
                .unwrap_or_else(|| projects::name(&self.session.root))
        };
        let bell = self.deck().is_some_and(|p| p.bell().title());
        let title = if bell { format!("🔔 {title}") } else { title };
        if title != self.pages.window_title {
            ghostty_host::titles::mark_bell_title(w, bell);
            if self.mode != Mode::Ordinary {
                ghostty_host::titles::changing_window_title(w);
            }
            w.set_window_title(&title);
            self.pages.window_title = title;
        }
        if self.mode == Mode::Ordinary && !ghostty_host::titles::quick_host(w) {
            let deck = &self.shells[0];
            let top = if deck.zoom { &**deck } else { deck.leftmost() };
            ghostty_host::titles::window_preferences::sync(
                w,
                deck,
                top,
                &cx.global::<fonts::Typography>().0.0[1],
            );
        }
        if changed {
            cx.notify()
        }
    }
    pub(super) fn change_title(&mut self, tab: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.sync_split(w, cx);
        if self.modal.is_some() {
            return;
        }
        let Some(p) = self
            .pages
            .current()
            .or_else(|| self.tools.service_target(w, cx))
            .or_else(|| self.deck().map(|d| &**d))
        else {
            return;
        };
        let initial = if tab {
            self.pages.window_title.as_str()
        } else {
            p.titles.display(false, "Shell")
        };
        p.title_sheet(
            tab,
            [
                initial,
                tr(if tab {
                    "更改标签页标题"
                } else {
                    "更改终端标题"
                }),
                tr("留空可恢复默认。"),
                tr("确定"),
                tr("取消"),
            ],
        );
    }
    pub(super) fn restored_tab(&self) -> bool {
        self.pages
            .selected
            .and_then(|i| self.pages.extra.get(i))
            .is_some_and(|d| d.restored_tab)
    }
    pub(super) fn header_height(&self, cx: &App) -> f32 {
        if self.restored_tab() {
            return 56. + Self::terminal_header_height(cx);
        }
        if self.mode.dynamic() || self.mode == Mode::EditTest {
            (cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13) as f32 + 25.).max(46.)
        } else {
            38.
        }
    }
    pub(super) fn select_page(&mut self, number: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Ordinary {
            if self.modal.is_none() {
                ghostty_host::titles::select(w, number)
            }
            return;
        }
        if self.modal.is_some() || self.source.composing() || number >= self.pages.extra.len() + 2 {
            return;
        }
        if number == 0 && self.pages.owner.is_some() {
            self.in_project(cx, |_, _, _| {});
            return;
        }
        if number != 0 && self.active_page_slot() == 0 {
            ghostty_host::titles::overview::leaving_document(w);
        }
        if number < 2 && self.pages.closed[number] {
            if number == 0 {
                self.shells.clear();
                self.terminals = Default::default();
                self.active = 0;
                if self.mode.dynamic() {
                    self.restore_terminals(w, cx);
                } else {
                    self.shells
                        .push(self.engine.pane(Kind::Terminal, w, cx).into())
                }
            }
            self.pages.closed[number] = false;
            self.pages.epoch += 1;
        }
        if let Some(i) = self.pages.selected {
            self.pages.extra[i].show(false)
        }
        self.pages.selected = number.checked_sub(2);
        if number < 2 {
            self.show_tools(number == 1, w, cx);
            if number == 0 {
                let pane = &self.shells[self.active];
                pane.show(true);
                if self.mode == Mode::Interactive {
                    self.finder.input.bind_query(pane)
                }
                self.focus_page_target(pane.view.focus_handle(cx), w, cx);
            }
        } else {
            self.show_tools(false, w, cx);
            self.shells[self.active].show(false);
            let page = &self.pages.extra[number - 2];
            page.show(true);
            if self.mode == Mode::Interactive {
                self.finder.input.bind_query(page)
            }
            self.focus_page_target(page.view.focus_handle(cx), w, cx);
        }
        if let Some(index) = self.pages.visible_slots().iter().position(|&i| i == number) {
            self.pages.scroll.scroll_to_item(index);
        }
        cx.notify()
    }
    pub(super) fn new_page(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_page(true, w, cx)
    }
    pub(super) fn open_page(&mut self, inherit: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Ordinary {
            return self.new_window(true, w, cx);
        }
        if self.modal.is_some()
            || self.source.composing()
            || !(self.mode.dynamic() || self.mode == Mode::EditTest)
        {
            return;
        }
        // Surface bindings check window decorations first. The project
        // plus button and an empty tools page go straight to newTab.
        let allowed = if inherit && self.deck().is_some() {
            ordinary::allow_tab(w)
        } else {
            ordinary::allow_tab_in_fullscreen(w)
        };
        if !allowed {
            return;
        }
        let context = ghostty_host::ChildContext::Tab;
        let child = self.deck().filter(|_| inherit).map_or_else(
            || ghostty_host::ChildShell::configured(context),
            |d| d.inherited_shell(context),
        );
        let page = self.engine.child_shell(&child, w, cx);
        self.install_shell_page(page, w, cx);
    }
    pub(super) fn open_document_page(
        &mut self,
        shell: &Engine,
        input: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        w.activate_window();
        if self.modal.is_some() || self.source.composing() {
            self.notice = tr("无法启动 Shell").into();
            cx.notify();
            return;
        }
        if !ordinary::allow_tab_in_fullscreen(w) {
            return;
        }
        let page = match input {
            Some(text) => shell.initial_shell(text, w, cx),
            None => shell.shell(w, cx),
        };
        self.install_shell_page(page, w, cx)
    }
    fn install_shell_page(&mut self, page: Option<Pane>, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = page {
            terminals::configure(&page);
            let slot = self.active_page_slot();
            self.pages
                .order
                .insert(slot, ghostty_host::titles::append_tab());
            self.pages.history.branch();
            self.pages.extra.push(page.into());
            self.pages.epoch += 1;
            self.select_page(self.pages.extra.len() + 1, w, cx);
        } else {
            self.notice = tr("无法启动 Shell").into();
            cx.notify()
        }
    }
    pub(super) fn rail(&self, cx: &Context<Self>) -> Div {
        let accent = selection();
        let button = |id: &'static str, symbol, selected, op: Op| {
            let enabled = match id {
                "basket" | "round" => true,
                "find" => !self.git.writing,
                _ => {
                    !self.git.writing
                        && !matches!(self.modal, Some(Modal::FileBusy | Modal::UpdateLinks))
                }
            };
            let label = match id {
                "files" if language::english_enabled() => "Files",
                "files" => "文件",
                "git" => "Git",
                "find" => tr("搜索项目"),
                "basket" => tr("Codex 上下文篮子"),
                "round" => tr("本轮改动审查"),
                _ => tr("收起上方面板"),
            };
            div()
                .relative()
                .flex_none()
                .w(px(36.))
                .h(px(34.))
                .flex()
                .justify_center()
                .items_center()
                .child(icon(
                    symbol,
                    if selected {
                        accent
                    } else {
                        if dark() { DIM } else { muted() }
                    },
                    16,
                ))
                .when(selected, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(-4.))
                            .top(px(6.))
                            .w(px(2.))
                            .h(px(22.))
                            .bg(rgb(accent)),
                    )
                })
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .when(matches!(id, "files" | "git"), |d| d.aria_selected(selected))
                .tooltip(finder::help(match id {
                    "files" => "显示项目文件（⌃⇧E）",
                    "git" => "显示 Git 工作台（⌃⇧G）",
                    "find" => "搜索项目（连按两次 Shift）",
                    "basket" => "Codex 上下文篮子",
                    "round" => "本轮改动审查",
                    _ => "收起上方面板",
                }))
                .when(!enabled, |d| d.opacity(0.4))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .rounded(px(5.))
                        .active(|d| d.bg(rgba(accent << 8 | 41)))
                        .on_click(cx.listener(move |s, _, w, cx| match id {
                            "files" => s.select_workspace_pane(false, w, cx),
                            "git" => s.select_workspace_pane(true, w, cx),
                            _ => s.act(op, w, cx),
                        }))
                })
        };
        let count = self.basket.items.len();
        Self::panel()
            .bg(rgb(base()))
            .w(px(RAIL))
            .flex_none()
            .h_full()
            .child(
                div()
                    .id("rail")
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .py(px(6.))
                    .gap(px(6.))
                    .overflow_y_scroll()
                    .child(button(
                        "files",
                        "sidebar.left",
                        !self.top_hidden && !self.git.visible,
                        Op::ToggleTop,
                    ))
                    .child(button("find", "magnifyingglass", false, Op::Finder))
                    .child(button(
                        "git",
                        "arrow.triangle.branch",
                        !self.top_hidden && self.git.visible,
                        Op::Git,
                    ))
                    .child(
                        button("basket", "tray", false, Op::Basket).when(count > 0, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .right(px(0.))
                                    .top(px(0.))
                                    .rounded(px(9.))
                                    .px(px(2.))
                                    .bg(theme::foreground(INK))
                                    .text_color(theme::surface(PANEL))
                                    .text_size(px(10.))
                                    .child(count.to_string()),
                            )
                        }),
                    )
                    .child(button(
                        "round",
                        if self.round.baseline.is_some() {
                            "checklist.checked"
                        } else {
                            "checklist"
                        },
                        false,
                        Op::Round(git::RoundOp::Show),
                    ))
                    .when(!self.top_hidden, |d| {
                        d.child(div().flex_none().w(px(22.)).h(px(1.)).bg(rgba(if dark() {
                            0xe1e5ef1f
                        } else {
                            0x0000001f
                        })))
                        .child(button(
                            "collapse",
                            "chevron.up",
                            false,
                            Op::ToggleTop,
                        ))
                    }),
            )
    }
    fn restored_header(&self, w: &Window, cx: &Context<Self>) -> Div {
        // TerminalController.init(with: UndoState) shows the AppKit title
        // above the tab row rather than a ProjectEditorTabs strip.
        let selected = self.active_page_slot();
        let tabs = self.project_group(w);
        let bright = if dark() { 0xe3e3e4 } else { 0x242426 };
        let dim = if dark() { 0x99999e } else { 0x68686b };
        let width = (f32::from(w.viewport_size().width) - 28.) / tabs.len() as f32;
        let edge = if tabs.len() > 1 {
            (width * 0.1).min(14.)
        } else {
            0.
        };
        let mut row = div()
            .flex()
            .h(px(28.))
            .w_full()
            .items_center()
            .text_size(px(11.))
            .font_family(".SystemUIFont")
            .font_weight(FontWeight::MEDIUM)
            .bg(rgb(if dark() { 0x17181c } else { 0xd9d9dc }));
        for (pos, &slot) in tabs.iter().enumerate() {
            let current = slot == selected;
            let label = match slot {
                0 => projects::name(&self.session.root),
                1 => tr("项目工具").to_owned(),
                _ => self.pages.extra[slot - 2]
                    .titles
                    .display(true, "Shell")
                    .to_owned(),
            };
            row = row.child(
                div()
                    .id(("page", slot))
                    .role(Role::Button)
                    .aria_selected(current)
                    .aria_label(label.clone())
                    .tooltip(finder::path_help(label.clone()))
                    .h_full()
                    .flex()
                    .flex_none()
                    .w(px(width
                        + if pos == 0 {
                            edge
                        } else if pos + 1 == tabs.len() {
                            -edge
                        } else {
                            0.
                        }))
                    .min_w_0()
                    .relative()
                    .items_center()
                    .justify_center()
                    .border_r_1()
                    .border_color(rgba(0x00000060))
                    .text_color(rgb(if current { bright } else { dim }))
                    .when(current, |d| {
                        d.bg(rgb(if dark() { 0x282b32 } else { 0xededee }))
                    })
                    .when(!current, |d| d.hover(|d| d.bg(rgba(0x88888823))))
                    .child(
                        div()
                            .min_w_0()
                            .mx(px(36.))
                            .truncate()
                            .text_ellipsis_middle()
                            .child(label),
                    )
                    .when(
                        pos < 9 && f32::from(w.viewport_size().width) > tabs.len() as f32 * 100.,
                        |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .right(px(8.))
                                    .child(format!("⌘{}", pos + 1)),
                            )
                        },
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, _, w, cx| {
                            cx.stop_propagation();
                            s.page_context(slot, w)
                        }),
                    )
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if !current {
                            s.select_page(slot, w, cx)
                        }
                    })),
            );
        }
        row = row.child(
            div()
                .control_id("new-page")
                .role(Role::Button)
                .aria_label(tr("新建标签页"))
                .size(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(icon("plus", dim, 12))
                .hover(|d| d.bg(rgba(0x88888823)))
                .on_click(cx.listener(|s, _, w, cx| s.open_page(false, w, cx))),
        );
        div()
            .flex_none()
            .flex()
            .flex_col()
            .h(px(self.header_height(cx)))
            .bg(rgb(if dark() { 0x282b32 } else { 0xededee }))
            .child(
                div()
                    .h(px(28.))
                    .w_full()
                    .on_mouse_down(MouseButton::Left, |e, w, _| {
                        if e.click_count == 2 {
                            w.zoom_window()
                        } else {
                            w.start_window_move()
                        }
                    }),
            )
            .child(row)
            .child(self.terminal_header(cx))
    }

    fn terminal_header_height(cx: &App) -> f32 {
        let size = cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13);
        (f32::from(size) + 12.).max(38.)
    }

    // TerminalView.header places these two menus below the native title bar
    // in a standalone terminal and below the tab strip in a reopened Shell.
    pub(super) fn terminal_header(&self, cx: &Context<Self>) -> Div {
        let ink = u32::from(theme::foreground(INK)) >> 8;
        div()
            .flex()
            .flex_none()
            .h(px(Self::terminal_header_height(cx)))
            .items_center()
            .justify_end()
            .px(px(15.))
            .pt(px(1.))
            .gap(px(14.))
            .bg(theme::surface(0x242831))
            .border_b_1()
            .border_color(theme::rule())
            .text_color(theme::foreground(INK))
            .child(
                self.style_picker(appearance::Picker::Main, cx)
                    .aria_label(tr("外观"))
                    .tooltip(finder::help("为所有 BASIC-R 窗口设置字体和文件树配色"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(2.))
                    .child(icon("slider.horizontal.3", ink, 12))
                    .child(tr("外观"))
                    .child(icon("chevron.down", ink, 8).size(px(11.))),
            )
            .child(
                self.style_picker(appearance::Picker::Background, cx)
                    .aria_label(tr("窗口背景"))
                    .tooltip(finder::help("更改所有 BASIC-R 窗口的背景"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(5.))
                    .child(icon("chevron.down", ink, 11))
                    .child(tr("背景")),
            )
    }
    pub(super) fn project_header(&mut self, w: &Window, cx: &Context<Self>) -> Div {
        let height = self.header_height(cx);
        let restored = self.restored_tab();
        if self.pages.controls_height != height || self.pages.native_header != restored {
            w.set_native_titlebar_visibility(restored);
            self.pages.native_header = restored;
            self.pages.controls_height = height;
        }
        ghostty_host::fullscreen::project_controls(w, height, restored);
        if restored {
            return self.restored_header(w, cx);
        }
        let mut strip = PageStrip {
            available: w.viewport_size().width,
            epoch: self.pages.epoch,
            ..Default::default()
        };
        let compact = strip.available <= px(550.);
        let label_offset = header_label_offset(w, cx);
        let selected = self
            .pages
            .selected
            .map_or(usize::from(self.tools.visible), |i| i + 2);
        let muted = muted();
        let active = if dark() { 0xebedf4 } else { 0x262932 };
        let mut tabs = div()
            .id("project-pages")
            .flex()
            .gap(px(3.))
            .min_w_0()
            .h_full()
            .pt(px(8.))
            .overflow_x_scroll()
            .track_scroll(&self.pages.scroll);

        for (position, i) in self.project_group(w).into_iter().enumerate() {
            let current = i == selected;
            if current {
                strip.selected = Some(position);
            }
            let (title, symbol) = match i {
                0 => (projects::name(&self.session.root), "project.workspace"),
                // Keep the project tool label stable while the window title reports task status.
                1 => (tr("项目工具").to_owned(), "project.tools"),
                _ => (
                    self.pages.extra[i - 2]
                        .titles
                        .display(true, "Shell")
                        .to_owned(),
                    "terminal",
                ),
            };
            let switch = i == 0;
            let width = (ghostty_host::title_width(&title)
                + if compact { 31. } else { 80. }
                + if i == 0 { SWITCH_SPACE } else { 0. })
            .clamp(148., 260.);
            let label = SharedString::from(title.clone());
            strip.labels.push((label.clone(), px(width)));
            let glyph = icon(symbol, if current { selection() } else { muted }, 13).size(px(15.));
            let padding = if compact { 6. } else { 13. };
            let gap = if compact { 4. } else { 7. };
            let shortcut = (position < 9 && !compact)
                .then(|| SharedString::from(format!("⌘{}", position + 1)));
            // The active caption is semibold, while an explicit interface
            // font contributes its regular width to the tab itself.
            // The switch can be narrower than its ideal tab width. Let GPUI
            // truncate once at layout time using the space beside the arrow.
            let caption = if !switch
                && (width == 260.
                    || (current && cx.global::<fonts::Typography>().0.0[0] != Default::default()))
            {
                // The tab's ideal width includes spare space. Only subtract
                // the actual icon, insets, gaps and rendered shortcut here.
                let mut available = px(width - 2. * padding - 15. - 2. * gap);
                if let Some(text) = &shortcut {
                    let mut style = w.text_style();
                    style.font_family = ".SystemUIFont".into();
                    let run = style.to_run(text.len());
                    let line = w
                        .text_system()
                        .shape_line(text.clone(), px(11.), &[run], None);
                    available -= line.width.ceil() + px(gap);
                }
                tab_caption(label.clone(), available, current, w, cx)
            } else {
                label.clone()
            };
            let text = fonts::apply(div().text_size(px(13.)), cx, 0)
                .relative()
                .top(label_offset)
                .min_w_0()
                .truncate()
                .text_ellipsis_middle()
                .text_color(rgb(if current { active } else { muted }))
                .when(current, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(caption);
            tabs = tabs.child(
                div()
                    .id(("page", i))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .aria_selected(current)
                    .when(!switch, |d| d.tooltip(finder::path_help(title)))
                    .relative()
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(px(height - 8.))
                    .w(px(width))
                    // Leave the switch visible when a long name would otherwise
                    // extend past the scroll viewport beside the Git controls.
                    .when(i == 0, |d| d.max_w_full())
                    .px(px(padding))
                    .gap(px(gap))
                    .rounded_t(px(9.))
                    .overflow_hidden()
                    .when(current, |d| d.bg(rgb(base())).child(selected_tab_line()))
                    .when(!current, |d| {
                        d.cursor_pointer().hover(|d| d.bg(rgba(muted << 8 | 33)))
                    })
                    .map(|tab| {
                        if !switch {
                            return tab.child(glyph).child(text.flex_1());
                        }
                        let open = self.modal == Some(Modal::Projects);
                        let highlight = rgb(selection()).opacity(0.12);
                        let group = div().flex().flex_1().min_w_0().items_center();
                        let glyph = div()
                            .control_id("project-switch-icon")
                            .flex_none()
                            .child(glyph);
                        let name = div()
                            .control_id("project-switch-name")
                            .relative()
                            .ml(px(gap))
                            .min_w_0()
                            .child(text);
                        let arrow = div()
                            .control_id("project-switch-arrow")
                            .flex_none()
                            .child(icon("chevron.down", selection(), 10).size(px(SWITCH_ARROW)));
                        let button = div()
                            .id("project-switch")
                            .role(Role::Button)
                            .aria_label(tr("切换项目工作区"))
                            .aria_value(label.clone())
                            .relative()
                            .cursor_pointer()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .h(px(height - 16.))
                            .rounded(px(6.))
                            .mx(px(-5.))
                            .px(px(5.))
                            .hover(|d| d.bg(highlight))
                            .when(open, |d| d.bg(highlight))
                            .native_help(format!("{} · {label}", tr("切换项目工作区")))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                // Anchor to the entire laid-out tab, including its shortcut.
                                let list = &s.pages.scroll;
                                if s.modal.is_none()
                                    && let Some(tab) = list.bounds_for_item(position)
                                {
                                    let offset = list.offset();
                                    s.choose_project(
                                        [
                                            (tab.left() + offset.x).as_f32(),
                                            (tab.bottom() + offset.y).as_f32() + 3.,
                                            tab.size.width.as_f32(),
                                        ],
                                        w,
                                        cx,
                                    );
                                }
                            }));
                        if current {
                            tab.child(
                                group.child(
                                    button
                                        .child(glyph)
                                        .child(name)
                                        .child(arrow.ml(px(SWITCH_GAP))),
                                ),
                            )
                        } else {
                            // The label still selects the workspace. The arrow
                            // must not change the page before switching windows.
                            tab.child(
                                group
                                    .child(glyph)
                                    .child(name.native_help(label.to_string()))
                                    .child(button.flex_none().ml(px(SWITCH_GAP - 5.)).child(arrow)),
                            )
                        }
                    })
                    .when_some(shortcut, |d, shortcut| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .font_family(".SystemUIFont")
                                .child(shortcut),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, _, w, cx| {
                            cx.stop_propagation();
                            s.page_context(i, w)
                        }),
                    )
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if !current {
                            s.select_page(i, w, cx)
                        }
                    })),
            )
        }
        if let Some(index) = self.pages.strip.update(strip) {
            self.pages.scroll.scroll_to_item(index);
        }
        div()
            .flex()
            .flex_none()
            .h(px(height))
            .items_center()
            .px(px(13.))
            .gap(px(3.))
            .bg(rgb(if dark() { 0x151619 } else { 0xe6e7eb }))
            .text_color(rgb(muted))
            .child(div().flex_none().w(px(59.)))
            .child(tabs)
            .child(
                div()
                    .control_id("new-page")
                    .role(Role::Button)
                    .aria_label(tr("新建标签页"))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(29.))
                    .h(px(32.))
                    .cursor_pointer()
                    .tooltip(finder::help("新建标签页"))
                    .child(icon("plus", muted, 15).size(px(17.)))
                    .on_click(cx.listener(|s, _, w, cx| s.open_page(false, w, cx))),
            )
            .child(div().min_w(px(8.)).flex_1().h_full().on_mouse_down(
                MouseButton::Left,
                |e, w, _| {
                    if e.click_count == 2 {
                        w.zoom_window()
                    } else {
                        w.start_window_move()
                    }
                },
            ))
            .children(updates::pill(cx))
            .when(selected == 0, |d| {
                d.child(self.quick_button(label_offset, w.scale_factor(), cx))
            })
            .child(
                self.style_picker(appearance::Picker::Main, cx)
                    .aria_label(tr("外观"))
                    .pl(px(3.))
                    .mr(px(4.5))
                    .flex_none()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    // The borderless macOS menu retains its control font
                    // even when the project labels use a custom face.
                    .font_family(".SystemUIFont")
                    .text_size(px(13.))
                    .tooltip(finder::help("为所有 BASIC-R 窗口设置字体和文件树配色"))
                    .text_color(theme::foreground(INK))
                    .child(icon("slider.horizontal.3", active, 12).mr(px(4.)))
                    .child(crate::tr("外观"))
                    .child(icon("chevron.down", active, 8).size(px(10.)).ml(px(1.5))),
            )
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn check_title_sheet(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.pages.current() else {
            return false;
        };
        match n {
            0 | 15 | 30 => {
                w.dispatch_action(Box::new(menu::TabTitle), cx);
                true
            }
            6 => page.fixture_title(true, c"应用 😀"),
            10 => {
                page.titles.custom_tab() == Some("应用 😀")
                    && self.shells[self.active].titles.custom_tab().is_none()
            }
            20 => page.fixture_title(false, c"忽略"),
            26 => page.titles.custom_tab() == Some("应用 😀"),
            35 => page.fixture_title(true, c""),
            40 => {
                if page.titles.custom_tab().is_some() {
                    return false;
                }
                w.dispatch_action(Box::new(menu::TerminalTitle), cx);
                true
            }
            45 => page.fixture_title(true, c"独立终端"),
            50 => {
                if page.titles.display(true, "") != "独立终端"
                    || self.shells[self.active].titles.custom().is_some()
                {
                    return false;
                }
                eprintln!("Titles sheet=true cancel=true reset=true isolated=true terminal=true");
                true
            }
            _ => true,
        }
    }
}

#[::core::prelude::v1::test]
fn project_strip_reveals_selection_only_when_content_or_width_changes() {
    let mut previous = PageStrip::default();
    let strip = |width, epoch, title: &'static str, selected| PageStrip {
        available: px(width),
        epoch,
        selected: Some(selected),
        labels: vec![
            ("项目".into(), px(148.)),
            ("项目工具".into(), px(148.)),
            (title.into(), px(260.)),
        ],
    };
    assert_eq!(previous.update(strip(960., 1, "终端 A", 2)), Some(2));
    assert_eq!(previous.update(strip(960., 1, "终端 A", 2)), None);
    assert_eq!(previous.update(strip(520., 1, "终端 A", 2)), Some(2));
    assert_eq!(previous.update(strip(520., 1, "终端 B", 2)), Some(2));
    assert_eq!(previous.update(strip(520., 1, "终端 B", 0)), Some(0));
    assert_eq!(previous.update(strip(520., 2, "终端 B", 0)), Some(0));
    assert_eq!(previous.update(strip(520., 2, "终端 B", 0)), None);
    let mut closed = strip(520., 3, "终端 B", 1);
    closed.labels.remove(0);
    assert_eq!(previous.update(closed), Some(1));
}

#[::core::prelude::v1::test]
fn tab_shortening_keeps_whole_graphemes_on_both_sides() {
    let path = "甲👩‍💻/lib/e\u{301}乙";
    let middle = path.find("lib").unwrap();
    assert_eq!(
        shorten_tab(path, "甲👩".len(), path.find('e').unwrap() + 1).as_ref(),
        "甲…乙"
    );
    assert_eq!(
        shorten_tab(path, middle, middle + 3).as_ref(),
        "甲👩‍💻/…/e\u{301}乙"
    );
    assert_eq!(shorten_tab(path, 0, path.len()).as_ref(), "…");
}
