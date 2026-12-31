use super::*;

use ghostty_host::titles::ContextMenu;
use std::{cell::Cell, rc::Rc};

impl Recorder {
    fn stop_key(&mut self) {
        self.hotkey.cancel();
        self.capturing = false;
    }
    pub(super) fn apply_key(&mut self, combo: u32, restoring: bool) {
        if restoring {
            self.stop_key();
        }
        if combo == 0 {
            self.stop_key();
            return;
        }
        self.shortcut_error = if !valid_shortcut(combo) {
            Some(tr("请同时按下 Control、Option 或 Command 之一以及另一个按键。").into())
        } else if self.hotkey.bound(combo) {
            Some(
                if restoring {
                    tr("默认快捷键已被 BASIC-R 占用。")
                } else {
                    tr("BASIC-R 已使用此快捷键，请试试其他组合。")
                }
                .into(),
            )
        } else if !self.hotkey.register(combo) {
            Some(tr("macOS 无法注册此快捷键，请试试其他组合。").into())
        } else {
            self.stop_key();
            self.available = true;
            self.shortcut_title = self.hotkey.name(combo);
            self.prefs.shortcut = (combo != DEFAULT_SHORTCUT).then_some(combo);
            self.request(Request::Save(self.prefs));
            None
        };
    }
}
struct SettingsWindow {
    anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
    recorder: Entity<Recorder>,
    focus: FocusHandle,
}
fn names() -> [&'static str; 3] {
    [tr("跟随系统"), "简体中文", "English"]
}
fn settings_width(cx: &App) -> Pixels {
    let size = cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13) as f32;
    px((size * 30.).max(480.))
}
pub(crate) fn open(cx: &mut App) {
    let Some(Shared(recorder)) = cx.try_global::<Shared>() else {
        return;
    };
    let recorder = recorder.clone();
    if let Some(h) = cx
        .windows()
        .iter()
        .find_map(|h| h.downcast::<SettingsWindow>())
    {
        let _ = h.update(cx, |_, w, _| w.activate_window());
        return;
    }
    let bounds = sheet::centered(size(settings_width(cx), px(300.)), cx);
    let pending = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            is_resizable: false,
            is_minimizable: false,
            titlebar: Some(TitlebarOptions {
                title: Some(tr("BASIC-R 设置").into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |w, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(w, cx);
                cx.observe(&recorder, |_, _, cx| cx.notify()).detach();
                cx.on_release(|s: &mut SettingsWindow, cx| {
                    s.recorder.update(cx, |r, _| {
                        r.stop_key();
                        r.shortcut_error = None;
                    })
                })
                .detach();
                w.on_next_frame(|w, _| history::settings_style(w));
                SettingsWindow {
                    recorder,
                    focus,
                    anchor: Rc::new(Cell::new(None)),
                }
            })
        },
    );
    cx.spawn(async move |_| {
        if let Err(e) = pending.await {
            log::error!("无法打开设置 {e}")
        }
    })
    .detach();
}
#[derive(Clone, Copy)]
enum Control {
    Language,
    Change,
    Restore,
    Config,
}
impl SettingsWindow {
    fn language_menu(&self, w: &Window, cx: &App, fixture: Option<usize>) -> Option<ContextMenu> {
        let selected = self.recorder.read(cx).engine.language() as usize;
        let entries = names()
            .into_iter()
            .enumerate()
            .map(|(i, title)| (title.to_owned(), if i == selected { 16 } else { 0 }))
            .collect::<Vec<_>>();
        ContextMenu::picker(w, &entries, fixture, self.anchor.get()?, true)
    }
    fn select_language(&self, i: usize, cx: &mut Context<Self>) {
        if i < names().len() {
            self.recorder.read(cx).engine.set_language(i as i32);
            cx.notify();
        }
    }
    fn act(&mut self, a: Control, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(a, Control::Language) {
            if let Some(menu) = self.language_menu(w, cx, None) {
                cx.spawn_in(w, async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(35))
                            .await;
                        if let Some(choice) = menu.poll() {
                            if let Some(i) = choice {
                                let _ = this.update(cx, |s, cx| s.select_language(i, cx));
                            }
                            break;
                        }
                    }
                })
                .detach();
            }
            return;
        }
        self.recorder.update(cx, |r, cx| {
            match a {
                Control::Language => unreachable!(),
                Control::Change => {
                    r.shortcut_error = None;
                    if r.capturing {
                        r.stop_key();
                    } else {
                        r.hotkey.start(w);
                        r.capturing = true;
                    }
                }
                Control::Restore => r.apply_key(DEFAULT_SHORTCUT, true),
                Control::Config => match r.store.terminal_config() {
                    Ok(path)
                        if r.engine
                            .file_action(&path, ghostty_host::FileAction::TextEditor) => {}
                    Ok(_) => r.shortcut_error = Some(tr("无法打开终端配置").into()),
                    Err(e) => r.shortcut_error = Some(e.to_string()),
                },
            }
            cx.notify()
        });
    }
}
impl Render for SettingsWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let r = self.recorder.read(cx);
        let names = names();
        let [background, ink, secondary, rule, accent, _] = history::panel_colors(w).map(rgba);
        let dark = matches!(
            w.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let button_bg = if dark {
            rgba(0xffffff30)
        } else {
            rgba(0xfffffff0)
        };
        let width = settings_width(cx);
        let anchor = self.anchor.clone();
        let selected = r.engine.language() as usize;
        let button = |id: &'static str, label: &'static str, a: Control, enabled: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .flex_none()
                .px(px(10.))
                .py(px(2.))
                .rounded(px(5.))
                .bg(button_bg)
                .shadow_sm()
                .opacity(if enabled { 1. } else { 0.38 })
                .when(enabled, |d| {
                    d.active(|d| d.opacity(0.6))
                        .on_click(cx.listener(move |s, _, w, cx| s.act(a, w, cx)))
                })
                .child(label)
        };
        let note = if r.capturing {
            tr("按下新的快捷键组合，或按 Esc 取消。")
        } else if !r.available {
            tr("当前快捷键不可用，仍可通过「编辑 → 剪贴板历史」打开。")
        } else {
            tr("BASIC-R 运行时，可以在任何应用中呼出剪贴板窗口。")
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(20.))
            .gap(px(14.))
            .bg(background)
            .text_color(ink)
            .text_size(px(13.))
            .map(|d| fonts::apply(d, cx, 0))
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseWindow, w, cx| {
                w.disable_focus(cx);
                w.remove_window()
            }))
            .on_action(cx.listener(|s, _: &Escape, w, cx| {
                if s.recorder.read(cx).capturing {
                    s.act(Control::Change, w, cx);
                } else {
                    w.disable_focus(cx);
                    w.remove_window();
                }
            }))
            .on_children_prepainted(move |frames, w, _| {
                if let Some(last) = frames.last() {
                    let height = (last.bottom().ceil() + px(20.)).max(px(220.));
                    if w.viewport_size().width != width
                        || (w.viewport_size().height - height).abs() > px(1.)
                    {
                        w.resize(size(width, height));
                    }
                }
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .on_children_prepainted(move |frames, _, _| anchor.set(frames.last().copied()))
                    .child(tr("界面语言"))
                    .child(
                        div()
                            .flex_1()
                            .id("language")
                            .flex()
                            .items_center()
                            .justify_between()
                            .role(Role::Button)
                            .aria_label(tr("界面语言"))
                            .aria_value(names[selected])
                            .pl(px(8.))
                            .pr(px(2.))
                            .py(px(2.))
                            .rounded(px(5.))
                            .bg(button_bg)
                            .shadow_sm()
                            .child(names[selected])
                            .child(
                                div()
                                    .size(px(16.))
                                    .rounded(px(4.))
                                    .bg(accent)
                                    .flex()
                                    .justify_center()
                                    .items_center()
                                    .child(chrome::icon("chevron.up.chevron.down", 0xffffff, 10)),
                            )
                            .on_click(cx.listener(|s, _, w, cx| s.act(Control::Language, w, cx))),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .map(|d| fonts::interface_caption(d, cx))
                    .text_color(secondary)
                    .child(tr("重新打开 BASIC-R 后，语言设置生效。")),
            )
            .child(div().flex_none().border_t_1().border_color(rule))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("剪贴板历史")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .flex_none()
                    .child(div().flex_1().child(tr("全局快捷键")))
                    .child(
                        div()
                            .id("current-shortcut")
                            .font_family("Menlo")
                            .map(|d| fonts::apply(d, cx, 0))
                            .aria_label(format!("{} {}", tr("当前快捷键"), r.shortcut_title))
                            .child(r.shortcut_title.clone()),
                    )
                    .child(button(
                        "change",
                        if r.capturing {
                            tr("取消")
                        } else {
                            tr("更改…")
                        },
                        Control::Change,
                        true,
                    ))
                    .child(button(
                        "reset",
                        tr("恢复默认"),
                        Control::Restore,
                        r.prefs.shortcut.is_some() || !r.available,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .when(
                        cx.global::<fonts::Typography>().0.0[0]
                            != workbench_services::appearance::Choice::default(),
                        |d| fonts::interface_caption(d, cx),
                    )
                    .text_color(secondary)
                    .flex()
                    .flex_col()
                    .min_h(px(42.))
                    .when_some(
                        r.shortcut_error.clone().or_else(|| r.save_error.clone()),
                        |d, e| d.child(div().text_color(rgb(0xf04545)).child(e)),
                    )
                    .child(note),
            )
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(rule)
                    .pt(px(14.))
                    .flex()
                    .child(button("config", tr("打开终端配置…"), Control::Config, true)),
            )
    }
}
#[cfg(debug_assertions)]
pub(crate) fn check(step: u32, cx: &mut App) -> bool {
    let Some(h) = cx
        .windows()
        .iter()
        .find_map(|h| h.downcast::<SettingsWindow>())
    else {
        return false;
    };
    h.update(cx,|s,w,cx|{
        let label=match step{1014=>Some(c"settings"),_=>None};
        if let Some(label)=label{crate::prepare_snapshot(w,cx);s.recorder.read(cx).engine.fixture_window(w,label)}
        match step{
            1019=>{
                for i in [2,1,0]{
                    let Some(menu)=s.language_menu(w,cx,Some(i))else{return false};
                    if menu.poll()!=Some(Some(i)){return false}
                    s.select_language(i,cx);
                    if s.recorder.read(cx).engine.language()!=i as i32{return false}
                }
                s.act(Control::Change,w,cx)
            }
            1016|1018=>s.act(Control::Change,w,cx),
            1024=>s.act(Control::Restore,w,cx),
            1026=>s.act(Control::Config,w,cx),
            _=>()
        }
        s.recorder.update(cx,|r,_|{
            match step{
                1016=>r.capturing,
                1018=>!r.capturing,
                1019=>{r.apply_key(9,false);r.shortcut_error.is_some() && r.capturing},
                1020=>{r.apply_key(0x400|12,false);r.shortcut_error.is_some()&&r.prefs.shortcut.is_none()&&r.capturing},
                1021=>{r.apply_key(0x30b,false);r.shortcut_error.is_none()&&!r.capturing},
                1023=>r.store.clipboard().is_ok_and(|p|p.shortcut==Some(0x30b)),
                1026=>r.shortcut_error.is_none(),
                1028=>{
                    if !r.store.clipboard().is_ok_and(|p|p.shortcut.is_none())||!r.available{return false}
                    eprintln!("Shortcut fixture=true invalid=true conflict=true cancel=true saved=true reset=true retry=true picker=true");
                    w.remove_window();true
                }
                _=>true,
            }
        })
    }).unwrap_or(false)
}
