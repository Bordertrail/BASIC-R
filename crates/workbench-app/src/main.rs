mod language;
use language::tr;
mod about;
mod activity;
mod commands;
use commands::Op;
mod appearance;
mod basket;
mod browser;
mod chrome;
mod clipboard;
mod codex;
mod config_errors;
mod context_menu;
mod editing;
mod file_menu;
mod find_bar;
#[cfg(debug_assertions)]
mod find_bar_probe;
mod view;
use finder::NativeHelp;
mod finder;
#[cfg(debug_assertions)]
mod fixture;

// Keep production control identities identical to the ones used in a window
// regression, without exposing any input driver in Release builds.
trait NamedControl {
    fn control_id(self, id: &'static str) -> gpui::Stateful<Div>;
    fn control_row(self, id: &'static str, row: usize) -> gpui::Stateful<Div>;
}
impl NamedControl for Div {
    fn control_id(self, id: &'static str) -> gpui::Stateful<Div> {
        #[cfg(debug_assertions)]
        let view = self.on_children_prepainted(move |frames, w, _| {
            crate::fixture::measure(id, &frames, w);
        });
        #[cfg(not(debug_assertions))]
        let view = self;
        view.id(id)
    }
    fn control_row(self, id: &'static str, row: usize) -> gpui::Stateful<Div> {
        #[cfg(debug_assertions)]
        let view = self.on_children_prepainted(move |frames, w, _| {
            crate::fixture::measure_row(id, Some(row), &frames, w)
        });
        #[cfg(not(debug_assertions))]
        let view = self;
        view.id((id, row))
    }
}
mod key_badge;
mod readonly;
#[cfg(debug_assertions)]
mod scheme_probe;
mod selectable;
mod sheet;
#[cfg(debug_assertions)]
mod surface_probe;
mod terminal_cli;
mod terminal_clip;
use ghostty_host::SourceFind;
mod fonts;
mod git;
mod launch_request;
mod launcher;
mod lifecycle;
mod menu;
mod theme;
use editing::{Editor, Intent};
mod documents;
mod ordinary;
mod page_close;
mod page_overview;
mod palette;
mod projects;
mod quick_terminal;
mod relocate;
mod scripting;
mod session;
mod splits;
mod updates;
use splits::Deck;
mod symbols;
mod terminals;
mod tools;
use ghostty_host::{Engine, Kind, Launch, Pane};
use gpui::{actions, prelude::*, *};
use session::Session;
use std::{path::PathBuf, time::Duration};
use workbench_core::{BODY_X, Drag, GAP, Layout, RADIUS, RAIL};
use workbench_services::workspace::{Store, ViewState};

actions!(
    workbench,
    [
        Find,
        NextMatch,
        PreviousMatch,
        Escape,
        Quit,
        First,
        Second,
        Info,
        ToggleFull,
        ShowFiles,
        ShowGit,
        SaveDocument,
        CloseWindow
    ]
);
const BG: u32 = 0x14161b;
const PANEL: u32 = 0x1e2128;
const DIM: u32 = 0xa1aabb;
const INK: u32 = 0xe1e5ef;
const MINT: u32 = 0x78dcbb;
const FILES: [(&str, &str); 3] = [
    (
        "welcome.html",
        include_str!("../../../resources/welcome.html"),
    ),
    ("checks.txt", include_str!("../../../resources/checks.txt")),
    (
        "terminal.conf",
        include_str!("../../../resources/terminal.conf"),
    ),
];

#[derive(PartialEq)]
enum Modal {
    TerminalClipboard,
    Palette,
    Appearance,
    Background,
    Fonts,
    FileColors,
    Round,
    Quick,
    Configuration,
    Returning,
    FileHistory,
    Remotes,
    Sync,
    Conflict,
    Abort(&'static str, u64),
    Branch(bool),
    Ref(git::RefOp),
    Switch,
    GitPages,
    Stash,
    Revision(
        git::RevisionAction,
        Box<workbench_services::git::Revision>,
        u64,
    ),
    Amend,
    Restore(std::sync::Arc<workbench_services::git::RestoreReview>),
    CodexMenu,
    Basket,
    CloseGroup {
        all: bool,
        ids: Vec<WindowId>,
        running: Vec<(WindowId, projects::quit::Activity)>,
    },
    GitSave(std::sync::Arc<git::Draft>),
    Moving,
    ReviewTab(Vec<WindowId>),
    NativeTabs(page_close::Scope, Vec<WindowId>, WindowId),
    CloseSplit(FocusHandle),
    ClosePages(page_close::Plan),
    CloseTerminal(usize, Vec<WindowId>),
    UpdateLinks,
    FilePrompt(PathBuf, bool, file_menu::Action),
    CodexNote(usize),
    FileBusy,
    Finder,
    Symbols,
    Review,
    Unsaved,
    Close,
    Projects,
    Draft,
    Info,
    Quit,
}

#[derive(PartialEq, Clone, Copy)]
enum Mode {
    Ordinary,
    Interactive,
    Smoke,
    Stress,
    Ime,
    CliTest,
    Bulk,
    HandsOn,
    Files,
    RestoreFiles,
    EditTest,
    Windows,
    RestoreWindows,
    Secondary,
}
struct Workbench {
    transparency: Option<(u64, bool)>,
    engine: Engine,
    mode: Mode,
    shells: Vec<Deck>,
    pages: chrome::Pages,
    terminals: terminals::Terminals,
    cli: Option<PathBuf>,
    verified: bool,
    draft: String,
    draft_target: Option<(ghostty_host::DraftTarget, String)>,
    #[cfg(debug_assertions)]
    cli_probe_target: Option<ghostty_host::DraftTarget>,
    notice: String,
    source: Pane,
    host_window: WindowHandle<Workbench>,
    web: Option<Pane>,
    search: Pane,
    file: usize,
    preview: bool,
    active: usize,
    search_terminal: Option<bool>,
    find_bar: find_bar::FindBar,
    split_finds: Vec<find_bar::SplitFind>,
    parked_document: Option<find_bar::SplitFind>,
    clip: Option<terminal_clip::Review>,
    badges: key_badge::Badges,
    readonly_info: Option<FocusHandle>,
    readonly: readonly::Popup,
    modal: Option<Modal>,
    quitting: Option<projects::quit::Request>,
    resume_quit: Option<(std::time::Instant, Op)>,
    search_origin: Option<FocusHandle>,
    previous: Option<FocusHandle>,
    modal_focus: FocusHandle,
    layout: Layout,
    drag: Option<(Drag, chrome::DragStart)>,
    inspector_drag: Option<ghostty_host::inspector::Layout>,
    top_hidden: bool,
    #[cfg(debug_assertions)]
    expanded_rows: u32,
    #[cfg(debug_assertions)]
    initial_rows: u32,
    metrics: [u32; 4],
    exited: bool,
    session: Session,
    projects: Vec<projects::Choice>,
    browser: browser::Browser,
    editor: Editor,
    env_filter: Pane,
    palette: palette::Palette,
    syntax: symbols::Highlight,
    background: theme::Sheet,
    fonts: fonts::Preferences,
    settings: appearance::Settings,
    round: git::Round,
    quick: git::Quick,
    git: git::Git,
    tools: tools::Tools,
    file_git: git::FileTools,
    sync: git::Sync,
    conflict: git::ConflictSheet,
    basket: basket::Basket,
    finder: finder::Finder,
    files: file_menu::Actions,
    git_list_focus: FocusHandle,
    tree_focus: FocusHandle,
    filter: Pane,
}
impl Workbench {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        session: Session,
        engine: Engine,
        mode: Mode,
        initial: Option<ordinary::Initial>,
    ) -> Self {
        Self::create(window, cx, session, engine, mode, initial, None)
    }

    fn create(
        window: &mut Window,
        cx: &mut Context<Self>,
        session: Session,
        engine: Engine,
        mode: Mode,
        initial: Option<ordinary::Initial>,
        owner: Option<WindowHandle<Self>>,
    ) -> Self {
        #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
        Self::measure_startup(window, cx);
        let smoke = cfg!(debug_assertions) && !matches!(mode, Mode::Interactive | Mode::Ordinary);

        #[cfg(debug_assertions)]
        let mut managed_first = (mode == Mode::EditTest
            && std::env::var_os("WB_MANAGED_TEST").is_some())
        .then(|| Self::managed_fixture(&session, &engine, window, cx));
        let mut pane = |k| {
            let pane = match (&initial, k) {
                #[cfg(debug_assertions)]
                (_, Kind::Terminal) if managed_first.is_some() => managed_first.take().unwrap(),
                (Some(ordinary::Initial::Child(options)), Kind::Terminal) => engine
                    .child_shell(options, window, cx)
                    .unwrap_or_else(|| engine.failed_terminal(window, cx)),
                (Some(ordinary::Initial::Moved(token, _)), Kind::Terminal) => {
                    token.attach(window, cx).unwrap_or_else(|| {
                        window.on_next_frame(|w, _| w.remove_window());
                        engine.failed_terminal(window, cx)
                    })
                }
                (Some(ordinary::Initial::Script(request)), Kind::Terminal) => {
                    request.shell(&engine, window, cx).unwrap_or_else(|| {
                        request.reject();
                        window.on_next_frame(|w, _| w.remove_window());
                        engine.failed_terminal(window, cx)
                    })
                }
                (Some(ordinary::Initial::Input(input)), Kind::Terminal)
                    if mode == Mode::Ordinary =>
                {
                    engine
                        .initial_shell(input, window, cx)
                        .unwrap_or_else(|| engine.failed_terminal(window, cx))
                }
                _ => engine.pane(k, window, cx),
            };
            Self::reserve_pane(&pane);
            pane
        };
        let shells = if owner.is_some() {
            // The non-terminal host exists only for shared view bindings.
            // A detached group never starts a duplicate project shell.
            vec![pane(Kind::TerminalLauncher)]
        } else if mode == Mode::Ordinary {
            vec![pane(Kind::Terminal)]
        } else if mode.dynamic() {
            vec![]
        } else {
            vec![
                pane(if mode == Mode::Ime {
                    Kind::Ime
                } else {
                    Kind::Terminal
                }),
                pane(if mode == Mode::Bulk {
                    Kind::Bulk
                } else {
                    Kind::Terminal
                }),
            ]
        };
        let source = pane(Kind::Source);
        source.project_editor();
        source.view.reserve_action::<SaveDocument>();
        let web = (smoke
            && mode != Mode::Ordinary
            && !projects::window_find_probe(mode)
            && !matches!(mode, Mode::Files | Mode::RestoreFiles | Mode::EditTest))
        .then(|| pane(Kind::Preview));
        let search = pane(Kind::Search);
        let filter = pane(Kind::Query);
        filter.set_query(tr("筛选文件"), Some(""));
        filter.tree_filter();
        filter.query_help(tr("筛选展开的文件树中的文件和文件夹"));
        let mut pane = |kind| {
            let control = engine.deferred_control(kind, &source, window, cx);
            Self::reserve_pane(&control);
            control
        };
        let settings =
            appearance::Settings::new(pane(Kind::Query), [pane(Kind::Color), pane(Kind::Color)]);
        let round = git::Round::default();
        let quick = git::Quick::new();
        let git = git::Git::new(
            std::array::from_fn(|_| pane(Kind::Source)),
            std::array::from_fn(|_| pane(Kind::Query)),
        );
        let palette = palette::Palette::new(pane(Kind::Query));
        let env_filter = pane(Kind::Query);
        env_filter.plain_field();
        let tools = tools::Tools::new(pane(Kind::Source));
        let file_git = git::FileTools::default();
        let sync = git::Sync::default();
        let conflict = git::ConflictSheet::default();
        let basket = basket::Basket::default();
        let finder = finder::Finder::new(pane(Kind::Query), pane(Kind::Query));
        search.view.reserve_action::<Escape>();

        if smoke
            && !projects::window_find_probe(mode)
            && !matches!(mode, Mode::Files | Mode::RestoreFiles | Mode::EditTest)
        {
            web.as_ref().unwrap().load(FILES[0].1);
            source.load(FILES[0].1);
        }
        if let Some(pane) = shells.get(1) {
            pane.show(false);
        }
        if let Some(p) = shells.first() {
            p.view.focus_handle(cx).focus(window, cx)
        }
        projects::quit::track_window(cx);
        cx.on_release(|s, cx| {
            s.release_readonly(cx);
            s.close_git_pages(cx);
            s.close_symbols(cx);
            s.cancel_preview();
            s.close_git_options(cx);
            s.quick.close_host(cx);
            s.save_before_release();
            lifecycle::remember(s, cx);
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            if ghostty_host::titles::overview::close(w) {
                return false;
            }
            weak.update(cx, |s, cx| {
                if s.tools.config_pending {
                    return false;
                }
                if matches!(
                    s.modal,
                    Some(
                        Modal::Moving
                            | Modal::Quit
                            | Modal::Unsaved
                            | Modal::Close
                            | Modal::CloseGroup { .. }
                            | Modal::ReviewTab(_)
                            | Modal::NativeTabs(..)
                            | Modal::ClosePages(_)
                            | Modal::CloseTerminal(..)
                            | Modal::CloseSplit(_)
                    )
                ) {
                    return false;
                }
                if matches!(
                    s.modal,
                    Some(
                        Modal::Finder
                            | Modal::Palette
                            | Modal::Review
                            | Modal::GitPages
                            | Modal::Symbols
                            | Modal::Projects
                            | Modal::CodexMenu
                            | Modal::Draft
                            | Modal::Info
                            | Modal::Conflict
                            | Modal::Quick
                            | Modal::Amend
                            | Modal::Returning
                            | Modal::Ref(git::RefOp::Push(_))
                            | Modal::Remotes
                            | Modal::FileHistory
                            | Modal::Round
                            | Modal::Sync
                            | Modal::Basket
                            | Modal::Configuration
                            | Modal::Appearance
                            | Modal::Background
                            | Modal::Fonts
                            | Modal::FileColors
                    )
                ) {
                    s.act(Op::Escape, w, cx);
                    return false;
                }
                // Explicit performClose requests still target the selected tab.
                // The project red button uses the Dock termination path.
                // With siblings, defer unsaved-file checks to finish_pages so a
                // Shell or tools close never asks to discard a background file.
                if (s.mode.dynamic() || s.mode == Mode::EditTest) && s.project_group(w).len() > 1 {
                    s.close_tab_action(w, cx);
                    return false;
                }
                if s.git.writing || s.modal.is_some() || s.guard_edit(Intent::CloseWindow, w, cx) {
                    return false;
                }
                if s.mode == Mode::Ordinary && !ghostty_host::titles::quick_host(w) {
                    s.native_close_request(w, cx);
                    return false;
                }
                if s.tools.busy() || s.pages.busy() || s.shells.iter().any(Deck::busy) {
                    s.open_modal(Modal::Close, w, cx);
                    false
                } else {
                    w.disable_focus(cx);
                    !ghostty_host::titles::close_host_window(w)
                }
            })
            .unwrap_or(true)
        });
        if matches!(mode, Mode::Interactive | Mode::Ordinary | Mode::EditTest) {
            window.on_next_frame(|w, _| ghostty_host::titles::window_decorations(w));
        }
        if matches!(mode, Mode::Interactive | Mode::Ordinary) {
            window.on_next_frame(|w, cx| {
                if !ghostty_host::titles::quick_host(w) {
                    ghostty_host::titles::set_floating(w, ghostty_host::titles::default_floating());
                }
                cx.defer(menu::refresh);
            });
        }
        if mode == Mode::Ordinary {
            // A hidden quick terminal can receive update notifications
            // between slow polls. Keep its accessory in sync immediately.
            cx.observe_global_in::<updates::Session>(window, |_, w, cx| updates::accessory(w, cx))
                .detach();
        }
        let host_window = window.window_handle().downcast::<Workbench>().unwrap();
        Self::observe_activity(mode, window, host_window, cx);
        let mut workbench = Self {
            transparency: None,
            engine,
            mode,
            shells: shells.into_iter().map(Deck::from).collect(),
            pages: Default::default(),
            terminals: terminals::Terminals::default(),
            cli: codex::discover(),
            verified: false,
            draft: String::new(),
            draft_target: None,
            #[cfg(debug_assertions)]
            cli_probe_target: None,
            notice: session.notice.clone(),
            source,
            host_window,
            web,
            search,
            file: 0,
            preview: smoke
                && !projects::window_find_probe(mode)
                && !matches!(mode, Mode::Files | Mode::RestoreFiles | Mode::EditTest),
            active: 0,
            search_terminal: None,
            find_bar: Default::default(),
            split_finds: Vec::new(),
            parked_document: None,
            clip: None,
            badges: Default::default(),
            readonly_info: None,
            readonly: Default::default(),
            modal: None,
            quitting: None,
            resume_quit: None,
            search_origin: None,
            previous: None,
            modal_focus: cx.focus_handle(),
            layout: session.state.layout,
            drag: None,
            inspector_drag: None,
            top_hidden: session.state.collapsed,
            #[cfg(debug_assertions)]
            expanded_rows: 0,
            #[cfg(debug_assertions)]
            initial_rows: 0,
            metrics: [0; 4],
            exited: false,
            session,
            projects: Vec::new(),
            browser: browser::Browser::default(),
            editor: Editor::default(),
            env_filter,
            palette,
            syntax: symbols::Highlight::default(),
            files: file_menu::Actions::default(),
            git_list_focus: cx.focus_handle(),
            tree_focus: cx.focus_handle(),
            filter,
            background: Default::default(),
            fonts: Default::default(),
            settings,
            round,
            quick,
            git,
            conflict,
            sync,
            file_git,
            tools,
            basket,
            finder,
        };
        if mode.dynamic() || matches!(mode, Mode::Ordinary | Mode::EditTest) || owner.is_some() {
            let app = cx.to_async();
            ghostty_host::commands::watch_terminal_find(window, move || {
                // A nested GPUI update leaves the binding in the original
                // pane's queue for poll_split. Never forward input by hand.
                let _ = host_window.update(&mut app.clone(), |s, w, cx| {
                    if s.clip.is_none()
                        && let Some(binding) =
                            s.focused_terminal(w, cx).and_then(Pane::take_terminal_find)
                    {
                        s.host_binding(&binding, w, cx);
                    }
                });
            });
        }
        if owner.is_some()
            || matches!(mode, Mode::Interactive | Mode::Files | Mode::EditTest)
            || projects::window_find_probe(mode)
        {
            // Give AppKit's find editor the next keystroke even in one
            // event batch. AsyncApp::update_window uses try_borrow_mut:
            // a nested event leaves the request for the normal poll.
            let app = cx.to_async();
            workbench.finder.input.watch_query(window, move || {
                let _ = host_window.update(&mut app.clone(), |s, w, cx| s.poll_file_find(w, cx));
            });
        }
        if let Some(owner) = owner {
            workbench.pages.owner = Some(owner);
            workbench.pages.closed = [true, true];
            workbench.modal = Some(Modal::Moving);
            return workbench;
        }
        projects::register(&workbench, window, cx);
        #[cfg(debug_assertions)]
        if mode == Mode::Files && std::env::var_os("WB_CLI_RECOVERY").is_some() {
            workbench.seed_failed_launch();
        }
        if mode.dynamic() {
            workbench.restore_terminals(window, cx);
        } else if mode == Mode::EditTest {
            for (id, pane) in workbench.shells.iter().enumerate() {
                pane.enable_paths(&workbench.session.root);
                workbench
                    .terminals
                    .tabs
                    .push(workbench_services::workspace::TerminalTab {
                        id,
                        directory: workbench.session.root.clone(),
                        ..Default::default()
                    });
            }
        }
        if matches!(
            mode,
            Mode::Interactive | Mode::Files | Mode::RestoreFiles | Mode::EditTest
        ) || projects::monitor_probe(mode)
            || projects::window_find_probe(mode)
            || workbench.session.start_services.is_some()
        {
            workbench.restore_files(window, cx);
            if workbench.session.browser.git_visible {
                workbench.git.visible = true;
                workbench.refresh_git(cx);
            }
            workbench.restore_tools(window, cx);
        }
        workbench
    }
}

struct DiagnosticLog;
impl log::Log for DiagnosticLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {} {}", record.level(), record.target(), record.args());
            if cfg!(debug_assertions)
                && record.level() == log::Level::Error
                && std::env::var_os("WB_DOCK_TEST").is_some()
            {
                eprintln!("{}", std::backtrace::Backtrace::force_capture());
            }
        }
    }
    fn flush(&self) {}
}
#[cfg(debug_assertions)]
mod benchmark;
fn benchmarking(cx: &App) -> bool {
    #[cfg(debug_assertions)]
    return cx.has_global::<benchmark::Running>();
    #[cfg(not(debug_assertions))]
    {
        let _ = cx;
        false
    }
}
fn main() {
    // SAFETY: process entry before starting workers or initializing AppKit.
    unsafe { terminal_cli::normalize_roots() };
    let request = launch_request::Request::take_at_entry();
    #[cfg(debug_assertions)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--kitty-peer")) {
        return terminal_clip::kitty_peer();
    }
    #[cfg(debug_assertions)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--script-sender"))
        && std::env::var_os("WB_SCRIPT_TEST").is_some()
    {
        unsafe extern "C" {
            fn wb_script_sender() -> bool;
        }
        std::process::exit(i32::from(!unsafe { wb_script_sender() }))
    }
    log::set_logger(&DiagnosticLog).expect("logger");
    log::set_max_level(log::LevelFilter::Warn);
    let mut mode = Mode::Interactive;
    let mut explicit = None;
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let desktop = std::env::var_os("GHOSTTY_MAC_LAUNCH_SOURCE")
        .is_some_and(|source| source != "cli" && source != "zig_run");
    #[cfg(debug_assertions)]
    let consumed = usize::from(args.first().is_some_and(|s| {
        matches!(
            s.to_str(),
            Some(
                "--workspace-benchmark"
                    | "--edit-check"
                    | "--restore-files"
                    | "--files-check"
                    | "--restore-windows"
                    | "--windows-check"
                    | "--bulk-check"
                    | "--keyboard-check"
                    | "--codex-check"
                    | "--ime-keys"
                    | "--smoke"
                    | "--stress"
            )
        )
    }));
    #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
    let consumed = usize::from(args.first().is_some_and(|s| s == "--measure-startup"));
    #[cfg(not(any(debug_assertions, feature = "startup-metrics")))]
    let consumed = 0;
    let invocation =
        terminal_cli::Invocation::new(args[consumed..].to_vec(), desktop || consumed != 0, &cwd);
    let exe = std::env::current_exe().expect("BASIC-R executable");
    // SAFETY: still at process entry. Never use another terminal's inherited
    // shell integration or terminfo resources, even with an incomplete bundle.
    unsafe { std::env::remove_var("GHOSTTY_RESOURCES_DIR") };
    match terminal_cli::bundle_resources(&exe) {
        Ok(Some(resources)) => unsafe { std::env::set_var("GHOSTTY_RESOURCES_DIR", resources) },
        Ok(None) => {}
        Err(error) => {
            eprintln!("BASIC-R: 找不到内置终端资源，请重新安装应用。{error}");
            std::process::exit(1);
        }
    }
    if let Err(error) = invocation.prepare_action() {
        eprintln!("BASIC-R: {error}");
        std::process::exit(1);
    }
    if !invocation.forwarded.is_empty()
        && !unsafe { ghostty_host::command_line(&invocation.forwarded) }
    {
        eprintln!("BASIC-R: invalid terminal arguments. See BASIC-R +help.");
        std::process::exit(1);
    }
    let forward = invocation.terminal;
    let n = if forward { consumed } else { args.len() };
    for arg in args.into_iter().take(n) {
        #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
        if arg == "--measure-startup" {
            mode = Mode::Files;
            continue;
        }
        if !cfg!(debug_assertions) && arg.to_string_lossy().starts_with("--") {
            eprintln!("不支持的参数 {}", arg.to_string_lossy());
            std::process::exit(2);
        }
        if arg == "--workspace-benchmark" {
            mode = Mode::Files;
        } else if arg == "--edit-check" {
            mode = Mode::EditTest;
        } else if arg == "--restore-files" {
            mode = Mode::RestoreFiles;
        } else if arg == "--files-check" {
            mode = Mode::Files;
        } else if arg == "--restore-windows" {
            mode = Mode::RestoreWindows;
        } else if arg == "--windows-check" {
            mode = Mode::Windows;
        } else if arg == "--bulk-check" {
            mode = Mode::Bulk;
        } else if arg == "--keyboard-check" {
            mode = Mode::HandsOn;
        } else if arg == "--codex-check" {
            mode = Mode::CliTest;
        } else if arg == "--ime-keys" {
            mode = Mode::Ime
        } else if arg == "--smoke" {
            mode = Mode::Smoke
        } else if arg == "--stress" {
            mode = Mode::Stress
        } else if !arg.to_string_lossy().starts_with("-psn_") {
            explicit = Some(PathBuf::from(arg));
        }
    }
    #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
    assert!(
        mode == Mode::Files && explicit.is_some() && std::env::var_os("WB_TEST_STATE").is_some()
    );
    #[cfg(debug_assertions)]
    let edit_fixture = (mode == Mode::EditTest).then(|| {
        let temp = tempfile::tempdir().expect("isolated editor fixture");
        std::fs::write(temp.path().join("编辑.txt"), "\u{feff}before\r\n").unwrap();
        let init = std::process::Command::new("/usr/bin/git")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .current_dir(temp.path())
            .args(["init", "-q", "-b", "main"])
            .status()
            .unwrap();
        assert!(init.success());
        if std::env::var_os("WB_LAUNCH_TEST").is_some() {
            std::fs::write(
                temp.path().join("basic-workspace.json"),
                r#"{"frontend":"echo existing"}"#,
            )
            .unwrap();
        }
        explicit = Some(temp.path().to_owned());
        temp
    });
    let home = std::env::home_dir();
    let fallback = std::env::current_dir()
        .ok()
        .filter(|dir| dir.parent().is_some())
        .or_else(|| home.clone())
        .unwrap_or_else(|| PathBuf::from("/"));
    let store = (mode == Mode::Interactive).then(projects::store).flatten();
    #[cfg(any(debug_assertions, feature = "startup-metrics"))]
    let store = if matches!(
        mode,
        Mode::Smoke | Mode::Windows | Mode::RestoreWindows | Mode::Files | Mode::RestoreFiles
    ) {
        std::env::var_os("WB_TEST_STATE").map(|dir| Store::new(dir.into()))
    } else {
        store
    };
    #[cfg(debug_assertions)]
    let store = if mode == Mode::Files
        && std::env::var_os("WB_PROJECT_REQUEST").as_deref()
            == Some(std::ffi::OsStr::new("shell-cli"))
    {
        let root = PathBuf::from(std::env::var_os("WB_TEST_STATE").unwrap());
        let support = ghostty_host::application_support().unwrap();
        assert_eq!(
            support.canonicalize().unwrap(),
            root.join("Library/Application Support")
                .canonicalize()
                .unwrap()
        );
        assert_eq!(
            std::env::var_os("XDG_CONFIG_HOME").as_deref(),
            Some(root.as_os_str())
        );
        projects::store()
    } else {
        store
    };
    let workspace_notice = store
        .as_ref()
        .and_then(|store| match store.prepare_launch() {
            Ok(None) => None,
            Ok(Some(recovery)) => Some((
                if recovery.restored {
                    "工作区记录损坏，已恢复最近一次有效记录。原记录保存在"
                } else {
                    "工作区记录损坏，已恢复默认布局。原记录保存在"
                },
                recovery.quarantined.display().to_string(),
            )),
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => Some((
                "当前版本无法读取较新的工作区记录，原记录已保留。",
                e.to_string(),
            )),
            Err(e) => Some(("无法读取工作区记录", e.to_string())),
        });
    let route_test = cfg!(debug_assertions)
        && mode == Mode::Files
        && std::env::var_os("WB_PROJECT_REQUEST").is_some();
    let terminal_launch = forward
        && (mode == Mode::Interactive || route_test)
        && (request.root.is_none() || !invocation.forwarded.is_empty());
    let automatic = !terminal_launch
        && (mode == Mode::Interactive || route_test)
        && explicit.is_none()
        && request.root.is_none();
    let request_enabled = !terminal_launch
        && explicit.is_none()
        && request.root.is_some()
        && (mode == Mode::Interactive || route_test);
    let requested = request_enabled
        .then(|| {
            request
                .root
                .as_ref()
                .unwrap()
                .canonicalize()
                .ok()
                .filter(|p| p.is_dir())
        })
        .flatten();
    let mut restore = if request_enabled {
        store
            .as_ref()
            .and_then(|s| s.previous_windows().ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| Some(p) != requested.as_ref())
            .collect()
    } else if !terminal_launch && explicit.is_none() {
        store
            .as_ref()
            .and_then(|s| s.restore().ok())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let missing_request = request_enabled && requested.is_none();
    let explicit = explicit.or(requested).or_else(|| restore.pop());
    let launch_first = mode == Mode::Interactive && explicit.is_none();
    let initial_root = explicit
        .as_ref()
        .unwrap_or(&fallback)
        .canonicalize()
        .unwrap_or_else(|_| fallback.clone());
    let config = exe.parent().unwrap().join("../Resources/terminal.conf");
    // Only an unpackaged cargo run may read defaults from this checkout.
    #[cfg(debug_assertions)]
    let config = if exe.parent().and_then(std::path::Path::file_name)
        == Some(std::ffi::OsStr::new("MacOS"))
    {
        config
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/terminal.conf")
    };
    if config.is_symlink() || !config.is_file() {
        eprintln!(
            "BASIC-R: 找不到内置终端配置，请重新安装应用。{}",
            config.display()
        );
        std::process::exit(1);
    }
    #[cfg(debug_assertions)]
    let config = if mode == Mode::EditTest && std::env::var_os("WB_KITTY_TEST").is_some() {
        let path = edit_fixture
            .as_ref()
            .unwrap()
            .path()
            .join(".git/kitty.conf");
        let base = std::fs::read_to_string(config).unwrap();
        std::fs::write(&path, format!("{base}\nclipboard-write = ask\n")).unwrap();
        path
    } else {
        config
    };
    ghostty_host::prepare_application();
    let app = gpui_platform::application();
    let quit_probe = projects::quit::system_probe(mode);
    if (mode == Mode::Interactive || quit_probe) && !projects::quit::watch_termination() {
        eprintln!("BASIC-R: 无法安装系统退出保护");
        std::process::exit(1);
    }
    app.on_reopen(lifecycle::reopen);
    let incoming = (mode == Mode::Interactive).then(|| {
        let (tx, rx) = async_channel::bounded(256);
        let services = tx.clone();
        app.on_open_urls(move |urls| {
            for url in urls {
                if invocation.consume(&url) {
                    continue;
                }
                if tx.try_send(documents::Request::Document(url)).is_err() {
                    log::warn!("打开文件请求过多");
                    break;
                }
            }
        });
        (services, rx)
    });
    app.run(move |cx: &mut App| {
        // Ghostty's in-memory CoreText face is not visible to GPUI's system
        // font enumeration. Give GPUI the identical pinned face, process-only.
        if let Err(error) =
            cx.text_system()
                .add_fonts(vec![std::borrow::Cow::Borrowed(include_bytes!(
                    "../../../vendor/jetbrains-mono/JetBrainsMono-Regular.ttf"
                ))])
        {
            eprintln!("无法加载内置 JetBrains Mono 字体 {error}");
        }
        let colors = store
            .as_ref()
            .map(Store::colors)
            .transpose()
            .unwrap_or_else(|e| {
                eprintln!("读取文件树配色失败 {e}");
                None
            })
            .unwrap_or_default();
        cx.set_global(appearance::Palette(colors));
        #[cfg(debug_assertions)]
        if let Some(temp) = edit_fixture {
            cx.on_app_quit(move |_| {
                let _ = &temp;
                async {}
            })
            .detach();
        }
        language::init(
            (mode == Mode::Interactive && ghostty_host::history::english())
                || (cfg!(debug_assertions)
                    && mode == Mode::EditTest
                    && std::env::var_os("WB_FIXTURE_ENGLISH").is_some()),
        );

        let engine = Engine::new(cx, &initial_root, &config, mode != Mode::Interactive);
        #[cfg(debug_assertions)]
        if mode == Mode::Files
            && std::env::args_os().nth(1).as_deref()
                == Some(std::ffi::OsStr::new("--workspace-benchmark"))
        {
            cx.set_global(benchmark::Running);
        }
        if let Some((title, detail)) = workspace_notice {
            if mode == Mode::Interactive {
                cx.defer(move |_| {
                    ghostty_host::titles::document_alert(tr(title), &detail, false);
                });
            } else {
                eprintln!("Workspace notice {title} {detail}");
            }
        }
        if matches!(
            mode,
            Mode::Interactive | Mode::Windows | Mode::RestoreWindows
        ) && let Some(storage) = store.as_ref()
        {
            projects::install_catalog(storage, cx);
        }
        projects::quit::install(cx);
        lifecycle::install(&engine, mode, cx);
        menu::install(&engine, cx);
        #[cfg(debug_assertions)]
        if mode == Mode::EditTest && std::env::var_os("WB_MENU_AUDIT").is_some() {
            eprintln!("Menu inspected english={}", language::english_enabled());
            cx.quit();
            return;
        }
        if mode == Mode::Interactive
            || cfg!(debug_assertions)
                && mode == Mode::EditTest
                && (std::env::var_os("WB_SCRIPT_TEST").is_some()
                    || std::env::var_os("WB_INTENTS_TEST").is_some())
        {
            scripting::install(engine.downgrade(), initial_root.clone(), cx);
        }
        if let Some((tx, rx)) = incoming {
            documents::install(engine.downgrade(), tx, rx, cx);
        } else if cfg!(debug_assertions)
            && mode == Mode::EditTest
            && std::env::var_os("WB_SERVICE_TEST").is_some()
        {
            let (tx, rx) = async_channel::bounded(16);
            documents::install(engine.downgrade(), tx, rx, cx);
        }
        if mode == Mode::Interactive {
            ordinary::install(engine.clone(), cx);
            ordinary::install_dock(
                &engine,
                std::env::home_dir().unwrap_or_else(|| initial_root.clone()),
                cx,
            );
            quick_terminal::install(
                engine.clone(),
                std::env::home_dir().unwrap_or_else(|| initial_root.clone()),
                cx,
            );
        } else if quit_probe
            || cfg!(debug_assertions)
                && mode == Mode::EditTest
                && (std::env::var_os("WB_QUICK_TEST").is_some()
                    || std::env::var_os("WB_INTENTS_TEST").is_some()
                    || std::env::var_os("WB_SCHEME_TEST").is_some()
                    || std::env::var_os("WB_ORDINARY_TEST").is_some())
        {
            quick_terminal::install(engine.clone(), initial_root.clone(), cx);
        }
        cx.set_global(fonts::SettingsStore(
            if cfg!(debug_assertions) && mode == Mode::EditTest {
                Some(Store::new(initial_root.join(".git/prefs")))
            } else {
                store.clone()
            },
        ));
        fonts::load(&engine, store.as_ref(), cx);
        menu::sync_keys(cx);
        if mode == Mode::Interactive
            && let Some(storage) = store.clone()
        {
            ordinary::restore::install(storage.clone(), cx);
            clipboard::install(engine.clone(), storage, cx);
        }
        #[cfg(debug_assertions)]
        if benchmarking(cx) {
            benchmark::run(cx, engine);
            return;
        }
        #[cfg(debug_assertions)]
        if route_test && let Some(storage) = store.clone() {
            ordinary::restore::install(storage, cx);
        }
        if automatic
            && ordinary::restore::reopen_windows(cx)
            && let Some(storage) = &store
        {
            match storage.load_windows() {
                Ok(groups) if !groups.is_empty() => {
                    #[cfg(debug_assertions)]
                    if route_test {
                        ordinary::restore::check(groups.clone(), cx);
                    }
                    ordinary::restore::reopen(engine, groups, cx);
                    cx.activate(true);
                    return;
                }
                Err(error) => log::warn!("读取终端窗口记录失败 {error}"),
                _ => (),
            }
        }
        if (automatic || terminal_launch) && !ghostty_host::titles::initial_window() {
            #[cfg(debug_assertions)]
            if route_test {
                eprintln!("Project idle empty={}", cx.windows().is_empty());
                cx.quit();
            }
            return;
        }
        #[cfg(debug_assertions)]
        if route_test
            && let Ok(action) = std::env::var("WB_PROJECT_REQUEST")
            && action.starts_with("cancel-")
        {
            launcher::cancel_probe(engine, action, cx);
            return;
        }
        if terminal_launch {
            ordinary::initial(&engine, initial_root, cx);
            #[cfg(debug_assertions)]
            if route_test {
                terminal_cli::probe(cx);
            }
            cx.activate(true);
            return;
        }
        if launch_first {
            launcher::initial(engine, cx);
            cx.activate(true);
            return;
        }
        // Keep the last complete set on disk until the final window is
        // constructed. A crash halfway through startup must be restartable.
        let restoring_projects = !restore.is_empty();
        if restoring_projects {
            projects::restoring(true, cx);
        }
        cx.spawn(async move |cx| {
            for root in restore {
                let state = store.clone();
                let loaded = cx
                    .background_executor()
                    .spawn(async move {
                        Session::open(Some(root), PathBuf::new(), state)
                            .map(|s| s.prepare(mode == Mode::Interactive, Some(true)))
                    })
                    .await;
                match loaded {
                    Ok(session) => {
                        let next = engine.for_directory(&session.root);
                        let secondary = if mode == Mode::Interactive {
                            mode
                        } else {
                            Mode::Secondary
                        };
                        let pending =
                            cx.update(|cx| open_project_window(session, next, secondary, cx));
                        if let Err(error) = pending.await {
                            log::warn!("恢复窗口失败：{error}");
                        }
                    }
                    Err(error) => log::warn!("恢复项目失败：{error}"),
                }
            }
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    Session::open(explicit, fallback, store)
                        .map(|s| s.prepare(mode == Mode::Interactive || mode.history_test(), None))
                })
                .await;
            let mut session = match loaded {
                Ok(session) => session,
                Err(e) => {
                    eprintln!("无法打开项目：{e}");
                    cx.update(|cx| {
                        if restoring_projects {
                            projects::restoring(false, cx);
                        }
                        if mode == Mode::Interactive {
                            if projects::all_windows(cx).is_empty() {
                                launcher::initial(engine, cx);
                            } else {
                                launcher::open(engine, None, cx);
                            }
                        } else {
                            cx.quit();
                        }
                    });
                    return;
                }
            };
            if request_enabled && !missing_request {
                request.select(&mut session);
            }
            if mode == Mode::Smoke {
                eprintln!(
                    "Workspace start sidebar={} top={} collapsed={}",
                    session.state.layout.sidebar, session.state.layout.top, session.state.collapsed
                );
            }
            let engine = engine.for_directory(&session.root);
            let main = cx.update(|cx| open_project_window(session, engine, mode, cx));
            let opened = main.await;
            if restoring_projects {
                cx.update(|cx| projects::restoring(false, cx));
            }
            match opened {
                Ok(main) => {
                    let _ = main.update(cx, |main, w, cx| {
                        cx.activate(true);
                        w.activate_window();
                        if missing_request {
                            launcher::open(main.engine.clone(), None, cx);
                        }
                    });
                }
                Err(error) => {
                    eprintln!("无法创建窗口：{error}");
                    cx.update(|cx| {
                        if cx.windows().is_empty() {
                            cx.quit()
                        }
                    });
                }
            }
        })
        .detach();
        cx.activate(true)
    });
}

