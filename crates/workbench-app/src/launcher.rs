mod sheet;
use super::*;
use std::path::Path;
use tools::config::{Configuration, config_card};
use workbench_services::{
    configuration::{Commands, FILENAME, ProjectFolder, Review, validate_pair},
    modules::Suggestions,
};

pub(super) fn open(engine: Engine, fixture: Option<PathBuf>, cx: &mut App) {
    present(engine, fixture, false, cx)
}

fn has_terminal(cx: &App) -> bool {
    projects::all_windows(cx)
        .iter()
        .any(|h| !quick_terminal::hidden(h, cx))
}

pub(super) fn initial(engine: Engine, cx: &mut App) {
    if !has_terminal(cx) {
        present(engine, None, true, cx)
    }
}

fn present(engine: Engine, fixture: Option<PathBuf>, terminal_on_cancel: bool, cx: &mut App) {
    if let Some(window) = cx.windows().iter().find_map(|h| h.downcast::<Launcher>()) {
        let _ = window.update(cx, |_, w, _| w.activate_window());
        return;
    }
    let bounds = Bounds::centered(None, size(px(560.), px(311.)), cx);
    let pending = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            is_resizable: false,
            is_minimizable: false,
            titlebar: Some(TitlebarOptions {
                title: Some(crate::tr("打开项目工作区").into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |w, cx| {
            w.on_next_frame(|w, _| {
                ghostty_host::history::settings_style(w);
                ghostty_host::titles::center_launcher(w);
            });
            cx.new(|cx| Launcher::new(engine, fixture, terminal_on_cancel, w, cx))
        },
    );
    cx.spawn(async move |cx| {
        if let Err(e) = pending.await {
            log::error!("无法打开项目启动器 {e}");
            cx.update(|cx| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            });
        }
    })
    .detach()
}

#[derive(Clone, Copy)]
enum Action {
    Projects,
    Browse,
    Options(usize),
    Choose(usize),
    Generate,
    Idea,
    Resume,
    Cancel,
    Launch,
}
enum List {
    Projects(Vec<PathBuf>),
    Commands(usize),
}
struct Detection {
    folder: ProjectFolder,
    choices: [Vec<String>; 2],
    defaults: [String; 2],
    pair: [String; 2],
    source: Option<&'static str>,
    manual_start: bool,
    layout: bool,
    resume: bool,
    error: Option<String>,
}
impl Detection {
    fn launch_commands(&self, commands: &[String; 2]) -> Option<session::Startup> {
        (self.source.is_none()
            && !self.manual_start
            && self.error.is_none()
            && commands.iter().any(|c| !c.is_empty()))
        .then(|| session::Startup {
            commands: commands.clone(),
            folder: self.folder.clone(),
        })
    }

    fn read(root: &Path, store: Option<&Store>) -> std::io::Result<Self> {
        let mut d = Self {
            folder: ProjectFolder::capture(root)?,
            choices: Default::default(),
            defaults: Default::default(),
            pair: Default::default(),
            source: None,
            manual_start: false,
            layout: false,
            resume: false,
            error: None,
        };
        if let Some(store) = store {
            let saved = store.saved_browser(root)?;
            d.layout = saved
                .as_ref()
                .is_some_and(|state| !state.terminals.is_empty());
            d.resume = saved.is_some();
        }
        let (name, result) = Commands::read_with_source(root);
        match result {
            Ok(Some(c)) => {
                d.source = Some(name);
                d.pair = c.pair()
            }
            Ok(None) => {
                let all = Suggestions::scan(root);
                d.manual_start = all.manual_start;
                d.defaults = all.defaults().pair();
                d.pair = Commands::detected(root, store, &all)?.pair();
                d.choices = [all.frontend, all.backend]
            }
            Err(e) => d.error = Some(format!("{name} · {}", crate::language::workspace_error(e))),
        }
        d.folder.verify(root)?;
        Ok(d)
    }
}

pub(super) struct Launcher {
    window: WindowHandle<Launcher>,
    engine: Engine,
    focus: FocusHandle,
    store: Option<Store>,
    fixture: bool,
    terminal_on_cancel: bool,
    picker: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    directories: Vec<PathBuf>,
    root: Option<PathBuf>,
    detected: Option<Detection>,
    inputs: [Pane; 2],
    list: Option<List>,
    invalid: bool,
    idea: bool,
    review: Configuration,
    reviewing: bool,
    sheet: Option<WindowHandle<sheet::ConfigSheet>>,
    generation: u64,
    busy: bool,
    error: Option<String>,
}
impl Launcher {
    fn new(
        engine: Engine,
        fixture: Option<PathBuf>,
        terminal_on_cancel: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = || {
            let p = engine.pane(Kind::Query, w, cx);
            p.view.reserve_action::<CloseWindow>();
            p.set_query(crate::tr("打开 Shell"), Some(""));
            p
        };
        let inputs = [input(), input()];
        Pane::launcher_pair(&inputs);
        for (field, label) in inputs.iter().zip(["前端", "后端"]) {
            field.launcher_command(tr(label));
        }
        let review = Configuration::new([input(), input()]);
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |s, cx| s.may_close(cx)).unwrap_or(true)
        });
        let store = match &fixture {
            Some(path) => Some(Store::new(path.join(".git/prefs"))),
            None => projects::store(),
        };
        let testing = fixture.is_some();
        // The sheet also reads this entity. Always poll via the original
        // window, not whichever window most recently rendered the entity.
        let launcher = w.window_handle().downcast::<Launcher>().unwrap();
        cx.spawn(async move |this, cx| {
            let dirs = cx
                .background_executor()
                .spawn(async move {
                    let Some(parent) =
                        fixture.or_else(|| std::env::home_dir().map(|h| h.join("IdeaProjects")))
                    else {
                        return vec![];
                    };
                    workbench_services::modules::project_directories(&parent)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.directories = dirs;
                cx.notify()
            });
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if launcher.update(cx, |s, w, cx| s.poll(w, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            window: launcher,
            engine,
            focus,
            store,
            fixture: testing,
            terminal_on_cancel,
            picker: Default::default(),
            directories: vec![],
            root: None,
            detected: None,
            inputs,
            list: None,
            invalid: false,
            idea: false,
            review,
            reviewing: false,
            sheet: None,
            generation: 0,
            busy: false,
            error: None,
        }
    }
    // An explicit Open Project never starts a terminal on cancellation.
    // For the initial picker, keep the launcher alive until the shell exists.
    // This also covers quit-after-last-window and repeated close requests.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.busy || self.reviewing {
            return false;
        }
        if !self.terminal_on_cancel || has_terminal(cx) {
            return true;
        }
        let Some(home) = std::env::home_dir() else {
            return true;
        };
        let pending = match ordinary::configured_shell(&self.engine, home, None, cx) {
            Ok(pending) => pending,
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
                return false;
            }
        };
        self.busy = true;
        cx.notify();
        let launcher = self.window;
        cx.spawn(async move |_, cx| {
            let result = pending.await;
            let _ = launcher.update(cx, |s, w, cx| {
                s.busy = false;
                match result {
                    Ok(_) => {
                        s.terminal_on_cancel = false;
                        w.remove_window();
                    }
                    Err(error) => {
                        s.error = Some(error.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        false
    }

    fn poll(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let outside = ghostty_host::titles::launcher_outside(w);
        if self.busy {
            return;
        }
        if matches!((outside, self.reviewing), (1, true) | (2, false)) {
            self.action(Action::Cancel, w, cx);
            return;
        }
        if self.list.is_some() {
            match ghostty_host::titles::launcher_choice(w) {
                0 => {}
                -1 => {
                    self.list = None;
                    cx.notify();
                }
                i => self.action(Action::Choose((i - 1) as usize), w, cx),
            }
            return;
        }
        if self.reviewing {
            if let Some(sheet) = self.sheet {
                match sheet.update(cx, |s, w, cx| {
                    if s.finished(w) {
                        return Some(Op::Escape);
                    }
                    if !s.attached(w) {
                        return None;
                    }
                    self.review.poll(w, cx)
                }) {
                    Ok(Some(op)) => self.config_action(op, w, cx),
                    Ok(None) => {}
                    Err(error) => {
                        log::warn!("Configuration sheet closed: {error}");
                        self.config_action(Op::Escape, w, cx)
                    }
                }
            }
            return;
        }
        let fields = &self.inputs;
        let values = fields.each_ref().map(|p| p.query());
        if let [Some((a, _)), Some((b, _))] = &values {
            let invalid = validate_pair(&[a.clone(), b.clone()]).is_err();
            if self.invalid != invalid {
                self.invalid = invalid;
                cx.notify();
            }
        }
        let command = values
            .into_iter()
            .flatten()
            .map(|v| v.1)
            .find(|v| matches!(v, 2 | 3));
        if let Some(key) = command {
            self.action(
                if key == 2 {
                    Action::Launch
                } else {
                    Action::Cancel
                },
                w,
                cx,
            )
        }
    }
    fn focus_command(&self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if !self.busy
            && !self.reviewing
            && self.list.is_none()
            && self.detected.as_ref().is_some_and(|d| d.source.is_none())
        {
            self.inputs[index].view.focus_handle(cx).focus(w, cx);
            self.inputs[index].launcher_select_all();
        }
    }
    fn select(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.invalid = false;
        self.root = Some(root.clone());
        self.detected = None;
        self.error = None;
        self.list = None;
        self.generation += 1;
        let generation = self.generation;
        let store = self.store.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let root = root.canonicalize()?;
                    let data = Detection::read(&root, store.as_ref())?;
                    Ok::<_, std::io::Error>((root, data))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.generation {
                    return;
                }
                match result {
                    Ok((path, d)) => {
                        for (field, value) in s.inputs.iter().zip(&d.pair) {
                            field.set_query(crate::tr("打开 Shell"), Some(value))
                        }
                        s.root = Some(path);
                        s.detected = Some(d)
                    }
                    Err(e) => {
                        s.root = None;
                        s.error = Some(crate::language::workspace_error(e))
                    }
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn commands(&self) -> Result<[String; 2], String> {
        let pair = self.inputs.each_ref().map(|p| p.query().map(|v| v.0));
        let [Some(a), Some(b)] = pair else {
            return Err(crate::tr("请先完成输入").into());
        };
        validate_pair(&[a, b]).map_err(crate::language::workspace_error)
    }
    fn action(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.list.is_some() && !matches!(a, Action::Choose(_) | Action::Cancel) {
            return;
        }
        if self.reviewing {
            if matches!(a, Action::Cancel | Action::Launch) {
                self.config_action(
                    if matches!(a, Action::Cancel) {
                        Op::Escape
                    } else {
                        Op::Confirm
                    },
                    w,
                    cx,
                )
            }
            return;
        }
        self.error = None;
        cx.notify();
        match a {
            Action::Projects => {
                // A directory scan may finish while the native menu is open.
                // Resolve the returned tag against the list actually displayed.
                let mut paths = self.directories.clone();
                if let Some(path) = &self.root
                    && !paths.contains(path)
                {
                    paths.push(path.clone());
                }
                let mut labels = vec![tr("选择项目").to_owned()];
                labels.extend(paths.iter().map(|path| projects::name(path)));
                let index = paths
                    .iter()
                    .position(|p| Some(p) == self.root.as_ref())
                    .map_or(0, |i| i + 1);
                if ghostty_host::titles::launcher_menu_at(
                    w,
                    &labels,
                    Some(index),
                    self.picker.get(),
                ) {
                    self.list = Some(List::Projects(paths));
                }
            }
            Action::Browse => {
                self.list = None;
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    directories: true,
                    files: false,
                    multiple: false,
                    prompt: Some(crate::tr("打开项目工作区").into()),
                });
                cx.spawn(async move |this, cx| {
                    let result = prompt.await;
                    let _ = this.update(cx, |s, cx| {
                        match result {
                            Ok(Ok(Some(mut paths))) => {
                                if let Some(path) = paths.pop() {
                                    s.select(path, cx)
                                }
                            }
                            Ok(Err(e)) => s.error = Some(e.to_string()),
                            _ => {}
                        }
                        cx.notify()
                    });
                })
                .detach()
            }
            Action::Choose(i) => match self.list.take() {
                Some(List::Projects(paths)) => {
                    if i == 0 {
                        self.generation += 1;
                        self.invalid = false;
                        self.root = None;
                        self.detected = None;
                        for field in &self.inputs {
                            field.set_query(tr("打开 Shell"), Some(""));
                        }
                    } else if let Some(p) = paths.get(i - 1) {
                        self.select(p.clone(), cx)
                    }
                }
                Some(List::Commands(role)) => {
                    if let Some(d) = &self.detected {
                        let value = d.choices[role].get(i).map(String::as_str).unwrap_or("");
                        self.inputs[role].set_query(crate::tr("打开 Shell"), Some(value))
                    }
                }
                None => {}
            },
            Action::Options(role) => {
                if let Some(d) = self.detected.as_ref().filter(|d| d.source.is_none()) {
                    let mut labels = d.choices[role].clone();
                    labels.push(tr("打开 Shell").into());
                    if ghostty_host::titles::launcher_menu(w, &labels, None) {
                        self.list = Some(List::Commands(role));
                    }
                }
            }
            Action::Cancel => {
                if self.list.take().is_none() && self.may_close(cx) {
                    w.remove_window()
                }
            }
            Action::Resume => {
                if let Some(d) = &mut self.detected {
                    d.resume = !d.resume
                }
            }
            Action::Idea => self.idea = !self.idea,
            Action::Generate | Action::Launch => {
                let (Some(root), Some(d)) = (self.root.clone(), self.detected.as_ref()) else {
                    return;
                };
                let commands = match self.commands() {
                    Ok(pair) => pair,
                    Err(e) => {
                        self.error = Some(e);
                        return;
                    }
                };
                if matches!(a, Action::Generate) {
                    let preferred = std::array::from_fn(|i| {
                        if d.defaults[i] == commands[i] {
                            String::new()
                        } else {
                            commands[i].clone()
                        }
                    });
                    self.generate(root, d.folder.clone(), preferred, w, cx);
                    return;
                }
                if d.error.is_some() {
                    return;
                }
                let folder = d.folder.clone();
                let source = d.source;
                let configured = source.is_some();
                let original = d.pair.clone();
                let defaults = d.defaults.clone();
                let resume = d.resume;
                let idea = self.idea;
                let interactive = !self.fixture;
                let allow_start = interactive;
                #[cfg(debug_assertions)]
                let allow_start = allow_start
                    || (std::env::var_os("WB_STARTUP_CHECK").is_some()
                        && commands == startup_commands()
                        && root.ends_with("服务启动"));
                let start_services = if allow_start {
                    d.launch_commands(&commands)
                } else {
                    None
                };
                let engine = self.engine.clone();
                let store = self.store.clone();
                self.busy = true;
                let launcher = self.window;
                cx.spawn(async move |_, cx| {
                    let path = root.clone();
                    let prepared = cx
                        .background_executor()
                        .spawn(async move {
                            folder.verify(&path)?;
                            let (name, existing) = Commands::read_with_source(&path);
                            let existing = existing?;
                            if existing.as_ref().map(|_| name) != source
                                || existing.as_ref().map(Commands::pair)
                                    != configured.then_some(original)
                            {
                                return Err(std::io::Error::other(crate::tr(
                                    "配置已更改，请重新选择项目",
                                )));
                            }
                            folder.verify(&path)?;
                            if let Some(store) = &store
                                && !configured
                            {
                                store.save_project_commands(&path, commands, defaults)?
                            }
                            Session::open(Some(path), PathBuf::new(), store).map(|s| {
                                let mut session = s.prepare(interactive, Some(resume));
                                session.start_services = start_services;
                                session
                            })
                        })
                        .await;
                    let result = match prepared {
                        Ok(session) => {
                            // Resolve the reviewed folder before either opening it
                            // or focusing an existing project window.
                            if idea {
                                engine.file_action(&session.root, ghostty_host::FileAction::Idea);
                            }
                            projects::launch(
                                session,
                                engine.clone(),
                                if interactive {
                                    Mode::Interactive
                                } else {
                                    Mode::Secondary
                                },
                                cx,
                            )
                            .await
                        }
                        Err(e) => Err(crate::language::workspace_error(e)),
                    };
                    let _ = launcher.update(cx, |s, w, cx| {
                        s.busy = false;
                        if let Err(e) = result {
                            s.error = Some(e);
                            cx.notify();
                            return;
                        }
                        w.remove_window()
                    });
                })
                .detach()
            }
        }
    }
    fn generate(
        &mut self,
        root: PathBuf,
        folder: ProjectFolder,
        preferred: [String; 2],
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        let Some(parent) = ghostty_host::titles::parent(w) else {
            self.busy = false;
            return;
        };
        self.review.error = None;
        #[cfg(debug_assertions)]
        if self.fixture {
            eprintln!("Launcher generation queued");
        }
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    folder.verify(&root)?;
                    let mut form = Review::prepare(&root)?;
                    folder.verify(&root)?;
                    form.prefer(preferred)?;
                    Ok::<_, std::io::Error>(form)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                match result {
                    Ok(form) => {
                        s.review.review = Some(form);
                        s.reviewing = true;
                        s.show_sheet(parent, cx);
                    }
                    Err(e) => s.error = Some(crate::language::workspace_error(e)),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn config_action(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        cx.notify();
        match op {
            Op::Escape => {
                if self.review.picker.take().is_none() {
                    self.review.review = None;
                    self.reviewing = false;
                    if let Some(sheet) = self.sheet.take() {
                        cx.defer(move |cx| {
                            let _ = sheet.update(cx, |s, w, cx| s.dismiss(w, cx));
                        });
                    } else {
                        self.focus.focus(w, cx)
                    }
                }
            }
            Op::Confirm => {
                let Some(mut form) = self.review.review.clone() else {
                    return;
                };
                let Some(root) = self.root.clone() else {
                    return;
                };
                if projects::windows(cx).iter().any(|handle| {
                    handle.read(cx).is_ok_and(|s| {
                        s.session.root == root
                            && (s.tools.config_pending
                                || s.modal == Some(Modal::Configuration)
                                || s.unsaved()
                                    && s.browser
                                        .document
                                        .as_ref()
                                        .is_some_and(|d| form.uses_file(&d.path)))
                    })
                }) {
                    self.review.error =
                        Some(crate::tr("请先保存配置编辑并关闭其他配置审查窗口").into());
                    return;
                }
                for (input, url) in self.review.inputs.iter().zip(&mut form.urls) {
                    let Some((text, _)) = input.query() else {
                        return;
                    };
                    *url = text
                }
                if !form.has_additions() {
                    return;
                }
                self.busy = true;
                let launcher = self.window;
                cx.spawn(async move |_, cx| {
                    let written = cx
                        .background_executor()
                        .spawn(async move { form.write() })
                        .await;
                    let _ = launcher.update(cx, |s, w, cx| {
                        s.busy = false;
                        match written {
                            Ok(commands) => {
                                for handle in projects::windows(cx) {
                                    let _ = handle.update(cx, |view, _, cx| {
                                        if view.session.root == root {
                                            view.apply_commands(commands.clone(), cx)
                                        }
                                    });
                                }
                                if let Some(d) = &mut s.detected {
                                    d.source = Some(FILENAME);
                                    d.pair = commands.pair();
                                    d.error = None;
                                    for (field, value) in s.inputs.iter().zip(&d.pair) {
                                        field.set_query(crate::tr("打开 Shell"), Some(value))
                                    }
                                }
                                s.review.picker = None;
                                s.config_action(Op::Escape, w, cx)
                            }
                            Err(e) => s.review.error = Some(crate::language::workspace_error(e)),
                        }
                        cx.notify()
                    });
                })
                .detach()
            }
            _ => self.review.choose(op, w),
        }
    }
}
impl Render for Launcher {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = chrome::dark();
        let ink = if dark { 0xe3e3e3 } else { 0x222222 };
        let secondary = rgb(if dark { 0xa3a3a2 } else { 0x686868 });
        let control = rgb(if dark { 0x60605f } else { 0xffffff });
        let line = fonts::interface_height(cx);
        let height = (line + 4.).max(20.);
        let note = || {
            fonts::interface_caption(div(), cx)
                .line_height(px((line - 3.).max(10.)))
                .text_color(secondary)
        };
        let btn = |id, label: &'static str, primary: bool, enabled: bool, a| {
            appearance::dialog_button(id, label, primary, enabled, control, cx).when(enabled, |d| {
                d.on_click(cx.listener(move |s, _, w, cx| s.action(a, w, cx)))
            })
        };
        let panel = fonts::apply(
            div()
                .size_full()
                .flex()
                .flex_col()
                .text_size(px(13.))
                .line_height(px(line))
                .text_color(rgb(ink))
                .bg(rgb(if dark { 0x2b2b29 } else { 0xf5f5f5 })),
            cx,
            0,
        )
        .track_focus(&self.focus)
        .on_action(cx.listener(|s, _: &Escape, w, cx| s.action(Action::Cancel, w, cx)))
        .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.action(Action::Cancel, w, cx)))
        .on_action(cx.listener(|s, _: &Quit, _, cx| {
            if s.busy {
                return;
            }
            if let Some(handle) = projects::all_windows(cx).first() {
                let _ = handle.update(cx, |view, window, cx| {
                    window.activate_window();
                    view.act(Op::Quit, window, cx)
                });
            } else {
                cx.quit()
            }
        }))
        .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
            let m = e.keystroke.modifiers;
            if e.keystroke.key == "tab"
                && !m.platform
                && !m.control
                && !m.alt
                && s.focus.is_focused(w)
            {
                // Do not forward this Tab to the new NSTextView as text.
                w.prevent_default();
                cx.stop_propagation();
                s.focus_command(usize::from(m.shift), w, cx);
            } else if e.keystroke.key == "enter" && s.focus.is_focused(w) {
                s.action(Action::Launch, w, cx)
            }
        }));
        let title = self
            .root
            .as_deref()
            .map(projects::name)
            .unwrap_or(crate::tr("选择项目").into());
        // The system English picker uses one point less top inset and
        // rounds the Browse… bezel up. Custom faces keep their own metrics.
        let system_english = language::english_enabled()
            && cx.global::<fonts::Typography>().0.0[0] == Default::default();
        let picker = self.picker.clone();
        let mut form = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(20.))
            .when(system_english, |d| d.pt(px(19.)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .on_children_prepainted(move |frames, _, _| picker.set(frames.get(1).copied()))
                    .child(crate::tr("项目"))
                    .child(
                        appearance::popup(
                            div()
                                .control_id("projects")
                                .role(Role::Button)
                                .aria_label(tr("项目"))
                                .aria_value(title.clone())
                                .cursor_pointer()
                                .on_click(
                                    cx.listener(|s, _, w, cx| s.action(Action::Projects, w, cx)),
                                ),
                            title,
                            cx,
                        )
                        .bg(control),
                    )
                    .child(
                        btn("browse", tr("浏览…"), false, true, Action::Browse)
                            .when(system_english, |d| d.pr(px(9.))),
                    ),
            );
        if let Some(root) = &self.root {
            form = form.child(
                note()
                    .id("launch-path")
                    .tooltip(finder::path_help(root.display().to_string()))
                    .truncate()
                    .text_ellipsis_middle()
                    .child(root.display().to_string()),
            )
        }
        let d = self.detected.as_ref();
        let editable = d.is_some_and(|d| d.source.is_none());
        form = form.child(div().h(px(1.)).flex_none().bg(rgb(ink).opacity(0.12)));
        let label_width = [tr("前端"), tr("后端")]
            .into_iter()
            .map(ghostty_host::titles::popover::title_width)
            .fold(0.0_f32, f32::max)
            .ceil();
        let mut grid = div().flex_none().flex().flex_col().gap(px(10.));
        for (i, label) in [crate::tr("前端"), crate::tr("后端")]
            .into_iter()
            .enumerate()
        {
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(height + 1.))
                .child(
                    div()
                        .w(px(label_width))
                        .flex_none()
                        .text_right()
                        .child(label),
                );
            if editable {
                row = row.child(
                    div()
                        .id(("launch-command", i))
                        .role(Role::Group)
                        .aria_label(label)
                        .flex_1()
                        .min_w_0()
                        .h(px(height))
                        .relative()
                        .child(appearance::field_focus_ring(
                            self.inputs[i].view.focus_handle(cx),
                            3.,
                        ))
                        .child(self.inputs[i].view.clone()),
                );
            } else {
                let value = d.map(|d| d.pair[i].clone()).filter(|s| !s.is_empty());
                row = row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .px(px(3.))
                        .h(px(height))
                        .line_height(px(height))
                        .id(("launch-command", i))
                        .role(Role::TextInput)
                        .aria_label(label)
                        .aria_disabled(true)
                        .aria_value(value.clone().unwrap_or_default())
                        .aria_placeholder(tr("打开 Shell"))
                        .bg(rgb(if dark { 0x30302e } else { 0xeeeeee }))
                        .text_color(rgb(ink).opacity(if value.is_some() { 0.5 } else { 0.3 }))
                        .when(
                            cx.global::<fonts::Typography>().0.0[0] == Default::default(),
                            |d| d.font_family(ghostty_host::system_monospace()),
                        )
                        .child(value.unwrap_or_else(|| tr("打开 Shell").into())),
                );
            }
            grid = grid.child(
                row.child(
                    div()
                        .control_id(["front", "back"][i])
                        .role(Role::Button)
                        .aria_label(tr("建议命令"))
                        .aria_disabled(!editable)
                        .w(px(36.))
                        .h(px(height))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(4.))
                        .tooltip(finder::help("建议命令"))
                        .child(chrome::icon("list.bullet", ink, 13))
                        .child(chrome::icon("chevron.down", ink, 8))
                        .when(!editable, |d| d.opacity(0.35))
                        .when(editable, |d| {
                            d.cursor_pointer().on_click(
                                cx.listener(move |s, _, w, cx| s.action(Action::Options(i), w, cx)),
                            )
                        }),
                ),
            );
        }
        form = form.child(grid);
        let caption = if let Some(name) = d.and_then(|d| d.source) {
            crate::tr("在对应窗格点「启动」时，会执行 {} 中的命令。").replace("{}", name)
        } else if d.is_some_and(|d| d.manual_start) {
            crate::tr("识别出的服务可在「项目工具」中点击启动。").to_owned()
        } else {
            crate::tr("命令在项目目录中执行。留空时，可按需打开 Shell。").to_owned()
        };
        form = form.child(note().child(caption));
        for e in [
            self.invalid
                .then(|| tr("每条命令占一行，请勿输入控制字符。")),
            d.and_then(|v| v.error.as_deref()),
            self.error.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            form = form.child(
                note()
                    .text_color(rgb(if dark { 0xff453a } else { 0xff3b30 }))
                    .child(e.to_owned()),
            )
        }
        let resume = if d.is_some_and(|d| d.layout) {
            tr("恢复终端标签页和 Codex 会话")
        } else {
            tr("恢复上次 Codex 会话")
        };
        let can_generate = d.is_some() && !self.busy && !self.invalid;
        let generate = tr("生成工作区配置…");
        form = form.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(btn(
                    "generate",
                    generate,
                    false,
                    can_generate,
                    Action::Generate,
                ))
                .when(self.busy, |v| {
                    v.child(tools::task_progress(cx.reduce_motion()))
                }),
        );
        for (id, label, checked, action) in [
            (
                "idea",
                tr("同时在 IntelliJ IDEA 中打开"),
                self.idea,
                Action::Idea,
            ),
            (
                "resume",
                resume,
                d.is_some_and(|d| d.resume),
                Action::Resume,
            ),
        ] {
            form = form.child(
                div()
                    .control_id(id)
                    .role(Role::CheckBox)
                    .aria_label(label)
                    .aria_toggled(checked.into())
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .aria_disabled(self.root.is_none())
                    .child(
                        div()
                            .size(px(14.))
                            .rounded(px(3.))
                            .shadow_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if checked {
                                rgb(ghostty_host::system_accent())
                            } else {
                                control
                            })
                            .when(checked, |d| {
                                d.child(chrome::icon("checkmark", 0xffffff, 11))
                            }),
                    )
                    .child(label)
                    .when(self.root.is_none(), |d| d.opacity(0.45))
                    .when(self.root.is_some(), |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |s, _, w, cx| s.action(action, w, cx)))
                    }),
            );
        }
        let mut footer = div().flex().items_center().flex_none().gap(px(8.));
        if self.root.is_some() && d.is_none() {
            footer = footer
                .child(tools::task_progress(cx.reduce_motion()))
                .child(div().text_color(secondary).child(tr("正在检测命令…")));
        }
        footer = footer
            .h(px(height + 1.))
            .child(div().flex_1())
            .child(btn("cancel", tr("取消"), false, !self.busy, Action::Cancel))
            .child(btn(
                "launch",
                tr("打开工作区"),
                true,
                can_generate && d.is_some_and(|d| d.error.is_none()),
                Action::Launch,
            ));
        form = form.child(footer);
        panel.child(
            div()
                .on_children_prepainted(|frames, w, cx| {
                    let Some(form) = frames.first() else { return };
                    let limit = w
                        .display(cx)
                        .map(|screen| screen.visible_bounds().size.height - px(64.))
                        .unwrap_or(px(620.));
                    let height = px(form.size.height.as_f32().ceil()).min(limit);
                    let current = w.viewport_size();
                    if height > px(200.) && (height - current.height).abs() >= px(1.) {
                        w.resize(size(px(560.), height));
                    }
                })
                .id("launcher")
                .size_full()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .child(form),
        )
    }
}

