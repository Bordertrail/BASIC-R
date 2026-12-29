use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use workbench_services::clipboard::{Capture, Kind as Clip, Payload};
type Receiver = extern "C" fn(*mut c_void, *const u8, usize);
unsafe extern "C" {
    fn wb_history_board(fixture: bool) -> *mut c_void;
    fn wb_history_release(board: *mut c_void);
    fn wb_history_version(board: *mut c_void) -> isize;
    fn wb_history_read(
        board: *mut c_void,
        expected: isize,
        out: *mut c_void,
        callback: Receiver,
    ) -> i32;
    fn wb_history_write(board: *mut c_void, kind: i32, bytes: *const u8, len: usize) -> bool;
    fn wb_history_thumbnail(bytes: *const u8, len: usize, out: *mut c_void, callback: Receiver);
    fn wb_history_sensitive_fixture(board: *mut c_void, n: i32) -> bool;
    fn wb_pin_panel(view: *mut c_void, on: bool, first: bool);
}
pub struct Board(NonNull<c_void>);
impl Drop for Board {
    fn drop(&mut self) {
        unsafe { wb_history_release(self.0.as_ptr()) }
    }
}
impl Engine {
    pub fn history_board(&self) -> Board {
        Board(NonNull::new(unsafe { wb_history_board(self.smoke) }).expect("创建剪贴板"))
    }
}
extern "C" fn receive(out: *mut c_void, p: *const u8, len: usize) {
    // Synchronous copy before AppKit releases the source NSData.
    unsafe { *out.cast::<Vec<u8>>() = std::slice::from_raw_parts(p, len).to_vec() }
}
impl Board {
    pub fn version(&self) -> isize {
        unsafe { wb_history_version(self.0.as_ptr()) }
    }
    pub fn get(&self, expected: isize) -> Option<Payload> {
        match self.capture(expected)? {
            Capture::Item(p) => Some(p),
            _ => None,
        }
    }
    pub fn capture(&self, expected: isize) -> Option<Capture> {
        let mut data = Vec::new();
        let n = unsafe {
            wb_history_read(
                self.0.as_ptr(),
                expected,
                std::ptr::from_mut(&mut data).cast(),
                receive,
            )
        };
        match n {
            5 => Capture::file_summary(&data),
            6 => Some(Capture::LargeImage),
            _ => Some(Capture::Item(Payload {
                kind: Clip::try_from(n).ok()?,
                data,
            })),
        }
    }
    pub fn write(&self, p: &Payload) -> bool {
        unsafe {
            wb_history_write(
                self.0.as_ptr(),
                p.kind as i32,
                p.data.as_ptr(),
                p.data.len(),
            )
        }
    }
    pub fn sensitive_fixture(&self, n: i32) -> bool {
        unsafe { wb_history_sensitive_fixture(self.0.as_ptr(), n) }
    }
}
pub fn thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut data: Vec<u8> = Vec::new();
    unsafe {
        wb_history_thumbnail(
            bytes.as_ptr(),
            bytes.len(),
            std::ptr::from_mut(&mut data).cast(),
            receive,
        )
    }
    (!data.is_empty()).then_some(data)
}
pub fn pin(w: &Window, pinned: bool, first: bool) {
    if let Ok(handle) = HasWindowHandle::window_handle(w)
        && let RawWindowHandle::AppKit(v) = handle.as_raw()
    {
        unsafe { wb_pin_panel(v.ns_view.as_ptr(), pinned, first) }
    }
}

pub fn toggle(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_history_toggle(ptr: *mut c_void) -> bool;
    }
    titles::host(w).is_some_and(|ptr| unsafe { wb_history_toggle(ptr) })
}
#[cfg(debug_assertions)]
pub fn fixture_panel(w: &Window, pinned: bool) -> bool {
    unsafe extern "C" {
        fn wb_history_panel_fixture(ptr: *mut c_void, pinned: bool) -> bool;
    }
    titles::host(w).is_some_and(|ptr| unsafe { wb_history_panel_fixture(ptr, pinned) })
}
pub fn time_label(timestamp: i64) -> String {
    unsafe extern "C" {
        fn wb_history_time(timestamp: i64, out: *mut c_void, receive: Receiver);
    }
    let mut text = None;
    unsafe { wb_history_time(timestamp, utf8_output(&mut text), receive_utf8) }
    text.unwrap_or_default()
}
pub fn panel_colors(w: &Window) -> [u32; 6] {
    unsafe extern "C" {
        fn wb_panel_colors(ptr: *mut c_void, colors: *mut u32);
    }
    let mut colors = [0; 6];
    if let Some(ptr) = titles::host(w) {
        unsafe { wb_panel_colors(ptr, colors.as_mut_ptr()) }
    }
    colors
}
impl Pane {
    pub fn clipboard_preview(&self, text: &str, unavailable: bool) {
        assert!(self.kind == Kind::Query);
        unsafe extern "C" {
            fn wb_clipboard_preview(ptr: *mut c_void, text: *const c_char, unavailable: bool);
        }
        let text = CString::new(text.replace('\0', "�")).unwrap();
        unsafe { wb_clipboard_preview(self.ptr(), text.as_ptr(), unavailable) }
    }
}

