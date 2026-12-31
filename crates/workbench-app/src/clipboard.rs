//! One app-wide recorder. Only the main thread touches NSPasteboard. The
//! worker serializes capture, preference writes, clear and preview reads.
use super::*;
pub(super) mod settings;
pub(super) mod thumbnail;
use ghostty_host::{
    history::{self, Board},
    titles::{self, ClosePrompt},
};
use std::{
    io,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    time::Instant,
};
use thumbnail::{Decoded, Thumbnail};
use workbench_services::clipboard::{Capture, Entry, History, Kind as Clip, Payload, Preferences};
use workbench_services::clipboard::{DEFAULT_SHORTCUT, valid_shortcut};

enum Request {
    Load,
    Save(Preferences),
    Push(Capture),
    Preview(i64),
    Copy(i64),
    Clear,
}
#[derive(Clone, Copy, PartialEq)]
enum Pending {
    Save,
    Load,
    Push,
    Preview(i64),
    Copy,
    Clear,
}
impl Request {
    fn pending(&self) -> Pending {
        match self {
            Self::Save(_) => Pending::Save,
            Self::Load => Pending::Load,
            Self::Push(_) => Pending::Push,
            Self::Preview(id) => Pending::Preview(*id),
            Self::Copy(_) => Pending::Copy,
            Self::Clear => Pending::Clear,
        }
    }
}
type Response = (Pending, io::Result<Reply>);
enum Reply {
    Saved,
    Entries(Vec<Entry>),
    Preview(i64, Preview<Decoded>),
    Copy(Payload),
    Cleared,
}
enum Preview<I = Entity<Thumbnail>> {
    Image(I),
    Text(String),
}
fn worker(
    store: Store,
    commands: Receiver<Request>,
    results: Sender<Response>,
    renderer: SvgRenderer,
) {
    let mut db = None;
    for cmd in commands {
        let pending = cmd.pending();
        let response = (|| -> io::Result<Reply> {
            if let Request::Save(prefs) = cmd {
                store.save_clipboard(prefs)?;
                return Ok(Reply::Saved);
            }
            if db.is_none() {
                db = Some(History::open(&store)?);
            }
            let db = db.as_mut().unwrap();
            match cmd {
                Request::Load => Ok(Reply::Entries(db.list()?)),
                Request::Push(payload) => {
                    db.record(payload, language::english_enabled())?;
                    Ok(Reply::Entries(db.list()?))
                }
                Request::Clear => {
                    db.clear()?;
                    Ok(Reply::Cleared)
                }
                Request::Preview(id) => {
                    let p = db.read(id)?;
                    let preview = match p.kind {
                        Clip::Png | Clip::Tiff => Decoded::decode(&p.data, renderer.clone())
                            .map(Preview::Image)
                            .unwrap_or_else(|| Preview::Text(tr("无法预览图片").into())),
                        _ => Preview::Text(p.preview()?),
                    };
                    Ok(Reply::Preview(id, preview))
                }
                Request::Copy(id) => Ok(Reply::Copy(db.read(id)?)),
                Request::Save(_) => unreachable!(),
            }
        })();
        if results.send((pending, response)).is_err() {
            break;
        }
    }
}
struct Recorder {
    store: Store,
    hotkey: history::HotKey,
    secure: bool,
    available: bool,
    shortcut_title: String,
    capturing: bool,
    shortcut_error: Option<String>,
    save_error: Option<String>,
    engine: Engine,
    board: Option<Board>,
    prefs: Preferences,
    entries: Vec<Entry>,
    selected: Option<i64>,
    preview: Option<Preview>,
    preview_pending: bool,
    message: Option<String>,
    send: Sender<Request>,
    receive: Receiver<Response>,
    version: Option<isize>,
    next: Instant,
    showing: bool,
    clearing: bool,
    copying: bool,
    writing: bool,
}
struct Shared(Entity<Recorder>);
impl Global for Shared {}
pub(super) fn install(engine: Engine, store: Store, cx: &mut App) {
    let prefs = store.clipboard();
    let message = prefs.as_ref().err().map(ToString::to_string);
    let prefs = prefs.unwrap_or(Preferences {
        recording: Some(false),
        pinned: false,
        shortcut: None,
    });
    let board = (prefs.recording == Some(true)).then(|| engine.history_board());
    let version = board.as_ref().map(Board::version);
    let (send, commands) = mpsc::channel();
    let (results, receive) = mpsc::channel();
    let storage = store.clone();
    let renderer = cx.svg_renderer();
    std::thread::spawn(move || worker(storage, commands, results, renderer));
    let hotkey = engine.history_key();
    let combo = prefs
        .shortcut
        .filter(|&c| valid_shortcut(c))
        .unwrap_or(DEFAULT_SHORTCUT);
    let available = hotkey.register(combo);
    let shortcut_title = hotkey.name(combo);
    let recorder = cx.new(|cx| {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if this.update(cx, |s: &mut Recorder, cx| s.poll(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Recorder {
            secure: ghostty_host::secure::selected(),
            hotkey,
            available,
            shortcut_title,
            capturing: false,
            shortcut_error: None,
            save_error: None,
            store,
            engine,
            board,
            prefs,
            entries: vec![],
            selected: None,
            preview: None,
            preview_pending: false,
            message,
            send,
            receive,
            version,
            next: Instant::now(),
            showing: false,
            clearing: false,
            copying: false,
            writing: false,
        }
    });
    cx.set_global(Shared(recorder));
    cx.on_action(|_: &menu::Settings, cx| settings::open(cx));
    cx.on_action(|_: &menu::ClipboardHistory, cx| open(cx));
}
impl Recorder {
    fn request(&mut self, r: Request) {
        if let Err(e) = self.send.send(r) {
            self.settled(e.0.pending());
            self.message = Some(tr("剪贴板历史服务已停止").into());
        }
    }
    fn settled(&mut self, pending: Pending) {
        match pending {
            Pending::Push => self.writing = false,
            Pending::Clear => self.clearing = false,
            Pending::Copy => self.copying = false,
            Pending::Preview(_) => self.preview_pending = false,
            _ => (),
        }
    }
    fn select(&mut self, id: Option<i64>) {
        self.selected = id;
        self.preview = None;
        if let Some(e) = self.entries.iter().find(|e| Some(e.id) == id) {
            if e.kind == Clip::Unavailable {
                self.preview = Some(Preview::Text(e.label.clone()));
            } else if self.showing && !self.preview_pending {
                self.preview_pending = true;
                self.request(Request::Preview(e.id));
            }
        }
    }
    fn record(&mut self, enabled: bool) {
        self.prefs.recording = Some(enabled);
        self.next = Instant::now();
        self.request(Request::Save(self.prefs));
    }
    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.secure != ghostty_host::secure::selected() {
            self.secure = !self.secure;
            cx.defer(menu::refresh);
        }
        if self.hotkey.pending() {
            cx.defer(open);
        }
        if self.capturing
            && let Some(combo) = self.hotkey.take()
        {
            self.apply_key(combo, false);
            cx.notify();
        }
        while let Ok((pending, reply)) = self.receive.try_recv() {
            self.settled(pending);
            if matches!(pending,Pending::Preview(id) if self.selected!=Some(id)||!self.showing||self.clearing)
            {
                if self.showing && !self.clearing && self.preview.is_none() {
                    self.select(self.selected);
                }
                continue;
            }
            match reply {
                Ok(Reply::Saved) => self.save_error = None,
                Ok(Reply::Entries(entries)) => {
                    let follow = self.selected == self.entries.first().map(|e| e.id)
                        || !entries.iter().any(|e| Some(e.id) == self.selected);
                    self.entries = entries;
                    if follow {
                        self.select(self.entries.first().map(|v| v.id));
                    } else if self.preview.is_none() {
                        self.select(self.selected);
                    }
                }
                Ok(Reply::Preview(id, content)) => {
                    if self.showing && self.selected == Some(id) {
                        self.preview = Some(match content {
                            Preview::Image(decoded) => Preview::Image(decoded.attach(cx)),
                            Preview::Text(text) => Preview::Text(text),
                        });
                    }
                }
                Ok(Reply::Copy(payload)) => {
                    if !self.clearing {
                        let ok = self.board.as_ref().is_some_and(|v| v.write(&payload));
                        self.message = Some(
                            if ok {
                                tr("已复制")
                            } else {
                                tr("无法写入剪贴板。")
                            }
                            .into(),
                        );
                    }
                }
                Ok(Reply::Cleared) => {
                    self.entries.clear();
                    self.select(None);
                    self.message = None;
                }
                Err(e) if pending == Pending::Save => {
                    self.save_error = Some(format!("{} {e}", tr("偏好设置未保存")));
                }
                Err(e) => {
                    self.message = Some(e.to_string());
                }
            }
            cx.notify();
        }
        if self.clearing
            || self.writing
            || self.prefs.recording != Some(true)
            || Instant::now() < self.next
        {
            return;
        }
        self.next = Instant::now() + Duration::from_millis(500);
        let Some(board) = &self.board else {
            return;
        };
        let version = board.version();
        if self.version == Some(version) {
            return;
        }
        let payload = board.capture(version);
        if version != board.version() {
            return;
        }
        self.version = Some(version);
        if let Some(payload) = payload {
            self.writing = true;
            self.request(Request::Push(payload));
        }
    }
}
pub(super) fn open(cx: &mut App) {
    let Some(Shared(recorder)) = cx.try_global::<Shared>() else {
        return;
    };
    let recorder = recorder.clone();
    if let Some(h) = cx.windows().iter().find_map(|h| h.downcast::<Panel>()) {
        let _ = h.update(cx, |_, w, _| {
            if history::toggle(w) {
                w.remove_window();
            }
        });
        return;
    }
    let bounds = Bounds::centered(None, size(px(480.), px(450.)), cx);
    let pending = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(365.), px(330.))),
            kind: WindowKind::PopUp,
            is_minimizable: false,
            show: false,
            focus: false,
            titlebar: Some(TitlebarOptions {
                title: Some(tr("剪贴板历史").into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |w, cx| cx.new(|cx| Panel::new(recorder, w, cx)),
    );
    cx.spawn(async move |_| {
        if let Err(e) = pending.await {
            log::error!("无法打开剪贴板历史 {e}")
        }
    })
    .detach()
}
struct Panel {
    recorder: Entity<Recorder>,
    text: Pane,
    confirm: bool,
    focus: FocusHandle,
}
#[derive(Clone, Copy)]
enum Action {
    Record,
    Pin,
    Copy,
    Select(i64),
    Ask,
}
impl Panel {
    fn new(recorder: Entity<Recorder>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let text = recorder.read(cx).engine.clone().pane(Kind::Query, w, cx);
        text.view.reserve_action::<CloseWindow>();
        text.view.reserve_action::<Escape>();
        cx.observe(&recorder, |_, _, cx| cx.notify()).detach();
        cx.on_release(|s, cx| {
            s.recorder.update(cx, |r, _| {
                r.showing = false;
                r.select(None);
            })
        })
        .detach();
        recorder.update(cx, |r, _| {
            r.showing = true;
            if r.board.is_none() {
                r.board = Some(r.engine.history_board());
            }
            if r.prefs.recording.is_none() {
                r.record(true);
            }
            r.request(Request::Load);
        });
        let pinned = recorder.read(cx).prefs.pinned;
        history::pin(w, pinned, true);
        Self {
            recorder,
            text,
            confirm: false,
            focus,
        }
    }
    fn ask_clear(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let r = self.recorder.read(cx);
        if self.confirm || r.clearing || r.entries.is_empty() {
            return;
        }
        if !titles::begin_destructive_prompt(
            w,
            [
                tr("清空剪贴板历史？"),
                tr("删除这台 Mac 上保存的所有剪贴板记录。"),
                tr("取消"),
                tr("清空历史"),
            ],
        ) {
            return;
        }
        self.confirm = true;
        cx.spawn_in(w, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(32))
                    .await;
                if this
                    .update_in(cx, |s, w, cx| {
                        if !s.confirm {
                            return true;
                        }
                        let Some(accepted) = titles::close_prompt(w, ClosePrompt::Poll) else {
                            return false;
                        };
                        titles::close_prompt(w, ClosePrompt::Clear);
                        s.confirm = false;
                        if accepted {
                            s.recorder.update(cx, |r, cx| {
                                r.clearing = true;
                                // Do not record the current system contents again after clearing.
                                r.version = r.board.as_ref().map(Board::version);
                                r.request(Request::Clear);
                                cx.notify();
                            });
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(true)
                {
                    break;
                }
            }
        })
        .detach();
    }
    fn act(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.confirm {
            return;
        }
        if matches!(a, Action::Ask) {
            self.ask_clear(w, cx);
            return;
        }
        self.recorder.update(cx, |r, cx| {
            if r.clearing {
                return;
            }
            r.message = None;
            match a {
                Action::Select(id) => r.select(Some(id)),
                Action::Record => r.record(r.prefs.recording != Some(true)),
                Action::Pin => {
                    r.prefs.pinned = !r.prefs.pinned;
                    history::pin(w, r.prefs.pinned, false);
                    r.request(Request::Save(r.prefs));
                }
                Action::Copy => {
                    if !r.copying
                        && let Some(id) = r.selected
                    {
                        r.copying = true;
                        r.request(Request::Copy(id));
                    }
                }
                Action::Ask => unreachable!(),
            }
            cx.notify();
        });
        cx.notify();
    }
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [background, ink, secondary, separator, accent, _] = history::panel_colors(w).map(rgba);
        self.text.view.set_background(background, cx);
        let r = self.recorder.read(cx);
        let recording = r.prefs.recording == Some(true);
        let pin = r.prefs.pinned;
        let button = |id: &'static str, a: Action, enabled: bool| {
            div()
                .id(id)
                .flex_none()
                .role(Role::Button)
                .opacity(if enabled { 1. } else { 0.38 })
                .when(enabled, |d| {
                    d.active(|d| d.opacity(0.55))
                        .on_click(cx.listener(move |s, _, w, cx| s.act(a, w, cx)))
                })
        };
        let mut panel = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(background)
            .text_color(ink)
            .font_family("Menlo")
            .text_size(px(12.))
            .map(|d| fonts::apply(d, cx, 0))
            .track_focus(&self.focus)
            .on_action(cx.listener(|s, _: &Escape, w, cx| {
                if !s.confirm {
                    w.disable_focus(cx);
                    w.remove_window();
                }
            }))
            .on_action(cx.listener(|s, _: &CloseWindow, w, cx| {
                if !s.confirm {
                    w.disable_focus(cx);
                    w.remove_window();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap(px(12.))
                    .p(px(10.))
                    .border_b_1()
                    .border_color(separator)
                    .child(div().flex_1().text_color(secondary).child(
                        if language::english_enabled() {
                            format!("Recent {}/100", r.entries.len())
                        } else {
                            format!("最近 {}/100 条", r.entries.len())
                        },
                    ))
                    .child(
                        button("record", Action::Record, !r.clearing)
                            .tooltip(finder::path_help(
                                if recording {
                                    tr("暂停记录剪贴板历史")
                                } else {
                                    tr("记录新的剪贴板内容")
                                }
                                .into(),
                            ))
                            .child(if recording {
                                tr("暂停")
                            } else {
                                tr("记录")
                            }),
                    )
                    .child(
                        button("pin", Action::Pin, !r.clearing)
                            .aria_label(if pin {
                                tr("取消置顶")
                            } else {
                                tr("置顶窗口")
                            })
                            .tooltip(finder::path_help(
                                if pin {
                                    tr("取消窗口置顶")
                                } else {
                                    tr("保持窗口置顶")
                                }
                                .into(),
                            ))
                            .child(chrome::icon(
                                if pin { "pin.fill" } else { "pin" },
                                if pin {
                                    u32::from(accent) >> 8
                                } else {
                                    u32::from(ink) >> 8
                                },
                                12,
                            )),
                    )
                    .child(
                        button("clear", Action::Ask, !r.entries.is_empty() && !r.clearing)
                            .child(tr("清空历史…")),
                    ),
            );
        if r.entries.is_empty() {
            panel = panel.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(secondary)
                    .child(if recording {
                        tr("复制内容后，这里会显示剪贴板历史。")
                    } else {
                        tr("已暂停记录。")
                    }),
            );
        } else {
            let mut list = div()
                .id("history")
                .flex_1()
                .min_h(px(120.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .p(px(5.))
                .overflow_y_scroll();
            for entry in &r.entries {
                let id = entry.id;
                let icon = match entry.kind {
                    Clip::Text => "text.alignleft",
                    Clip::Files => "doc",
                    Clip::Png | Clip::Tiff => "photo",
                    Clip::Unavailable => "ellipsis.circle",
                };
                let time = history::time_label(entry.timestamp);
                list = list.child(
                    div()
                        .id(("clip", id as usize))
                        .role(Role::Button)
                        .aria_selected(r.selected == Some(id))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(7.))
                        .px(px(7.))
                        .py(px(6.))
                        .when(r.selected == Some(id), |d| d.bg(accent.opacity(0.16)))
                        .child(
                            chrome::icon(icon, u32::from(secondary) >> 8, 12).opacity(secondary.a),
                        )
                        .child(div().flex_1().truncate().child(entry.label.clone()))
                        .child(fonts::caption(div(), cx).text_color(secondary).child(time))
                        .on_click(cx.listener(move |s, _, w, cx| s.act(Action::Select(id), w, cx))),
                );
            }
            let preview = div()
                .h(px(160.))
                .flex_none()
                .p(px(8.))
                .border_t_1()
                .border_color(separator);
            panel = panel.child(list).child(match &r.preview {
                Some(Preview::Image(image)) => preview.flex().justify_center().child(
                    img(image.read(cx).pixels())
                        .size_full()
                        .max_w(px(420.))
                        .max_h(px(160.))
                        .object_fit(ObjectFit::Contain),
                ),
                Some(Preview::Text(value)) => {
                    let unavailable = r
                        .entries
                        .iter()
                        .any(|e| Some(e.id) == r.selected && e.kind == Clip::Unavailable);
                    self.text.clipboard_preview(value, unavailable);
                    preview.child(self.text.view.clone())
                }
                None => preview.child(if r.message.is_none() {
                    tr("正在读取…")
                } else {
                    tr("无法读取记录")
                }),
            });
        }
        let copy = !r.copying
            && !r.clearing
            && r.entries
                .iter()
                .any(|e| e.kind != Clip::Unavailable && Some(e.id) == r.selected);
        let message = r.save_error.as_ref().or(r.message.as_ref());
        let status = message.cloned().unwrap_or_else(|| {
            if r.available {
                r.shortcut_title.clone()
            } else {
                tr("全局快捷键不可用").into()
            }
        });
        panel.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .p(px(10.))
                .border_t_1()
                .border_color(separator)
                .flex_none()
                .child(
                    div()
                        .id("history-status")
                        .flex_1()
                        .truncate()
                        .text_color(secondary)
                        .when_some(message, |d, v| d.tooltip(finder::path_help(v.clone())))
                        .child(status),
                )
                .child(button("copy", Action::Copy, copy).child(tr("重新复制"))),
        )
    }
}

#[cfg(debug_assertions)]
pub(super) fn check(step: u32, cx: &mut App) -> bool {
    #[cfg(debug_assertions)]
    {
        check_panel(step, cx)
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = (step, cx);
        false
    }
}

#[cfg(debug_assertions)]
fn check_panel(step: u32, cx: &mut App) -> bool {
    let Some(h) = cx.windows().iter().find_map(|h| h.downcast::<Panel>()) else {
        return step > 1004;
    };
    h.update(cx,|s,w,cx|{
        if let Some(label)=match step{
            963=>Some(c"clipboard"),
            989=>Some(c"clipboard-confirm"),
            _=>None,
        }{
            w.refresh();
            crate::prepare_snapshot(w,cx);
            s.recorder.read(cx).engine.fixture_window(w,label);
        }
        let r=s.recorder.read(cx);
        let Some(b)=r.board.as_ref()else{return false;};
        let text=||Payload{kind:Clip::Text,data:"临时内容 😀\n第二行".as_bytes().to_vec()};
        match step{
            953=>{
                if !history::fixture_panel(w,false){return false;}
                if !(0..3).all(|i|b.sensitive_fixture(i)&&b.get(b.version()).is_none()){return false;}
                let paths=Payload{kind:Clip::Files,data:r#"["/tmp/文件 A","/tmp/文档 B"]"#.as_bytes().to_vec()};
                if !b.write(&paths)||b.get(b.version()).and_then(|p|p.files().ok()).is_none_or(|p|p.len()!=2){return false;}
                let png=Payload{kind:Clip::Png,data:ghostty_host::symbol("doc",0x64cfbd,12).unwrap()};
                if !b.write(&png)||b.get(b.version()).and_then(|p|history::thumbnail(&p.data)).is_none(){return false;}
                b.write(&text())
            }
            961=>{
                let ok=r.entries.len()==1&&matches!(&r.preview,Some(Preview::Text(t)) if t.contains("第二行"));
                s.act(Action::Pin,w,cx);
                s.act(Action::Record,w,cx);
                // Mount the native preview also in runs without screenshots.
                crate::request_fixture_frame(w,cx);
                ok
            }
            964=>{
                if !s.text.fixture_attached(){crate::request_fixture_frame(w,cx);}
                true
            }
            965=>history::fixture_panel(w,true)&&s.text.fixture_label_copy("临时内容 😀\n第二行")&&r.prefs.pinned&&r.prefs.recording==Some(false)&&b.write(&Payload{kind:Clip::Text,data:b"paused".to_vec()}),
            974=>{
                let ok=r.entries.len()==1;
                s.act(Action::Copy,w,cx);ok
            }
            980=>{
                let ok=b.get(b.version()).is_some_and(|p|p.data==text().data);
                s.act(Action::Ask,w,cx);
                ok&&s.confirm
            }
            983=>s.confirm && titles::fixture_clipboard_clear(w,false),
            986=>{
                let ok=!r.entries.is_empty()&&!s.confirm;s.act(Action::Ask,w,cx);w.refresh();ok&&s.confirm
            }
            991=>s.confirm && titles::fixture_clipboard_clear(w,true),
            997=>{
                let ok=r.entries.is_empty()&&!r.clearing&&b.get(b.version()).is_some_and(|p|p.data==text().data);
                s.act(Action::Record,w,cx);
                ok
            }
            1004=>{
                if r.entries.is_empty()&&r.prefs.recording==Some(true){
                    eprintln!("Clipboard private=true sensitive=true files=true image=true pause=true pin=true copy=true cancel=true clear=true panel=true selectable=true sheet=true");
                }
                w.remove_window();true
            }
            _=>true
        }
    }).unwrap_or(false)
}
#[cfg(debug_assertions)]
pub(super) fn finish_test(cx: &mut App) {
    cx.remove_global::<Shared>();
}
