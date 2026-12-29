use super::*;
use workbench_services::terminal_link;
#[unsafe(no_mangle)]
unsafe extern "C" fn wb_classify_link(
    raw: *const u8,
    len: usize,
    kind: u8,
    cwd: *const c_char,
    context: *mut c_void,
    receive: extern "C" fn(*mut c_void, u8, *const c_char, *const c_char),
) {
    if raw.is_null() || cwd.is_null() || len > 1024 * 1024 {
        return;
    }
    let Ok(input) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(raw, len) }) else {
        return;
    };
    let Ok(dir) = unsafe { CStr::from_ptr(cwd) }.to_str() else {
        return;
    };
    let target = terminal_link::target(input, kind, std::path::Path::new(dir));
    if let (Ok(url), Ok(display)) = (CString::new(target.url), CString::new(target.display)) {
        receive(
            context,
            target.decision as u8,
            url.as_ptr(),
            display.as_ptr(),
        );
    }
}

thread_local! {
    static HOVERS: std::cell::RefCell<std::collections::HashMap<usize, Rc<str>>> = Default::default();
}

// The URL is borrowed from Zig for one action. Preserve it by surface,
// independent of search focus, until mouse exit or surface teardown.
#[unsafe(no_mangle)]
unsafe extern "C" fn wb_link_hover(view: *mut c_void, data: *const u8, len: usize) {
    let input = if data.is_null() || len == 0 || len > 1024 * 1024 {
        None
    } else {
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }).ok()
    };
    HOVERS.with_borrow_mut(|links| {
        let key = view as usize;
        if let Some(text) = input {
            if links.get(&key).map(|s| s.as_ref()) != Some(text) {
                links.insert(key, Rc::from(text));
            }
        } else {
            links.remove(&key);
        }
    });
}
impl Pane {
    pub fn hovered_link(&self) -> Option<Rc<str>> {
        HOVERS.with_borrow(|links| links.get(&(self.terminal() as usize)).cloned())
    }
    #[cfg(debug_assertions)]
    pub fn fixture_hover_link(&self, kind: u8) -> bool {
        unsafe extern "C" {
            fn wb_fixture_hover_link(ptr: *mut c_void, kind: u8) -> bool;
        }
        self.smoke && unsafe { wb_fixture_hover_link(self.terminal(), kind) }
    }
}
