use super::*;
mod host;
mod menus;
pub(crate) use host::Section;
pub(crate) use menus::Picker;
use workbench_services::appearance::Colors;
// These controls share the metrics of the bordered pickers in the
// appearance sheets. The preview swatches still use the project palette.
pub(super) fn field_focus_ring(focus: FocusHandle, radius: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            if w.is_window_active() && focus.is_focused(w) {
                w.paint_quad(gpui::quad(
                    bounds.dilate(px(2.)),
                    px(radius),
                    gpui::transparent_black(),
                    px(3.),
                    rgba(ghostty_host::keyboard_focus_color(chrome::dark())),
                    gpui::BorderStyle::Solid,
                ));
            }
        },
    )
    .absolute()
    .inset_0()
}

pub(super) fn dialog_button(
    id: &'static str,
    label: &'static str,
    primary: bool,
    enabled: bool,
    control: Rgba,
    cx: &App,
) -> Stateful<Div> {
    let ink = if chrome::dark() { 0xe3e3e3 } else { 0x222222 };
    let height = (fonts::interface_height(cx) + 4.).max(20.);
    let fill = if primary && enabled {
        rgb(ghostty_host::system_accent())
    } else {
        control
    };
    div()
        .control_id(id)
        .role(Role::Button)
        .aria_label(label)
        .aria_disabled(!enabled)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px(px(8.))
        .h(px(height))
        .rounded(px(5.))
        .shadow_sm()
        .bg(fill)
        .text_color(rgb(if primary && enabled { 0xffffff } else { ink }))
        .when(!enabled, |d| {
            d.opacity(0.5).text_color(rgb(ink).opacity(0.65))
        })
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(move |d| d.bg(fill.blend(rgb(ink).opacity(0.06))))
                .active(|d| d.opacity(0.7))
        })
        .child(label)
}

pub(super) fn sheet_fill() -> Rgba {
    rgb(if chrome::dark() { 0x22211f } else { 0xf5f5f5 })
}

pub(super) fn control_fill() -> Rgba {
    rgb(if chrome::dark() { 0x595957 } else { 0xffffff })
}

pub(super) fn segment_fill(selected: bool) -> Rgba {
    rgb(match (chrome::dark(), selected) {
        (true, true) => 0x62615f,
        (true, false) => 0x2d2c2a,
        (false, true) => 0xffffff,
        (false, false) => 0xe6e6e6,
    })
}

pub(super) fn popup(control: Stateful<Div>, value: String, cx: &App) -> Stateful<Div> {
    control
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .h(px((fonts::interface_height(cx) + 4.).max(20.)))
        .pl(px(8.))
        .pr(px(2.))
        .rounded(px(5.))
        .bg(control_fill())
        .shadow_sm()
        .child(div().flex_1().truncate().child(value))
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded(px(4.))
                .bg(rgb(ghostty_host::system_accent()))
                .child(chrome::icon("chevron.up.chevron.down", 0xffffff, 7)),
        )
}

