use super::*;
#[cfg(debug_assertions)]
mod probe;
use ghostty_host::titles::{self, SheetAction};
use workbench_services::search::PreviewLine;

// Keep the owning window out of GPUI's child render subscriptions.
#[derive(Clone)]
struct Model {
    query: Query,
    results: Rc<Results>,
    context: Rc<Vec<PreviewLine>>,
    selected: usize,
    scroll: ScrollHandle,
    error: Option<String>,
    scope_error: Option<String>,
    preview_error: Option<String>,
    removed: Rgba,
    pending: bool,
    preview_pending: bool,
    indexing: bool,
    recent: bool,
}
impl Workbench {
    fn search_model(&self) -> Model {
        let f = &self.finder;
        Model {
            query: f.query.clone(),
            results: f.results.clone(),
            context: f.context.clone(),
            selected: f.selected,
            scroll: f.scroll.clone(),
            error: f.error.clone(),
            scope_error: f.scope_error.clone(),
            preview_error: f.preview_error.clone(),
            removed: self.git_removed(),
            pending: f.pending,
            preview_pending: f.preview_pending,
            indexing: f.scan.is_some() && f.index.is_none(),
            recent: !self.browser.navigation.recent().is_empty(),
        }
    }
}
enum Request {
    Action(Op),
    Hit(usize, bool, Rc<Results>),
}
pub(super) struct SearchSheet {
    parent: isize,
    focus: FocusHandle,
    input: Rc<Pane>,
    folder: Rc<Pane>,
    preview: Pane,
    message: Pane,
    #[cfg(debug_assertions)]
    probe: probe::Frames,
    model: Model,
    request: Option<Request>,
}
impl SearchSheet {
    fn sync(&mut self, m: Model, cx: &mut Context<Self>) {
        let f = &self.model;
        if f.query != m.query
            || !Rc::ptr_eq(&f.results, &m.results)
            || !Rc::ptr_eq(&f.context, &m.context)
            || f.selected != m.selected
            || f.error != m.error
            || f.scope_error != m.scope_error
            || f.preview_error != m.preview_error
            || f.removed != m.removed
            || f.pending != m.pending
            || f.preview_pending != m.preview_pending
            || f.indexing != m.indexing
            || f.recent != m.recent
        {
            if !Rc::ptr_eq(&f.context, &m.context)
                && let Some(hit) = m.results.hits.get(m.selected)
            {
                self.preview.search_lines(
                    hit.line,
                    m.context
                        .iter()
                        .map(|line| (line.number, line.text.as_str(), line.highlight.clone())),
                );
            }
            self.model = m;
            #[cfg(debug_assertions)]
            self.probe.changed();
            cx.notify()
        }
    }
    pub(super) fn focus_input(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.input.view.focus_handle(cx).focus(w, cx);
    }
    fn dispatch(&mut self, op: Op, _: &mut Window, _: &mut Context<Self>) {
        self.request = Some(Request::Action(op));
    }
    fn hit(&mut self, i: usize, open: bool, _: &mut Window, _: &mut Context<Self>) {
        self.request = Some(Request::Hit(i, open, self.model.results.clone()));
    }
    fn end(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        crate::sheet::dismiss(self.parent, w, cx);
    }
}
impl Workbench {
    pub(super) fn begin_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = titles::parent(w) else {
            return self.search_failure(w, cx);
        };
        let owner = w.window_handle().downcast::<Workbench>().unwrap();
        let epoch = self.finder.epoch;
        let engine = self.engine.clone();
        let model = self.search_model();
        let [width, height] = titles::visible_size(w);
        let bounds = crate::sheet::centered(
            size(px((width * 0.92).min(1040.)), px((height * 0.86).min(680.))),
            cx,
        );
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                show: false,
                focus: false,
                is_minimizable: false,
                is_resizable: true,
                window_min_size: Some(size(
                    bounds.size.width.min(px(520.)),
                    bounds.size.height.min(px(380.)),
                )),
                ..Default::default()
            },
            move |child, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    crate::sheet::bind_to_parent(owner.into(), parent, child, cx);
                    let [input, folder] = std::array::from_fn(|index| {
                        let p = engine.pane(Kind::Query, child, cx);
                        p.search_field(index == 0);
                        p.view.reserve_action::<CloseWindow>();
                        p.view.reserve_action::<First>();
                        p.view.reserve_action::<Second>();
                        p.view.reserve_action::<Escape>();
                        Rc::new(p)
                    });
                    let message = engine.pane(Kind::Query, child, cx);
                    message.view.reserve_action::<CloseWindow>();
                    message.view.reserve_action::<First>();
                    message.view.reserve_action::<Second>();
                    message.view.reserve_action::<Escape>();
                    let preview = engine.pane(Kind::SearchPreview, child, cx);
                    preview.view.reserve_action::<CloseWindow>();
                    preview.view.reserve_action::<First>();
                    preview.view.reserve_action::<Second>();
                    preview.view.reserve_action::<Escape>();
                    SearchSheet {
                        #[cfg(debug_assertions)]
                        probe: Default::default(),
                        message,
                        preview,
                        parent,
                        focus,
                        input,
                        folder,
                        model,
                        request: None,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let opened = pending.await;
            cx.update(|cx| {
                let Ok(h) = opened else {
                    let _ = owner.update(cx, |s, w, cx| {
                        if s.finder.epoch == epoch && s.modal == Some(Modal::Finder) {
                            s.search_failure(w, cx)
                        }
                    });
                    return;
                };
                let _ = h.update(cx, |v, child, cx| {
                    let ok = owner
                        .update(cx, |s, w, cx| {
                            if s.finder.epoch != epoch || s.modal != Some(Modal::Finder) {
                                return false;
                            }
                            if !titles::config_sheet(child, parent, SheetAction::Begin) {
                                s.search_failure(w, cx);
                                return false;
                            }
                            v.input.inherit_editor_face(&s.source);
                            let f = &mut s.finder;
                            v.input.set_query(
                                f.label(),
                                Some(
                                    &f.input
                                        .query()
                                        .map_or_else(|| f.query.pattern.clone(), |q| q.0),
                                ),
                            );
                            v.folder.set_query(tr("所有文件夹"), Some(&f.query.folder));
                            v.folder
                                .query_help(tr("通过相对项目根目录的文件夹路径指定范围"));
                            f.saved = Some([
                                std::mem::replace(&mut f.input, v.input.clone()),
                                std::mem::replace(&mut f.folder, v.folder.clone()),
                            ]);
                            f.sheet = Some(h);
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if ok {
                        v.focus_input(child, cx);
                        cx.notify()
                    } else {
                        child.remove_window()
                    }
                });
            })
        })
        .detach();
    }
    fn search_failure(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.act(Op::Escape, w, cx);
        self.notice = tr("无法打开项目搜索窗口").to_owned();
        cx.notify();
    }
    pub(crate) fn close_search(&mut self, cx: &mut Context<Self>) {
        let f = &mut self.finder;
        f.epoch += 1;
        if let Some([input, folder]) = f.saved.take() {
            f.input = input;
            f.folder = folder;
        }
        if let Some(h) = f.sheet.take() {
            let _ = h.update(cx, |v, w, cx| v.end(w, cx));
        }
        f.stop();
    }
    pub(super) fn sync_search(&self, cx: &mut App) {
        if let Some(h) = self.finder.sheet {
            let _ = h.update(cx, |v, _, cx| v.sync(self.search_model(), cx));
        }
    }
    pub(super) fn poll_search_sheet(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(h) = self.finder.sheet else {
            return false;
        };
        let outside = titles::sheet_outside(w, false) == 1;
        let request = h
            .update(cx, |v, child, cx| {
                if outside || titles::config_sheet(child, v.parent, SheetAction::Finished) {
                    return Some(Request::Action(Op::Escape));
                }
                v.sync(self.search_model(), cx);
                v.request.take()
            })
            .unwrap_or(Some(Request::Action(Op::Escape)));
        match request {
            Some(Request::Action(op)) => self.act(op, w, cx),
            Some(Request::Hit(i, open, results)) if Rc::ptr_eq(&results, &self.finder.results) => {
                if open {
                    self.submit_hit(i, w, cx)
                } else {
                    self.select_hit(i, cx)
                }
            }
            _ => return false,
        }
        true
    }
    #[cfg(debug_assertions)]
    pub(crate) fn check_search_sheet(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(h) = self.finder.sheet else {
            return false;
        };
        let send = |action: Box<dyn gpui::Action>, cx: &mut App| {
            h.update(cx, |_, child, cx| child.dispatch_action(action, cx))
                .is_ok()
        };
        match n {
            0 => send(Box::new(Second), cx),
            1 => self.finder.query.text && send(Box::new(First), cx),
            2 => {
                if self.finder.query.text || self.finder.results.hits.len() != 1 {
                    return false;
                }
                self.act(Op::Query(Choice::Folder), w, cx);
                true
            }
            3 => self.finder.folder.fixture_folder(true),
            4 => {
                self.finder.folder.fixture_folder(false)
                    && self.finder.query.pattern == "demo"
                    && self.finder.query.folder.is_empty()
            }
            _ => false,
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn draw_search_preview(&self, cx: &mut App) {
        if let Some(h) = self.finder.sheet {
            let _ = h.update(cx, |sheet, w, cx| {
                sheet.preview.view.focus_handle(cx).focus(w, cx);
                crate::request_fixture_frame(w, cx);
            });
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn preview_probe(&self, cx: &mut App) -> bool {
        self.finder.sheet.is_some_and(|h| {
            h.update(cx, |v, _, _| v.preview.fixture_search_selection())
                .unwrap_or(false)
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn search_probe(&self, cx: &mut App) -> bool {
        self.finder.sheet.is_some_and(|h| {
            h.update(cx, |v, w, cx| {
                titles::config_sheet(w, v.parent, SheetAction::Attached)
                    && v.input.fixture_attached()
                    && v.input.view.focus_handle(cx).is_focused(w)
            })
            .unwrap_or(false)
        })
    }
}
impl Render for SearchSheet {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = &self.model;
        let text = f.query.text;
        let size = cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13) as f32;
        let line = (size * 1.23).ceil();
        let background = theme::surface(PANEL);
        let text_color = theme::foreground(INK);
        let plain = |id: &'static str, label: &'static str, op: Op| {
            let node = div();
            #[cfg(debug_assertions)]
            let node = node.on_children_prepainted({
                let probe = self.probe.clone();
                move |frames, _, _| {
                    if let Some(frame) = frames.first() {
                        probe.controls.borrow_mut().insert(id, frame.center());
                    }
                }
            });
            node.id(id)
                .role(Role::Button)
                .aria_label(tr(label))
                .cursor_pointer()
                .flex_none()
                .child(tr(label))
                .active(|d| d.opacity(0.65))
                .on_click(cx.listener(move |s, _, w, cx| s.dispatch(op, w, cx)))
        };
        let btn = |id, label, selected: bool, choice| {
            plain(id, label, Op::Query(choice))
                .aria_toggled(selected.into())
                .px(px(7.))
                .h(px((line + 3.).max(19.)))
                .flex()
                .items_center()
                .text_size(px((size - 2.).max(9.)))
                .rounded(px(5.))
                .bg(text_color.opacity(if selected { 0.19 } else { 0.075 }))
                .hover(move |d| d.bg(text_color.opacity(if selected { 0.24 } else { 0.12 })))
        };
        let shade = |opacity| {
            let mut c = theme::foreground(INK);
            c.a = opacity;
            c
        };
        let query_fill = background.blend(shade(0.06));
        let preview_fill = background.blend(shade(0.04));
        self.input.message_background(u32::from(query_fill) >> 8);
        self.folder.message_background(u32::from(background) >> 8);
        self.preview
            .search_preview_background(u32::from(preview_fill) >> 8);
        let input_height = self.input.field_height().max(line);
        let folder_height = self.folder.field_height().max(line);
        let header = |id, label, selected, choice| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(tr(label))
                .aria_selected(selected)
                .aria_keyshortcuts(if matches!(choice, Choice::Files) {
                    "⌘1"
                } else {
                    "⌘2"
                })
                .pt(px(7.))
                .pb(px(6.))
                .border_b_1()
                .border_color(rgba(0))
                .active(|d| d.opacity(0.65))
                .cursor_pointer()
                .text_color(theme::foreground(if selected { INK } else { DIM }))
                .when(selected, |d| {
                    d.border_b_1().border_color(theme::foreground(INK))
                })
                .child(tr(label))
                .tooltip(help(if matches!(choice, Choice::Files) {
                    "查找文件（⌘1）"
                } else {
                    "搜索文件内容（⌘2）"
                }))
                .on_click(cx.listener(move |s, _, w, cx| s.dispatch(Op::Query(choice), w, cx)))
        };
        let rows = div();
        #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
        let rows = if text && std::env::var_os("WB_SEARCH_METRICS").is_some() {
            let complete = !f.pending;
            let id = if f.query.pattern.is_empty() && complete && f.results.hits.is_empty() {
                -1
            } else if let Some(hit) = f.results.hits.first() {
                let n = f
                    .query
                    .pattern
                    .strip_prefix("WorkbenchNeedle")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                let dir = (37 * n + 50) % 100;
                let file = (13 * dir + 9) % 100;
                assert_eq!(f.results.hits.len(), 1);
                assert_eq!(
                    hit.path,
                    PathBuf::from(format!("dir{dir:03}/file{file:03}.txt"))
                );
                assert_eq!(hit.line, 1);
                assert!(hit.snippet.contains(&f.query.pattern));
                n as i32
            } else {
                -2
            };
            // Tracked lists place their row geometry in the scroll handle.
            let scroll = f.scroll.clone();
            rows.on_children_prepainted(move |_, _, _| {
                let mut frame = scroll.bounds_for_item(0).unwrap_or_default();
                frame.origin += scroll.offset();
                ghostty_host::search_metrics::row(id, complete, frame);
            })
        } else {
            rows
        };
        let mut rows = rows
            .id("result-list")
            .role(Role::List)
            .aria_label(tr("搜索结果"))
            .p(px(5.))
            .gap(px(1.))
            .track_scroll(&f.scroll)
            .flex()
            .flex_col()
            .min_h_0()
            .flex_1()
            .overflow_y_scroll();
        if let Some(error) = &f.error {
            let available = w.viewport_size();
            rows = rows.child(div().p(px(7.)).flex_none().child(selectable::text(
                &self.message,
                error,
                f32::from(available.width) - 24.,
                f.removed,
                background,
                (f32::from(available.height) - 200.).max(64.),
            )));
        }
        if let Some(error) = &f.scope_error {
            rows = rows.child(div().p(px(7.)).text_color(f.removed).child(error.clone()));
        }
        if !text && f.query.pattern.trim().is_empty() && f.recent && !f.results.hits.is_empty() {
            rows = rows.child(
                div()
                    .px(px(8.))
                    .text_color(theme::foreground(DIM))
                    .child(tr("最近文件")),
            );
        }
        if f.error.is_none() && !f.pending && f.results.hits.is_empty() {
            rows = rows.child(div().p(px(7.)).text_color(theme::foreground(DIM)).child(
                if text && !f.query.has_pattern() {
                    tr("输入要搜索的文字")
                } else {
                    tr("没有匹配项")
                },
            ));
        }
        for (i, hit) in f.results.hits.iter().enumerate() {
            let path = hit.path.display().to_string();
            let name = projects::name(&hit.path);
            let show_location = text || name != path;
            let title = if text { hit.snippet.clone() } else { name };
            let location = if text {
                format!("{path}:{}", hit.line)
            } else {
                path
            };
            rows = rows.child(
                div()
                    .id(("hit", i))
                    .role(Role::Button)
                    .aria_label(if show_location {
                        format!("{title}  {location}")
                    } else {
                        title.clone()
                    })
                    .aria_selected(i == f.selected)
                    .when(i == f.selected, |d| d.aria_active_descendant())
                    .when(text, |d| {
                        d.aria_description(tr("打开结果")).aria_keyshortcuts("↩")
                    })
                    .tooltip(path_help(location.clone()))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .border_l_1()
                    .border_color(rgba(0))
                    .pl(px(6.))
                    .pr(px(7.))
                    .py(px(5.))
                    .cursor_pointer()
                    .when(i == f.selected, |d| {
                        d.bg(shade(0.13)).border_color(theme::foreground(INK))
                    })
                    .child(div().truncate().child(title))
                    .when(show_location, |d| {
                        d.child(
                            div()
                                .truncate()
                                .text_ellipsis_middle()
                                .text_color(theme::foreground(DIM))
                                .child(location),
                        )
                    })
                    .when(text, |row| {
                        row.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                s.hit(i, e.click_count == 2, w, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .on_a11y_action(AccessibleAction::Click, {
                            let sheet = cx.weak_entity();
                            move |_, w, cx| {
                                let _ = sheet.update(cx, |s, cx| s.hit(i, false, w, cx));
                            }
                        })
                    })
                    .when(!text, |row| {
                        row.on_click(cx.listener(move |s, _, w, cx| s.hit(i, true, w, cx)))
                    }),
            );
        }
        let mut panel = fonts::apply(
            div()
                .flex()
                .flex_col()
                .overflow_hidden()
                .bg(background)
                .line_height(px(line))
                .text_size(px(13.))
                .text_color(theme::foreground(INK)),
            cx,
            0,
        )
        .size_full()
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.dispatch(Op::Escape, w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.dispatch(Op::Escape, w, cx)))
        .on_action(cx.listener(|s, _: &First, w, cx| s.dispatch(Op::Tab(0), w, cx)))
        .on_action(cx.listener(|s, _: &Second, w, cx| s.dispatch(Op::Tab(1), w, cx)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            Workbench::bar()
                .gap(px(12.))
                .px(px(11.))
                .h(px(line + 15.))
                .items_center()
                .bg(theme::surface(PANEL))
                .child(header("files", "文件", !text, Choice::Files))
                .child(header("text", "文本", text, Choice::Text))
                .child(div().flex_1())
                .child(plain("close-search", "关闭", Op::Escape).aria_keyshortcuts("Esc")),
        )
        .child(
            Workbench::bar()
                .bg(query_fill)
                .border_b_0()
                .gap(px(9.))
                .px(px(10.))
                .h(px(input_height + 20.))
                .child(chrome::icon("magnifyingglass", chrome::muted(), size as u8))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(input_height))
                        .child(self.input.view.clone()),
                )
                .when(text, |d| {
                    d.child(
                        btn("case", "区分大小写", f.query.case, Choice::Case)
                            .tooltip(help("区分大写和小写字母")),
                    )
                    .child(
                        btn("regex", "正则", f.query.regex, Choice::Regex)
                            .tooltip(help("使用 ripgrep 正则表达式语法")),
                    )
                }),
        )
        .child(
            Workbench::bar()
                .gap(px(8.))
                .px(px(11.))
                .h(px(folder_height + 15.))
                .bg(background)
                .child(
                    div()
                        .text_color(theme::foreground(DIM))
                        .child(crate::tr("范围")),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(folder_height))
                        .child(self.folder.view.clone()),
                )
                .child(plain("folder", "选择文件夹…", Op::Query(Choice::Folder)))
                .when(!f.query.folder.is_empty(), |d| {
                    d.child(plain("clear-folder", "清除", Op::Query(Choice::Clear)))
                }),
        );
        let mut body = div().flex_1().min_h_0().flex().flex_col().child(rows);
        if text && let Some(hit) = f.results.hits.get(f.selected) {
            let mut preview = div().flex_1().min_h_0().overflow_hidden();
            if f.preview_pending || f.preview_error.is_some() || f.context.is_empty() {
                let message = f.preview_error.clone().unwrap_or_else(|| {
                    if f.preview_pending {
                        tr("正在加载预览…")
                    } else {
                        tr("匹配行已不在文件中。")
                    }
                    .to_string()
                });
                preview = preview.child(
                    div()
                        .p(px(10.))
                        .text_color(if f.preview_error.is_some() {
                            f.removed
                        } else {
                            theme::foreground(DIM)
                        })
                        .child(message),
                );
            } else {
                preview = preview.child(self.preview.view.clone());
            }
            body = body.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .h(relative(0.45))
                    .bg(preview_fill)
                    .border_t_1()
                    .border_color(theme::rule())
                    .child(
                        Workbench::bar()
                            .bg(rgba(0))
                            .h(px(line + 11.))
                            .gap(px(8.))
                            .px(px(10.))
                            .text_color(theme::foreground(DIM))
                            .child(tr("预览"))
                            .child(
                                div()
                                    .id("preview-path")
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .tooltip(path_help(hit.path.display().to_string()))
                                    .child(hit.path.display().to_string()),
                            )
                            .child(tr("第 {} 行").replace("{}", &hit.line.to_string())),
                    )
                    .child(preview),
            );
        }
        panel = panel.child(body);
        let status = if f.pending && f.indexing {
            tr("正在扫描文件…").to_owned()
        } else if f.pending {
            tr("正在搜索…").to_owned()
        } else if f.results.more {
            tr("显示前 200 个结果").to_owned()
        } else if f.results.hits.is_empty() {
            String::new()
        } else if f.results.hits.len() == 1 {
            tr("1 个结果").to_owned()
        } else {
            tr("{} 个结果").replace("{}", &f.results.hits.len().to_string())
        };
        panel.child(
            Workbench::bar()
                .gap(px(8.))
                .px(px(9.))
                .h(px(line + 19.))
                .text_color(theme::foreground(DIM))
                .bg(background)
                .border_t_1()
                .border_b_0()
                .when(f.pending, |d| {
                    d.child(tools::task_progress(cx.reduce_motion()))
                })
                .child(div().truncate().child(status))
                .child(div().flex_1())
                .child(if text {
                    tr("↑↓ 预览   双击或按 ↩ 打开")
                } else {
                    tr("↑↓ 选择   ↩ 打开")
                }),
        )
    }
}
