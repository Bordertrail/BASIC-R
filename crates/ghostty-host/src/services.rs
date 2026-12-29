//! Service requests are local paths, never commands or terminal input.
use std::{
    ffi::{CStr, CString, c_char},
    path::{Path, PathBuf},
    sync::OnceLock,
};

type Receiver = Box<dyn Fn(bool, Vec<PathBuf>) -> bool + Send + Sync>;
static RECEIVE: OnceLock<Receiver> = OnceLock::new();
extern "C" fn receive(tab: bool, paths: *const *const c_char, n: usize) -> bool {
    if paths.is_null() || n == 0 || n > 4096 {
        return false;
    }
    let Some(receiver) = RECEIVE.get() else {
        return false;
    };
    // AppKit keeps the URL array alive until this call returns.
    let mut selected = Vec::with_capacity(n);
    for &p in unsafe { std::slice::from_raw_parts(paths, n) } {
        if p.is_null() {
            return false;
        }
        let Ok(s) = unsafe { CStr::from_ptr(p) }.to_str() else {
            return false;
        };
        selected.push(PathBuf::from(s));
    }
    receiver(tab, selected)
}
pub fn install(handler: impl Fn(bool, Vec<PathBuf>) -> bool + Send + Sync + 'static) {
    unsafe extern "C" {
        fn wb_install_services(callback: extern "C" fn(bool, *const *const c_char, usize) -> bool);
    }
    if RECEIVE.set(Box::new(handler)).is_ok() {
        unsafe { wb_install_services(receive) }
    }
}
pub fn fixture(dir: &Path, tab: bool) -> bool {
    unsafe extern "C" {
        fn wb_service_fixture(dir: *const c_char, tab: bool) -> bool;
    }
    cfg!(debug_assertions)
        && CString::new(dir.as_os_str().as_encoded_bytes())
            .is_ok_and(|dir| unsafe { wb_service_fixture(dir.as_ptr(), tab) })
}