#[cfg(debug_assertions)]
pub(super) fn check(step: u32, root: PathBuf, cx: &mut App) -> bool {
    let Some(h) = cx.windows().iter().find_map(|h| h.downcast::<Launcher>()) else {
        return step > 836;
    };
    // AccessKit requests the initial tree asynchronously. AppKit may not
    // schedule another display-link frame for an occluded sheet. Draw the
    // actual sheet before borrowing its owner, which the sheet render reads.
    if step == 817
        && std::env::var_os("WB_AX_CHECK").is_some()
        && let Some(sheet) = h.read(cx).ok().and_then(|s| s.sheet)
    {
        let _ = gpui::AnyWindowHandle::from(sheet).update(cx, |_, child, cx| {
            child.refresh();
            child.draw(cx).clear(cx);
        });
    }
    h.update(cx, |s, w, cx| {
        if !s.fixture {
            return false;
        }
        if matches!(step, 810 | 817) && std::env::var_os("WB_AX_CHECK").is_some() {
            let (fields, names) = if step == 810 {
                (&s.inputs, ["前端", "后端"])
            } else {
                (&s.review.inputs, ["前端本地地址", "后端本地地址"])
            };
            let [first, second] =
                std::array::from_fn(|i| fields[i].fixture_input_label(tr(names[i]), true));
            eprintln!("Launcher fields step={step} front={first} back={second}");
            let inspect = |window: &Window| {
                let tree = window.debug_a11y_tree_json().unwrap_or_default();
                let has = |s: &str| tree.contains(s);
                let valid = window.is_a11y_active()
                    && has("Button")
                    && has("CheckBox")
                    && has(tr("前端"))
                    && has(tr("后端"))
                    && (step != 810 || has(tr("项目")));
                if !valid {
                    eprintln!(
                        "Launcher tree active={} button={} checkbox={} front={} back={} bytes={}",
                        window.is_a11y_active(),
                        has("Button"),
                        has("CheckBox"),
                        has(tr("前端")),
                        has(tr("后端")),
                        tree.len()
                    );
                }
                eprintln!(
                    "Launcher AX step={step} valid={valid} english={}",
                    crate::language::english_enabled()
                );
                valid
            };
            let valid = if step == 810 {
                inspect(w)
            } else {
                s.sheet.is_some_and(|sheet| {
                    sheet
                        .update(cx, |_, child, _| inspect(child))
                        .unwrap_or(false)
                })
            };
            if !valid {
                return false;
            }
        }
        if let Some(label) = match step {
            810 => Some(c"launcher"),
            815 => Some(c"launcher-review"),
            _ => None,
        } {
            w.refresh();
            crate::prepare_snapshot(w, cx);
            s.engine.fixture_screenshot(
                if s.reviewing {
                    &s.review.inputs[0]
                } else {
                    &s.inputs[0]
                },
                label,
            );
        }
        let file = root.join("启动器/basic-workspace.json");
        match step {
            802 => {
                crate::fixture::control("projects", w, cx);
                true
            }
            803 => {
                let Some(_i) = s.directories.iter().position(|p| p.ends_with("启动器")) else {
                    return false;
                };
                if !matches!(s.list, Some(List::Projects(_))) {
                    return false;
                }
                #[cfg(debug_assertions)]
                {
                    // Simulate a background directory enumeration finishing while the menu is visible.
                    s.directories.insert(0, root.clone());
                    if !ghostty_host::titles::fixture_launcher(w, (_i + 1) as isize, 0) {
                        return false;
                    }
                    s.poll(w, cx);
                    s.directories.remove(0);
                    if s.root.as_ref() != Some(&root.join("启动器")) {
                        return false;
                    }
                    eprintln!("Launcher menu_snapshot=true");
                }
                true
            }
            807 => {
                crate::fixture::control("front", w, cx);
                true
            }
            808 => {
                if !s
                    .detected
                    .as_ref()
                    .is_some_and(|d| d.source.is_none() && !d.choices[0].is_empty())
                {
                    return false;
                }
                #[cfg(debug_assertions)]
                {
                    if !matches!(s.list, Some(List::Commands(0))) {
                        return false;
                    }
                    if !ghostty_host::titles::fixture_launcher(w, 0, -1) {
                        return false;
                    }
                    s.poll(w, cx);
                    if s.inputs[0].query().unwrap().0 != s.detected.as_ref().unwrap().choices[0][0]
                    {
                        return false;
                    }
                    s.action(Action::Projects, w, cx);
                    let selected = s
                        .directories
                        .iter()
                        .position(|p| Some(p) == s.root.as_ref())
                        .unwrap()
                        + 1;
                    if !ghostty_host::titles::fixture_launcher(w, -1, selected as isize) {
                        return false;
                    }
                    s.poll(w, cx);
                    eprintln!("Launcher native=true project=true command=true cancel=true");
                }
                s.inputs[0].set_query(crate::tr("打开 Shell"), Some("echo test > ran"));
                if s.idea || s.detected.as_ref().unwrap().resume {
                    return false;
                }
                crate::fixture::control("resume", w, cx);
                true
            }
            #[cfg(debug_assertions)]
            809 => {
                if !s.detected.as_ref().is_some_and(|d| d.resume) {
                    return false;
                }
                crate::fixture::control("idea", w, cx);
                let viewport = w.viewport_size();
                eprintln!("Launcher viewport={:?}", viewport);
                if viewport.width != px(560.) || viewport.height < px(300.) {
                    return false;
                }
                s.inputs[0].set_query(tr("打开 Shell"), Some("bad\tcommand"));
                s.poll(w, cx);
                let invalid = s.invalid;
                s.inputs[0].set_query(tr("打开 Shell"), Some("echo test > ran"));
                s.poll(w, cx);
                invalid && !s.invalid
            }
            810 => s.idea && s.detected.as_ref().is_some_and(|d| d.resume),
            811 | 819 => {
                crate::fixture::repeated_clicks("generate", None, 2, w, cx);
                true
            }
            #[cfg(debug_assertions)]
            816 => {
                for (n, checked) in [(1, 0), (0, 1)] {
                    let Some(sheet) = s.sheet else {
                        eprintln!("Missing sheet review={} error={:?}", s.reviewing, s.error);
                        return false;
                    };
                    if !sheet
                        .update(cx, |view, child, _| {
                            if !view.attached(child) || !s.review.inputs[0].fixture_attached() {
                                return false;
                            }
                            s.review.choose(Op::Task(tools::Action::Pick(0)), child);
                            ghostty_host::titles::fixture_launcher(child, n, checked)
                        })
                        .unwrap_or(false)
                    {
                        return false;
                    }
                    s.poll(w, cx);
                    let value = s.review.review.as_ref().and_then(|r| r.suggested(0));
                    if value != (n == 0).then_some("echo test > ran") {
                        return false;
                    }
                }
                eprintln!("Launcher config_menu=true cleared=true automatic=true sheet=true");
                true
            }
            817 => {
                let ok = s.reviewing
                    && s.review.review.as_ref().and_then(|r| r.suggested(0))
                        == Some("echo test > ran");
                #[cfg(debug_assertions)]
                {
                    if !ghostty_host::titles::fixture_outside(w) {
                        return false;
                    }
                    s.poll(w, cx);
                    if ok && !s.reviewing && !file.exists() {
                        eprintln!("Launcher outside=true pair=true cancelled=true");
                    }
                }
                ok && !s.reviewing && !file.exists()
            }
            824 => {
                if !s.reviewing {
                    return false;
                }
                s.sheet.is_some_and(|sheet| {
                    sheet
                        .update(cx, |v, child, cx| {
                            if !v.attached(child) {
                                return false;
                            }
                            crate::fixture::control("config-write", child, cx);
                            true
                        })
                        .unwrap_or(false)
                })
            }
            829 => {
                if s.reviewing
                    || !s
                        .detected
                        .as_ref()
                        .is_some_and(|d| d.source.is_some() && d.pair[0] == "echo test > ran")
                {
                    return false;
                }
                std::fs::write(file, r#"{"frontend":"echo other"}"#).unwrap();
                crate::fixture::control("launch", w, cx);
                true
            }
            832 => {
                let ok = s
                    .error
                    .as_ref()
                    .is_some_and(|e| e.contains(crate::tr("配置已更改，请重新选择项目")));
                if !ok {
                    eprintln!("Launcher busy={} error={:?}", s.busy, s.error);
                }
                std::fs::write(file, "{").unwrap();
                s.select(root.join("启动器"), cx);
                ok
            }
            834 => {
                if !s.detected.as_ref().is_some_and(|d| d.error.is_some()) {
                    return false;
                }
                s.action(Action::Launch, w, cx);
                if s.busy {
                    return false;
                }
                for _ in 0..6 {
                    s.select(root.join("启动器"), cx);
                    s.select(root.join("不存在"), cx);
                }
                s.select(root, cx);
                s.action(Action::Launch, w, cx);
                !s.busy && s.detected.is_none()
            }
            836 => {
                if s.root.as_ref() != Some(&root)
                    || s.error.is_some()
                    || !s
                        .detected
                        .as_ref()
                        .is_some_and(|d| d.source.is_some() && d.pair == s.commands().unwrap())
                {
                    return false;
                }
                eprintln!("Launcher invalid_blocked=true rapid_switch=true latest=true");
                crate::fixture::repeated_clicks("launch", None, 2, w, cx);
                true
            }
            _ => true,
        }
    })
    .unwrap_or(false)
}

#[cfg(debug_assertions)]
fn startup_commands() -> [String; 2] {
    [
        "echo $$ > first.pid; printf 前 >> first.out; sleep 1.2".to_owned(),
        "echo $$ > second.pid; printf 后 >> second.out; sleep 1.2".to_owned(),
    ]
}
#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn startup_probe(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let parent = &self.session.root;
        let root = parent.join("服务启动");
        let original = parent.join("原项目");
        let pair = startup_commands();
        let store = Store::new(parent.join(".git/prefs"));
        let outputs = || {
            ["first.out", "second.out"]
                .into_iter()
                .zip(["前", "后"])
                .all(|(name, want)| {
                    std::fs::read_to_string(root.join(name))
                        .as_deref()
                        .is_ok_and(|s| s == want)
                        && !original.join(name).exists()
                })
        };
        let ok = match step {
            1 => {
                std::fs::create_dir(&root).unwrap();
                open(self.engine.clone(), Some(parent.clone()), cx);
                true
            }
            8 | 16 => cx
                .windows()
                .iter()
                .find_map(|h| h.downcast::<Launcher>())
                .is_some_and(|h| {
                    h.update(cx, |_, win, cx| {
                        // Detection adds a row. Prepaint requests a native resize
                        // even if the display link is paused while occluded.
                        win.defer(cx, |win, cx| {
                            win.refresh();
                            win.draw(cx).clear(cx);
                        });
                    })
                    .is_ok()
                }),
            6 | 10 | 14 | 18 => cx
                .windows()
                .iter()
                .find_map(|h| h.downcast::<Launcher>())
                .is_some_and(|handle| {
                    handle
                        .update(cx, |s, win, cx| {
                            if !s.fixture {
                                return false;
                            }
                            if step == 6 || step == 14 {
                                if step == 14 {
                                    if s.busy
                                        || s.error.as_deref() != Some(tr("项目文件夹已不可用。"))
                                        || store.project_commands(&root).unwrap().is_some()
                                        || root.join("first.out").exists()
                                        || root.join("second.out").exists()
                                    {
                                        eprintln!(
                                            "Unexpected changed folder state busy={} error={:?}",
                                            s.busy, s.error
                                        );
                                        return false;
                                    }
                                    eprintln!(
                                        "Launcher replaced=true no_write=true no_process=true"
                                    );
                                }
                                s.select(root.clone(), cx);
                            } else {
                                if s.root.as_ref() != Some(&root)
                                    || s.detected.as_ref().is_none_or(|d| {
                                        d.source.is_some() || d.manual_start || d.error.is_some()
                                    })
                                {
                                    return false;
                                }
                                for (p, cmd) in s.inputs.iter().zip(&pair) {
                                    p.set_query(tr("打开 Shell"), Some(cmd));
                                }
                                if step == 10 {
                                    std::fs::rename(&root, &original).unwrap();
                                    std::fs::create_dir(&root).unwrap();
                                }
                                crate::fixture::repeated_clicks("launch", None, 2, win, cx);
                            }
                            true
                        })
                        .unwrap_or(false)
                }),
            27 | 43 | 48 | 55 | 58 => {
                let mut children = projects::windows(cx)
                    .into_iter()
                    .filter(|h| h.read(cx).is_ok_and(|s| s.session.root == root));
                let Some(child) = children.next() else {
                    eprintln!("Startup missing project at {step}");
                    cx.quit();
                    return;
                };
                assert!(children.next().is_none());
                child.update(cx,|s,win,cx|{
                    let ok = match step {
                        27 => s.session.start_services.is_none()
                            && !s.tools.visible
                            && s.tools.service_running(0)
                            && s.tools.service_running(1)
                            && store.project_commands(&root).unwrap()==Some(pair.clone()),
                        43 => {
                            let mut ids=std::collections::BTreeSet::new();
                            for file in ["first.pid","second.pid"] {
                                let pid = std::fs::read_to_string(root.join(file)).unwrap().trim().parse::<i32>().unwrap();
                                assert!(pid > 1 && ids.insert(pid));
                                eprintln!("M0 pid={pid}");
                            }
                            let ok=outputs() && !s.tools.busy();
                            s.reload_tools(cx);
                            ok
                        }
                        48 => {
                            let d = Detection::read(&root,Some(&store)).unwrap();
                            let ok=outputs() && d.pair==pair && !s.tools.busy();
                            s.session.start_services=d.launch_commands(&d.pair);
                            std::fs::write(root.join("basic-workspace.json"),format!(r#"{{"frontend":"{}","backend":"{}"}}"#,pair[0],pair[1])).unwrap();
                            s.reload_tools(cx);
                            ok
                        }
                        55 => {
                            let d=Detection::read(&root,Some(&store)).unwrap();
                            let ok = outputs() && !s.tools.busy() && s.session.start_services.is_none()
                              && s.notice==tr("配置已更改，请重新选择项目") && d.launch_commands(&d.pair).is_none();
                            eprintln!("Launcher startup={ok} separate={ok} once={ok} stale_blocked={ok}");
                            ok
                        }
                        _ => {win.remove_window();true}
                    };
                    if !ok {eprintln!("Startup failure {step} tools={:?} loaded={} busy={} output={} notice={:?}",s.tools.error,!s.tools.loading,s.tools.busy(),outputs(),s.notice);}
                    ok
                }).unwrap_or(false)
            }
            60 => {
                if cx.windows().len() != 1 || !outputs() {
                    return cx.quit();
                }
                w.remove_window();
                return;
            }
            _ => true,
        };
        if !ok {
            eprintln!("Startup failed step={step}");
            cx.quit()
        }
    }
}

#[cfg(debug_assertions)]
pub(super) fn cancel_probe(engine: Engine, action: String, cx: &mut App) {
    let path = PathBuf::from(std::env::var_os("WB_TEST_STATE").unwrap());
    present(engine.clone(), Some(path.clone()), true, cx);
    cx.activate(true);
    cx.spawn(async move |cx| {
        for n in 0..100 {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            if cx.update(|cx| {
                let launcher = cx.windows().iter().find_map(|h| h.downcast::<Launcher>());
                let terminals = projects::all_windows(cx);
                if n == 8 || n == 34 {
                    let Some(h) = launcher else {
                        eprintln!("Launcher cancellation unavailable step={n}");
                        cx.quit();
                        return true;
                    };
                    h.update(cx, |s, w, cx| {
                        if n == 34 {
                            assert!(!s.terminal_on_cancel);
                            s.action(Action::Cancel, w, cx);
                        } else {
                            assert!(s.terminal_on_cancel);
                            match action.as_str() {
                                "cancel-escape" => w.dispatch_action(Box::new(Escape), cx),
                                "cancel-close" => w.dispatch_action(Box::new(CloseWindow), cx),
                                "cancel-red" => {
                                    assert!(ghostty_host::titles::test_perform_close(w))
                                }
                                _ => unreachable!(),
                            }
                        }
                    })
                    .unwrap();
                }
                if n == 24 || n == 48 {
                    let ok = launcher.is_none()
                        && terminals.len() == 1
                        && terminals[0]
                            .update(cx, |s, _, _| {
                                s.mode == Mode::Ordinary
                                    && s.shells.len() == 1
                                    && s.shells[0].fixture_attached()
                            })
                            .unwrap_or(false);
                    if !ok {
                        eprintln!(
                            "Launcher cancellation failed step={n} count={} picker={}",
                            terminals.len(),
                            launcher.is_some()
                        );
                        cx.quit();
                        return true;
                    }
                    if n == 24 {
                        open(engine.clone(), Some(path.clone()), cx);
                    } else {
                        eprintln!("Launcher {action} ordinary=true explicit_unchanged=true");
                        let _ = terminals[0].update(cx, |s, w, cx| s.close_authorized(w, cx));
                        return true;
                    }
                }
                false
            }) {
                return;
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::Detection;
    #[test]
    fn configured_workspace_uses_primary_file_without_auto_start() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let primary = root.join("basic-workspace.json");
        let legacy = root.join(".ghostty-workspace.json");
        std::fs::write(&legacy, r#"{"backend":"legacy"}"#).unwrap();
        let d = Detection::read(&root, None).unwrap();
        assert_eq!(d.source, Some(".ghostty-workspace.json"));
        assert!(d.launch_commands(&d.pair).is_none());
        std::fs::write(&primary, r#"{"frontend":"primary"}"#).unwrap();
        let d = Detection::read(&root, None).unwrap();
        assert_eq!(d.source, Some("basic-workspace.json"));
        assert_eq!(d.pair, ["primary", ""]);
        assert!(d.launch_commands(&d.pair).is_none());
        std::fs::write(primary, "{").unwrap();
        let d = Detection::read(&root, None).unwrap();
        assert!(
            d.error
                .as_deref()
                .unwrap()
                .starts_with("basic-workspace.json")
        );
        assert!(d.launch_commands(&d.pair).is_none());
    }

    #[test]
    fn picker_uses_saved_state_and_keeps_explicit_empty_commands() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let store = super::Store::new(root.join(".prefs"));
        store.record(&root).unwrap();
        assert!(!Detection::read(&root, Some(&store)).unwrap().resume);
        store.save_browser(&root, Default::default()).unwrap();
        store.forget(&root).unwrap();
        std::fs::write(
            root.join("package.json"),
            r#"{"devDependencies":{"vite":"*"},"scripts":{"dev":"vite"}}"#,
        )
        .unwrap();
        let d = Detection::read(&root, Some(&store)).unwrap();
        assert!(d.resume && !d.layout && d.pair[0] == "npm run dev");
        store
            .save_project_commands(&root, Default::default(), d.defaults)
            .unwrap();
        let d = Detection::read(&root, Some(&store)).unwrap();
        assert_eq!(d.pair, ["", ""]);
        assert!(d.launch_commands(&d.pair).is_none());
    }
    #[test]
    fn generic_node_script_is_not_a_frontend() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let package = root.join("package.json");
        std::fs::write(&package, r#"{"scripts":{"dev":"echo hello"}}"#).unwrap();
        let d = Detection::read(&root, None).unwrap();
        assert!(d.choices[0].is_empty());
        assert_eq!(d.choices[1], ["npm run dev"]);
        assert!(d.launch_commands(&d.pair).is_none());
        std::fs::write(
            package,
            r#"{"devDependencies":{"vite":"*"},"scripts":{"dev":"vite"}}"#,
        )
        .unwrap();
        let d = Detection::read(&root, None).unwrap();
        assert_eq!(d.choices[0], ["npm run dev"]);
        assert!(d.choices[1].is_empty());
        assert_eq!(
            d.launch_commands(&d.pair).map(|s| s.commands),
            Some(d.pair.clone())
        );
        assert!(d.launch_commands(&Default::default()).is_none());
        std::fs::write(
            root.join("basic-workspace.json"),
            r#"{"frontend":"npm run dev"}"#,
        )
        .unwrap();
        let d = Detection::read(&root, None).unwrap();
        assert!(d.source.is_some() && d.launch_commands(&d.pair).is_none());
    }
}
