use super::*;
impl Pane {
    #[cfg(debug_assertions)]
    pub fn drop_fixture(&self, step: u32, root: &Path) -> bool {
        unsafe extern "C" {
            fn wb_test_terminal_drop(ptr: *mut c_void, step: i32, root: *const c_char) -> bool;
        }
        if !self.smoke {
            return false;
        }
        let Some(root) = root.to_str().and_then(|p| CString::new(p).ok()) else {
            return false;
        };
        unsafe { wb_test_terminal_drop(self.terminal(), step as i32, root.as_ptr()) }
    }
    pub fn drop_project_path(&self, path: &Path) -> bool {
        unsafe extern "C" {
            fn wb_drop_project_path(ptr: *mut c_void, path: *const c_char) -> bool;
        }
        let Some(path) = path.to_str().and_then(|p| CString::new(p).ok()) else {
            return false;
        };
        unsafe { wb_drop_project_path(self.terminal(), path.as_ptr()) }
    }
}
#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum Reason {
    Paste,
    #[default]
    Read,
    Write,
}

#[derive(Default)]
pub struct Request {
    pub token: u64,
    pub reason: Reason,
    pub remember_allowed: bool,
    pub remember: bool,
    pub text: String,
    pub image: Option<Vec<u8>>,
}
unsafe extern "C" {
    fn wb_clip_token(ptr: *mut c_void) -> u64;
    fn wb_clip_preview(
        ptr: *mut c_void,
        out: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, i32, bool, *const c_char, *const u8, usize),
    );
    fn wb_clip_finish(ptr: *mut c_void, token: u64, allow: bool, remember: bool) -> bool;
}
unsafe extern "C" fn receive(
    out: *mut c_void,
    kind: i32,
    remember: bool,
    mime: *const c_char,
    ptr: *const u8,
    len: usize,
) {
    let request = unsafe { &mut *out.cast::<Request>() };
    request.reason = match kind {
        0 => Reason::Paste,
        2 | 4 => Reason::Write,
        _ => Reason::Read,
    };
    request.remember_allowed = remember;
    let mime = unsafe { CStr::from_ptr(mime) }.to_string_lossy();
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len) }
    };
    if !request.text.is_empty() {
        request.text.push('\n');
    }
    if mime == "text/plain"
        && len > 0
        && let Ok(value) = std::str::from_utf8(bytes)
    {
        request.text.push_str(value);
        return;
    }
    if mime.starts_with("image/") && (1..=4 * 1024 * 1024).contains(&len) && request.image.is_none()
    {
        // The native callback owns these bytes only for this call. Decode the
        // bounded copy later, away from the terminal input thread.
        request.image = Some(bytes.to_vec());
    }
    request.text.push_str(&format!("{mime} ({len} B)"));
}

impl Pane {
    pub fn claim_clip(&self, token: u64) -> bool {
        unsafe extern "C" {
            fn wb_clip_claim(ptr: *mut c_void, token: u64) -> bool;
        }
        unsafe { wb_clip_claim(self.terminal(), token) }
    }
    pub fn clip_text(&self, value: &str) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_clip_text(ptr: *mut c_void, text: *const c_char);
        }
        let text = CString::new(value.replace('\0', "␀")).unwrap();
        unsafe { wb_clip_text(self.ptr(), text.as_ptr()) }
    }
    pub fn clip_token(&self) -> u64 {
        unsafe { wb_clip_token(self.terminal()) }
    }
    pub fn clip_request(&self) -> Option<Request> {
        let token = self.clip_token();
        if token == 0 {
            return None;
        }
        let mut r = Request {
            token,
            ..Default::default()
        };
        unsafe {
            wb_clip_preview(self.terminal(), std::ptr::from_mut(&mut r).cast(), receive);
        }
        if r.text.is_empty() && r.image.is_none() {
            self.complete_clip(&r, false);
            return None;
        }
        Some(r)
    }
    pub fn complete_clip(&self, r: &Request, allow: bool) -> bool {
        unsafe {
            wb_clip_finish(
                self.terminal(),
                r.token,
                allow,
                r.remember_allowed && r.remember,
            )
        }
    }
    #[cfg(debug_assertions)]
    pub fn clip_fixture(&self, step: i32) -> bool {
        unsafe extern "C" {
            fn wb_clip_fixture(ptr: *mut c_void, step: i32) -> bool;
        }
        self.smoke && unsafe { wb_clip_fixture(self.terminal(), step) }
    }
}
