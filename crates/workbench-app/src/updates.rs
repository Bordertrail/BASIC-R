//! Sparkle owns transfer and signature checks. Only an explicit user decision
//! for this session authorizes the subsequent ready-to-relaunch callback.
use super::*;
use Phase::*;
#[cfg(debug_assertions)]
mod controls_probe;
use ghostty_host::{
    titles::{self, UpdateError},
    updates::{self as driver, Choice, Phase, Snapshot},
};

#[derive(Default)]
pub(super) struct Session {
    snapshot: Snapshot,
    epoch: u64,
    approved: bool,
    asking_restart: bool,
    #[cfg(debug_assertions)]
    lost_activation: Option<u64>,
    until: Option<std::time::Instant>,
}
impl Global for Session {}
impl Session {
    fn transition(&mut self, next: Snapshot) -> bool {
        let changed = self.snapshot.ticket != next.ticket
            || self.snapshot.phase != next.phase
            || next.ticket == 0;
        if changed {
            self.epoch = self.epoch.wrapping_add(1);
            self.asking_restart = false;
            self.until =
                (next.phase == Current).then(|| std::time::Instant::now() + Duration::from_secs(5));
            if !matches!(next.phase, Download | Extract | Ready) {
                self.approved = false;
            }
        }
        self.snapshot = next;
        changed
    }
}
fn visible(cx: &App) -> bool {
    cx.windows()
        .iter()
        .filter_map(|h| h.downcast::<Workbench>())
        .any(|h| !quick_terminal::hidden(&h, cx))
}
pub(super) fn popup_visible(cx: &App) -> bool {
    popup(cx).is_some()
}
fn popup(cx: &App) -> Option<WindowHandle<Popover>> {
    cx.windows().iter().find_map(|h| h.downcast::<Popover>())
}
fn dismiss(w: &mut Window, cx: &mut App) {
    w.disable_focus(cx);
    if !titles::close_host_window(w) {
        w.remove_window();
    }
}
fn close(cx: &mut App) {
    if let Some(h) = popup(cx) {
        cx.defer(move |cx| {
            let _ = h.update(cx, |_, w, cx| dismiss(w, cx));
        });
    }
}
pub(super) fn check(cx: &mut App) {
    let fallback = !visible(cx);
    let state = cx.global::<Session>();
    let phase = state.snapshot.phase;
    if phase == Installing {
        return ask_restart(cx);
    }
    if phase != Idle {
        if matches!(
            phase,
            Checking | Download | Available | Information | Failed | Current
        ) {
            respond(state.epoch, Decision::Dismiss, cx);
            let state = cx.global::<Session>();
            if state.snapshot.phase == Idle {
                let epoch = state.epoch;
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    cx.update(|cx| {
                        let state = cx.global::<Session>();
                        if state.epoch == epoch && state.snapshot.phase == Idle {
                            check(cx);
                        }
                    })
                })
                .detach();
            }
        } else {
            show(cx);
        }
        return;
    }
    let Err(error) = titles::check_updates(fallback) else {
        poll(cx);
        return;
    };
    let detail = match error {
        UpdateError::Framework => tr("无法加载更新组件。请重新安装 BASIC-R。"),
        UpdateError::Unconfigured => tr("此版本尚未配置 BASIC-R 更新源和签名公钥。"),
    };
    #[cfg(debug_assertions)]
    if std::env::var_os("WB_DIAGNOSTICS_TEST").is_some() {
        eprintln!(
            "Update framework={} offline=true",
            matches!(error, UpdateError::Unconfigured)
        );
    }
    if fallback {
        titles::document_alert(tr("无法检查更新"), detail, false);
        return;
    }
    let state = cx.global_mut::<Session>();
    state.transition(Snapshot {
        phase: Failed,
        detail: detail.into(),
        revision: state.snapshot.revision,
        ..Default::default()
    });
    cx.refresh_windows();
}
pub(super) fn poll(cx: &mut App) {
    let state = cx.global::<Session>();
    if let Some(next) = driver::changed(cx, state.snapshot.revision) {
        if cx.global_mut::<Session>().transition(next) {
            close(cx);
        }
        cx.refresh_windows();
    }
    let state = cx.global::<Session>();
    let phase = state.snapshot.phase;
    if phase == Idle {
        return;
    }
    let epoch = state.epoch;
    if let Some((id, at)) = driver::clicked(cx, epoch) {
        if phase == Installing {
            return ask_restart(cx);
        }
        if phase == Current {
            respond(epoch, Decision::Dismiss, cx);
            return;
        }
        if popup(cx).is_some() {
            close(cx);
            return;
        }
        for h in projects::all_windows(cx) {
            if h.update(cx, |_, w, cx| {
                if titles::parent(w) != Some(id) {
                    return false;
                }
                open(w.bounds(), point(px(at[0]), px(at[1])), cx);
                true
            })
            .unwrap_or(false)
            {
                break;
            }
        }
    }
    let state = cx.global::<Session>();
    if phase == Ready && state.approved {
        respond(epoch, Decision::Install, cx);
    } else if state
        .until
        .is_some_and(|at| std::time::Instant::now() >= at)
        || (!matches!(phase, Extract | Installing) && !visible(cx))
    {
        respond(epoch, Decision::Dismiss, cx);
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Dismiss,
    Skip,
    Install,
    Retry,
}
impl Decision {
    fn choice(self, phase: Phase) -> Option<Choice> {
        match (self, phase) {
            (Self::Skip, Available | Information) => Some(Choice::Skip),
            (Self::Install, Permission | Available | Ready) => Some(Choice::Install),
            (Self::Retry, Failed | Installing)
            | (
                Self::Dismiss,
                Permission | Checking | Available | Information | Current | Failed | Download
                | Ready,
            ) => Some(Choice::Dismiss),
            _ => None,
        }
    }
}
fn respond(epoch: u64, action: Decision, cx: &mut App) {
    let state = cx.global::<Session>();
    if epoch != state.epoch {
        return;
    }
    let phase = state.snapshot.phase;
    let Some(choice) = action.choice(phase) else {
        return;
    };
    let revision = if state.snapshot.ticket == 0 {
        state.snapshot.revision
    } else {
        let rev = driver::reply(cx, state.snapshot.ticket, choice);
        if rev == 0 {
            poll(cx);
            return;
        }
        rev
    };
    let state = cx.global_mut::<Session>();
    state.transition(Snapshot {
        revision,
        ..Default::default()
    });
    state.approved = phase == Available && action == Decision::Install;
    close(cx);
    cx.refresh_windows();
    if phase == Failed && action == Decision::Retry {
        cx.defer(|cx| {
            poll(cx);
            check(cx);
        });
    }
}
fn caption(s: &Snapshot) -> (&'static str, String) {
    let percent = |title: &'static str| {
        if let Some(p) = s.progress {
            format!("{}: {:.0}%", tr(title), 100. * p)
        } else {
            format!("{}…", tr(title))
        }
    };
    match s.phase {
        Permission => ("questionmark.circle", tr("启用自动更新？").into()),
        Checking => ("arrow.triangle.2.circlepath", tr("正在检查更新…").into()),
        Available | Information if s.detail.is_empty() => {
            ("shippingbox.fill", tr("有可用更新").into())
        }
        Available | Information => (
            "shippingbox.fill",
            format!("{}: {}", tr("有可用更新"), s.detail),
        ),
        Ready => ("shippingbox.fill", tr("安装并重新打开").into()),
        Download => ("arrow.down.circle", percent("正在下载")),
        Extract => ("shippingbox", percent("正在准备")),
        Installing if !s.detail.is_empty() => ("power.circle", tr("重启以完成更新").into()),
        Installing => ("power.circle", tr("正在安装…").into()),
        Current => ("info.circle", tr("未发现更新").into()),
        Failed => ("exclamationmark.triangle.fill", s.detail.clone()),
        Idle => ("", "".into()),
    }
}
pub(super) fn pill(cx: &App) -> Option<Div> {
    let state = cx.global::<Session>();
    let epoch = state.epoch;
    let s = &state.snapshot;
    if s.phase == Idle || (s.phase == Installing && !s.detail.is_empty()) {
        // An empty element would still consume a gap in the project tab bar.
        return None;
    }
    let (name, text) = caption(s);
    let (bg, fg) = match s.phase {
        Failed => (0xff950033, 0xff9500),
        Available | Information | Ready => (0x0056b3ff, 0xffffff),
        Permission => (0x0055b2ff, 0xffffff),
        Current => (0x003d80ff, 0xffffff),
        _ if chrome::dark() => (0x39393dff, 0xf5f5f7),
        _ => (0xeeeeefff, 0x1d1d1f),
    };
    Some(
        div().flex_none().child(
            div()
                .control_id("update-pill")
                .role(Role::Button)
                .aria_label(text.clone())
                .tooltip(finder::path_help(text.clone()))
                .occlude()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(4.))
                .rounded_full()
                .bg(rgba(bg))
                .text_color(rgb(fg))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(11.))
                .line_height(px(14.))
                .cursor_pointer()
                .child(chrome::icon(name, fg, 10))
                .child(div().max_w(px(208.)).truncate().child(text))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, w, cx| {
                    let state = cx.global::<Session>();
                    if state.epoch != epoch {
                        return;
                    }
                    if state.snapshot.phase == Installing {
                        ask_restart(cx);
                    } else if state.snapshot.phase == Current {
                        respond(epoch, Decision::Dismiss, cx);
                    } else if popup(cx).is_some() {
                        close(cx);
                    } else {
                        open(w.bounds(), w.mouse_position(), cx);
                    }
                }),
        ),
    )
}
fn ask_restart(cx: &mut App) {
    let state = cx.global::<Session>();
    if state.snapshot.phase != Installing || state.asking_restart {
        return;
    }
    let epoch = state.epoch;
    let Some(h) = cx
        .active_window()
        .and_then(|h| h.downcast::<Workbench>())
        .or_else(|| {
            projects::all_windows(cx)
                .into_iter()
                .find(|h| !quick_terminal::hidden(h, cx))
        })
    else {
        return;
    };
    let mut detail = tr("更新已就绪，请重启应用完成安装。").to_owned();
    if !state.snapshot.detail.is_empty() {
        detail.push_str(&format!("\n\n{} {}", tr("版本："), state.snapshot.detail));
        if !state.snapshot.date.is_empty() {
            detail.push_str(&format!("\n{} {}", tr("发布日期："), state.snapshot.date));
        }
    }
    cx.global_mut::<Session>().asking_restart = true;
    cx.defer(move |cx| {
        if cx.global::<Session>().epoch != epoch {
            return;
        }
        let choice = h.update(cx, |_, w, cx| {
            w.prompt(
                PromptLevel::Info,
                tr("需要重启"),
                Some(&detail),
                &[
                    gpui::PromptButton::ok(tr("立即重启")),
                    gpui::PromptButton::cancel(tr("稍后重启")),
                ],
                cx,
            )
        });
        let Ok(choice) = choice else {
            cx.global_mut::<Session>().asking_restart = false;
            return;
        };
        cx.spawn(async move |cx| {
            let now = choice.await == Ok(0);
            cx.update(|cx| {
                if cx.global::<Session>().epoch != epoch {
                    return;
                }
                cx.global_mut::<Session>().asking_restart = false;
                if now {
                    respond(epoch, Decision::Retry, cx);
                }
            });
        })
        .detach()
    });
}
fn show(cx: &mut App) {
    let handle = cx
        .active_window()
        .and_then(|h| h.downcast::<Workbench>())
        .or_else(|| cx.windows().iter().find_map(|h| h.downcast::<Workbench>()));
    if let Some(h) = handle {
        cx.defer(move |cx| {
            let _ = h.update(cx, |_, w, cx| {
                open(
                    w.bounds(),
                    point(w.viewport_size().width - px(108.), px(25.)),
                    cx,
                )
            });
        });
    }
}
struct Popover {
    epoch: u64,
    focus: FocusHandle,
}
fn open(bounds: Bounds<Pixels>, at: Point<Pixels>, cx: &mut App) {
    let state = cx.global::<Session>();
    let epoch = state.epoch;
    let height = match state.snapshot.phase {
        Idle => return,
        Checking | Ready | Installing => 84.,
        Available | Information => {
            if state.snapshot.link.is_empty() {
                158.
            } else {
                198.
            }
        }
        Extract => 92.,
        Failed | Permission => 134.,
        _ => 117.,
    };
    let x = (at.x - px(150.))
        .min(bounds.size.width - px(304.))
        .max(px(4.));
    let y = if at.y > bounds.size.height / 2. {
        at.y - px(height + 16.)
    } else {
        at.y + px(16.)
    };
    let frame = Bounds::new(bounds.origin + point(x, y), size(px(300.), px(height)));
    cx.defer(move |cx| {
        if cx.global::<Session>().epoch != epoch || popup(cx).is_some() {
            return;
        }
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(frame)),
                titlebar: None,
                kind: WindowKind::PopUp,
                window_background: WindowBackgroundAppearance::Transparent,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    cx.observe_window_activation(w, |_popover: &mut Popover, w, cx| {
                        if !w.is_window_active() {
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_DIAGNOSTICS_TEST").is_some() {
                                eprintln!("Update popover resigned epoch={}", _popover.epoch);
                                cx.global_mut::<Session>().lost_activation = Some(_popover.epoch);
                            }
                            dismiss(w, cx)
                        }
                    })
                    .detach();
                    Popover { epoch, focus }
                })
            },
        );
        cx.spawn(async move |_| {
            if let Err(e) = result.await {
                log::error!("update popover {e}");
            }
        })
        .detach();
    });
}
fn controls(
    phase: Phase,
) -> (
    &'static str,
    &'static [(&'static str, Decision)],
    Option<Decision>,
) {
    use Decision::*;
    match phase {
        Permission => (
            "启用自动更新？",
            &[("暂不", Dismiss), ("允许", Install)],
            Some(Install),
        ),
        Checking => ("正在检查更新…", &[("取消", Dismiss)], None),
        Available => (
            "有可用更新",
            &[
                ("跳过", Skip),
                ("稍后", Dismiss),
                ("安装并重新打开", Install),
            ],
            Some(Install),
        ),
        Information => ("有可用更新", &[("跳过", Skip), ("稍后", Dismiss)], None),
        Download => ("正在下载更新", &[("取消", Dismiss)], None),
        Extract => ("正在准备更新", &[], None),
        Ready => (
            "安装并重新打开",
            &[("稍后", Dismiss), ("安装并重新打开", Install)],
            Some(Install),
        ),
        Installing => ("正在安装…", &[("重试", Retry)], None),
        Current => ("未发现更新", &[("确定", Dismiss)], Some(Dismiss)),
        Failed => (
            "更新失败",
            &[("确定", Dismiss), ("重试", Retry)],
            Some(Retry),
        ),
        Idle => ("", &[], None),
    }
}
impl Render for Popover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let epoch = self.epoch;
        let state = cx.global::<Session>();
        let s = &state.snapshot;
        let (title, actions, default) = controls(s.phase);
        let phase = s.phase;
        let mut body = div()
            .flex()
            .flex_col()
            .size_full()
            .gap(px(8.))
            .p(px(16.))
            .rounded(px(12.))
            .overflow_hidden()
            .bg(theme::surface(PANEL))
            .text_color(theme::foreground(INK))
            .font_family(".SystemUIFont")
            .text_size(px(11.))
            .line_height(px(14.))
            .track_focus(&self.focus)
            .on_key_down(move |e: &KeyDownEvent, w, cx| {
                if e.is_held || e.keystroke.modifiers != Modifiers::default() {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "escape" if Decision::Dismiss.choice(phase).is_some() => {
                        respond(epoch, Decision::Dismiss, cx)
                    }
                    "escape" => dismiss(w, cx),
                    "enter" => {
                        if let Some(action) = default {
                            respond(epoch, action, cx);
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .line_height(px(16.))
                    .text_size(px(13.))
                    .when(phase == Failed, |d| {
                        d.child(chrome::icon("exclamationmark.triangle.fill", 0xff9500, 13))
                    })
                    .when(phase == Checking, |d| {
                        d.child(chrome::icon("arrow.triangle.2.circlepath", 0x999999, 12))
                    })
                    .when(phase != Checking, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(tr(title)),
            );
        if epoch != state.epoch {
            return div();
        }
        let detail = match phase {
            Failed => s.detail.clone(),
            Permission => tr("BASIC-R 可以在后台自动检查更新。").into(),
            Current => tr("当前已是最新版本。").into(),
            _ => String::new(),
        };
        if !detail.is_empty() {
            body = body.child(
                div()
                    .id("update-message")
                    .min_h_0()
                    .overflow_y_scroll()
                    .text_color(theme::foreground(DIM))
                    .child(detail),
            );
        }
        if matches!(phase, Available | Information) {
            let mut fields = div().flex().flex_col().gap(px(4.));
            for (label, value) in [
                ("版本：", &s.detail),
                ("大小：", &s.size),
                ("发布日期：", &s.date),
            ] {
                if !value.is_empty() {
                    fields = fields.child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(
                                div()
                                    .w(px(60.))
                                    .flex_none()
                                    .text_right()
                                    .text_color(theme::foreground(DIM))
                                    .child(tr(label)),
                            )
                            .child(div().truncate().child(value.clone())),
                    );
                }
            }
            body = body.child(fields);
        }
        if matches!(phase, Download | Extract) {
            body = if let Some(p) = s.progress {
                body.child(
                    div()
                        .w_full()
                        .h(px(5.))
                        .rounded_full()
                        .bg(rgba(0x88888844))
                        .child(
                            div()
                                .w(relative(p as f32))
                                .h_full()
                                .rounded_full()
                                .bg(rgb(0x007aff)),
                        ),
                )
                .child(
                    div()
                        .text_color(theme::foreground(DIM))
                        .child(format!("{:.0}%", 100. * p)),
                )
            } else {
                body.child(chrome::icon("arrow.triangle.2.circlepath", 0x999999, 12))
            };
        }
        let mut row = div().flex().items_center().w_full().gap(px(8.)).flex_none();
        for (i, &(label, decision)) in actions.iter().enumerate() {
            if i + 1 == actions.len() {
                row = row.child(div().flex_1());
            }
            let prominent = decision == Decision::Install;
            row = row.child(
                div()
                    .control_row("update-action", i)
                    .role(Role::Button)
                    .aria_label(tr(label))
                    .flex_none()
                    .cursor_pointer()
                    .rounded(px(5.))
                    .px(px(8.))
                    .py(px(3.))
                    .bg(rgba(0x88888844))
                    .when(prominent, |d| d.text_color(rgb(0xffffff)).bg(rgb(0x007aff)))
                    .hover(|d| d.opacity(0.82))
                    .child(tr(label))
                    .on_click(move |_, _, cx| respond(epoch, decision, cx)),
            );
        }
        body = body.child(div().flex_1()).child(row);
        if !s.link.is_empty() {
            let link = s.link.clone();
            body = body.child(
                div()
                    .id("release-notes")
                    .role(Role::Link)
                    .aria_label(tr("发行说明"))
                    .mt(px(6.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(rgba(0x88888844))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(chrome::icon("doc.text", 0x999999, 11))
                    .child(tr("发行说明"))
                    .child(div().flex_1())
                    .child(chrome::icon("arrow.up.right", 0x999999, 10))
                    .on_click(move |_, _, cx| {
                        if cx.global::<Session>().epoch == epoch {
                            cx.open_url(&link);
                        }
                    }),
            );
        }
        body
    }
}

#[cfg(debug_assertions)]
pub(super) fn probe(step: u32, w: &mut Window, cx: &mut App) {
    use Decision::*;
    let phase = |cx: &App| cx.global::<Session>().snapshot.phase;
    let act = |d, cx: &mut App| respond(cx.global::<Session>().epoch, d, cx);
    let event = |id, cx: &mut App| {
        driver::probe(cx, id);
        poll(cx);
    };
    match step {
        21 => {
            assert_eq!(phase(cx), Failed);
            assert!(popup(cx).is_none());
            crate::fixture::control("update-pill", w, cx);
        }
        24 => {
            let h = popup(cx).expect("update popup");
            h.update(cx, |_, w, _| assert_eq!(w.viewport_size().width, px(300.)))
                .unwrap();
            let old = cx.global::<Session>().epoch;
            act(Retry, cx);
            respond(old, Dismiss, cx);
        }
        26 => {
            assert!(popup(cx).is_none());
            assert_eq!(phase(cx), Failed);
            act(Dismiss, cx);
            for (action, expected) in [(Install, 11), (Dismiss, 12)] {
                event(1, cx);
                act(action, cx);
                assert_eq!(driver::probe(cx, 0), expected);
            }
            event(2, cx);
            let old_commands = commands(cx);
            assert_eq!(old_commands.len(), 2);
            let stale = cx.global::<Session>().snapshot.ticket;
            driver::probe(cx, 6);
            assert_eq!(driver::reply(cx, stale, Choice::Dismiss), 0);
            poll(cx);
            old_commands[1].run(cx);
            assert_eq!(phase(cx), Download);
            let epoch = cx.global::<Session>().epoch;
            event(9, cx);
            assert_eq!(cx.global::<Session>().snapshot.progress, Some(0.5));
            event(10, cx);
            assert_eq!(cx.global::<Session>().snapshot.progress, Some(1.));
            respond(epoch, Dismiss, cx);
            respond(epoch, Dismiss, cx);
            assert_eq!(driver::probe(cx, 0), 13);
            for (action, expected) in [(Skip, 20), (Dismiss, 22), (Install, 21)] {
                event(3, cx);
                if action == Install {
                    commands(cx)[0].run(cx);
                } else {
                    act(action, cx);
                }
                assert_eq!(driver::probe(cx, 0), expected);
            }
            poll(cx);
            event(6, cx);
            event(7, cx);
            assert_eq!(cx.global::<Session>().snapshot.progress, Some(0.75));
            event(8, cx);
            assert_eq!(driver::probe(cx, 0), 31);
            event(8, cx);
            assert_eq!(phase(cx), Ready);
            act(Dismiss, cx);
            assert_eq!(driver::probe(cx, 0), 32);
            event(5, cx);
            act(Dismiss, cx);
            assert_eq!(driver::probe(cx, 0), 33);
            event(4, cx);
        }
        28 => {
            assert_eq!(phase(cx), Current);
            cx.global_mut::<Session>().until = Some(std::time::Instant::now());
            poll(cx);
            assert_eq!(phase(cx), Idle);
            assert!(pill(cx).is_none());
            assert_eq!(driver::probe(cx, 0), 34);
            eprintln!(
                "Updates popup=true retry=true permission=true progress=true cancel=true stale=true approved=true current=true"
            );
        }
        _ => {}
    }
}

pub(super) fn accessory(w: &Window, cx: &App) {
    let state = cx.global::<Session>();
    let phase = state.snapshot.phase;
    if phase == Idle || (phase == Installing && !state.snapshot.detail.is_empty()) {
        driver::button(w, 0, "", "", 0);
        return;
    }
    let style = match phase {
        Failed => 1,
        Available | Information | Ready => 2,
        Permission => 3,
        Current => 4,
        _ => 0,
    };
    let (symbol, title) = caption(&state.snapshot);
    driver::button(w, state.epoch, symbol, &title, style);
}
#[cfg(debug_assertions)]
pub(super) fn accessory_test(n: u32, w: &Window, cx: &mut App) -> bool {
    match n {
        9 => check(cx),
        11 => assert!(driver::press(w, true)),
        13 => {
            assert!(popup(cx).is_some());
            respond(cx.global::<Session>().epoch, Decision::Dismiss, cx);
        }
        15 => {
            assert!(driver::press(w, false) && popup(cx).is_none());
            if titles::quick_host(w) {
                eprintln!("Updates overlay=true inset=9 clicked=true removed=true");
            } else {
                eprintln!("Updates titlebar=true clicked=true removed=true");
            }
        }
        _ => unreachable!(),
    }
    true
}

#[derive(Clone)]
pub(super) struct UpdateCommand {
    epoch: u64,
    action: Option<Decision>,
    pub title: String,
    pub detail: &'static str,
    pub icon: Option<&'static str>,
    pub badge: String,
}
impl UpdateCommand {
    pub(super) fn run(&self, cx: &mut App) {
        if cx.global::<Session>().epoch != self.epoch {
            return;
        }
        if let Some(action) = self.action {
            respond(self.epoch, action, cx);
        } else {
            show(cx);
        }
    }
}
pub(super) fn commands(cx: &App) -> Vec<UpdateCommand> {
    let state = cx.global::<Session>();
    let s = &state.snapshot;
    let epoch = state.epoch;
    let mut out = Vec::new();
    if matches!(
        s.phase,
        Checking | Download | Extract | Available | Ready | Installing
    ) {
        let (icon, caption) = caption(s);
        let (detail, action) = match s.phase {
            Available | Ready => ("下载并安装最新版本", Some(Decision::Install)),
            Installing => ("正在安装更新并准备重新启动", Some(Decision::Retry)),
            Checking => ("正在检查可用更新，请稍候", None),
            Download => ("正在下载更新包", None),
            _ => ("正在解压并准备更新", None),
        };
        let title = if s.phase == Available {
            tr("更新 BASIC-R 并重新启动").into()
        } else {
            caption
        };
        let badge = if s.phase == Available {
            s.detail.clone()
        } else {
            s.progress
                .map_or_else(String::new, |p| format!("{:.0}%", 100. * p))
        };
        out.push(UpdateCommand {
            epoch,
            action,
            title,
            detail: tr(detail),
            icon: Some(icon),
            badge,
        });
    }
    if matches!(
        s.phase,
        Checking | Available | Information | Download | Current | Failed | Ready
    ) {
        out.push(UpdateCommand {
            epoch,
            action: Some(Decision::Dismiss),
            title: tr("取消或跳过更新").into(),
            detail: tr("关闭当前更新流程"),
            icon: None,
            badge: String::new(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Decision, Phase::*, Session, Snapshot, controls};
    #[test]
    fn every_control_has_a_driver_decision() {
        for phase in [
            Idle,
            Checking,
            Download,
            Available,
            Information,
            Permission,
            Extract,
            Installing,
            Ready,
            Current,
            Failed,
        ] {
            let (_, actions, default) = controls(phase);
            for (_, action) in actions {
                assert!(action.choice(phase).is_some());
            }
            if let Some(default) = default {
                assert!(actions.iter().any(|(_, a)| *a == default));
            }
        }
        assert_eq!(Decision::Install.choice(Information), None);
        assert_eq!(Decision::Install.choice(Checking), None);
        assert_eq!(Decision::Retry.choice(Extract), None);
    }
    #[test]
    fn authorization_stops_at_any_new_offer_or_failure() {
        for phase in [
            Idle,
            Failed,
            Current,
            Checking,
            Permission,
            Available,
            Information,
            Installing,
        ] {
            let mut session = Session {
                approved: true,
                ..Default::default()
            };
            session.transition(Snapshot {
                phase,
                ticket: 1,
                ..Default::default()
            });
            assert!(!session.approved);
        }
    }
}
