use super::*;
use std::sync::Arc;
use workbench_services::preview::Viewer;

#[derive(Default)]
pub(super) struct Display {
    data: Option<Arc<Viewer>>,
    sheet: usize,
    page: usize,
    zoom: u32,
}

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct Queue {
    running: Option<Arc<AtomicBool>>,
    latest: Option<RenderJob>,
    // Reuse only the emptied control in this same window while navigating.
    idle: Option<(u64, Pane)>,
}
struct RenderJob {
    id: u64,
    path: PathBuf,
    format: Format,
    sheet: usize,
    page: usize,
    data: Option<Arc<Viewer>>,
    source: String,
    english: bool,
    css: Option<String>,
}
type RenderResult = std::io::Result<(Option<Arc<Viewer>>, String)>;

impl RenderJob {
    fn run(self, cancel: &AtomicBool) -> RenderResult {
        let current = || !cancel.load(Ordering::Relaxed);
        let error = || std::io::Error::other("无法加载预览");
        if !current() {
            return Err(error());
        }
        let data = match (self.data, self.format) {
            (None, Format::Csv | Format::Svg) => {
                Some(Arc::new(Viewer::from_text(self.format, &self.source)?))
            }
            (existing, _) => existing,
        };
        if !current() {
            return Err(error());
        }
        let mut html = if let Some(data) = &data {
            data.render(self.sheet, self.page, self.english)?
        } else {
            self.format
                .render_if(self.source, self.english, current)
                .ok_or_else(error)?
        };
        if let Some(css) = self.css
            && let Some(at) = html.find("</style>")
        {
            html.insert_str(at, &css);
        }
        Ok((data, html))
    }
}

const ZOOM: [u32; 5] = [0, 50, 100, 200, 400];

fn zoom_labels() -> [&'static str; 5] {
    [tr("适应窗口"), "50%", "100%", "200%", "400%"]
}

impl Workbench {
    fn set_picture_zoom(&self, level: usize) {
        if self.picture_preview()
            && !self.browser.rendering_pending
            && let Some(web) = self.web.as_ref()
            && let Some(&percent) = ZOOM.get(level)
        {
            web.picture_zoom(percent);
        }
    }

    pub(super) fn picture_zoom_changed(&mut self, percent: u32, cx: &mut Context<Self>) {
        if self.picture_preview() && self.browser.display.zoom != percent {
            self.browser.display.zoom = percent;
            cx.notify();
        }
    }

