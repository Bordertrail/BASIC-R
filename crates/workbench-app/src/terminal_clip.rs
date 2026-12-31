use super::*;
use crate::clipboard::thumbnail::{Decoded, Thumbnail};
use ghostty_host::{
    terminal_clip::{Reason, Request},
    titles::{self, SheetAction},
};
use std::sync::Arc;

pub(super) struct Review {
    source: u64,
    request: Request,
    image: Option<Arc<Vec<u8>>>,
    host: Option<WindowHandle<ClipHost>>,
}
impl Review {
    fn new(source: u64, mut request: Request, host: Option<WindowHandle<ClipHost>>) -> Self {
        let image = request.image.take().map(Arc::new);
        Self {
            source,
            request,
            image,
            host,
        }
    }
    fn ready(&self, cx: &mut App) -> bool {
        self.host.is_some_and(|h| {
            h.update(cx, |s, w, _| {
                s.decode.is_none()
                    && s.displayed.get() == self.request.token
                    && s.token == self.request.token
                    && titles::config_sheet(w, s.parent, SheetAction::Attached)
            })
            .unwrap_or(false)
        })
    }
}
struct ClipHost {
    owner: WindowHandle<Workbench>,
    parent: isize,
    focus: FocusHandle,
    preview: Pane,
    image: Option<Entity<Thumbnail>>,
    decode: Option<Task<()>>,
    reason: Reason,
    token: u64,
    displayed: std::rc::Rc<std::cell::Cell<u64>>,
    remember: Option<bool>,
}
impl ClipHost {
    fn show(&mut self, r: &Review, w: &mut Window, cx: &mut Context<Self>) {
        self.token = r.request.token;
        self.displayed.set(0);
        self.image = None;
        self.decode = None;
        self.reason = r.request.reason;
        self.remember = r.request.remember_allowed.then_some(r.request.remember);
        self.preview.clip_text(&r.request.text);
        if let Some(data) = r.image.clone() {
            let token = self.token;
            let renderer = cx.svg_renderer();
            self.decode = Some(cx.spawn(async move |this, cx| {
                let decoded = cx
                    .background_executor()
                    .spawn(async move { Decoded::decode(&data, renderer) })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if s.token == token {
                        s.image = decoded.map(|image| image.attach(cx));
                        s.decode = None;
                        s.displayed.set(0);
                        cx.notify();
                    }
                });
            }));
        }
        w.set_window_title(match self.reason {
            Reason::Paste => "Warning: Potentially Unsafe Paste",
            _ => "Authorize Clipboard Access",
        });
        cx.notify();
    }
    fn send(&self, token: u64, op: Op, w: &Window, cx: &mut Context<Self>) {
        let Some(child) = w.window_handle().downcast::<Self>() else {
            return;
        };
        if self.token != token
            || self.displayed.get() != token
            || (self.decode.is_some() && matches!(op, Op::Confirm | Op::ClipRemember))
        {
            return;
        }
        let owner = self.owner;
        // Dispatch after the child update, back on the owning GPUI window.
        // A click that began before a replacement may never confirm its successor.
        cx.defer(move |cx| {
            let _ = owner.update(cx, |s, w, cx| {
                if s.clip
                    .as_ref()
                    .is_some_and(|r| r.host == Some(child) && r.request.token == token)
                    && s.modal == Some(Modal::TerminalClipboard)
                {
                    s.act(op, w, cx);
                }
            });
        });
    }
}
impl Render for ClipHost {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (description, cancel, ok) = match self.reason {
            Reason::Paste => (
                "Pasting this text to the terminal may be dangerous as it looks like some commands may be executed.",
                "Cancel",
                "Paste",
            ),
            Reason::Read => (
                "An application is attempting to read from the clipboard.\nThe current clipboard contents are shown below.",
                "Deny",
                "Allow",
            ),
            Reason::Write => (
                "An application is attempting to write to the clipboard.\nThe content to write is shown below.",
                "Deny",
                "Allow",
            ),
        };
        let [background, ink, _, _, accent, _] = ghostty_host::history::panel_colors(w).map(rgba);
        let dark = matches!(
            w.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let token = self.token;
        let shown = self.displayed.clone();
        let button = |id: &'static str, label: &'static str, op: Op, primary: bool| {
            div()
                .id((id, token as usize))
                .role(Role::Button)
                .aria_label(label)
                .rounded(px(5.))
                .px(px(12.))
                .py(px(2.))
                .shadow_sm()
                .bg(if primary {
                    accent
                } else if dark {
                    rgba(0xffffff30)
                } else {
                    rgba(0xfffffff0)
                })
                .when(primary, |d| d.text_color(rgb(0xffffff)))
                .active(|d| d.opacity(0.65))
                .child(label)
                .on_click(cx.listener(move |s, _, w, cx| s.send(token, op, w, cx)))
        };
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .bg(background)
            .text_color(ink)
            .text_size(px(13.))
            .track_focus(&self.focus)
            .on_children_prepainted(move |_, _, _| shown.set(token))
            .on_action(cx.listener(move |s, _: &Escape, w, cx| s.send(token, Op::Escape, w, cx)))
            .on_action(
                cx.listener(move |s, _: &CloseWindow, w, cx| s.send(token, Op::Escape, w, cx)),
            )
            .on_action(cx.listener(move |s, _: &Quit, w, cx| s.send(token, Op::Quit, w, cx)))
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                if !e.is_held
                    && e.keystroke.key == "enter"
                    && e.keystroke.modifiers == Modifiers::default()
                {
                    s.send(token, Op::Confirm, w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(40.))
                    .p(px(16.))
                    .child(chrome::icon("exclamationmark.triangle.fill", 0xffcc00, 42))
                    .child(div().flex_1().child(description)),
            );
        let area = div().flex_1().min_h_0();
        root = root.child(if let Some(image) = self.image.as_ref() {
            area.px(px(16.)).child(
                img(image.read(cx).pixels())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
        } else {
            area.child(self.preview.view.clone())
        });
        if let Some(remember) = self.remember {
            let label = tr("在本次会话记住此选择");
            root = root.child(
                div().flex().flex_none().justify_center().pt(px(4.)).child(
                    div()
                        .id(("clip-remember", token as usize))
                        .role(Role::CheckBox)
                        .aria_label(label)
                        .aria_selected(remember)
                        .flex()
                        .gap(px(5.))
                        .items_center()
                        .child(chrome::icon(
                            if remember {
                                "checkmark.square.fill"
                            } else {
                                "square"
                            },
                            u32::from(if remember { accent } else { ink }) >> 8,
                            14,
                        ))
                        .child(label)
                        .on_click(
                            cx.listener(move |s, _, w, cx| s.send(token, Op::ClipRemember, w, cx)),
                        ),
                ),
            );
        }
        root.child(
            div()
                .flex()
                .flex_none()
                .justify_center()
                .pb(px(16.))
                .gap(px(8.))
                .child(button("clip-deny", cancel, Op::Escape, false))
                .child(button("clip-allow", ok, Op::Confirm, true)),
        )
    }
}

impl Workbench {
    pub(super) fn poll_clip(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(review) = &self.clip {
            let source = review.source;
            let host = review.host;
            let current = review.request.token;
            if self.modal != Some(Modal::TerminalClipboard) {
                return;
            }
            if host.is_some_and(|h| {
                h.update(cx, |s, w, _| {
                    titles::config_sheet(w, s.parent, SheetAction::Finished)
                })
                .unwrap_or(true)
            }) {
                return self.finish_clip(Op::Escape, w, cx);
            }
            let newer = {
                let mut panes = self.inspector_panes();
                panes
                    .find(|p| p.attachment_id() == source && !p.exited())
                    .map(|p| {
                        if p.clip_token() == current {
                            Ok(())
                        } else {
                            Err(p.clip_request())
                        }
                    })
            };
            match newer {
                Some(Ok(())) => return,
                Some(Err(Some(next))) => {
                    let r = Review::new(source, next, host);
                    if let Some(handle) = host {
                        let _ = handle.update(cx, |s, w, cx| s.show(&r, w, cx));
                    }
                    self.clip = Some(r);
                    cx.notify();
                }
                _ => self.finish_clip(Op::Escape, w, cx),
            }
            return;
        }
        if self.modal.is_some() {
            return;
        }
        let Some(parent) = titles::parent(w) else {
            return;
        };
        let pending = self.inspector_panes().find_map(|p| {
            let token = p.clip_token();
            if token == 0 || !p.view.focus_handle(cx).is_focused(w) || !p.claim_clip(token) {
                return None;
            }
            p.clip_request().map(|r| (p.attachment_id(), r))
        });
        let Some((source, request)) = pending else {
            return;
        };
        self.clip = Some(Review::new(source, request, None));
        self.open_modal(Modal::TerminalClipboard, w, cx);
        let owner = w.window_handle().downcast::<Workbench>().unwrap();
        let engine = self.engine.clone();
        let bounds = sheet::centered(size(px(480.), px(270.)), cx);
        let pending = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions::default()),
                show: false,
                focus: false,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    sheet::bind_to_parent(owner.into(), parent, w, cx);
                    let preview = engine.pane(Kind::Query, w, cx);
                    preview.view.reserve_action::<Escape>();
                    preview.view.reserve_action::<CloseWindow>();
                    ClipHost {
                        owner,
                        parent,
                        focus,
                        preview,
                        image: None,
                        decode: None,
                        reason: Reason::Read,
                        token: 0,
                        displayed: Default::default(),
                        remember: None,
                    }
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let result = pending.await.ok();
            cx.update(|cx| {
                let attached = owner
                    .update(cx, |s, w, cx| {
                        if s.modal != Some(Modal::TerminalClipboard) {
                            return false;
                        }
                        let Some(r) = s
                            .clip
                            .as_mut()
                            .filter(|r| r.source == source && r.host.is_none())
                        else {
                            return false;
                        };
                        if let Some(handle) = result
                            && handle
                                .update(cx, |child, sheet, cx| {
                                    child.show(r, sheet, cx);
                                    titles::config_sheet(sheet, parent, SheetAction::Begin)
                                })
                                .unwrap_or(false)
                        {
                            r.host = Some(handle);
                            cx.notify();
                            return true;
                        }
                        s.finish_clip(Op::Escape, w, cx);
                        false
                    })
                    .unwrap_or(false);
                if let Some(handle) = result.filter(|_| !attached) {
                    let _ = handle.update(cx, |_, w, _| w.remove_window());
                }
            });
        })
        .detach();
    }
    pub(super) fn finish_clip(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = &self.clip else {
            return;
        };
        if !matches!(
            op,
            Op::Escape | Op::Confirm | Op::Close | Op::Quit | Op::AlternateQuit | Op::ClipRemember
        ) {
            return;
        }
        if matches!(op, Op::Confirm | Op::ClipRemember) {
            let fresh = self.inspector_panes().any(|p| {
                p.attachment_id() == review.source && p.clip_token() == review.request.token
            });
            if !fresh || !review.ready(cx) {
                self.poll_clip(w, cx);
                return;
            }
        }
        if matches!(op, Op::ClipRemember) {
            let review = self.clip.as_mut().unwrap();
            if review.request.remember_allowed {
                review.request.remember = !review.request.remember;
                if let Some(handle) = review.host {
                    let _ = handle.update(cx, |s, _, cx| {
                        s.remember = Some(review.request.remember);
                        cx.notify()
                    });
                }
            }
            return;
        }
        let review = self.clip.take().unwrap();
        if let Some(handle) = review.host {
            let _ = handle.update(cx, |s, w, cx| sheet::dismiss(s.parent, w, cx));
        }
        let allow = matches!(op, Op::Confirm);
        let accepted = self
            .inspector_panes()
            .any(|p| p.attachment_id() == review.source && p.complete_clip(&review.request, allow));
        if allow && !accepted {
            self.notice = tr("终端进程已变化，剪贴板请求已取消").into();
        }
        self.modal = None;
        if let Some(previous) = self.previous.take() {
            previous.focus(w, cx);
        }
        cx.notify();
        if matches!(op, Op::Quit | Op::AlternateQuit) {
            self.act(op, w, cx);
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn clip_ready(&self, next: u32, cx: &mut App) -> bool {
        let expect = if std::env::var_os("WB_CLIP_TEST").is_some() {
            matches!(next, 3 | 4 | 6 | 7 | 10 | 11 | 14 | 18 | 20 | 21 | 22)
        } else {
            std::env::var_os("WB_KITTY_TEST").is_some() && matches!(next, 3 | 4 | 12 | 13 | 19 | 20)
        };
        if !expect {
            return true;
        }
        let Some(review) = &self.clip else {
            return false;
        };
        if review.ready(cx) {
            return true;
        }
        if let Some(handle) = review.host {
            let _ = handle.update(cx, |_, w, cx| crate::request_fixture_frame(w, cx));
        }
        false
    }
    #[cfg(debug_assertions)]
    fn picture_clip(&self, label: &std::ffi::CStr, cx: &mut App) -> bool {
        let Some(review) = &self.clip else {
            return false;
        };
        let Some(handle) = review.host else {
            return false;
        };
        if !review.ready(cx) {
            return false;
        }
        handle
            .update(cx, |s, w, cx| {
                if s.token != review.request.token || s.image.is_some() != review.image.is_some() {
                    return false;
                }
                if s.image.is_none() && !s.preview.fixture_label_copy(&review.request.text) {
                    return false;
                }
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_window(w, label);
                true
            })
            .unwrap_or(false)
    }
    #[cfg(debug_assertions)]
    fn answer_clip(&self, action: Op, stale: bool, cx: &mut App) -> bool {
        let Some(review) = &self.clip else {
            return false;
        };
        let Some(handle) = review.host else {
            return false;
        };
        let token = review.request.token - u64::from(stale);
        handle
            .update(cx, |s, w, cx| s.send(token, action, w, cx))
            .is_ok()
    }
    #[cfg(debug_assertions)]
    pub(super) fn clip_check(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let p = &self.shells[self.active];
        let shown = |text: &str| {
            self.modal == Some(Modal::TerminalClipboard)
                && self
                    .clip
                    .as_ref()
                    .is_some_and(|v| v.request.text.contains(text) && !v.request.remember)
        };
        let ok = match step {
            1 => {
                p.view.focus_handle(cx).focus(w, cx);
                true
            }
            2 => p.clip_fixture(0) && p.clip_fixture(15) && p.clip_fixture(1),
            3 => self.picture_clip(c"clipboard-paste", cx),
            4 => shown("WB_DENIED") && self.answer_clip(Op::Escape, false, cx),
            5 => self.modal.is_none() && p.probe(c"", c"WB_DENIED", false) && p.clip_fixture(2),
            7 => shown("WB_ALLOWED") && self.answer_clip(Op::Confirm, false, cx),
            9 => {
                p.probe(c"WB_ALLOWED", c"WB_REPLACED", false)
                    && self.shells[1 - self.active].probe(c"", c"WB_ALLOWED", false)
                    && p.clip_fixture(3)
            }
            10 => self.picture_clip(c"clipboard-access", cx),
            11 => {
                let ok = shown("WB_REVIEWED");
                self.act(Op::Confirm, w, cx);
                ok
            }
            12 => p.clip_fixture(5) && p.clip_fixture(4),
            14 => {
                let ok = shown("WB_REVIEWED");
                self.act(Op::Confirm, w, cx);
                ok
            }
            16 => p.clip_fixture(6) && p.clip_fixture(4),
            18 => {
                let host = self.clip.as_ref().and_then(|r| r.host);
                let ok = shown("WB_REVIEWED")
                    && self.shells[1 - self.active].clip_fixture(14)
                    && p.clip_fixture(13);
                // Confirm the old token before the usual poll sees its replacement.
                self.act(Op::Confirm, w, cx);
                ok && host.is_some()
                    && host == self.clip.as_ref().and_then(|r| r.host)
                    && self
                        .clip
                        .as_ref()
                        .is_some_and(|r| r.request.text == "WB_RENEWED" && !r.request.remember)
            }
            20 => {
                shown("WB_RENEWED")
                    && p.clip_fixture(6)
                    && self.picture_clip(c"clipboard-replaced", cx)
            }
            21 => self.answer_clip(Op::Confirm, true, cx),
            22 => {
                shown("WB_RENEWED") && p.clip_fixture(6) && self.answer_clip(Op::Escape, false, cx)
            }
            24 => {
                if self.modal.is_none() && p.clip_token() == 0 && p.clip_fixture(6) {
                    eprintln!(
                        "Clipboard gate cancel=true snapshot=true isolated=true stale=true write=true sheet=true replaced=true outdated_click_blocked=true"
                    );
                }
                w.remove_window();
                return;
            }
            _ => true,
        };
        if !ok {
            eprintln!(
                "Clipboard gate failed step={step} pending={} shown={}",
                self.shells[self.active].clip_token(),
                self.modal == Some(Modal::TerminalClipboard)
            );
            cx.quit();
        }
    }
}

// Debug-only PTY client. It only responds to fixed fixture commands, never
// echoes the pasteboard, and reports success only on a complete private reply.
#[cfg(debug_assertions)]
pub(super) fn kitty_peer() {
    use std::io::{Read, Write};
    assert!(
        std::process::Command::new("/bin/stty")
            .args(["raw", "-echo"])
            .status()
            .unwrap()
            .success()
    );
    let mut buf = Vec::new();
    let mut count = 0;
    let mut private = false;
    let mut utf8 = false;
    let mut out = std::io::stdout().lock();
    for byte in std::io::stdin().lock().bytes().map_while(Result::ok) {
        buf.push(byte);
        if buf.ends_with(b"!arrows!") {
            utf8 = buf == "中🙂e\u{301}拖入!arrows!".as_bytes();
            // Disambiguate keys without forcing every key to use CSI encoding.
            writeln!(out, "\x1b[>1uARROWS-READY\r").unwrap();
            out.flush().unwrap();
            buf.clear();
        } else if buf.ends_with(b"!keys!") {
            let empty = buf == b"!keys!";
            buf.truncate(buf.len() - 6);
            let arrows =
                buf == b"\x1b[1;2D\x1b[1;2D\x1b[1;2C\x1b[1;2C\x1b[1;2A\x1b[1;2A\x1b[1;2B\x1b[1;2B";
            writeln!(
                out,
                "\x1b[>11uEQUIV-READY utf8={utf8} empty={empty} arrows={arrows}\r"
            )
            .unwrap();
            if !empty && !arrows {
                writeln!(out, "Unexpected arrow bytes {buf:x?}\r").unwrap();
            }
            out.flush().unwrap();
            buf.clear();
        } else if buf.ends_with(b"!end!") {
            buf.truncate(buf.len() - 5);
            // Ctrl is still held at focus loss. Surface.focusCallback resets
            // both right and left Ctrl on blur, in that order.
            // The fixture sends AppKit's independently measured base scalar
            // before dispatching any key events. Never infer it from CSI data.
            let valid = buf.iter().position(|&b| b == b'!').is_some_and(|end| {
                let Some(period) = std::str::from_utf8(&buf[..end])
                    .ok()
                    .and_then(|s| s.parse::<u32>().ok())
                    .filter(|&n| char::from_u32(n).is_some_and(|c| !c.is_control()))
                else {
                    return false;
                };
                let expected = format!(
                    "\x1b[{period};9u\x1b[{period};9:3u\
                     \x1b[{period};5u\x1b[{period};5:2u\x1b[{period};5:3u\
                     \x1b[57448;1:3u\x1b[57442;1:3u\
                     \x1b[47;5u\x1b[47;5:3u\x1b[13;5u\x1b[13;5:3u"
                );
                &buf[end + 1..] == expected.as_bytes()
            });
            writeln!(out, "EQUIV-END {valid} {buf:?}\r").unwrap();
            out.flush().unwrap();
            buf.clear();
        } else if buf.ends_with(b"!write!") {
            out.write_all(b"\x1b]5522;type=write:pw=cHJpdmF0ZQ==:name=V0I=\x1b\\\x1b]5522;type=wdata:mime=dGV4dC9wbGFpbg==;V0JfV1JJVEU=\x1b\\\x1b]5522;type=wdata\x1b\\").unwrap();
            out.flush().unwrap();
            buf.clear();
        } else if buf.ends_with(b"!read!") || buf.ends_with(b"!png!") {
            let (name, mime) = if buf.ends_with(b"!png!") {
                ("aW1hZ2U=", "aW1hZ2UvcG5n")
            } else {
                ("cHJpdmF0ZQ==", "dGV4dC9wbGFpbg==")
            };
            write!(out, "\x1b]5522;type=read:pw={name}:name=V0I=;{mime}\x1b\\").unwrap();
            out.flush().unwrap();
            buf.clear();
        } else if buf.ends_with(b"\x1b\\") {
            let packet = String::from_utf8_lossy(&buf);
            if packet.contains("status=DATA") && packet.contains("V0JfUFJJVkFURQ==") {
                private = true;
            }
            if packet.contains("status=DONE") && private {
                count += 1;
                writeln!(out, "PRIVATE-OK-{count}\r").unwrap();
                out.flush().unwrap();
                private = false;
            }
            buf.clear();
        }
        if buf.len() > 8192 {
            break;
        }
    }
}
#[cfg(debug_assertions)]
impl Workbench {
    pub(super) fn kitty_check(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let p = &self.shells[self.active];
        let other = &self.shells[1 - self.active];
        let ok = match step {
            1 => {
                p.view.focus_handle(cx).focus(w, cx);
                true
            }
            2 => p.clip_fixture(7),
            3 => self.picture_clip(c"kitty-read", cx),
            4 => {
                let valid = self.clip.as_ref().is_some_and(|r| {
                    r.request.reason == Reason::Read
                        && r.request.remember_allowed
                        && !r.request.remember
                        && r.request.text == "WB_PRIVATE"
                });
                self.act(Op::ClipRemember, w, cx);
                let remembered = self.clip.as_ref().is_some_and(|r| r.request.remember);
                self.act(Op::Confirm, w, cx);
                valid && remembered
            }
            6 => p.probe(c"PRIVATE-OK-1", c"WB_PRIVATE", false) && p.clip_fixture(8),
            8 => {
                p.clip_token() == 0
                    && p.probe(c"PRIVATE-OK-2", c"WB_PRIVATE", false)
                    && other.clip_fixture(8)
            }
            10 => {
                other.clip_request().is_some_and(|r| {
                    r.remember_allowed
                        && r.text == "WB_PRIVATE"
                        && !other.complete_clip(&r, false)
                        && other.clip_token() == 0
                }) && p.clip_fixture(9)
            }
            12 => self.picture_clip(c"kitty-image", cx),
            13 => {
                let valid = self.clip.as_ref().is_some_and(|r| {
                    r.request.remember_allowed
                        && !r.request.remember
                        && r.image.is_some()
                        && r.request.text.contains("image/png")
                });
                self.act(Op::Escape, w, cx);
                valid
            }
            15 => self.modal.is_none() && p.clip_token() == 0 && p.clip_fixture(10),
            19 => self.picture_clip(c"kitty-write", cx),
            20 => {
                let valid = self.clip.as_ref().is_some_and(|r| {
                    r.request.reason == Reason::Write
                        && r.request.remember_allowed
                        && !r.request.remember
                        && r.request.text == "WB_WRITE"
                }) && !p.clip_fixture(12);
                self.act(Op::ClipRemember, w, cx);
                self.act(Op::Confirm, w, cx);
                valid
            }
            25 => p.clip_fixture(12) && p.clip_fixture(11),
            30 => p.clip_fixture(12) && p.clip_token() == 0 && other.clip_fixture(11),
            35 => {
                if self.modal.is_none()
                    && p.clip_token() == 0
                    && other.clip_request().is_some_and(|r| {
                        r.reason == Reason::Write
                            && r.remember_allowed
                            && !other.complete_clip(&r, false)
                            && !other.clip_fixture(12)
                    })
                {
                    eprintln!(
                        "Kitty private=true remember=true isolated=true image=true denied=true write=true sheet=true"
                    );
                }
                w.remove_window();
                return;
            }
            _ => true,
        };
        if !ok {
            eprintln!(
                "Kitty failed step={step} active={} other={} shown={}",
                self.shells[self.active].clip_token(),
                self.shells[1 - self.active].clip_token(),
                self.clip.is_some()
            );
            cx.quit();
        }
    }
}
