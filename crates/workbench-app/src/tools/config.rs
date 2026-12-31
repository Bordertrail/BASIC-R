use super::*;
use workbench_services::configuration::Review;
pub(crate) struct Configuration {
    pub inputs: [Pane; 2],
    pub review: Option<Review>,
    pub error: Option<String>,
    pub picker: Option<usize>,
    anchors: [std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>; 2],
}
impl Configuration {
    fn set_url(input: &Pane, index: usize, value: &str) {
        input.set_query(
            ["http://localhost:5173", "http://localhost:8080"][index],
            Some(value),
        );
        input.launcher_command(tr(["前端本地地址", "后端本地地址"][index]));
    }
    pub(crate) fn url_inputs(
        engine: &Engine,
        review: &Review,
        w: &mut Window,
        cx: &mut App,
    ) -> [Pane; 2] {
        let inputs = std::array::from_fn(|i| {
            let field = engine.pane(Kind::Query, w, cx);
            field.view.reserve_action::<CloseWindow>();
            Self::set_url(&field, i, &review.urls[i]);
            field
        });
        Pane::launcher_pair(&inputs);
        Self::focus_url(&inputs[0], w, cx);
        inputs
    }
    fn focus_url(input: &Pane, w: &mut Window, cx: &mut App) {
        input.view.focus_handle(cx).focus(w, cx);
        input.launcher_select_all();
    }
    pub fn new(inputs: [Pane; 2]) -> Self {
        Self {
            inputs,
            review: None,
            error: None,
            picker: None,
            anchors: Default::default(),
        }
    }
}
use ghostty_host::titles::{self, SheetAction};