fn open_project_window(
    session: Session,
    engine: Engine,
    mode: Mode,
    cx: &mut App,
) -> impl Future<Output = Result<WindowHandle<Workbench>, String>> + use<> {
    let bounds = Bounds::centered(
        None,
        if matches!(mode, Mode::Ime | Mode::HandsOn) {
            size(px(760.), px(540.))
        } else {
            size(px(1120.), px(760.))
        },
        cx,
    );
    let bounds = if mode == Mode::Interactive {
        cx.primary_display()
            .map(|display| display.visible_bounds())
            .unwrap_or(bounds)
    } else {
        bounds
    };
    open_page_group(session, engine, mode, None, bounds, cx)
}

fn open_page_group(
    session: Session,
    engine: Engine,
    mode: Mode,
    owner: Option<WindowHandle<Workbench>>,
    bounds: Bounds<Pixels>,
    cx: &mut App,
) -> impl Future<Output = Result<WindowHandle<Workbench>, String>> + use<> {
    let title = if !cfg!(debug_assertions) || mode == Mode::Interactive {
        projects::name(&session.root)
    } else {
        "BASIC-R · M0".to_string()
    };
    let regular = mode.dynamic() || mode == Mode::EditTest;
    let pending = cx.open_window(
        WindowOptions {
            app_owns_titlebar_drag: regular,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(if regular {
                size(px(200.), px(84.))
            } else {
                size(px(640.), px(520.))
            }),
            titlebar: Some(TitlebarOptions {
                title: Some(
                    if cfg!(debug_assertions) && mode == Mode::HandsOn {
                        "M0 · 键盘测试 · cat"
                    } else if cfg!(debug_assertions) && mode == Mode::Ime {
                        "M0 · 拼音校验 · cat"
                    } else {
                        title.as_str()
                    }
                    .into(),
                ),
                appears_transparent: regular,
                traffic_light_position: None,
            }),
            ..Default::default()
        },
        move |w, cx| cx.new(|cx| Workbench::create(w, cx, session, engine, mode, None, owner)),
    );
    async move { pending.await.map_err(|e| e.to_string()) }
}

