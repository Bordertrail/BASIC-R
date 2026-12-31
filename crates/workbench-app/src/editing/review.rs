use super::*;
use ghostty_host::titles::{self, SheetAction};

enum ReviewContent {
    Pair(String, std::io::Result<String>),
    Patch(std::io::Result<workbench_services::files::ReviewDiff>),
}
pub(super) struct ReviewSheet {
    parent: isize,
    owner: WindowHandle<Workbench>,
    id: u64,
    focus: FocusHandle,
    file: String,
    left: Pane,
    right: Option<Pane>,
    error: Option<String>,
    error_label: selectable::Label,
    engine: Engine,
    removed: Rgba,
    save: bool,
    loading: bool,
    empty: bool,
    truncated: bool,
    restore: Option<bool>,
}
impl ReviewSheet {
    fn send(&self, op: Op, cx: &mut Context<Self>) {
        let owner = self.owner;
        let id = self.id;
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if matches!(s.modal, Some(Modal::Review | Modal::Restore(..)))
                    && s.editor.review_id == id
                {
                    s.act(op, w, cx);
                }
            });
        });
    }
}
impl Render for ReviewSheet {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let message = self.error.as_deref().map(|e| {
            let pane = self.error_label.mount(&self.engine, w, cx);
            let width =
                f32::from(w.viewport_size().width) - if self.right.is_some() { 48. } else { 20. };
            div()
                .w_full()
                .flex_none()
                .p(px(10.))
                .child(selectable::text(
                    pane,
                    e,
                    width,
                    self.removed,
                    theme::surface(PANEL),
                    130.,
                ))
        });
        let row = || {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .h(px(38.))
                .flex_none()
        };
        let button = |id, label, op| {
            div()
                .control_id(id)
                .role(Role::Button)
                .aria_label(tr(label))
                .cursor_pointer()
                .rounded(px(4.))
                .px(px(5.))
                .py(px(2.))
                .hover(|d| d.bg(theme::rule()))
                .child(tr(label))
                .on_click(cx.listener(move |s, _, _, cx| s.send(op, cx)))
        };
        let mut body = fonts::apply(
            div()
                .size_full()
                .flex()
                .flex_col()
                .text_size(px(13.))
                .text_color(theme::foreground(INK))
                .bg(theme::surface(PANEL)),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, _, cx| s.send(Op::Escape, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, _, cx| s.send(Op::Escape, cx)));
        if let Some(partial) = self.restore {
            let button = |id, label, op| {
                div()
                    .id(id)
                    .cursor_pointer()
                    .child(tr(label))
                    .on_click(cx.listener(move |s, _, _, cx| s.send(op, cx)))
            };
            return body
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(12.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr(if partial {
                                    "检查改动块还原"
                                } else {
                                    "检查文件还原"
                                })),
                        )
                        .child(
                            div()
                                .id("restore-review-path")
                                .truncate()
                                .text_ellipsis_middle()
                                .tooltip(finder::path_help(self.file.clone()))
                                .child(self.file.clone()),
                        )
                        .child(
                            div()
                                .text_color(theme::foreground(DIM))
                                .child(tr(if partial {
                                    "将还原显示的未暂存改动块，并保留其他改动。"
                                } else {
                                    "将从索引还原文件，并保留已暂存的改动。"
                                })),
                        ),
                )
                .child(div().h(px(1.)).bg(theme::rule()))
                .child(div().flex_1().min_h_0().child(self.left.view.clone()))
                .child(div().h(px(1.)).bg(theme::rule()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .p(px(12.))
                        .gap(px(14.))
                        .child(div().flex_1())
                        .child(button("cancel-restore", "取消", Op::Escape))
                        .child(
                            button(
                                "approve-restore",
                                if partial {
                                    "还原改动块"
                                } else {
                                    "还原文件"
                                },
                                Op::RestoreApproved,
                            )
                            .text_color(self.removed),
                        ),
                );
        }
        if let Some(right) = &self.right {
            let col = |name, pane: &Pane| {
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .child(div().text_color(theme::foreground(DIM)).child(tr(name)))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .bg(theme::foreground(INK).opacity(0.05))
                            .child(pane.view.clone()),
                    )
            };
            return body
                .p(px(14.))
                .gap(px(8.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.file.clone()),
                )
                .when_some(message, |d, label| d.child(label))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(px(12.))
                        .child(col("编辑器", &self.left))
                        .child(col("磁盘版本", right)),
                )
                .child(
                    div()
                        .flex()
                        .child(button("done", "完成", Op::Escape).bg(theme::rule())),
                );
        }
        body = body
            .child(
                row()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(tr("保存前查看改动")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .text_color(theme::foreground(DIM))
                            .child(self.file.clone()),
                    ),
            )
            .child(div().h(px(1.)).bg(theme::rule()))
            .when_some(message, |d, label| d.child(label))
            .when(self.truncated, |d| {
                d.child(
                    div()
                        .p(px(10.))
                        .text_color(theme::foreground(DIM))
                        .child(tr("差异过大 · 预览已截断")),
                )
            });
        if self.loading {
            body = body.child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(tools::task_progress(cx.reduce_motion())),
            );
        } else if self.empty {
            body = body.child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .text_color(theme::foreground(DIM))
                    .child(tr("没有文本差异")),
            );
        } else {
            body = body.child(div().flex_1().min_h_0().child(self.left.view.clone()));
        }
        body.child(div().h(px(1.)).bg(theme::rule())).child(
            row()
                .gap(px(12.))
                .child(
                    div()
                        .text_color(theme::foreground(DIM))
                        .child(tr("磁盘版本 → 编辑器")),
                )
                .child(div().flex_1())
                .child(button("close", "关闭", Op::Escape))
                .when(self.save, |d| {
                    d.child(button("save", "保存", Op::ReviewSave))
                })
                .when(!self.save, |d| {
                    d.child(div().opacity(0.4).child(tr("保存")))
                }),
        )
    }
}
impl Workbench {
    pub(crate) fn dismiss_review(&mut self, cx: &mut Context<Self>) {
        if let Some(h) = self.editor.sheet.take() {
            let _ = h.update(cx, |s, w, cx| {
                s.focus.focus(w, cx);
                crate::sheet::dismiss(s.parent, w, cx);
            });
        }
        self.editor.review_id = self.editor.review_id.wrapping_add(1);
        self.editor.can_save_review = false;
        self.editor.review.clear();
    }
    pub(crate) fn review_ready(&self, cx: &mut App) -> bool {
        self.editor.sheet.is_some_and(|h| {
            h.update(cx, |s, w, _cx| {
                #[cfg(debug_assertions)]
                if s.error.is_some() && !s.error_label.visible() {
                    // Request a frame on the sheet, not the obscured parent.
                    crate::request_fixture_frame(w, _cx);
                    return false;
                }
                !s.loading && titles::config_sheet(w, s.parent, SheetAction::Attached)
            })
            .unwrap_or(false)
        })
    }
    pub(crate) fn show_restore(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editor.review_id = self.editor.review_id.wrapping_add(1);
        self.show_review(false, None, w, cx);
    }
    pub(super) fn show_review(
        &mut self,
        compare: bool,
        source: Option<(workbench_services::files::Document, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = titles::parent(w) else {
            self.act(Op::Escape, w, cx);
            return;
        };
        let owner = w.window_handle().downcast::<Workbench>().unwrap();
        let id = self.editor.review_id;
        let engine = self.engine.clone();
        let removed = self.git_removed();
        let (file, restore, dimensions) = match (&self.modal, &source) {
            (Some(Modal::Restore(p)), None) => (
                p.preview().change.path.clone(),
                Some(p.clone()),
                size(px(760.), px(490.)),
            ),
            (_, Some((doc, _))) if compare => (
                doc.path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                None,
                size(px(780.), px(475.)),
            ),
            (_, Some((doc, _))) => (
                doc.path.to_string_lossy().into_owned(),
                None,
                size(px(890.), px(520.)),
            ),
            _ => return,
        };
        let root = self.session.root.clone();
        let minimum = if compare {
            dimensions
        } else if restore.is_some() {
            size(px(500.), px(320.))
        } else {
            size(px(530.), px(330.))
        };
        let available = w.display(cx).map(|screen| screen.visible_bounds().size);
        let bounds = crate::sheet::centered(crate::sheet::fit(dimensions, minimum, available), cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                show: false,
                focus: false,
                window_min_size: Some(minimum),
                is_resizable: !compare,
                is_minimizable: false,
                ..Default::default()
            },
            move |child, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(child, cx);
                    crate::sheet::bind_to_parent(owner.into(), parent, child, cx);
                    let mut viewer = || {
                        let p = engine.pane(Kind::Source, child, cx);
                        p.view.reserve_action::<Escape>();
                        p.view.reserve_action::<CloseWindow>();
                        if compare {
                            p.comparison_style();
                        } else {
                            p.diff_style();
                        }
                        p.set_editable(false);
                        p
                    };
                    let left = viewer();
                    let right = compare.then(viewer);
                    if let Some(review) = &restore {
                        git::Git::display_in(&left, review.text());
                    }
                    ReviewSheet {
                        focus,
                        file,
                        owner,
                        parent,
                        id,
                        loading: restore.is_none(),
                        restore: restore.map(|v| v.hunk().is_some()),
                        save: false,
                        error: None,
                        error_label: Default::default(),
                        engine,
                        removed,
                        left,
                        right,
                        empty: false,
                        truncated: false,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let result = pending.await;
            let attached = cx.update(|cx| {
                let mut handle = result.ok();
                let mut attached = false;
                let _ = owner.update(cx, |s, w, cx| {
                    if s.editor.review_id != id
                        || !matches!(s.modal, Some(Modal::Review | Modal::Restore(..)))
                    {
                        return;
                    }
                    if handle.is_some_and(|h| {
                        h.update(cx, |view, child, _| {
                            view.left.inherit_editor_face(&s.source);
                            if let Some(right) = &view.right {
                                right.inherit_editor_face(&s.source);
                            }
                            titles::config_sheet(child, parent, SheetAction::Begin)
                        })
                        .unwrap_or(false)
                    }) {
                        s.editor.sheet = handle.take();
                        attached = true;
                    } else {
                        s.notice = tr("无法打开比较窗口").into();
                        s.act(Op::Escape, w, cx);
                    }
                    cx.notify();
                });
                if let Some(h) = handle {
                    let _ = h.update(cx, |s, child, cx| {
                        s.loading = false;
                        child.disable_focus(cx);
                        if !titles::close_host_window(child) {
                            child.remove_window();
                        }
                    });
                }
                attached
            });
            if !attached {
                return;
            }
            let Some((doc, text)) = source else { return };
            let (content, changed) = cx
                .background_executor()
                .spawn(async move {
                    if compare {
                        let disk = workbench_services::files::Document::read(&root, &doc.path)
                            .map(|d| d.text);
                        (ReviewContent::Pair(text, disk), false)
                    } else {
                        match workbench_services::files::review(&root, &doc, &text) {
                            Ok(patch) => {
                                let changed = patch.changed;
                                (ReviewContent::Patch(Ok(patch)), changed)
                            }
                            Err(error) => (ReviewContent::Patch(Err(error)), false),
                        }
                    }
                })
                .await;
            cx.update(|cx| {
                let _ = owner.update(cx, |s, _, cx| {
                    if s.editor.review_id != id || s.modal != Some(Modal::Review) {
                        return;
                    }
                    let Some(h) = s.editor.sheet else { return };
                    let stale = s.browser.reading != s.editor.review_reading
                        || s.source.revision() != s.editor.review_revision;
                    let _ = h.update(cx, |sheet, _, cx| {
                        sheet.loading = false;
                        let result = match content {
                            ReviewContent::Pair(editor, disk) => {
                                sheet.left.load(&editor);
                                disk.map(|text| {
                                    if let Some(p) = &sheet.right {
                                        p.load(&text);
                                    }
                                })
                            }
                            ReviewContent::Patch(patch) => patch.map(|patch| {
                                sheet.empty = patch.text.is_empty();
                                sheet.truncated = patch.truncated;
                                git::Git::display_in(&sheet.left, &patch.text);
                                s.editor.review = patch.text;
                            }),
                        };
                        sheet.error = if stale {
                            Some(tr("文档已更改。请关闭此预览后重新查看。").into())
                        } else if changed {
                            Some(tr("打开文件后，磁盘版本已更改。请在重新加载前检查差异。").into())
                        } else {
                            result.err().map(|e| e.to_string())
                        };
                        sheet.save = !compare && sheet.error.is_none() && s.unsaved();
                        s.editor.can_save_review = sheet.save;
                        cx.notify();
                    });
                    cx.notify();
                });
            });
        })
        .detach();
    }
}