pub(crate) struct Notes {
    warning: Pane,
    error: Pane,
}
impl Notes {
    pub(crate) fn new(engine: &Engine, w: &mut Window, cx: &mut App) -> Self {
        let mut make = || {
            let pane = engine.pane(Kind::Query, w, cx);
            pane.view.reserve_action::<CloseWindow>();
            pane.view.reserve_action::<Escape>();
            pane
        };
        Self {
            warning: make(),
            error: make(),
        }
    }
}
pub(super) struct ReviewWindow {
    notes: Notes,
    parent: isize,
    root: PathBuf,
    form: Configuration,
    focus: FocusHandle,
    pending: Option<Op>,
    saving: bool,
}
impl ReviewWindow {
    fn dispatch(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.pending.is_some() {
            return;
        }
        match op {
            Op::Task(_) => self.form.choose(op, w),
            Op::Close | Op::Escape => self.pending = Some(Op::Escape),
            Op::Confirm => self.pending = Some(Op::Confirm),
            _ => return,
        }
        cx.notify();
    }
    fn end(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        crate::sheet::dismiss(self.parent, w, cx);
    }
}
impl Render for ReviewWindow {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fonts::apply(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .text_size(px(13.))
                .text_color(theme::foreground(INK))
                .bg(appearance::sheet_fill()),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.dispatch(Op::Escape, w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.dispatch(Op::Escape, w, cx)))
        .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
            if e.keystroke.key == "enter" && s.focus.is_focused(w) {
                s.dispatch(Op::Confirm, w, cx)
            }
        }))
        .child(config_card(
            &self.form,
            &self.notes,
            &self.root,
            self.saving,
            cx,
            Self::dispatch,
        ))
    }
}
impl Workbench {
    pub(super) fn prepare_config(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tools.loading || self.tools.config_pending || self.modal.is_some() {
            return;
        }
        let Some(parent) = titles::parent(w) else {
            self.tools.config_error = Some(tr("无法打开配置审查窗口").into());
            cx.notify();
            return;
        };
        self.tools.config_error = None;
        self.tools.config_pending = true;
        self.open_modal(Modal::Configuration, w, cx);
        let root = self.session.root.clone();
        let preferred = self.tools.commands.pair();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut review = Review::prepare(&root)?;
                    review.prefer(preferred)?;
                    Ok::<_, std::io::Error>(review)
                })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| match result {
                Err(e) => s.end_config(Some(crate::language::workspace_error(e)), w, cx),
                Ok(review) => s.begin_config(parent, review, w, cx),
            });
        })
        .detach();
    }
    fn begin_config(
        &mut self,
        parent: isize,
        review: Review,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = w.window_handle().downcast::<Workbench>().unwrap();
        let root = self.session.root.clone();
        let engine = self.engine.clone();
        let height = initial_height(&review, cx);
        let bounds = crate::sheet::centered(size(px(530.), px(height)), cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                show: false,
                focus: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |child, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(child, cx);
                    crate::sheet::bind_to_parent(owner.into(), parent, child, cx);
                    let inputs = Configuration::url_inputs(&engine, &review, child, cx);
                    let mut form = Configuration::new(inputs);
                    form.review = Some(review);
                    ReviewWindow {
                        notes: Notes::new(&engine, child, cx),
                        parent,
                        root,
                        form,
                        focus,
                        saving: false,
                        pending: None,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let result = pending.await;
            cx.update(|cx| {
                let handle = match result {
                    Ok(handle) => handle,
                    Err(e) => {
                        let _ =
                            owner.update(cx, |s, w, cx| s.end_config(Some(e.to_string()), w, cx));
                        return;
                    }
                };
                let _ = handle.update(cx, |_, child, cx| {
                    let ready = owner
                        .update(cx, |s, w, cx| {
                            if s.modal != Some(Modal::Configuration) {
                                return false;
                            }
                            if !titles::config_sheet(child, parent, SheetAction::Begin) {
                                s.end_config(Some(tr("无法打开配置审查窗口").into()), w, cx);
                                return false;
                            }
                            s.tools.config = Some(handle);
                            s.tools.config_pending = false;
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !ready {
                        child.remove_window();
                    }
                });
            })
        })
        .detach();
    }
    fn end_config(&mut self, error: Option<String>, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = self.tools.config.take() {
            let _ = sheet.update(cx, |s, w, cx| s.end(w, cx));
        }
        self.tools.config_pending = false;
        self.tools.config_error = error;
        self.modal = None;
        if let Some(f) = self.previous.take() {
            f.focus(w, cx);
        }
        cx.notify();
    }
    pub(crate) fn config_action(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        if self.tools.config_pending {
            return;
        }
        let Some(handle) = self.tools.config else {
            return;
        };
        if matches!(op, Op::Escape | Op::Close) {
            if !handle
                .update(cx, |v, _, _| v.form.picker.take().is_some())
                .unwrap_or(false)
            {
                self.end_config(None, w, cx);
            }
            return;
        }
        let dirty = self.browser.document.as_ref().filter(|_| self.unsaved());
        let Ok(Some(copy)) = handle.update(cx, |v, child, cx| {
            if !matches!(op, Op::Confirm) {
                v.dispatch(op, child, cx);
                return None;
            }
            let mut copy = v.form.review.clone()?;
            if dirty.is_some_and(|doc| copy.uses_file(&doc.path)) {
                v.form.error = Some(tr("请先保存配置文件中的编辑").into());
                cx.notify();
                return None;
            }
            for (input, url) in v.form.inputs.iter().zip(&mut copy.urls) {
                *url = input.query()?.0;
            }
            if !copy.has_additions() {
                return None;
            }
            v.saving = true;
            v.form.error = None;
            cx.notify();
            Some(copy)
        }) else {
            return;
        };
        self.tools.config_pending = true;
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { copy.write() })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                if s.tools.config != Some(handle) {
                    return;
                }
                s.tools.config_pending = false;
                match result {
                    Ok(commands) => {
                        s.end_config(None, w, cx);
                        s.notice = tr("已保存项目配置").into();
                        s.apply_commands(commands, cx);
                    }
                    Err(e) => {
                        let _ = handle.update(cx, |v, _, cx| {
                            v.saving = false;
                            v.form.error = Some(crate::language::workspace_error(e));
                            cx.notify();
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn poll_config(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let outside = titles::sheet_outside(w, false) == 1;
        if self.tools.config_pending {
            return;
        }
        let Some(handle) = self.tools.config else {
            return;
        };
        let result = handle.update(cx, |v, child, cx| {
            if titles::config_sheet(child, v.parent, SheetAction::Finished) {
                return Err(());
            }
            Ok(if outside {
                Some(Op::Escape)
            } else {
                v.pending.take().or_else(|| v.form.poll(child, cx))
            })
        });
        match result {
            Ok(Ok(Some(op))) => self.config_action(op, w, cx),
            Ok(Ok(None)) => {}
            _ => self.end_config(Some(tr("无法打开配置审查窗口").into()), w, cx),
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn config_fixture_waiting(&self, step: u32, cx: &mut App) -> bool {
        let Some(h) = self.tools.config else {
            return true;
        };
        h.update(cx, |v, child, cx| {
            let ready = titles::config_sheet(child, v.parent, SheetAction::Attached)
                && v.form.inputs.iter().all(Pane::fixture_attached)
                && !v.saving
                && (step != 143
                    || (v.form.error.is_some()
                        && v.notes.error.fixture_attached()
                        && v.form.review.as_ref().is_some_and(|r| {
                            r.missing.is_empty() || v.notes.warning.fixture_attached()
                        })));
            if !ready {
                crate::request_fixture_frame(child, cx);
            }
            !ready
        })
        .unwrap_or(true)
    }
    #[cfg(debug_assertions)]
    pub(super) fn config_retry_probe(
        &mut self,
        step: u32,
        port: u16,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        const INVALID: &str = "https://example.invalid";
        const VALID: &str = "http://localhost:5173/after-retry";
        let root = &self.session.root;
        let path = root.join(workbench_services::configuration::FILENAME);
        let original = format!(
            r#"{{"frontend":"exec /bin/zsh -f ./probe.zsh","serviceURLs":{{"frontend":"http://127.0.0.1:{port}"}}}}"#
        );
        const FRONT: &str = "http://localhost:4173/frontend";
        let previous = format!("http://127.0.0.1:{port}");
        let set = |handle: Option<WindowHandle<ReviewWindow>>,
                   frontend: &str,
                   backend: &str,
                   cx: &mut App| {
            handle.is_some_and(|h| {
                h.update(cx, |s, _, cx| {
                    cx.notify();
                    s.form
                        .inputs
                        .iter()
                        .zip([frontend, backend])
                        .enumerate()
                        .all(|(i, (input, url))| {
                            Configuration::set_url(input, i, url);
                            input.query().is_some_and(|(text, _)| text == url)
                        })
                })
                .unwrap_or(false)
            })
        };
        let saved = |front: &str| {
            Commands::read(root).ok().flatten().is_some_and(|data| {
                data == self.tools.commands
                    && data.endpoints.is_some_and(|ep| {
                        ep.frontend.as_deref() == Some(front)
                            && ep.backend.as_deref() == Some(VALID)
                    })
                    && data.frontend.as_deref() == Some("exec /bin/zsh -f ./probe.zsh")
            })
        };
        match step {
            133 | 150 | 158 | 166 => {
                std::fs::write(root.join("composer.json"), "{}").unwrap();
                self.act(Op::Task(Action::Configure), w, cx);
                self.modal == Some(Modal::Configuration)
            }
            137 => self.config_probe(cx) && set(self.tools.config, &previous, INVALID, cx),
            139 | 146 | 162 => self.click_config("config-write", cx),
            143 => {
                let ok = self.tools.config.is_some_and(|h| {
                    h.update(cx, |s, _, _| {
                        let missing = &s.form.review.as_ref().unwrap().missing;
                        if !missing.is_empty() {
                            let warning =
                                tr("本机常用路径未找到工具：{}").replace("{}", &missing.join(", "));
                            if !s.notes.warning.fixture_label_copy(&warning) {
                                return false;
                            }
                            eprintln!("Config missing_tools_copy=true count={}", missing.len());
                        }
                        !s.saving
                            && s.form.error.as_deref().is_some_and(|e| {
                                !e.is_empty() && s.notes.error.fixture_label_copy(e)
                            })
                            && s.form.inputs[1]
                                .query()
                                .is_some_and(|(url, _)| url == INVALID)
                    })
                    .unwrap_or(false)
                });
                self.config_capture(c"config-invalid", cx);
                ok && std::fs::read_to_string(path).is_ok_and(|s| s == original)
            }
            144 => set(self.tools.config, &previous, VALID, cx),
            149 => {
                let ok = self.modal.is_none() && self.tools.config.is_none() && saved(&previous);
                if ok {
                    eprintln!(
                        "Config invalid_copy=true rejected=true unchanged=true retained=true retry=true"
                    );
                }
                ok
            }
            153 | 160 => {
                self.tools.config.is_some_and(|h| {
                    h.update(cx, |s, _, _| {
                        s.form
                            .inputs
                            .iter()
                            .zip([previous.as_str(), VALID])
                            .all(|(p, url)| p.query().is_some_and(|(v, _)| v == url))
                    })
                    .unwrap_or(false)
                }) && set(
                    self.tools.config,
                    &format!("  {FRONT}  "),
                    if step == 153 { "" } else { VALID },
                    cx,
                )
            }
            155 => self.click_config("config-cancel", cx),
            157 => self.modal.is_none() && self.tools.config.is_none() && saved(&previous),
            165 => {
                let ok = self.modal.is_none() && self.tools.config.is_none() && saved(FRONT);
                if ok {
                    eprintln!(
                        "Config frontend=true backend=true cancel=true reopened=true trimmed=true command=true"
                    );
                }
                ok
            }
            _ => true,
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn click_config(&self, id: &'static str, cx: &mut App) -> bool {
        self.tools.config.is_some_and(|h| {
            h.update(cx, |_, w, cx| crate::fixture::control(id, w, cx))
                .is_ok()
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn config_probe(&self, cx: &mut App) -> bool {
        self.tools.config.is_some_and(|h| {
            h.update(cx, |v, child, _| {
                titles::config_sheet(child, v.parent, SheetAction::Attached)
                    && v.form.inputs[0].fixture_attached()
            })
            .unwrap_or(false)
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn config_capture(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(h) = self.tools.config {
            let _ = h.update(cx, |v, child, cx| {
                crate::prepare_snapshot(child, cx);
                child.refresh();
                self.engine.fixture_screenshot(&v.form.inputs[0], label);
            });
        }
    }
}
// Start close to the intrinsic size before AppKit attaches the sheet. The
// measured card below also handles wrapping, user fonts and inline errors.
pub(crate) fn initial_height(review: &Review, cx: &App) -> f32 {
    let mut height = 248.;
    for i in 0..2 {
        if !review.keeps(i) && !review.choices[i].is_empty() {
            height += 4.;
            if review.suggested(i).is_some() {
                height += 16.;
            }
        }
    }
    if !review.modules.is_empty() {
        height += 59. + (review.modules.len() * 62).min(192) as f32;
    } else if !review.has_additions() {
        height += 27.;
    }
    if !review.missing.is_empty() {
        height += 27.;
    }
    height - f32::from(system_english(cx))
}

fn system_english(cx: &App) -> bool {
    language::english_enabled() && cx.global::<fonts::Typography>().0.0[0] == Default::default()
}

pub(crate) fn config_card<T: 'static>(
    form: &Configuration,
    notes: &Notes,
    root: &std::path::Path,
    busy: bool,
    cx: &Context<T>,
    dispatch: fn(&mut T, Op, &mut Window, &mut Context<T>),
) -> impl IntoElement + use<T> {
    let dark = chrome::dark();
    let ink = rgb(if dark { 0xe3e3e3 } else { 0x222222 });
    let secondary = rgb(if dark { 0x9c9c9b } else { 0x686868 });
    let line = fonts::interface_height(cx);
    let height = (line + 4.).max(20.);
    let caption = (line - 3.).max(10.);
    let note = || {
        fonts::interface_caption(div(), cx)
            .line_height(px(caption))
            .text_color(secondary)
    };
    let command = || {
        fonts::caption(div(), cx)
            .line_height(px(caption))
            .text_color(secondary)
    };
    let button = |id, label, primary, enabled, op| {
        appearance::dialog_button(id, label, primary, enabled, appearance::control_fill(), cx)
            .when(enabled, |d| {
                d.on_click(cx.listener(move |s, _, w, cx| dispatch(s, op, w, cx)))
            })
    };
    let mut card = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(530.))
        .p(px(20.))
        .gap(px(14.))
        .line_height(px(line))
        .text_color(ink)
        .bg(appearance::sheet_fill())
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("生成工作区配置")),
        )
        .child(
            note()
                .id("config-root")
                .tooltip(finder::path_help(root.display().to_string()))
                .truncate()
                .text_ellipsis_middle()
                .child(root.display().to_string()),
        );
    if let Some(review) = &form.review {
        if !review.missing.is_empty() {
            let warning =
                tr("本机常用路径未找到工具：{}").replace("{}", &review.missing.join(", "));
            card = card.child(selectable::caption(
                &notes.warning,
                &warning,
                490.,
                rgb(if dark { 0xff9f0a } else { 0xff9500 }),
                appearance::sheet_fill(),
                54.,
            ));
        }
        for (i, role) in [tr("前端"), tr("后端")].into_iter().enumerate() {
            let row = div().flex().items_center().gap(px(8.)).child(role);
            if review.keeps(i) || review.choices[i].is_empty() {
                let status = if review.keeps(i) {
                    tr("保留现有配置")
                } else {
                    tr("未检测到启动命令")
                };
                card = card.child(row.child(div().text_color(secondary).child(status)));
                continue;
            }
            let index = review.selection[i].map_or(0, |j| j + 1);
            let label = picker_labels(review, i)
                .get(index)
                .cloned()
                .unwrap_or_default();
            // As in a native sheet, a picker or module click leaves the
            // URL editor active. Suppress the panel's fallback focus.
            let anchor = form.anchors[i].clone();
            let picker = appearance::popup(
                div()
                    .control_id(["front-config", "back-config"][i])
                    .role(Role::Button)
                    .aria_label(role)
                    .aria_value(label.clone())
                    .aria_disabled(busy)
                    .when(!busy, |d| {
                        d.cursor_pointer()
                            .on_mouse_down(gpui::MouseButton::Left, |_, w, _| w.prevent_default())
                            .on_click(cx.listener(move |s, _, w, cx| {
                                dispatch(s, Op::Task(Action::Pick(i)), w, cx)
                            }))
                    }),
                label,
                cx,
            );
            let mut stack = div().flex().flex_col().gap(px(3.)).child(
                row.on_children_prepainted(move |frames, _, _| anchor.set(frames.get(1).copied()))
                    .child(picker),
            );
            if let Some(cmd) = review.suggested(i) {
                stack = stack.child(
                    command()
                        .id(("suggested", i))
                        .tooltip(finder::path_help(cmd.to_owned()))
                        .line_clamp(2)
                        .text_ellipsis_middle()
                        .child(cmd.to_owned()),
                );
            }
            card = card.child(stack);
        }
        for (i, input) in form.inputs.iter().enumerate() {
            input.message_background(if dark { 0x2d2c2b } else { 0xffffff });
            card = card.child(
                div()
                    .id(("config-service-url", i))
                    .role(Role::Group)
                    .aria_label(tr(["前端本地地址", "后端本地地址"][i]))
                    .relative()
                    .h(px(height + 1.))
                    .p(px(1.))
                    .child(appearance::field_focus_ring(
                        input.view.focus_handle(cx),
                        3.,
                    ))
                    .child(input.view.clone()),
            );
        }
        if !review.modules.is_empty() {
            card = card
                .child(div().h(px(1.)).bg(ink.opacity(0.12)))
                .child(div().font_weight(FontWeight::MEDIUM).child(tr("任务模块")));
            let mut modules = div()
                .id("task-modules")
                .overflow_y_scroll()
                .flex_none()
                .h(px((review.modules.len() * 62).min(192) as f32));
            for (i, (dir, tasks)) in review.ordered_modules().enumerate() {
                let selected = review.selected.contains(dir);
                let check = div()
                    .size(px(14.))
                    .rounded(px(3.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(if selected {
                        rgb(ghostty_host::system_accent())
                    } else {
                        appearance::control_fill()
                    })
                    .when(selected, |d| {
                        d.child(chrome::icon("checkmark", 0xffffff, 11))
                    });
                let mut item = div()
                    .id(("config-dir", i))
                    .role(Role::CheckBox)
                    .aria_label(dir.to_owned())
                    .aria_toggled(selected.into())
                    .aria_disabled(busy)
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .when(i > 0, |d| d.mt(px(10.)))
                    .when(!busy, |d| {
                        d.cursor_pointer()
                            .on_mouse_down(gpui::MouseButton::Left, |_, w, _| w.prevent_default())
                            .on_click(cx.listener(move |s, _, w, cx| {
                                dispatch(s, Op::Task(Action::Module(i)), w, cx)
                            }))
                    })
                    .child(
                        div().flex().gap(px(5.)).items_center().child(check).child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .text_ellipsis_middle()
                                .child(dir.to_owned()),
                        ),
                    );
                for (j, t) in tasks.iter().enumerate() {
                    item = item.child(
                        command()
                            .id(SharedString::from(format!("module-{i}-{j}")))
                            .tooltip(finder::path_help(t.command.clone()))
                            .pl(px(19.))
                            .truncate()
                            .text_ellipsis_middle()
                            .child(format!("{} · {}", t.name, t.command)),
                    );
                }
                modules = modules.child(item);
            }
            card = card.child(modules);
        } else if !review.has_additions() {
            card = card.child(note().child(tr("配置没有改动。")));
        }
    }
    if let Some(e) = &form.error {
        card = card.child(selectable::text(
            &notes.error,
            e,
            490.,
            rgb(if dark { 0xff453a } else { 0xff3b30 }),
            appearance::sheet_fill(),
            85.,
        ));
    }
    let mut footer = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(height + 1. - f32::from(system_english(cx))))
        .when(busy, |d| d.child(task_progress(cx.reduce_motion())))
        .child(div().flex_1())
        .child(button(
            "config-cancel",
            tr("取消"),
            false,
            !busy,
            Op::Escape,
        ));
    if let Some(review) = &form.review {
        let label = if review.exists() {
            tr("保存配置")
        } else {
            tr("写入配置")
        };
        footer = footer.child(button(
            "config-write",
            label,
            true,
            !busy && review.has_additions(),
            Op::Confirm,
        ));
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .on_children_prepainted(|frames, w, cx| {
            let Some(bounds) = frames.first() else { return };
            let limit = w
                .display(cx)
                .map(|screen| screen.visible_bounds().size.height - px(64.))
                .unwrap_or(px(620.));
            let h = bounds.size.height.ceil().min(limit);
            if h > px(180.) && (w.viewport_size().height - h).abs() >= px(1.) {
                w.resize(size(px(530.), h));
            }
        })
        .id("config-scroll")
        .overflow_y_scroll()
        .child(card.child(footer))
}
fn picker_labels(review: &Review, i: usize) -> Vec<String> {
    let choices = &review.choices[i];
    let automatic = if review.automatic(i).is_some() {
        tr("自动")
    } else {
        tr("自动 · 选择模块")
    };
    [automatic.to_owned(), tr("暂不配置").to_owned()]
        .into_iter()
        .chain(choices.iter().map(|(path, command)| {
            if path.is_empty() {
                tr("项目选择器中输入的命令").to_string()
            } else if choices.iter().filter(|(p, _)| p == path).count() == 1 {
                path.clone()
            } else {
                format!("{path} · {command}")
            }
        }))
        .collect()
}
impl Configuration {
    pub fn poll<T: 'static>(&mut self, w: &mut Window, cx: &mut Context<T>) -> Option<Op> {
        if let Some(i) = self.picker {
            match ghostty_host::titles::launcher_choice(w) {
                0 => return None,
                -1 => return Some(Op::Escape),
                n => return Some(Op::Task(Action::Choice(i, (n as usize).checked_sub(2)))),
            }
        }
        let review = self.review.as_mut()?;
        for (input, url) in self.inputs.iter().zip(&mut review.urls) {
            if let Some((value, cmd)) = input.query() {
                if value != *url {
                    *url = value;
                    cx.notify();
                }
                match cmd {
                    2 => {
                        // Return commits editing before the default action.
                        // Keep the rejected value selected for replacement.
                        if input.view.focus_handle(cx).is_focused(w) {
                            input.launcher_select_all();
                        }
                        return Some(Op::Confirm);
                    }
                    3 => return Some(Op::Escape),
                    _ => {}
                }
            }
        }
        None
    }
    pub fn choose(&mut self, op: Op, w: &Window) {
        let Some(review) = &mut self.review else {
            return;
        };
        match op {
            Op::Task(Action::Pick(i)) => {
                let selected = review.selection[i].map_or(0, |j| j + 1);
                if ghostty_host::titles::launcher_menu_at(
                    w,
                    &picker_labels(review, i),
                    Some(selected),
                    self.anchors[i].get().map(|mut bounds| {
                        // The picker bezel is inset a point in the sheet.
                        bounds.origin -= point(px(1.), px(1.));
                        bounds
                    }),
                ) {
                    self.picker = Some(i);
                }
            }
            Op::Task(Action::Choice(i, n)) => {
                review.selection[i] = n;
                self.picker = None
            }
            Op::Task(Action::Module(i)) => review.toggle_module(i),
            _ => {}
        }
    }
}