// Refresh the GPUI scene, including masks over embedded views, after leaving
// the current entity update. AppKit displayIfNeeded alone cannot rebuild it.
#[cfg(debug_assertions)]
fn request_fixture_frame(w: &mut Window, cx: &mut App) {
    w.defer(cx, |w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        w.refresh();
        ghostty_host::titles::refresh_fixture_window(w);
    });
}

// Occluded windows may stop getting automatic display-link callbacks. A
// second native flush alone may re-use the previously presented Metal surface.
// Continue requesting GPUI frames only while this same test window is being
// captured and remains occluded. Never invalidate a foreground capture here.
#[cfg(debug_assertions)]
fn refresh_occluded_capture(w: &Window, cx: &App) {
    w.spawn(cx, async move |cx| {
        for millis in [95, 170, 270, 300, 220] {
            cx.background_executor()
                .timer(Duration::from_millis(millis))
                .await;
            if !cx
                .update(|w, cx| {
                    if !ghostty_host::titles::occluded_capture(w) {
                        return false;
                    }
                    request_fixture_frame(w, cx);
                    true
                })
                .unwrap_or(false)
            {
                break;
            }
        }
    })
    .detach();
}

#[cfg(debug_assertions)]
fn prepare_snapshot(w: &mut Window, cx: &mut App) {
    if std::env::var_os("WB_SCREENSHOTS").is_some() {
        request_fixture_frame(w, cx);
        refresh_occluded_capture(w, cx);
    }
}