pub(super) struct Palette(pub Colors);
impl Global for Palette {}
pub(super) fn label(palette: &Colors, name: String, dir: bool) -> (StyledText, Option<u32>) {
    let bg = theme::effective().unwrap_or(PANEL);
    let matched = palette
        .match_name(&name, dir)
        .map(|(start, c)| (start, workbench_services::appearance::display_color(c, bg)));
    let end = name.len();
    let style = matched.map(|(start, c)| {
        (
            start..end,
            HighlightStyle {
                color: Some(
                    Rgba {
                        r: c[0] as f32,
                        g: c[1] as f32,
                        b: c[2] as f32,
                        a: 1.,
                    }
                    .into(),
                ),
                ..Default::default()
            },
        )
    });
    (
        StyledText::new(name).with_highlights(style),
        matched.map(|v| workbench_services::appearance::to_hex(v.1)),
    )
}
#[derive(Clone, Copy)]
pub(super) enum Action {
    Colors,
    Mode(bool),
    Pick(usize),
    Add,
    Reset,
    Theme,
    Defaults,
    Apply,
}
pub(super) struct Settings {
    sheets: host::Sheets,
    pub draft: Colors,
    pub input: Pane,
    pub wells: [Pane; 2],
    active: String,
    menu: Option<menus::Pending>,
    frames: menus::Frames,
    #[cfg(debug_assertions)]
    fixture_pick: Option<usize>,
    pub(super) valid: bool,
    pub saving: bool,
    error: Option<String>,
}
fn folder_default() -> u32 {
    let c = theme::foreground(INK);
    workbench_services::appearance::to_hex([c.r as f64, c.g as f64, c.b as f64])
}
impl Settings {
    pub fn new(input: Pane, wells: [Pane; 2]) -> Self {
        Self {
            input,
            wells,
            sheets: Default::default(),
            draft: Default::default(),
            active: "md".into(),
            menu: None,
            frames: Default::default(),
            #[cfg(debug_assertions)]
            fixture_pick: None,
            valid: false,
            saving: false,
            error: None,
        }
    }
    fn load(&mut self, colors: Colors) {
        self.draft = colors;
        self.active = "md".into();
        self.input.set_query(".ext", Some(""));
        self.input.query_help(tr("输入一个扩展名，例如 .md"));
        self.valid = false;
        self.menu = None;
        self.error = None;
        self.sync()
    }
    fn sync(&self) {
        self.wells[0].set_color(self.draft.get(&self.active));
        self.wells[1].set_color(Some(self.draft.folder.unwrap_or_else(folder_default)));
    }
    fn update(&mut self) -> bool {
        let value = self.wells[0].color();
        let folder = self.wells[1].color();
        let changed = value <= 0xffffff && Some(value) != self.draft.get(&self.active);
        let recolored =
            folder <= 0xffffff && folder != self.draft.folder.unwrap_or_else(folder_default);
        if changed {
            self.draft.set(&self.active, Some(value))
        }
        if recolored {
            self.draft.folder = Some(folder)
        }
        changed || recolored
    }
}
impl Workbench {
    pub(super) fn poll_colors(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.saving {
            return;
        }
        if self.settings.update() {
            cx.notify()
        }
        let event = self.settings.input.query();
        let valid = event
            .as_ref()
            .is_some_and(|(text, _)| Colors::normalize(text).is_some());
        if valid != self.settings.valid {
            self.settings.valid = valid;
            cx.notify();
        }
        match event {
            Some((_, 2)) if valid => self.color_action(Action::Add, w, cx),
            Some((_, 3)) => self.act(Op::Escape, w, cx),
            _ => {}
        }
    }
    pub(super) fn close_colors(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.saving {
            return;
        }
        for well in &self.settings.wells {
            well.set_color(None)
        }
        self.end_appearance_form(false, cx);
        self.modal = None;
        if let Some(focus) = self.previous.take() {
            focus.focus(w, cx)
        }
        cx.notify()
    }
    pub(super) fn color_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        use self::Action::*;
        let state = &mut self.settings;
        if state.saving {
            return;
        }
        if self.modal == Some(Modal::FileColors) {
            state.update();
        }
        state.error = None;
        cx.notify();
        match action {
            Colors => {
                state.load(cx.global::<Palette>().0.clone());
                self.open_modal(Modal::FileColors, w, cx);
                self.open_appearance_form(Section::Colors, w, cx);
            }
            Mode(suffix) => state.draft.suffix_only = suffix,
            Pick(i) => {
                if let Some(ext) = state.draft.extensions().get(i) {
                    state.active = ext.clone();
                    state.menu = None;
                    state.sync();
                }
            }
            Add => {
                let Some((text, _)) = state.input.query() else {
                    return;
                };
                let Some(key) = workbench_services::appearance::Colors::normalize(&text) else {
                    state.error = Some(tr("输入一个扩展名，例如 .md").into());
                    return;
                };
                if state.draft.get(&key).is_none() {
                    state.draft.set(&key, Some(0x92b9ff))
                }
                state.active = key;
                state.menu = None;
                state.input.set_query(".ext", Some(""));
                state.valid = false;
                state.sync()
            }
            Reset => {
                state.draft.set(&state.active, None);
                if state.draft.get(&state.active).is_none() {
                    state.active = "md".into()
                }
                state.sync()
            }
            Theme => {
                state.draft.folder = None;
                state.sync()
            }
            Defaults => state.load(Default::default()),
            Apply => {
                let store = match self.mode {
                    super::Mode::Interactive => projects::store(),
                    super::Mode::EditTest => Some(Store::new(self.session.root.join(".git/prefs"))),
                    _ => None,
                };
                let Some(store) = store else {
                    state.error = Some(tr("无法访问偏好设置目录").into());
                    return;
                };
                if cx.global::<fonts::Typography>().1 {
                    state.error = Some(tr("其他窗口正在保存外观设置").into());
                    return;
                }
                let draft = state.draft.clone();
                state.saving = true;
                state.menu = None;
                cx.global_mut::<fonts::Typography>().1 = true;
                let owner = w.window_handle().downcast::<Workbench>().unwrap();
                cx.spawn(async move |_, cx| {
                    let saved = draft.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move { store.save_colors(saved) })
                        .await;
                    cx.update(|cx| {
                        cx.global_mut::<fonts::Typography>().1 = false;
                        if result.is_ok() {
                            cx.set_global(Palette(draft));
                            cx.refresh_windows();
                        }
                        let _ = owner.update(cx, |s, w, cx| {
                            s.settings.saving = false;
                            match result {
                                Ok(()) => s.close_colors(w, cx),
                                Err(e) => s.settings.error = Some(e.to_string()),
                            }
                            cx.notify()
                        });
                    });
                })
                .detach();
            }
        }
    }
    pub(super) fn style_button(
        &self,
        id: &'static str,
        title: &'static str,
        primary: bool,
        enabled: bool,
        op: Op,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let fill = if primary {
            rgb(ghostty_host::system_accent())
        } else {
            control_fill()
        };
        self.style_control(id)
            .id(id)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .role(Role::Button)
            .aria_label(tr(title))
            .h(px((fonts::interface_height(cx) + 4.).max(20.)))
            .px(px(8.))
            .rounded(px(5.))
            .shadow_sm()
            .bg(fill)
            .text_color(if primary {
                rgb(0xffffff)
            } else {
                theme::foreground(INK)
            })
            .when(!enabled, |d| {
                d.opacity(0.5)
                    .text_color(theme::foreground(INK).opacity(0.65))
            })
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(move |d| d.bg(fill.blend(theme::foreground(INK).opacity(0.06))))
                    .active(|d| d.opacity(0.7))
                    .on_click(cx.listener(move |s, _, w, cx| s.act(op, w, cx)))
            })
            .child(tr(title))
    }
    pub(super) fn style_well(&self, index: usize) -> Div {
        // AppKit draws a bordered well inset 3 pt horizontally and 2 pt
        // vertically. Keep the visible bezel aligned to the picker row.
        div().flex_none().relative().w(px(44.)).h(px(23.)).child(
            div()
                .absolute()
                .left(px(-3.))
                .top(px(-2.))
                .w(px(50.))
                .h(px(27.))
                .child(self.settings.wells[index].view.clone()),
        )
    }

    pub(super) fn appearance_input(&self, cx: &Context<Self>) -> Div {
        let focus = self.settings.input.view.focus_handle(cx);
        let radius = if self.background.custom { 3. } else { 7. };
        div()
            .flex_1()
            .min_w_0()
            .relative()
            .h(px((fonts::interface_height(cx) + 6.).max(22.)))
            .child(field_focus_ring(focus, radius))
            .p(px(1.))
            .child(self.settings.input.view.clone())
    }

    pub(super) fn colors_sheet(&self, cx: &Context<Self>) -> Div {
        use self::Action::*;
        let state = &self.settings;
        let colors = &state.draft;
        let row = || div().flex().items_center().w_full().gap(px(12.));
        let button = |id, title, action| {
            let enabled = match action {
                Reset => colors.overridden(&state.active),
                Theme => colors.folder.is_some(),
                Defaults => *colors != Default::default(),
                Add => state.valid,
                _ => true,
            };
            self.style_button(
                id,
                title,
                matches!(action, Apply),
                enabled && !state.saving,
                Op::Color(action),
                cx,
            )
        };
        let (example, tint) = label(colors, format!("example.{}", state.active), false);
        let (src, folder) = label(colors, "src".to_owned(), true);
        let segment = |id: &'static str, title: &'static str, suffix: bool| {
            let selected = colors.suffix_only == suffix;
            self.style_control(id)
                .id(id)
                .role(Role::Button)
                .aria_label(tr(title))
                .aria_selected(selected)
                .flex_1()
                .text_center()
                .py(px(2.))
                .rounded(px(4.))
                .cursor_pointer()
                .when(selected, |d| d.bg(segment_fill(true)).shadow_sm())
                .when(!selected, |d| d.hover(|d| d.bg(theme::rule())))
                .child(tr(title))
                .on_click(cx.listener(move |s, _, w, cx| s.act(Op::Color(Mode(suffix)), w, cx)))
        };
        div()
            .flex()
            .flex_col()
            .w(px(490.))
            .p(px(18.))
            .gap(px(14.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("文件树配色")),
            )
            .child(
                row().gap(px(8.)).child(tr("配色方式")).child(
                    div()
                        .flex()
                        .flex_1()
                        .p(px(1.))
                        .rounded(px(6.))
                        .bg(segment_fill(false))
                        .child(segment("whole", "完整文件名", false))
                        .child(segment("suffix", "标记和扩展名", true)),
                ),
            )
            .child(
                row()
                    .child(
                        div()
                            .max_w(px(205.))
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(tr("扩展名"))
                            .child(popup(
                                self.style_picker(Picker::Extension, cx)
                                    .aria_label(tr("扩展名")),
                                format!(".{}", state.active),
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .items_center()
                            .child(tr("颜色"))
                            .child(self.style_well(0)),
                    )
                    .child(button("reset-ext", "恢复颜色", Reset)),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(self.appearance_input(cx))
                    .child(button("add-ext", "添加扩展名", Add)),
            )
            .child(
                fonts::apply(row().gap(px(7.)).p(px(7.)), cx, 2)
                    .bg(theme::surface(PANEL))
                    .border_1()
                    .border_color(theme::rule())
                    .child(
                        div()
                            .text_color(tint.map(rgb).unwrap_or_else(|| theme::foreground(DIM)))
                            .child("·"),
                    )
                    .child(div().truncate().child(example)),
            )
            .child(div().h(px(1.)).w_full().bg(theme::rule()))
            .child(
                row()
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .items_center()
                            .child(tr("文件夹颜色"))
                            .child(self.style_well(1)),
                    )
                    .child(button("theme-folder", "使用主题颜色", Theme))
                    .child(div().flex_1())
                    .child(
                        fonts::apply(div().flex().gap(px(7.)).px(px(8.)).py(px(4.)), cx, 2)
                            .bg(theme::surface(PANEL))
                            .child(
                                div()
                                    .text_color(
                                        folder.map(rgb).unwrap_or_else(|| theme::foreground(DIM)),
                                    )
                                    .child("▸"),
                            )
                            .child(src),
                    ),
            )
            .when_some(state.error.clone(), |d, e| {
                d.child(div().text_color(theme::foreground(0xf29a97)).child(e))
            })
            .child(
                row()
                    .gap(px(8.))
                    .when(state.saving, |d| d.child(tr("保存中…")))
                    .when(!state.saving, |d| {
                        d.child(button("reset-palette", "恢复默认设置", Defaults))
                            .child(div().flex_1())
                            .child(self.style_button(
                                "color-cancel",
                                "取消",
                                false,
                                true,
                                Op::Escape,
                                cx,
                            ))
                            .child(button("color-apply", "应用", Apply))
                    }),
            )
    }
}
