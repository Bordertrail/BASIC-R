use super::*;
use std::time::{Duration, Instant};
mod file_prompt;
mod tab_history;
pub use file_prompt::FilePrompt;
pub use tab_history::{TabHistory, branch_window_history};
pub mod overview;
pub mod popover;
pub mod window_preferences;
unsafe extern "C" {
    fn wb_title_sheet(
        ptr: *mut c_void,
        tab: bool,
        initial: *const c_char,
        title: *const c_char,
        help: *const c_char,
        ok: *const c_char,
        cancel: *const c_char,
    ) -> bool;
    fn wb_title_event(
        ptr: *mut c_void,
        out: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    ) -> i32;
    fn wb_fixture_title(ptr: *mut c_void, ok: bool, value: *const c_char) -> bool;
}
#[derive(Default, Clone)]
pub struct Titles {
    program: String,
    pending: Option<(Instant, String)>,
    fallback_at: Option<Instant>,
    terminal: String,
    tab: String,
}
impl Titles {
    pub(super) fn starting(at: Instant) -> Self {
        Self {
            fallback_at: Some(at + Duration::from_millis(500)),
            ..Default::default()
        }
    }
    pub fn custom(&self) -> Option<&str> {
        (!self.terminal.is_empty()).then_some(&self.terminal)
    }
    pub fn custom_tab(&self) -> Option<&str> {
        (!self.tab.is_empty()).then_some(&self.tab)
    }
    pub fn display<'a>(&'a self, tab: bool, fallback: &'a str) -> &'a str {
        if tab && !self.tab.is_empty() {
            return &self.tab;
        }
        if !self.terminal.is_empty() {
            return &self.terminal;
        }
        if !self.program.is_empty() {
            return &self.program;
        }
        fallback
    }
    fn apply(&mut self, event: i32, title: String) {
        let value = title
            .chars()
            .filter(|c| !c.is_control())
            .take(4096)
            .collect();
        match event {
            1 => self.program = value,
            3 => self.terminal = value,
            // set_tab_title and the native sheet write the same override.
            // Clearing either must fall back to the current terminal title.
            2 | 4 => self.tab = value,
            _ => (),
        }
        if !self.terminal.is_empty() || !self.program.is_empty() {
            self.fallback_at = None;
        }
    }
    fn receive(&mut self, event: i32, title: String, now: Instant) -> bool {
        let due = now + Duration::from_millis(75);
        if event == 1 {
            self.pending = Some((due, title));
            return false;
        }
        if event == 3 && title.is_empty() && !self.terminal.is_empty() {
            let underlying = std::mem::replace(&mut self.program, self.terminal.clone());
            self.pending = Some((due, self.pending.take().map_or(underlying, |p| p.1)));
        }
        self.apply(event, title);
        true
    }
    fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if self.pending.as_ref().is_some_and(|p| p.0 <= now)
            && let Some((_, title)) = self.pending.take()
        {
            self.apply(1, title);
            changed = true;
        }
        if self.fallback_at.is_some_and(|at| at <= now) {
            self.apply(1, "👻".into());
            changed = true;
        }
        changed
    }
}
impl Pane {
    pub fn set_tab_title(&mut self, title: &str) {
        if self.titles.custom_tab().unwrap_or_default() != title {
            self.titles.apply(4, title.to_owned());
            self.update_script_titles();
        }
    }
    pub fn poll_titles(&mut self) -> bool {
        let now = Instant::now();
        let mut changed = self.titles.tick(now);
        loop {
            let mut title: Option<String> = None;
            let event =
                unsafe { wb_title_event(self.terminal(), utf8_output(&mut title), receive_utf8) };
            let Some(title) = title else { break };
            changed |= self.titles.receive(event, title, now);
        }
        if changed {
            self.update_script_titles();
        }
        changed
    }
    pub fn title_sheet(&self, tab: bool, labels: [&str; 5]) -> bool {
        let [initial, title, help, ok, cancel] =
            labels.map(|s| CString::new(s).unwrap_or_default());
        unsafe {
            wb_title_sheet(
                self.terminal(),
                tab,
                initial.as_ptr(),
                title.as_ptr(),
                help.as_ptr(),
                ok.as_ptr(),
                cancel.as_ptr(),
            )
        }
    }
    pub fn fixture_title(&self, ok: bool, value: &CStr) -> bool {
        self.smoke && unsafe { wb_fixture_title(self.terminal(), ok, value.as_ptr()) }
    }
}
#[test]
fn surface_title_deadlines_and_command_override() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut t = Titles::starting(start);
    assert!(!t.tick(at(499)));
    assert!(t.tick(at(500)));
    assert_eq!(t.display(false, ""), "👻");
    let mut t = Titles::starting(start);
    assert!(!t.receive(1, "短暂".into(), at(5)));
    assert!(!t.receive(1, "控制台😀".into(), at(42)));
    assert!(!t.tick(at(116)));
    assert!(t.tick(at(117)));
    assert_eq!(t.display(true, ""), "控制台😀");
    assert!(t.receive(3, "自定".into(), at(122)));
    assert!(!t.receive(1, "切换目录".into(), at(138)));
    assert!(t.tick(at(250)));
    assert_eq!(t.display(false, ""), "自定");
    t.receive(2, "脚本标签".into(), at(280));
    assert_eq!(t.custom_tab(), Some("脚本标签"));
    t.receive(4, "".into(), at(281));
    assert_eq!(t.display(true, ""), "自定");
    t.receive(3, "".into(), at(300));
    assert_eq!(t.custom(), None);
    assert_eq!(t.display(false, ""), "自定");
    assert!(t.tick(at(375)));
    assert_eq!(t.display(false, ""), "切换目录");
    assert!(!t.tick(at(500)));
    t.receive(1, "".into(), at(520));
    assert!(t.tick(at(595)));
    assert_eq!(t.display(false, ""), "");
}
#[test]
fn precedence_and_reset() {
    let mut t = Titles::default();
    t.apply(1, "report".into());
    t.apply(3, "doc".into());
    t.apply(4, "现场😀".into());
    t.apply(1, "updated".into());
    assert_eq!(t.display(true, ""), "现场😀");
    assert_eq!(t.display(false, ""), "doc");
    t.apply(4, String::new());
    assert_eq!(t.display(true, ""), "doc");
    t.apply(3, String::new());
    assert_eq!(t.display(true, ""), "updated");
    t.apply(1, String::new());
    assert_eq!(t.display(true, "Shell"), "Shell");
}

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
unsafe extern "C" {
    fn wb_tab_parent(ptr: *mut c_void) -> isize;
    fn wb_join_tab(ptr: *mut c_void, number: isize);
    fn wb_rejoin_tab(ptr: *mut c_void, number: isize, index: usize);
    fn wb_select_tab(ptr: *mut c_void, index: usize);
}
pub(super) fn host(w: &Window) -> Option<*mut c_void> {
    let RawWindowHandle::AppKit(v) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    Some(v.ns_view.as_ptr())
}
#[cfg(debug_assertions)]
pub fn refresh_fixture_window(w: &Window) {
    unsafe extern "C" {
        fn wb_fixture_refresh_window(ptr: *mut c_void);
    }
    if let Some(ptr) = host(w) {
        // SAFETY: a weak reference to this GPUI view is taken synchronously.
        unsafe { wb_fixture_refresh_window(ptr) };
    }
}
#[cfg(debug_assertions)]
pub fn fixture_window_occluded(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_fixture_window_occluded(ptr: *mut c_void) -> bool;
    }
    // SAFETY: the window and its NSView are borrowed on the main thread.
    host(w).is_some_and(|p| unsafe { wb_fixture_window_occluded(p) })
}
#[cfg(debug_assertions)]
pub fn occluded_capture(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_fixture_occluded_capture(ptr: *mut c_void) -> bool;
    }
    // SAFETY: host() borrows the view on the main thread for this call only.
    host(w).is_some_and(|p| unsafe { wb_fixture_occluded_capture(p) })
}

