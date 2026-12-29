use super::*;
use ghostty_host::titles::ContextMenu;
use std::{sync::Arc, time::Instant};
const ICONS: [&str; 9] = [
    "official",
    "blueprint",
    "chalkboard",
    "microchip",
    "glass",
    "holographic",
    "paper",
    "retro",
    "xray",
];
const LINKS: [(&str, &str); 2] = [
    ("文档", "https://ghostty.org/docs"),
    ("GitHub", "https://github.com/ghostty-org/ghostty"),
];

struct About {
    focus: FocusHandle,
    index: usize,
    image: Arc<Image>,
    previous: Option<(Arc<Image>, Instant)>,
    labels: [Pane; 6],
    #[cfg(debug_assertions)]
    requested: Option<Vec<&'static str>>,
    cycled: bool,
    failure: bool,
}
fn icon(index: usize) -> Option<Arc<Image>> {
    let p = std::env::current_exe()
        .ok()?
        .parent()?
        .parent()?
        .join("Resources/icons")
        .join(format!("{}.png", ICONS[index]));
    let bytes = std::fs::read(p).ok()?;
    bytes
        .starts_with(b"\x89PNG\r\n\x1a\n")
        .then(|| Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
}
fn window(cx: &App) -> Option<WindowHandle<About>> {
    cx.windows().iter().find_map(|w| w.downcast::<About>())
}
fn close(w: &mut Window, cx: &mut App) {
    w.disable_focus(cx);
    if !ghostty_host::titles::close_host_window(w) {
        w.remove_window();
    }
}
pub(super) fn open(engine: &Engine, cx: &mut App) {
    let engine = engine.clone();
    cx.defer(move |cx| {
        if let Some(h) = window(cx) {
            let _ = h.update(cx, |_, w, _| w.activate_window());
            return;
        }
        let bounds = sheet::centered(size(px(323.), px(395.)), cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_background: WindowBackgroundAppearance::Blurred,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    let image = icon(0).unwrap_or_else(|| {
                        Arc::new(Image::from_bytes(
                            ImageFormat::Png,
                            include_bytes!(
                                "../../../resources/BASIC-R.iconset/icon_128x128@2x.png"
                            )
                            .to_vec(),
                        ))
                    });
                    About {
                        focus,
                        index: 0,
                        image,
                        previous: None,
                        labels: std::array::from_fn(|_| {
                            let pane = engine.pane(Kind::Query, w, cx);
                            pane.view.reserve_action::<CloseWindow>();
                            pane.view.reserve_action::<Escape>();
                            pane
                        }),
                        #[cfg(debug_assertions)]
                        requested: None,
                        cycled: false,
                        failure: false,
                    }
                })
            },
        );
        cx.spawn(async move |_| {
            if let Err(e) = pending.await {
                log::error!("无法显示关于窗口 {e}");
            }
        })
        .detach();
    });
}
impl About {
    fn advance(&mut self, cx: &mut Context<Self>) {
        let next = (self.index + 1) % ICONS.len();
        if let Some(image) = icon(next) {
            self.previous = Some((self.image.clone(), Instant::now()));
            self.index = next;
            self.image = image;
            self.cycled = true;
            self.failure = false;
        } else {
            self.failure = true;
        }
        cx.notify();
    }
    fn copy(&mut self, index: usize, cx: &mut Context<Self>) {
        self.failure = !ghostty_host::copy_icon_config(ICONS[index]);
        cx.notify();
    }
    fn menu(&self, w: &Window, fixture: Option<usize>) -> Option<ContextMenu> {
        if !self.cycled {
            return None;
        }
        ContextMenu::open(w, &[(tr("复制图标配置").to_string(), 0)], fixture)
    }
    fn show_menu(&self, w: &Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu(w, None) else {
            return;
        };
        let index = self.index;
        cx.spawn_in(w, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(35))
                    .await;
                if let Some(choice) = menu.poll() {
                    if choice == Some(0) {
                        let _ = this.update(cx, |s, cx| s.copy(index, cx));
                    }
                    break;
                }
            }
        })
        .detach();
    }
    fn visit(&mut self, url: &'static str, cx: &mut App) {
        #[cfg(debug_assertions)]
        if let Some(requested) = &mut self.requested {
            requested.push(url);
            return;
        }
        cx.open_url(url);
    }
    fn label(&self, index: usize, text: &str, width: f32) -> Div {
        let role = match index {
            0 => 0,
            1 => 1,
            2 | 4 => 2,
            _ => 3,
        };
        let pane = &self.labels[index];
        let height = pane.about_label(text, width, role);
        div()
            .w(px(width))
            .h(px(height))
            .flex_none()
            .child(pane.view.clone())
    }
}
impl Render for About {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut art = div()
            .relative()
            .size(px(128.))
            .flex_none()
            .cursor_pointer()
            .id("about-icon")
            .role(Role::Button)
            .aria_label(tr("BASIC-R 应用图标"))
            .aria_description(tr("点击切换图标样式"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|s, _, _, cx| s.advance(cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|s, _, w, cx| {
                    s.show_menu(w, cx);
                    cx.stop_propagation();
                }),
            );
        let mut opacity = 1.;
        if let Some((previous, start)) = &self.previous
            && !cx.reduce_motion()
        {
            let t = (start.elapsed().as_secs_f32() / 0.5).min(1.);
            opacity = t * t * (3. - 2. * t);
            if t < 1. {
                art = art.child(
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(1. - opacity)
                        .child(img(previous.clone()).size_full()),
                );
                w.request_animation_frame();
            }
        }
        if opacity == 1. {
            self.previous = None;
        }
        art = art.child(
            div()
                .absolute()
                .inset_0()
                .opacity(opacity)
                .child(img(self.image.clone()).size_full()),
        );
        let dark = matches!(
            w.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let mut props = div().flex().flex_col().gap(px(2.)).items_center();
        for (i, (label, version)) in [("版本", true), ("构建版本", false)]
            .into_iter()
            .enumerate()
        {
            if let Some(value) = ghostty_host::build_info(version) {
                props = props.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(self.label(2 + i * 2, tr(label), 126.))
                        .child(self.label(3 + i * 2, &value, 125.)),
                );
            }
        }
        let mut links = div().flex().gap(px(8.));
        for (label, url) in LINKS {
            links = links.child(
                div()
                    .control_id(label)
                    .role(Role::Button)
                    .aria_label(tr(label))
                    .rounded(px(5.))
                    .px(px(12.))
                    .py(px(3.))
                    .cursor_pointer()
                    .bg(if dark {
                        rgba(0xffffff32)
                    } else {
                        rgba(0xffffffe6)
                    })
                    .shadow_sm()
                    .active(|d| {
                        d.bg(if dark {
                            rgba(0xffffff55)
                        } else {
                            rgba(0x00000012)
                        })
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |s, _, _, cx| s.visit(url, cx)))
                    .child(tr(label)),
            );
        }
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(40.))
            .px(px(32.))
            .pb(px(32.))
            .gap(px(8.))
            .text_size(px(13.))
            .map(|d| fonts::apply(d, cx, 0))
            .text_color(rgb(if dark { 0xffffff } else { 0x171717 }))
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Escape, w, cx| close(w, cx)))
            .on_action(cx.listener(|_, _: &CloseWindow, w, cx| close(w, cx)))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
            .on_children_prepainted(|frames, w, _| {
                if let Some(last) = frames.last() {
                    let height = last.bottom().ceil() + px(32.);
                    if height > px(260.) && (w.viewport_size().height - height).abs() > px(1.) {
                        w.resize(size(w.viewport_size().width, height));
                    }
                }
            })
            .child(art)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(32.))
                    .flex_none()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.))
                            .child(self.label(0, "BASIC-R", 259.))
                            .child(self.label(1, tr("基于 Ghostty 的项目工作区"), 259.)),
                    )
                    .child(props)
                    .child(links),
            )
            .when(self.failure, |d| d.child(tr("图标操作失败")))
    }
}

