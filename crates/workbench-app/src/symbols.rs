use super::*;
use std::rc::Rc;
mod outline;
#[cfg(debug_assertions)]
mod syntax_probe;

use workbench_services::syntax::environment::{Environment, ExampleKeys, is_environment};
use workbench_services::syntax::{MAX_BYTES, Symbol, Syntax};

#[derive(Default)]
pub(super) struct Highlight {
    generation: u64,
    parsed: Option<(PathBuf, workbench_services::syntax::ParseCache)>,
    revision: u64,
    report: Environment,
    examples: ExampleKeys,
    path: Option<PathBuf>,
    visible: Vec<usize>,
    filter: String,
    expanded: bool,
    pub available: bool,
    pub symbols: Rc<[Symbol]>,
    popup: outline::Popup,
}

impl Workbench {
    pub(super) fn schedule_highlight(&mut self, cx: &mut Context<Self>) {
        self.source.set_comment_syntax(
            self.browser
                .document
                .as_ref()
                .filter(|doc| doc.viewer.is_none())
                .map(|doc| doc.path.as_path()),
        );
        self.syntax.generation += 1;
        self.syntax.symbols = Rc::default();
        self.syntax.visible.clear();
        self.syntax.report = Environment::default();
        let file = self
            .browser
            .document
            .as_ref()
            .filter(|d| is_environment(&d.path))
            .map(|d| d.path.clone());
        if self.syntax.path != file {
            self.syntax.examples = Default::default();
            self.syntax.path = file;
            self.syntax.expanded = false;
            self.syntax.filter.clear();
            self.env_filter.set_query(tr("按键名筛选"), Some(""));
        }
        self.syntax.available = false;
        if self.syntax.parsed.as_ref().is_some_and(|(p, _)| {
            self.browser
                .document
                .as_ref()
                .is_none_or(|doc| doc.path != *p)
        }) {
            self.syntax.parsed = None;
        }
        let Some(doc) = &self.browser.document else {
            return;
        };
        let Some(lang) = Syntax::detect(&doc.path) else {
            return;
        };
        let env = self.syntax.path.clone();
        let root = self.session.root.clone();
        if env.is_none() && self.source.text_length() > MAX_BYTES {
            self.syntax.parsed = None;
            self.source.highlight(&[]);
            return;
        }
        let generation = self.syntax.generation;
        let revision = self.source.revision();
        let path = doc.path.clone();
        cx.spawn(async move |this, cx| {
            if env.is_some() || revision > 0 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(if env.is_some() {
                        100
                    } else {
                        45
                    }))
                    .await;
            }
            // A superseded revision never crosses the UTF-8 bridge. Defer
            // copying the previous tree until this job can actually run.
            let Some((text, mut cache, mut examples)) = this
                .update(cx, |s, _| {
                    if s.syntax.generation != generation || s.source.revision() != revision {
                        return None;
                    }
                    if s.source.composing() {
                        s.editor.revision = u64::MAX;
                        return None;
                    }
                    let text = if env.is_some() {
                        // The environment panel still needs all keys even
                        // above the syntax-painting limit.
                        s.source.text()?
                    } else if let Some(text) = s.source.bounded_source(MAX_BYTES) {
                        text
                    } else {
                        s.syntax.parsed = None;
                        s.source.highlight(&[]);
                        return None;
                    };
                    let cache = s
                        .syntax
                        .parsed
                        .as_ref()
                        .map(|(_, cache)| cache.clone())
                        .unwrap_or_default();
                    Some((text, cache, s.syntax.examples.clone()))
                })
                .ok()
                .flatten()
            else {
                return;
            };
            let ((result, report), cache, examples) = cx
                .background_executor()
                .spawn(async move {
                    let data = if let Some(file) = env {
                        Environment::analyze_cached(&root, &file, &text, &mut examples)
                    } else {
                        (lang.update(&text, &mut cache), Environment::default())
                    };
                    (data, cache, examples)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.syntax.generation != generation
                    || s.source.revision() != revision
                    || s.browser.document.as_ref().is_none_or(|d| d.path != path)
                {
                    return;
                }
                if s.source.composing() {
                    s.editor.revision = u64::MAX;
                    return;
                }
                s.syntax.parsed = Some((path, cache));
                s.source.highlight(&result.spans);
                s.syntax.available = lang.has_symbols();
                s.syntax.revision = revision;
                s.syntax.symbols = result.symbols.into();
                s.syntax.report = report;
                s.syntax.examples = examples;
                s.syntax.refilter();
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn refresh_example(
        &mut self,
        batch: &workbench_services::watch::Changes,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = &self.syntax.path {
            let example = path.with_file_name(".env.example");
            if *path != example && batch.affects(&example) {
                self.syntax.examples = Default::default();
                self.schedule_highlight(cx);
            }
        }
    }
    pub(super) fn jump_symbol(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.act(Op::Escape, w, cx);
        if self.syntax.revision != self.source.revision() || self.source.composing() {
            return;
        }
        if let Some(symbol) = self.syntax.symbols.get(index) {
            self.source.view.focus_handle(cx).focus(w, cx);
            self.jump_in_source(symbol.location, 0, cx);
        }
    }
}
impl Highlight {
    fn refilter(&mut self) {
        if self.path.is_none() {
            return;
        }
        let filter = workbench_services::collation::Needle::new(&self.filter);
        self.visible = self
            .symbols
            .iter()
            .map(|s| &s.name)
            .chain(&self.report.missing)
            .enumerate()
            .filter_map(|(i, key)| filter.matches(key).then_some(i))
            .collect();
    }
}
impl Workbench {
    pub(super) fn poll_environment(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.syntax.expanded {
            return;
        }
        if let Some((text, command)) = self.env_filter.query() {
            if command == 3 {
                self.syntax.expanded = false;
                self.source.view.focus_handle(cx).focus(w, cx);
                cx.notify();
            }
            if text != self.syntax.filter {
                self.syntax.filter = text;
                self.syntax.refilter();
                cx.notify()
            }
        }
    }
    pub(super) fn reveal_key(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.source.composing() || self.source.revision() != self.syntax.revision {
            return;
        }
        if let Some(symbol) = self.syntax.symbols.get(index) {
            self.source.view.focus_handle(cx).focus(w, cx);
            self.jump_in_source(symbol.location, symbol.name.encode_utf16().count(), cx);
        }
    }
    pub(super) fn environment_panel(&self, cx: &Context<Self>) -> Div {
        let h = &self.syntax;
        let warning = self.git_removed();
        let ui_size = cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13) as f32;
        let height = (ui_size * 1.2).ceil() + 4.;
        let mut header = div()
            .control_id("environment")
            .role(Role::Button)
            .aria_label(tr("环境变量"))
            .aria_toggled(h.expanded.into())
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(chrome::icon(
                if h.expanded {
                    "chevron.down"
                } else {
                    "chevron.right"
                },
                if chrome::dark() { INK } else { 0x242424 },
                ui_size as u8,
            ))
            .child(tr("环境变量"))
            .on_click(cx.listener(|s, _, w, cx| {
                s.syntax.expanded = !s.syntax.expanded;
                if !s.syntax.expanded && s.env_filter.view.focus_handle(cx).is_focused(w) {
                    s.source.view.focus_handle(cx).focus(w, cx);
                }
                cx.notify()
            }));
        for (n, label, english) in [
            (h.report.duplicates.len(), "重复", "duplicate"),
            (h.report.missing.len(), "缺失", "missing"),
        ] {
            if n > 0 {
                header = header.child(div().text_color(warning).child(
                    if language::english_enabled() {
                        format!("{n} {english}")
                    } else {
                        format!("{n} 项{label}")
                    },
                ))
            }
        }
        let mut panel = div()
            .flex()
            .flex_col()
            .flex_none()
            .px(px(9.))
            .py(px(5.))
            .gap(px(5.))
            .border_b_1()
            .border_color(theme::rule())
            .child(header);
        if !h.expanded {
            return panel;
        }
        self.env_filter
            .message_background(u32::from(theme::surface(PANEL)) >> 8);
        panel = panel.child(
            div()
                .h(px((ui_size * 1.2).ceil() + 6.))
                .child(self.env_filter.view.clone()),
        );
        if h.visible.is_empty() {
            return panel;
        }
        panel.child(
            uniform_list(
                "environment-keys",
                h.visible.len(),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    let h = &s.syntax;
                    range
                        .filter_map(|i| {
                            let index = *h.visible.get(i)?;
                            let mut row = div()
                                .control_row("env-key", index)
                                .flex()
                                .items_center()
                                .h(px(height))
                                .gap(px(8.));
                            if let Some(sym) = h.symbols.get(index) {
                                let generation = h.generation;
                                row = row
                                    .cursor_pointer()
                                    .role(Role::Button)
                                    .aria_label(sym.name.clone())
                                    .hover(|d| d.text_color(theme::foreground(MINT)))
                                    .child(div().truncate().child(sym.name.clone()))
                                    .child(div().text_color(theme::foreground(DIM)).child(
                                        if language::english_enabled() {
                                            format!("Ln {}", sym.line)
                                        } else {
                                            format!("第 {} 行", sym.line)
                                        },
                                    ))
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        if generation == s.syntax.generation {
                                            s.reveal_key(index, w, cx)
                                        }
                                    }));
                                if h.report.duplicates.contains(&sym.name) {
                                    row = row
                                        .child(div().text_color(warning).child(crate::tr("重复")))
                                }
                            } else {
                                row = row.text_color(warning).child(format!(
                                    "{} · {}",
                                    h.report.missing.get(index - h.symbols.len())?,
                                    tr("此文件中缺失")
                                ));
                            }
                            Some(row)
                        })
                        .collect()
                }),
            )
            .h(px((height * h.visible.len() as f32).min(112.))),
        )
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn start_env_check(&mut self) -> bool {
        self.syntax.expanded = true;
        self.env_filter.set_query("按键名筛选", Some("hoSt"));
        self.syntax.report.duplicates.contains("HOST") && self.syntax.report.missing == ["PORT"]
    }
    #[cfg(debug_assertions)]
    pub(super) fn finish_env_check(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.syntax.visible != [0, 1] {
            return false;
        }
        self.reveal_key(1, w, cx);
        let start = "HOST='😀\nPORT=x\n'\nexport ".encode_utf16().count();
        self.source.selection_utf16() == Some((start, start + 4))
    }
}