pub fn preferred_parent() -> Option<isize> {
    unsafe extern "C" {
        fn wb_preferred_tab_parent() -> isize;
    }
    let number = unsafe { wb_preferred_tab_parent() };
    (number > 0).then_some(number)
}
pub fn parent(w: &Window) -> Option<isize> {
    host(w)
        .map(|p| unsafe { wb_tab_parent(p) })
        .filter(|n| *n > 0)
}
pub fn join(w: &Window, number: isize) {
    if let Some(p) = host(w) {
        unsafe { wb_join_tab(p, number) }
    }
}
pub fn rejoin(w: &Window, number: isize, index: usize) {
    if let Some(p) = host(w) {
        unsafe { wb_rejoin_tab(p, number, index) }
    }
}
pub fn select(w: &Window, index: usize) {
    if let Some(p) = host(w) {
        unsafe { wb_select_tab(p, index) }
    }
}
unsafe extern "C" {
    fn wb_tab_index(ptr: *mut c_void) -> isize;
}
pub fn append_tab() -> bool {
    unsafe extern "C" {
        fn wb_append_tab() -> bool;
    }
    unsafe { wb_append_tab() }
}
pub fn tab_index(w: &Window) -> isize {
    host(w).map_or(-1, |p| unsafe { wb_tab_index(p) })
}
unsafe extern "C" {
    fn wb_restore_tabs(ptr: *mut c_void) -> bool;
}
pub fn restore_tabs(w: &Window) -> bool {
    host(w).is_some_and(|p| unsafe { wb_restore_tabs(p) })
}

unsafe extern "C" {
    fn wb_page_menu(
        ptr: *mut c_void,
        one: *const c_char,
        others: *const c_char,
        right: *const c_char,
        multiple: bool,
        trailing: bool,
    );
    fn wb_menu_choice(ptr: *mut c_void) -> isize;
    fn wb_end_session(ptr: *mut c_void);
}
pub fn page_menu(w: &Window, labels: [&str; 3], multiple: bool, trailing: bool) {
    if let Some(ptr) = host(w) {
        let [one, others, right] = labels.map(|label| CString::new(label).unwrap());
        unsafe {
            wb_page_menu(
                ptr,
                one.as_ptr(),
                others.as_ptr(),
                right.as_ptr(),
                multiple,
                trailing,
            )
        }
    }
}
pub fn center_launcher(w: &Window) {
    unsafe extern "C" {
        fn wb_center_launcher(ptr: *mut c_void);
    }
    if let Some(ptr) = host(w) {
        unsafe { wb_center_launcher(ptr) }
    }
}

pub fn launcher_menu(w: &Window, labels: &[String], selected: Option<usize>) -> bool {
    launcher_menu_at(w, labels, selected, None)
}

pub fn launcher_menu_at(
    w: &Window,
    labels: &[String],
    selected: Option<usize>,
    anchor: Option<gpui::Bounds<gpui::Pixels>>,
) -> bool {
    unsafe extern "C" {
        fn wb_launcher_menu(
            ptr: *mut c_void,
            labels: *const *const c_char,
            count: usize,
            selected: isize,
            bounds: *const f32,
        ) -> bool;
    }
    let bounds = anchor.map(|b| {
        [
            b.left().as_f32(),
            b.top().as_f32(),
            b.size.width.as_f32(),
            b.size.height.as_f32(),
        ]
    });
    let Some(ptr) = host(w) else { return false };
    let Ok(labels) = labels
        .iter()
        .map(|s| CString::new(s.as_str()))
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    let items = labels.iter().map(|s| s.as_ptr()).collect::<Vec<_>>();
    unsafe {
        wb_launcher_menu(
            ptr,
            items.as_ptr(),
            items.len(),
            selected.map_or(-1, |i| i as isize),
            bounds.as_ref().map_or(std::ptr::null(), |b| b.as_ptr()),
        )
    }
}
#[cfg(debug_assertions)]
pub fn fixture_project_controls(w: &Window) -> Option<[f64; 6]> {
    unsafe extern "C" {
        fn wb_fixture_project_controls(ptr: *mut c_void, out: *mut f64) -> bool;
    }
    let mut result = [0.; 6];
    unsafe { wb_fixture_project_controls(host(w)?, result.as_mut_ptr()) }.then_some(result)
}
#[cfg(debug_assertions)]
pub fn fixture_launcher(w: &Window, index: isize, checked: isize) -> bool {
    unsafe extern "C" {
        fn wb_fixture_launcher(ptr: *mut c_void, index: isize, checked: isize) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_launcher(ptr, index, checked) })
}
pub fn launcher_choice(w: &Window) -> isize {
    unsafe extern "C" {
        fn wb_launcher_choice(ptr: *mut c_void) -> isize;
    }
    host(w).map_or(-1, |ptr| unsafe { wb_launcher_choice(ptr) })
}
pub fn menu_choice(w: &Window) -> isize {
    host(w).map_or(-1, |ptr| unsafe { wb_menu_choice(ptr) })
}
impl Pane {
    pub fn end_session(&self) {
        unsafe { wb_end_session(self.terminal()) }
    }
}

unsafe extern "C" {
    fn wb_window_floating(ptr: *mut c_void) -> bool;
    fn wb_float_window(ptr: *mut c_void, floating: bool);
    fn wb_float_default() -> bool;
    fn wb_set_float_default(value: bool);
    fn wb_show_terminals();
    fn wb_front();
    fn wb_default_size(ptr: *mut c_void, pane: *mut c_void, apply: bool) -> bool;
}
pub fn floating(w: Option<&Window>) -> bool {
    unsafe { wb_window_floating(w.and_then(host).unwrap_or(std::ptr::null_mut())) }
}
pub fn set_floating(w: &Window, value: bool) {
    if let Some(ptr) = host(w) {
        unsafe { wb_float_window(ptr, value) }
    }
}
pub fn window_decorations(w: &Window) {
    unsafe extern "C" {
        fn wb_window_decorations(ptr: *mut c_void);
    }
    if let Some(ptr) = host(w) {
        unsafe { wb_window_decorations(ptr) };
    }
}

#[cfg(debug_assertions)]
pub fn fixture_icon_applied() -> bool {
    unsafe extern "C" {
        fn wb_fixture_icon_applied() -> bool;
    }
    unsafe { wb_fixture_icon_applied() }
}

