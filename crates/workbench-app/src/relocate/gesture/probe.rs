use super::*;
use std::{fs, path::Path};

const FILE: &str = "a/leaf.md";
const FIRST: &str = "[图标](icon.png)";
const UPDATED: &str = "[图标](../a/icon.png)";
const CHANGES: &str = "a/leaf.md\nref.md";

fn send(start: Option<Cursor>, to: Cursor, release: bool, w: &mut Window, cx: &mut App) {
    w.defer(cx, move |w, cx| {
        if let Some(start) = start {
            // Rebuild the hit targets after opening the first document. The
            // tree can already have the right rows but an older hit map.
            w.refresh();
            w.draw(cx).clear(cx);
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: start,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: start,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.refresh();
            w.draw(cx).clear(cx);
        }
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
        w.refresh();
        w.draw(cx).clear(cx);
        if release {
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: to,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
    });
}
impl Workbench {
    fn fixture_row_point(&self, path: &str, cx: &App) -> Cursor {
        let i = self
            .browser
            .visible
            .iter()
            .position(|&i| self.browser.rows[i].path == Path::new(path))
            .expect("visible fixture file");
        let scroll = self.files.scroll.0.borrow();
        let view = scroll.base_handle.bounds();
        let p = point(
            view.center().x,
            view.top()
                + px(8. + (i as f32 + 0.5) * fonts::row_height(cx))
                + scroll.base_handle.offset().y,
        );
        assert!(view.contains(&p), "{path} @ {p:?} outside {view:?}");
        p
    }
    pub(crate) fn drag_probe_waiting(&self, n: u32, w: &Window) -> bool {
        if matches!(n, 5 | 8 | 10 | 13 | 14 | 22 | 25 | 28 | 41 | 50 | 53 | 54)
            && !w.is_window_active()
        {
            return true;
        }
        let attached = || {
            self.files
                .prompt
                .as_ref()
                .is_some_and(|p| p.fixture_references("", None, 0))
        };
        self.modal == Some(Modal::FileBusy)
            || matches!(n, 17 | 19 | 32) && !attached()
            || matches!(n, 22 | 36) && self.modal.is_some()
            || n == 5 && self.browser.visible.len() < 6
            || n == 8
                && (self
                    .browser
                    .document
                    .as_ref()
                    .is_none_or(|d| d.path != Path::new(FILE))
                    || self.browser.rendering_pending)
            || n == 41 && self.browser.visible.len() < 50
            || n == 50 && self.files.scrolling
    }
    pub(crate) fn drag_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(n, 10 | 13 | 14 | 25 | 50 | 53 | 54) && self.files.drag.is_none() {
            eprintln!(
                "Drag tree interrupted step={n} active={} modal={} hit_map={:?}",
                w.is_window_active(),
                self.modal.is_some(),
                self.files.scroll.0.borrow().base_handle.bounds()
            );
            return cx.quit();
        }
        let root = self.session.root.clone();
        let at = |name| self.fixture_row_point(name, cx);
        let view = self.files.scroll.0.borrow().base_handle.bounds();
        match n {
            1 => {
                w.resize(size(px(1140.), px(704.)));
                for folder in ["a", "b"] {
                    fs::create_dir(root.join(folder)).unwrap();
                }
                fs::write(root.join(FILE), FIRST).unwrap();
                fs::write(root.join("a/icon.png"), "asset").unwrap();
                fs::write(root.join("ref.md"), "[文档](a/leaf.md#标题)").unwrap();
                self.browser.expanded.insert("a".into());
                self.refresh_tree(cx);
            }
            5 => {
                let p = at(FILE);
                eprintln!(
                    "Drag tree bar={:?} view={:?} source={p:?}",
                    self.files.tree_bar.get(),
                    view
                );
                send(Some(p), p + point(px(2.), px(1.)), true, w, cx);
            }
            8 => {
                assert_eq!(
                    self.browser.document.as_ref().unwrap().path,
                    Path::new(FILE)
                );
                assert_eq!(
                    self.files.selection.anchor.as_deref(),
                    Some(Path::new(FILE))
                );
                send(Some(at(FILE)), at("a"), false, w, cx);
            }
            10 => {
                assert!(
                    self.destination(self.files.drag.as_ref().unwrap(), cx)
                        .is_none()
                );
                send(None, at("b"), false, w, cx);
            }
            13 => {
                let drag = self.files.drag.as_ref().expect("file drag");
                assert!(drag.started.is_some());
                assert_eq!(self.destination(drag, cx).unwrap().0, Path::new("b"));
            }
            14 => send(None, at("b"), true, w, cx),
            17 => self.test_references(CHANGES, Some(c"drag-sheet"), 1),
            19 => self.test_references(CHANGES, None, 2),
            22 => {
                assert!(root.join(FILE).exists() && !root.join("b/leaf.md").exists());
                assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), FIRST);
                send(
                    Some(at(FILE)),
                    self.files.tree_bar.get().center(),
                    false,
                    w,
                    cx,
                );
            }
            25 => {
                assert_eq!(
                    self.destination(self.files.drag.as_ref().unwrap(), cx)
                        .unwrap()
                        .0,
                    Path::new("")
                );
                assert_eq!(self.source.text().as_deref(), Some(FIRST));
                eprintln!(
                    "Drag tree click=true same_parent=true folder=true sheet_cancel=true root=true"
                );
            }
            26 => self.act(Op::Escape, w, cx),
            28 => {
                assert!(self.files.drag.is_none() && self.modal.is_none());
                send(Some(at(FILE)), at("b"), true, w, cx);
            }
            32 => self.test_references(CHANGES, None, 3),
            36 => {
                assert!(!root.join(FILE).exists());
                assert_eq!(fs::read_to_string(root.join("b/leaf.md")).unwrap(), UPDATED);
                assert_eq!(
                    fs::read_to_string(root.join("ref.md")).unwrap(),
                    "[文档](b/leaf.md#标题)"
                );
                assert_eq!(
                    self.browser.document.as_ref().unwrap().path,
                    Path::new("b/leaf.md")
                );
                assert_eq!(self.source.text().as_deref(), Some(UPDATED));
                assert!(!self.unsaved() && self.browser.external.is_none());
                assert_eq!(
                    self.files.selection.anchor.as_deref(),
                    Some(Path::new("b/leaf.md"))
                );
            }
            38 => {
                for i in 0..48 {
                    fs::create_dir(root.join(format!("z{i:02}"))).unwrap();
                }
                self.refresh_tree(cx);
            }
            41 => send(
                Some(at("a/icon.png")),
                point(view.center().x, view.bottom() - px(2.)),
                false,
                w,
                cx,
            ),
            50 => {
                let off = self.files.scroll.0.borrow().base_handle.offset();
                eprintln!(
                    "Drag tree scrolled={off:?} active={}",
                    self.files.drag.is_some()
                );
                assert!(off.y < -view.size.height);
                assert_eq!(
                    self.files.drag.as_ref().unwrap().file.path,
                    Path::new("a/icon.png")
                );
                send(None, at("z46"), false, w, cx);
            }
            53 => assert_eq!(
                self.destination(self.files.drag.as_ref().unwrap(), cx)
                    .unwrap()
                    .0,
                Path::new("z46")
            ),
            54 => send(
                None,
                point(view.right() + px(40.), view.center().y),
                true,
                w,
                cx,
            ),
            56 => {
                assert!(self.files.drag.is_none() && self.modal.is_none() && !self.files.scrolling);
                assert!(root.join("a/icon.png").exists() && !root.join("z46/icon.png").exists());
                eprintln!(
                    "Drag tree confirmed=true document=true references=true recycled=true autoscroll=true released=true"
                );
            }
            57 => return w.remove_window(),
            _ => {}
        }
        cx.notify();
        crate::request_fixture_frame(w, cx);
        if let Some(label) = match n {
            13 => Some(c"drag-folder"),
            25 => Some(c"drag-root"),
            36 => Some(c"drag-applied"),
            53 => Some(c"drag-scrolled"),
            _ => None,
        } {
            self.engine.fixture_screenshot(&self.shells[0], label);
        }
    }
}