impl Workbench {
    pub(crate) fn review_error(&mut self, error: Option<String>, cx: &mut App) {
        self.editor.can_save_review = false;
        if let Some(h) = self.editor.sheet {
            let _ = h.update(cx, |s, _, cx| {
                s.error = error;
                s.save = false;
                cx.notify();
            });
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn comparison_probe(&self, cx: &mut App) -> bool {
        self.editor.sheet.is_some_and(|h| {
            h.update(cx, |s, _, _| {
                !s.save
                    && s.left.text().as_deref() == Some("local draft")
                    && s.right
                        .as_ref()
                        .is_some_and(|p| p.text().as_deref() == Some("external"))
            })
            .unwrap_or(false)
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn restore_contents(&self, cx: &mut App) -> Option<String> {
        self.editor
            .sheet?
            .update(cx, |sheet, _, _| sheet.left.text())
            .ok()
            .flatten()
    }
    #[cfg(debug_assertions)]
    pub(super) fn click_review(&self, id: &'static str, cx: &mut App) {
        self.editor
            .sheet
            .unwrap()
            .update(cx, |_, w, cx| crate::fixture::control(id, w, cx))
            .unwrap();
    }
    #[cfg(debug_assertions)]
    pub(crate) fn capture_review(&self, label: &std::ffi::CStr, cx: &mut App) {
        if let Some(h) = self.editor.sheet {
            let _ = h.update(cx, |_, w, cx| {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            });
        }
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn stale_probe(&self, cx: &mut App) -> bool {
        self.editor.sheet.is_some_and(|h| {
            h.update(cx, |s, _, _| {
                #[cfg(debug_assertions)]
                if !s.error.as_deref().is_some_and(|e| s.error_label.copied(e)) {
                    eprintln!(
                        "Stale review copy failed error={} visible={} loading={} save={}",
                        s.error.is_some(),
                        s.error_label.visible(),
                        s.loading,
                        s.save
                    );
                    return false;
                }
                !s.save
                    && s.error.is_some()
                    && s.right.is_none()
                    && s.left
                        .text()
                        .is_some_and(|t| t.contains("-external") && t.contains("+local draft"))
            })
            .unwrap_or(false)
        })
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(super) fn review_edge_cases(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        let ok = match n {
            34 => {
                self.act(Op::Compare, w, cx);
                self.act(Op::Escape, w, cx);
                self.source.load("external");
                self.act(Op::Review, w, cx);
                true
            }
            37 | 44 => {
                let empty = n == 37;
                let valid = self.editor.sheet.is_some_and(|h| {
                    h.update(cx, |s, _, _| {
                        s.right.is_none()
                            && !s.loading
                            && !s.save
                            && s.error.as_deref().is_some_and(|e| s.error_label.copied(e))
                            && s.empty == empty
                            && s.truncated != empty
                    })
                    .unwrap_or(false)
                });
                eprintln!("Review edge step={n} valid={valid}");
                if valid {
                    self.capture_review(
                        if empty {
                            c"review-empty"
                        } else {
                            c"review-large"
                        },
                        cx,
                    );
                }
                valid
            }
            38 | 45 => {
                self.click_review("close", cx);
                true
            }
            41 => {
                assert!(self.modal.is_none() && self.editor.sheet.is_none());
                self.source.load(&"line 12345\n".repeat(20000));
                self.act(Op::Review, w, cx);
                true
            }
            47 => {
                assert!(self.modal.is_none() && self.editor.sheet.is_none());
                if std::fs::read(self.session.root.join("编辑.txt"))
                    .is_ok_and(|bytes| bytes == b"external")
                {
                    eprintln!("Review disk preserved=true");
                } else {
                    return cx.quit();
                }
                self.browser.error = None;
                self.source.load("草稿副本 😀\ne\u{301}\n");
                let draft = self.draft_copy().unwrap();
                self.export_copy(draft, async { Ok(None) }, cx);
                true
            }
            48 => {
                assert!(self.editor.dirty && self.unsaved() && self.browser.error.is_none());
                let dest = self.session.root.join("副本.txt");
                let draft = self.draft_copy().unwrap();
                self.source.load("文档已更新 😀\n");
                self.export_copy(draft, async move { Ok(Some(dest)) }, cx);
                true
            }
            49 => {
                assert!(!self.session.root.join("副本.txt").exists());
                assert!(
                    self.browser
                        .error
                        .as_ref()
                        .is_some_and(|v| v.contains(tr("文档已更改，请重新选择副本位置。")))
                );
                let existing = self.session.root.join("编辑.txt");
                let draft = self.draft_copy().unwrap();
                self.export_copy(draft, async move { Ok(Some(existing)) }, cx);
                true
            }
            50 => {
                assert_eq!(
                    std::fs::read(self.session.root.join("编辑.txt")).unwrap(),
                    b"external"
                );
                assert!(
                    self.browser
                        .error
                        .as_ref()
                        .is_some_and(|v| v.contains(tr("文件已存在。请选择未使用的副本名称。")))
                );
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, c"copy-occupied");
                true
            }
            51 => {
                let path = self.session.root.join("副本.txt");
                self.source.load("草稿副本 😀\ne\u{301}\n");
                let draft = self.draft_copy().unwrap();
                self.export_copy(draft, async move { Ok(Some(path)) }, cx);
                true
            }
            53 => {
                assert!(self.editor.dirty && self.unsaved() && self.browser.error.is_none());
                assert_eq!(
                    std::fs::read_to_string(self.session.root.join("副本.txt")).unwrap(),
                    "草稿副本 😀\ne\u{301}\n"
                );
                assert_eq!(
                    std::fs::read(self.session.root.join("编辑.txt")).unwrap(),
                    b"external"
                );
                assert!(self.browser.external.as_ref().is_some_and(Result::is_ok));
                assert!(self.notice.contains("副本.txt"));
                assert_eq!(self.browser.document.as_ref().unwrap().text, "clean update");
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, c"copy-saved");
                true
            }
            54 => {
                eprintln!(
                    "Review copy cancel=true stale=true exclusive=true draft=true baseline=true"
                );
                self.notice.clear();
                let path = self.session.root.join("编辑.txt");
                std::fs::rename(path, self.session.root.join("临时.txt")).unwrap();
                self.refresh_tree(cx);
                true
            }
            56 => {
                self.act(Op::Compare, w, cx);
                assert!(
                    self.modal.is_none()
                        && self.browser.external.as_ref().is_some_and(Result::is_err)
                );
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, c"external-missing");
                true
            }
            57 => {
                let path = self.session.root.join("编辑.txt");
                std::fs::rename(self.session.root.join("临时.txt"), path).unwrap();
                self.refresh_tree(cx);
                true
            }
            59 => {
                assert!(
                    self.unsaved() && self.browser.external.as_ref().is_some_and(Result::is_ok)
                );
                self.act(Op::Compare, w, cx);
                self.modal == Some(Modal::Review)
            }
            60 => {
                if self.editor.sheet.is_some_and(|h| {
                    h.update(cx, |s, _, _| {
                        !s.save
                            && s.left.text().as_deref() == Some("草稿副本 😀\ne\u{301}\n")
                            && s.right.as_ref().and_then(Pane::text).as_deref() == Some("external")
                    })
                    .unwrap_or(false)
                }) {
                    eprintln!("Review copy missing=true restored=true comparison=true");
                }
                self.act(Op::Escape, w, cx);
                return cx.quit();
            }
            _ => true,
        };
        if !ok {
            cx.quit();
        }
    }
}