#[cfg(debug_assertions)]
pub fn test_visibility(hidden: bool) -> bool {
    unsafe extern "C" {
        fn wb_test_visibility(hidden: bool) -> bool;
    }
    unsafe { wb_test_visibility(hidden) }
}

#[cfg(debug_assertions)]
pub fn test_decorations(w: &Window, hidden: bool, shadow: bool) -> bool {
    unsafe extern "C" {
        fn wb_test_decorations(ptr: *mut c_void, hidden: bool, shadow: bool) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_test_decorations(ptr, hidden, shadow) })
}

pub fn default_floating() -> bool {
    unsafe { wb_float_default() }
}
pub fn remember_level(w: &Window) {
    unsafe { wb_set_float_default(floating(Some(w))) }
}
pub fn toggle_visibility() {
    unsafe { wb_show_terminals() }
}
pub fn bring_forward() {
    unsafe { wb_front() }
}
pub fn poll_resize(pane: &Pane, single: bool) {
    unsafe extern "C" {
        fn wb_poll_resize(pane: *mut c_void, single: bool);
    }
    unsafe { wb_poll_resize(pane.terminal(), single) }
}
pub fn default_size(w: &Window, pane: &Pane, apply: bool) -> bool {
    host(w).is_some_and(|ptr| unsafe { wb_default_size(ptr, pane.terminal(), apply) })
}
#[cfg(debug_assertions)]
pub fn fixture_default_size(w: &Window, pane: &Pane, prepare: bool) -> bool {
    unsafe extern "C" {
        fn wb_fixture_default_size(ptr: *mut c_void, pane: *mut c_void, prepare: bool) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_default_size(ptr, pane.terminal(), prepare) })
}

unsafe extern "C" {
    fn wb_quick_present(ptr: *mut c_void, show: bool);
    fn wb_quick_host(ptr: *mut c_void) -> bool;
    fn wb_quick_visible() -> bool;
    fn wb_next_action() -> u8;
    fn wb_quick_autohide() -> bool;
    fn wb_quick_no_tabs(ptr: *mut c_void, title: *const c_char, detail: *const c_char);
}
pub fn quick_present(w: &Window, show: bool) {
    if let Some(ptr) = host(w) {
        unsafe { wb_quick_present(ptr, show) }
    }
}
pub fn quick_host(w: &Window) -> bool {
    host(w).is_some_and(|ptr| unsafe { wb_quick_host(ptr) })
}
pub fn quick_visible() -> bool {
    unsafe { wb_quick_visible() }
}
pub enum AppCommand {
    Quick,
    NewWindow,
    Quit,
    CloseAll,
    OpenConfig,
    ReloadConfig,
    Undo,
    Redo,
    CheckUpdates,
}

pub enum UpdateError {
    Framework,
    Unconfigured,
}

pub fn tip_updates() -> bool {
    unsafe extern "C" {
        fn wb_update_channel() -> *const c_char;
    }
    let channel = unsafe { wb_update_channel() };
    !channel.is_null() && unsafe { CStr::from_ptr(channel) }.to_bytes() == b"tip"
}

pub fn check_updates(fallback: bool) -> Result<(), UpdateError> {
    unsafe extern "C" {
        fn wb_check_updates(fallback: bool, tip: bool) -> i32;
    }
    match unsafe { wb_check_updates(fallback, tip_updates()) } {
        0 => Ok(()),
        2 => Err(UpdateError::Unconfigured),
        _ => Err(UpdateError::Framework),
    }
}
pub fn set_action_wakeup(wake: extern "C" fn()) {
    unsafe extern "C" {
        fn wb_set_action_wakeup(wake: extern "C" fn());
    }
    unsafe { wb_set_action_wakeup(wake) }
}
pub fn watch_activity(w: &Window, signal: impl Fn(bool) + Send + Sync + 'static) {
    type Wake = Box<dyn Fn(bool) + Send + Sync>;
    extern "C" fn notify(ctx: *mut c_void, event: u8) {
        let ptr = ctx.cast::<Wake>();
        // The single native owner invokes the callback on the AppKit thread
        // and releases exactly once, including if the window didn't attach.
        if event == 2 {
            unsafe { drop(Box::from_raw(ptr)) }
        } else {
            unsafe { (&*ptr)(event == 1) }
        }
    }
    unsafe extern "C" {
        fn wb_watch_activity(
            ptr: *mut c_void,
            ctx: *mut c_void,
            notify: extern "C" fn(*mut c_void, u8),
        );
    }
    if let Some(ptr) = host(w) {
        let context: Box<Wake> = Box::new(Box::new(signal));
        unsafe { wb_watch_activity(ptr, Box::into_raw(context).cast(), notify) }
    }
}
pub fn next_action() -> Option<AppCommand> {
    use AppCommand::*;
    Some(match unsafe { wb_next_action() } {
        1 => Quick,
        2 => NewWindow,
        3 => Quit,
        4 => CloseAll,
        5 => OpenConfig,
        6 => ReloadConfig,
        7 => Undo,
        8 => Redo,
        9 => CheckUpdates,
        _ => return None,
    })
}
pub fn quick_autohide() -> bool {
    unsafe { wb_quick_autohide() }
}
pub fn quick_no_tabs(w: &Window, title: &str, detail: &str) {
    if let (Some(ptr), Ok(title), Ok(detail)) = (host(w), CString::new(title), CString::new(detail))
    {
        unsafe { wb_quick_no_tabs(ptr, title.as_ptr(), detail.as_ptr()) }
    }
}
pub fn quick_size() -> [f32; 2] {
    unsafe extern "C" {
        fn wb_quick_size(dimensions: *mut f32);
    }
    let mut dimensions = [0.; 2];
    unsafe { wb_quick_size(dimensions.as_mut_ptr()) }
    dimensions
}

pub fn quick_check(w: &Window, show: bool, metrics: [u32; 4]) -> bool {
    unsafe extern "C" {
        fn wb_quick_check(ptr: *mut c_void, show: bool, width: u32, height: u32) -> bool;
    }
    cfg!(debug_assertions)
        && host(w).is_some_and(|ptr| unsafe { wb_quick_check(ptr, show, metrics[2], metrics[3]) })
}

pub fn watch_reload() -> bool {
    unsafe extern "C" {
        fn wb_watch_reload() -> bool;
    }
    unsafe { wb_watch_reload() }
}
pub fn take_reload() -> bool {
    unsafe extern "C" {
        fn wb_take_reload() -> bool;
    }
    unsafe { wb_take_reload() }
}
pub fn fixture_signal() -> bool {
    unsafe extern "C" {
        fn wb_fixture_signal() -> bool;
    }
    cfg!(debug_assertions) && unsafe { wb_fixture_signal() }
}
pub fn fixture_global() -> bool {
    unsafe extern "C" {
        fn wb_fixture_global() -> bool;
    }
    cfg!(debug_assertions) && unsafe { wb_fixture_global() }
}

pub fn initial_window() -> bool {
    unsafe extern "C" {
        fn wb_initial_window() -> bool;
    }
    unsafe { wb_initial_window() }
}

