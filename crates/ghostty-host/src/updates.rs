//! Main-thread, one-shot replies to the bundled Sparkle user driver.
use std::ffi::{CStr, c_char, c_void};
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Permission,
    Checking,
    Available,
    Current,
    Failed,
    Download,
    Extract,
    Ready,
    Installing,
    Information,
}
#[derive(Default, Clone)]
pub struct Snapshot {
    pub revision: u64,
    pub ticket: u64,
    pub phase: Phase,
    pub progress: Option<f64>,
    pub detail: String,
    pub size: String,
    pub date: String,
    pub link: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum Choice {
    Skip = 0,
    Install = 1,
    Dismiss = 2,
}
type Read = extern "C" fn(
    *mut std::ffi::c_void,
    u64,
    u64,
    i32,
    f64,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
);
unsafe extern "C" {
    fn wb_update_read(revision: u64, ctx: *mut std::ffi::c_void, read: Read);
    fn wb_update_reply(ticket: u64, choice: i32) -> u64;
}
extern "C" fn receive(
    out: *mut std::ffi::c_void,
    revision: u64,
    ticket: u64,
    phase: i32,
    progress: f64,
    detail: *const c_char,
    size: *const c_char,
    date: *const c_char,
    link: *const c_char,
) {
    use Phase::*;
    let owned = |s: *const c_char| {
        if s.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
        }
    };
    let out = unsafe { &mut *out.cast::<Snapshot>() };
    *out = Snapshot {
        revision,
        ticket,
        phase: match phase {
            1 => Permission,
            2 => Checking,
            3 => Available,
            4 => Current,
            5 => Failed,
            6 => Download,
            7 => Extract,
            8 => Ready,
            9 => Installing,
            10 => Information,
            _ => Idle,
        },
        progress: (progress >= 0. && progress.is_finite()).then(|| progress.min(1.)),
        detail: owned(detail),
        size: owned(size),
        date: owned(date),
        link: owned(link),
    };
}
pub fn changed(_: &gpui::App, revision: u64) -> Option<Snapshot> {
    let mut out = Snapshot {
        revision,
        ..Default::default()
    };
    unsafe { wb_update_read(revision, (&raw mut out).cast(), receive) };
    (revision != out.revision).then_some(out)
}
pub fn reply(_: &gpui::App, ticket: u64, choice: Choice) -> u64 {
    unsafe { wb_update_reply(ticket, choice as i32) }
}
#[cfg(debug_assertions)]
pub fn probe(_: &gpui::App, event: i32) -> i32 {
    unsafe extern "C" {
        fn wb_update_probe(event: i32) -> i32;
    }
    unsafe { wb_update_probe(event) }
}
pub fn button(w: &gpui::Window, epoch: u64, symbol: &str, title: &str, style: i32) {
    use std::ffi::CString;
    unsafe extern "C" {
        fn wb_update_button(
            ptr: *mut c_void,
            epoch: u64,
            symbol: *const c_char,
            title: *const c_char,
            style: i32,
        );
    }
    if let (Some(p), Ok(symbol), Ok(title)) = (
        crate::titles::host(w),
        CString::new(symbol),
        CString::new(title),
    ) {
        unsafe {
            wb_update_button(p, epoch, symbol.as_ptr(), title.as_ptr(), style);
        }
    }
}
pub fn clicked(_: &gpui::App, epoch: u64) -> Option<(isize, [f32; 2])> {
    unsafe extern "C" {
        fn wb_update_clicked(epoch: u64, at: *mut f32) -> isize;
    }
    let mut at = [0.; 2];
    let host = unsafe { wb_update_clicked(epoch, at.as_mut_ptr()) };
    (host > 0).then_some((host, at))
}
#[cfg(debug_assertions)]
pub fn restart_action(w: &gpui::Window, action: i32) -> bool {
    unsafe extern "C" {
        fn wb_fixture_restart_action(p: *mut c_void, action: i32) -> bool;
    }
    crate::titles::host(w).is_some_and(|p| unsafe { wb_fixture_restart_action(p, action) })
}
#[cfg(debug_assertions)]
pub fn press(w: &gpui::Window, activate: bool) -> bool {
    unsafe extern "C" {
        fn wb_update_press(p: *mut c_void, press: bool) -> bool;
    }
    crate::titles::host(w).is_some_and(|p| unsafe { wb_update_press(p, activate) })
}