    fn zoom_menu(&self, w: &mut Window, cx: &mut Context<Self>, fixture: Option<usize>) {
        let current = self.browser.display.zoom;
        let choices = zoom_labels()
            .into_iter()
            .enumerate()
            .map(|(i, label)| (label.to_owned(), if ZOOM[i] == current { 16 } else { 0 }))
            .collect::<Vec<_>>();
        let Some(menu) = ghostty_host::titles::ContextMenu::open(w, &choices, fixture) else {
            return;
        };
        let generation = self.browser.rendering;
        cx.spawn_in(w, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(35))
                    .await;
                if let Some(choice) = menu.poll() {
                    if let Some(index) = choice {
                        let _ = this.update(cx, |s, _| {
                            if generation == s.browser.rendering {
                                s.set_picture_zoom(index);
                            }
                        });
                    }
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn zoom_controls(&self, available: f32, cx: &Context<Self>) -> Div {
        let current = self.browser.display.zoom;
        let accent = chrome::selection();
        let muted = chrome::muted();
        let hover = theme::foreground(INK).opacity(0.08);
        let mut row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM);
        let labels = zoom_labels();
        let custom = !ZOOM.contains(&current);
        if available < 440. || (custom && available < 500.) {
            let value = if current == 0 {
                labels[0].to_owned()
            } else {
                format!("{current}%")
            };
            return row.child(
                div()
                    .control_id("picture-scale")
                    .role(Role::Button)
                    .aria_label(format!("{} · {}", tr("缩放"), value))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(22.))
                    .px(px(5.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(move |d| d.bg(hover))
                    .text_color(theme::foreground(INK))
                    .when(available >= 250. || current != 0, |d| d.child(value))
                    .when(available < 250. && current == 0, |d| {
                        d.child(chrome::icon(
                            "arrow.up.left.and.arrow.down.right",
                            muted,
                            11,
                        ))
                    })
                    .child(chrome::icon("chevron.down", muted, 9))
                    .on_click(cx.listener(|s, _, w, cx| s.zoom_menu(w, cx, None))),
            );
        }
        if custom {
            row = row.child(
                div()
                    .mr(px(4.))
                    .text_color(rgb(accent))
                    .child(format!("{current}%")),
            );
        }
        for (i, label) in labels.into_iter().enumerate() {
            let selected = current == ZOOM[i];
            let ink = if selected { accent } else { muted };
            if i == 1 {
                row = row.child(div().mx(px(3.)).w(px(1.)).h(px(12.)).bg(theme::rule()));
            }
            row = row.child(
                div()
                    .control_row("picture-zoom", i)
                    .role(Role::Button)
                    .aria_label(label)
                    .aria_selected(selected)
                    .h(px(21.))
                    .px(px(6.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(rgb(ink))
                    .when(selected, |d| d.bg(rgb(accent).opacity(0.14)))
                    .when(!selected, |d| {
                        d.hover(move |d| d.bg(hover).text_color(theme::foreground(INK)))
                    })
                    .when(i == 0, |d| {
                        d.tooltip(finder::help("适应窗口")).child(chrome::icon(
                            "arrow.up.left.and.arrow.down.right",
                            ink,
                            12,
                        ))
                    })
                    .when(i != 0, |d| d.child(label))
                    .on_click(cx.listener(move |s, _, _, _| s.set_picture_zoom(i))),
            );
        }
        row
    }

    pub(crate) fn picture_preview(&self) -> bool {
        self.preview
            && matches!(
                self.browser.display.data.as_deref(),
                Some(Viewer::Picture { .. })
            )
    }

    pub(crate) fn render_preview(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = &self.browser.document else {
            return;
        };
        let Some(format) = Format::detect(&doc.path) else {
            return;
        };
        self.browser.display = Display {
            data: doc.viewer.clone(),
            ..Default::default()
        };
        self.display_preview(format, 0, 0, cx);
    }

    pub(super) fn refresh_viewer_style(&mut self, format: Format, cx: &mut Context<Self>) {
        let d = &self.browser.display;
        self.display_preview(format, d.sheet, d.page, cx);
    }

    fn display_preview(
        &mut self,
        format: Format,
        sheet: usize,
        page: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = &self.browser.document else {
            return;
        };
        let path = doc.path.clone();
        let data = self.browser.display.data.clone();
        let source = if data.is_none() {
            let Some(text) = self.source.text() else {
                return;
            };
            text
        } else {
            String::new()
        };
        self.preview = true;
        self.browser.rendering += 1;
        self.browser.rendering_pending = true;
        let id = self.browser.rendering;
        let css = (format != Format::Html)
            .then(|| cx.global::<fonts::Typography>().0.css() + &theme::css());
        self.browser.preview_css.clone_from(&css);
        let request = RenderJob {
            id,
            path,
            format,
            sheet,
            page,
            data,
            source,
            english: language::english_enabled(),
            css,
        };
        if let Some(cancel) = &self.browser.renders.running {
            cancel.store(true, Ordering::Relaxed);
            self.browser.renders.latest = Some(request);
        } else {
            self.start_render(request, cx);
        }
    }

    pub(crate) fn ensure_web(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.web.is_none() {
            self.web = Some(match self.browser.renders.idle.take() {
                Some((_, web)) => web,
                None => {
                    let web = self.engine.pane(Kind::Preview, w, cx);
                    Self::reserve_pane(&web);
                    web
                }
            });
        }
    }

    // Call after cancel_preview increments the generation and the find bar
    // has detached. Release document data immediately, but avoid starting
    // another WebContent process on each fast tab / source transition.
    pub(super) fn retire_web(&mut self, cx: &mut Context<Self>) {
        let Some(web) = self.web.take() else { return };
        web.clear_preview();
        let generation = self.browser.rendering;
        self.browser.renders.idle = Some((generation, web));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(750))
                .await;
            let _ = this.update(cx, |s, _| {
                let idle = &mut s.browser.renders.idle;
                if matches!(idle, Some((id, _)) if *id == generation) {
                    *idle = None;
                }
            });
        })
        .detach();
    }

    pub(crate) fn cancel_preview(&mut self) {
        self.browser.rendering += 1;
        self.browser.rendering_pending = false;
        self.browser.renders.latest = None;
        if let Some(cancel) = &self.browser.renders.running {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn start_render(&mut self, request: RenderJob, cx: &mut Context<Self>) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.browser.renders.running = Some(cancel.clone());
        let host = self.host_window;
        let (id, sheet, page) = (request.id, request.sheet, request.page);
        let path = request.path.clone();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request.run(&cancel) })
                .await;
            let _ = host.update(cx, |s, w, cx| {
                s.browser.renders.running = None;
                if let Some(next) = s.browser.renders.latest.take() {
                    s.start_render(next, cx);
                    return;
                }
                if s.browser.rendering != id || !s.preview {
                    return;
                }
                s.browser.rendering_pending = false;
                s.ensure_web(w, cx);
                let result = result.and_then(|(data, html)| {
                    if !s.web.as_ref().is_some_and(|web| {
                        web.preview(
                            &s.session.root,
                            &path,
                            html,
                            match data.as_deref() {
                                Some(Viewer::Picture { mime, bytes, .. }) => {
                                    Some((*mime, bytes.clone()))
                                }
                                _ => None,
                            },
                        )
                    }) {
                        return Err(std::io::Error::other("无法加载预览"));
                    }
                    s.browser.preview_error = None;
                    s.browser.display = Display {
                        data,
                        sheet,
                        page,
                        zoom: 0,
                    };
                    Ok(())
                });
                if let Err(error) = result {
                    if s.browser
                        .display
                        .data
                        .as_ref()
                        .is_some_and(|data| matches!(data.as_ref(), Viewer::Table { .. }))
                    {
                        // Retain the last valid page when a sibling fails to load.
                        s.browser.preview_error = Some(error.to_string());
                    } else {
                        s.browser.error = Some(error.to_string());
                        if s.browser
                            .document
                            .as_ref()
                            .is_some_and(|d| d.viewer.is_some())
                        {
                            if let Some(web) = &s.web {
                                web.clear_preview();
                            }
                        } else {
                            s.show_source(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn table_bar(&self, cx: &Context<Self>) -> Option<Div> {
        if !self.preview {
            return None;
        }
        let display = &self.browser.display;
        let Viewer::Table { sheets, csv } = display.data.as_deref()? else {
            return None;
        };
        let index = display.sheet;
        let active = sheets.get(index)?;
        let pages = active.pages();
        let page = display.page;
        let format = if *csv { Format::Csv } else { Format::Excel };
        let pager = |name: &'static str, icon, target: usize| {
            div()
                .control_id(name)
                .flex_none()
                .p(px(4.))
                .rounded(px(4.))
                .role(Role::Button)
                .aria_label(if name == "sheet-prev" {
                    tr("上一页")
                } else {
                    tr("下一页")
                })
                .child(chrome::icon(icon, chrome::muted(), 11))
                .when(target == page, |d| d.opacity(0.35))
                .when(target != page, |d| {
                    d.cursor_pointer()
                        .hover(|d| d.bg(theme::surface(0x444954)))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.display_preview(format, index, target, cx)
                        }))
                })
        };
        let mut tabs = div()
            .id("sheet-tabs")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .overflow_x_scroll();
        if !csv {
            for (i, sheet) in sheets.iter().enumerate() {
                tabs = tabs.child(
                    div()
                        .control_row("sheet", i)
                        .flex_none()
                        .px(px(10.))
                        .py(px(5.))
                        .role(Role::Button)
                        .aria_label(sheet.name.clone())
                        .aria_selected(i == index)
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .when(i == index, |d| {
                            d.bg(theme::surface(0x303a4c))
                                .text_color(rgb(chrome::selection()))
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .hover(|d| d.bg(theme::surface(0x444954)))
                        .child(sheet.name.clone())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.display_preview(Format::Excel, i, 0, cx)
                        })),
                );
            }
        }
        if *csv && pages == 1 {
            return None;
        }
        Some(
            fonts::caption(Self::bar(), cx)
                .h(px(29.))
                .border_t_1()
                .border_color(theme::rule())
                .gap(px(6.))
                .pr(px(8.))
                .text_color(theme::foreground(DIM))
                .child(tabs)
                .when(pages > 1, |d| {
                    d.child(pager("sheet-prev", "chevron.left", page.saturating_sub(1)))
                        .child(format!("{} / {pages}", page + 1))
                        .child(pager(
                            "sheet-next",
                            "chevron.right",
                            (page + 1).min(pages - 1),
                        ))
                }),
        )
    }

    pub(super) fn viewer_status(&self) -> Option<String> {
        if !self.preview {
            return None;
        }
        let display = &self.browser.display;
        match display.data.as_deref()? {
            Viewer::Picture { dimensions, .. } => Some(dimensions.clone()),
            Viewer::Table { sheets, .. } => {
                let sheet = sheets.get(display.sheet)?;
                Some(if language::english_enabled() {
                    format!("{} rows × {} columns", sheet.row_count(), sheet.columns())
                } else {
                    format!("{} 行 × {} 列", sheet.row_count(), sheet.columns())
                })
            }
        }
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn viewer_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        use crate::fixture::{control, control_at};
        use std::fs;
        if self.engine.fixture_pending() {
            return false;
        }
        let root = self.session.root.clone();
        let samples: &[(&str, &[u8])] = &[
            (
                "销售.xlsx",
                include_bytes!("../../../workbench-services/tests/viewer/sales.xlsx"),
            ),
            (
                "旧版.xls",
                include_bytes!("../../../workbench-services/tests/viewer/legacy.xls"),
            ),
            (
                "山景.png",
                include_bytes!("../../../workbench-services/tests/viewer/scene.png"),
            ),
            (
                "缩略图.jpeg",
                include_bytes!("../../../workbench-services/tests/viewer/scene.jpg"),
            ),
        ];
        let ready = |file: &str| {
            self.preview
                && !self.browser.rendering_pending
                && self
                    .browser
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.path == Path::new(file))
                && self
                    .web
                    .as_ref()
                    .is_some_and(|web| web.fixture_preview_stats(false)[3] == 1)
        };
        match n {
            1 => {
                w.resize(size(px(1160.), px(740.)));
                for &(file, data) in samples {
                    fs::write(root.join(file), data).unwrap();
                }
                fs::write(root.join("门店.csv"),"门店,商品,销售额,备注\r\n上海,抹茶拿铁,268,\"含税, 已结清\"\r\n杭州,手冲咖啡,392,\"加冰\r\n少糖\"\r\n").unwrap();
                fs::write(root.join("分页.csv"), "A,B\n".repeat(2005)).unwrap();
                fs::write(root.join("损坏.xlsx"), "not a workbook").unwrap();
                self.visit("门店.csv".into(), None, w, cx);
            }
            2 if !ready("门店.csv") => return false,
            4 => control("source", w, cx),
            6 => {
                assert!(!self.preview);
                self.source.load("门店,商品,金额\n苏州,红茶,65\n");
                assert!(self.unsaved());
                control("preview", w, cx);
            }
            8 if !ready("门店.csv") => return false,
            9 => {
                assert!(self.unsaved());
                self.act(Op::Save, w, cx);
            }
            10 if self.editor.saving || self.unsaved() => return false,
            11 => {
                assert_eq!(
                    fs::read_to_string(root.join("门店.csv")).unwrap(),
                    "门店,商品,金额\r\n苏州,红茶,65\r\n"
                );
                self.visit("销售.xlsx".into(), None, w, cx);
            }
            12 if !ready("销售.xlsx") => return false,
            14 => control_at("sheet", Some(1), w, cx),
            16 if !ready("销售.xlsx") || self.browser.display.sheet != 1 => return false,
            17 => {
                assert!(self.browser.document.as_ref().unwrap().viewer.is_some());
                self.act(Op::Save, w, cx);
                self.visit("旧版.xls".into(), None, w, cx);
            }
            18 if !ready("旧版.xls") => return false,
            20 => self.visit("山景.png".into(), None, w, cx),
            21 if !ready("山景.png") => return false,
            23 => {
                assert!(self.picture_preview());
                self.act(Op::Preview(false), w, cx);
                assert!(self.preview);
                self.visit("缩略图.jpeg".into(), None, w, cx);
            }
            24 if !ready("缩略图.jpeg") => return false,
            26 => self.visit("损坏.xlsx".into(), None, w, cx),
            27 if self.browser.failure.is_none() => return false,
            28 => {
                assert!(ready("缩略图.jpeg"));
                self.visit("分页.csv".into(), None, w, cx);
            }
            29 if !ready("分页.csv") => return false,
            30 => control("sheet-next", w, cx),
            32 if !ready("分页.csv") || self.browser.display.page != 1 => return false,
            33 => self.visit("山景.png".into(), None, w, cx),
            34 if !ready("山景.png") => return false,
            35 => control_at("picture-zoom", Some(3), w, cx),
            37 if self.browser.display.zoom != 200 => return false,
            38 => self.web.as_ref().unwrap().fixture_picture_wheel(1, true),
            39 if self.browser.display.zoom <= 200 => return false,
            40 => self.web.as_ref().unwrap().fixture_picture_wheel(-1, false),
            42 => {
                assert!(self.browser.display.zoom > 200);
                self.web.as_ref().unwrap().fixture_picture_wheel(-1, true);
            }
            43 if self.browser.display.zoom != 200 => return false,
            44 => control_at("picture-zoom", Some(1), w, cx),
            46 if self.browser.display.zoom != 50 => return false,
            47 => w.resize(size(px(550.), px(710.))),
            49 => self.zoom_menu(w, cx, Some(0)),
            50 if self.browser.display.zoom != 0 => return false,
            52 => {
                w.resize(size(px(1160.), px(740.)));
                self.visit("缩略图.jpeg".into(), None, w, cx);
            }
            53 if !ready("缩略图.jpeg") => return false,
            54 => {
                assert_eq!(self.browser.display.zoom, 0);
                eprintln!("Picture zoom wide=true narrow=true reset=true wheel=true");
                for &(file, data) in samples {
                    assert_eq!(fs::read(root.join(file)).unwrap(), data);
                }
                let identity = self.web.as_ref().unwrap().view.focus_handle(cx);
                self.close_tabs(Path::new("缩略图.jpeg"), Scope::All, w, cx);
                assert!(self.web.is_none() && self.browser.document.is_none());
                assert!(self.browser.display.data.is_none());
                assert!(self.browser.renders.idle.is_some());
                self.ensure_web(w, cx);
                assert!(self.browser.renders.idle.is_none());
                assert!(self.web.as_ref().unwrap().view.focus_handle(cx) == identity);
                self.reset_document_preview(cx);
            }
            55 if self.browser.renders.idle.is_some() => return false,
            55 => {
                assert!(self.web.is_none());
                self.visit("销售.xlsx".into(), None, w, cx);
            }
            56 if !ready("销售.xlsx") => return false,
            56 => {
                for i in 0..18 {
                    self.display_preview(Format::Excel, i % 2, 0, cx);
                }
                let queue = &self.browser.renders;
                assert!(queue.running.as_ref().unwrap().load(Ordering::Relaxed));
                assert_eq!(queue.latest.as_ref().unwrap().sheet, 1);
            }
            57 if !ready("销售.xlsx") || self.browser.display.sheet != 1 => return false,
            57 => {
                let queue = &self.browser.renders;
                assert!(queue.running.is_none() && queue.latest.is_none());
                assert!(self.browser.preview_error.is_none());
                eprintln!("Viewer rapid_latest=true");
                eprintln!("Viewer reuse=true retired=true reopen=true");
                eprintln!(
                    "Viewer CSV source=true saved=true pages=true Excel xls=true sheets=true images=true unchanged=true malformed=true"
                );
                w.remove_window();
                return true;
            }
            _ => {}
        }
        cx.notify();
        crate::request_fixture_frame(w, cx);
        if let Some(label) = match n {
            3 => Some(c"viewer-csv"),
            5 => Some(c"viewer-source"),
            8 => Some(c"viewer-edited"),
            13 => Some(c"viewer-excel"),
            16 => Some(c"viewer-sheet"),
            19 => Some(c"viewer-legacy"),
            22 => Some(c"viewer-png"),
            25 => Some(c"viewer-jpeg"),
            32 => Some(c"viewer-page"),
            37 => Some(c"viewer-zoom"),
            40 => Some(c"viewer-wheel"),
            46 => Some(c"viewer-half"),
            51 => Some(c"viewer-compact"),
            _ => None,
        } {
            self.engine.fixture_screenshot(&self.shells[0], label);
        }
        true
    }
}