pub fn quit_after_last() -> bool {
    unsafe extern "C" {
        fn wb_quit_after_last() -> bool;
    }
    unsafe { wb_quit_after_last() }
}

pub fn close_host_window(w: &Window) -> bool {
    host(w).is_some_and(|ptr| unsafe { wb_close_window(ptr) })
}
pub fn drop_tab() -> bool {
    unsafe extern "C" {
        fn wb_drop_tab() -> bool;
    }
    unsafe { wb_drop_tab() }
}
pub fn document_alert(title: &str, detail: &str, execute: bool) -> bool {
    unsafe extern "C" {
        fn wb_document_alert(title: *const c_char, detail: *const c_char, execute: bool) -> bool;
    }
    let (Ok(title), Ok(detail)) = (CString::new(title), CString::new(detail)) else {
        return false;
    };
    unsafe { wb_document_alert(title.as_ptr(), detail.as_ptr(), execute) }
}
#[cfg(debug_assertions)]
pub fn fixture_request_quit() {
    unsafe extern "C" {
        fn wb_fixture_request_quit();
    }
    unsafe { wb_fixture_request_quit() }
}

pub fn prepare_termination() {
    unsafe extern "C" {
        fn wb_prepare_termination();
    }
    unsafe { wb_prepare_termination() }
}

pub struct ContextMenu(OwnedView);

impl ContextMenu {
    pub fn open(w: &Window, entries: &[(String, u8)], fixture: Option<usize>) -> Option<Self> {
        Self::present(w, entries, fixture, None)
    }
    /// The control bounds are GPUI points, relative to the top left of its own view.
    pub fn picker(
        w: &Window,
        entries: &[(String, u8)],
        fixture: Option<usize>,
        frame: gpui::Bounds<gpui::Pixels>,
        popup: bool,
    ) -> Option<Self> {
        let point = if popup {
            frame.center()
        } else {
            frame.bottom_left()
        };
        let anchor = [
            f32::from(frame.origin.x) - 7.,
            point.y.into(),
            if popup {
                f32::from(frame.size.width) + 14.
            } else {
                0.
            },
        ];
        Self::present(w, entries, fixture, Some(anchor))
    }
    fn present(
        w: &Window,
        entries: &[(String, u8)],
        fixture: Option<usize>,
        anchor: Option<[f32; 3]>,
    ) -> Option<Self> {
        unsafe extern "C" {
            fn wb_context_menu(
                host: *mut c_void,
                titles: *const *const c_char,
                flags: *const u8,
                count: usize,
                fixture: isize,
                anchor: *const f32,
            ) -> *mut c_void;
        }
        let labels = entries
            .iter()
            .map(|(title, _)| CString::new(title.as_str()))
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let pointers = labels
            .iter()
            .map(|label| label.as_ptr())
            .collect::<Vec<_>>();
        let flags = entries.iter().map(|(_, flag)| *flag).collect::<Vec<_>>();
        let raw = unsafe {
            wb_context_menu(
                host(w)?,
                pointers.as_ptr(),
                flags.as_ptr(),
                flags.len(),
                match fixture {
                    #[cfg(debug_assertions)]
                    Some(usize::MAX) => -1, // Capture the visible menu, then cancel it.
                    Some(n) => n as isize + 1,
                    None => 0,
                },
                anchor.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
            )
        };
        NonNull::new(raw).map(|ptr| Self(OwnedView(ptr)))
    }
    pub fn poll(&self) -> Option<Option<usize>> {
        unsafe extern "C" {
            fn wb_context_result(ptr: *mut c_void) -> isize;
        }
        match unsafe { wb_context_result(self.0.0.as_ptr()) } {
            0 => None,
            n => Some(usize::try_from(n - 1).ok()),
        }
    }
}

pub fn default_terminal() -> bool {
    unsafe extern "C" {
        fn wb_default_terminal() -> bool;
    }
    unsafe { wb_default_terminal() }
}
pub fn make_default_terminal() {
    unsafe extern "C" {
        fn wb_make_default_terminal();
    }
    unsafe { wb_make_default_terminal() }
}

#[cfg(debug_assertions)]
pub fn fixture_menu_tags() -> isize {
    unsafe extern "C" {
        fn wb_fixture_menu_tags() -> isize;
    }
    unsafe { wb_fixture_menu_tags() }
}
pub fn dock_select(tab: bool) -> bool {
    #[cfg(debug_assertions)]
    {
        unsafe extern "C" {
            fn wb_dock_select(index: isize) -> bool;
        }
        unsafe { wb_dock_select(tab as isize) }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = tab;
        false
    }
}

pub fn menu_symbol(index: isize, parent: Option<&str>, title: &str, symbol: &CStr) {
    unsafe extern "C" {
        fn wb_menu_symbol(
            index: isize,
            parent: *const c_char,
            title: *const c_char,
            symbol: *const c_char,
        );
    }
    let parent = parent.map(|s| CString::new(s).unwrap());
    let title = CString::new(title).unwrap();
    unsafe {
        wb_menu_symbol(
            index,
            parent.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            title.as_ptr(),
            symbol.as_ptr(),
        );
    }
}
#[cfg(debug_assertions)]
pub fn test_history(pane: &Pane, operation: &CStr, redo: bool, keyboard: bool) -> bool {
    unsafe extern "C" {
        fn wb_test_history(
            ptr: *mut c_void,
            operation: *const c_char,
            redo: bool,
            keyboard: bool,
        ) -> bool;
    }
    unsafe { wb_test_history(pane.terminal(), operation.as_ptr(), redo, keyboard) }
}
#[cfg(debug_assertions)]
pub fn test_terminal_menu(pane: &Pane, step: u32) -> bool {
    unsafe extern "C" {
        fn wb_test_terminal_menu(ptr: *mut c_void, step: i32) -> bool;
    }
    unsafe { wb_test_terminal_menu(pane.terminal(), step as i32) }
}

#[cfg(debug_assertions)]
pub fn check_menu(labels: [&str; 3], visible: bool) -> bool {
    unsafe extern "C" {
        fn wb_check_menu(
            quick: *const c_char,
            inspector: *const c_char,
            find: *const c_char,
            visible: bool,
        ) -> bool;
    }
    let [q, i, f] = labels.map(|s| CString::new(s).unwrap());
    unsafe { wb_check_menu(q.as_ptr(), i.as_ptr(), f.as_ptr(), visible) }
}

pub fn bind_menu(index: isize, parent: Option<&str>, title: &str, command: &CStr) {
    unsafe extern "C" {
        fn wb_bind_menu(
            index: isize,
            parent: *const c_char,
            title: *const c_char,
            command: *const c_char,
        );
    }
    let parent = parent.map(|s| CString::new(s).unwrap());
    let title = CString::new(title).unwrap();
    unsafe {
        wb_bind_menu(
            index,
            parent.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            title.as_ptr(),
            command.as_ptr(),
        );
    }
}
pub fn check_equivalent(title: &str, custom: bool) -> bool {
    unsafe extern "C" {
        fn wb_check_equivalent(title: *const c_char, custom: bool) -> bool;
    }
    let title = CString::new(title).unwrap();
    cfg!(debug_assertions) && unsafe { wb_check_equivalent(title.as_ptr(), custom) }
}

