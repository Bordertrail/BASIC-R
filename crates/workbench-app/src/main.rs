mod language;
use language::tr;
mod about;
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

#[derive(Clone, Copy)]
enum Op {
    ClipRemember,
    ReviewWindows,
    Theme(theme::Action),
    Font(fonts::Action),
    Color(appearance::Action),
    Round(git::RoundOp),
    Quick,
    ReturnDiff(bool),
    ReturnIndex,
    Blame,
    FileHistory(bool),
    Sync(git::SyncOp),
    Conflict(git::ConflictOp),
    FinishGit(bool),
    Branch(git::BranchOp),
    Ref(git::RefOp),
    GitPages,
    ClearHistory,
    SaveStash,
    IncludeUntracked,
    Revision(git::RevisionAction),
    Amend,
    AmendInclude,
    SubmitAmend,
    Git,
    GitAction(git::Action),
    StageGit,
    StageHunk,
    Hunk(Option<usize>),
    CommitGit,
    RefreshGit,
    CollectDiff,
    ChooseCodex,
    AddTerminal(bool),
    CloseTerminal(usize),
    Filter,
    ClearTreeFilter,
    FileMenu,
    Pins,
    Locate,
    Finder,
    Query(finder::Choice),
    Review,
    Compare,
    ReviewSave,
    RestoreApproved,
    Save,
    SaveAndContinue,
    Discard,
    Navigate(workbench_core::navigation::Direction),
    RefreshTree,
    Reload,
    FindDocument,
    Match(bool),
    Symbols,
    Task(tools::Action),
    Close,
    File(usize),
    Tab(usize),
    Preview(bool),
    Find,
    Escape,
    Info,
    Quit,
    AlternateQuit,
    Confirm,
    Reset,
    ToggleTop,
    Basket,
    Collect,
    ClearBasket,
    Draft,
    Insert,
    Copy,
}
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
// Coalesce native changes without extending the timeout on every event.
async fn wait_for_activity(rx: &async_channel::Receiver<()>, mut timer: gpui::Task<()>) {
    use std::{
        future::poll_fn,
        pin::{Pin, pin},
        task::Poll,
    };
    let mut next = pin!(rx.recv());
    let mut disconnected = false;
    poll_fn(|cx| {
        if !disconnected && let Poll::Ready(event) = next.as_mut().poll(cx) {
            if event.is_ok() {
                return Poll::Ready(());
            }
            disconnected = true;
        }
        Pin::new(&mut timer).poll(cx)
    })
    .await;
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
    expanded_rows: u32,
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
        // The isolated Release metrics window uses Files for its temporary
        // session. It must exercise the same event routing as the workbench.
        let project_poll = mode == Mode::Interactive
            || (cfg!(all(feature = "startup-metrics", not(debug_assertions)))
                && mode == Mode::Files);
        let adaptive_poll = project_poll || mode == Mode::Ordinary;
        let (fast_wake, fast_events) = async_channel::bounded(1);
        let (slow_wake, slow_events) = async_channel::bounded(1);
        if adaptive_poll {
            let signal = fast_wake.clone();
            let host_action = slow_wake.clone();
            ghostty_host::titles::watch_activity(window, move |command| {
                let _ = signal.try_send(());
                if command {
                    let _ = host_action.try_send(());
                }
            });
        }
        cx.observe_window_activation(window, move |s, w, cx| {
            if adaptive_poll {
                let _ = fast_wake.try_send(());
                let _ = slow_wake.try_send(());
            }
            if !w.is_window_active() {
                if s.modal == Some(Modal::Palette) {
                    s.act(Op::Escape, w, cx);
                }
                s.end_grab(None, w, cx);
                let tree = s.files.drag.take().is_some();
                if s.cancel_tab_drag() || tree {
                    cx.notify();
                }
            }
            if !w.is_window_active()
                && ghostty_host::titles::quick_host(w)
                && ghostty_host::titles::quick_visible()
                && !updates::popup_visible(cx)
                && s.modal.is_none()
            {
                // Space changes and attached sheets can temporarily resign key.
                // Resolve the live window again after AppKit dispatches both events.
                cx.spawn_in(w, async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(90))
                        .await;
                    let _ = this.update_in(cx, |s, w, cx| {
                        if !w.is_window_active()
                            && s.modal.is_none()
                            && !updates::popup_visible(cx)
                            && ghostty_host::titles::quick_host(w)
                            && ghostty_host::titles::quick_autohide()
                        {
                            ghostty_host::titles::quick_present(w, false);
                            cx.defer(menu::refresh);
                        }
                    });
                })
                .detach();
            }
            // A background window can miss the frame that removes a modal.
            // Let GPUI reconcile its current focus handle with the visible native views.
            if w.is_window_active() {
                projects::activated(w, cx);
                s.quick.invalidate(false);
                cx.defer(menu::refresh);
                w.refresh();
                cx.notify();
            }
        })
        .detach();
        // An attached sheet reads the same entity. Keep periodic work anchored
        // to the owning window for focus, geometry, and native view lookups.
        let host_window = window.window_handle().downcast::<Workbench>().unwrap();
        let poll_editor_fast = project_poll || projects::window_find_probe(mode);
        cx.spawn(async move |_, cx| {
            let mut step = if cfg!(debug_assertions) && mode == Mode::EditTest && std::env::var_os("WB_LAUNCH_TEST").is_some()
            {
                794
            } else {
                0
            };
            #[cfg(debug_assertions)]
            let git_lists = mode == Mode::EditTest && std::env::var_os("WB_GIT_LISTS").is_some();
            #[cfg(debug_assertions)]
            let startup_test =
                mode == Mode::EditTest && std::env::var_os("WB_STARTUP_CHECK").is_some();
            #[cfg(debug_assertions)]
            let git_draft = mode == Mode::EditTest && std::env::var_os("WB_GIT_DRAFT_TEST").is_some();
            #[cfg(debug_assertions)]
            let git_leave=mode==Mode::EditTest && std::env::var_os("WB_GIT_LEAVE").is_some();
            #[cfg(debug_assertions)]
            if git_lists || startup_test || git_draft || git_leave {
                step = 112;
            }
            #[cfg(debug_assertions)]
            let type_test=mode==Mode::EditTest && std::env::var_os("WB_TYPE_TEST").is_some();
            #[cfg(debug_assertions)]
            if type_test {step=668;}
            let mut retries = 0u32;
            #[cfg(debug_assertions)]
            let mut interrupt = None;
            #[cfg(debug_assertions)]
            let mut list_picture = None;
            let mut waiting = None;
            let mut inactive=false;
            loop {
                let delay=if inactive {800} else if mode == Mode::Ime && step > 1 {
                        90
                    } else if mode == Mode::Ordinary || retries > 0 || step > 12 {
                        100
                    } else {
                        400
                    };
                wait_for_activity(&slow_events,cx.background_executor().timer(Duration::from_millis(delay))).await;
                if host_window
                    .update(cx, |s, w, cx| {
                        inactive=adaptive_poll
                            && !w.is_window_active() && !w.is_visible() && s.modal.is_none()
                            && !s.tools.busy() && s.terminals.note_prompt.is_none();
                        #[cfg(debug_assertions)]
                        if projects::window_find_probe(mode) && ghostty_host::titles::fixture_window_occluded(w) {
                            // An occluded AppKit window can miss display ticks even
                            // when its native text input is the first responder.
                            if mode == Mode::Windows && step == 0 && retries == 0 {
                                eprintln!("Window probe occluded=true requesting GPUI frames");
                            }
                            request_fixture_frame(w, cx);
                        }
                        if s.poll_codex_note(w,cx) {return;}
                        if matches!(s.modal,Some(Modal::FilePrompt(..))){
                            s.poll_file_prompt(w,cx);
                            return;
                        }
                        if s.modal==Some(Modal::UpdateLinks) && s.poll_references(w,cx){return;}
                        s.poll_readonly(cx);
                        if s.poll_quit(w,cx) || s.poll_window_close(w,cx) {return;}
                        if s.modal == Some(Modal::Unsaved)
                            && let Some(choice) = ghostty_host::titles::edit_choice(w) {
                            use ghostty_host::titles::EditChoice;
                            s.act(match choice {
                                EditChoice::Save=>Op::SaveAndContinue,
                                EditChoice::Discard=>Op::Discard,
                                EditChoice::Cancel=>Op::Escape,
                            },w,cx);
                            return;
                        }
                        if (s.git_prompt_open() || matches!(s.modal,Some(Modal::NativeTabs(..)|Modal::ClosePages(_)|Modal::CloseTerminal(..)|Modal::CloseSplit(_)|Modal::Abort(..)|Modal::GitSave(_))))
                            && let Some(confirmed)=ghostty_host::titles::close_prompt(w,ghostty_host::titles::ClosePrompt::Poll){
                            s.act(if confirmed {Op::Confirm}else{Op::Escape},w,cx);
                            return;
                        }
                        if ghostty_host::titles::sync_transparency(w,&mut s.transparency){w.refresh();cx.notify();}
                        if s.modal==Some(Modal::Moving){return;}
                        if mode == Mode::Ordinary {
                            if !ghostty_host::titles::quick_host(w) {
                                ghostty_host::titles::restore_tabs(w);
                                s.poll_tab_style(w,cx);
                            }
                            updates::accessory(w, cx);
                            s.poll_split(w, cx);
                            s.poll_titles(w, cx);
                            if s.search_terminal==Some(true) && s.search.search_ended(){
                            let origin=s.search_origin.take();
                            let focused=s.search.view.focus_handle(cx).is_focused(w);
                            s.end_active_find();
                            if focused && let Some(origin)=origin {origin.focus(w,cx);}
                            cx.notify();
                        }
                        s.watch_find(cx);
                            if s.shells[0].close_requested()
                                && !s.shells[0].multiple()
                                && s.modal.is_none()
                            {
                                s.close_authorized(w, cx)
                            }
                            return;
                        }
                        if s.modal == Some(Modal::Symbols) {
                            s.poll_symbols(w,cx);
                        }
                        let overview=s.poll_overview(w,cx);
                        if !overview {s.poll_reunion(w,cx);}
                        if !project_poll {s.poll_project(w, cx);}
                        s.poll_tools(w, cx);
                        if !poll_editor_fast {
                            s.poll_editor(cx);
                        }
                        if overview {return;}
                        if s.search_terminal==Some(true) && s.search.search_ended(){
                            let origin=s.search_origin.take();
                            let focused=s.search.view.focus_handle(cx).is_focused(w);
                            s.end_active_find();
                            if focused && let Some(origin)=origin {origin.focus(w,cx);}
                            cx.notify();
                        }
                        s.watch_find(cx);
                        if !project_poll {
                            s.poll_files(w, cx);
                        }
                        if matches!(s.mode, Mode::Files | Mode::RestoreFiles) && let Some(deck)=s.shells.get(s.active) {
                            deck.leftmost().sync_editor_faces(&[&s.source, &s.git.view, &s.git.theirs, &s.tools.view]);
                        }
                        if s.mode.dynamic() || s.mode == Mode::EditTest || projects::window_find_probe(mode) {
                            s.poll_split(w, cx);
                            s.poll_page_context(w, cx);
                            s.poll_page_history(w,cx);
                            s.poll_terminal_paths(w, cx);
                            s.poll_titles(w, cx);
                            s.poll_window_pages(w,cx);
                        }
                        if let Some(error) = s.session.error().or_else(||projects::catalog_error(cx)) {
                            s.notice = error;
                            cx.notify();
                        }
                        let terminal = &s.shells[s.active];
                        let size = terminal.metrics();
                        let exited = terminal.exited();
                        if size != s.metrics || s.exited != exited {
                            s.metrics = size;
                            s.exited = exited;
                            cx.notify();
                        }
                        let verified = if s.modal == Some(Modal::Draft) {
                            s.draft_tab(&Modal::Draft)
                                .zip(s.cli.as_deref())
                                .is_some_and(|(i, p)| s.shells[i].verified(p))
                        } else {
                            s.current_codex()
                                && s.cli.as_deref().is_some_and(|p| terminal.verified(p))
                        };
                        if s.verified != verified {
                            s.verified = verified;
                            cx.notify();
                        }
                        if benchmarking(cx) {
                            step = 20;
                            return;
                        }
                        if s.pages.owner.is_some() { return; }
                        if !cfg!(debug_assertions) {
                            s.capture_sessions(cx);
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if mode==Mode::EditTest && std::env::var_os("WB_WINDOW_CLOSE_TEST").is_some(){
                            if s.probe_window_close(step,w,cx) {
                                eprintln!("Window alerts step={step}");
                                retries=0;
                                step+=1;
                            } else {
                                retries+=1;
                                if retries.is_multiple_of(3){request_fixture_frame(w,cx);}
                                if retries>=70 {
                                    eprintln!("Window alerts timeout step={step} count={}",projects::all_windows(cx).len());
                                    cx.quit();
                                }
                            }
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if mode==Mode::Files && std::env::var_os("WB_PROJECT_EXIT").is_some(){
                            // Ghostty deliberately classifies even a successful macOS exit within
                            // 250ms of exec as abnormal. Wait for a normal EOF in the new pane.
                            if matches!(step,1|10|16|17) && retries == 0
                                && waiting.get_or_insert_with(std::time::Instant::now).elapsed()<Duration::from_millis(400) {
                                request_fixture_frame(w,cx);
                                return;
                            }
                            if s.probe_project_exit(step,w,cx) {
                                waiting=None;
                                retries=0;
                                step+=1;
                            } else {
                                retries+=1;
                                if retries.is_multiple_of(3){request_fixture_frame(w,cx);}
                                if retries>=50 {
                                    eprintln!("Project pages {:?}",s.pages.extra.iter().map(|p|(p.exited(),p.close_requested(),p.fixture_pid(),p.ready(),p.directory())).collect::<Vec<_>>());
                                    eprintln!("Project exit timeout step={step} tabs={} active={} pages={} selected={:?} decks={:?}",s.shells.len(),s.active,s.pages.extra.len(),s.pages.selected,s.shells.iter().map(|p|(p.multiple(),p.exited(),p.close_requested(),p.needs_launch(),p.ready())).collect::<Vec<_>>());
                                    cx.quit();
                                }
                            }
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if mode.history_test() {
                            if !s.engine.fixture_pending() {
                                if s.probe_cli_history(step, w, cx) {
                                    retries=0;
                                    step+=1;
                                } else {
                                    retries+=1;
                                    if retries>=80 {
                                        s.history_timeout(step);
                                        cx.quit();
                                    }
                                }
                            }
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if mode == Mode::Files && std::env::var_os("WB_MANUAL_CLI").is_some() {
                            if !s.engine.fixture_pending() {
                                if s.probe_manual_cli(step,w,cx) {
                                    retries=0;
                                    step+=1;
                                } else {
                                    retries+=1;
                                    if retries>=60 {
                                        let p=&s.shells[0];
                                        eprintln!("Manual CLI isolation home_rejected={} profile_rejected={} status={:?}",p.probe(c"WB-HOME-MISMATCH",c"NO-MATCH",false),p.probe(c"WB-CLI-HOME-MISMATCH",c"NO-MATCH",false),p.status());
                                        let observed=s.cli.as_deref().is_some_and(|cli|p.observed_process(cli).is_some());
                                        eprintln!("Manual CLI timeout step={step} visible={} exited={} shell={} zsh={} cli={} footer={} ready={} observed={observed}", p.probe(c"WB-SHELL-READY",c"WB-SHELL-ERROR",false),p.exited(),p.verified(std::path::Path::new("/bin/zsh")),p.observed_process(std::path::Path::new("/bin/zsh")).is_some(),s.cli.as_deref().is_some_and(|cli|p.verified(cli)),p.session_footer().is_some(),p.ready());
                                        cx.quit();
                                    }
                                }
                            }
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if mode == Mode::Files && std::env::var_os("WB_CLI_RECOVERY").is_some() {
                            if !s.engine.fixture_pending() {
                                step += 1;
                                s.probe_failed_launch(step,w,cx);
                            }
                            return;
                        }
                        if mode == Mode::EditTest {
                            if s.engine.fixture_pending() {
                                if waiting
                                    .get_or_insert_with(std::time::Instant::now)
                                    .elapsed()
                                    > Duration::from_secs(12)
                                {
                                    eprintln!("Snapshot timeout at step={step}");
                                    cx.quit()
                                }
                                return;
                            }
                            waiting = None;
                            #[cfg(debug_assertions)]
                            if step==311 && s.git.visible && s.git.page==git::Page::Refs
                                && s.git.split.detail && retries<50 && !s.git.view.fixture_diff_escape(false) {
                                retries+=1;
                                request_fixture_frame(w,cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if s.wait_for_terminal_window(step+1,retries,w,cx) {
                                retries+=1;
                                if retries>=120 {
                                    eprintln!("Terminal window timeout step={}",step+1);
                                    cx.quit();
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var("WB_KITTY_TEST").as_deref()==Ok("keys") {
                                let pane=&s.shells[0];
                                let ok=match step {
                                    0=>{pane.view.focus_handle(cx).focus(w,cx);s.shells[1].fixture_equivalent(0)}
                                    1..=4=>pane.fixture_equivalent(step),
                                    5=>s.shells[1].fixture_equivalent(5),
                                    _ if !s.shells[1].probe(c"EQUIV-END",c"NO-MATCH",false)=>false,
                                    _=>{
                                        let pty=pane.probe(c"EQUIV-END true",c"EQUIV-END false",false);
                                        let isolated=s.shells[1].probe(c"EQUIV-READY utf8=false empty=true",c"utf8=true",false)
                                            && s.shells[1].probe(c"EQUIV-END false []",c"EQUIV-END true",false);
                                        eprintln!("Equivalent pty={pty} isolated={isolated}");
                                        s.close_authorized(w,cx);
                                        return;
                                    }
                                };
                                if ok {step+=1;retries=0;}
                                else if retries>=60 {eprintln!("Equivalent timeout step={step}");cx.quit();}
                                else {retries+=1;request_fixture_frame(w,cx);}
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_HISTORY_TEST").is_some() {
                                if s.history_probe(step+1,w,cx) {
                                    retries=0;
                                    step+=1;
                                } else {
                                    retries+=1;
                                    if retries>=90 {
                                        s.history_probe_timeout(step+1);
                                        cx.quit();
                                    } else {
                                        request_fixture_frame(w,cx);
                                    }
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_EXPIRY_TEST").is_some() {
                                if s.expiry_probe(step+1,w,cx) {
                                    retries=0;step+=1;
                                } else {
                                    retries+=1;
                                    if retries>90 {
                                        eprintln!("Expiry timeout step={}",step+1);
                                        cx.quit();
                                    }else {request_fixture_frame(w,cx);}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if let Ok(kind)=std::env::var("WB_PARENT_SHEET"){
                                if s.parent_probe(&kind,step+1,w,cx){step+=1;retries=0;}
                                else if retries>=25{eprintln!("Parent timeout type={kind} step={step}");cx.quit();}
                                else{retries+=1;request_fixture_frame(w,cx);}
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var("WB_GIT_FOREGROUND").as_deref()==Ok("reveal"){
                                if s.git_reveal_probe(step+1,retries,w,cx){step+=1;retries=0;}
                                else if retries>=60{eprintln!("Git reveal timeout step={step}");cx.quit();}
                                else{retries+=1;request_fixture_frame(w,cx);}
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_GIT_FOREGROUND").is_some(){
                                if s.git_foreground_probe(step+1,retries,w,cx){step+=1;retries=0;}
                                else if retries>=60{eprintln!("Git activation timeout step={step}");cx.quit();}
                                else{retries+=1;request_fixture_frame(w,cx);}
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_SURFACE_OPTIONS").is_some() {
                                let ok=if std::env::var_os("WB_RUNTIME_TEST").is_some(){s.runtime_probe(step+1,w,cx)}else if std::env::var_os("WB_PIXEL_TEST").is_some(){
                                    s.probe_surface_pixels(step+1,w,cx)
                                }else{s.probe_surface_options(step+1,w,cx)};
                                if ok{
                                    retries=0;step+=1;
                                }else{
                                    retries+=1;
                                    if retries>=60 {
                                        s.surface_options_timeout(step+1);
                                        cx.quit();
                                    }else{request_fixture_frame(w,cx);}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_SCHEME_TEST").is_some() {
                                if s.probe_scheme(step+1,w,cx) {
                                    retries=0;step+=1;
                                } else {
                                    retries+=1;
                                    if retries>=40 {
                                        s.scheme_timeout(step+1);
                                        cx.quit();
                                    }else{request_fixture_frame(w,cx);}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_KEY_BADGE").is_some() {
                                if s.probe_key_badge(step+1,w,cx){
                                    retries=0;step+=1;
                                }else{
                                    retries+=1;
                                    if retries>=50{
                                        s.badge_timeout(step+1,cx);
                                        cx.quit();
                                    }else{request_fixture_frame(w,cx);}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if let Some(kind) = std::env::var_os("WB_TERM_FIND") {
                                let done = if kind == "transfer" {
                                    s.transfer_find_probe(step+1,w,cx)
                                } else if kind == "press" {
                                    s.split_press_probe(step+1,w,cx)
                                } else if kind == "split" {
                                    s.split_find_probe(step+1,w,cx)
                                } else if kind == "menu" {
                                    s.menu_find_probe(step+1,w,cx)
                                } else if kind == "routing" {
                                    s.find_routing_probe(step+1,w,cx)
                                } else {
                                    s.terminal_find_probe(step+1,w,cx)
                                };
                                if done {
                                    retries=0;step+=1;
                                }else{
                                    retries+=1;
                                    if retries>=60{
                                        eprintln!("Terminal find timeout step={} search={:?} field={} pane={} counts={:?}",step+1,s.search_terminal,s.search.search_focused(),s.shells[s.active].ready(),s.search.search_counts());
                                        cx.quit();
                                    } else {request_fixture_frame(w,cx);}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_SEARCH_TEST").is_some() {
                                if s.search_test_step(step+1,w,cx){
                                    retries=0;step+=1;
                                }else{
                                    retries+=1;
                                    let limit=if std::env::var_os("WB_SEARCH_CONFIRM").is_some(){600}else{80};
                                    if retries>=limit{
                                        s.search_test_failure(step+1);
                                        cx.quit();
                                    }
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_APPEARANCE_TEST").is_some() {
                                if s.appearance_probe(step+1,w,cx) {
                                    retries=0;
                                    step+=1;
                                } else {
                                    retries+=1;
                                    if retries>80 {
                                        s.appearance_failure(step+1);
                                        cx.quit();
                                    } else { request_fixture_frame(w,cx); }
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if let Some(kind) = std::env::var_os("WB_SERVICE_SPLITS") {
                                let timeout = kind == "timeout";
                                let done = if kind=="endpoint" {
                                    s.service_port_probe(step+1,w,cx)
                                } else if timeout {
                                    s.service_deadline_probe(step+1,&mut interrupt,w,cx)
                                } else if kind=="group-project" || kind=="group-tools" {
                                    s.group_probe(step+1,kind=="group-project",w,cx)
                                } else {
                                    s.service_probe(step+1,w,cx)
                                };
                                if done {
                                    if kind=="group-project"||kind=="group-tools"{eprintln!("Page group step={}",step+1);}
                                    retries=0;
                                    step+=1;
                                } else {
                                    retries+=1;
                                    let deadline_wait=timeout && step==5;
                                    if retries>if deadline_wait {450} else {70} {
                                        s.service_probe_timeout(step+1,w,cx);
                                        cx.quit();
                                    } else {
                                        if deadline_wait {
                                            return;
                                        }
                                        if retries==10 && !w.is_window_active() {
                                            cx.activate(true);
                                            w.activate_window();
                                        }
                                        request_fixture_frame(w,cx);
                                    }
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_LOG_TEST").is_some() {
                                if s.task_log_probe(step+1,w,cx) {
                                    retries=0;
                                    step+=1;
                                } else {
                                    retries+=1;
                                    if retries>70 {
                                        s.task_log_timeout(step+1);
                                        cx.quit();
                                    } else {request_fixture_frame(w,cx);}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_SYNTAX_TEST").is_some() {
                                if s.syntax_probe(step+1, retries, w, cx) {
                                    retries=0;
                                    step+=1;
                                } else {
                                    retries+=1;
                                    if retries>70 {
                                        eprintln!("Syntax timeout step={} error={:?}",step+1,s.browser.error);
                                        cx.quit();
                                    } else {request_fixture_frame(w,cx);}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_OUTLINE_TEST").is_some() {
                                if s.outline_pending(step+1,w,cx) {
                                    retries+=1;
                                    if retries>70{
                                        eprintln!("Outline timeout step={} ready={} symbols={} error={:?}",step+1,s.syntax.available,s.syntax.symbols.len(),s.browser.error);
                                        cx.quit();
                                    }else{request_fixture_frame(w,cx);}
                                }else{
                                    retries=0;
                                    step+=1;
                                    s.probe_outline(step,w,cx);
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_VIEWER_TEST").is_some() {
                                if s.viewer_probe(step+1,w,cx) {
                                    step+=1;
                                    retries=0;
                                } else {
                                    retries+=1;
                                    assert!(retries<60,"Viewer stalled step={} preview={} error={:?} failure={:?}",step+1,s.preview,s.browser.error,s.browser.preview_error);
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if let Ok(kind)=std::env::var("WB_PATH_TREE_TEST") {
                                if s.probe_path_tree(&kind,step+1,w,cx) {
                                    retries=0;
                                    step+=1;
                                } else {
                                    retries+=1;
                                    if retries>60 {
                                        eprintln!("Path tree timeout step={} filter={:?} selection={:?} doc={:?}",step+1,s.browser.filter,s.files.selection.items,s.browser.document.as_ref().map(|d|&d.path));
                                        cx.quit();
                                    }else{request_fixture_frame(w,cx);}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_TREE_DRAG_TEST").is_some() {
                                if s.drag_probe_waiting(step+1,w) {
                                    retries+=1;
                                    if retries>70{
                                        eprintln!("Drag fixture timeout step={} active={} error={:?}",step+1,w.is_window_active(),s.browser.error);
                                        cx.quit();
                                    }else{request_fixture_frame(w,cx);}
                                }else{
                                    retries=0;
                                    step+=1;
                                    s.drag_probe(step,w,cx);
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_TREE_TEST").is_some() && retries<80 && s.tree_probe_pending(step+1,cx){
                                retries+=1;
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_DIAGNOSTICS_TEST").is_some() && !s.update_control_ready(step+1,cx) {
                                retries+=1;
                                if retries>30{
                                    eprintln!("Update popup missing at {}",step+1-86);
                                    cx.quit();
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_DIAGNOSTICS_TEST").is_some() && !s.palette_ready(step+1) {
                                retries+=1;
                                if retries>80 {
                                    eprintln!("Markdown timeout step={} preview={} error={:?} web={:?} search={:?} stats={:?}",step+1,s.preview,s.browser.error,s.browser.preview_error,s.search_terminal,s.web.as_ref().map(|p|p.fixture_preview_stats(false)));
                                    cx.quit();
                                }
                                w.refresh();
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if git_draft && s.waiting_for_whole_menu(step+1-112,cx) {
                                retries+=1;
                                if retries>80 { eprintln!("Conflict menu timed out step={} visible={} pending={}",step+1-112,s.git.picker_active(),s.conflict.pending.is_some());cx.quit(); }
                                else {request_fixture_frame(w,cx);}
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if (s.conflict.responding || s.round.responding || s.sync.responding) && retries<70 { retries+=1;return; }
                            #[cfg(debug_assertions)]
                            if retries < 65 && (
                                matches!(step+1,96|104) && (s.modal==Some(Modal::FileBusy)
                                    || s.modal==Some(Modal::UpdateLinks) && !s.files.prompt.as_ref().is_some_and(|p|p.fixture_references("",None,0)))
                                || matches!(step+1,98|112) && matches!(s.modal,Some(Modal::UpdateLinks|Modal::FileBusy))
                            ) {
                                retries+=1;
                                return;
                            }
                            if step==137 && retries<80 && s.reload_pending_status(cx) {
                                retries+=1;
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_PICKERS_TEST").is_some() && s.picker_waiting(step + 1,cx) {
                                retries+=1;
                                if retries>80 {
                                    eprintln!("Picker timeout step={} loading={} writing={} review={}",step+1,s.git.loading,s.git.writing,s.git_review_open());
                                    cx.quit();
                                }else if retries.is_multiple_of(3) && !s.git.loading {
                                    request_fixture_frame(w, cx);
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if matches!(step+1,137|143|153|160|169) && std::env::var_os("WB_PANEL_TEST").is_some()
                                && retries<80 && s.config_fixture_waiting(step+1,cx)
                            {
                                retries+=1;
                                return;
                            }
                            #[cfg(debug_assertions)]
                            // The standalone sequence replays editing steps 750..755
                            // as steps 2..7. Its terminal receives focus at step 3.
                            if matches!(step+1,4|7) && std::env::var_os("WB_KEYS_TEST").is_some() {
                                let pane=&s.shells[s.active];
                                let focused=pane.view.focus_handle(cx).is_focused(w);
                                let key=w.is_window_active();
                                let responder=pane.fixture_key_target_ready();
                                if !key || !responder || !focused || !pane.ready() {
                                    if retries.is_multiple_of(20) {
                                        eprintln!("Keys waiting for active terminal step={} key={key} focused={focused} responder={responder} retry={retries}",step+1);
                                        pane.request_test_frame();
                                        request_fixture_frame(w,cx);
                                    }
                                    if retries==10 && !key && focused {
                                        cx.activate(true);
                                        w.activate_window();
                                    }
                                    retries+=1;
                                    if retries>=100 {
                                        eprintln!("Keys timeout waiting for active terminal");
                                        cx.quit();
                                    }
                                    return;
                                }
                                eprintln!("Keys target step={} gpui=true key=true responder=true retries={retries}",step+1);
                            }
                            #[cfg(debug_assertions)]
                            if retries < 50 && (git_leave && match step + 1 - 112 {
                                54|62|93|106|121|131 => s.git_prompt_open(),
                                18|30|38|48|72|83|97|111|124|137 => s.modal==Some(Modal::Unsaved),
                                _ => false,
                            } || git_draft && matches!(step+1-112,102|109|114) && matches!(s.modal, Some(Modal::Abort(..)))) {
                                retries+=1;
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if git_lists && retries<60 && s.git_lists_waiting((step+1u32).saturating_sub(112),cx) {
                                retries+=1;
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_REVIEW_SHOTS").is_some()
                                && (s.editor.saving || (step==55 && !s.browser.external.as_ref().is_some_and(Result::is_err))
                                    || (step==58 && !s.browser.external.as_ref().is_some_and(Result::is_ok)))
                                && retries<80 {retries+=1;return;}
                            if step >= 112
                                && (s.editor.saving || s.fonts.saving
                                    || s.settings.saving
                                    || s.round.loading
                                    || s.quick.loading
                                    || s.git.loading
                                    || s.git.timeline.searching()
                                    || s.git.writing
                                    || s.tools.loading
                                    || s.tools.config_pending
                                    || s.tools.scanning
                                    || (matches!(step, 455 | 477) && s.tools.running())
                                    || s.file_git.loading
                                    || s.conflict.loading
                                    || s.git.amend.loading
                                    || s.git.board.reviewing
                                    || s.git.returning.loading)
                                && retries < 80
                            {
                                retries += 1;
                                return;
                            }
                            if matches!(step + 1, 854 | 870 | 885 | 895)
                                && s.pages.current().is_some_and(|p| !p.ready())
                                && retries < 25
                            {
                                w.refresh();
                                s.shells[0].request_test_frame();
                                retries += 1;
                                return;
                            }
                            if std::env::var_os("WB_SPLIT_TEST").is_some()
                                && matches!(
                                    step + 1,
                                    3 | 9
                                        | 14
                                        | 16
                                        | 24
                                        | 33
                                        | 40
                                        | 46
                                        | 50
                                        | 51
                                        | 56
                                        | 65
                                        | 73
                                        | 78
                                        | 92
                                        | 101
                                )
                                && s.deck().is_some_and(|d| !d.ready())
                                && retries < 25
                            {
                                retries += 1;
                                w.refresh();
                                s.shells[0].request_test_frame();
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if retries < 60 && ((step+1==327 && s.modal==Some(Modal::Conflict) && !s.conflict.split_rendered(cx))
                                || (step+1==426 && s.modal==Some(Modal::FileHistory) && !s.file_git.split_rendered(cx))) {
                                retries+=1;
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if retries<60 && !s.clip_ready(step+1,cx){retries+=1;return;}
                            if s.modal==Some(Modal::FileHistory)&&!s.file_git.ready(cx)&&retries<60 {retries+=1;return;}
                            #[cfg(debug_assertions)]
                            if s.modal==Some(Modal::GitPages)&&!s.git_pages_ready(w,cx)&&retries<60 {retries+=1;return;}
                            #[cfg(debug_assertions)]
                            if s.modal==Some(Modal::Quick)&&!s.quick.ready(w,cx){
                                if retries<100 {retries+=1;return;}
                                eprintln!("Quick window timed out step={} loading={}",step+1,s.quick.loading);
                                cx.quit();
                                return;
                            }
                            if s.git_review_open()&&!s.git.reviews.ready(cx)&&retries<60 {retries+=1;return;}
                            if s.modal==Some(Modal::Round)&&!s.round.ready(cx)&&retries<60 {retries+=1;return;}
                            if s.modal==Some(Modal::Remotes)&&!s.sync.remote_ready(cx)&&retries<60 {retries+=1;return;}
                            #[cfg(debug_assertions)]
                            if matches!(step + 1, 373 | 396) && s.modal==Some(Modal::Remotes) && retries < 60 && !s.sync.remote_rendered(cx) {
                                retries+=1;
                                return;
                            }
                            if s.modal==Some(Modal::Sync)&&!s.sync.ready(cx)&&retries<60 {retries+=1;return;}
                            if s.git_sheet_open()&&!s.branch_ready(cx)&&retries<60{retries+=1;return;}
                            if matches!(s.modal,Some(Modal::Review|Modal::Restore(..)))&&!s.review_ready(cx)&&retries<60{retries+=1;return;}
                            #[cfg(debug_assertions)]
                            if matches!(s.modal, Some(Modal::FileColors|Modal::Fonts|Modal::Background))
                                && retries<80 && !s.style_ready(cx) {
                                retries+=1;
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if git_lists && list_picture != Some(step) && s.git_lists_picture((step+1u32).saturating_sub(112), cx) {
                                list_picture = Some(step);
                                return;
                            }
                            retries = 0;
                            step += 1;
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_TREE_TEST").is_some() {
                                s.probe_tree(step,w,cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_STRIP_TEST").is_some() {
                                s.probe_strip(step, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if type_test {
                                match step {
                                    669=>{
                                        let path=PathBuf::from("字体测试.rs");
                                        std::fs::write(s.session.root.join(&path),"中文变量 let num = 10; // 😀\ne\u{301}").unwrap();
                                        s.read_file(path,w,cx);
                                    }
                                    674=>{
                                        if !s.source.text().is_some_and(|t|t.starts_with("中文变量 let")) || s.unsaved() {return w.remove_window();}
                                    }
                                    675..=755=>s.check_editing(step,w,cx),
                                    756=>{
                                        if !s.unsaved() && s.source.text().is_some_and(|t|t.starts_with("中文变量 let") && t.ends_with('\u{301}')) {
                                            eprintln!("Editor face mixed=true preserved=true clean=true");
                                        }
                                        w.remove_window();
                                    }
                                    _=>{}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if git_leave {s.leave_probe(step-112,w,cx);return;}
                            #[cfg(debug_assertions)]
                            if git_draft {s.git_draft_check(step-112,w,cx);return;}
                            #[cfg(debug_assertions)]
                            if startup_test {
                                s.startup_probe(step - 112, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if git_lists {
                                s.git_lists_probe(step - 112, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if let Ok(port) = std::env::var("WB_PANEL_TEST") {
                                s.panel_check(step, port.parse().unwrap(), w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_INSPECTOR_TEST").is_some() {
                                s.inspector_check(step, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_DIAGNOSTICS_TEST").is_some() {
                                s.config_check(step,w,cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_SERVICE_TEST").is_some() {
                                s.service_check(step, w, cx);
                                return;
                            }
                            if std::env::var_os("WB_DOCUMENT_TEST").is_some() {
                                s.document_check(step, w, cx);
                                return;
                            }
                            if std::env::var_os("WB_DOCK_TEST").is_some() {
                                s.dock_check(step, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_READONLY_TEST").is_some() {
                                s.readonly_probe(step,w,cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_MANAGED_TEST").is_some() {
                                s.managed_check(step,w,cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_DROP_TEST").is_some() {
                                s.terminal_drop_check(step, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_WINDOW_UNDO_TEST").is_some() {
                                s.window_undo_check(step,w,cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_QUICK_TEST").is_some() {
                                s.quick_check(step, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_SCRIPT_TEST").is_some() {
                                if step % 6 == 1 {
                                    let n = step / 6 + 1;
                                    if (9..18).contains(&n) {
                                        return;
                                    }
                                    let n = n.min(9);
                                    let ok = s.shells[0].fixture_windows(n);
                                    eprintln!("Script window stage={n} valid={ok}");
                                    if !ok {
                                        cx.quit()
                                    } else if n == 9
                                        || n == 8 && std::env::var_os("WB_EVENT_TEST").is_none()
                                    {
                                        w.remove_window()
                                    }
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_TRANSFER_TEST").is_some(){s.transfer_check(step,w,cx);return;}
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_STYLE_TEST").is_some() || std::env::var_os("WB_STYLE_LAYOUT").is_some() {
                                s.style_check(step,w,cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_FULLSCREEN_TEST").is_some() {
                                s.fullscreen_check(step,w,cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_ORDINARY_TEST").is_some() {
                                s.ordinary_check(step, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_INTENTS_TEST").is_some() {
                                s.intent_check(step, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_KITTY_TEST").is_some() {
                                s.kitty_check(step, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_CLIP_TEST").is_some() {
                                s.clip_check(step, w, cx);
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_PICKERS_TEST").is_some() {
                                s.picker_check(step, w, cx);
                                return;
                            }
                            if std::env::var_os("WB_KEYS_TEST").is_some() {
                                match step {
                                    2..=7 => s.check_editing(step + 748, w, cx),
                                    #[cfg(debug_assertions)]
                                    8.. if std::env::var_os("WB_PINYIN_TABLE").is_some() => {
                                        let result=s.shells[s.active].fixture_pinyin_table(step-8);
                                        if result!=0 {
                                            let isolated=s.shells.iter().all(|pane| pane.keys().is_none()) && s.search_terminal.is_none();
                                            eprintln!("Pinyin table step={step} result={result} isolated={isolated}");
                                            w.remove_window();
                                        }
                                    }
                                    8 => w.remove_window(),
                                    _ => {}
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if std::env::var_os("WB_SPLIT_TEST").is_some() {
                                s.split_check(step, w, cx);
                                return;
                            }
                            s.check_editing(step,w,cx);
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if mode == Mode::RestoreFiles && let Ok(case) = std::env::var("WB_POSITION_TEST") {
                            if s.position_probe(&case, step, w, cx) {
                                retries = 0;
                                step += 1;
                            } else if retries >= 48 {
                                eprintln!("Position timeout case={case} step={step} preview={} selection={:?} y={}",s.preview,s.source.selection_utf16(),s.source.scroll_offset());
                                w.remove_window();
                            } else {
                                retries += 1;
                                request_fixture_frame(w, cx);
                            }
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if mode==Mode::Files && launch_request::check(s,step,w){step+=1;return;}
                        #[cfg(debug_assertions)]
                        if mode==Mode::Files && step==38 && retries<60 {
                            let stage=retries/12;
                            if s.check_search_sheet(stage,w,cx) {
                                retries=(stage+1)*12;
                                if retries==60 {eprintln!("Search modes=true folder_sheet=true cancel=true retained=true");}
                            }else{
                                retries+=1;
                                if retries.is_multiple_of(12) {eprintln!("Search failed stage={stage}");retries=60;}
                            }
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if mode == Mode::Files && step == 7 && retries < 21 {
                            if s.basket_frame_pending(8+retries,cx) {
                                if waiting.get_or_insert_with(std::time::Instant::now).elapsed()>Duration::from_secs(12){
                                    eprintln!("Basket timed out step={}",8+retries);
                                    cx.quit();
                                }
                                return;
                            }
                            waiting=None;
                            retries += 1;
                            s.check_basket(7 + retries, w, cx);
                            w.refresh();
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if mode == Mode::Files && step == 8 && retries < 5 {
                            if waiting.get_or_insert_with(std::time::Instant::now).elapsed()>Duration::from_secs(15) {
                                eprintln!("File failure timeout stage={retries}");
                                cx.quit();
                                return;
                            }
                            if s.check_open_failure(retries,w,cx) {
                                retries+=1;
                                if retries==5 {waiting=None;}
                            }
                            return;
                        }
                        if mode == Mode::Files
                            && matches!(step + 1, 29..=31)
                            && retries < 30
                            && !s.source.has_color(if step == 29 { 2050 } else { 0 })
                        {
                            retries += 1;
                            w.refresh();
                            terminal.request_test_frame();
                            return;
                        }
                        if mode == Mode::Files
                            && matches!(step, 21 | 26)
                            && !s.search.check_find(false)
                            && retries < 50
                        {
                            retries += 1;
                            return;
                        }
                        if mode == Mode::Files
                            && matches!(step + 1, 56 | 61 | 85)
                            && !terminal.ready()
                            && retries < 40
                        {
                            retries += 1;
                            terminal.request_test_frame();
                            w.refresh();
                            cx.notify();
                            return;
                        }
                        #[cfg(debug_assertions)]
                        if matches!(mode, Mode::Files | Mode::RestoreFiles) {
                            retries = 0;
                            step += 1;
                            s.check_files(step, w, cx);
                            return;
                        }
                        if mode == Mode::Secondary {
                            return;
                        }
                        if matches!(mode, Mode::Windows | Mode::RestoreWindows) {
                            #[cfg(debug_assertions)]
                            if let Ok(scenario)=std::env::var("WB_CATALOG_TEST") {
                                if retries>0 && retries.is_multiple_of(20) {
                                    s.catalog_progress(&scenario,step+1,w,cx);
                                }
                                if matches!(retries, 10 | 40) && !w.is_window_active() && cx.active_window().is_none() {
                                    // Re-issue the startup request only for a fresh,
                                    // solitary fixture. Restored window order and the
                                    // native first responder must be verified as found.
                                    let fresh = mode==Mode::Windows && step==0 && projects::windows(cx).len()==1;
                                    eprintln!("Catalog reactivate application {scenario} step={} fresh={fresh}",step+1);
                                    cx.activate(true);
                                    if fresh {w.activate_window();}
                                }
                                if s.catalog_probe(&scenario,step+1,w,cx) {
                                    retries=0;
                                    step+=1;
                                } else {
                                    retries+=1;
                                    if retries>=80 {
                                        eprintln!("Catalog timeout {scenario} step={} active={} key={:?} windows={}",step+1,w.is_window_active(),cx.active_window().map(|v|v.window_id()),projects::windows(cx).len());
                                        ordinary::restore::quit(cx);
                                    }
                                }
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if mode==Mode::Windows && matches!(step+1,9|10) && retries < 30 {
                                // AppKit delivers project activation after the menu has closed.
                                let active = cx.active_window();
                                let ready = if step+1 == 9 {
                                    active.is_some_and(|h|h!=w.window_handle() && projects::windows(cx).iter().any(|p| p.window_id()==h.window_id()))
                                } else {
                                    w.is_window_active() && active == Some(w.window_handle())
                                };
                                if !ready {
                                    if retries==10 && active.is_none() {cx.activate(true);}
                                    retries+=1;
                                    return;
                                }
                            }
                            #[cfg(debug_assertions)]
                            if mode==Mode::RestoreWindows && step+1 == 5 && retries < 70
                                && !(w.is_window_active() && cx.active_window() == Some(w.window_handle())
                                    && terminal.fixture_key_target_ready()
                                    && cx.window_stack().is_some_and(|stack|stack.first()==Some(&w.window_handle()))) {
                                // Re-activate the test application only. Let AppKit restore
                                // its own window order and first responder.
                                if matches!(retries,10 | 40) && cx.active_window().is_none() {
                                    cx.activate(true);
                                }
                                retries+=1;
                                return;
                            }
                            if matches!(
                                (mode, step + 1),
                                (Mode::Windows, 2 | 17) | (Mode::RestoreWindows, 5)
                            ) && !terminal.ready()
                                && retries < 40
                            {
                                if retries == 0 {
                                    eprintln!(
                                        "Window awaiting frame step={} focused={} active={}",
                                        step + 1,
                                        terminal.view.focus_handle(cx).is_focused(w),
                                        w.is_window_active()
                                    );
                                }
                                retries += 1;
                                w.refresh();
                                cx.notify();
                                return;
                            }
                            retries = 0;
                            step += 1;
                            s.check_windows(step, w, cx);
                            return;
                        }
                        if mode == Mode::HandsOn {
                            step += 1;
                            if step % 5 == 1 {
                                terminal.keyboard_check();
                                eprintln!("M0 keyboard size={size:?} ready={}", terminal.ready());
                            }
                            if step > 2800 {
                                w.remove_window();
                            }
                            return;
                        }
                        if mode == Mode::Bulk {
                            #[cfg(debug_assertions)]
                            if step==11 && std::env::var_os("WB_SCROLL_LAYOUT").is_some() {
                                if s.shells[1].probe(c"M0-END-100000",c"unexpected",false) {
                                    eprintln!("Scroll layout lines=100000 drag_top=true returned_tail=true");
                                }
                                w.remove_window();
                                return;
                            }
                            #[cfg(debug_assertions)]
                            if matches!(step,11|20) {
                                // Check both sides of cancel. A receiving NSView can
                                // still be first responder in an inactive application.
                                let key=w.is_window_active();
                                let ready=terminal.ready();
                                let input=terminal.fixture_key_target_ready();
                                if !key || !ready || !input {
                                    if retries.is_multiple_of(20) {
                                        eprintln!("Composition waiting step={step} key={key} ready={ready} input={input} retry={retries}");
                                        terminal.request_test_frame();
                                        request_fixture_frame(w,cx);
                                    }
                                    // Re-activate only the fixture's own window. Never
                                    // reset focus to hide a broken responder after cancel.
                                    if retries==10 && !key && ready {
                                        cx.activate(true);
                                        w.activate_window();
                                    }
                                    retries+=1;
                                    if retries>=120 {
                                        eprintln!("Composition timeout waiting for key window step={step}");
                                        w.remove_window();
                                    }
                                    return;
                                }
                                eprintln!("Composition target step={step} gpui=true responder=true key=true retries={retries}");
                            }
                            #[cfg(debug_assertions)]
                            if matches!(step,6|7) {request_fixture_frame(w,cx);}
                            if matches!(step, 7 | 17 | 43) && !terminal.ready() && retries < 40 {
                                w.refresh();
                                retries += 1;
                                return;
                            }
                            retries = 0;
                            step += 1;
                            s.check_bulk(step, w, cx);
                            return;
                        }
                        if mode == Mode::CliTest {
                            // TUI paint and timer events run independently of PTY creation.
                            if matches!(step,9|43) && std::env::var_os("WB_LOCAL_COMPOSER").is_some()
                                && (terminal.session_footer().is_none() || !s.verified) {
                                retries+=1;
                                if retries>=100 {
                                    eprintln!("CLI not ready step={step} verified={} session={} visible={}",s.verified,terminal.session_footer().is_some(),terminal.codex_visible());
                                    w.remove_window();
                                }
                                return;
                            }
                            retries=0;
                            step += 1;
                            s.check_cli(step, w, cx);
                            return;
                        }
                        if mode == Mode::Ime {
                            if step == 0 && !terminal.ready() && retries < 20 {
                                retries += 1;
                                return;
                            }
                            if step > 3900 {
                                w.remove_window();
                                return;
                            }
                            if step > 0 && (!s.shells[0].ready() || s.active != 0) {
                                #[cfg(debug_assertions)]
                                if std::env::var_os("WB_PINYIN_KEYS").is_some() {
                                    w.remove_window();
                                    return;
                                }
                                step += 1;
                                return;
                            }
                            let result = s.shells[0].ime_step(step);
                            if result != 0 {
                                eprintln!("IME step={step} result={result}");
                                w.remove_window();
                            }
                            step += 1;
                            return;
                        }
                        if smoke {
                            // WebKit finishes asynchronously even after the frame is visible.
                            if step == 10 && !s.search.check_find(false) && retries < 50 {
                                retries += 1;
                                return;
                            }
                            // Check actual Ghostty metrics after the AppKit frame is committed.
                            if matches!(step, 4 | 11)
                                && retries < 40
                                && (size[1] <= s.initial_rows
                                    || (step == 11 && size[1] >= s.expanded_rows))
                            {
                                terminal.request_test_frame();
                                w.refresh();
                                cx.notify();
                                retries += 1;
                                return;
                            }
                            // Wait for GPUI's compositor to show the selected native view.
                            // Never inject into a hidden view or force AppKit to accept focus.
                            if matches!(step + 1, 2 | 4 | 14..=113) && !terminal.ready() {
                                retries += 1;
                                if retries >= 30 {
                                    eprintln!(
                                        "M0 focus timeout step={} active={}",
                                        step + 1,
                                        w.is_window_active()
                                    );
                                    w.remove_window();
                                } else {
                                    // macOS may suspend display callbacks for covered windows.
                                    w.refresh();

                                    cx.notify();
                                }
                                return;
                            }
                            retries = 0;
                            step += 1;
                            s.smoke_step(step, mode, w, cx);
                        } else {
                            s.capture_sessions(cx)
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        if matches!(
            mode,
            Mode::Ordinary | Mode::Interactive | Mode::Files | Mode::EditTest
        ) || projects::window_find_probe(mode)
        {
            cx.spawn(async move |_, cx| {
                let mut delay = 40;
                loop {
                    wait_for_activity(
                        &fast_events,
                        cx.background_executor().timer(Duration::from_millis(delay)),
                    )
                    .await;
                    if host_window
                        .update(cx, |s, w, cx| {
                            if poll_editor_fast {
                                s.poll_editor(cx);
                            }
                            if project_poll {
                                // Consume completed holds without waiting for the slow status timer.
                                s.poll_project(w, cx);
                                s.poll_files(w, cx);
                                s.watch_preview_result(cx);
                            }
                            s.poll_query(w, cx);
                            delay = if !adaptive_poll
                                || s.modal.is_some()
                                || s.editor.composing
                                || s.drag.is_some()
                            {
                                40
                            } else if !w.is_window_active() && !w.is_visible() {
                                // Occluded previews and Git inspectors do not
                                // need input-speed fallback polling either.
                                400
                            } else if s.search_terminal.is_some() || s.preview || s.git.visible {
                                40
                            } else if !w.is_window_active() {
                                400
                            } else {
                                100
                            };
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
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
            expanded_rows: 0,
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

    fn check_bulk(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let end = c"M0-END-100000";
        match step {
            6 => self.act(Op::Tab(1), w, cx),
            8 => {
                if !self.shells[1].probe(end, c"unexpected", false)
                    || !self.shells[1].scroll_test(true)
                {
                    eprintln!("bulk missing tail");
                    w.remove_window();
                }
            }
            10 => {
                if !self.shells[1].probe(c"", end, false) || !self.shells[1].scroll_test(false) {
                    eprintln!("bulk top failed");
                    w.remove_window();
                }
            }
            12 => {
                if !self.shells[1].probe(end, c"unexpected", false) {
                    w.remove_window();
                    return;
                }
                eprintln!("M0 background=100000 scroll=true tail=true");
                self.act(Op::Quit, w, cx);
            }
            14 => {
                if self.modal != Some(Modal::Quit) {
                    w.remove_window();
                    return;
                }
                self.act(Op::Escape, w, cx);
            }
            18 => {
                if !self.shells[1].ready() || !self.shells[1].probe(c"resume", c"unexpected", true)
                {
                    eprintln!("focus lost");
                    w.remove_window();
                }
            }
            21 => {
                if !self.shells[1].probe(c"resume", c"unexpected", false) {
                    w.remove_window();
                    return;
                }
                eprintln!("M0 cancelled_quit=true");
                self.shells[1].repeat_test();
            }
            26 => {
                if !self.shells[1].probe(c"jjjjjjjj", c"jjjjjjjjj", false) {
                    eprintln!("M0 repeat failed");
                    w.remove_window();
                    return;
                }
                if self.shells[1].probe(c"中文🙂é", c"quxiao", false)
                    || self.shells[1].probe(c"中文🙂é", c"quxiao", false)
                {
                    eprintln!("Composition committed=true split_emoji=true combining=true");
                }
                eprintln!("M0 repeats=8");
                self.act(Op::Tab(0), w, cx);
                self.shells[1] = self.engine.pane(Kind::Exit, w, cx).into();
            }
            33 => {
                if !self.shells[1].exited() {
                    eprintln!("exit missing");
                    w.remove_window();
                    return;
                }
                self.act(Op::Tab(1), w, cx);
            }
            44 => {
                if !self.shells.iter().any(|d| d.exited()) && self.shells[1].ready() {
                    eprintln!("M0 abnormal_exit=true restarted=true");
                }
                w.remove_window();
            }
            _ => {}
        }
    }
    fn check_cli(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let local = std::env::var_os("WB_LOCAL_COMPOSER").is_some();
        match step {
            1 => self.act(Op::Tab(2), w, cx),
            2..=9 if self.shells.len() != 3 || self.shells[2].exited() => {
                eprintln!("CLI launch failed {}", self.notice);
                w.remove_window();
            }
            10 => {
                if self.shells.len() != 3 || !self.shells[2].codex_visible() || !self.verified {
                    eprintln!("CLI target={} tui=false", self.verified);
                    w.remove_window();
                    return;
                }
                let path = self.cli.as_deref().unwrap();
                let Some(id) = self.shells[2].draft_target(&self.engine, path) else {
                    w.remove_window();
                    return;
                };
                if self.shells[1].insert_draft(&self.engine, path, id, "拒绝普通终端")
                    || self.shells[2].insert_draft(
                        &self.engine,
                        std::path::Path::new("/bin/sh"),
                        id,
                        "拒绝路径不匹配",
                    )
                    || self.shells[2].insert_draft(&self.engine, path, id, "拒绝换行\r")
                {
                    w.remove_window();
                    return;
                }
                self.cli_probe_target = Some(id);
                #[cfg(debug_assertions)]
                self.probe_checkpoint(true);
                eprintln!("CLI target=true tui=true guarded=true");
                self.act(Op::Draft, w, cx);
                self.act(Op::Escape, w, cx);
                if self.modal.is_some() || !self.notice.is_empty() {
                    w.remove_window();
                    return;
                }
                self.act(Op::Draft, w, cx);
                self.act(Op::Copy, w, cx);
                if self.notice != tr("已复制草稿") {
                    w.remove_window();
                    return;
                }
                eprintln!("CLI cancel=true private_copy=true");
                self.act(Op::Tab(1), w, cx);
            }
            11 => {
                if self.verified || self.active != 1 {
                    w.remove_window();
                    return;
                }
                self.act(Op::Tab(2), w, cx);
            }
            12 => {
                if !self.verified || !self.shells[2].codex_visible() {
                    w.remove_window();
                    return;
                }
                if local {
                    self.tools.visible = true;
                    self.shells[2].show(false);
                    self.act(Op::Draft, w, cx);
                    eprintln!("CLI session_visible={}", self.draft_target.is_some());
                    self.draft = "Workbench草稿验证42".into();
                    self.act(Op::Insert, w, cx);
                    eprintln!("CLI local queued={}", self.modal.is_none());
                    if self.modal.is_none() && !self.tools.visible && self.active == 2 {
                        eprintln!("CLI task_primary=true returned=true");
                    }
                    return;
                }
                if !self
                    .cli
                    .as_deref()
                    .is_some_and(|p| self.shells[2].interrupt_test(p))
                {
                    w.remove_window();
                }
            }
            17 if local => {
                if self.modal.is_none()
                    && self.shells[2].probe(c"Workbench草稿验证42", c"拒绝", false)
                {
                    eprintln!("CLI composer=true inserted=true preserved=true");
                }
                self.act(Op::Tab(3), w, cx);
            }
            44 if local => {
                let path = self.cli.as_deref().unwrap();
                let a = &self.shells[2];
                let Some(b) = self.shells.get(3) else {
                    w.remove_window();
                    return;
                };
                let Some(first) = a.draft_target(&self.engine, path) else {
                    w.remove_window();
                    return;
                };
                eprintln!(
                    "CLI second_verified={} second_footer={}",
                    self.verified,
                    b.session_footer().is_some()
                );
                if !self.verified
                    || a.session_footer().is_none()
                    || b.session_footer().is_none()
                    || a.session_footer() == b.session_footer()
                    || b.insert_draft(&self.engine, path, first, "拒绝跨进程")
                    || !b.probe(c"", c"Workbench草稿验证42", false)
                {
                    w.remove_window();
                    return;
                }
                self.act(Op::Draft, w, cx);
                self.draft = "第二会话草稿84".into();
                if let Some((_, session)) = &mut self.draft_target {
                    *session = self.shells[2].session_footer().unwrap_or_default();
                }
                self.act(Op::Insert, w, cx);
                if self.modal != Some(Modal::Draft) || self.draft_target.is_some() {
                    w.remove_window();
                    return;
                }
                self.act(Op::Escape, w, cx);
                self.collect_item(basket::Item::diff("a.rs", "+中文"), cx);
                self.act(Op::Basket, w, cx);
            }
            #[cfg(debug_assertions)]
            50 if local => {
                self.probe_basket_insert(cx);
            }
            58 if local => {
                if self.basket.request.is_empty()
                    && self.basket.input.is_none()
                    && self.basket.items.len() == 1
                    && self.draft.contains("第二会话草稿84")
                    && self.draft.contains("+中文")
                    && self.shells[3].view.focus_handle(cx).is_focused(w)
                {
                    eprintln!("CLI basket=true request_reset=true retained=true focus=true");
                }
                if self.modal.is_none()
                    && self.shells[3].probe(c"第二会话草稿84", c"Workbench草稿验证42", false)
                    && self.shells[2].probe(c"Workbench草稿验证42", c"第二会话草稿84", false)
                {
                    eprintln!("CLI two_sessions=true stale_refused=true isolated=true");
                }
                self.act(Op::Tab(1), w, cx);
            }
            59 if local => {
                self.act(Op::Draft, w, cx);
                if !self.draft_redirected() || self.draft_tab(&Modal::Draft) != Some(2) {
                    eprintln!("CLI no project target from shell");
                    w.remove_window();
                    return;
                }
                self.act(Op::Escape, w, cx);
                if self.active != 1 || self.modal.is_some() {
                    w.remove_window();
                    return;
                }
                self.act(Op::Draft, w, cx);
                self.draft = "主会话填入63".into();
            }
            60 if local => self.act(Op::Insert, w, cx),
            62 if local => {
                if self.active == 2
                    && self.modal.is_none()
                    && self.shells[2].view.focus_handle(cx).is_focused(w)
                    && self.shells[2].probe(c"主会话填入63", c"第二会话草稿84", false)
                    && self.shells[1].probe(c"", c"主会话填入63", false)
                    && self.shells[3].probe(c"第二会话草稿84", c"主会话填入63", false)
                {
                    eprintln!("CLI shell_primary=true cancel_preserved=true isolated=true");
                }
            }
            63..=65 if local => {
                for pane in &self.shells[2..] {
                    pane.interrupt_test(self.cli.as_deref().unwrap());
                }
            }
            24 if local => {}
            27 if local => {}
            24 | 76 => {
                let cli = self.cli.as_deref().unwrap();
                let old = self.cli_probe_target.unwrap();
                let returned = self.shells[2..].iter().all(|pane| {
                    !pane.exited()
                        && pane.verified(std::path::Path::new("/bin/zsh"))
                        && pane.draft_target(&self.engine, cli).is_none()
                        && !pane.insert_draft(&self.engine, cli, old, "拒绝旧会话草稿")
                });
                if self.verified || !returned {
                    eprintln!(
                        "CLI shell return failed verified={} exited={}",
                        self.verified,
                        self.shells[2].exited()
                    );
                    w.remove_window();
                    return;
                }
                if self.modal.is_some() || self.active != 2 {
                    eprintln!("CLI unexpected state before exit active={}", self.active);
                    w.remove_window();
                    return;
                }
                if local {
                    self.shells.pop();
                }
                #[cfg(debug_assertions)]
                self.probe_checkpoint(false);
                eprintln!("CLI exited=true shell_return=true stale_refused=true");
                self.act(Op::Tab(0), w, cx);
                self.shells.pop();
            }
            27 | 79 => {
                if !self.verified
                    && self.shells.len() == 2
                    && self.shells.iter().all(|p| {
                        p.probe(c"", c"resources/welcome.html", false)
                            && p.probe(c"", c"Workbench草稿验证42", false)
                    })
                {
                    eprintln!("CLI switched=true closed=true shell_clean=true");
                }
                w.remove_window();
            }
            _ => {}
        }
    }
    fn smoke_step(&mut self, step: u32, mode: Mode, w: &mut Window, cx: &mut Context<Self>) {
        macro_rules! require {
            ($ok:expr) => {
                if !$ok {
                    eprintln!("M0 failed step={step} check={}", stringify!($ok));
                    w.remove_window();
                    return;
                }
            };
        }
        let a = c"alpha-中文";
        let b = c"beta-独立";
        match step {
            2 => {
                self.initial_rows = self.shells[0].metrics()[1];
                require!(self.shells[0].probe(a, b, true));
                self.act(Op::Tab(1), w, cx);
            }
            4 => {
                require!(self.shells[1].probe(b, a, true));
                self.act(Op::ToggleTop, w, cx);
            }
            5 => {
                self.expanded_rows = self.shells[1].metrics()[1];
                eprintln!(
                    "Resize initial={} hidden={} metrics={:?}",
                    self.initial_rows,
                    self.top_hidden,
                    self.shells[1].metrics()
                );
                require!(self.top_hidden && self.expanded_rows > self.initial_rows);
                self.act(Op::ToggleTop, w, cx);
                self.layout.top = 0.40;
                self.drag = Some((Drag::Height, chrome::DragStart::default()));
                cx.notify();
            }
            6 => {
                self.act(Op::Tab(0), w, cx);
                self.act(Op::Info, w, cx);
            }
            7 => {
                require!(self.drag.is_none() && self.modal == Some(Modal::Info));
                self.act(Op::Escape, w, cx);
                self.act(Op::File(1), w, cx);
            }
            8 => {
                self.act(Op::Find, w, cx);
                require!(self.search.check_find(true));
            }
            9 => {
                self.act(Op::Escape, w, cx);
                self.act(Op::File(0), w, cx);
            }
            10 => {
                self.act(Op::Find, w, cx);
                self.search.check_find(true);
            }
            11 => {
                require!(self.search.check_find(false));
                self.act(Op::Escape, w, cx);
                eprintln!("M0 source+web=true");
            }
            12 => {
                let pass = self.shells[0].probe(a, b, false)
                    && self.shells[1].probe(b, a, false)
                    && self
                        .shells
                        .iter()
                        .all(|p| p.metrics()[0] > 0 && !p.exited());
                eprintln!(
                    "M0 isolation={} sizes={:?} {:?}",
                    pass,
                    self.shells[0].metrics(),
                    self.shells[1].metrics()
                );
                let rows = self.shells[0].metrics()[1];
                eprintln!(
                    "M0 rows initial={} hidden={} restored={rows}",
                    self.initial_rows, self.expanded_rows
                );
                require!(
                    pass && self.initial_rows > 0
                        && self.initial_rows < rows
                        && rows < self.expanded_rows
                );
                eprintln!("M0 hide_restore=true drag_cancelled=true");
                eprintln!("M0 resize=true");
                if mode == Mode::Smoke {
                    self.layout.sidebar = 0.35;
                    self.layout.top = 0.55;
                    self.persist_layout();
                    w.remove_window();
                }
            }
            13 => self.act(Op::Tab(1), w, cx),
            14..=113 => {
                let n = self.active;
                let tag = std::ffi::CString::new(format!(
                    "{}-{step}",
                    if n == 0 {
                        "alpha-中文"
                    } else {
                        "beta-独立"
                    }
                ))
                .unwrap();
                require!(self.shells[n].probe(&tag, if n == 0 { b } else { a }, true));
                if step != 113 {
                    self.act(Op::Tab(1 - n), w, cx);
                }
            }
            114..=213 => {
                if step == 114 {
                    require!(
                        self.shells[0].probe(c"alpha-中文-113", b, false)
                            && self.shells[1].probe(c"beta-独立-112", a, false)
                    );
                    eprintln!("M0 switches=100 buffers=true");
                }
                self.shells[0] = self.engine.pane(Kind::Terminal, w, cx).into();
                self.act(Op::Tab(0), w, cx);
            }
            214 => {
                require!(self.shells[1].probe(c"beta-独立-112", a, false));
                w.remove_window();
            }
            _ => {}
        }
    }
    fn doc(&self) -> &Pane {
        if self.tools.visible {
            &self.tools.view
        } else if self.git.visible {
            &self.git.view
        } else if self.preview {
            self.web.as_ref().unwrap_or(&self.source)
        } else {
            &self.source
        }
    }
    fn draft_tab(&self, modal: &Modal) -> Option<usize> {
        if !matches!(modal, Modal::Draft | Modal::Basket)
            || self.pages.closed[0]
            || self.pages.selected.is_some()
        {
            return None;
        }
        // Respect an explicitly selected Codex session, even if it has since
        // exited or its split changed. Never redirect such a draft elsewhere.
        if !self.tools.visible {
            let selected_codex = match self.mode {
                Mode::Interactive | Mode::Files => {
                    self.terminals.tabs.get(self.active)?.codex
                        || self.cli.as_deref().is_some_and(|cli| {
                            self.shells[self.active].observed_process(cli).is_some()
                        })
                }
                Mode::CliTest => matches!(self.active, 2 | 3),
                _ => return None,
            };
            if selected_codex {
                // The observation can precede the next 3-second layout
                // checkpoint. Require the actual pane, executable and footer
                // at preview, and again at confirmation.
                return self
                    .shells
                    .get(self.active)?
                    .primary()
                    .then_some(self.active);
            }
        }
        // A shell or service itself is never a destination. The project
        // primary is stable by ID across reordering, not by array position.
        let index = match self.mode {
            Mode::Interactive => self
                .terminals
                .tabs
                .iter()
                .position(|t| t.id == 0 && t.codex)?,
            Mode::CliTest => 2,
            _ => return None,
        };
        self.shells.get(index)?.primary().then_some(index)
    }
    fn draft_redirected(&self) -> bool {
        self.draft_target.is_some()
            && (self.tools.visible
                || self
                    .modal
                    .as_ref()
                    .and_then(|m| self.draft_tab(m))
                    .is_some_and(|i| i != self.active))
    }
    fn open_modal(&mut self, modal: Modal, w: &mut Window, cx: &mut Context<Self>) {
        if !modal.begin_close_alert(self, w, cx) {
            return;
        }
        self.dismiss_git_options(w, cx);
        if self.modal.is_none() {
            self.previous = w.focused(cx);
        }
        self.draft_target = self.draft_tab(&modal).and_then(|i| {
            let pane = &self.shells[i];
            pane.draft_target(&self.engine, self.cli.as_deref()?)
                .zip(pane.session_footer())
        });
        self.cancel_tab_drag();
        self.files.drag = None;
        self.modal = Some(modal);
        self.drag = None;
        self.modal_focus.focus(w, cx);
        if self.modal == Some(Modal::Quick) {
            self.open_quick_host(w, cx);
        }
        if self.git_sheet_open() {
            self.open_branch(w, cx);
        }
        if matches!(self.modal, Some(Modal::Restore(..))) {
            self.show_restore(w, cx);
        }
        cx.notify();
    }
    fn reserve_pane(pane: &Pane) {
        menu::reserve(pane);
        pane.view.reserve_action::<ShowFiles>();
        pane.view.reserve_action::<ShowGit>();
        pane.view.reserve_action::<Find>();
        pane.view.reserve_action::<NextMatch>();
        pane.view.reserve_action::<PreviousMatch>();
        pane.view.reserve_action::<ToggleFull>();
        pane.view.reserve_action::<First>();
        pane.view.reserve_action::<Second>();
        pane.view.reserve_action::<Quit>();
        pane.view.reserve_action::<CloseWindow>();
        pane.view.reserve_action::<Info>();
    }
    fn clear_find(&mut self) {
        self.discard_parked_document();
        self.end_active_find();
    }

    fn end_active_find(&mut self) {
        self.readonly_info = None;
        if self.find_bar.native && self.source.find_source(SourceFind::Visible) {
            self.source.find_source(SourceFind::Hide);
        }
        self.find_bar = Default::default();
        if let Some(query) = self.search.preview_query() {
            self.browser.preview_query = query;
        }
        self.search.search_in(None, "", "");
        self.search_terminal = None;
        self.search_origin = None;
    }
    fn open_search(&mut self, terminal: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.open_search_with(terminal, "", w, cx);
    }

    fn open_search_with(
        &mut self,
        terminal: bool,
        needle: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_split(w, cx);
        if !terminal
            && self.file_find_available()
            && (self.picture_preview() || (!self.preview && self.source.composing()))
        {
            return;
        }
        if terminal {
            let Some(deck) = self.deck() else { return };
            self.switch_find(&deck.view.focus_handle(cx), w, cx);
        } else if self.file_find_available() || self.search_terminal == Some(true) {
            self.switch_find(&self.doc().view.focus_handle(cx), w, cx);
        }
        // A service role can be empty while another role, the task log
        // and the workspace shell all still have live, hidden views.
        let target: &Pane = if terminal {
            let Some(deck) = self.deck() else { return };
            deck
        } else {
            if self.tools.visible && !self.tools.tasks_visible {
                return;
            }
            if self.git.visible
                && self.git.preview.as_ref().is_some_and(|p| p.sides.is_some())
                && self.git.theirs.view.focus_handle(cx).is_focused(w)
            {
                &self.git.theirs
            } else {
                self.doc()
            }
        };
        if target.needs_launch() {
            return;
        }
        let focus = target.view.focus_handle(cx);
        let preview = !terminal && self.preview && self.file_find_available();
        let mounted = preview && self.shows_document_find();
        if self.search_terminal != Some(terminal)
            || (!self.search.view.focus_handle(cx).is_focused(w)
                && self.search_origin.as_ref() != Some(&focus))
        {
            if self.find_bar.native {
                self.source.find_source(SourceFind::Hide);
            }
            let label = if terminal {
                tr("搜索")
            } else {
                tr("在文档中查找")
            };
            let previous = self.search.preview_query();
            self.search.search_in(
                Some(target),
                label,
                if terminal {
                    needle
                } else {
                    &self.browser.preview_query
                },
            );
            if let Some(query) = previous {
                self.browser.preview_query = query;
            }
            self.find_bar = Default::default();
            self.search_origin = Some(focus);
            self.search_terminal = Some(terminal);
        } else if terminal && !needle.is_empty() {
            self.search.find_terminal_needle(needle);
        } else if terminal {
            // Reopening a retained SurfaceSearchOverlay by command selects
            // the query for replacement. Mouse and split focus stay separate.
            self.search.select_find_text();
        }
        if !terminal
            && self.browser.document.is_some()
            && !self.git.visible
            && !self.tools.visible
            && !self.preview
            && !self.top_hidden
        {
            self.source.view.focus_handle(cx).focus(w, cx);
            self.find_bar.native = self.source.find_source(SourceFind::Show);
        }
        if !self.find_bar.native {
            if preview {
                let page =
                    self.doc().view.focus_handle(cx).is_focused(w) || w.focused(cx).is_none();
                let field = self.search.view.focus_handle(cx).is_focused(w);
                if !self.browser.preview_focus.show(
                    mounted,
                    page,
                    field,
                    self.search.preview_query(),
                ) {
                    if w.focused(cx).is_none() {
                        let container = cx.focus_handle();
                        container.focus(w, cx);
                        self.find_bar.container = Some(container);
                    }
                    cx.notify();
                    return;
                }
                self.search.select_find_text();
            }
            let field = self.search.view.focus_handle(cx);
            let entering_terminal = terminal && !field.is_focused(w);
            field.focus(w, cx);
            if entering_terminal {
                // The first responder cannot enter an overlay that has not
                // been mounted yet. Present once before AppKit delivers the
                // next key, after the current Workbench update has returned.
                #[cfg(debug_assertions)]
                let check = (self.mode == Mode::EditTest
                    && std::env::var("WB_TERM_FIND").as_deref() == Ok("1"))
                .then(|| cx.entity().downgrade());
                w.defer(cx, move |w, cx| {
                    if field.is_focused(w) && w.is_window_active() {
                        let arena = w.draw(cx);
                        w.present_if_needed();
                        arena.clear(cx);
                        #[cfg(debug_assertions)]
                        if let Some(handle) = check.and_then(|handle| handle.upgrade()) {
                            let state = handle.read(cx);
                            let ready = state.search_terminal == Some(true)
                                && state.search.search_focused();
                            eprintln!("Find immediate_responder={ready}");
                            if !ready {
                                w.remove_window();
                            }
                        }
                    }
                });
            }
        }
        cx.notify();
    }
    fn act(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        self.resume_quit = None;
        // A command may switch the selected deck before the mouse comes up.
        if self.end_grab(None, w, cx) && matches!(op, Op::Escape) {
            return;
        }
        if self.route_appearance(op, w, cx)
            || self.route_branch(op, w, cx)
            || self.route_quick(op, w, cx)
            || self.route_conflict(op, w, cx)
            || self.route_sync(op, w, cx)
            || self.route_round(op, w, cx)
            || self.route_file_history(op, w, cx)
            || self.route_review(op, w, cx)
        {
            return;
        }
        if self.modal == Some(Modal::Moving) {
            return;
        }
        if self.dismiss_git_options(w, cx) && matches!(op, Op::Escape | Op::Confirm) {
            return;
        }
        if self.modal == Some(Modal::TerminalClipboard) {
            self.finish_clip(op, w, cx);
            return;
        }
        if matches!(op, Op::Quit | Op::AlternateQuit) && self.modal.is_some() {
            self.quit_from_sheet(op, w, cx);
            return;
        }
        if self.modal.is_none() {
            self.sync_split(w, cx);
        }
        if self.mode == Mode::Ordinary
            && matches!(op, Op::Info | Op::ChooseCodex | Op::Finder | Op::Save)
        {
            return;
        }
        if matches!(self.modal, Some(Modal::Appearance | Modal::Background)) {
            match op {
                Op::Escape | Op::Close => self.close_background(w, cx),
                Op::Theme(a) => self.theme_action(a, w, cx),
                Op::Font(a) => self.font_action(a, w, cx),
                Op::Color(a) => self.color_action(a, w, cx),
                Op::Confirm if self.modal == Some(Modal::Background) => {
                    self.theme_action(theme::Action::Apply, w, cx)
                }
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::Fonts) {
            match op {
                Op::Escape | Op::Close => self.close_fonts(w, cx),
                Op::Font(action) => self.font_action(action, w, cx),
                Op::Confirm => self.font_action(fonts::Action::Apply, w, cx),
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::FileColors) {
            match op {
                Op::Escape | Op::Close => self.close_colors(w, cx),
                Op::Color(action) => self.color_action(action, w, cx),
                Op::Confirm => self.color_action(appearance::Action::Apply, w, cx),
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::FileHistory) {
            if matches!(op, Op::Escape | Op::Close) {
                self.close_file_history(w, cx);
            }
            return;
        }
        if self.modal == Some(Modal::Round) {
            match op {
                Op::Escape | Op::Close => self.close_round(w, cx),
                Op::Round(action) => self.round_action(action, w, cx),
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::Quick) {
            match op {
                Op::Close | Op::Quick => return self.act(Op::Escape, w, cx),
                Op::RefreshGit => return self.refresh_quick(cx),
                Op::Git => {
                    self.act(Op::Escape, w, cx);
                    self.select_workspace_pane(true, w, cx);
                    return;
                }
                Op::Escape => self.quick.close_host(cx),
                _ => return,
            }
        }
        if self.modal == Some(Modal::Configuration) {
            return self.config_action(op, w, cx);
        }
        if self.modal == Some(Modal::Remotes) {
            match op {
                Op::Sync(action) => self.sync_op(action, w, cx),
                Op::Escape | Op::Close => self.close_remotes(w, cx),
                _ => {}
            }
            return;
        }
        if self.modal == Some(Modal::Sync) {
            match op {
                Op::Sync(action) => return self.sync_op(action, w, cx),
                Op::Escape if !self.git.writing => {
                    self.sync.close_host(cx);
                    self.git.generation += 1;
                    self.git.loading = false;
                }
                _ => return,
            }
        }
        if self.modal == Some(Modal::Conflict) {
            match op {
                Op::Conflict(action) => self.conflict_op(action, w, cx),
                Op::Escape | Op::Close => self.conflict_op(git::ConflictOp::Close, w, cx),
                Op::Confirm => self.conflict_op(git::ConflictOp::Confirm, w, cx),
                _ => {}
            }
            return;
        }
        if let Some(Modal::Ref(action)) = self.modal {
            if matches!(action, git::RefOp::Push(_)) {
                if self.git.writing {
                    return;
                }
                if matches!(op, Op::Escape) {
                    self.close_tag_review(cx);
                } else if !matches!(op, Op::Confirm | Op::Ref(git::RefOp::Push(_))) {
                    return;
                }
            }
            match op {
                Op::Confirm => return self.submit_ref(action, w, cx),
                Op::Ref(next) => return self.ref_op(next, w, cx),
                Op::Escape => {}
                _ => return,
            }
        }
        if matches!(self.modal, Some(Modal::Branch(_) | Modal::Switch))
            && let Op::Branch(action) = op
        {
            return self.branch_op(action, w, cx);
        }
        if self.modal == Some(Modal::Returning) {
            if self.git.writing {
                return;
            }
            match op {
                Op::ReturnDiff(staged) => {
                    return self.preview_returning(self.git.returning.selected, staged, cx);
                }
                Op::ReturnIndex => {
                    self.git.returning.index = !self.git.returning.index;
                    cx.notify();
                    return;
                }
                Op::Confirm => return self.apply_returning(w, cx),
                Op::Escape => {
                    self.git.reviews.close(cx);
                    self.git.returning.cancel();
                    self.refresh_git(cx);
                }
                _ => return,
            }
        }
        if self.modal == Some(Modal::Stash) && matches!(op, Op::IncludeUntracked) {
            self.git.timeline.untracked = !self.git.timeline.untracked;
            cx.notify();
            return;
        }
        if self.git.writing && matches!(op, Op::Quit | Op::AlternateQuit | Op::Close) {
            self.notice = "正在执行 Git 操作，请稍候".into();
            cx.notify();
            return;
        }
        if self.modal == Some(Modal::Amend) {
            if self.git.writing {
                return;
            }
            match op {
                Op::Amend => return self.open_amend(w, cx),
                Op::AmendInclude => {
                    self.git.amend.include = !self.git.amend.include;
                    cx.notify();
                    return;
                }
                Op::SubmitAmend => return self.submit_amend(w, cx),
                Op::Escape => {
                    self.git.reviews.close(cx);
                    self.git.amend.generation += 1;
                    self.git.amend.loading = false;
                }
                _ => return,
            }
        }
        if self.modal == Some(Modal::UpdateLinks) {
            if matches!(op, Op::Escape) {
                self.end_move(w, cx);
            }
            return;
        }
        if self.modal == Some(Modal::Basket) && matches!(op, Op::ClearBasket) {
            self.basket.clear();
            cx.notify();
            return;
        }
        if self.modal == Some(Modal::FileBusy) {
            return;
        }
        if self.modal == Some(Modal::Finder) {
            match op {
                Op::Escape => self.close_search(cx),
                Op::Tab(0) => return self.change_query(finder::Choice::Files, w, cx),
                Op::Tab(1) => return self.change_query(finder::Choice::Text, w, cx),
                Op::Query(choice) => return self.change_query(choice, w, cx),
                _ => return,
            }
        }
        if matches!(self.modal, Some(Modal::Restore(..))) && matches!(op, Op::RestoreApproved) {
            if self.review_ready(cx) {
                self.restore_git(w, cx);
            }
            return;
        }
        if self.modal == Some(Modal::Review) && matches!(op, Op::ReviewSave) {
            if self.editor.can_save_review {
                if self.source.revision() != self.editor.review_revision
                    || self.editor.review_reading != self.browser.reading
                    || self.source.composing()
                {
                    self.review_error(Some(tr("文档已更改。请关闭此预览后重新查看。").into()), cx);
                } else {
                    self.review_error(None, cx);
                    self.save_editor(None, w, cx);
                }
            }
            return;
        }
        if self.modal == Some(Modal::Unsaved) && matches!(op, Op::SaveAndContinue | Op::Discard) {
            self.resolve_edit(matches!(op, Op::SaveAndContinue), w, cx);
            return;
        }
        if self.modal.is_some()
            && !matches!(
                op,
                Op::Escape | Op::Confirm | Op::ReviewWindows | Op::Copy | Op::Insert
            )
        {
            return;
        }
        match op {
            Op::ReviewWindows => {
                if self.modal == Some(Modal::Quit) {
                    self.answer_quit(true, w, cx);
                } else if let Some(Modal::CloseGroup {
                    all: false,
                    ref ids,
                    ref running,
                }) = self.modal
                {
                    self.review_tabs(ids.clone(), running.clone(), w, cx);
                }
            }
            Op::Amend => self.open_amend(w, cx),
            Op::AmendInclude | Op::SubmitAmend => return,
            Op::ReturnDiff(_) | Op::ReturnIndex => return,
            Op::Blame => self.toggle_blame(cx),
            Op::FileHistory(focused) => self.open_file_history(focused, w, cx),
            Op::Ref(action) => self.ref_op(action, w, cx),
            Op::Sync(action) => self.sync_op(action, w, cx),
            Op::Conflict(action) => self.conflict_op(action, w, cx),
            Op::FinishGit(abort) => self.finish_operation(abort, w, cx),
            Op::Branch(action) => self.branch_op(action, w, cx),
            Op::GitPages => {
                if !self.git.writing {
                    self.open_git_pages(w, cx)
                }
            }
            Op::ClearHistory => self.git.timeline.field.set_query(tr("搜索提交"), Some("")),
            Op::IncludeUntracked => return,
            Op::SaveStash => {
                if self.git.visible
                    && self.git.page == git::Page::Stash
                    && !self.git.loading
                    && !self.git.writing
                    && self.git.repo.is_some()
                {
                    self.git.timeline.field.set_query(tr("说明"), Some(""));
                    self.git.timeline.untracked = false;
                    self.open_modal(Modal::Stash, w, cx)
                }
            }
            Op::Revision(action) => self.revision_action(action, w, cx),
            Op::Theme(a) => self.theme_action(a, w, cx),
            Op::Font(action) => self.font_action(action, w, cx),
            Op::Color(action) => self.color_action(action, w, cx),
            Op::Round(action) => self.round_action(action, w, cx),
            Op::Quick => self.open_quick(w, cx),
            Op::Git => self.toggle_git(w, cx),
            Op::RefreshGit => self.refresh_git_from_bar(cx),
            Op::GitAction(action) => self.git_action(action, w, cx),
            Op::StageGit => self.stage_git(false, w, cx),
            Op::StageHunk => self.stage_git(true, w, cx),
            Op::CommitGit => self.commit_git(cx),
            Op::Hunk(index) => {
                self.git.hunk = index;
                self.git.paint();
                cx.notify();
            }
            Op::CollectDiff => self.collect_diff(cx),
            Op::Pins => self.pins_menu(w, cx),
            Op::Locate => {
                if let Some(doc) = &self.browser.document {
                    self.locate_file(doc.path.clone(), cx);
                    self.tree_focus.focus(w, cx);
                }
            }
            Op::ClearTreeFilter => {
                self.clear_filter();
                self.filter.view.focus_handle(cx).focus(w, cx);
                cx.notify();
            }
            Op::Filter => {
                self.browser.filter_open = !self.browser.filter_open;
                if self.browser.filter_open {
                    self.filter.view.focus_handle(cx).focus(w, cx)
                } else {
                    self.clear_filter();
                    self.tree_focus.focus(w, cx)
                }
            }
            Op::FileMenu => {
                let (path, dir, _) = self.tree_target();
                self.tree_menu(path, dir, w, cx);
            }
            Op::Finder => self.open_finder(String::new(), w, cx),
            Op::Query(_) => return,
            Op::Review | Op::Compare => {
                if !self.git.writing && !self.editor.saving {
                    self.review(matches!(op, Op::Compare), w, cx)
                }
            }
            Op::ReviewSave | Op::RestoreApproved => return,
            Op::Save => self.save_editor(None, w, cx),
            Op::SaveAndContinue | Op::Discard => return,
            Op::Navigate(direction) => self.navigate(direction, w, cx),
            Op::RefreshTree => {
                self.quick.invalidate(false);
                self.refresh_tree(cx)
            }
            Op::Reload => {
                if !self.guard_edit(Intent::Reload, w, cx)
                    && let Some(doc) = &self.browser.document
                {
                    self.visit_result(browser::Visit::Tab(doc.path.clone()), w, cx);
                }
            }
            Op::Symbols => self.open_symbols(w, cx),
            Op::FindDocument => {
                self.open_search(false, w, cx);
            }
            Op::Task(action) => self.task_action(action, w, cx),
            Op::Close
                if self.search_terminal == Some(true)
                    && self.search.view.focus_handle(cx).is_focused(w) =>
            {
                self.act(Op::Escape, w, cx);
            }
            Op::Close if self.tools.visible && self.close_service(false, w, cx) => {}
            Op::Close
                if self
                    .deck()
                    .is_some_and(|d| d.multiple() && d.focus_id(w, cx).is_some()) =>
            {
                self.sync_split(w, cx);
                let d = self.deck().unwrap();
                if d.focused_pane(w, cx).is_some_and(|pane| !pane.busy()) {
                    self.split(splits::Operation::Remove, w, cx);
                } else {
                    let target = d.view.focus_handle(cx);
                    self.open_modal(Modal::CloseSplit(target), w, cx)
                }
            }
            Op::Close if ghostty_host::titles::quick_host(w) => {
                ghostty_host::titles::quick_present(w, false);
                cx.defer(menu::refresh);
            }
            Op::Close if self.mode == Mode::Ordinary => self.close_terminal_surface(w, cx),
            Op::Close
                if self.mode.dynamic() && self.pages.selected.is_none() && !self.tools.visible =>
            {
                self.close_project_surface(w, cx)
            }
            Op::Close if self.pages.selected.is_some() || self.tools.visible => {
                self.close_tab_action(w, cx)
            }
            Op::Close => {
                if self.git.writing
                    || self.tools.config_pending
                    || self.guard_edit(Intent::CloseWindow, w, cx)
                {
                    return;
                }
                if self.tools.busy() || self.pages.busy() || self.shells.iter().any(Deck::busy) {
                    self.open_modal(Modal::Close, w, cx);
                } else {
                    self.close_authorized(w, cx);
                }
            }
            Op::ClearBasket => return,
            Op::Collect => {
                if let Some(doc) = &self.browser.document {
                    let item = basket::Item::file(
                        &doc.path,
                        &self.source.text().unwrap_or_default(),
                        if self.preview {
                            None
                        } else {
                            self.source.selection_utf16()
                        },
                    );
                    self.collect_item(item, cx);
                }
            }
            Op::Basket => {
                self.notice.clear();
                self.basket.insertion_error = None;
                self.open_modal(Modal::Basket, w, cx);
                self.show_basket(w, cx);
            }
            Op::Draft => {
                if matches!(
                    self.mode,
                    Mode::Interactive | Mode::Files | Mode::RestoreFiles | Mode::EditTest
                ) {
                    let Some(doc) = &self.browser.document else {
                        return;
                    };
                    self.draft = codex::reference(
                        &doc.path,
                        &self.source.text().unwrap_or_default(),
                        if self.preview {
                            None
                        } else {
                            self.source.selection_utf16()
                        },
                    );
                    self.notice.clear();
                    self.open_modal(Modal::Draft, w, cx);
                    return;
                }
                if !cfg!(debug_assertions) {
                    return;
                }
                let (name, text) = FILES[self.file];
                self.draft = codex::draft(
                    name,
                    text,
                    if self.preview {
                        None
                    } else {
                        self.source.lines()
                    },
                );
                self.notice.clear();
                self.open_modal(Modal::Draft, w, cx);
            }
            Op::Insert => {
                let basket = self.modal == Some(Modal::Basket);
                if basket {
                    let Some((request, _)) = self.basket.input.as_deref().and_then(Pane::query)
                    else {
                        return;
                    };
                    let Some(draft) = self.basket.items.draft(&request) else {
                        return;
                    };
                    self.draft = draft;
                } else if self.modal != Some(Modal::Draft) {
                    return;
                }
                let index = self.modal.as_ref().and_then(|modal| self.draft_tab(modal));
                if let Some(index) = index
                    && let Some((path, (target, session))) =
                        self.cli.as_deref().zip(self.draft_target.as_ref())
                    && self.shells[index].session_footer().as_ref() == Some(session)
                    && self.shells[index].insert_draft(&self.engine, path, *target, &self.draft)
                {
                    if basket {
                        self.basket.reset_request()
                    }
                    let from_tools = self.tools.visible;
                    self.notice = tr("草稿已排入终端，请在 Codex 中检查后发送").into();
                    self.previous = Some(self.shells[index].view.focus_handle(cx));
                    self.act(Op::Escape, w, cx);
                    if from_tools {
                        self.show_tools(false, w, cx);
                    }
                    if self.mode == Mode::Interactive && (from_tools || self.active != index) {
                        self.focus_existing_terminal(index, w, cx);
                    } else if self.mode == Mode::CliTest && self.active != index {
                        self.act(Op::Tab(index), w, cx);
                    }
                } else {
                    let pane = &self.shells[self.active];
                    self.draft_target = None;
                    if basket {
                        self.basket.insertion_error = Some(
                            if self.current_codex()
                                && self.cli.as_deref().is_some_and(|cli| pane.verified(cli))
                            {
                                tr("无法填入草稿。请确认 Codex 窗格已打开并可输入。")
                            } else {
                                tr("Codex 当前不在前台运行。请在下方窗格启动或恢复 Codex，再重试。")
                            },
                        );
                    } else {
                        self.notice =
                            tr("无法填入。请检查 Codex 前台进程和输入框，重新打开草稿。").into();
                    }
                }
            }
            Op::Copy => {
                if self.modal != Some(Modal::Draft) {
                    return;
                }
                if self.engine.copy(&self.draft) {
                    self.notice = tr("已复制草稿").into();
                    self.act(Op::Escape, w, cx);
                } else {
                    self.notice = tr("无法写入剪贴板").into();
                }
            }
            Op::File(n) => {
                if !cfg!(debug_assertions) {
                    return;
                }
                self.notice.clear();
                self.clear_find();
                self.file = n;
                self.preview = n == 0;
                self.source.load(FILES[n].1);
                self.doc().view.focus_handle(cx).focus(w, cx);
            }
            Op::Preview(p) => {
                if self.preview == p {
                    return;
                }
                if !p {
                    self.show_source(cx);
                } else if self.browser.document.is_some() {
                    self.clear_document_find();
                    self.ensure_web(w, cx);
                    self.render_preview(cx);
                } else {
                    self.preview = true;
                }
                self.doc().view.focus_handle(cx).focus(w, cx);
                self.restore_preview_find(w, cx);
            }
            Op::ChooseCodex => self.choose_codex(w, cx),
            Op::AddTerminal(codex) => self.add_terminal(codex, Launch::New, w, cx),
            Op::CloseTerminal(id) => {
                if id != 0 && self.terminals.tabs.iter().any(|t| t.id == id) {
                    self.open_modal(
                        Modal::CloseTerminal(id, Self::group_ids(false, w, cx)),
                        w,
                        cx,
                    )
                }
            }
            Op::Tab(n) if self.mode.dynamic() => self.switch_terminal(n, w, cx),
            Op::Tab(n) => {
                if n == 2 && !matches!(self.mode, Mode::Interactive | Mode::CliTest) {
                    return;
                }
                self.clear_find();
                self.notice.clear();
                if self
                    .shells
                    .get(n)
                    .is_none_or(|d| !d.multiple() && d.exited())
                {
                    let v = if n == 2 || (n == 3 && self.mode == Mode::CliTest) {
                        self.cli = codex::discover();
                        let Some(path) = &self.cli else {
                            self.notice = "未找到 Codex CLI".into();
                            cx.notify();
                            return;
                        };
                        let Some(v) = self.engine.codex(path, Launch::New, w, cx) else {
                            self.notice = "Codex 启动失败".into();
                            cx.notify();
                            return;
                        };
                        v
                    } else {
                        self.engine.pane(Kind::Terminal, w, cx)
                    };
                    menu::reserve(&v);
                    v.view.reserve_action::<ShowFiles>();
                    v.view.reserve_action::<ShowGit>();
                    v.view.reserve_action::<Find>();
                    v.view.reserve_action::<NextMatch>();
                    v.view.reserve_action::<PreviousMatch>();
                    v.view.reserve_action::<ToggleFull>();
                    v.view.reserve_action::<Quit>();
                    v.view.reserve_action::<CloseWindow>();
                    v.view.reserve_action::<First>();
                    v.view.reserve_action::<Second>();
                    v.view.reserve_action::<Info>();
                    if self.shells.len() == n {
                        self.shells.push(v.into())
                    } else {
                        self.shells[n] = v.into();
                    }
                }
                self.shells[self.active].show(false);
                self.active = n;
                if self.mode == Mode::Interactive {
                    self.finder.input.bind_query(&self.shells[n]);
                }
                self.verified = false;
                self.exited = false;
                self.shells[n].show(true);
                self.metrics = self.shells[n].metrics();
                self.shells[n].view.focus_handle(cx).focus(w, cx);
            }
            Op::Find | Op::Match(_) => {
                self.sync_split(w, cx);
                // BASIC's Find command targets the open file when a field
                // editor owns focus. Next/Previous still navigate the
                // current terminal query from its input field.
                let terminal_field = self.search_terminal == Some(true)
                    && self.search.view.focus_handle(cx).is_focused(w)
                    && (matches!(op, Op::Match(_)) || !self.file_find_available());
                let terminal = self.mode == Mode::Ordinary
                    || self.pages.current().is_some()
                    || self.tools.service_target(w, cx).is_some()
                    || !self.tools.visible
                        && (self.top_hidden
                            || (matches!(
                                self.mode,
                                Mode::Interactive
                                    | Mode::Files
                                    | Mode::RestoreFiles
                                    | Mode::EditTest
                            ) && !self.git.visible
                                && self.browser.document.is_none())
                            || self.shells[self.active].view.focus_handle(cx).is_focused(w)
                            || terminal_field);
                if !terminal && (self.git.writing || self.editor.saving) {
                    return;
                }
                if let Op::Match(backwards) = op {
                    // BASIC forwards navigation to the first responder. It
                    // never starts a new terminal query just to navigate.
                    if terminal && self.search_terminal != Some(true) {
                        if let Some(p) = self.deck() {
                            p.terminal_command(if backwards {
                                ghostty_host::TerminalCommand::PreviousMatch
                            } else {
                                ghostty_host::TerminalCommand::NextMatch
                            });
                        }
                        return;
                    }
                    if !terminal && self.file_find_available() && !self.preview {
                        self.source.find_source(if backwards {
                            SourceFind::Previous
                        } else {
                            SourceFind::Next
                        });
                        return;
                    }
                }
                if !matches!(op, Op::Match(_)) || self.search_terminal != Some(terminal) {
                    self.open_search(terminal, w, cx);
                }
                if let Op::Match(backwards) = op
                    && self.search_terminal == Some(terminal)
                {
                    self.search.search_step(backwards);
                }
            }
            Op::Escape if self.readonly_info.is_some() && self.modal.is_none() => {
                self.dismiss_readonly(cx)
            }
            Op::Escape => {
                ordinary::undo::cancel_pending(w, cx);
                self.cancel_window_undo(cx);
                if self.files.drag.take().is_some() || self.cancel_tab_drag() {
                    cx.notify();
                    return;
                }
                if cx.stop_active_drag(w) {
                    return;
                }
                if self.git_sheet_open() {
                    self.close_branch(cx);
                }
                if self.modal == Some(Modal::Basket) {
                    self.close_basket(cx);
                }
                if self.git_prompt_open()
                    || matches!(
                        self.modal,
                        Some(
                            Modal::NativeTabs(..)
                                | Modal::Close
                                | Modal::CloseGroup { .. }
                                | Modal::ReviewTab(_)
                                | Modal::CloseTerminal(..)
                                | Modal::CloseSplit(_)
                                | Modal::Quit
                                | Modal::ClosePages(_)
                                | Modal::Abort(..)
                                | Modal::Unsaved
                                | Modal::GitSave(_)
                        )
                    )
                {
                    self.clear_ref_prompt();
                    self.quitting = None;
                    if self.modal == Some(Modal::Unsaved) {
                        self.cancel_unsaved();
                    }
                    ghostty_host::titles::close_prompt(w, ghostty_host::titles::ClosePrompt::Clear);
                }
                if matches!(self.modal, Some(Modal::Review | Modal::Restore(..))) {
                    self.dismiss_review(cx);
                }
                if self.modal == Some(Modal::GitPages) {
                    self.close_git_pages(cx);
                }
                if self.modal == Some(Modal::Symbols) {
                    self.close_symbols(cx);
                }
                if matches!(self.modal, Some(Modal::FilePrompt(..))) {
                    self.files.prompt = None;
                }
                if matches!(self.modal, Some(Modal::CodexNote(_))) {
                    self.terminals.note_prompt = None;
                }
                if self.modal.take().is_some() {
                    if let Some(previous) = self.previous.take() {
                        previous.focus(w, cx);
                    }
                } else if let Some(origin) = self.search_origin.take() {
                    let preview = self.search_terminal == Some(false)
                        && self.file_find_available()
                        && self.preview;
                    let removed_focus = self.search.view.focus_handle(cx).is_focused(w);
                    self.end_active_find();
                    if preview {
                        self.browser
                            .preview_focus
                            .dismiss(removed_focus, &self.browser.preview_query);
                        // Only a disappearing field loses first responder.
                        // Escape in the preview leaves WebKit in control.
                        if removed_focus {
                            w.blur(cx);
                        }
                    } else {
                        origin.focus(w, cx);
                    }
                } else if self.git.visible && self.git.split.compact() {
                    self.git.split.detail = false;
                    self.focus_git_list(w, cx);
                }
            }
            Op::ClipRemember => {}
            Op::Info => {
                if cfg!(debug_assertions) && self.mode != Mode::Interactive {
                    self.open_modal(Modal::Info, w, cx)
                }
            }
            Op::Quit | Op::AlternateQuit => self.request_quit(op, w, cx),
            Op::Confirm => {
                match self.modal {
                    Some(Modal::GitSave(ref plan)) => self.confirm_git_save(plan.clone(), w, cx),
                    Some(Modal::Abort(..)) => self.finish_operation(true, w, cx),
                    Some(Modal::Revision(..) | Modal::Stash) => self.confirm_revision(w, cx),
                    Some(Modal::Restore(..)) => return,
                    Some(Modal::Quit) => self.answer_quit(false, w, cx),
                    Some(Modal::NativeTabs(scope, ref ids, target)) => {
                        self.finish_native_tabs(scope, ids.clone(), target, w, cx)
                    }
                    Some(Modal::ReviewTab(ref ids)) => {
                        let queue = ids.clone();
                        self.act(Op::Escape, w, cx);
                        if self.mode == Mode::Ordinary {
                            self.next_review(queue, w, cx);
                            self.remember_terminal_close(w, cx);
                            self.close_authorized(w, cx);
                        }
                    }
                    Some(Modal::CloseGroup {
                        all,
                        ref ids,
                        ref running,
                    }) => {
                        if self.running_tabs(ids, w, cx).iter().any(|(id, now)| {
                            !running
                                .iter()
                                .any(|(old_id, before)| id == old_id && before.covers(now))
                        }) {
                            let same = *ids == Self::group_ids(all, w, cx);
                            self.act(Op::Escape, w, cx);
                            if same {
                                self.request_close(all, w, cx);
                            }
                        } else {
                            self.finish_close(all, ids.clone(), w, cx)
                        }
                    }
                    Some(Modal::CloseSplit(ref target)) => {
                        let target = target.clone();
                        self.act(Op::Escape, w, cx);
                        if target.is_focused(w)
                            && !self.close_service(true, w, cx)
                            && self
                                .deck()
                                .is_some_and(|d| d.multiple() && d.view.focus_handle(cx) == target)
                        {
                            self.split(splits::Operation::Remove, w, cx);
                        }
                    }
                    Some(Modal::ClosePages(ref plan)) => self.finish_pages(plan.clone(), w, cx),
                    Some(Modal::CloseTerminal(id, ref group)) => {
                        let unchanged = *group == Self::group_ids(false, w, cx);
                        self.act(Op::Escape, w, cx);
                        if unchanged {
                            self.remove_terminal(id, w, cx);
                        }
                    }
                    Some(Modal::Close) => {
                        self.act(Op::Escape, w, cx);
                        if !self.git.writing
                            && !self.tools.config_pending
                            && !self.guard_edit(Intent::CloseWindow, w, cx)
                        {
                            self.close_authorized(w, cx);
                        }
                    }
                    _ => {}
                }
                return;
            }
            Op::ToggleTop => {
                if self.git.writing {
                    return;
                }
                self.clear_document_find();
                self.drag = None;
                self.top_hidden = !self.top_hidden;
                self.persist_layout();
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
            }
            Op::Reset => {
                self.top_hidden = false;
                self.layout = Layout::default();
                self.persist_layout();
            }
        }
        cx.notify()
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        selected: bool,
        op: Op,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        Self::widget(id, label, selected, op, cx, Self::act)
    }
    fn widget<T: 'static, A: Copy + 'static>(
        id: &'static str,
        label: &'static str,
        selected: bool,
        op: A,
        cx: &Context<T>,
        dispatch: fn(&mut T, A, &mut Window, &mut Context<T>),
    ) -> gpui::Stateful<Div> {
        div()
            .control_id(id)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .px(px(8.))
            .h(px(26.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(theme::foreground(if selected { MINT } else { DIM }))
            .when(selected, |d| d.bg(theme::surface(0x223c3c)))
            .hover(|d| {
                d.bg(theme::surface(0x303743))
                    .text_color(theme::foreground(INK))
            })
            .child(tr(label))
            .on_click(cx.listener(move |s, _, w, cx| dispatch(s, op, w, cx)))
    }
    fn bar() -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(38.))
            .bg(theme::surface(0x242831))
            .gap(px(4.))
            .px(px(8.))
            .border_b_1()
            .border_color(theme::rule())
    }
    fn panel() -> Div {
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .rounded(px(RADIUS))
            .overflow_hidden()
            .bg(theme::surface(PANEL))
    }
    fn persist_layout(&mut self) {
        self.session.save(ViewState {
            layout: self.layout,
            collapsed: false,
        });
    }

    fn resize_at(&mut self, point: Point<Pixels>, w: &Window, cx: &mut Context<Self>) {
        let Some((axis, start)) = &mut self.drag else {
            return;
        };
        if !start.moved(point) {
            return;
        }
        let axis = *axis;
        let size = w.viewport_size();
        let (p, total) = match axis {
            Drag::Width => (
                f32::from(point.x) - BODY_X,
                f32::from(size.width) - BODY_X - GAP,
            ),
            Drag::Height => {
                let offset =
                    self.header_height(cx) + GAP + if self.has_global_find() { 36. } else { 0. };
                (
                    f32::from(point.y) - offset,
                    f32::from(size.height) - offset - GAP,
                )
            }
        };
        if self.git.visible && axis == Drag::Width {
            self.git.split.resize(self.git.page, p, total);
        } else {
            self.layout.resize(axis, p, total);
        }
        if self.mode == Mode::HandsOn {
            eprintln!("KEY drag={axis:?} pos={p}");
        }
        cx.notify();
    }
    fn finish_drag(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.button == MouseButton::Left && self.finish_tree_drag(e, w, cx) {
            cx.stop_propagation();
            return;
        }
        if e.button == MouseButton::Left && self.end_grab(Some(e.position), w, cx) {
            cx.stop_propagation();
            return;
        }
        self.finish_split(e, cx);
        self.finish_find_drag(e, cx);
        if e.button == MouseButton::Left && self.drag.is_some() {
            self.resize_at(e.position, w, cx);
            self.persist_layout();
            self.drag = None;
            cx.stop_propagation();
            cx.notify();
        }
    }
}

impl Render for Workbench {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(slot) = self.pages.preview else {
            return self.render_page(w, cx);
        };
        let current = (self.pages.selected, self.tools.visible);
        self.pages.selected = slot.checked_sub(2);
        self.tools.visible = slot == 1;
        let frame = self.render_page(w, cx);
        (self.pages.selected, self.tools.visible) = current;
        frame
    }
}
impl Workbench {
    fn render_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
        Self::count_render();
        if self.modal == Some(Modal::Moving) {
            return div().size_full().bg(theme::surface(PANEL));
        }
        if self.pages.preview.is_none()
            && let Some(deck) = self.deck()
        {
            deck.publish_tab(w);
        } else if self.pages.preview.is_none() && self.tools.visible {
            ghostty_host::titles::publish_script_tab(
                w,
                self.tools.service_target(w, cx),
                self.tools.service_panes(),
            );
        }
        let mut layout = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::surface(BG))
            .text_size(px(13.))
            .text_color(theme::foreground(INK))
            .font_family(".SystemUIFont")
            .map(|d| fonts::apply(d, cx, 0))
            // Listen before the drag starts: fast gestures may end before the overlay paints.
            .capture_any_mouse_up(cx.listener(Self::finish_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_drag))
            .map(|d| self.menu_actions(d, w, cx))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                // A native edit and Cmd-S can arrive before the next editor poll
                // has enabled the menu. save_editor compares the live text.
                if event.keystroke.key == "s"
                    && event.keystroke.modifiers == Modifiers::command()
                    && s.can_save_source(w, cx)
                    && s.source.revision() != s.editor.revision
                {
                    s.act(Op::Save, w, cx);
                    cx.stop_propagation();
                    return;
                }
                if !event.is_held
                    && event.keystroke.key == "enter"
                    && event.keystroke.modifiers == Modifiers::default()
                    && s.modal_focus.is_focused(w)
                    && matches!(
                        s.modal,
                        Some(
                            Modal::NativeTabs(..) | Modal::ClosePages(_) | Modal::CloseTerminal(..)
                        )
                    )
                {
                    s.act(Op::Escape, w, cx);
                    cx.stop_propagation();
                    return;
                }
                if !event.is_held
                    && event.keystroke.key == "enter"
                    && event.keystroke.modifiers == Modifiers::default()
                    && s.modal_focus.is_focused(w)
                    && matches!(
                        s.modal,
                        Some(
                            Modal::FileColors
                                | Modal::Fonts
                                | Modal::Background
                                | Modal::Configuration
                        )
                    )
                {
                    s.act(Op::Confirm, w, cx);
                    cx.stop_propagation()
                }
            }))
            .on_action(cx.listener(|s, _: &ToggleFull, w, cx| {
                if s.modal.is_none() {
                    s.toggle_page_fullscreen("toggle_fullscreen", w, cx);
                }
            }))
            .when(self.project_commands_available(), |layout| {
                layout
                    .on_action(
                        cx.listener(|s, _: &ShowFiles, w, cx| {
                            s.select_workspace_pane(false, w, cx)
                        }),
                    )
                    .on_action(
                        cx.listener(|s, _: &ShowGit, w, cx| s.select_workspace_pane(true, w, cx)),
                    )
            })
            .when(self.editor.dirty && self.can_save_source(w, cx), |layout| {
                layout.on_action(cx.listener(|s, _: &SaveDocument, w, cx| {
                    if s.can_save_source(w, cx) {
                        s.act(Op::Save, w, cx);
                    }
                }))
            })
            .on_action(cx.listener(|s, _: &NextMatch, w, cx| s.act(Op::Match(false), w, cx)))
            .on_action(cx.listener(|s, _: &PreviousMatch, w, cx| s.act(Op::Match(true), w, cx)))
            .on_action(cx.listener(|s, _: &Find, w, cx| s.act(Op::Find, w, cx)))
            .on_action(cx.listener(|s, _: &Escape, w, cx| {
                if s.modal.is_none() {
                    s.sync_split(w, cx);
                }
                if s.modal.is_none()
                    && s.search.view.focus_handle(cx).is_focused(w)
                    && s.search_terminal == Some(true)
                    && s.search.has_terminal_needle()
                    && let Some(origin) = &s.search_origin
                {
                    origin.focus(w, cx);
                    return;
                }
                s.act(Op::Escape, w, cx)
            }))
            .on_action(cx.listener(|s, _: &First, w, cx| s.workspace_key(false, w, cx)))
            .on_action(cx.listener(|s, _: &Second, w, cx| s.workspace_key(true, w, cx)))
            .on_action(cx.listener(|s, _: &Info, w, cx| s.act(Op::Info, w, cx)))
            .on_action(cx.listener(|s, _: &CloseWindow, w, cx| s.act(Op::Close, w, cx)))
            .on_action(cx.listener(|s, _: &Quit, w, cx| s.act(Op::Quit, w, cx)));
        if self.mode == Mode::Ordinary {
            if !ghostty_host::titles::quick_host(w) {
                layout = layout.child(self.terminal_header(cx));
            }
            layout = layout.child(self.split_view(&self.shells[0], cx));
        } else {
            let viewport = w.viewport_size();
            self.git.split.width = (f32::from(viewport.width) - BODY_X - GAP).max(0.);
            let (width, height) = self.layout.sizes(
                viewport.width.into(),
                f32::from(viewport.height)
                    - self.header_height(cx)
                    - if self.has_global_find() { 36. } else { 0. },
            );
            let gap = || div().flex_1();
            let regular = !cfg!(debug_assertions)
                || self.mode.dynamic()
                || self.mode == Mode::EditTest
                || projects::quit::system_probe(self.mode)
                || projects::window_find_probe(self.mode);
            layout = layout
                .child(if self.pages.preview.is_some() {
                    div().h(px(self.header_height(cx))).flex_none()
                } else if regular {
                    self.project_header(w, cx)
                } else {
                    Self::bar()
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .child(self.session.root.display().to_string()),
                        )
                        .child(self.button(
                            "toggle-top",
                            if self.top_hidden {
                                "显示文件区"
                            } else {
                                "隐藏文件区"
                            },
                            false,
                            Op::ToggleTop,
                            cx,
                        ))
                        .child(self.button("reset", "恢复布局", false, Op::Reset, cx))
                        .child(self.button("probe", "验证面板", false, Op::Info, cx))
                })
                .when(self.has_global_find(), |d| {
                    d.child(self.document_find(w, cx))
                })
                .child(if let Some(page) = self.pages.selected {
                    self.split_view(&self.pages.extra[page], cx)
                } else if self.tools.visible {
                    self.tools_page(w, cx)
                } else {
                    let rail = if regular {
                        self.rail(cx)
                    } else {
                        Self::panel().w(px(RAIL)).h_full().child(self.button(
                            "info",
                            "ⓘ",
                            false,
                            Op::Info,
                            cx,
                        ))
                    };
                    let (tree, doc) = if regular {
                        (
                            self.real_tree(width, cx),
                            self.real_document(self.git.split.width - width - GAP, w, cx),
                        )
                    } else {
                        let mut tree = Self::panel().w(px(width)).flex_none().h_full().child(
                            Self::bar()
                                .child("验证文件")
                                .child(gap())
                                .child(div().text_color(theme::foreground(MINT)).child("M0")),
                        );
                        for (n, (name, _)) in FILES.iter().enumerate() {
                            tree = tree.child(
                                div()
                                    .id(("file", n))
                                    .mx(px(6.))
                                    .mt(px(5.))
                                    .px(px(9.))
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .gap(px(9.))
                                    .cursor_pointer()
                                    .rounded(px(5.))
                                    .when(self.file == n, |d| d.bg(theme::surface(0x263c3e)))
                                    .hover(|d| d.bg(theme::surface(0x2d3440)))
                                    .child(
                                        div()
                                            .text_color(theme::foreground(
                                                [MINT, 0x9fb5f7, 0xd8af83][n],
                                            ))
                                            .child(["<>", "T", "{}"][n]),
                                    )
                                    .child(*name)
                                    .on_click(
                                        cx.listener(move |s, _, w, cx| s.act(Op::File(n), w, cx)),
                                    ),
                            );
                        }
                        let doc = Self::panel()
                            .flex_1()
                            .h_full()
                            .child(
                                Self::bar()
                                    .child(FILES[self.file].0)
                                    .child(gap())
                                    .when(self.file == 0, |d| {
                                        d.child(self.button(
                                            "preview",
                                            "预览",
                                            self.preview,
                                            Op::Preview(true),
                                            cx,
                                        ))
                                        .child(
                                            self.button(
                                                "source",
                                                "源码",
                                                !self.preview,
                                                Op::Preview(false),
                                                cx,
                                            ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_color(theme::foreground(DIM))
                                            .child(crate::tr("只读")),
                                    ),
                            )
                            .child(div().flex_1().min_h_0().child(self.doc().view.clone()));
                        (tree, doc)
                    };
                    let top = div()
                        .flex()
                        .w_full()
                        .flex_none()
                        .h(px(height))
                        .when(self.git.visible, |d| {
                            d.child(chrome::pane_corners(self.git_page(w, cx)))
                        })
                        .when(!self.git.visible, |d| {
                            d.relative()
                                .child(chrome::pane_corners(tree))
                                .gap(px(GAP))
                                .child(chrome::pane_corners(doc))
                                .child(self.divider(Drag::Width, width, self.layout.sidebar, cx))
                                .children(self.open_failure(cx))
                        });
                    let status = if !self.notice.is_empty() {
                        self.notice.clone()
                    } else if self.exited {
                        "已退出 · 点击标签重启".to_string()
                    } else if self.current_codex() {
                        if self.verified {
                            "Codex · 前台已确认".to_owned()
                        } else {
                            "前台进程未确认".to_owned()
                        }
                    } else {
                        format!("{} × {}", self.metrics[0], self.metrics[1])
                    };
                    let terminal = Self::panel()
                        .flex_1()
                        .w_full()
                        .child(if regular {
                            self.terminal_bar(w, cx)
                        } else {
                            Self::bar()
                                .child(
                                    div()
                                        .text_color(theme::foreground(DIM))
                                        .child(crate::tr("终端")),
                                )
                                .child(self.button(
                                    "one",
                                    "Shell 01",
                                    self.active == 0,
                                    Op::Tab(0),
                                    cx,
                                ))
                                .child(self.button(
                                    "two",
                                    "Shell 02",
                                    self.active == 1,
                                    Op::Tab(1),
                                    cx,
                                ))
                                .child(self.button(
                                    "cli",
                                    if self.shells.len() > 2 {
                                        "Codex"
                                    } else {
                                        "+ Codex"
                                    },
                                    self.active == 2,
                                    Op::Tab(2),
                                    cx,
                                ))
                                .when(
                                    !matches!(
                                        self.mode,
                                        Mode::Interactive
                                            | Mode::Files
                                            | Mode::RestoreFiles
                                            | Mode::EditTest
                                    ) || self.browser.document.is_some(),
                                    |bar| {
                                        bar.child(self.button(
                                            "draft",
                                            "草稿",
                                            false,
                                            Op::Draft,
                                            cx,
                                        ))
                                    },
                                )
                                .child(gap())
                                .child(div().text_color(theme::foreground(DIM)).child(status))
                        })
                        .map(|panel| {
                            let pane = &self.shells[self.active];
                            if pane.needs_launch() {
                                panel.child(self.terminal_launcher(cx))
                            } else {
                                panel
                                    .child(self.split_view(pane, cx))
                                    .when(self.mode.dynamic() || self.mode == Mode::EditTest, |d| {
                                        d.child(self.terminal_footer(cx))
                                    })
                            }
                        });
                    // SwiftUI centers the intrinsic terminal stack inside
                    // the lower split and clips the whole workspace. Leave a
                    // live surface between its tab bar and status row even
                    // when shrinking the window past their combined height.
                    let inner_height = f32::from(viewport.height)
                        - self.header_height(cx)
                        - if self.has_global_find() { 36. } else { 0. }
                        - 2. * GAP;
                    let available = inner_height - if self.top_hidden { 0. } else { height + GAP };
                    let bar = (fonts::interface_height(cx) + 10.).max(26.) + 11.;
                    let minimum = bar + 24. + 1.;
                    let compressed =
                        regular && !self.shells[self.active].needs_launch() && available < minimum;
                    let terminal = terminal.when(compressed, |d| {
                        let centered = ((available - minimum) * 0.5).floor();
                        // A completely clipped native view relinquishes the
                        // first responder. Keep the top of its content visible.
                        let offset = centered.min(available - bar - 1.);
                        d.flex_none().h(px(minimum)).mt(px(offset))
                    });
                    let body = div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .when(compressed, |d| d.overflow_hidden())
                        .gap(px(GAP))
                        .when(!self.top_hidden, |d| d.child(top))
                        .child(chrome::pane_corners(terminal))
                        .when(!self.top_hidden, |d| {
                            d.child(self.divider(
                                Drag::Height,
                                height,
                                self.workspace_ratio(Drag::Height, w, cx),
                                cx,
                            ))
                        });
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(px(GAP))
                        .p(px(GAP))
                        .child(chrome::pane_corners(rail))
                        .child(body)
                });
        }
        layout = self.drag_search(layout, cx);
        layout = self.drag_split(layout, cx);
        layout = self.drag_terminal(layout, cx);
        if !self.tree_available() {
            self.files.drag = None;
        }
        layout = self.drag_tree(layout, w, cx);
        if let Some((axis, _)) = self.drag {
            layout = layout.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .when(axis == Drag::Width, |d| d.cursor_col_resize())
                    .when(axis == Drag::Height, |d| d.cursor_row_resize())
                    .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, cx| {
                        if e.pressed_button == Some(MouseButton::Left) {
                            s.resize_at(e.position, w, cx);
                        } else if s.drag.take().is_some() {
                            s.persist_layout();
                            cx.notify();
                        }
                    })),
            );
        }
        if self.modal == Some(Modal::TerminalClipboard) {
            return layout;
        }
        if self.git_review_open() {
            return layout;
        }
        if self.git_sheet_open() {
            return layout;
        }
        if self.git_prompt_open() {
            return layout;
        }
        if matches!(
            self.modal,
            Some(Modal::Appearance | Modal::Fonts | Modal::Background | Modal::FileColors)
        ) {
            return layout;
        }
        if self.modal == Some(Modal::Round) {
            return layout;
        }
        if self.modal == Some(Modal::Quick) {
            return layout;
        }
        if self.modal == Some(Modal::FileHistory) {
            return layout;
        }
        if self.modal == Some(Modal::Remotes) {
            return layout;
        }
        if self.modal == Some(Modal::Configuration) {
            return layout;
        }
        if self.modal == Some(Modal::Sync) {
            return layout;
        }
        if self.modal == Some(Modal::Conflict) {
            return layout;
        }
        if self.modal == Some(Modal::GitPages) {
            return layout;
        }
        if self.modal == Some(Modal::CodexMenu) {
            return layout.child(self.codex_menu(cx));
        }
        if self.modal == Some(Modal::Basket) {
            return layout;
        }
        if self.modal == Some(Modal::UpdateLinks) {
            return layout;
        }
        if matches!(
            self.modal,
            Some(Modal::FilePrompt(..) | Modal::CodexNote(_) | Modal::FileBusy)
        ) {
            return layout;
        }
        if self.modal == Some(Modal::Finder) {
            return layout;
        }
        if self.modal == Some(Modal::Palette) {
            return layout.child(self.palette_sheet(w, cx));
        }
        if self.modal == Some(Modal::Symbols) {
            return layout;
        }
        if self.modal == Some(Modal::Projects) {
            return layout;
        }
        if matches!(
            self.modal,
            Some(
                Modal::Quit
                    | Modal::Close
                    | Modal::CloseGroup { .. }
                    | Modal::ReviewTab(_)
                    | Modal::NativeTabs(..)
                    | Modal::ClosePages(_)
                    | Modal::CloseSplit(_)
                    | Modal::CloseTerminal(..)
                    | Modal::Review
                    | Modal::Restore(..)
                    | Modal::Abort(..)
                    | Modal::Unsaved
                    | Modal::GitSave(_)
            )
        ) {
            return layout;
        }
        if let Some(modal) = &self.modal {
            let draft = *modal == Modal::Draft;
            let (title, body) = match modal {
                Modal::TerminalClipboard
                | Modal::FilePrompt(..)
                | Modal::CodexNote(_)
                | Modal::Amend
                | Modal::Ref(_)
                | Modal::Branch(_)
                | Modal::Switch
                | Modal::FileHistory
                | Modal::Sync
                | Modal::Appearance
                | Modal::Background
                | Modal::Fonts
                | Modal::FileColors
                | Modal::Round
                | Modal::Quick
                | Modal::Configuration
                | Modal::Remotes
                | Modal::Conflict
                | Modal::Returning
                | Modal::GitPages
                | Modal::CodexMenu
                | Modal::Basket
                | Modal::UpdateLinks
                | Modal::FileBusy
                | Modal::Finder
                | Modal::Projects
                | Modal::Palette
                | Modal::Symbols => {
                    unreachable!()
                }
                Modal::Close
                | Modal::ReviewTab(_)
                | Modal::CloseGroup { .. }
                | Modal::NativeTabs(..)
                | Modal::ClosePages(_)
                | Modal::CloseSplit(_)
                | Modal::CloseTerminal(..) => unreachable!(),
                Modal::Restore(..) => unreachable!(),
                Modal::Stash => unreachable!(),
                Modal::Abort(..) => unreachable!(),
                Modal::Revision(..) => unreachable!(),
                Modal::Review | Modal::Moving | Modal::GitSave(_) => unreachable!(),
                Modal::Unsaved => unreachable!(),
                Modal::Quit => unreachable!(),
                Modal::Info if !cfg!(debug_assertions) => unreachable!(),
                Modal::Info => (
                    "运行检查 · M0",
                    format!(
                        "Shell 01    {:?}\nShell 02    {:?}\n列数、行数、像素宽度与高度\nCodex CLI    {}",
                        self.shells[0].metrics(),
                        self.shells.get(1).map(|d| d.metrics()),
                        if self.cli.is_some() {
                            "已发现"
                        } else {
                            "未找到"
                        }
                    ),
                ),
                Modal::Draft => ("Codex 草稿", self.draft.clone()),
            };
            layout = layout.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x080a1088))
                    .flex()
                    .items_center()
                    .justify_center()
                    .track_focus(&self.modal_focus)
                    .child(
                        div()
                            .w(px(500.))
                            .bg(theme::surface(0x242933))
                            .border_1()
                            .border_color(theme::foreground(0x424b58))
                            .rounded(px(12.))
                            .p(px(22.))
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .child(
                                div()
                                    .text_color(theme::foreground(MINT))
                                    .text_size(px(17.))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id("draft-body")
                                    .max_h(px(225.))
                                    .overflow_y_scroll()
                                    .child(body),
                            )
                            .when(draft, |d| {
                                d.child(div().text_color(theme::foreground(DIM)).child(
                                    if !self.notice.is_empty() {
                                        self.notice.clone()
                                    } else if self.draft_target.is_some() && self.verified {
                                        tr(if self.draft_redirected() {"将填入项目主 Codex 标签。请在终端中检查后自行发送。"}else{"确认当前 Codex 标签已进入输入框。填入后请自行检查并发送。"}).to_owned()
                                    } else {
                                        tr("未确认 Codex 前台进程。仅复制到剪贴板，请勿粘贴到 Shell。")
                                            .to_owned()
                                    },
                                ))
                            })
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(px(8.))
                                    .child(self.button(
                                        "dismiss",
                                        if draft
                                        {
                                            "取消"
                                        } else {
                                            "关闭"
                                        },
                                        !draft,
                                        Op::Escape, cx))
                                    .when(draft, |d| d.child(self.button("copy", "复制草稿", true, Op::Copy, cx)))
                                    .when(
                                        draft && self.draft_target.is_some() && self.verified,
                                        |d| d.child(self.button("insert", "确认填入", true, Op::Insert, cx)),
                                    )
,
                            ),
                    ),
            );
        }
        layout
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

fn prepare_snapshot(w: &mut Window, cx: &mut App) {
    #[cfg(debug_assertions)]
    if std::env::var_os("WB_SCREENSHOTS").is_some() {
        request_fixture_frame(w, cx);
        refresh_occluded_capture(w, cx);
    }
    #[cfg(not(debug_assertions))]
    let _ = (w, cx);
}