#[cfg(debug_assertions)]
pub(super) fn press_link(index: usize, cx: &mut App) {
    let h = window(cx).expect("about window");
    h.update(cx, |s, w, cx| {
        let requested = s.requested.get_or_insert_default();
        assert_eq!(requested.len(), index);
        crate::fixture::control(LINKS[index].0, w, cx);
    })
    .unwrap();
}

#[cfg(debug_assertions)]
pub(super) fn capture(engine: &Engine, cx: &mut App) {
    let h = window(cx).expect("about window");
    h.update(cx, |_, w, _| engine.fixture_window(w, c"about"))
        .unwrap();
}

#[cfg(debug_assertions)]
pub(super) fn probe(cx: &mut App) {
    let h = window(cx).expect("about window");
    h.update(cx, |s, w, cx| {
        assert_eq!(
            s.requested.take().unwrap(),
            [
                "https://ghostty.org/docs",
                "https://github.com/ghostty-org/ghostty"
            ]
        );
        eprintln!("About link_targets docs=true repository=true launched=false");
        assert!(!s.cycled && s.menu(w, Some(0)).is_none());
        for (index, expected) in [
            "BASIC-R".to_owned(),
            tr("基于 Ghostty 的项目工作区").to_owned(),
            tr("版本").to_owned(),
            ghostty_host::build_info(true).unwrap(),
            tr("构建版本").to_owned(),
            ghostty_host::build_info(false).unwrap(),
        ]
        .iter()
        .enumerate()
        {
            assert!(s.labels[index].fixture_label_copy(expected));
        }
        for _ in ICONS {
            s.advance(cx);
            assert!(!s.failure);
            assert_eq!(s.menu(w, Some(0)).unwrap().poll(), Some(Some(0)));
            s.copy(s.index, cx);
            assert!(!s.failure);
        }
        assert_eq!(s.index, 0);
        assert!(
            ghostty_host::build_info(true).is_some() && ghostty_host::build_info(false).is_some()
        );
        eprintln!("About icons=9 cycle=true config=true version=true menu=true selectable=6");
        w.dispatch_action(Box::new(Escape), cx);
    })
    .unwrap();
}
