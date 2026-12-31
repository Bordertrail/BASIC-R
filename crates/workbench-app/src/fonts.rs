use super::*;
use workbench_services::appearance::{Choice, Fonts};

#[derive(Default)]
pub(super) struct Typography(pub Fonts, pub(super) bool);
impl Global for Typography {}
pub(super) struct SettingsStore(pub Option<Store>);
impl Global for SettingsStore {}
fn style<T: Styled>(view: T, choice: &Choice) -> T {
    let view = if let Some(name) = &choice.family {
        view.font_family(name.clone())
    } else {
        view
    };
    if let Some(size) = choice.size {
        view.text_size(px(size as f32))
    } else {
        view
    }
}
pub(super) fn apply<T: Styled>(view: T, cx: &App, role: usize) -> T {
    style(view, &cx.global::<Typography>().0.0[role])
}
pub(super) fn interface_height(cx: &App) -> f32 {
    let size = cx.global::<Typography>().0.0[0].size.unwrap_or(13);
    (f32::from(size) * (16. / 13.)).round()
}
pub(super) fn tree_size(cx: &App) -> u8 {
    let choices = &cx.global::<Typography>().0.0;
    choices[2].size.or(choices[0].size).unwrap_or(13)
}
pub(super) fn row_height(cx: &App) -> f32 {
    // Four points above and below the label. A file type mark keeps its
    // own 10 pt face even when the user chooses a smaller tree font.
    let line = ghostty_host::workspace_line_height(true);
    line.max(f32::from(tree_size(cx))).max(12.) + 8.
}
pub(super) fn load(engine: &Engine, store: Option<&Store>, cx: &mut App) {
    let saved = store
        .map(Store::fonts)
        .transpose()
        .unwrap_or_else(|e| {
            eprintln!("读取字体失败 {e}");
            None
        })
        .unwrap_or_default();
    let choice = store
        .map(Store::background_choice)
        .transpose()
        .unwrap_or_else(|e| {
            eprintln!("读取背景失败 {e}");
            None
        })
        .unwrap_or_default();
    let bg = choice.rgb;
    if let Some(store) = store {
        match store.terminal_config() {
            Ok(file) => {
                if engine
                    .update_configured_style(&saved, bg, Some(&file), store.uses_default_files())
                    .is_some()
                {
                    theme::set(choice);
                    cx.set_global(Typography(saved, false));
                    return;
                } else {
                    config_errors::report(engine, cx);
                    eprintln!("终端配置无效，沿用内置配置")
                }
            }
            Err(e) => eprintln!("读取终端配置失败 {e}"),
        }
    }
    if (bg.is_some() || saved != Fonts::default()) && !engine.apply_style(&saved, bg) {
        eprintln!("无法应用字体");
        cx.set_global(Typography::default());
    } else {
        theme::set(choice);
        cx.set_global(Typography(saved, false))
    }
}
#[derive(Clone, Copy)]
pub(super) enum Action {
    Open,
    Role(usize),
    PickFamily(usize),
    PickSize(Option<u8>),
    Defaults,
    Apply,
}
#[derive(Default)]
pub(super) struct Preferences {
    pub draft: Fonts,
    families: Vec<String>,
    pub(super) role: usize,
    pub saving: bool,
    error: Option<String>,
    #[cfg(debug_assertions)]
    pub metrics: [u32; 4],
}
impl Preferences {
    pub(super) fn families(&self) -> impl Iterator<Item = &str> {
        // Preserve a configured font that is no longer installed. Only the
        // active role's missing value belongs in its picker.
        self.draft.0[self.role]
            .family
            .as_ref()
            .filter(|f| !self.families.contains(f))
            .into_iter()
            .chain(self.families.iter())
            .map(String::as_str)
    }
}
impl Workbench {
    pub(super) fn close_fonts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.fonts.saving {
            return;
        }
        self.end_appearance_form(false, cx);
        self.modal = None;
        if let Some(f) = self.previous.take() {
            f.focus(w, cx)
        }
        cx.notify()
    }
    pub(super) fn font_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        use self::Action::*;
        let state = &mut self.fonts;
        if state.saving {
            return;
        }
        state.error = None;
        cx.notify();
        match action {
            Open => {
                state.draft = cx.global::<Typography>().0.clone();
                state.families = self.engine.font_families();
                state.role = 0;
                self.open_modal(Modal::Fonts, w, cx);
                self.open_appearance_form(appearance::Section::Fonts, w, cx);
            }
            Role(i) => state.role = i,
            PickFamily(i) => {
                let family = i
                    .checked_sub(1)
                    .and_then(|index| state.families().nth(index))
                    .map(String::from);
                if i == 0 || family.is_some() {
                    state.draft.0[state.role].family = family;
                }
            }
            PickSize(size) => {
                if size.is_none_or(|n| (8..=Fonts::MAX[state.role]).contains(&n)) {
                    state.draft.0[state.role].size = size;
                }
            }
            Defaults => state.draft = Fonts::default(),
            Apply => self.save_style(Some(self.fonts.draft.clone()), theme::choice(), w, cx),
        }
    }
    pub(super) fn terminal_config(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.modal.is_some() || cx.global::<Typography>().1 {
            return;
        }
        let store = cx.global::<SettingsStore>().0.clone();
        let Some(store) = store else { return };
        self.notice = match store.terminal_config() {
            Err(e) => e.to_string(),
            Ok(path) if open => {
                if self
                    .engine
                    .file_action(&path, ghostty_host::FileAction::TextEditor)
                {
                    String::new()
                } else {
                    "无法打开终端配置".into()
                }
            }
            Ok(path) => reload_config(&self.engine, &path, cx),
        };
        cx.notify()
    }
    fn style_error(&mut self, message: String) {
        if self.modal == Some(Modal::Fonts) {
            self.fonts.error = Some(message)
        } else {
            self.background.error = Some(message)
        }
    }
    pub(super) fn save_style(
        &mut self,
        fonts: Option<Fonts>,
        choice: workbench_services::appearance::WindowColor,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = cx.global::<SettingsStore>().0.clone();
        let Some(store) = store else {
            return self.style_error(tr("无法访问偏好设置目录").into());
        };
        if cx.global::<Typography>().1 {
            return self.style_error(tr("其他窗口正在保存外观设置").into());
        }
        let draft = fonts
            .clone()
            .unwrap_or_else(|| cx.global::<Typography>().0.clone());
        if !self.engine.apply_style(&draft, choice.rgb) {
            return self.style_error(
                tr(if fonts.is_some() {
                    "无法应用字体设置。"
                } else {
                    "无法应用外观设置"
                })
                .into(),
            );
        }
        self.fonts.saving = true;
        cx.global_mut::<Typography>().1 = true;
        let engine = self.engine.clone();
        let owner = w.window_handle().downcast::<Workbench>().unwrap();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match fonts {
                        Some(f) => store.save_fonts(f),
                        None => store.save_background_choice(choice),
                    }
                })
                .await;
            // The application must finish (or roll back) its style change even
            // when the originating workbench closes during the disk write.
            cx.update(|cx| {
                cx.global_mut::<Typography>().1 = false;
                if result.is_ok() {
                    theme::set(choice);
                    cx.set_global(Typography(draft, false));
                } else {
                    engine.apply_style(&cx.global::<Typography>().0, theme::current());
                }
                let _ = owner.update(cx, |s, w, cx| {
                    s.fonts.saving = false;
                    if let Err(e) = result {
                        s.style_error(e.to_string());
                    } else if s.modal == Some(Modal::Fonts) {
                        s.close_fonts(w, cx)
                    } else if s.background.custom {
                        s.close_background(w, cx)
                    }
                    cx.notify();
                });
                cx.defer(refresh_style);
            });
        })
        .detach()
    }
    pub(super) fn font_sheet(&self, cx: &Context<Self>) -> Div {
        use self::Action::*;
        let state = &self.fonts;
        let current = &state.draft.0[state.role];
        let row = || div().flex().items_center().gap(px(8.)).w_full();
        let mut roles = div()
            .flex()
            .flex_1()
            .bg(appearance::segment_fill(false))
            .rounded(px(6.))
            .p(px(1.));
        for (i, name) in ["界面", "标签页", "文件树", "编辑器", "终端"]
            .into_iter()
            .enumerate()
        {
            roles = roles.child(
                self.style_control(["interface", "tabs", "files", "editor", "terminal"][i])
                    .id(("font-area", i))
                    .role(gpui::Role::Button)
                    .aria_label(tr(name))
                    .aria_selected(state.role == i)
                    .flex_1()
                    .text_center()
                    .py(px(2.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(state.role == i, |d| {
                        d.bg(appearance::segment_fill(true)).shadow_sm()
                    })
                    .when(state.role != i, |d| d.hover(|d| d.bg(theme::rule())))
                    .child(tr(name))
                    .on_click(cx.listener(move |s, _, w, cx| s.act(Op::Font(Role(i)), w, cx))),
            );
        }
        let roles = row().child(tr("应用区域")).child(roles);
        let sample = [
            "文件    Git    项目工具",
            "我的项目    项目工具",
            "README.md    src    pom.xml",
            "42  let filename = \"README.md\"",
            "$ git status --short",
        ][state.role];
        let picker = |title, value: String, target| {
            row().child(tr(title)).child(appearance::popup(
                self.style_picker(target, cx).aria_label(tr(title)),
                value,
                cx,
            ))
        };
        let mut preview = div()
            .truncate()
            .p(px(9.))
            .bg(theme::surface(PANEL))
            .border_1()
            .border_color(theme::rule());
        match state.role {
            3 | 4 => {
                let (family, size) = self
                    .shells
                    .get(self.active)
                    .and_then(|p| p.leftmost().surface_font())
                    .unwrap_or(("Menlo".into(), 13.));
                preview = preview.font_family(family).text_size(px(size))
            }
            0 | 1 => preview = preview.font_family(".SystemUIFont").text_size(px(13.)),
            _ => {}
        }
        div()
            .flex()
            .flex_col()
            .w(px(535.))
            .relative()
            .p(px(18.))
            .gap(px(14.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(language::fonts_title()),
            )
            .child(roles)
            .child(picker(
                "字体",
                current.family.clone().unwrap_or_else(|| tr("默认").into()),
                appearance::Picker::Family,
            ))
            .child(picker(
                "字号",
                current
                    .size
                    .map(|n| format!("{n} pt"))
                    .unwrap_or_else(|| tr("默认").into()),
                appearance::Picker::Size,
            ))
            .child(
                style(preview, current)
                    .line_height(relative(16. / 13.))
                    .child(tr(sample)),
            )
            .when_some(state.error.clone(), |d, e| {
                d.child(div().text_color(theme::foreground(0xf29a97)).child(e))
            })
            .child(
                row()
                    .when(state.saving, |d| d.child(tr("保存中…")))
                    .when(!state.saving, |d| {
                        d.child(self.style_button(
                            "default-font",
                            "恢复默认设置",
                            false,
                            state.draft != Fonts::default(),
                            Op::Font(Defaults),
                            cx,
                        ))
                        .child(div().flex_1())
                        .child(self.style_button(
                            "cancel-font",
                            "取消",
                            false,
                            true,
                            Op::Escape,
                            cx,
                        ))
                        .child(self.style_button(
                            "apply-font",
                            "应用",
                            true,
                            true,
                            Op::Font(Apply),
                            cx,
                        ))
                    }),
            )
    }
}

pub(super) fn sync_appearance(engine: &Engine, cx: &mut App) {
    if !cx.global::<Typography>().1 && engine.sync_appearance(theme::current().is_some()) {
        theme::set(theme::choice());
        cx.defer(refresh_style);
    }
}

fn refresh_style(cx: &mut App) {
    for window in projects::windows(cx) {
        let _ = window.update(cx, |s, _, cx| {
            s.schedule_highlight(cx);
            s.refresh_preview_style(cx);
            cx.notify()
        });
    }
    cx.refresh_windows()
}

pub(super) fn interface_caption<T: Styled>(view: T, cx: &App) -> T {
    let interface = &cx.global::<Typography>().0.0[0];
    style(view, interface).text_size(px(
        interface.size.unwrap_or(13).saturating_sub(2).max(8) as f32
    ))
}

pub(super) fn caption<T: Styled>(view: T, cx: &App) -> T {
    let interface = &cx.global::<Typography>().0.0[0];
    if interface == &Choice::default() {
        view.font_family(ghostty_host::system_monospace())
            .text_size(px(11.))
    } else {
        interface_caption(view, cx)
    }
}

// Defer until the application-wide appearance write completes, even if
// there is no key window to receive a GPUI action.
pub(super) fn reload_requested(engine: &Engine, cx: &mut App) -> bool {
    if cx.global::<Typography>().1 {
        return false;
    }
    let Some(store) = cx.global::<SettingsStore>().0.clone() else {
        return true;
    };
    match store.terminal_config() {
        Ok(path) => {
            let result = reload_config(engine, &path, cx);
            log::info!("{result}");
        }
        Err(e) => log::error!("读取终端配置失败 {e}"),
    }
    true
}
pub(super) fn reload_config(engine: &Engine, path: &std::path::Path, cx: &mut App) -> String {
    if cx.global::<Typography>().1 {
        return tr("其他窗口正在保存外观设置").into();
    }
    let choice = theme::choice();
    if engine
        .update_configured_style(
            &cx.global::<Typography>().0,
            choice.rgb,
            Some(path),
            cx.global::<SettingsStore>()
                .0
                .as_ref()
                .is_some_and(Store::uses_default_files),
        )
        .is_some()
    {
        theme::set(choice);
        menu::sync_keys(cx);
        cx.defer(refresh_style);
        config_errors::clear(cx);
        ordinary::restore::refresh_policy(cx);
        menu::refresh(cx);
        "已重新载入终端配置".into()
    } else {
        config_errors::report(engine, cx);
        "终端配置无效，保留现有配置".into()
    }
}
