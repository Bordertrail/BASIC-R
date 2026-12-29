use super::*;
use std::{fs, path::Path};

const SOURCE: &str = "// 中文😀\ninterface Account { run(): void }\nfunction find() {}\n";
const FILE: &str = "声明.ts";
const KEYS: &str = "HOST='😀\nPORT=x\n'\nexport HOST=x\nA=1\nB=2\nC=3\nD=4\n";
const ENV: &str = ".env.local";
const UPDATED: &str = "# 变更😀\nHOST=local\nPORT=8080\n";

fn click(position: Point<Pixels>, w: &mut Window, cx: &mut App) {
    w.defer(cx, move |w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    });
}
impl Workbench {
    pub(crate) fn outline_pending(&self, n: u32, w: &Window, cx: &mut App) -> bool {
        let current = |path: &str| {
            self.browser
                .document
                .as_ref()
                .is_some_and(|d| d.path == Path::new(path))
        };
        let attached = |cx: &mut App| {
            self.syntax.popup.child.is_some_and(|h| {
                h.update(cx, |v, child, _| {
                    popover::attached(w, child) && v.focus.is_focused(child)
                })
                .unwrap_or(false)
            })
        };
        match n {
            5 => {
                !current(FILE)
                    || !self.syntax.available
                    || self.syntax.popup.anchor.get().size.width <= px(0.)
            }
            8 | 18 | 26 | 32 => !attached(cx),
            20 => !self.syntax.popup.child.is_some_and(|h|h.update(cx,|v,child,cx|{
                let scroll=v.scroll.0.borrow();
                let offset=scroll.base_handle.offset().y;
                let max=scroll.base_handle.max_offset().y;
                let visible=v.cursor==Some(299) && offset<px(-6000.)
                    && scroll.deferred_scroll_to_item.is_none()
                    && max>px(6000.) && (offset+max).abs()<=px(1.);
                if !visible {
                    eprintln!("Outline last waiting cursor={:?} offset={offset:?} max={max:?} deferred={}",v.cursor,scroll.deferred_scroll_to_item.is_some());
                    crate::request_fixture_frame(child,cx);
                }else{
                    eprintln!("Outline last visible=true offset={offset:?} max={max:?}");
                }
                visible
            }).unwrap_or(false)),
            13 | 22 | 29 | 35 => self.modal.is_some(),
            15 => !current("many.js") || !self.syntax.available,
            24 => !current("none.js") || !self.syntax.available,
            39 => !current("large.ts"),
            43 => !current(ENV) || self.syntax.symbols.len() != 6,
            48 => self.syntax.filter != "hoSt",
            50 => self.syntax.filter != "PorT",
            53 => self.syntax.filter != "HOST",
            57 => !current(ENV) || self.syntax.symbols.len()!=2 || self.source.text().as_deref()!=Some(UPDATED),
            62 => !current(".env.example") || self.syntax.symbols.len() != 2,
            _ => false,
        }
    }
    fn outline_key(&self, key: &'static str, cx: &mut App) {
        self.syntax
            .popup
            .child
            .unwrap()
            .update(cx, |_, child, cx| {
                child.defer(cx, move |child, cx| {
                    child.refresh();
                    child.draw(cx).clear(cx);
                    child.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                });
            })
            .unwrap()
    }
    fn capture_outline(&self, label: &std::ffi::CStr, count: usize, cx: &mut App) {
        self.syntax
            .popup
            .child
            .unwrap()
            .update(cx, |view, w, cx| {
                assert_eq!(view.items.len(), count);
                let actual = w.viewport_size();
                let expected = dimensions(count, cx);
                eprintln!(
                    "Outline count={count} actual={actual:?} expected={expected:?} anchor={:?}",
                    self.syntax.popup.anchor.get()
                );
                assert_eq!(actual, expected);
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
            })
            .unwrap()
    }
    pub(crate) fn probe_outline(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        let root = self.session.root.clone();
        let select = |key: &str| self.env_filter.set_query(tr("按键名筛选"), Some(key));
        let anchor = self.syntax.popup.anchor.get();
        match n {
            1 => {
                fs::write(root.join(FILE), SOURCE).unwrap();
                fs::write(
                    root.join("many.js"),
                    (0..314)
                        .map(|i| format!("function fn{i}(){{}}\n"))
                        .collect::<String>(),
                )
                .unwrap();
                fs::write(root.join("none.js"), "// No declarations\n").unwrap();
                fs::write(
                    root.join("large.ts"),
                    format!("class Size {{}}\n//{}", "a".repeat(MAX_BYTES)),
                )
                .unwrap();
                fs::write(root.join(ENV), KEYS).unwrap();
                fs::write(root.join(".env.example"), "HOST=\nPORT=\n").unwrap();
                self.read_file(FILE.into(), w, cx)
            }
            5 => {
                assert_eq!(
                    self.syntax
                        .symbols
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>(),
                    ["Account", "run", "find"]
                );
                assert!(self.syntax.symbols[0].is_type && !self.syntax.symbols[1].is_type);
                self.source.view.focus_handle(cx).focus(w, cx);
            }
            6 | 16 | 25 | 30 | 40 => click(anchor.center(), w, cx),
            8 => self.capture_outline(c"outline-list", 3, cx),
            9 => self.outline_key("end", cx),
            11 => self.outline_key("enter", cx),
            13 => {
                let pos = SOURCE.split_once("find").unwrap().0.encode_utf16().count();
                assert_eq!(self.source.selection_utf16(), Some((pos, pos)));
                assert!(self.source.view.focus_handle(cx).is_focused(w));
                assert!(!self.unsaved());
                self.read_file("many.js".into(), w, cx);
            }
            18 => self.outline_key("end", cx),
            20 => {
                self.syntax
                    .popup
                    .child
                    .unwrap()
                    .update(cx, |view, _, _| {
                        assert_eq!(view.cursor, Some(299));
                        assert!(view.scroll.0.borrow().base_handle.offset().y < px(-6000.));
                    })
                    .unwrap();
                self.capture_outline(c"outline-long", 300, cx);
            }
            21 => assert!(popover::fixture_outside(w)),
            22 => self.read_file("none.js".into(), w, cx),
            24 => assert!(self.syntax.symbols.is_empty()),
            26 => self.capture_outline(c"outline-empty", 0, cx),
            27 => self.outline_key("escape", cx),
            29 => assert!(self.syntax.popup.child.is_none()),
            32 => {
                // Re-analysis invalidates this list, even if the document's
                // content and path still happen to be identical.
                self.schedule_highlight(cx);
            }
            35 => self.read_file("large.ts".into(), w, cx),
            39 => assert!(!self.syntax.available && self.syntax.symbols.is_empty()),
            41 => {
                assert!(self.syntax.popup.child.is_none() && self.modal.is_none());
                eprintln!(
                    "Outline attached=true enter=true scrolled=true outside=true escape=true stale=true oversized=true"
                );
                self.read_file(ENV.into(), w, cx);
            }
            43 => {
                assert_eq!(self.syntax.report.missing, ["PORT"]);
                assert!(self.syntax.report.duplicates.contains("HOST"));
                assert!(!self.syntax.expanded);
                crate::fixture::control("environment", w, cx);
            }
            47 => {
                assert!(self.syntax.expanded);
                self.env_filter.view.focus_handle(cx).focus(w, cx);
                select("hoSt");
            }
            48 => assert_eq!(self.syntax.visible, [0, 1]),
            49 => select("PorT"),
            50 => assert_eq!(self.syntax.visible, [6]),
            51 => select("HOST"),
            53 => {
                crate::fixture::control_at("env-key", Some(1), w, cx);
            }
            54 => {
                let start = KEYS[..KEYS.rfind("HOST").unwrap()].encode_utf16().count();
                assert_eq!(self.source.selection_utf16(), Some((start, start + 4)));
            }
            55 => {
                assert_eq!(fs::read_to_string(root.join(ENV)).unwrap(), KEYS);
                fs::write(root.join(".env.example"), "HOST=\nREGION=\n").unwrap();
                let next = root.join(".env.next");
                fs::write(&next, UPDATED).unwrap();
                fs::rename(next, root.join(ENV)).unwrap();
            }
            57 => {
                assert!(
                    self.syntax.expanded
                        && self.syntax.filter == "HOST"
                        && self.syntax.visible == [0]
                );
                assert!(
                    self.syntax.report.duplicates.is_empty()
                        && self.syntax.report.missing == ["REGION"]
                );
                assert!(!self.unsaved() && self.browser.external.is_none());
                crate::fixture::control_at("env-key", Some(0), w, cx);
            }
            58 => {
                let start = "# 变更😀\n".encode_utf16().count();
                assert_eq!(self.source.selection_utf16(), Some((start, start + 4)));
                eprintln!("Environment reload=true retained=true keys_updated=true selected=true");
                crate::fixture::control("environment", w, cx);
            }
            59 => assert!(!self.syntax.expanded),
            60 => self.read_file(".env.example".into(), w, cx),
            62 => {
                assert!(
                    self.syntax.filter.is_empty()
                        && !self.syntax.expanded
                        && self.syntax.report.missing.is_empty()
                );
                assert_eq!(self.syntax.visible, [0, 1]);
                assert!(!self.unsaved());
                assert_eq!(fs::read_to_string(root.join(ENV)).unwrap(), UPDATED);
                eprintln!(
                    "Environment repeated=true example=true filter=true missing=true selected=true reset=true"
                );
            }
            63 => return w.remove_window(),
            _ => {}
        }
        cx.notify();
        crate::request_fixture_frame(w, cx);
        if let Some(label) = match n {
            5 => Some(c"outline-file"),
            39 => Some(c"outline-large"),
            46 => Some(c"outline-keys"),
            48 => Some(c"outline-query"),
            50 => Some(c"outline-missing"),
            54 => Some(c"outline-selection"),
            _ => None,
        } {
            self.engine.fixture_screenshot(&self.shells[0], label);
        }
    }
}