#[cfg(debug_assertions)]
pub fn fixture_activate_accessibility(w: &Window) {
    unsafe extern "C" {
        fn wb_fixture_activate_accessibility(ptr: *mut c_void);
    }
    if let Some(ptr) = host(w) {
        unsafe { wb_fixture_activate_accessibility(ptr) };
    }
}

#[cfg(debug_assertions)]
pub fn fixture_history_arrow(w: &Window, up: bool, count: u32, shift: bool) -> bool {
    unsafe extern "C" {
        fn wb_fixture_history_arrow(ptr: *mut c_void, up: bool, count: u32, shift: bool) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_history_arrow(ptr, up, count, shift) })
}

pub fn fixture_find_menu(w: &Window, cx: &mut gpui::App) -> bool {
    unsafe extern "C" {
        fn wb_fixture_find_menu(ptr: *mut c_void) -> i32;
    }
    if !cfg!(debug_assertions) {
        return false;
    }
    let Some(ptr) = host(w) else {
        return false;
    };
    match unsafe { wb_fixture_find_menu(ptr) } {
        1 => true,
        0 => {
            // AppKit validates against the key window. A covered fixture can
            // still exercise GPUI's actual keymap for this specific window.
            w.defer(cx, |w, cx| {
                let handled = w.dispatch_keystroke(gpui::Keystroke::parse("cmd-f").unwrap(), cx);
                eprintln!("Find cmd-f gpui={handled}");
            });
            true
        }
        _ => false,
    }
}

pub fn fixture_windowless_ready() -> bool {
    unsafe extern "C" {
        fn wb_fixture_windowless_ready() -> bool;
    }
    cfg!(debug_assertions) && unsafe { wb_fixture_windowless_ready() }
}
pub fn fixture_windowless() -> bool {
    unsafe extern "C" {
        fn wb_fixture_windowless() -> bool;
    }
    if !cfg!(debug_assertions) || !unsafe { wb_fixture_windowless() } {
        return false;
    }
    let command = next_action();
    if !matches!(command, Some(AppCommand::NewWindow)) {
        eprintln!("Dock unexpected queued action");
        return false;
    }
    true
}

pub fn take_shortcut_change() -> bool {
    unsafe extern "C" {
        fn wb_take_shortcut_change() -> bool;
    }
    unsafe { wb_take_shortcut_change() }
}
pub fn action_keys(action: &CStr) -> Vec<String> {
    unsafe extern "C" {
        fn wb_action_keys(
            action: *const c_char,
            out: *mut c_void,
            receive: extern "C" fn(*mut c_void, *const u8, usize),
        );
    }
    extern "C" fn receive(out: *mut c_void, data: *const u8, len: usize) {
        // wb_action_keys invokes this synchronously with the local output vector.
        let keys = unsafe { &mut *out.cast::<Vec<String>>() };
        if let Ok(key) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }) {
            keys.push(key.to_owned());
        }
    }
    let mut keys = Vec::new();
    unsafe {
        wb_action_keys(
            action.as_ptr(),
            std::ptr::from_mut(&mut keys).cast(),
            receive,
        )
    }
    keys
}

pub fn publish_script_tab<'a>(
    w: &Window,
    focused: Option<&Pane>,
    panes: impl IntoIterator<Item = &'a Pane>,
) {
    unsafe extern "C" {
        fn wb_script_members(
            host: *mut c_void,
            current: *mut c_void,
            panes: *const *mut c_void,
            count: usize,
        );
    }
    let Some(host) = host(w) else { return };
    let views = panes.into_iter().map(Pane::terminal).collect::<Vec<_>>();
    let current = focused.map_or(std::ptr::null_mut(), Pane::terminal);
    unsafe { wb_script_members(host, current, views.as_ptr(), views.len()) }
}

impl Pane {
    pub fn fixture_dictionary(&self, stage: u32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_dictionary(ptr: *mut c_void, stage: u32) -> bool;
        }
        self.smoke && unsafe { wb_fixture_dictionary(self.terminal(), stage) }
    }
    fn update_script_titles(&self) {
        unsafe extern "C" {
            fn wb_script_titles(
                ptr: *mut c_void,
                title: *const c_char,
                custom: *const c_char,
                tab: *const c_char,
            );
        }
        let [name, custom, tab] = [
            self.titles.display(false, ""),
            self.titles.custom().unwrap_or_default(),
            self.titles.custom_tab().unwrap_or_default(),
        ]
        .map(|s| CString::new(s).unwrap_or_default());
        unsafe {
            wb_script_titles(
                self.terminal(),
                name.as_ptr(),
                custom.as_ptr(),
                tab.as_ptr(),
            )
        }
    }
}

#[repr(i32)]
pub enum SheetAction {
    Begin,
    Attached,
    End,
    Finished,
}
pub fn config_sheet(w: &Window, parent: isize, action: SheetAction) -> bool {
    unsafe extern "C" {
        fn wb_config_sheet(ptr: *mut c_void, parent: isize, action: i32) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_config_sheet(ptr, parent, action as i32) })
}

pub fn launcher_outside(w: &Window) -> i32 {
    sheet_outside(w, true)
}
pub fn sheet_outside(w: &Window, launcher: bool) -> i32 {
    unsafe extern "C" {
        fn wb_sheet_outside(ptr: *mut c_void, launcher: bool) -> i32;
    }
    host(w).map_or(0, |ptr| unsafe { wb_sheet_outside(ptr, launcher) })
}
#[cfg(debug_assertions)]
pub fn fixture_outside(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_fixture_outside(ptr: *mut c_void) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_outside(ptr) })
}

