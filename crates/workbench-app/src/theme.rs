// GPUI paints all workbench windows on the main thread. Cache contrast corrections
// per application background so a long tree does not repeat the color search.
use super::*;
use std::{cell::RefCell, collections::HashMap};
use workbench_services::appearance::{PRESETS, WindowColor, parse_hex, readable, tint};
#[derive(Default)]
struct Cache {
    background: Option<u32>,
    custom: bool,
    base: Option<u32>,
    ink: u32,
    colors: HashMap<u32, u32>,
}
thread_local! {static COLORS:RefCell<Cache>=RefCell::default();}
pub(super) fn set(choice: WindowColor) {
    let (base, ink) = ghostty_host::terminal_colors();
    COLORS.with_borrow_mut(|v| {
        *v = Cache {
            background: choice.rgb,
            custom: choice.custom,
            base: (base != 0x181b21).then_some(base),
            ink,
            ..Default::default()
        }
    })
}
pub(super) fn choice() -> WindowColor {
    COLORS.with_borrow(|v| WindowColor {
        rgb: v.background,
        custom: v.custom,
    })
}
pub(super) fn current() -> Option<u32> {
    COLORS.with_borrow(|v| v.background)
}
pub(super) fn effective() -> Option<u32> {
    COLORS.with_borrow(|v| v.background.or(v.base))
}
pub(super) fn foreground(color: u32) -> Rgba {
    COLORS.with_borrow_mut(|v| match v.background.or(v.base) {
        None => rgb(color),
        Some(bg) if matches!(color, INK | DIM) => {
            if v.background.is_none() && bg & 0x808080 == 0 {
                rgb(color)
            } else if color == DIM {
                rgb(v.ink).opacity(0.72)
            } else {
                rgb(v.ink)
            }
        }
        Some(bg) => rgb(*v
            .colors
            .entry(color)
            .or_insert_with(|| readable(color, tint(bg, 7)))),
    })
}
pub(super) fn rule() -> Rgba {
    let mut c = foreground(INK);
    c.a = 0.12;
    c
}
pub(super) fn surface(color: u32) -> Rgba {
    let Some(bg) = effective() else {
        return rgb(color);
    };
    if matches!(color, BG | PANEL | 0x242831) {
        if current().is_none() && chrome::dark() {
            return rgb(color);
        }
        if color != BG {
            return rgb(bg);
        }
        let target = if chrome::dark() { 0 } else { 170 };
        return rgb([16, 8, 0].into_iter().fold(0u32, |result, shift| {
            result * 256 + (((bg >> shift) & 255u32) * 68 + target * 32 + 50) / 100
        }));
    }
    if color == INK {
        return foreground(color);
    }
    rgb(tint(
        bg,
        match color {
            0x242933 => 5,
            0x303743 | 0x2d3440 => 9,
            0x355b81 | 0x223c3c => 16,
            _ => 12,
        },
    ))
}
pub(super) fn css() -> String {
    let (background, ink) = COLORS.with_borrow(|v| match v.background.or(v.base) {
        Some(bg) if v.background.is_some() || bg & 0x808080 != 0 => (bg, v.ink),
        _ => (PANEL, INK),
    });
    format!(":root{{background:#{background:06x};color:#{ink:06x}}}")
}
#[derive(Clone, Copy)]
pub(super) enum Action {
    Language,
    Background,
    Preset(usize),
    Custom,
    Apply,
}
#[derive(Default)]
pub(super) struct Sheet {
    pub custom: bool,
    pub direct: bool,
    well: u32,
    value: String,
    pub error: Option<String>,
}
impl Workbench {
    pub(super) fn poll_background(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.background.custom || self.fonts.saving {
            return;
        }
        let well = self.settings.wells[0].color();
        if well <= 0xffffff && well != self.background.well {
            self.background.well = well;
            self.background.value = format!("#{well:06X}");
            self.settings
                .input
                .set_query("#1E1E2E", Some(&self.background.value));
            cx.notify()
        }
        if let Some((input, command)) = self.settings.input.query() {
            if input != self.background.value {
                if let Some(c) = parse_hex(&input) {
                    self.settings.wells[0].set_color(Some(c));
                    self.background.well = c;
                }
                self.background.value = input;
                self.background.error = None;
                cx.notify()
            }
            match command {
                2 => self.act(Op::Confirm, w, cx),
                3 => self.act(Op::Escape, w, cx),
                _ => {}
            }
        }
    }
    pub(super) fn close_background(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.fonts.saving {
            return;
        }
        if self.background.custom {
            self.settings.wells[0].set_color(None);
            self.end_appearance_form(true, cx);
            let direct = self.background.direct;
            self.background = Sheet::default();
            if !direct {
                cx.notify();
                return;
            }
        } else {
            self.end_appearance_form(false, cx);
        }
        self.modal = None;
        if let Some(f) = self.previous.take() {
            f.focus(w, cx)
        }
        cx.notify()
    }
    pub(super) fn theme_action(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) {
        use self::Action::*;
        if self.fonts.saving {
            return;
        }
        self.background.error = None;
        cx.notify();
        let selection = match a {
            Language => {
                self.close_background(w, cx);
                clipboard::settings::open(cx);
                return;
            }
            Background => {
                self.background = Sheet::default();
                self.open_modal(Modal::Background, w, cx);
                self.open_appearance_form(appearance::Section::Background, w, cx);
                return;
            }
            Custom => {
                self.settings.input.query_help("");
                let c = u32::from(surface(PANEL)) >> 8;
                self.background = Sheet {
                    well: c,
                    custom: true,
                    direct: self.background.direct,
                    value: format!("#{c:06X}"),
                    ..Default::default()
                };
                self.settings.wells[0].set_color(Some(c));
                self.settings
                    .input
                    .set_query("#1E1E2E", Some(&self.background.value));
                self.open_appearance_form(appearance::Section::Custom, w, cx);
                return;
            }
            Apply if !self.background.custom => return self.close_background(w, cx),
            Apply => {
                let Some((text, _)) = self.settings.input.query() else {
                    return;
                };
                let Some(c) = parse_hex(&text) else {
                    self.background.error = Some(tr("请输入六位十六进制颜色值").into());
                    return;
                };
                WindowColor::hex(c)
            }
            Preset(i) => PRESETS[i].1.into(),
        };
        self.save_style(None, selection, w, cx)
    }
    pub(super) fn background_sheet(&self, custom: bool, cx: &Context<Self>) -> Div {
        use self::Action::*;
        let state = &self.background;
        let row = || div().flex().items_center().gap(px(8.)).w_full();
        let mut panel = div()
            .flex()
            .flex_col()
            .rounded(px(RADIUS))
            .bg(appearance::sheet_fill())
            .relative();
        if custom {
            let valid = parse_hex(&state.value).is_some();
            panel = panel
                .p(px(20.))
                .gap(px(14.))
                .w(px(310.))
                .child(row().child(tr("窗口背景")).child(self.style_well(0)))
                .child(row().child(self.appearance_input(cx)))
                .child(
                    row()
                        .justify_end()
                        .child(self.style_button(
                            "cancel-bg",
                            "取消",
                            false,
                            !self.fonts.saving,
                            Op::Escape,
                            cx,
                        ))
                        .child(self.style_button(
                            "apply-bg",
                            "应用",
                            true,
                            valid && !self.fonts.saving,
                            Op::Theme(Apply),
                            cx,
                        )),
                );
        } else {
            panel = panel
                .p(px(24.))
                .gap(px(18.))
                .w(px(240.))
                .items_center()
                .child(
                    self.style_picker(appearance::Picker::Background, cx)
                        .aria_label(tr("窗口背景"))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .cursor_pointer()
                        .child(
                            div()
                                .rounded_full()
                                .size(px(12.))
                                .bg(surface(PANEL))
                                .border_1()
                                .border_color(foreground(INK).opacity(0.55)),
                        )
                        .child(tr("背景"))
                        .child(chrome::icon("chevron.down", chrome::muted(), 8))
                        .tooltip(finder::help("更改所有 BASIC-R 窗口的背景")),
                )
                .child(self.style_button(
                    "done-bg",
                    "完成",
                    true,
                    !self.fonts.saving,
                    Op::Theme(Apply),
                    cx,
                ));
        }
        if state.custom == custom
            && let Some(error) = &state.error
        {
            panel = panel.child(div().text_color(foreground(0xf29a97)).child(error.clone()))
        }
        panel
    }
}