unsafe extern "C" {
    fn wb_hot_register(combo: u32) -> bool;
    fn wb_hot_stop();
    fn wb_hot_pending() -> bool;
    fn wb_record_start(view: *mut c_void);
    fn wb_record_end();
    fn wb_record_take() -> i32;
    fn wb_hot_label(code: u16, out: *mut c_void, receive: Receiver);
}
pub struct HotKey {
    fixture: bool,
    _runtime: Rc<Runtime>,
}
impl Engine {
    pub fn history_key(&self) -> HotKey {
        HotKey {
            fixture: self.smoke,
            _runtime: self.runtime.clone(),
        }
    }
}
impl Drop for HotKey {
    fn drop(&mut self) {
        if !self.fixture {
            unsafe { wb_hot_stop() }
        }
    }
}
impl HotKey {
    pub fn bound(&self, combo: u32) -> bool {
        unsafe extern "C" {
            fn wb_hot_bound(combo: u32) -> bool;
        }
        unsafe { wb_hot_bound(combo) }
    }
    pub fn register(&self, combo: u32) -> bool {
        workbench_services::clipboard::valid_shortcut(combo)
            && (self.fixture || unsafe { wb_hot_register(combo) })
    }
    pub fn pending(&self) -> bool {
        !self.fixture && unsafe { wb_hot_pending() }
    }
    pub fn start(&self, w: &Window) {
        if !self.fixture
            && let Ok(handle) = HasWindowHandle::window_handle(w)
            && let RawWindowHandle::AppKit(v) = handle.as_raw()
        {
            unsafe { wb_record_start(v.ns_view.as_ptr()) }
        }
    }
    pub fn cancel(&self) {
        if !self.fixture {
            unsafe { wb_record_end() }
        }
    }
    pub fn take(&self) -> Option<u32> {
        if self.fixture {
            return None;
        }
        match unsafe { wb_record_take() } {
            0 => None,
            -1 => Some(0),
            n => Some((n - 1) as u32),
        }
    }
    pub fn name(&self, combo: u32) -> String {
        let mut title = String::new();
        for (i, key) in ["⌃", "⌥", "⌘", "⇧"].into_iter().enumerate() {
            if combo & (256 << i) != 0 && i != 2 {
                title.push_str(key);
            }
        }
        if combo & 1024 != 0 {
            title.push('⌘');
        }
        let key = (combo & 255) as u16;
        let label = match key {
            49 => "空格",
            36 => "↩",
            48 => "⇥",
            51 => "⌫",
            117 => "⌦",
            53 => "⎋",
            123 => "←",
            124 => "→",
            125 => "↓",
            126 => "↑",
            _ => {
                let mut text: Option<String> = None;
                unsafe { wb_hot_label(key, utf8_output(&mut text), receive_utf8) }
                let v = match text.as_deref().and_then(|v| v.chars().next()) {
                    Some(c @ '\u{f704}'..='\u{f717}') => format!("F{}", c as u32 - 0xf703),
                    Some(c) if !c.is_control() && !('\u{f700}'..='\u{f8ff}').contains(&c) => {
                        c.to_string()
                    }
                    _ => format!("按键 {key}"),
                };
                title.push_str(&v);
                return title;
            }
        };
        title.push_str(label);
        title
    }
}

impl Engine {
    pub fn fixture_window(&self, w: &Window, label: &CStr) {
        if self.smoke
            && let Ok(handle) = HasWindowHandle::window_handle(w)
            && let RawWindowHandle::AppKit(v) = handle.as_raw()
        {
            unsafe { wb_fixture_screenshot(v.ns_view.as_ptr(), label.as_ptr()) }
        }
    }
}

unsafe extern "C" {
    fn wb_language(fixture: bool) -> i32;
    fn wb_set_language(fixture: bool, value: i32);
    fn wb_english() -> bool;
    fn wb_settings_style(ptr: *mut c_void);
}
pub fn english() -> bool {
    unsafe { wb_english() }
}
impl Engine {
    pub fn language(&self) -> i32 {
        unsafe { wb_language(self.smoke) }
    }
    pub fn set_language(&self, value: i32) {
        if (0..=2).contains(&value) {
            unsafe { wb_set_language(self.smoke, value) }
        }
    }
}
pub fn settings_style(w: &Window) {
    if let Ok(handle) = HasWindowHandle::window_handle(w)
        && let RawWindowHandle::AppKit(v) = handle.as_raw()
    {
        unsafe { wb_settings_style(v.ns_view.as_ptr()) }
    }
}