pub fn fetch_time() -> String {
    unsafe extern "C" {
        fn wb_fetch_time(out: *mut c_char, capacity: usize) -> bool;
    }
    let mut out = [0u8; 256];
    if unsafe { wb_fetch_time(out.as_mut_ptr().cast(), out.len()) } {
        return CStr::from_bytes_until_nul(&out)
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    String::new()
}

pub fn run_date(millis: u64, with_date: bool) -> String {
    unsafe extern "C" {
        fn wb_run_date(millis: u64, with_date: bool, out: *mut c_char, capacity: usize) -> bool;
    }
    let mut out = [0u8; 256];
    if unsafe { wb_run_date(millis, with_date, out.as_mut_ptr().cast(), out.len()) } {
        return CStr::from_bytes_until_nul(&out)
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    String::new()
}

pub enum ServicePrompt {
    Poll = 0,
    Begin = 1,
    #[cfg(debug_assertions)]
    TestCancel = 2,
    #[cfg(debug_assertions)]
    TestStart = 3,
}
impl Pane {
    pub fn service_prompt(&self, w: &Window, action: ServicePrompt) -> Option<bool> {
        unsafe extern "C" {
            fn wb_service_replace(host: *mut c_void, terminal: *mut c_void, op: i32) -> i32;
        }
        match host(w).map(|ptr| unsafe { wb_service_replace(ptr, self.terminal(), action as i32) })
        {
            Some(0) => None,
            Some(2) => Some(true),
            _ => Some(false),
        }
    }
}

pub fn project_menu(
    w: &Window,
    choices: &[(&str, &std::path::Path, bool)],
    selected: usize,
    anchor: [f32; 3],
) -> bool {
    unsafe extern "C" {
        fn wb_project_menu(
            ptr: *mut c_void,
            labels: *const *const c_char,
            paths: *const *const c_char,
            loaded: *const u8,
            count: usize,
            selected: usize,
            x: f32,
            y: f32,
            width: f32,
        ) -> bool;
    }
    let Some(ptr) = host(w) else { return false };
    let mut strings = Vec::with_capacity(choices.len() * 2);
    let mut loaded = Vec::with_capacity(choices.len());
    for &(label, path, live) in choices {
        let Ok(name) = CString::new(label) else {
            return false;
        };
        let Ok(path) = CString::new(path.to_string_lossy().as_bytes()) else {
            return false;
        };
        strings.push((name, path));
        loaded.push(u8::from(live));
    }
    let labels = strings.iter().map(|(s, _)| s.as_ptr()).collect::<Vec<_>>();
    let paths = strings.iter().map(|(_, s)| s.as_ptr()).collect::<Vec<_>>();
    unsafe {
        wb_project_menu(
            ptr,
            labels.as_ptr(),
            paths.as_ptr(),
            loaded.as_ptr(),
            choices.len(),
            selected,
            anchor[0],
            anchor[1],
            anchor[2],
        )
    }
}
pub fn project_choice(w: &Window) -> isize {
    unsafe extern "C" {
        fn wb_project_choice(ptr: *mut c_void) -> isize;
    }
    host(w).map_or(-1, |ptr| unsafe { wb_project_choice(ptr) })
}
#[cfg(debug_assertions)]
pub fn project_fixture(w: &Window, selected: usize, parked: isize) -> bool {
    unsafe extern "C" {
        fn wb_project_fixture(ptr: *mut c_void, selected: isize, parked: isize) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_project_fixture(ptr, selected as isize, parked) })
}

#[cfg(debug_assertions)]
pub fn fixture_visibility(w: &Window, phase: i32) -> bool {
    unsafe extern "C" {
        fn wb_fixture_visibility(ptr: *mut c_void, phase: i32) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_visibility(ptr, phase) })
}
#[cfg(debug_assertions)]
pub fn fixture_miniaturized(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_fixture_miniaturized(ptr: *mut c_void) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_miniaturized(ptr) })
}
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum ProjectFocus {
    Inactive,
    Owner,
    Other,
}

pub fn attached_sheet(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_attached_sheet(ptr: *mut c_void) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_attached_sheet(ptr) })
}
pub fn project_focus(w: &Window) -> ProjectFocus {
    unsafe extern "C" {
        fn wb_project_focus(ptr: *mut c_void) -> i32;
    }
    match host(w).map(|ptr| unsafe { wb_project_focus(ptr) }) {
        Some(1) => ProjectFocus::Owner,
        Some(2) => ProjectFocus::Other,
        _ => ProjectFocus::Inactive,
    }
}

pub fn focus_project(w: &Window) {
    unsafe extern "C" {
        fn wb_focus_project(ptr: *mut c_void);
    }
    if let Some(ptr) = host(w) {
        unsafe { wb_focus_project(ptr) }
    }
    w.activate_window();
}

pub fn visible_size(w: &Window) -> [f32; 2] {
    unsafe extern "C" {
        fn wb_visible_size(ptr: *mut c_void, dims: *mut f32);
    }
    let mut dims = [1200., 850.];
    if let Some(ptr) = host(w) {
        unsafe { wb_visible_size(ptr, dims.as_mut_ptr()) }
    }
    dims
}
pub fn shift_tab(w: &Window, amount: i32) -> bool {
    unsafe extern "C" {
        fn wb_shift_tab(ptr: *mut c_void, amount: i32) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_shift_tab(ptr, amount) })
}
pub fn cycle_terminal_window(w: &Window, previous: bool) -> bool {
    unsafe extern "C" {
        fn wb_cycle_terminal_window(ptr: *mut c_void, previous: bool) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_cycle_terminal_window(ptr, previous) })
}

#[cfg(debug_assertions)]
pub fn fixture_theme(w: &Window, tag: i32) -> bool {
    unsafe extern "C" {
        fn wb_fixture_theme(ptr: *mut c_void, tag: i32) -> bool;
    }
    host(w).is_some_and(|p| unsafe { wb_fixture_theme(p, tag) })
}

// Ghostty calls the action handler on the main thread. A single override
// applies to all terminal windows, including windows opened after the toggle.
#[derive(Clone, Copy, Default)]
struct Transparency {
    configured: bool,
    force_opaque: bool,
    revision: u64,
}
thread_local! {
    static TRANSPARENCY:std::cell::Cell<Transparency>=Default::default();
}
#[unsafe(no_mangle)]
extern "C" fn wb_opacity_config(value: f64) {
    TRANSPARENCY.with(|slot| {
        let mut state = slot.get();
        state.configured = value.is_finite() && value < 1.;
        state.revision = state.revision.wrapping_add(1);
        slot.set(state);
    });
}
#[unsafe(no_mangle)]
extern "C" fn wb_toggle_opacity() {
    TRANSPARENCY.with(|slot| {
        let mut state = slot.get();
        if state.configured {
            state.force_opaque = !state.force_opaque;
            state.revision = state.revision.wrapping_add(1);
            slot.set(state);
        }
    });
}
pub fn sync_transparency(w: &Window, last: &mut Option<(u64, bool)>) -> bool {
    use gpui::WindowBackgroundAppearance::{Opaque, Transparent};
    let state = TRANSPARENCY.with(|v| v.get());
    let transparent = state.configured && !state.force_opaque && !w.is_fullscreen();
    if *last == Some((state.revision, transparent)) {
        return false;
    }
    let changed = last.is_some_and(|(_, old)| old != transparent) || last.is_none() && transparent;
    if changed {
        w.set_background_appearance(if transparent { Transparent } else { Opaque });
    }
    if transparent && let Some(ptr) = host(w) {
        unsafe extern "C" {
            fn wb_apply_blur(ptr: *mut c_void);
        }
        unsafe { wb_apply_blur(ptr) }
    }
    *last = Some((state.revision, transparent));
    changed
}
#[cfg(debug_assertions)]
pub fn fixture_opaque(w: &Window, expected: bool) -> bool {
    unsafe extern "C" {
        fn wb_fixture_opaque(ptr: *mut c_void, expected: bool) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_opaque(ptr, expected) })
}

