//! One main-thread engine. Every pane retains the engine until its native view is detached.
mod comments;
pub mod fullscreen;
mod gesture;
pub mod inspector;
mod script_keys;
pub mod scripting;
pub mod services;
mod tooltip;
pub use tooltip::paint_help;
pub mod transfer;
pub mod updates;
use gpui::{App, NativeView, Window};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::Path,
    ptr::NonNull,
    rc::Rc,
};
use workbench_services::files::FileBytes;
use workbench_services::tasks::{ManagedDirectory, ManagedProgram};

// Ownership of one immutable Arc is transferred to NSData. WebKit may keep
// the response after the document closes, or release it on a different thread.
#[repr(C)]
struct PreviewBuffer {
    bytes: *const u8,
    len: usize,
    owner: *const c_void,
}
impl PreviewBuffer {
    fn transfer(data: std::sync::Arc<FileBytes>) -> Self {
        Self {
            bytes: data.as_ptr(),
            len: data.len(),
            owner: std::sync::Arc::into_raw(data).cast(),
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn wb_release_preview(owner: *const c_void) {
    // SAFETY: wbPreviewData consumes exactly one ownership token, including
    // the special case of an empty HTML response.
    unsafe { drop(std::sync::Arc::from_raw(owner.cast::<FileBytes>())) }
}

pub fn application_support() -> Option<std::path::PathBuf> {
    unsafe extern "C" {
        fn wb_application_support(
            context: *mut c_void,
            receive: extern "C" fn(*mut c_void, *const u8, usize),
        );
    }
    let mut value: Option<String> = None;
    unsafe { wb_application_support(utf8_output(&mut value), receive_utf8) };
    value
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub fn prepare_application() {
    unsafe extern "C" {
        fn wb_prepare_application();
    }
    unsafe { wb_prepare_application() }
}

/// Initialize libghostty for a command-line launch. CLI actions exit here.
/// # Safety
/// Call once on the entry thread before any engine or UI initialization.
pub unsafe fn command_line(args: &[std::ffi::OsString]) -> bool {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn wb_command_line(argc: usize, argv: *mut *mut c_char) -> bool;
    }
    // Zig keeps the argument vector for the lifetime of the process, including
    // configuration reloads. OS arguments cannot contain embedded NULs.
    let mut argv: Vec<_> = std::env::args_os()
        .take(1)
        .chain(args.iter().cloned())
        .map(|arg| CString::new(arg.as_bytes()).unwrap().into_raw())
        .collect();
    let count = argv.len();
    argv.push(std::ptr::null_mut());
    unsafe { wb_command_line(count, argv.leak().as_mut_ptr()) }
}

#[unsafe(no_mangle)]
extern "C" fn wb_asset(
    root: *const c_char,
    path: *const c_char,
    output: *mut c_void,
    receive: extern "C" fn(*mut c_void, *const u8, usize) -> bool,
) -> bool {
    if root.is_null() || path.is_null() {
        return false;
    }
    // The scheme handler supplies two borrowed strings for this synchronous call.
    let (Ok(root), Ok(path)) = (
        unsafe { CStr::from_ptr(root) }.to_str(),
        unsafe { CStr::from_ptr(path) }.to_str(),
    ) else {
        return false;
    };
    workbench_services::preview::stream_asset(Path::new(root), Path::new(path), |bytes| {
        receive(output, bytes.as_ptr(), bytes.len())
    })
    .is_ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DraftTarget {
    process: [u64; 3],
    generation: u64,
    project: ManagedDirectory,
    working: ManagedDirectory,
}
impl DraftTarget {
    pub fn process(self) -> [u64; 3] {
        self.process
    }
}
fn next_attachment() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ATTACHMENT: AtomicU64 = AtomicU64::new(1);
    ATTACHMENT.fetch_add(1, Ordering::Relaxed)
}

fn draft_directories(
    root: &Path,
    original: ManagedDirectory,
    job: &Path,
) -> Option<(ManagedDirectory, ManagedDirectory)> {
    let base = root.canonicalize().ok()?;
    let project = ManagedDirectory::capture(&base).ok()?;
    if project != original {
        return None;
    }
    let cwd = job.canonicalize().ok()?;
    if !cwd.starts_with(base) {
        return None;
    }
    Some((project, ManagedDirectory::capture(&cwd).ok()?))
}
pub enum PreviewEvent {
    PictureZoom(u32),
    Loaded,
    Link(String),
    Failed(String),
}

#[derive(Clone, Copy)]
pub enum Launch<'a> {
    Last,
    New,
    Picker,
    Exact(&'a str),
}
impl Launch<'_> {
    fn script(self, cli: &Path, smoke: bool) -> Option<String> {
        if !cli.is_absolute() || !safe_line(cli.to_str()?) {
            return None;
        }
        // A login profile can assign environment variables. Quote the selected
        // executable as a literal and use the cwd verified by ManagedDirectory.
        let cli = cli.to_str()?.replace('\'', r#"'"'"'"#);
        let mode = match self {
            Self::Last => "resume --last".into(),
            Self::New => String::new(),
            Self::Picker => "resume".into(),
            Self::Exact(id) => format!("resume {}", workbench_services::codex::normalize(id)?),
        };
        let flags = if smoke {
            "--no-daemon --sandbox read-only"
        } else {
            ""
        };
        Some(format!(
            r#"/usr/bin/env -u WORKBENCH_CLI -u WORKBENCH_PROJECT -u NO_COLOR TERM=xterm-256color COLORTERM=truecolor '{cli}' {flags} {mode} --cd "$PWD" -c 'tui.status_line=["session-id","thread-name","model-with-reasoning"]'"#
        ))
    }
}
#[test]
fn workspace_login_loads_configuration_then_returns_in_module() {
    use std::process::{Command, Stdio};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("Module's API")).unwrap();
    std::fs::write(
        root.join(".zshrc"),
        r#"printf 'startup\n' >> "$ZDOTDIR/startups"
workspace_probe() { printf '%s\n' "$1" "$PWD" > "$ZDOTDIR/result"; }
"#,
    )
    .unwrap();
    let directory = ManagedDirectory::capture(&root).unwrap();
    let command = directory
        .command(
            &root,
            ManagedProgram::Codex(r#"cd "Module's API" && workspace_probe 'two words'"#),
            false,
        )
        .unwrap();
    let output = Command::new("/bin/bash")
        .args(["--noprofile", "--norc", "-c", &format!("exec -l {command}")])
        .current_dir(&root)
        .env_clear()
        .env("HOME", &root)
        .env("ZDOTDIR", &root)
        .env("PATH", "/usr/bin:/bin")
        .env("TERM", "xterm")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        std::fs::read_to_string(root.join("result")).unwrap(),
        format!("two words\n{}/Module's API\n", root.display())
    );
    assert_eq!(
        std::fs::read_to_string(root.join("startups")).unwrap(),
        "startup\nstartup\n"
    );
    assert!(
        directory
            .command(&root, ManagedProgram::Codex(""), false)
            .is_err()
    );
}

#[test]
fn codex_and_returned_shell_do_not_inherit_launcher_variables() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let cli = root.join("临时 CLI '$'");
    std::fs::write(
        &cli,
        r#"#!/bin/sh
printf '%s\n' "$WORKBENCH_CLI$WORKBENCH_PROJECT" "$@" > "$HOME/args"
exit 13
"#,
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(
        root.join(".zshrc"),
        r#"printf '%s\n' "$WORKBENCH_CLI$WORKBENCH_PROJECT" >> "$HOME/shells"
export WORKBENCH_CLI=/no/such/cli WORKBENCH_PROJECT=/no/such/project
builtin cd -- "$HOME"
"#,
    )
    .unwrap();
    let project = root.join("中文 '$' 项目");
    std::fs::create_dir(&project).unwrap();
    let script = Launch::Last.script(&cli, false).unwrap();
    let command = ManagedDirectory::capture(&project)
        .unwrap()
        .command(&project, ManagedProgram::Codex(&script), false)
        .unwrap();
    let output = Command::new("/bin/bash")
        .args(["--noprofile", "--norc", "-c", &format!("exec -l {command}")])
        .env_clear()
        .current_dir(&root)
        .env("HOME", &root)
        .env("ZDOTDIR", &root)
        .env("TERM", "dumb")
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let args = std::fs::read_to_string(root.join("args")).unwrap();
    assert!(args.starts_with(&format!("\nresume\n--last\n--cd\n{}\n", project.display())));
    assert_eq!(
        std::fs::read_to_string(root.join("shells")).unwrap(),
        "\n\n"
    );
}

#[test]
fn codex_launch_uses_only_typed_arguments() {
    let cli = Path::new("/tmp/codex");
    assert!(Launch::New.script(Path::new("relative"), false).is_none());
    assert!(
        Launch::New
            .script(Path::new("/tmp/line\nbreak"), false)
            .is_none()
    );
    assert!(
        Launch::Last
            .script(cli, false)
            .unwrap()
            .contains(" resume --last --cd ")
    );
    assert!(Launch::Exact("abc; echo bad").script(cli, false).is_none());
    assert!(
        Launch::Picker
            .script(cli, false)
            .unwrap()
            .contains(" resume --cd ")
    );
    let cmd = Launch::Exact("01234567-89ab-cdef-0123-456789ABCDEF")
        .script(cli, false)
        .unwrap();
    assert!(cmd.contains("resume 01234567-89ab-cdef-0123-456789abcdef --cd"));
}

fn safe_line(text: &str) -> bool {
    !text.trim().is_empty()
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

unsafe extern "C" {
    fn wb_draft_target(view: *mut c_void, path: *const c_char, id: *mut u64) -> bool;
    fn wb_insert(
        view: *mut c_void,
        path: *const c_char,
        id: *const u64,
        text: *const c_char,
        len: usize,
    ) -> bool;
    fn wb_preview(
        ptr: *mut c_void,
        root: *const c_char,
        path: *const c_char,
        html: PreviewBuffer,
        picture: PreviewBuffer,
        mime: *const c_char,
    ) -> bool;
    fn wb_clear_preview(ptr: *mut c_void);
    fn wb_take_picture_zoom(ptr: *mut c_void) -> i32;
    fn wb_preview_event(
        ptr: *mut c_void,
        output: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const c_char, bool),
    );
    fn wb_build(
        version: bool,
        context: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn wb_undo(redo: bool);
    fn wb_zoom(view: *mut c_void, delta: i8) -> bool;
    fn wb_start(config: *const c_char, fixture: bool) -> bool;
    fn wb_stop();
    fn wb_close_window(view: *mut c_void) -> bool;
    fn wb_pane_busy(view: *mut c_void) -> bool;
    fn wb_busy() -> bool;
    fn wb_repeat_test(view: *mut c_void);
    fn wb_keyboard_check(view: *mut c_void);
    fn wb_ime_step(view: *mut c_void, step: u32) -> i32;
    fn wb_terminal_launcher() -> *mut c_void;
    fn wb_terminal(
        root: *const c_char,
        smoke: bool,
        fixture: u32,
        cli: *const c_char,
        command: *const c_char,
        initial: *const c_char,
        request: *mut c_void,
        quick: bool,
    ) -> *mut c_void;
    fn wb_inherit_shell(
        view: *mut c_void,
        context: ChildContext,
        out: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    ) -> f32;
    fn wb_child_shell(
        directory: *const c_char,
        smoke: bool,
        context: ChildContext,
        font_size: f32,
        quick: bool,
    ) -> *mut c_void;
    fn wb_scroll_test(view: *mut c_void, top: bool) -> bool;
    fn wb_interrupt_test(view: *mut c_void, path: *const c_char) -> bool;
    fn wb_cwd(
        view: *mut c_void,
        out: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn wb_verified(view: *mut c_void, path: *const c_char) -> bool;
    fn wb_footer(
        view: *mut c_void,
        out: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn wb_codex_visible(view: *mut c_void) -> bool;
    fn wb_copy(text: *const c_char) -> bool;
    fn wb_scroll_offset(view: *mut c_void) -> f64;
    fn wb_restore_position(view: *mut c_void, start: usize, end: usize, offset: f64);
    fn wb_highlight(view: *mut c_void, ranges: *const usize, len: usize);
    fn wb_replace_block(
        view: *mut c_void,
        location: usize,
        expected: *const c_char,
        replacement: *const c_char,
    ) -> bool;
    fn wb_reveal(view: *mut c_void, location: usize, length: usize);
    fn wb_has_color(view: *mut c_void, location: usize) -> bool;
    fn wb_caret(view: *mut c_void, values: *mut usize);
    fn wb_selection(view: *mut c_void, range: *mut usize) -> bool;
    fn wb_lines(view: *mut c_void, lines: *mut u32) -> bool;
    fn wb_task_links(view: *mut c_void, pairs: *const usize, count: usize);
    fn wb_task_output(
        view: *mut c_void,
        offset: usize,
        kept: usize,
        data: *const u8,
        len: usize,
        pairs: *const usize,
        count: usize,
    );
    fn wb_take_link(view: *mut c_void) -> usize;
    fn wb_edit_probe(view: *mut c_void) -> bool;
    fn wb_editable(view: *mut c_void, enabled: bool);
    fn wb_context_action(ptr: *mut c_void) -> i32;
    fn wb_context_probe(ptr: *mut c_void) -> bool;
    fn wb_revision(view: *mut c_void) -> u64;
    fn wb_composing(view: *mut c_void) -> bool;
    fn wb_read_source(
        view: *mut c_void,
        context: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn wb_bind_query(field: *mut c_void, terminal: *mut c_void);
    fn wb_pending_query(
        field: *mut c_void,
        cli: *const u8,
        length: usize,
        output: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn wb_file_list(paths: *const *const c_char, count: usize, reveal: bool) -> bool;
    fn wb_file_action(path: *const c_char, action: i32) -> bool;
    fn wb_clip_files(
        output: *mut c_void,
        receive: Option<extern "C" fn(*mut c_void, *const u8, usize)>,
    ) -> isize;
    fn wb_search_preview() -> *mut c_void;
    fn wb_query() -> *mut c_void;
    fn wb_multiline(view: *mut c_void, lines: i32);
    fn wb_field_height(view: *mut c_void) -> f32;
    fn wb_query_help(view: *mut c_void, label: *const c_char);
    fn wb_set_query(view: *mut c_void, label: *const c_char, value: *const c_char);
    fn wb_get_query(
        view: *mut c_void,
        output: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    ) -> i32;
    fn wb_editor() -> *mut c_void;
    fn wb_web() -> *mut c_void;
    fn wb_git_palette(out: *mut u32);
    fn wb_surface_font(
        view: *mut c_void,
        context: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    ) -> f64;
    fn wb_font_families(
        context: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn wb_stage_config(path: *const c_char, defaults: bool) -> bool;
    fn wb_apply_style(
        families: *const *const c_char,
        sizes: *const u8,
        requested: u32,
        colors: *mut u32,
    ) -> bool;
    fn wb_color_well() -> *mut c_void;
    fn wb_set_color(view: *mut c_void, color: u32, close: bool);
    fn wb_get_color(view: *mut c_void) -> u32;
    fn wb_search() -> *mut c_void;
    fn wb_load(view: *mut c_void, text: *const c_char, use_initial_selection: bool);
    fn wb_search_step(view: *mut c_void, backwards: bool);
    fn wb_find_source(view: *mut c_void, command: i32) -> bool;
    fn wb_search_count(view: *mut c_void, counts: *mut isize);
    fn wb_search_missed(view: *mut c_void) -> bool;
    fn wb_target(
        view: *mut c_void,
        destination: *mut c_void,
        label: *const c_char,
        query: *const c_char,
    );
    fn wb_preview_query(
        view: *mut c_void,
        output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn wb_search_focused(view: *mut c_void) -> bool;
    fn wb_check_find(view: *mut c_void, start: bool) -> bool;
    fn wb_release(view: *mut c_void);
    fn wb_show(view: *mut c_void, visible: bool);
    fn wb_interrupt_service(view: *mut c_void) -> bool;
    fn wb_fixture_pending() -> bool;
    fn wb_fixture_screenshot(view: *mut c_void, label: *const std::ffi::c_char);
    fn wb_close_requested(view: *mut c_void) -> bool;
    fn wb_exited(view: *mut c_void) -> bool;
    fn wb_metrics(view: *mut c_void, out: *mut u32);
    fn wb_request_frame(view: *mut c_void);
    fn wb_ready(view: *mut c_void) -> bool;
    fn wb_test_path_click(view: *mut c_void) -> bool;
    fn wb_probe(
        view: *mut c_void,
        positive: *const c_char,
        negative: *const c_char,
        send: bool,
    ) -> bool;
}

thread_local! { static STARTED:std::cell::Cell<bool>=const{std::cell::Cell::new(false)}; }
struct Runtime;
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { wb_stop() }
    }
}
#[derive(Clone)]
pub struct Engine {
    runtime: Rc<Runtime>,
    root: CString,
    directory: Option<ManagedDirectory>,
    smoke: bool,
}
/// Matches ghostty_surface_context_e. Each destination has its own cwd policy.
#[derive(Clone, Copy)]
#[repr(u32)]
pub enum ChildContext {
    Window = 0,
    Tab = 1,
    Split = 2,
}
/// No parent view or Zig pointer is retained while GPUI opens a new window.
#[derive(Clone)]
pub struct ChildShell {
    context: ChildContext,
    directory: Option<CString>,
    font_size: f32,
    quick: bool,
}
impl ChildShell {
    /// App and Dock actions don't have a source terminal to snapshot.
    pub fn configured(context: ChildContext) -> Self {
        Self::new(context, None, 0.)
    }
    pub fn quick(context: ChildContext, restored: Option<&Path>) -> Self {
        let mut child = Self::new(
            context,
            restored.and_then(Path::to_str).map(str::to_owned),
            0.,
        );
        child.quick = true;
        child
    }
    fn new(context: ChildContext, directory: Option<String>, font_size: f32) -> Self {
        let directory = directory
            .filter(|s| {
                s.starts_with('/') && !s.chars().any(char::is_control) && Path::new(s).is_dir()
            })
            .and_then(|s| CString::new(s).ok());
        Self {
            context,
            directory,
            quick: false,
            font_size: if font_size.is_finite() && font_size > 0. {
                font_size
            } else {
                0.
            },
        }
    }
    pub fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()?.to_str().ok().map(Path::new)
    }
    #[cfg(debug_assertions)]
    pub fn fixture_font_size(&self) -> f32 {
        self.font_size
    }
}
#[test]
fn inherited_shell_snapshot_owns_the_directory_and_keeps_fractional_points() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("开发 目录🌱");
    std::fs::create_dir(&path).unwrap();
    for (raw, context) in [ChildContext::Window, ChildContext::Tab, ChildContext::Split]
        .into_iter()
        .enumerate()
    {
        let mut reported: Option<String> = None;
        {
            let bytes = path.to_str().unwrap().as_bytes().to_vec();
            receive_utf8(utf8_output(&mut reported), bytes.as_ptr(), bytes.len());
        }
        let child = ChildShell::new(context, reported, 16.5);
        assert_eq!(child.directory(), Some(path.as_path()));
        assert_eq!(child.font_size, 16.5);
        assert_eq!(child.context as usize, raw);
    }
}
#[test]
fn inherited_shell_keeps_directory_and_size_defaults_independent() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_str().unwrap();
    for context in [ChildContext::Window, ChildContext::Tab] {
        let child = ChildShell::configured(context);
        assert!(child.directory.is_none());
        assert_eq!(child.font_size, 0.);
        assert_eq!(child.context as u32, context as u32);
    }
    let size_only = ChildShell::new(ChildContext::Tab, None, 15.);
    assert!(size_only.directory.is_none());
    assert_eq!(size_only.font_size, 15.);
    let directory_only = ChildShell::new(ChildContext::Split, Some(path.to_owned()), 0.);
    assert_eq!(directory_only.directory(), Some(root.path()));
    assert_eq!(directory_only.font_size, 0.);
    for invalid in [
        ".".to_owned(),
        format!("{path}/deleted"),
        format!("{path}\0"),
    ] {
        let child = ChildShell::new(ChildContext::Window, Some(invalid), f32::NAN);
        assert!(child.directory.is_none());
        assert_eq!(child.font_size, 0.);
    }
}
#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Kind {
    Terminal,
    ProjectShell,
    TerminalLauncher,
    FailedTerminal,
    Service,
    Ime,
    Bulk,
    Exit,
    Codex,
    Source,
    Preview,
    Color,
    Query,
    SearchPreview,
    Search,
}
struct OwnedView(NonNull<c_void>);
impl Drop for OwnedView {
    fn drop(&mut self) {
        unsafe { wb_release(self.0.as_ptr()) }
    }
}
// Only the UI thread can own a native pane. Non-terminal controls keep a
// construction recipe until first paint or the first real model operation.
struct PaneView {
    raw: std::cell::OnceCell<OwnedView>,
    factory: std::cell::RefCell<Option<Box<dyn FnOnce() -> OwnedView>>>,
}
impl PaneView {
    fn ready(raw: OwnedView) -> Self {
        Self {
            raw: raw.into(),
            factory: Default::default(),
        }
    }
    fn configure(&self, apply: impl FnOnce(*mut c_void) + 'static) {
        if let Some(view) = self.raw.get() {
            apply(view.0.as_ptr());
        } else {
            let make = self.factory.take().expect("pending control");
            self.factory.replace(Some(Box::new(move || {
                let view = make();
                apply(view.0.as_ptr());
                view
            })));
        }
    }
}
impl std::ops::Deref for PaneView {
    type Target = OwnedView;
    fn deref(&self) -> &Self::Target {
        self.raw
            .get_or_init(|| self.factory.take().expect("pending control")())
    }
}

pub struct Pane {
    generation: u64,
    inspector: std::cell::RefCell<Option<inspector::Inspector>>,
    pub titles: titles::Titles,
    pub view: NativeView,
    owner: Rc<PaneView>,
    kind: Kind,
    smoke: bool,
    _runtime: Rc<Runtime>,
}
#[repr(i32)]
pub enum FileAction {
    Reveal = 1,
    Chrome,
    Copy = 4,
    TextEditor,
    Idea,
}
thread_local! {
    static BASE_COLOR: std::cell::Cell<u32>=const {std::cell::Cell::new(0x181b21)};
    static TEXT_COLOR: std::cell::Cell<u32>=const {std::cell::Cell::new(0xdce3ed)};
}
/// The most recent successfully finalized configuration, on the AppKit thread.
pub fn terminal_colors() -> (u32, u32) {
    (BASE_COLOR.get(), TEXT_COLOR.get())
}
pub struct WeakEngine {
    runtime: std::rc::Weak<Runtime>,
    root: CString,
    directory: Option<ManagedDirectory>,
    smoke: bool,
}
impl WeakEngine {
    pub fn upgrade(&self) -> Option<Engine> {
        Some(Engine {
            runtime: self.runtime.upgrade()?,
            root: self.root.clone(),
            directory: self.directory,
            smoke: self.smoke,
        })
    }
}

impl Engine {
    pub fn downgrade(&self) -> WeakEngine {
        WeakEngine {
            runtime: Rc::downgrade(&self.runtime),
            root: self.root.clone(),
            directory: self.directory,
            smoke: self.smoke,
        }
    }
    pub fn file_list(&self, paths: &[std::path::PathBuf], reveal: bool) -> bool {
        let Ok(paths) = paths
            .iter()
            .map(|p| CString::new(p.as_os_str().as_encoded_bytes()))
            .collect::<Result<Vec<_>, _>>()
        else {
            return false;
        };
        let pointers = paths.iter().map(|s| s.as_ptr()).collect::<Vec<_>>();
        unsafe { wb_file_list(pointers.as_ptr(), pointers.len(), reveal) }
    }
    pub fn trash(&self, path: &Path, (device, inode): (u64, u64)) -> bool {
        unsafe extern "C" {
            fn wb_trash(path: *const c_char, device: u64, inode: u64) -> bool;
        }
        CString::new(path.as_os_str().as_encoded_bytes())
            .is_ok_and(|p| unsafe { wb_trash(p.as_ptr(), device, inode) })
    }
    pub fn file_action(&self, path: &Path, action: FileAction) -> bool {
        CString::new(path.as_os_str().as_encoded_bytes())
            .is_ok_and(|p| unsafe { wb_file_action(p.as_ptr(), action as i32) })
    }
    pub fn clipboard_version(&self) -> isize {
        unsafe { wb_clip_files(std::ptr::null_mut(), None) }
    }
    pub fn clipboard_files(&self) -> (isize, Vec<std::path::PathBuf>) {
        extern "C" fn push(ptr: *mut c_void, data: *const u8, len: usize) {
            let bytes = unsafe { std::slice::from_raw_parts(data, len) };
            if let Ok(path) = std::str::from_utf8(bytes) {
                unsafe { (*ptr.cast::<Vec<std::path::PathBuf>>()).push(path.into()) }
            }
        }
        let mut out = vec![];
        let version = unsafe { wb_clip_files(std::ptr::from_mut(&mut out).cast(), Some(push)) };
        (version, out)
    }

    pub fn new(_cx: &mut App, root: &Path, config: &Path, smoke: bool) -> Self {
        assert!(!STARTED.replace(true), "Ghostty may only initialize once");
        let config = CString::new(config.as_os_str().as_encoded_bytes()).unwrap();
        assert!(
            unsafe { wb_start(config.as_ptr(), smoke) },
            "ghostty_app_new failed"
        );
        Self {
            runtime: Rc::new(Runtime),
            root: CString::new(root.as_os_str().as_encoded_bytes()).unwrap(),
            directory: ManagedDirectory::capture(root).ok(),
            smoke,
        }
    }
    pub fn modified_color(&self) -> u32 {
        unsafe extern "C" {
            fn wb_tree_modified_color() -> u32;
        }
        unsafe { wb_tree_modified_color() }
    }
    pub fn git_palette(&self) -> [u32; 6] {
        let mut colors = [0; 6];
        unsafe { wb_git_palette(colors.as_mut_ptr()) }
        colors
    }
    pub fn font_families(&self) -> Vec<String> {
        let mut list: Option<String> = None;
        unsafe { wb_font_families(utf8_output(&mut list), receive_utf8) }
        list.unwrap_or_default().lines().map(String::from).collect()
    }
    pub fn apply_style(
        &self,
        fonts: &workbench_services::appearance::Fonts,
        background: Option<u32>,
    ) -> bool {
        self.update_style(fonts, background, None).is_some()
    }
    pub fn config_errors(&self) -> (usize, String) {
        unsafe extern "C" {
            fn wb_error_text(
                ptr: *mut c_void,
                callback: extern "C" fn(*mut c_void, *const u8, usize),
            ) -> usize;
        }
        let mut text: Option<String> = None;
        let count = unsafe { wb_error_text(utf8_output(&mut text), receive_utf8) };
        (count, text.unwrap_or_default())
    }
    pub fn update_style(
        &self,
        fonts: &workbench_services::appearance::Fonts,
        background: Option<u32>,
        file: Option<&Path>,
    ) -> Option<u32> {
        self.update_configured_style(fonts, background, file, false)
    }
    /// Reapply the last successfully loaded theme after the effective AppKit
    /// appearance changes. Do not read the config file or pending edits.
    pub fn sync_appearance(&self, custom_background: bool) -> bool {
        unsafe extern "C" {
            fn wb_sync_appearance(custom: bool, colors: *mut u32) -> bool;
        }
        let mut colors = [0u32; 2];
        if !unsafe { wb_sync_appearance(custom_background, colors.as_mut_ptr()) } {
            return false;
        }
        BASE_COLOR.set(colors[0]);
        TEXT_COLOR.set(colors[1]);
        true
    }
    pub fn update_configured_style(
        &self,
        fonts: &workbench_services::appearance::Fonts,
        background: Option<u32>,
        file: Option<&Path>,
        defaults: bool,
    ) -> Option<u32> {
        fonts.validate().ok()?;
        if let Some(path) = file {
            let name = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
            if !unsafe { wb_stage_config(name.as_ptr(), defaults) } {
                return None;
            }
        }
        let strings = fonts.0.each_ref().map(|font| {
            font.family
                .as_deref()
                .and_then(|name| CString::new(name).ok())
        });
        let names = strings
            .each_ref()
            .map(|name| name.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()));
        let sizes = fonts.0.each_ref().map(|font| font.size.unwrap_or_default());
        let mut colors = [0u32; 2];
        unsafe {
            wb_apply_style(
                names.as_ptr(),
                sizes.as_ptr(),
                background.unwrap_or(u32::MAX),
                colors.as_mut_ptr(),
            )
        }
        .then(|| {
            BASE_COLOR.set(colors[0]);
            TEXT_COLOR.set(colors[1]);
            colors[0]
        })
    }
    pub fn for_directory(&self, root: &Path) -> Self {
        Self {
            runtime: self.runtime.clone(),
            root: CString::new(root.as_os_str().as_encoded_bytes()).expect("canonical path"),
            directory: ManagedDirectory::capture(root).ok(),
            smoke: self.smoke,
        }
    }
    pub fn busy(&self) -> bool {
        unsafe { wb_busy() }
    }
    pub fn pane(&self, kind: Kind, window: &mut Window, cx: &mut App) -> Pane {
        if let Some(pane) = self.make_pane(kind, window, cx, None, None) {
            return pane;
        }
        if kind == Kind::Terminal {
            return self.failed_terminal(window, cx);
        }
        panic!("Could not attach workspace view")
    }
    /// Reserve routing now. Never postpone creating a terminal or a PTY.
    pub fn deferred_control(
        &self,
        kind: Kind,
        source: &Pane,
        window: &mut Window,
        cx: &mut App,
    ) -> Pane {
        let make = match kind {
            Kind::Source => wb_editor as unsafe extern "C" fn() -> *mut c_void,
            Kind::Query => wb_query,
            Kind::Color => wb_color_well,
            _ => panic!("only local controls may be deferred"),
        };
        let primary = Rc::downgrade(&source.owner);
        let owner = Rc::new(PaneView {
            raw: Default::default(),
            factory: std::cell::RefCell::new(Some(Box::new(move || {
                let view =
                    OwnedView(NonNull::new(unsafe { make() }).expect("could not create control"));
                if kind == Kind::Source
                    && let Some(primary) = primary.upgrade()
                {
                    unsafe extern "C" {
                        fn wb_inherit_editor_face(
                            view: *mut c_void,
                            source: *mut c_void,
                            pattern: bool,
                        );
                    }
                    unsafe { wb_inherit_editor_face(view.0.as_ptr(), primary.0.as_ptr(), false) };
                }
                #[cfg(any(debug_assertions, feature = "startup-metrics"))]
                if std::env::var_os("WB_CONTROL_METRICS").is_some() {
                    eprintln!(
                        "BASIC-R materialized {}",
                        match kind {
                            Kind::Source => "editor",
                            Kind::Color => "color",
                            _ => "query",
                        }
                    );
                }
                view
            }))),
        });
        let control = owner.clone();
        // SAFETY: the closure holds the +1 reference until the view is
        // attached. These controls never transfer to another host.
        let view = unsafe { NativeView::new_deferred(move || control.0, window, cx) };
        view.set_background(gpui::rgb(BASE_COLOR.get()), cx);
        Pane {
            generation: next_attachment(),
            inspector: Default::default(),
            titles: Default::default(),
            view,
            owner,
            kind,
            smoke: self.smoke,
            _runtime: self.runtime.clone(),
        }
    }
    /// Preserve the window and keyboard routing if Zig cannot open the first
    /// surface. No PTY, process, or input destination exists behind this view.
    pub fn failed_terminal(&self, window: &mut Window, cx: &mut App) -> Pane {
        eprintln!("BASIC-R: Ghostty terminal initialization failed");
        self.make_pane(Kind::FailedTerminal, window, cx, None, None)
            .expect("Could not attach terminal error view")
    }
    #[cfg(debug_assertions)]
    pub fn fixture_fail_next_terminal(&self) {
        unsafe extern "C" {
            fn wb_fixture_fail_next_terminal() -> bool;
        }
        assert!(self.smoke && unsafe { wb_fixture_fail_next_terminal() });
    }
    pub fn fixture_pending(&self) -> bool {
        self.smoke && unsafe { wb_fixture_pending() }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_invalid_cwd(&self) -> bool {
        if !self.smoke || std::env::var_os("WB_MANAGED_TEST").is_none() {
            return false;
        }
        let Ok(root) = self.root.to_str() else {
            return false;
        };
        let file = Path::new(root).join(".git/managed-test.conf");
        if !file.is_file() {
            return false;
        }
        // Directly exercise Ghostty's last line of defense, bypassing the
        // Rust directory guard. No PTY should be created for either request.
        let directory = CString::new(file.as_os_str().as_encoded_bytes()).unwrap();
        [std::ptr::null(), c"codex".as_ptr()]
            .into_iter()
            .all(|cli| {
                let p = unsafe {
                    wb_terminal(
                        directory.as_ptr(),
                        true,
                        0,
                        cli,
                        c"/bin/cat".as_ptr(),
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        false,
                    )
                };
                if let Some(p) = NonNull::new(p) {
                    drop(OwnedView(p));
                    return false;
                }
                true
            })
    }
    pub fn fixture_screenshot(&self, pane: &Pane, label: &CStr) {
        if self.smoke {
            unsafe { wb_fixture_screenshot(pane.ptr(), label.as_ptr()) }
        }
    }
    pub fn initial_shell(&self, input: &str, window: &mut Window, cx: &mut App) -> Option<Pane> {
        let input = CString::new(input).ok()?;
        self.make_pane(Kind::Terminal, window, cx, Some((c"", &input)), None)
    }
    pub fn project_shell(&self, window: &mut Window, cx: &mut App) -> Option<Pane> {
        self.make_pane(Kind::ProjectShell, window, cx, None, None)
    }
    pub fn shell(&self, window: &mut Window, cx: &mut App) -> Option<Pane> {
        self.make_pane(Kind::Terminal, window, cx, None, None)
    }
    pub fn child_shell(
        &self,
        child: &ChildShell,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Pane> {
        // A null cwd and zero points let Ghostty use its configured defaults.
        // In particular, don't substitute the parent's Engine root here.
        let p = unsafe {
            wb_child_shell(
                child
                    .directory
                    .as_ref()
                    .map_or(std::ptr::null(), |s| s.as_ptr()),
                self.smoke,
                child.context,
                child.font_size,
                child.quick || titles::quick_host(window),
            )
        };
        self.finish_pane(p, Kind::Terminal, window, cx)
    }
    pub fn service(&self, script: &str, window: &mut Window, cx: &mut App) -> Option<Pane> {
        let root = Path::new(self.root.to_str().ok()?);
        let command = self
            .directory?
            .command(root, ManagedProgram::Service(script), self.smoke)
            .ok()?;
        let command = CString::new(command).ok()?;
        self.make_pane(Kind::Service, window, cx, Some((c"", &command)), None)
    }
    pub fn codex(
        &self,
        path: &Path,
        launch: Launch<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Pane> {
        #[cfg(debug_assertions)]
        let wrapper = (self.smoke && std::env::var_os("WB_MANAGED_TEST").is_none())
            .then(|| std::env::var_os("WB_NPM_CLI"))
            .flatten()
            .map(std::path::PathBuf::from);
        #[cfg(debug_assertions)]
        let path = wrapper.as_deref().unwrap_or(path);
        let root = Path::new(self.root.to_str().ok()?);
        let script = launch.script(path, self.smoke)?;
        let command = self
            .directory?
            .command(root, ManagedProgram::Codex(&script), self.smoke)
            .ok()?;
        let command = CString::new(command).ok()?;
        self.make_pane(Kind::Codex, window, cx, Some((c"codex", &command)), None)
    }
    pub fn copy(&self, text: &str) -> bool {
        CString::new(text).is_ok_and(|s| unsafe { wb_copy(s.as_ptr()) })
    }
    fn make_pane(
        &self,
        kind: Kind,
        window: &mut Window,
        cx: &mut App,
        cli: Option<(&CStr, &CStr)>,
        request: Option<&scripting::Request>,
    ) -> Option<Pane> {
        let project = if kind == Kind::ProjectShell && (!self.smoke || project_shell::isolated()) {
            project_shell::bundled(self.smoke)
        } else {
            None
        };
        // The bridge returns a +1 retained, unattached NSView. GPUI takes a second retain.
        let p = unsafe {
            match kind {
                Kind::Terminal | Kind::ProjectShell | Kind::Ime | Kind::Bulk | Kind::Exit => {
                    wb_terminal(
                        self.root.as_ptr(),
                        self.smoke,
                        match kind {
                            Kind::Ime => 1,
                            Kind::Bulk => 2,
                            Kind::Exit => 3,
                            _ => 0,
                        },
                        project.as_ref().map_or(std::ptr::null(), |_| c"".as_ptr()),
                        project.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                        cli.map_or(std::ptr::null(), |(_, input)| input.as_ptr()),
                        request.map_or(std::ptr::null_mut(), |r| r.raw()),
                        request.is_some() && titles::quick_host(window),
                    )
                }
                Kind::Service => wb_terminal(
                    self.root.as_ptr(),
                    self.smoke,
                    0,
                    std::ptr::null(),
                    cli?.1.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    false,
                ),
                Kind::Codex => wb_terminal(
                    self.root.as_ptr(),
                    self.smoke,
                    0,
                    cli?.0.as_ptr(),
                    cli?.1.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    false,
                ),
                Kind::TerminalLauncher | Kind::FailedTerminal => wb_terminal_launcher(),
                Kind::Source => wb_editor(),
                Kind::Preview => wb_web(),
                Kind::Color => wb_color_well(),
                Kind::Search => wb_search(),
                Kind::Query => wb_query(),
                Kind::SearchPreview => wb_search_preview(),
            }
        };
        self.finish_pane(p, kind, window, cx)
    }
    fn finish_pane(
        &self,
        p: *mut c_void,
        kind: Kind,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Pane> {
        let owner = OwnedView(NonNull::new(p)?);
        let view = unsafe { NativeView::new(owner.0, window, cx) }.ok()?;
        view.set_background(gpui::rgb(BASE_COLOR.get()), cx);
        Some(Pane {
            generation: next_attachment(),
            inspector: Default::default(),
            titles: if matches!(
                kind,
                Kind::Terminal
                    | Kind::Service
                    | Kind::ProjectShell
                    | Kind::Codex
                    | Kind::Exit
                    | Kind::Ime
                    | Kind::Bulk
            ) {
                titles::Titles::starting(std::time::Instant::now())
            } else {
                Default::default()
            },
            view,
            owner: Rc::new(PaneView::ready(owner)),
            kind,
            smoke: self.smoke,
            _runtime: self.runtime.clone(),
        })
    }
}
use workbench_services::workspace::ordinary::QuickScreens;
thread_local! {
    static QUICK_SCREENS: std::cell::RefCell<QuickScreens> = Default::default();
}
pub fn restore_quick_screens(screens: QuickScreens) {
    QUICK_SCREENS.set(screens);
}
#[cfg(debug_assertions)]
pub fn fixture_quick_resize(resize: bool) -> bool {
    unsafe extern "C" {
        fn wb_fixture_quick_resize(resize: bool) -> bool;
    }
    unsafe { wb_fixture_quick_resize(resize) }
}
#[cfg(debug_assertions)]
#[test]
fn quick_terminal_positions_sizes_and_dock_overlap() {
    unsafe extern "C" {
        fn wb_fixture_quick_layout() -> bool;
    }
    assert!(unsafe { wb_fixture_quick_layout() })
}
#[cfg(debug_assertions)]
#[test]
fn quick_script_environment_keeps_other_keys_and_overrides_duplicates() {
    unsafe extern "C" {
        fn wb_fixture_quick_environment() -> bool;
    }
    assert!(unsafe { wb_fixture_quick_environment() })
}
pub fn quick_screens() -> QuickScreens {
    unsafe extern "C" {
        fn wb_quick_save_visible_size();
    }
    // The native callback may update QUICK_SCREENS. Borrow only afterwards.
    unsafe { wb_quick_save_visible_size() }
    QUICK_SCREENS.with_borrow(Clone::clone)
}
#[unsafe(no_mangle)]
extern "C" fn wb_quick_frame(uuid: *const [u8; 16], values: *mut [f64; 5], save: bool) -> bool {
    // AppKit supplies stack arrays for this synchronous main-thread callback.
    let (id, v) = unsafe { (*uuid, &mut *values) };
    let [width, height, scale, w, h] = *v;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    QUICK_SCREENS.with_borrow_mut(|cache| {
        if let Some([w, h]) = cache.frame(id, [width, height, scale], save.then_some([w, h]), now) {
            v[3] = w;
            v[4] = h;
            true
        } else {
            false
        }
    })
}
// Give all synchronous UTF-8 receivers an identically typed destination
// before erasing the pointer for C. Native code can omit the callback.
fn utf8_output(slot: &mut Option<String>) -> *mut c_void {
    std::ptr::from_mut(slot).cast()
}

#[test]
fn utf8_callback_distinguishes_no_value_empty_and_non_ascii() {
    let mut slot = None;
    assert_eq!(slot, None);
    receive_utf8(utf8_output(&mut slot), std::ptr::null(), 0);
    assert_eq!(slot.as_deref(), Some(""));
    let path = "文件夹 1/🍊";
    receive_utf8(utf8_output(&mut slot), path.as_ptr(), path.len());
    assert_eq!(slot.as_deref(), Some(path));
    receive_utf8(utf8_output(&mut slot), [0xffu8].as_ptr(), 1);
    assert_eq!(slot, None);
}
extern "C" fn receive_utf8(output: *mut c_void, data: *const u8, len: usize) {
    // NSData stays live for this synchronous call. Empty NSData may use NULL.
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    unsafe {
        *output.cast::<Option<String>>() = std::str::from_utf8(bytes).ok().map(str::to_owned);
    }
}

impl Pane {
    pub fn color(&self) -> u32 {
        assert!(self.kind == Kind::Color);
        unsafe { wb_get_color(self.ptr()) }
    }
    pub fn set_color(&self, value: Option<u32>) {
        assert!(self.kind == Kind::Color);
        unsafe { wb_set_color(self.ptr(), value.unwrap_or_default(), value.is_none()) }
    }
    pub fn bind_query(&self, terminal: &Pane) {
        assert!(self.kind == Kind::Query);
        unsafe { wb_bind_query(self.ptr(), terminal.terminal()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_folder(&self, cancel: bool) -> bool {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_folder_cancel(ptr: *mut c_void) -> bool;
            fn wb_fixture_folder_closed(ptr: *mut c_void) -> bool;
        }
        unsafe {
            if cancel {
                wb_fixture_folder_cancel(self.ptr())
            } else {
                wb_fixture_folder_closed(self.ptr())
            }
        }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_folder_target(&self, path: &Path, accept: bool) -> bool {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_folder_target(
                ptr: *mut c_void,
                path: *const c_char,
                accept: bool,
            ) -> bool;
        }
        let path = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        unsafe { wb_fixture_folder_target(self.ptr(), path.as_ptr(), accept) }
    }
    pub fn choose_search_folder(&self, path: &Path, title: &str) -> bool {
        assert!(self.kind == Kind::Query);
        let (Ok(path), Ok(title)) = (
            CString::new(path.as_os_str().as_encoded_bytes()),
            CString::new(title),
        ) else {
            return false;
        };
        unsafe extern "C" {
            fn wb_search_folder(
                ptr: *mut c_void,
                path: *const c_char,
                title: *const c_char,
            ) -> bool;
        }
        unsafe { wb_search_folder(self.ptr(), path.as_ptr(), title.as_ptr()) }
    }
    pub fn chosen_search_folder(&self) -> Option<std::path::PathBuf> {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_search_folder_result(
                ptr: *mut c_void,
                output: *mut c_void,
                receive: extern "C" fn(*mut c_void, *const u8, usize),
            );
        }
        let mut path = None;
        unsafe { wb_search_folder_result(self.ptr(), utf8_output(&mut path), receive_utf8) }
        path.filter(|p| !p.is_empty()).map(Into::into)
    }
    pub fn search_preview_background(&self, rgb: u32) {
        assert!(self.kind == Kind::SearchPreview);
        unsafe extern "C" {
            fn wb_search_preview_background(ptr: *mut c_void, rgb: u32);
        }
        unsafe { wb_search_preview_background(self.ptr(), rgb) }
    }
    pub fn search_lines<'a>(
        &self,
        selected: usize,
        lines: impl Iterator<Item = (usize, &'a str, std::ops::Range<usize>)>,
    ) {
        assert!(self.kind == Kind::SearchPreview);
        #[repr(C)]
        struct Line {
            data: *const u8,
            size: usize,
            number: usize,
            start: usize,
            length: usize,
        }
        unsafe extern "C" {
            fn wb_search_lines(ptr: *mut c_void, lines: *const Line, count: usize, selected: usize);
        }
        let spans: Vec<_> = lines
            .map(|(number, text, highlight)| Line {
                data: text.as_ptr(),
                size: text.len(),
                number,
                start: text[..highlight.start].encode_utf16().count(),
                length: text[highlight].encode_utf16().count(),
            })
            .collect();
        // AppKit copies text synchronously while every borrowed line is live.
        unsafe { wb_search_lines(self.ptr(), spans.as_ptr(), spans.len(), selected) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_search_selection(&self) -> bool {
        assert!(self.kind == Kind::SearchPreview);
        unsafe extern "C" {
            fn wb_fixture_search_selection(ptr: *mut c_void) -> bool;
        }
        unsafe { wb_fixture_search_selection(self.ptr()) }
    }
    pub fn search_field(&self, pattern: bool) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_search_field(ptr: *mut c_void, pattern: bool);
        }
        unsafe { wb_search_field(self.ptr(), pattern) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_search_paste(&self) -> bool {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_search_paste(ptr: *mut c_void) -> bool;
        }
        unsafe { wb_fixture_search_paste(self.ptr()) }
    }
    pub fn poll_file_find(&self, enabled: bool) -> bool {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_poll_file_find(ptr: *mut c_void, enabled: bool) -> bool;
        }
        unsafe { wb_poll_file_find(self.ptr(), enabled) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_find_route(&self) -> bool {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_find_route(ptr: *mut c_void) -> bool;
        }
        unsafe { wb_fixture_find_route(self.ptr()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_file_find(&self, terminal: bool) -> bool {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_file_find(ptr: *mut c_void, terminal: bool) -> bool;
        }
        unsafe { wb_fixture_file_find(self.ptr(), terminal) }
    }
    pub fn watch_query(&self, w: &Window, wake: impl Fn() + 'static) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_watch_query(ptr: *mut c_void, host: *mut c_void, wake: &block2::Block<dyn Fn()>);
        }
        if let Ok(handle) = HasWindowHandle::window_handle(w)
            && let RawWindowHandle::AppKit(v) = handle.as_raw()
        {
            // The local event monitor retains this block until its query is released.
            let wake = block2::RcBlock::new(wake);
            unsafe { wb_watch_query(self.ptr(), v.ns_view.as_ptr(), &wake) }
        }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_search_move(&self, down: bool) -> bool {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_search_move(ptr: *mut c_void, down: bool) -> bool;
        }
        unsafe { wb_fixture_search_move(self.ptr(), down) }
    }
    pub fn fixture_query_return(&self) -> bool {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_query_return(ptr: *mut c_void) -> bool;
        }
        unsafe { wb_fixture_query_return(self.ptr()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_filter_arrows(&self) -> bool {
        assert!(self.smoke && self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_filter_arrows(ptr: *mut c_void) -> bool;
        }
        unsafe { wb_fixture_filter_arrows(self.ptr()) }
    }
    pub fn fixture_shift(&self, pane: &Pane) -> Option<String> {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_shift(
                ptr: *mut c_void,
                term: *mut c_void,
                out: *mut c_void,
                receive: extern "C" fn(*mut c_void, *const u8, usize),
            );
        }
        let mut value: Option<String> = None;
        if cfg!(debug_assertions) && self.smoke {
            unsafe {
                wb_fixture_shift(
                    self.ptr(),
                    pane.terminal(),
                    utf8_output(&mut value),
                    receive_utf8,
                )
            }
        }
        Self::seed(value)
    }
    pub fn pending_query(&self, cli: Option<&Path>) -> Option<String> {
        assert!(self.kind == Kind::Query);
        let path = cli.map_or(&[][..], |p| p.as_os_str().as_encoded_bytes());
        let mut value: Option<String> = None;
        unsafe {
            wb_pending_query(
                self.ptr(),
                path.as_ptr(),
                path.len(),
                utf8_output(&mut value),
                receive_utf8,
            )
        }
        Self::seed(value)
    }
    fn seed(value: Option<String>) -> Option<String> {
        value.map(|s| {
            let limited;
            let s = if s.len() > 4096 {
                let units = s.encode_utf16().take(4096).collect::<Vec<_>>();
                limited = String::from_utf16_lossy(&units);
                &limited
            } else {
                &s
            };
            s.trim_start()
                .split([
                    '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
                ])
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned()
        })
    }
    pub fn basket_field(&self) {
        unsafe extern "C" {
            fn wb_basket_field(ptr: *mut c_void);
        }
        self.multiline(3);
        unsafe { wb_basket_field(self.ptr()) }
    }
    pub fn multiline(&self, lines: i32) {
        assert!(self.kind == Kind::Query);
        self.owner
            .configure(move |p| unsafe { wb_multiline(p, lines) })
    }
    pub fn message_field(&self, minimum: i32, lines: i32) {
        assert!(self.kind == Kind::Query && minimum >= 1 && lines >= minimum);
        unsafe extern "C" {
            fn wb_message_field(view: *mut c_void, minimum: i32, lines: i32);
        }
        self.owner
            .configure(move |p| unsafe { wb_message_field(p, minimum, lines) })
    }
    pub fn message_background(&self, rgb: u32) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_message_background(view: *mut c_void, rgb: u32);
        }
        unsafe { wb_message_background(self.ptr(), rgb) };
    }
    pub fn field_height(&self) -> f32 {
        assert!(self.kind == Kind::Query);
        unsafe { wb_field_height(self.ptr()) }
    }
    pub fn query_enabled(&self, enabled: bool) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_query_enabled(ptr: *mut c_void, enabled: bool);
        }
        unsafe { wb_query_enabled(self.ptr(), enabled) }
    }
    pub fn appearance_field(&self, select: bool) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_appearance_field(ptr: *mut c_void, select: bool);
        }
        unsafe { wb_appearance_field(self.ptr(), select) }
    }
    pub fn query_hex(&self, label: &str) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_query_hex(ptr: *mut c_void, label: *const c_char);
        }
        if let Ok(label) = CString::new(label) {
            unsafe { wb_query_hex(self.ptr(), label.as_ptr()) }
        }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_input_label(&self, label: &str, command: bool) -> bool {
        unsafe extern "C" {
            fn wb_fixture_input_label(
                ptr: *mut c_void,
                expected: *const c_char,
                command: bool,
            ) -> bool;
        }
        let label = CString::new(label).unwrap();
        self.smoke
            && matches!(self.kind, Kind::Search | Kind::Query)
            && unsafe { wb_fixture_input_label(self.ptr(), label.as_ptr(), command) }
    }
    pub fn launcher_pair(inputs: &[Self; 2]) {
        assert!(inputs.iter().all(|p| p.kind == Kind::Query));
        unsafe extern "C" {
            fn wb_launcher_pair(first: *mut c_void, second: *mut c_void);
        }
        unsafe { wb_launcher_pair(inputs[0].ptr(), inputs[1].ptr()) }
    }
    pub fn launcher_command(&self, label: &str) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_launcher_command(view: *mut c_void, label: *const c_char);
        }
        let label = CString::new(label).unwrap_or_default();
        unsafe { wb_launcher_command(self.ptr(), label.as_ptr()) }
    }
    pub fn launcher_select_all(&self) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_launcher_select(view: *mut c_void);
        }
        unsafe { wb_launcher_select(self.ptr()) }
    }
    pub fn query_accessibility_label(&self, label: &str) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_query_accessibility_label(view: *mut c_void, label: *const c_char);
        }
        let label = CString::new(label).unwrap_or_default();
        unsafe { wb_query_accessibility_label(self.ptr(), label.as_ptr()) }
    }
    pub fn query_help(&self, label: &str) {
        assert!(self.kind == Kind::Query);
        let label = CString::new(label).unwrap_or_default();
        unsafe { wb_query_help(self.ptr(), label.as_ptr()) }
    }
    pub fn plain_field(&self) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_plain_field(ptr: *mut c_void);
        }
        self.owner.configure(|p| unsafe { wb_plain_field(p) })
    }
    pub fn tree_filter(&self) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_tree_filter(ptr: *mut c_void);
        }
        unsafe { wb_tree_filter(self.ptr()) }
    }
    pub fn branch_filter(&self) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_branch_filter(ptr: *mut c_void);
        }
        unsafe { wb_branch_filter(self.ptr()) }
    }
    pub fn about_label(&self, text: &str, width: f32, role: u8) -> f32 {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_about_label(ptr: *mut c_void, text: *const c_char, width: f32, role: u8) -> f32;
        }
        let text = CString::new(text).unwrap_or_default();
        unsafe { wb_about_label(self.ptr(), text.as_ptr(), width, role) }
    }
    pub fn label_color(&self, color: u32) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_label_color(ptr: *mut c_void, rgb: u32);
        }
        unsafe { wb_label_color(self.ptr(), color) }
    }
    pub fn file_rows(&self, text: &str) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_file_rows(ptr: *mut c_void, text: *const c_char);
        }
        let text = CString::new(text).expect("Git paths cannot contain NUL");
        unsafe { wb_file_rows(self.ptr(), text.as_ptr()) }
    }
    pub fn selectable_label(&self, text: &str, width: f32) -> f32 {
        self.selectable_lines(text, width, 0, false)
    }
    /// Limit display lines without truncating the selectable backing string.
    pub fn selectable_lines(&self, text: &str, width: f32, lines: u32, middle: bool) -> f32 {
        self.measured_label(text, width, lines, middle, false)
    }
    pub fn selectable_caption(&self, text: &str, width: f32) -> f32 {
        self.measured_label(text, width, 0, false, true)
    }
    fn measured_label(
        &self,
        text: &str,
        width: f32,
        lines: u32,
        middle: bool,
        caption: bool,
    ) -> f32 {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_selectable_label(
                ptr: *mut c_void,
                text: *const c_char,
                width: f32,
                lines: u32,
                middle: bool,
                caption: bool,
            ) -> f32;
        }
        let text = CString::new(text).unwrap_or_default();
        unsafe { wb_selectable_label(self.ptr(), text.as_ptr(), width, lines, middle, caption) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_file_rows(&self, end: bool) -> bool {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_fixture_file_rows(ptr: *mut c_void, end: bool) -> bool;
        }
        self.smoke && unsafe { wb_fixture_file_rows(self.ptr(), end) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_label_copy(&self, expected: &str) -> bool {
        assert!(matches!(self.kind, Kind::Query | Kind::Source));
        unsafe extern "C" {
            fn wb_fixture_label_copy(ptr: *mut c_void, expected: *const c_char) -> bool;
        }
        let text = CString::new(expected).unwrap_or_default();
        self.smoke && unsafe { wb_fixture_label_copy(self.ptr(), text.as_ptr()) }
    }
    /// One-time setup only. Later edits must go through set_query.
    pub fn initial_query(&self, label: &str) {
        assert!(self.kind == Kind::Query);
        let label = CString::new(label).unwrap_or_default();
        self.owner
            .configure(move |p| unsafe { wb_set_query(p, label.as_ptr(), c"".as_ptr()) })
    }
    pub fn set_query(&self, label: &str, value: Option<&str>) {
        assert!(self.kind == Kind::Query);
        let label = CString::new(label).unwrap_or_default();
        let value = value.and_then(|s| CString::new(s).ok());
        unsafe {
            wb_set_query(
                self.ptr(),
                label.as_ptr(),
                value.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            )
        }
    }
    pub fn query(&self) -> Option<(String, i32)> {
        assert!(self.kind == Kind::Query);
        let mut value: Option<String> = None;
        let cmd = unsafe { wb_get_query(self.ptr(), utf8_output(&mut value), receive_utf8) };
        value.map(|s| (s, cmd))
    }

    fn ptr(&self) -> *mut c_void {
        self.owner.0.as_ptr()
    }
    pub fn needs_launch(&self) -> bool {
        self.kind == Kind::TerminalLauncher
    }
    pub fn initialization_failed(&self) -> bool {
        self.kind == Kind::FailedTerminal
    }
    fn terminal(&self) -> *mut c_void {
        assert!(matches!(
            self.kind,
            Kind::Terminal
                | Kind::ProjectShell
                | Kind::TerminalLauncher
                | Kind::FailedTerminal
                | Kind::Service
                | Kind::Ime
                | Kind::Codex
                | Kind::Bulk
                | Kind::Exit
        ));
        self.ptr()
    }
    /// Resolve project editor typography once from the leftmost live surface.
    /// The native cache is invalidated on cell-size, scale and config changes.
    pub fn sync_editor_faces(&self, editors: &[&Pane; 4]) {
        unsafe extern "C" {
            fn wb_match_editor_faces(
                terminal: *mut c_void,
                editors: *const *mut c_void,
                count: usize,
            );
        }
        let mut views = [std::ptr::null_mut(); 4];
        let mut count = 0;
        for p in editors {
            assert!(p.kind == Kind::Source);
            if let Some(view) = p.owner.raw.get() {
                views[count] = view.0.as_ptr();
                count += 1;
            }
        }
        unsafe { wb_match_editor_faces(self.terminal(), views.as_ptr(), count) }
    }
    pub fn inherit_editor_face(&self, source: &Pane) {
        assert!(source.kind == Kind::Source && matches!(self.kind, Kind::Source | Kind::Query));
        unsafe extern "C" {
            fn wb_inherit_editor_face(view: *mut c_void, source: *mut c_void, pattern: bool);
        }
        unsafe { wb_inherit_editor_face(self.ptr(), source.ptr(), self.kind == Kind::Query) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_syntax_range(&self, start: usize, len: usize, role: usize) -> bool {
        unsafe extern "C" {
            fn wb_fixture_syntax_range(
                view: *mut c_void,
                start: usize,
                len: usize,
                role: usize,
            ) -> bool;
        }
        self.smoke && unsafe { wb_fixture_syntax_range(self.editor(), start, len, role) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_syntax_color(&self, role: usize, diff: bool) -> u32 {
        unsafe extern "C" {
            fn wb_fixture_syntax_color(view: *mut c_void, role: usize, diff: bool) -> u32;
        }
        assert!(self.kind == Kind::Source);
        unsafe { wb_fixture_syntax_color(self.ptr(), role, diff) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_editor_colors(&self, bg: u32, fg: u32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_editor_colors(view: *mut c_void, bg: u32, fg: u32) -> bool;
        }
        assert!(self.kind == Kind::Source);
        unsafe { wb_fixture_editor_colors(self.ptr(), bg, fg) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_editor_face(&self) -> Option<(String, f32)> {
        unsafe extern "C" {
            fn wb_fixture_editor_face(
                view: *mut c_void,
                context: *mut c_void,
                receive: extern "C" fn(*mut c_void, *const u8, usize),
            ) -> f64;
        }
        assert!(self.kind == Kind::Source);
        let mut name: Option<String> = None;
        let points =
            unsafe { wb_fixture_editor_face(self.ptr(), utf8_output(&mut name), receive_utf8) };
        Some((name?, points as f32))
    }
    pub fn editor_grid(&self, maximum: f32) -> (f32, f32) {
        unsafe extern "C" {
            fn wb_editor_grid(view: *mut c_void, maximum: f32, out: *mut f32);
        }
        assert!(self.kind == Kind::Source);
        let mut measures = [0.; 2];
        unsafe { wb_editor_grid(self.ptr(), maximum, measures.as_mut_ptr()) };
        (measures[0], measures[1])
    }
    pub fn surface_font(&self) -> Option<(String, f32)> {
        let mut family: Option<String> = None;
        let points =
            unsafe { wb_surface_font(self.terminal(), utf8_output(&mut family), receive_utf8) }
                as f32;
        Some((family?, points))
    }
    pub fn load(&self, text: &str) {
        assert!(matches!(self.kind, Kind::Source | Kind::Preview));
        if text.is_empty() && self.owner.raw.get().is_none() {
            return;
        }
        let s = CString::new(text).expect("cannot display embedded NUL");
        unsafe { wb_load(self.ptr(), s.as_ptr(), false) }
    }
    /// Keep the selection AppKit creates on the first assignment to a new editor.
    pub fn load_initial_source(&self, text: &str) {
        assert!(self.kind == Kind::Source);
        let s = CString::new(text).expect("cannot display embedded NUL");
        unsafe { wb_load(self.ptr(), s.as_ptr(), true) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_preview_colors(&self, bg: u32, fg: u32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_preview_colors(view: *mut c_void, bg: u32, fg: u32) -> bool;
        }
        assert!(self.kind == Kind::Preview);
        unsafe { wb_fixture_preview_colors(self.ptr(), bg, fg) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_picture_wheel(&self, delta: i32, command: bool) {
        unsafe extern "C" {
            fn wb_fixture_picture_wheel(ptr: *mut c_void, delta: i32, command: bool) -> bool;
        }
        assert!(
            self.kind == Kind::Preview
                && unsafe { wb_fixture_picture_wheel(self.ptr(), delta, command) }
        );
    }
    pub fn picture_zoom(&self, percent: u32) -> bool {
        unsafe extern "C" {
            fn wb_picture_zoom(ptr: *mut c_void, percent: u32) -> bool;
        }
        self.kind == Kind::Preview && unsafe { wb_picture_zoom(self.ptr(), percent) }
    }
    pub fn clear_preview(&self) {
        assert!(self.kind == Kind::Preview);
        unsafe { wb_clear_preview(self.ptr()) }
    }
    pub fn preview(
        &self,
        root: &Path,
        path: &Path,
        html: String,
        picture: Option<(&str, std::sync::Arc<FileBytes>)>,
    ) -> bool {
        assert!(self.kind == Kind::Preview);
        let (Ok(root), Ok(path)) = (
            CString::new(root.as_os_str().as_encoded_bytes()),
            CString::new(path.as_os_str().as_encoded_bytes()),
        ) else {
            return false;
        };
        if root.to_str().is_err() || path.to_str().is_err() || html.as_bytes().contains(&0) {
            return false;
        }
        let (mime, image) = match picture {
            Some((mime, bytes)) => {
                let Ok(mime) = CString::new(mime) else {
                    return false;
                };
                (Some(mime), PreviewBuffer::transfer(bytes))
            }
            None => (
                None,
                PreviewBuffer {
                    bytes: std::ptr::null(),
                    len: 0,
                    owner: std::ptr::null(),
                },
            ),
        };
        unsafe {
            wb_preview(
                self.ptr(),
                root.as_ptr(),
                path.as_ptr(),
                PreviewBuffer::transfer(std::sync::Arc::new(html.into_bytes().into())),
                image,
                mime.as_ref().map_or(std::ptr::null(), |m| m.as_ptr()),
            )
        }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_preview_stats(&self, fail_next: bool) -> [u64; 4] {
        unsafe extern "C" {
            fn wb_fixture_preview_stats(view: *mut c_void, out: *mut u64, fail_next: bool);
        }
        assert!(self.smoke && self.kind == Kind::Preview);
        let mut stats = [0; 4];
        unsafe { wb_fixture_preview_stats(self.ptr(), stats.as_mut_ptr(), fail_next) };
        stats
    }
    pub fn preview_event(&self) -> Option<PreviewEvent> {
        assert!(self.kind == Kind::Preview);
        extern "C" fn receive(ptr: *mut c_void, value: *const c_char, error: bool) {
            let event = if value.is_null() {
                PreviewEvent::Loaded
            } else {
                let text = unsafe { CStr::from_ptr(value) }
                    .to_string_lossy()
                    .into_owned();
                if error {
                    PreviewEvent::Failed(text)
                } else {
                    PreviewEvent::Link(text)
                }
            };
            unsafe {
                *ptr.cast::<Option<PreviewEvent>>() = Some(event);
            }
        }
        let mut event = None;
        unsafe { wb_preview_event(self.ptr(), std::ptr::from_mut(&mut event).cast(), receive) }
        event.or_else(|| {
            u32::try_from(unsafe { wb_take_picture_zoom(self.ptr()) })
                .ok()
                .map(PreviewEvent::PictureZoom)
        })
    }
    pub fn search_step(&self, backwards: bool) {
        assert!(self.kind == Kind::Search);
        unsafe { wb_search_step(self.ptr(), backwards) }
    }
    pub fn find_source(&self, command: SourceFind) -> bool {
        unsafe { wb_find_source(self.editor(), command as i32) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_editor_draft(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_editor_draft(ptr: *mut c_void) -> bool;
        }
        self.smoke && unsafe { wb_fixture_editor_draft(self.editor()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_source_mark(&self, begin: bool) -> bool {
        unsafe extern "C" {
            fn wb_fixture_source_mark(ptr: *mut c_void, begin: bool) -> bool;
        }
        self.smoke && unsafe { wb_fixture_source_mark(self.editor(), begin) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_source_history(&self, invoke: i32, keyboard: bool) -> i32 {
        unsafe extern "C" {
            fn wb_fixture_source_history(editor: *mut c_void, invoke: i32, keyboard: bool) -> i32;
        }
        assert!(self.smoke);
        unsafe { wb_fixture_source_history(self.editor(), invoke, keyboard) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_source_import(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_source_import(ptr: *mut c_void) -> bool;
        }
        self.smoke && unsafe { wb_fixture_source_import(self.editor()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_source_pinyin(&self, terminal: &Pane, step: u32) -> i32 {
        unsafe extern "C" {
            fn wb_fixture_source_pinyin(editor: *mut c_void, term: *mut c_void, step: u32) -> i32;
        }
        assert!(self.smoke && terminal.smoke);
        unsafe { wb_fixture_source_pinyin(self.editor(), terminal.terminal(), step) }
    }
    pub fn terminal_find_background(&self, rgb: u32) {
        assert!(self.kind == Kind::Search);
        unsafe extern "C" {
            fn wb_terminal_find_background(view: *mut c_void, rgb: u32);
        }
        unsafe { wb_terminal_find_background(self.ptr(), rgb) }
    }
    pub fn search_counts(&self) -> [isize; 2] {
        assert!(self.kind == Kind::Search);
        let mut counts = [-1; 2];
        unsafe { wb_search_count(self.ptr(), counts.as_mut_ptr()) }
        counts
    }
    pub fn search_ended(&self) -> bool {
        assert!(self.kind == Kind::Search);
        unsafe extern "C" {
            fn wb_search_ended(view: *mut c_void) -> bool;
        }
        unsafe { wb_search_ended(self.ptr()) }
    }
    pub fn search_missed(&self) -> bool {
        assert!(self.kind == Kind::Search);
        unsafe { wb_search_missed(self.ptr()) }
    }
    pub fn preview_query(&self) -> Option<String> {
        assert!(self.kind == Kind::Search);
        let mut result: Option<String> = None;
        unsafe { wb_preview_query(self.ptr(), utf8_output(&mut result), receive_utf8) }
        result
    }
    pub fn search_in(&self, target: Option<&Pane>, label: &str, query: &str) {
        assert!(self.kind == Kind::Search);
        let label = CString::new(label).unwrap_or_default();
        let query = CString::new(query).unwrap_or_default();
        unsafe {
            wb_target(
                self.ptr(),
                target.map_or(std::ptr::null_mut(), Pane::ptr),
                label.as_ptr(),
                query.as_ptr(),
            )
        }
    }
    pub fn show(&self, visible: bool) {
        unsafe { wb_show(self.terminal(), visible) }
    }
    /// Stable for this attachment only. No native pointer crosses the bridge.
    pub fn attachment_id(&self) -> u64 {
        self.generation
    }
    pub fn busy(&self) -> bool {
        unsafe { wb_pane_busy(self.terminal()) }
    }
    pub fn zoom(&self, delta: i8) -> bool {
        unsafe { wb_zoom(self.terminal(), delta) }
    }
    pub fn interrupt_service(&self) -> bool {
        self.kind == Kind::Service && unsafe { wb_interrupt_service(self.terminal()) }
    }
    // A completed command may still be displaying output until a keypress.
    pub fn close_requested(&self) -> bool {
        unsafe { wb_close_requested(self.terminal()) }
    }
    pub fn exited(&self) -> bool {
        unsafe { wb_exited(self.terminal()) }
    }
    pub fn metrics(&self) -> [u32; 4] {
        let mut size = [0; 4];
        unsafe { wb_metrics(self.terminal(), size.as_mut_ptr()) }
        size
    }
    #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
    pub fn idle_sample(&self, n: u32, renders: u64) {
        unsafe extern "C" {
            fn wb_idle_sample(index: u32, renders: u64, ptr: *mut c_void);
        }
        unsafe { wb_idle_sample(n, renders, self.terminal()) }
    }
    #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
    pub fn frame_bytes(&self, foreground: bool) -> u64 {
        unsafe extern "C" {
            fn wb_frame_bytes(ptr: *mut c_void, foreground: bool) -> u64;
        }
        unsafe { wb_frame_bytes(self.terminal(), foreground) }
    }
    #[cfg(any(debug_assertions, feature = "startup-metrics"))]
    pub fn fixture_pid(&self) -> u64 {
        unsafe extern "C" {
            fn wb_fixture_pid(ptr: *mut c_void) -> u64;
        }
        assert!(self.smoke);
        unsafe { wb_fixture_pid(self.terminal()) }
    }
    pub fn repeat_test(&self) {
        assert!(self.smoke && self.kind == Kind::Bulk);
        unsafe { wb_repeat_test(self.terminal()) }
    }
    pub fn dismiss_finished(&self) -> bool {
        unsafe extern "C" {
            fn wb_dismiss_finished(view: *mut c_void) -> bool;
        }
        cfg!(debug_assertions) && self.smoke && unsafe { wb_dismiss_finished(self.terminal()) }
    }
    pub fn fixture_attached(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_attached(ptr: *mut c_void) -> bool;
        }
        self.smoke && unsafe { wb_fixture_attached(self.ptr()) }
    }
    pub fn fixture_terminal_equivalent(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_terminal_equivalent(ptr: *mut c_void) -> bool;
        }
        self.smoke && unsafe { wb_fixture_terminal_equivalent(self.terminal()) }
    }
    pub fn keyboard_check(&self) {
        if self.smoke {
            unsafe { wb_keyboard_check(self.terminal()) }
        }
    }
    pub fn ime_step(&self, step: u32) -> i32 {
        assert!(self.smoke && self.kind == Kind::Ime);
        unsafe { wb_ime_step(self.ptr(), step) }
    }
    pub fn scroll_test(&self, top: bool) -> bool {
        self.smoke && self.kind == Kind::Bulk && unsafe { wb_scroll_test(self.terminal(), top) }
    }
    pub fn interrupt_test(&self, path: &Path) -> bool {
        self.smoke
            && self.project_input()
            && CString::new(path.as_os_str().as_encoded_bytes())
                .is_ok_and(|s| unsafe { wb_interrupt_test(self.terminal(), s.as_ptr()) })
    }
    pub fn inherited_shell(&self, context: ChildContext) -> ChildShell {
        let mut directory: Option<String> = None;
        let font_size = unsafe {
            wb_inherit_shell(
                self.terminal(),
                context,
                utf8_output(&mut directory),
                receive_utf8,
            )
        };
        ChildShell::new(context, directory, font_size)
    }
    pub fn directory(&self) -> Option<std::path::PathBuf> {
        let mut value: Option<String> = None;
        unsafe { wb_cwd(self.terminal(), utf8_output(&mut value), receive_utf8) }
        value
            .filter(|s| s.starts_with('/') && !s.chars().any(char::is_control))
            .map(Into::into)
    }
    pub fn foreground_executable(&self) -> Option<std::path::PathBuf> {
        unsafe extern "C" {
            fn wb_foreground_executable(
                view: *mut c_void,
                out: *mut c_void,
                receive: extern "C" fn(*mut c_void, *const u8, usize),
            );
        }
        let mut value: Option<String> = None;
        unsafe {
            wb_foreground_executable(self.terminal(), utf8_output(&mut value), receive_utf8);
        }
        value.map(Into::into)
    }
    // A project shell can have a real foreground Codex, including after
    // returning from a previous session. Type never authorizes input alone.
    fn project_input(&self) -> bool {
        matches!(self.kind, Kind::Codex | Kind::ProjectShell)
    }
    pub fn draft_target(&self, workspace: &Engine, path: &Path) -> Option<DraftTarget> {
        use std::os::unix::ffi::OsStrExt;
        if !self.project_input() || !Rc::ptr_eq(&self._runtime, &workspace.runtime) {
            return None;
        }
        let path = path.canonicalize().ok()?;
        if !matches!(
            path.file_name()?.to_str()?,
            "codex" | "codex-aarch64-apple-darwin" | "codex-x86_64-apple-darwin"
        ) {
            return None;
        }
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut process = [0; 3];
        if !unsafe { wb_draft_target(self.terminal(), path.as_ptr(), process.as_mut_ptr()) } {
            return None;
        }
        let root = Path::new(std::ffi::OsStr::from_bytes(workspace.root.as_bytes()));
        let (project, working) =
            draft_directories(root, workspace.directory?, &self.restore_directory()?)?;
        Some(DraftTarget {
            process,
            generation: self.generation,
            project,
            working,
        })
    }
    /// Evidence for restoration only. This does not grant a draft target.
    pub fn observed_process(&self, path: &Path) -> Option<[u64; 3]> {
        if !matches!(self.kind, Kind::Codex | Kind::ProjectShell | Kind::Terminal) {
            return None;
        }
        let path = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        let mut id = [0; 3];
        unsafe extern "C" {
            fn wb_observed_process(ptr: *mut c_void, path: *const c_char, id: *mut u64) -> bool;
        }
        unsafe { wb_observed_process(self.terminal(), path.as_ptr(), id.as_mut_ptr()) }
            .then_some(id)
    }
    pub fn insert_draft(
        &self,
        workspace: &Engine,
        path: &Path,
        target: DraftTarget,
        text: &str,
    ) -> bool {
        if self.generation != target.generation
            || !safe_line(text)
            || self.draft_target(workspace, path) != Some(target)
        {
            return false;
        }
        let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else {
            return false;
        };
        unsafe {
            wb_insert(
                self.terminal(),
                path.as_ptr(),
                target.process.as_ptr(),
                text.as_ptr().cast(),
                text.len(),
            )
        }
    }
    pub fn verified(&self, path: &Path) -> bool {
        self.project_input()
            && CString::new(path.as_os_str().as_encoded_bytes())
                .is_ok_and(|s| unsafe { wb_verified(self.terminal(), s.as_ptr()) })
    }
    pub fn session_footer(&self) -> Option<String> {
        if !matches!(self.kind, Kind::Codex | Kind::ProjectShell | Kind::Terminal) {
            return None;
        }
        let mut tail: Option<String> = None;
        unsafe { wb_footer(self.terminal(), utf8_output(&mut tail), receive_utf8) }
        workbench_services::codex::footer(&tail?)
    }
    pub fn codex_visible(&self) -> bool {
        assert!(self.smoke && self.kind == Kind::Codex);
        unsafe { wb_codex_visible(self.terminal()) }
    }
    fn editor(&self) -> *mut c_void {
        assert!(self.kind == Kind::Source);
        self.ptr()
    }
    #[cfg(debug_assertions)]
    pub fn fixture_task_log(&self, action: i32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_task_log(ptr: *mut c_void, action: i32) -> bool;
        }
        unsafe { wb_fixture_task_log(self.editor(), action) }
    }
    #[cfg(debug_assertions)]
    pub fn click_header(&self) -> bool {
        unsafe extern "C" {
            fn wb_click_header(ptr: *mut c_void) -> bool;
        }
        unsafe { wb_click_header(self.editor()) }
    }
    pub fn task_links(&self, links: &[[usize; 2]]) {
        unsafe {
            wb_task_links(self.editor(), links.as_ptr().cast(), links.len());
        }
    }
    pub fn initial_task_output(&self) {
        assert!(self.kind == Kind::Source);
        self.owner.configure(|p| unsafe {
            wb_task_output(p, 0, 0, b"".as_ptr(), 0, std::ptr::null(), 0)
        });
    }
    pub fn task_output(&self, text: &str, links: &[[usize; 2]]) {
        self.update_task_output(0, 0, text, links);
    }
    pub fn update_task_output(&self, offset: usize, kept: usize, text: &str, links: &[[usize; 2]]) {
        unsafe {
            wb_task_output(
                self.editor(),
                offset,
                kept,
                text.as_ptr(),
                text.len(),
                links.as_ptr().cast(),
                links.len(),
            );
        }
    }
    pub fn take_link(&self) -> Option<usize> {
        unsafe { wb_take_link(self.editor()) }.checked_sub(1)
    }
    pub fn edit_probe(&self) -> bool {
        self.smoke && unsafe { wb_edit_probe(self.editor()) }
    }
    pub fn comparison_style(&self) {
        unsafe extern "C" {
            fn wb_comparison_style(ptr: *mut c_void);
        }
        unsafe { wb_comparison_style(self.editor()) }
    }
    pub fn diff_style(&self) {
        unsafe extern "C" {
            fn wb_diff_style(ptr: *mut c_void);
        }
        assert!(self.kind == Kind::Source);
        self.owner.configure(|p| unsafe { wb_diff_style(p) })
    }
    pub fn diff_probe(&self) -> bool {
        unsafe extern "C" {
            fn wb_diff_probe(ptr: *mut c_void) -> bool;
        }
        cfg!(debug_assertions) && unsafe { wb_diff_probe(self.editor()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_diff_escape(&self, deliver: bool) -> bool {
        unsafe extern "C" {
            fn wb_fixture_diff_escape(ptr: *mut c_void, deliver: bool) -> bool;
        }
        self.smoke && unsafe { wb_fixture_diff_escape(self.editor(), deliver) }
    }
    pub fn error_style(&self) {
        unsafe extern "C" {
            fn wb_error_style(ptr: *mut c_void);
        }
        assert!(self.kind == Kind::Source);
        unsafe { wb_error_style(self.ptr()) }
    }
    pub fn project_editor(&self) {
        unsafe extern "C" {
            fn wb_project_editor(view: *mut c_void);
        }
        unsafe { wb_project_editor(self.editor()) }
    }
    pub fn set_editable(&self, enabled: bool) {
        unsafe { wb_editable(self.editor(), enabled) }
    }
    pub fn context_action(&self) -> i32 {
        if self.owner.raw.get().is_none() {
            return 0;
        }
        unsafe { wb_context_action(self.editor()) }
    }
    pub fn context_probe(&self) -> bool {
        self.smoke && unsafe { wb_context_probe(self.editor()) }
    }
    pub fn revision(&self) -> u64 {
        unsafe { wb_revision(self.editor()) }
    }
    pub fn text_length(&self) -> usize {
        unsafe extern "C" {
            fn wb_text_length(ptr: *mut c_void) -> usize;
        }
        unsafe { wb_text_length(self.editor()) }
    }
    pub fn bounded_source(&self, limit: usize) -> Option<String> {
        unsafe extern "C" {
            fn wb_copy_source(ptr: *mut c_void, dest: *mut u8, capacity: usize) -> usize;
        }
        let units = self.text_length();
        if units > limit {
            return None;
        }
        // One UTF-16 code unit encodes to at most three UTF-8 bytes.
        let mut bytes = vec![0; limit.min(units.saturating_mul(3))];
        // SAFETY: the synchronous copy writes at most capacity bytes and
        // never retains dest. An incomplete conversion returns SIZE_MAX.
        let count = unsafe { wb_copy_source(self.editor(), bytes.as_mut_ptr(), bytes.len()) };
        if count > bytes.len() {
            return None;
        }
        bytes.truncate(count);
        String::from_utf8(bytes).ok()
    }
    pub fn matches_source(&self, expected: &str, length: usize) -> bool {
        unsafe extern "C" {
            fn wb_matches_source(
                ptr: *mut c_void,
                expected: *const u8,
                bytes: usize,
                length: usize,
            ) -> bool;
        }
        unsafe { wb_matches_source(self.editor(), expected.as_ptr(), expected.len(), length) }
    }
    pub fn composing(&self) -> bool {
        unsafe { wb_composing(self.editor()) }
    }
    pub fn text(&self) -> Option<String> {
        let mut result: Option<String> = None;
        unsafe { wb_read_source(self.editor(), utf8_output(&mut result), receive_utf8) }
        result
    }
    pub fn scroll_offset(&self) -> f64 {
        assert!(self.kind == Kind::Source);
        unsafe { wb_scroll_offset(self.ptr()) }
    }
    pub fn restore_position(&self, start: usize, end: usize, offset: f64) {
        assert!(self.kind == Kind::Source);
        unsafe { wb_restore_position(self.ptr(), start, end, offset) }
    }
    pub fn highlight(&self, spans: &[[usize; 3]]) {
        unsafe { wb_highlight(self.editor(), spans.as_ptr().cast(), spans.len()) }
    }
    pub fn has_color(&self, at: usize) -> bool {
        unsafe { wb_has_color(self.editor(), at) }
    }
    pub fn replace_block(&self, location: usize, expected: &str, replacement: &str) -> bool {
        let (Ok(before), Ok(after)) = (CString::new(expected), CString::new(replacement)) else {
            return false;
        };
        unsafe { wb_replace_block(self.editor(), location, before.as_ptr(), after.as_ptr()) }
    }
    pub fn reveal(&self, location: usize, length: usize) {
        unsafe { wb_reveal(self.editor(), location, length) }
    }
    pub fn caret(&self) -> [usize; 2] {
        let mut values = [1, 1];
        unsafe { wb_caret(self.editor(), values.as_mut_ptr()) }
        values
    }
    pub fn selection_utf16(&self) -> Option<(usize, usize)> {
        assert!(self.kind == Kind::Source);
        let mut range = [0; 2];
        unsafe { wb_selection(self.ptr(), range.as_mut_ptr()) }.then_some((range[0], range[1]))
    }

    pub fn lines(&self) -> Option<(usize, usize)> {
        assert!(self.kind == Kind::Source);
        let mut lines = [0u32; 2];
        unsafe { wb_lines(self.ptr(), lines.as_mut_ptr()) }
            .then_some((lines[0] as usize, lines[1] as usize))
    }
    pub fn search_focused(&self) -> bool {
        assert!(self.smoke && matches!(self.kind, Kind::Search | Kind::Query));
        unsafe { wb_search_focused(self.ptr()) }
    }
    pub fn check_find(&self, start: bool) -> bool {
        assert!(self.smoke && self.kind == Kind::Search);
        unsafe { wb_check_find(self.ptr(), start) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_editor_history(&self, redo: bool) -> bool {
        unsafe extern "C" {
            fn wb_fixture_editor_history(ptr: *mut c_void, redo: bool) -> bool;
        }
        unsafe { wb_fixture_editor_history(self.editor(), redo) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_local_responder(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_local_responder(ptr: *mut c_void) -> bool;
        }
        unsafe { wb_fixture_local_responder(self.terminal()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_key_target_ready(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_key_target_ready(ptr: *mut c_void) -> bool;
        }
        unsafe { wb_fixture_key_target_ready(self.terminal()) }
    }
    pub fn request_test_frame(&self) {
        unsafe { wb_request_frame(self.terminal()) }
    }
    pub fn ready(&self) -> bool {
        unsafe { wb_ready(self.terminal()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_question_key(&self, action: &CStr) -> bool {
        unsafe extern "C" {
            fn wb_fixture_question_key(ptr: *mut c_void, action: *const c_char) -> bool;
        }
        self.smoke
            && self.kind == Kind::Codex
            && unsafe { wb_fixture_question_key(self.terminal(), action.as_ptr()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_equivalent(&self, step: u32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_equivalent(ptr: *mut c_void, step: u32) -> bool;
        }
        self.smoke && unsafe { wb_fixture_equivalent(self.terminal(), step) }
    }
    pub fn path_click_test(&self) -> bool {
        self.smoke && unsafe { wb_test_path_click(self.terminal()) }
    }
    #[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
    pub fn echo_metrics(&self) -> i32 {
        unsafe extern "C" {
            fn wb_echo_metrics(ptr: *mut c_void) -> i32;
        }
        assert!(self.smoke);
        unsafe { wb_echo_metrics(self.terminal()) }
    }
    #[cfg(debug_assertions)]
    pub fn test_geometry(&self, proxy: bool, step: bool) -> bool {
        unsafe extern "C" {
            fn wb_test_geometry(ptr: *mut c_void, proxy: bool, step: bool) -> bool;
        }
        self.smoke && unsafe { wb_test_geometry(self.terminal(), proxy, step) }
    }
    pub fn probe(&self, positive: &CStr, negative: &CStr, send: bool) -> bool {
        assert!(self.smoke);
        unsafe { wb_probe(self.terminal(), positive.as_ptr(), negative.as_ptr(), send) }
    }
}

#[test]
fn draft_binds_the_project_and_real_working_directory() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("项目");
    let sub = project.join("目录");
    let other = temp.path().join("项目二");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir(&other).unwrap();
    let expected = ManagedDirectory::capture(&project).unwrap();
    let capture = |path: &Path| draft_directories(&project, expected, path);
    let first = capture(&sub).unwrap();
    assert!(capture(&project).is_some());
    assert!(capture(&other).is_none());
    std::os::unix::fs::symlink(&other, project.join("外部")).unwrap();
    assert!(capture(&project.join("外部")).is_none());
    std::fs::rename(&sub, project.join("旧")).unwrap();
    std::fs::create_dir(&sub).unwrap();
    assert!(capture(&sub).unwrap() != first);
    std::fs::rename(&project, temp.path().join("旧项目")).unwrap();
    std::fs::create_dir_all(&sub).unwrap();
    assert!(capture(&sub).is_none());
    assert_ne!(next_attachment(), next_attachment());
}

#[test]
fn only_single_line_drafts() {
    assert!(safe_line(r"中文😀 \n"));
    for bad in [
        "",
        "  ",
        "a\rb",
        "a\n",
        "a\x1b",
        "a\0",
        "a\u{2028}",
        "a\u{2029}",
        "a\u{85}",
    ] {
        assert!(!safe_line(bad));
    }
}

pub fn macos_14_or_later() -> bool {
    unsafe extern "C" {
        fn wb_macos_14_or_later() -> bool;
    }
    unsafe { wb_macos_14_or_later() }
}

/// Resolve AppKit's monospaced design without assuming a private family name.
pub fn system_monospace() -> &'static str {
    static FAMILY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FAMILY.get_or_init(|| {
        unsafe extern "C" {
            fn wb_system_monospace(
                context: *mut c_void,
                receive: extern "C" fn(*mut c_void, *const u8, usize),
            );
        }
        let mut family = None;
        unsafe { wb_system_monospace(utf8_output(&mut family), receive_utf8) }
        family.unwrap_or_else(|| "Menlo".into())
    })
}

pub fn build_info(version: bool) -> Option<String> {
    let mut value = None;
    unsafe { wb_build(version, utf8_output(&mut value), receive_utf8) };
    value
}
pub fn copy_icon_config(name: &str) -> bool {
    CString::new(format!("macos-icon = {name}")).is_ok_and(|s| unsafe { wb_copy(s.as_ptr()) })
}
pub fn undo(redo: bool) {
    unsafe { wb_undo(redo) }
}

pub fn symbol(name: &str, color: u32, points: u8) -> Option<Vec<u8>> {
    unsafe extern "C" {
        fn wb_symbol(
            name: *const c_char,
            color: u32,
            size: f64,
            context: *mut c_void,
            callback: extern "C" fn(*mut c_void, *const u8, usize),
        );
    }
    extern "C" fn receive(out: *mut c_void, p: *const u8, len: usize) {
        unsafe {
            *out.cast::<Vec<u8>>().as_mut().unwrap() = std::slice::from_raw_parts(p, len).to_vec()
        }
    }
    let name = CString::new(name).ok()?;
    let mut bytes = Vec::<u8>::new();
    unsafe {
        wb_symbol(
            name.as_ptr(),
            color,
            points.into(),
            std::ptr::from_mut(&mut bytes).cast(),
            receive,
        )
    }
    (!bytes.is_empty()).then_some(bytes)
}
pub fn workspace_line_height(tree: bool) -> f32 {
    unsafe extern "C" {
        fn wb_workspace_line_height(tree: bool) -> f32;
    }
    unsafe { wb_workspace_line_height(tree) }
}
pub fn tree_title_width(title: &str) -> f32 {
    unsafe extern "C" {
        fn wb_tree_title_width(title: *const c_char) -> f64;
    }
    CString::new(title).map_or(0., |s| unsafe { wb_tree_title_width(s.as_ptr()) as f32 })
}

pub fn title_width(title: &str) -> f32 {
    unsafe extern "C" {
        fn wb_title_width(title: *const c_char) -> f64;
    }
    CString::new(title).map_or(0., |s| unsafe { wb_title_width(s.as_ptr()) as f32 })
}

unsafe extern "C" {
    fn wb_enable_paths(view: *mut c_void, root: *const c_char);
    fn wb_path_result(view: *mut c_void, path: *const c_char, line: usize, column: usize);
    fn wb_take_path(
        view: *mut c_void,
        location: *mut usize,
        out: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    );
}
// Synchronous AppKit callback. The borrowed C strings live through this call.
#[unsafe(no_mangle)]
extern "C" fn wb_resolve_path(
    view: *mut c_void,
    root: *const c_char,
    cwd: *const c_char,
    text: *const c_char,
    end: usize,
) -> bool {
    use workbench_services::terminal_path;
    if root.is_null() || cwd.is_null() || text.is_null() {
        return false;
    }
    let (Ok(root), Ok(text)) = (
        unsafe { CStr::from_ptr(root) }.to_str(),
        unsafe { CStr::from_ptr(text) }.to_str(),
    ) else {
        return false;
    };
    let cwd = unsafe { CStr::from_ptr(cwd) }.to_str().ok().map(Path::new);
    let Some(loc) = (if end == 0 {
        terminal_path::resolve(Path::new(root), cwd, text)
    } else {
        terminal_path::clicked(Path::new(root), cwd, text, end)
    }) else {
        return false;
    };
    let Ok(name) = CString::new(loc.path.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    unsafe { wb_path_result(view, name.as_ptr(), loc.line, loc.column) }
    true
}
impl Pane {
    pub fn enable_paths(&self, root: &Path) {
        if let Ok(root) = CString::new(root.as_os_str().as_encoded_bytes()) {
            unsafe { wb_enable_paths(self.terminal(), root.as_ptr()) }
        }
    }
    pub fn take_path(&self) -> Option<workbench_services::tasks::Location> {
        let mut value: Option<String> = None;
        let mut loc = [0; 2];
        unsafe {
            wb_take_path(
                self.terminal(),
                loc.as_mut_ptr(),
                utf8_output(&mut value),
                receive_utf8,
            )
        }
        Some(workbench_services::tasks::Location {
            path: value?.into(),
            line: loc[0],
            column: loc[1],
            range: 0..0,
        })
    }
}

#[repr(i32)]
pub enum SourceFind {
    Show,
    Next,
    Previous,
    Hide,
    Visible,
    EditorFocused,
}

pub enum TerminalCommand {
    NextMatch,
    PreviousMatch,
    Inspector,
    ToggleSecure,
    ToggleReadOnly,
    PasteSelection,
    ScrollToSelection,
    SelectAll,
}
unsafe extern "C" {
    fn wb_password_input(view: *mut c_void) -> bool;
    fn wb_terminal_locked(view: *mut c_void) -> bool;
    fn wb_terminal_command(view: *mut c_void, command: *const c_char) -> bool;
    fn wb_find_selected(view: *mut c_void) -> bool;
    fn wb_has_terminal_selection(view: *mut c_void) -> bool;
}
impl Pane {
    #[cfg(debug_assertions)]
    pub fn test_shield(&self) -> bool {
        unsafe extern "C" {
            fn wb_test_shield(ptr: *mut c_void) -> bool;
        }
        self.smoke && unsafe { wb_test_shield(self.terminal()) }
    }
    pub fn password_input(&self) -> bool {
        unsafe { wb_password_input(self.terminal()) }
    }
    pub fn locked(&self) -> bool {
        unsafe { wb_terminal_locked(self.terminal()) }
    }
    pub fn has_terminal_selection(&self) -> bool {
        unsafe { wb_has_terminal_selection(self.terminal()) }
    }
    pub fn find_selected(&self) -> bool {
        assert!(self.kind == Kind::Search);
        unsafe { wb_find_selected(self.ptr()) }
    }
    pub fn terminal_command(&self, action: TerminalCommand) -> bool {
        let name = match action {
            TerminalCommand::NextMatch => c"navigate_search:next",
            TerminalCommand::PreviousMatch => c"navigate_search:previous",
            TerminalCommand::Inspector => c"inspector:toggle",
            TerminalCommand::ToggleSecure => c"toggle_secure_input",
            TerminalCommand::ToggleReadOnly => c"toggle_readonly",
            TerminalCommand::PasteSelection => c"paste_from_selection",
            TerminalCommand::ScrollToSelection => c"scroll_to_selection",
            TerminalCommand::SelectAll => c"select_all",
        };
        unsafe { wb_terminal_command(self.terminal(), name.as_ptr()) }
    }
}
pub mod commands;
pub mod history;
pub mod secure;
pub mod titles;

pub mod events;

#[unsafe(no_mangle)]
extern "C" fn wb_light_background(color: u32) -> bool {
    workbench_services::appearance::light(color)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wb_display_channels(
    r: f64,
    g: f64,
    b: f64,
    background: u32,
    out: *mut [f64; 3],
) {
    let rgb = workbench_services::appearance::display_channels([r, g, b], background);
    // SAFETY: the only caller supplies a three-element double array on its stack.
    unsafe {
        out.write(rgb);
    }
}

#[cfg(all(test, debug_assertions))]
#[test]
fn visible_syntax_bounds_keep_nested_precedence_and_skip_distant_runs() {
    fn bounds(spans: &[[usize; 3]], start: usize, len: usize) -> (bool, [usize; 2]) {
        unsafe extern "C" {
            fn wb_fixture_visible_runs(
                ranges: *const usize,
                count: usize,
                start: usize,
                len: usize,
                result: *mut usize,
            ) -> bool;
        }
        let mut out = [0; 2];
        let ordered = unsafe {
            wb_fixture_visible_runs(
                spans.as_ptr().cast(),
                spans.len(),
                start,
                len,
                out.as_mut_ptr(),
            )
        };
        (ordered, out)
    }
    assert_eq!(bounds(&[], 0, 32), (true, [0, 0]));
    let large: Vec<_> = (0..100_000).map(|i| [i * 10, 8, i % 7]).collect();
    assert_eq!(bounds(&large, 950_008, 42), (true, [95_001, 4]));
    assert_eq!(bounds(&large, 0, 1), (true, [0, 1]));
    assert_eq!(bounds(&large, 999_997, 25), (true, [99_999, 1]));
    assert_eq!(bounds(&large, 999_998, 25), (true, [100_000, 0]));
    let nested = [[3, 300, 1], [12, 80, 2], [12, 40, 3]];
    assert_eq!(bounds(&nested, 105, 5), (false, [0, 3]));
    assert_eq!(bounds(&[[10, 1, 3], [1, 14, 5]], 1, 1), (false, [0, 2]));
    assert_eq!(bounds(&[[usize::MAX, 2, 3]], 1, 1), (false, [0, 1]));
    let overlapping = [[0, 13, 1], [5, 9, 2], [5, 9, 3], [18, 4, 5], [24, 2, 1]];
    for start in 0..32 {
        for len in 1..20 {
            let (ordered, [first, count]) = bounds(&overlapping, start, len);
            assert!(ordered);
            let expected = overlapping
                .iter()
                .filter(|[at, l, _]| *at < start + len && at + l > start)
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(&overlapping[first..first + count], expected);
        }
    }
}

#[test]
fn search_seed_uses_first_nonempty_line() {
    assert_eq!(Pane::seed(None), None);
    for (text, expected) in [
        ("x".repeat(5000), "x".repeat(4096)),
        (" ".repeat(4096) + "ignored", String::new()),
        ("x".repeat(4095) + "😀", "x".repeat(4095) + "\u{fffd}"),
        ("e".repeat(4096) + "\u{301}", "e".repeat(4096)),
        ("😀".repeat(2049), "😀".repeat(2048)),
    ] {
        assert_eq!(Pane::seed(Some(text)), Some(expected));
    }
    for (input, expected) in [
        ("  \r\n\t", ""),
        (" \r\n  名称 + 1  \nnext", "名称 + 1"),
        (" 😀e\u{301}\u{85}b", "😀e\u{301}"),
    ] {
        assert_eq!(Pane::seed(Some(input.into())).as_deref(), Some(expected));
    }
}

mod project_shell;
#[cfg(all(feature = "startup-metrics", not(debug_assertions)))]
pub mod search_metrics;

#[cfg(debug_assertions)]
pub fn workspace_footprint() -> (u64, [usize; 5]) {
    unsafe extern "C" {
        fn wb_memory_sample(live: *mut usize) -> u64;
    }
    let mut live = [0; 5];
    // The bridge writes five counts for windows, terminals, web views, GPUI
    // views and their backing layers. The call stays on the AppKit thread.
    let bytes = unsafe { wb_memory_sample(live.as_mut_ptr()) };
    (bytes, live)
}
#[cfg(debug_assertions)]
impl Pane {
    pub fn markdown_rendered(&self) -> bool {
        unsafe extern "C" {
            fn wb_markdown_rendered(view: *mut c_void) -> bool;
        }
        self.kind == Kind::Preview && unsafe { wb_markdown_rendered(self.ptr()) }
    }
}
pub mod key_state;
mod links;
pub mod notifications;
pub mod progress;
pub mod resize_overlay;
pub mod status;
pub mod terminal_clip;
mod terminal_find;

pub fn keyboard_focus_color(dark: bool) -> u32 {
    unsafe extern "C" {
        fn wb_keyboard_focus_color(dark: bool) -> u32;
    }
    let color = unsafe { wb_keyboard_focus_color(dark) };
    if color == 0 {
        system_accent() << 8 | 0x7f
    } else {
        color
    }
}

pub fn system_accent() -> u32 {
    unsafe extern "C" {
        fn wb_system_accent() -> u32;
    }
    unsafe { wb_system_accent() }
}
impl Pane {
    pub fn palette_input(&self) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_palette_input(ptr: *mut c_void);
        }
        self.owner.configure(|p| unsafe { wb_palette_input(p) })
    }
}

pub fn keep_zoom_on_navigation() -> bool {
    unsafe extern "C" {
        fn wb_keep_zoom() -> bool;
    }
    unsafe { wb_keep_zoom() }
}
mod icon;
