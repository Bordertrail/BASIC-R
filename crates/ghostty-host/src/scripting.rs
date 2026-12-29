use super::*;
use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
type Ptr = *mut c_void;
unsafe extern "C" {
    fn wb_script_install(send: extern "C" fn(Ptr) -> bool);
    fn wb_request_info(
        ptr: Ptr,
        direction: *mut u32,
        directory: *mut *const c_char,
        targeted: *mut bool,
    ) -> u32;
    fn wb_request_matches(ptr: Ptr, host: Ptr, pane: Ptr) -> bool;
    fn wb_request_finish(ptr: Ptr, ok: bool, host: Ptr, pane: Ptr);
}
// Cocoa retains the request only after successful enqueue. GPUI processes it
// asynchronously on the same thread and resumes the Apple event exactly once.
type SendRequest = Box<dyn Fn(Request) -> bool>;
thread_local! { static SEND:RefCell<Option<SendRequest>>=const{RefCell::new(None)}; }
extern "C" fn enqueue(ptr: Ptr) -> bool {
    SEND.with_borrow(|send| {
        let Some(send) = send else { return false };
        let inner = Rc::new(Pending(Cell::new(ptr)));
        if send(Request(inner.clone())) {
            true
        } else {
            inner.0.set(null_mut());
            false
        }
    })
}
pub fn install(send: impl Fn(Request) -> bool + 'static) {
    SEND.set(Some(Box::new(send)));
    unsafe { wb_script_install(enqueue) }
}
struct Pending(Cell<Ptr>);
impl Drop for Pending {
    fn drop(&mut self) {
        if !self.0.get().is_null() {
            unsafe { wb_request_finish(self.0.get(), false, null_mut(), null_mut()) }
        }
    }
}
#[derive(Clone)]
pub struct Request(Rc<Pending>);
pub struct Details {
    pub code: [u8; 4],
    pub direction: [u8; 4],
    pub targeted: bool,
    pub directory: Option<std::path::PathBuf>,
}
impl Request {
    pub(super) fn raw(&self) -> Ptr {
        self.0.0.get()
    }
    pub fn reject(&self) {
        let ptr = self.0.0.replace(null_mut());
        if !ptr.is_null() {
            unsafe { wb_request_finish(ptr, false, null_mut(), null_mut()) }
        }
    }
    pub fn details(&self) -> Option<Details> {
        let (mut direction, mut directory, mut targeted) = (0, std::ptr::null(), false);
        let code =
            unsafe { wb_request_info(self.raw(), &mut direction, &mut directory, &mut targeted) };
        if code == 0 || directory.is_null() {
            return None;
        }
        let dir = unsafe { CStr::from_ptr(directory) }.to_str().ok()?;
        Some(Details {
            code: code.to_be_bytes(),
            direction: direction.to_be_bytes(),
            targeted,
            directory: (!dir.is_empty()).then(|| dir.into()),
        })
    }
    pub fn matches(&self, w: &Window, p: Option<&Pane>) -> bool {
        titles::host(w).is_some_and(|h| unsafe {
            wb_request_matches(self.raw(), h, p.map_or(null_mut(), Pane::terminal))
        })
    }
    pub fn finish(&self, w: &Window, p: Option<&Pane>) {
        let ptr = self.0.0.replace(null_mut());
        if !ptr.is_null() {
            unsafe {
                wb_request_finish(
                    ptr,
                    true,
                    titles::host(w).unwrap_or(null_mut()),
                    p.map_or(null_mut(), Pane::terminal),
                )
            }
        }
    }
    pub fn shell(&self, engine: &Engine, w: &mut Window, cx: &mut App) -> Option<Pane> {
        self.details()?;
        engine.make_pane(Kind::Terminal, w, cx, None, Some(self))
    }
}

#[cfg(debug_assertions)]
impl Pane {
    pub fn fixture_windows(&self, n: u32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_script_windows(p: Ptr, n: u32) -> bool;
        }
        self.smoke && unsafe { wb_fixture_script_windows(self.terminal(), n) }
    }
}
