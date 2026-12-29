use super::*;

struct Errors {
    engine: Engine,
    list: Pane,
    count: usize,
    focus: FocusHandle,
}
fn window(cx: &App) -> Option<WindowHandle<Errors>> {
    cx.windows().iter().find_map(|h| h.downcast::<Errors>())
}
pub(super) fn clear(cx: &mut App) {
    cx.defer(|cx| {
        if let Some(h) = window(cx) {
            let _ = h.update(cx, |_, w, cx| dismiss(w, cx));
        }
    });
}
fn dismiss(w: &mut Window, cx: &mut App) {
    w.disable_focus(cx);
    if !ghostty_host::titles::close_host_window(w) {
        w.remove_window();
    }
}
pub(super) fn report(engine: &Engine, cx: &mut App) {
    let (count, text) = engine.config_errors();
    if count == 0 {
        return;
    }
    let engine = engine.clone();
    cx.defer(move |cx| {
        if let Some(h) = window(cx) {
            let _ = h.update(cx, |s, w, cx| {
                s.count = count;
                s.list.load(&text);
                s.list.error_style();
                w.activate_window();
                cx.notify();
            });
            return;
        }
        let min = size(px(480.), px(270.));
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, min, cx))),
                window_min_size: Some(min),
                titlebar: Some(TitlebarOptions {
                    title: Some(tr("配置错误").into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |w, cx| {
                let list = engine.pane(Kind::Source, w, cx);
                list.load(&text);
                list.view.reserve_action::<Escape>();
                list.view.reserve_action::<CloseWindow>();
                list.view.reserve_action::<menu::ReloadConfig>();
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    let view = cx.entity().downgrade();
                    w.on_next_frame(move |_, cx| {
                        let _ = view.update(cx, |s: &mut Errors, _| s.list.error_style());
                    });
                    Errors {
                        engine,
                        list,
                        count,
                        focus,
                    }
                })
            },
        );
        cx.spawn(async move |_| {
            if let Err(e) = pending.await {
                log::error!("打开配置错误窗口失败 {e}");
            }
        })
        .detach();
    });
}
impl Errors {
    fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(store) = &cx.global::<fonts::SettingsStore>().0 else {
            return;
        };
        match store.terminal_config() {
            Ok(path) => {
                fonts::reload_config(&self.engine, &path, cx);
            }
            Err(e) => {
                self.count = 1;
                self.list.load(&e.to_string());
                self.list.error_style();
                cx.notify();
            }
        }
    }
}
impl Render for Errors {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [background, ink, _, _, accent, _] = ghostty_host::history::panel_colors(w).map(rgba);
        let dark = matches!(
            w.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let summary = if tr("配置错误") == "Configuration Errors" {
            let suffix = if self.count == 1 {
                "error was"
            } else {
                "errors were"
            };
            format!(
                "{} {suffix} found while loading the configuration. Please review the errors below and reload your configuration or ignore the erroneous lines.",
                self.count
            )
        } else {
            format!(
                "加载配置时发现 {} 个错误。请检查下方的错误并重新加载配置，或忽略有误的行。",
                self.count
            )
        };
        let button = |id: &'static str, title: &'static str, primary: bool| {
            div()
                .id(id)
                .rounded(px(6.))
                .py(px(5.))
                .px(px(14.))
                .role(Role::Button)
                .aria_label(tr(title))
                .shadow_sm()
                .bg(if primary {
                    accent
                } else if dark {
                    rgba(0xffffff30)
                } else {
                    rgba(0xfffffff0)
                })
                .when(primary, |d| d.text_color(rgb(0xffffff)))
                .active(|d| d.opacity(0.75))
                .child(tr(title))
                .on_click(cx.listener(move |s, _, w, cx| {
                    if primary {
                        s.reload(cx)
                    } else {
                        dismiss(w, cx)
                    }
                }))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(background)
            .text_size(px(13.))
            .map(|d| fonts::apply(d, cx, 0))
            .text_color(ink)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Escape, w, cx| dismiss(w, cx)))
            .on_action(cx.listener(|_, _: &CloseWindow, w, cx| dismiss(w, cx)))
            .on_action(cx.listener(|s, _: &menu::ReloadConfig, _, cx| s.reload(cx)))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "enter" {
                    s.reload(cx)
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(40.))
                    .p(px(16.))
                    .pb(px(24.))
                    .child(chrome::icon("exclamationmark.triangle.fill", 0xffcc00, 52))
                    .child(div().flex_1().child(summary)),
            )
            .child(div().flex_1().min_h_0().child(self.list.view.clone()))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .pt(px(8.))
                    .pr(px(16.))
                    .pb(px(16.))
                    .child(button("ignore", "忽略", false))
                    .child(button("reload", "重新加载配置", true)),
            )
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn config_check(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        use std::fs;
        let path = cx
            .global::<fonts::SettingsStore>()
            .0
            .as_ref()
            .unwrap()
            .terminal_config()
            .unwrap();
        let check = |key: &str, esc: bool, cx: &mut App| {
            let h = window(cx).unwrap();
            h.update(cx, |s, w, cx| {
                let value = s.list.text().unwrap_or_default();
                assert!(value.contains(key), "{value}");
                assert_eq!(s.count, 1);
                assert!(s.list.fixture_label_copy(&value));
                if esc {
                    w.dispatch_action(Box::new(Escape), cx);
                } else {
                    w.dispatch_action(Box::new(menu::ReloadConfig), cx);
                }
            })
            .unwrap();
        };
        match step {
            1 => {
                fs::write(&path, "background = 193a33\nauto-update-channel = tip\n").unwrap();
                self.terminal_config(false, cx);
                assert!(ghostty_host::titles::tip_updates());
                assert_eq!(theme::effective(), Some(0x193a33));
                fs::write(&path, "invalid-option-for-test = true\n").unwrap();
                self.terminal_config(false, cx);
            }
            4 => {
                window(cx)
                    .unwrap()
                    .update(cx, |s, w, cx| {
                        crate::prepare_snapshot(w, cx);
                        s.engine.fixture_window(w, c"configuration-errors");
                    })
                    .unwrap();
            }
            5 => check("invalid-option-for-test", true, cx),
            8 => {
                assert!(window(cx).is_none());
                assert!(ghostty_host::titles::tip_updates());
                assert_eq!(theme::effective(), Some(0x193a33));
                self.terminal_config(false, cx);
            }
            12 => {
                fs::write(&path, "second-bad-option = true\n").unwrap();
                check("invalid-option-for-test", false, cx);
            }
            17 => {
                assert!(ghostty_host::titles::tip_updates());
                assert_eq!(theme::effective(), Some(0x193a33));
                fs::write(&path, "background = 423111\nauto-update-channel = stable\n").unwrap();
                check("second-bad-option", false, cx);
            }
            #[cfg(debug_assertions)]
            20 => {
                assert!(!ghostty_host::titles::tip_updates());
                eprintln!("Update channel tip=true retained=true stable=true");
                w.dispatch_action(Box::new(menu::CheckUpdates), cx);
            }
            #[cfg(debug_assertions)]
            21..=28 => updates::probe(step, w, cx),
            #[cfg(debug_assertions)]
            29 => about::open(&self.engine, cx),
            #[cfg(debug_assertions)]
            30 => about::press_link(0, cx),
            31 => {
                about::capture(&self.engine, cx);
                about::press_link(1, cx);
            }
            #[cfg(debug_assertions)]
            32 => about::probe(cx),
            33 => {
                if window(cx).is_none() && theme::effective() == Some(0x423111) {
                    eprintln!(
                        "Diagnostics text=true ignore=true retained=true refreshed=true dismissed=true selectable=true"
                    );
                }
            }
            34..=85 => self.palette_check(step, w, cx, &path),
            86.. => self.update_button_check(step - 86, w, cx),
            _ => {}
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn palette_ready(&self, next: u32) -> bool {
        if next >= 65 {
            let Some(web) = self.web.as_ref() else {
                return false;
            };
            let [loads, _, _, loaded] = web.fixture_preview_stats(false);
            return match next {
                66 => self.search_terminal == Some(false),
                67 | 69 => self.search.check_find(false),
                71 | 75 => {
                    !self.browser.rendering_pending
                        && loads >= 6
                        && loaded == 1
                        && self.search.check_find(false)
                }
                77 => self.browser.preview_error.is_some(),
                80 => {
                    !self.browser.rendering_pending
                        && loads >= 8
                        && loaded == 1
                        && self.browser.preview_error.is_none()
                        && self.search.check_find(false)
                }
                85 => !self.browser.rendering_pending && loads >= 9 && loaded == 1,
                _ => true,
            };
        }
        let (panel, ink) = match next {
            38 => (0xf0eadc, 0x193752),
            42 | 52 => (0xf0eadc, 0x254023),
            47 => (0x132134, 0xffffff),
            55 | 64 => (PANEL, INK),
            _ => return true,
        };
        self.preview
            && !self.browser.rendering_pending
            && !self.fonts.saving
            && self
                .web
                .as_ref()
                .is_some_and(|web| web.fixture_preview_colors(panel, ink))
    }
    #[cfg(debug_assertions)]
    fn palette_check(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
        path: &std::path::Path,
    ) {
        use std::fs;
        let paper = path.with_file_name("白纸 theme");
        let load = |value: &str, s: &mut Self, cx: &mut Context<Self>| {
            fs::write(path, format!("theme = {}\n{value}", paper.display())).unwrap();
            s.terminal_config(false, cx);
        };
        let check = |s: &Self, bg: u32, text: u32, panel: u32, ink: u32| {
            assert_eq!(ghostty_host::terminal_colors(), (bg, text));
            assert_eq!(theme::effective(), Some(bg));
            assert_eq!(s.shells[0].surface_background(), bg);
            assert_eq!(theme::surface(PANEL), rgb(panel));
            assert_eq!(theme::foreground(INK), rgb(ink));
            let dim = if bg == panel {
                rgb(ink).opacity(0.72)
            } else {
                rgb(DIM)
            };
            assert_eq!(theme::foreground(DIM), dim);
            assert_eq!(
                theme::css(),
                format!(":root{{background:#{panel:06x};color:#{ink:06x}}}")
            );
            assert!(s.source.fixture_editor_colors(panel, ink));
        };
        match step {
            34 => {
                fs::write(&paper, "background = f0eadc\nforeground = 193752\npalette = 1=922435\npalette = 2=146553\npalette = 6=247b89\n").unwrap();
                load("", self, cx);
                fs::write(
                    self.session.root.join("配色.md"),
                    "# 中文配色 Aa\n\n终端与编辑器 👩‍💻 e\u{301}\n\n`let ready = true;`\n",
                )
                .unwrap();
                self.read_file("配色.md".into(), w, cx);
            }
            38 => {
                check(self, 0xf0eadc, 0x193752, 0xf0eadc, 0x193752);
                let p = self.engine.git_palette();
                assert_eq!([p[0], p[1], p[5]], [0x922435, 0x146553, 0x247b89]);
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], c"theme-paper");
            }
            39 => load("foreground = 254023\n", self, cx),
            42 => {
                check(self, 0xf0eadc, 0x254023, 0xf0eadc, 0x254023);
                self.save_style(None, Some(0x132134).into(), w, cx);
            }
            47 => {
                check(self, 0x132134, 0xffffff, 0x132134, 0xffffff);
                assert_eq!(theme::current(), Some(0x132134));
                use workbench_services::appearance::readable;
                for role in 0..=6 {
                    let color = self.source.fixture_syntax_color(role, false);
                    assert!(color <= 0xffffff);
                    assert_eq!(readable(color, 0x132134), color);
                }
                for role in 1..=2 {
                    let color = self.source.fixture_syntax_color(role, true);
                    assert_eq!(
                        color,
                        readable(self.engine.git_palette()[role - 1], 0x132134)
                    );
                }
                eprintln!("Syntax contrast=7 diff=2 readable=true");
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], c"theme-override");
            }
            48 => self.save_style(None, None.into(), w, cx),
            52 => {
                check(self, 0xf0eadc, 0x254023, 0xf0eadc, 0x254023);
                assert_eq!(theme::current(), None);
                fs::write(&paper, "background = 102233\nforeground = facb91\n").unwrap();
                load("", self, cx);
            }
            55 => {
                check(self, 0x102233, 0xfacb91, PANEL, INK);
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], c"theme-night");
            }
            56 => {
                fs::write(
                    path,
                    format!(
                        "theme = {}\n",
                        paper.with_file_name("missing-theme").display()
                    ),
                )
                .unwrap();
                self.terminal_config(false, cx);
            }
            60 => {
                assert!(window(cx).is_some());
                check(self, 0x102233, 0xfacb91, PANEL, INK);
                load("", self, cx);
            }
            64 => {
                assert!(window(cx).is_none());
                check(self, 0x102233, 0xfacb91, PANEL, INK);
                eprintln!(
                    "Theme resolved=true editor=true terminal=true palette=true override=true restored=true night=true invalid_retained=true"
                );
                let stats = self.web.as_ref().unwrap().fixture_preview_stats(false);
                eprintln!("Preview initial stats {stats:?}");
                assert_eq!(stats, [5, 0, 0, 1]);
                self.doc().view.focus_handle(cx).focus(w, cx);
                crate::request_fixture_frame(w, cx);
            }
            65 => {
                assert!(ghostty_host::titles::fixture_find_menu(w, cx));
            }
            66 => {
                self.search.check_find(true);
            }
            67 => {
                assert_eq!(self.search.preview_query().as_deref(), Some("终端"));
                assert_eq!(
                    self.web.as_ref().unwrap().fixture_preview_stats(false),
                    [5, 1, 0, 1]
                );
                self.act(Op::Match(true), w, cx);
            }
            69 => {
                assert_eq!(
                    self.web.as_ref().unwrap().fixture_preview_stats(false),
                    [5, 2, 1, 1]
                );
                fs::write(&paper, "background = f0eadc\nforeground = 193752\n").unwrap();
                load("", self, cx);
            }
            71 => {
                assert_eq!(
                    self.web.as_ref().unwrap().fixture_preview_stats(false),
                    [6, 3, 1, 1]
                );
                assert_eq!(self.search.preview_query().as_deref(), Some("终端"));
                assert!(!self.search.search_missed());
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], c"theme-find");
            }
            72 => load("cursor-style = block\n", self, cx),
            73 => self.render_preview(cx),
            75 => {
                assert_eq!(
                    self.web.as_ref().unwrap().fixture_preview_stats(true),
                    [6, 3, 1, 1]
                );
                fs::write(&paper, "background = 102233\nforeground = facb91\n").unwrap();
                load("", self, cx);
            }
            77 => {
                assert_eq!(
                    self.web.as_ref().unwrap().fixture_preview_stats(false),
                    [7, 3, 1, 0]
                );
                assert!(
                    self.browser
                        .preview_error
                        .as_ref()
                        .is_some_and(|e| !e.is_empty())
                );
                assert!(self.browser.error.is_none());
                self.render_preview(cx);
            }
            80 => {
                assert_eq!(
                    self.web.as_ref().unwrap().fixture_preview_stats(false),
                    [8, 4, 1, 1]
                );
                assert_eq!(self.search.preview_query().as_deref(), Some("终端"));
                assert!(self.browser.preview_error.is_none());
                fs::write(&paper, "background = f0eadc\nforeground = 193752\n").unwrap();
                load("", self, cx);
                self.act(Op::Escape, w, cx);
            }
            85 => {
                assert_eq!(
                    self.web.as_ref().unwrap().fixture_preview_stats(false),
                    [9, 4, 1, 1]
                );
                assert!(self.search_terminal.is_none() && !self.search.check_find(false));
                assert_eq!(self.browser.preview_query, "终端");
                eprintln!(
                    "Preview find replay=true backwards=true skipped=true failed=true retried=true closed=true"
                );
            }
            _ => {}
        }
    }
}
