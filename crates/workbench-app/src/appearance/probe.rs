//! Click the rendered controls, not the actions. AppKit receives the selection
//! by menu index on the real NSMenu, in this isolated fixture build only.
use super::*;
use crate::fixture::click;
use workbench_services::appearance::Fonts;

impl Workbench {
    pub(crate) fn appearance_failure(&self, n: u32) {
        eprintln!(
            "Appearance timeout at={n} colors={} fonts={} background={} nested={} saved={} active={} suffix={} valid={} role={} choice={:?} pending={} error={:?}",
            self.modal == Some(Modal::FileColors),
            self.modal == Some(Modal::Fonts),
            self.modal == Some(Modal::Background),
            self.background.custom,
            !self.fonts.saving && !self.settings.saving,
            self.settings.active,
            self.settings.draft.suffix_only,
            self.settings.valid,
            self.fonts.role,
            self.fonts.draft.0[self.fonts.role],
            self.settings.menu.is_some(),
            (&self.settings.error, &self.background.error)
        );
    }
    fn click_appearance(
        &mut self,
        id: &'static str,
        choice: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(frame) = self.settings.frames.borrow().get(id).copied() else {
            return false;
        };
        let p = frame.center();
        let child = self.settings.sheets.front();
        if id == "appearance" {
            if child.is_some() || self.modal.is_some() || p.x >= w.viewport_size().width {
                return false;
            }
            self.settings.fixture_pick = choice;
            click(p, 1, w, cx);
        } else {
            let Some(presentation) = child else {
                return false;
            };
            let ok = presentation
                .child
                .update(cx, |_, v, cx| {
                    let size = v.viewport_size();
                    if p.x < px(0.) || p.y < px(0.) || p.x >= size.width || p.y >= size.height {
                        return false;
                    }
                    click(p, 1, v, cx);
                    v.defer(cx, |v, cx| {
                        v.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: point(px(5.), px(5.)),
                                ..Default::default()
                            }),
                            cx,
                        );
                    });
                    true
                })
                .unwrap_or(false);
            if !ok {
                return false;
            }
            self.settings.fixture_pick = choice;
        }
        eprintln!("Appearance click {id} at={p:?} choose={choice:?}");
        true
    }
    pub(crate) fn appearance_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings.saving || self.fonts.saving || self.settings.menu.is_some() {
            return false;
        }
        if matches!(
            self.modal,
            Some(Modal::Background | Modal::FileColors | Modal::Fonts)
        ) && !self.style_ready(cx)
        {
            return false;
        }
        macro_rules! press {
            ($id:literal) => {
                self.click_appearance($id, None, w, cx)
            };
            ($id:literal,$index:expr) => {
                self.click_appearance($id, Some($index), w, cx)
            };
        }
        macro_rules! shot {
            ($label:expr) => {{
                self.capture_style($label, cx);
                true
            }};
        }
        let store = Store::new(self.session.root.join(".git/prefs"));
        match n {
            1 => {
                self.shells[0].view.focus_handle(cx).focus(w, cx);
                true
            }
            2 => self.shells[0].view.focus_handle(cx).is_focused(w) && press!("appearance", 2),
            3 => {
                self.modal == Some(Modal::FileColors)
                    && self.settings.draft == Colors::default()
                    && self.settings.active == "md"
                    && !self.settings.valid
                    && shot!(c"colors-default")
            }
            4 => {
                self.settings.input.set_query(".ext", Some("A\u{200b}B"));
                true
            }
            5 => !self.settings.valid && shot!(c"colors-invalid"),
            6 => press!("add-ext"),
            7 => {
                if self.settings.active != "md"
                    || self.settings.valid
                    || self.settings.draft != Colors::default()
                {
                    return false;
                }
                self.settings.input.set_query(".ext", Some(" .KT "));
                true
            }
            8 => self.settings.valid && press!("add-ext"),
            9 => {
                if self.settings.active != "kt"
                    || self.settings.valid
                    || self.settings.draft.get("kt") != Some(0x92b9ff)
                {
                    return false;
                }
                self.settings.wells[0].set_color(Some(0xf6a273));
                self.settings.wells[1].set_color(Some(0x77c4b8));
                press!("suffix")
            }
            10 => {
                self.settings.draft.get("kt") == Some(0xf6a273)
                    && self.settings.draft.folder == Some(0x77c4b8)
                    && self.settings.draft.suffix_only
                    && shot!(c"colors-added")
            }
            11 | 12 => {
                if n == 12
                    && (self.settings.active != "sql"
                        || Some(self.settings.wells[0].color()) != self.settings.draft.get("sql"))
                {
                    return false;
                }
                let key = if n == 11 { "sql" } else { "kt" };
                let Some(index) = self
                    .settings
                    .draft
                    .extensions()
                    .iter()
                    .position(|k| k == key)
                else {
                    return false;
                };
                press!("ext", index)
            }
            13 => {
                self.settings.active == "kt"
                    && self.settings.wells[0].color() == 0xf6a273
                    && press!("color-apply")
            }
            14 => {
                let colors = &cx.global::<Palette>().0;
                self.modal.is_none()
                    && self.shells[0].view.focus_handle(cx).is_focused(w)
                    && colors.get("kt") == Some(0xf6a273)
                    && colors.folder == Some(0x77c4b8)
                    && colors.suffix_only
                    && store.colors().as_ref().ok() == Some(colors)
                    && press!("appearance", 2)
            }
            15 => {
                if self.modal != Some(Modal::FileColors) {
                    return false;
                }
                self.settings.input.set_query(".ext", Some("KT"));
                self.settings.input.fixture_query_return()
            }
            16 => {
                self.settings.active == "kt"
                    && self.settings.wells[0].color() == 0xf6a273
                    && press!("reset-ext")
            }
            17 => {
                self.settings.active == "md"
                    && self.settings.draft.get("kt").is_none()
                    && press!("theme-folder")
            }
            18 => {
                self.settings.draft.folder.is_none()
                    && self.settings.draft.suffix_only
                    && press!("reset-palette")
            }
            19 => self.settings.draft == Colors::default() && shot!(c"colors-reset"),
            20 => press!("color-cancel"),
            21 => {
                if self.modal.is_some()
                    || store.colors().ok().as_ref() != Some(&cx.global::<Palette>().0)
                    || cx.global::<Palette>().0.get("kt") != Some(0xf6a273)
                {
                    return false;
                }
                eprintln!(
                    "Appearance colors add=true normalize=true selection=true reset=true commit=true cancel=true"
                );
                press!("appearance", 1)
            }
            22 => self.modal == Some(Modal::Fonts) && press!("terminal"),
            23 => self.fonts.role == 4 && shot!(c"font-terminal"),
            24 => {
                let Some(i) = self.fonts.families().position(|name| name == "Menlo") else {
                    return false;
                };
                press!("family", i + 1)
            }
            25 => self.fonts.draft.0[4].family.as_deref() == Some("Menlo") && press!("size", 41),
            26 => self.fonts.draft.0[4].size == Some(48) && shot!(c"font-large"),
            27 => press!("tabs"),
            28 => self.fonts.role == 1 && press!("size", 13),
            29 => {
                self.fonts.draft.0[1].size == Some(20)
                    && self.fonts.draft.0[4].size == Some(48)
                    && press!("default-font")
            }
            30 => self.fonts.draft == Fonts::default() && press!("cancel-font"),
            31 => {
                if self.modal.is_some() || cx.global::<fonts::Typography>().0 != Fonts::default() {
                    return false;
                }
                eprintln!("Appearance fonts family=true sizes=true preview=true cancel=true");
                press!("appearance", 0)
            }
            32 => {
                self.modal == Some(Modal::Background)
                    && theme::current().is_none()
                    && shot!(c"bg-initial")
            }
            33 => press!("toggle-bg", 3),
            34 => {
                theme::current() == Some(0x182436)
                    && store.background().ok() == Some(theme::current())
                    && shot!(c"bg-night")
            }
            35 | 39 => {
                !self.background.custom
                    && self.modal == Some(Modal::Background)
                    && theme::current() == Some(0x182436)
                    && press!("toggle-bg", 6)
            }
            36 => {
                if !self.background.custom {
                    return false;
                }
                self.settings.input.set_query("#1E1E2E", Some("#xyz"));
                true
            }
            37 => {
                self.settings
                    .input
                    .query()
                    .is_some_and(|(text, _)| text == "#xyz")
                    && shot!(c"bg-invalid")
            }
            38 => titles::fixture_outside(w),
            40 => {
                if !self.background.custom
                    || self
                        .settings
                        .input
                        .query()
                        .is_none_or(|(v, _)| v != "#182436")
                {
                    return false;
                }
                self.settings.wells[0].set_color(Some(0x183742));
                true
            }
            41 => {
                self.settings
                    .input
                    .query()
                    .is_some_and(|(v, _)| v == "#183742")
                    && shot!(c"bg-color")
            }
            42 => press!("apply-bg"),
            43 => {
                !self.background.custom
                    && theme::current() == Some(0x183742)
                    && store.background().ok() == Some(theme::current())
                    && shot!(c"bg-saved")
            }
            44 => press!("toggle-bg", 7),
            45 => {
                if !self.background.custom {
                    return false;
                }
                self.settings.input.set_query("#1E1E2E", Some(" #f5f2E9 "));
                true
            }
            46 => self.settings.wells[0].color() == 0xf5f2e9 && press!("apply-bg"),
            47 => {
                let expected = workbench_services::appearance::WindowColor::hex(0xf5f2e9);
                if self.background.custom
                    || theme::choice() != expected
                    || store.background_choice().ok() != Some(expected)
                {
                    return false;
                }
                let path = store.terminal_config().unwrap();
                if fonts::reload_config(&self.engine, &path, cx) != "已重新载入终端配置" {
                    return false;
                }
                theme::choice() == expected && press!("toggle-bg", 4)
            }
            48 => {
                if theme::choice().custom
                    || theme::current() != Some(0xf5f2e9)
                    || store.background_choice().ok() != Some(theme::choice())
                {
                    return false;
                }
                eprintln!("Appearance identical_rgb custom=true reload=true named=true");
                press!("toggle-bg", 1)
            }
            49 => {
                theme::current().is_none()
                    && store.background().ok() == Some(None)
                    && press!("done-bg")
            }
            50 => {
                if self.modal.is_some()
                    || self.settings.sheets.original.is_some()
                    || cx
                        .windows()
                        .into_iter()
                        .any(|v| v.downcast::<StyleWindow>().is_some())
                    || !self.shells[0].view.focus_handle(cx).is_focused(w)
                {
                    return false;
                }
                eprintln!(
                    "Appearance background presets=true nested_outside=true invalid=true saved=true restore=true"
                );
                eprintln!("Appearance picker_focus=true released=true");
                w.remove_window();
                true
            }
            _ => false,
        }
    }
}