pub fn begin_close_prompt(w: &Window, labels: [&str; 4]) -> bool {
    begin_prompt(w, labels, false, false, None)
}
pub fn begin_confirm_prompt(w: &Window, labels: [&str; 4]) -> bool {
    begin_prompt(w, labels, true, false, None)
}
pub fn begin_destructive_prompt(w: &Window, labels: [&str; 4]) -> bool {
    begin_prompt(w, labels, false, true, None)
}
/// The first choice is the default. Escape always selects the last (cancel).
pub fn begin_review_prompt(w: &Window, labels: [&str; 4], terminate: &str) -> bool {
    begin_prompt(w, labels, true, false, Some(terminate))
}
pub fn begin_edit_prompt(w: &Window, title: &str, save: &str, discard: &str, cancel: &str) -> bool {
    begin_prompt(w, [title, "", cancel, save], true, false, Some(discard))
}
fn begin_prompt(
    w: &Window,
    labels: [&str; 4],
    save_first: bool,
    destructive: bool,
    discard: Option<&str>,
) -> bool {
    let Ok(discard) = discard.map(CString::new).transpose() else {
        return false;
    };
    unsafe extern "C" {
        fn wb_begin_close_prompt(
            ptr: *mut c_void,
            title: *const c_char,
            body: *const c_char,
            cancel: *const c_char,
            confirm: *const c_char,
            save_first: bool,
            destructive: bool,
            discard: *const c_char,
        ) -> bool;
    }
    let [Ok(title), Ok(body), Ok(cancel), Ok(confirm)] = labels.map(CString::new) else {
        return false;
    };
    host(w).is_some_and(|ptr| unsafe {
        wb_begin_close_prompt(
            ptr,
            title.as_ptr(),
            body.as_ptr(),
            cancel.as_ptr(),
            confirm.as_ptr(),
            save_first,
            destructive,
            discard.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
        )
    })
}
#[cfg(debug_assertions)]
pub fn fixture_window_alert(w: &Window, kind: i32, button: usize) -> bool {
    unsafe extern "C" {
        fn wb_fixture_window_alert(ptr: *mut c_void, kind: i32, button: usize) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_window_alert(ptr, kind, button) })
}
#[cfg(debug_assertions)]
pub fn fixture_quit_alert(w: &Window, kind: i32) -> bool {
    unsafe extern "C" {
        fn wb_fixture_quit_alert(ptr: *mut c_void, kind: i32) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_quit_alert(ptr, kind) })
}
#[cfg(debug_assertions)]
pub fn fixture_terminal_alert(w: &Window, tab: bool) -> bool {
    unsafe extern "C" {
        fn wb_fixture_terminal_alert(ptr: *mut c_void, tab: bool) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_terminal_alert(ptr, tab) })
}
#[cfg(debug_assertions)]
pub fn fixture_git_alert(w: &Window, title: &str, destructive: bool) -> bool {
    unsafe extern "C" {
        fn wb_fixture_git_alert(
            ptr: *mut c_void,
            expected: *const std::ffi::c_char,
            destructive: bool,
        ) -> bool;
    }
    let expected = std::ffi::CString::new(title).unwrap();
    host(w).is_some_and(|ptr| unsafe { wb_fixture_git_alert(ptr, expected.as_ptr(), destructive) })
}
#[cfg(debug_assertions)]
pub fn fixture_clipboard_clear(w: &Window, accept: bool) -> bool {
    unsafe extern "C" {
        fn wb_fixture_clipboard_clear(ptr: *mut c_void, accept: bool) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_clipboard_clear(ptr, accept) })
}
pub enum ClosePrompt {
    Poll,
    Clear,
    #[cfg(debug_assertions)]
    TestCancel,
    #[cfg(debug_assertions)]
    TestClose,
    #[cfg(debug_assertions)]
    TestDiscard,
}

fn prompt_result(w: &Window, op: ClosePrompt) -> Option<i32> {
    unsafe extern "C" {
        fn wb_close_prompt(ptr: *mut c_void, op: i32) -> i32;
    }
    Some(unsafe { wb_close_prompt(host(w)?, op as i32) })
}
pub enum EditChoice {
    Cancel,
    Save,
    Discard,
}
pub fn edit_choice(w: &Window) -> Option<EditChoice> {
    match prompt_result(w, ClosePrompt::Poll)? {
        1 => Some(EditChoice::Cancel),
        2 => Some(EditChoice::Save),
        3 => Some(EditChoice::Discard),
        _ => None,
    }
}
pub fn close_prompt(w: &Window, op: ClosePrompt) -> Option<bool> {
    match prompt_result(w, op)? {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

pub fn tab_style(w: &Window, zoom: bool) -> (u32, usize, Option<u32>) {
    unsafe extern "C" {
        fn wb_tab_style(ptr: *mut c_void, zoom: bool, rgb: *mut u32) -> u32;
    }
    let mut rgb = 0;
    let action = host(w).map_or(0, |ptr| unsafe { wb_tab_style(ptr, zoom, &mut rgb) });
    (
        action & 255,
        ((action >> 8) as usize).saturating_sub(1),
        (rgb != 0).then_some(rgb),
    )
}
pub fn named_colors() -> Vec<(String, u32)> {
    type Colors = Vec<(String, u32)>;
    extern "C" fn receive(ptr: *mut c_void, name: *const c_char, value: u32) {
        if name.is_null() {
            return;
        }
        unsafe {
            (*ptr.cast::<Colors>())
                .push((CStr::from_ptr(name).to_string_lossy().into_owned(), value));
        }
    }
    unsafe extern "C" {
        fn wb_named_colors(
            out: *mut c_void,
            receive: extern "C" fn(*mut c_void, *const c_char, u32),
        );
    }
    let mut colors = Colors::new();
    unsafe {
        wb_named_colors((&raw mut colors).cast(), receive);
    }
    colors
}
#[cfg(debug_assertions)]
pub fn fixture_tab_reset(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_fixture_tab_reset(ptr: *mut c_void) -> bool;
    }
    host(w).is_some_and(|p| unsafe { wb_fixture_tab_reset(p) })
}

#[cfg(debug_assertions)]
pub fn fixture_tab_style(w: &Window, prepare: bool) -> bool {
    unsafe extern "C" {
        fn wb_fixture_tab_style(ptr: *mut c_void, prepare: bool) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_fixture_tab_style(ptr, prepare) })
}

pub fn take_inline_title(w: &Window) -> Option<String> {
    unsafe extern "C" {
        fn wb_take_inline_title(
            ptr: *mut c_void,
            out: *mut c_void,
            receive: extern "C" fn(*mut c_void, *const u8, usize),
        );
    }
    let mut title = None;
    unsafe {
        wb_take_inline_title(host(w)?, utf8_output(&mut title), receive_utf8);
    }
    title
}
#[cfg(debug_assertions)]
pub fn test_inline_title(w: &Window, n: u32) -> bool {
    unsafe extern "C" {
        fn wb_test_inline_title(ptr: *mut c_void, n: u32) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_test_inline_title(ptr, n) })
}

pub fn mark_bell_title(w: &Window, bell: bool) {
    unsafe extern "C" {
        fn wb_mark_bell_title(ptr: *mut c_void, bell: bool);
    }
    if let Some(ptr) = host(w) {
        unsafe { wb_mark_bell_title(ptr, bell) }
    }
}

pub fn window_restore_allowed() -> bool {
    unsafe extern "C" {
        fn wb_window_restore_allowed() -> bool;
    }
    unsafe { wb_window_restore_allowed() }
}
pub fn save_terminal_windows() -> bool {
    unsafe extern "C" {
        fn wb_save_terminal_windows() -> bool;
    }
    unsafe { wb_save_terminal_windows() }
}
pub fn restored_color(w: &Window, color: u8) -> u8 {
    unsafe extern "C" {
        fn wb_restored_tab_color(ptr: *mut c_void, color: u8) -> u8;
    }
    host(w).map_or(0, |ptr| unsafe { wb_restored_tab_color(ptr, color) })
}
pub fn history_names(undo: Option<&CStr>, redo: Option<&CStr>) {
    unsafe extern "C" {
        fn wb_history_names(undo: *const c_char, redo: *const c_char);
    }
    unsafe {
        wb_history_names(
            undo.map_or(std::ptr::null(), CStr::as_ptr),
            redo.map_or(std::ptr::null(), CStr::as_ptr),
        )
    }
}
pub fn history_splits(w: &Window, undo: bool, redo: bool) {
    unsafe extern "C" {
        fn wb_history_splits(ptr: *mut c_void, mask: u8);
    }
    if let Some(ptr) = host(w) {
        unsafe { wb_history_splits(ptr, u8::from(undo) | (u8::from(redo) << 1)) }
    }
}
pub fn history_windowless() -> bool {
    unsafe extern "C" {
        fn wb_history_windowless() -> bool;
    }
    unsafe { wb_history_windowless() }
}
pub fn selected_terminal(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_selected_terminal(ptr: *mut c_void) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_selected_terminal(ptr) })
}
impl Pane {
    pub fn restore_title(&mut self, title: String) {
        self.titles.apply(3, title);
        self.update_script_titles();
    }
}
pub fn finish_restore(
    w: &Window,
    bounds: gpui::Bounds<gpui::Pixels>,
    fullscreen: Option<crate::fullscreen::Mode>,
) {
    unsafe extern "C" {
        fn wb_finish_restore(
            ptr: *mut c_void,
            x: f64,
            y: f64,
            width: f64,
            height: f64,
            fullscreen: i32,
        );
    }
    if let Some(ptr) = host(w) {
        unsafe {
            wb_finish_restore(
                ptr,
                bounds.origin.x.into(),
                bounds.origin.y.into(),
                bounds.size.width.into(),
                bounds.size.height.into(),
                fullscreen.map_or(-1, |m| m as i32),
            )
        }
    }
}

impl Pane {
    pub fn restore_directory(&self) -> Option<std::path::PathBuf> {
        self.directory().or_else(|| self.last_directory(false))
    }

    /// Project shells use the path reported by shell integration, including
    /// logical paths through symlinks. A foreground tool can have its own cwd.
    pub fn project_shell_directory(&self) -> Option<std::path::PathBuf> {
        self.last_directory(true)
            .or_else(|| self.restore_directory())
    }

    fn last_directory(&self, reported_only: bool) -> Option<std::path::PathBuf> {
        unsafe extern "C" {
            fn wb_restore_directory(
                ptr: *mut c_void,
                reported_only: bool,
                out: *mut c_void,
                receive: extern "C" fn(*mut c_void, *const u8, usize),
            );
        }
        let mut result: Option<String> = None;
        unsafe {
            wb_restore_directory(
                self.terminal(),
                reported_only,
                utf8_output(&mut result),
                receive_utf8,
            );
        }
        result
            .filter(|s| s.starts_with('/') && !s.chars().any(char::is_control))
            .map(Into::into)
    }
}

#[cfg(debug_assertions)]
pub fn test_close_callbacks(w: &Window, all: bool) -> bool {
    unsafe extern "C" {
        fn wb_test_close_callbacks(ptr: *mut c_void, all: bool) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_test_close_callbacks(ptr, all) })
}
#[cfg(debug_assertions)]
pub fn test_perform_close(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_test_perform_close(ptr: *mut c_void) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_test_perform_close(ptr) })
}

pub enum PageHistoryAction {
    UndoClose,
    RedoClose,
    UndoWindow,
}
pub fn project_history(
    w: &Window,
    undo: bool,
    redo: bool,
    splits: [bool; 2],
    window: bool,
) -> Option<PageHistoryAction> {
    unsafe extern "C" {
        fn wb_project_history(ptr: *mut c_void, mask: u8) -> u8;
    }
    // Bits 0/1 dispatch a tab action. Bits 2/3 only enable the existing
    // split history actions, which GPUI routes to the focused deck.
    // Use a distinct bit so a delayed tab action can never close a window.
    let mask = (if window { 16 } else { u8::from(undo) })
        | (u8::from(redo) << 1)
        | (u8::from(splits[0]) << 2)
        | (u8::from(splits[1]) << 3);
    match unsafe { wb_project_history(host(w)?, mask) } {
        1 => Some(PageHistoryAction::UndoClose),
        2 => Some(PageHistoryAction::RedoClose),
        16 => Some(PageHistoryAction::UndoWindow),
        _ => None,
    }
}

pub enum WindowPageCommand {
    Previous,
    Next,
    Detach,
    Merge,
    Overview,
    Select(usize),
}

pub fn window_pages(
    w: &Window,
    epoch: u64,
    names: &[String],
    active: usize,
    blocked: bool,
    can_move: bool,
    can_merge: bool,
) -> Option<WindowPageCommand> {
    unsafe extern "C" {
        fn wb_window_pages(
            ptr: *mut c_void,
            epoch: u64,
            titles: *const *const c_char,
            count: usize,
            active: usize,
            blocked: bool,
            can_move: bool,
            can_merge: bool,
        ) -> isize;
    }
    let labels = names
        .iter()
        .map(|s| CString::new(s.as_str()))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let pointers = labels.iter().map(|s| s.as_ptr()).collect::<Vec<_>>();
    let id = unsafe {
        wb_window_pages(
            host(w)?,
            epoch,
            pointers.as_ptr(),
            pointers.len(),
            active,
            blocked,
            can_move,
            can_merge,
        )
    };
    use WindowPageCommand::*;
    match id {
        -1 => Some(Previous),
        -2 => Some(Next),
        -3 => Some(Detach),
        -4 => Some(Merge),
        -5 => Some(Overview),
        n if n >= 0 && (n as usize) < names.len() => Some(Select(n as usize)),
        _ => None,
    }
}

pub fn changing_window_title(w: &Window) {
    unsafe extern "C" {
        fn wb_changing_window_title(ptr: *mut c_void);
    }
    if let Some(ptr) = host(w) {
        unsafe { wb_changing_window_title(ptr) }
    }
}
pub fn menu_cascade() -> f32 {
    unsafe extern "C" {
        fn wb_menu_cascade() -> f64;
    }
    unsafe { wb_menu_cascade() as f32 }
}
pub fn inherit_menu_frame(from: &Window, to: &Window) {
    unsafe extern "C" {
        fn wb_inherit_menu_frame(from: *mut c_void, to: *mut c_void);
    }
    if let (Some(from), Some(to)) = (host(from), host(to)) {
        unsafe { wb_inherit_menu_frame(from, to) }
    }
}
