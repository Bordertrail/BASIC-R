use super::{Kind, Pane};
use std::ffi::{CString, c_char, c_void};
use unicode_segmentation::UnicodeSegmentation;

// Swift's String.count counts extended grapheme clusters, including a joined
// family emoji or a base character followed by a combining mark.
fn delay_ms(text: &str) -> u32 {
    match text.graphemes(true).take(3).count() {
        1 | 2 => 300,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
extern "C" fn wb_terminal_find_delay(data: *const u8, length: usize) -> u32 {
    if data.is_null() || length == 0 {
        return 0;
    }
    // The field retains its UTF-8 storage for the duration of this call.
    let text = unsafe { std::slice::from_raw_parts(data, length) };
    std::str::from_utf8(text).map_or(0, delay_ms)
}

impl Pane {
    pub fn preview_find_ring(&self, color: Option<u32>) {
        unsafe extern "C" {
            fn wb_preview_find_ring(field: *mut c_void, rgba: u32);
        }
        if self.kind == Kind::Search {
            unsafe { wb_preview_find_ring(self.ptr(), color.unwrap_or_default()) }
        }
    }
    pub fn has_terminal_needle(&self) -> bool {
        unsafe extern "C" {
            fn wb_terminal_find_nonempty(field: *mut c_void) -> bool;
        }
        self.kind == Kind::Search && unsafe { wb_terminal_find_nonempty(self.ptr()) }
    }
    pub fn select_find_text(&self) {
        unsafe extern "C" {
            fn wb_select_find_text(field: *mut c_void);
        }
        if self.kind == Kind::Search {
            unsafe { wb_select_find_text(self.ptr()) }
        }
    }
    pub fn find_terminal_needle(&self, needle: &str) {
        unsafe extern "C" {
            fn wb_terminal_find_seed(field: *mut c_void, needle: *const c_char);
        }
        if self.kind == Kind::Search
            && !needle.is_empty()
            && let Ok(value) = CString::new(needle)
        {
            unsafe { wb_terminal_find_seed(self.ptr(), value.as_ptr()) }
        }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_needle(&self, text: &std::ffi::CStr) -> bool {
        unsafe extern "C" {
            fn wb_fixture_needle(field: *mut c_void, text: *const std::ffi::c_char) -> bool;
        }
        self.smoke
            && self.kind == Kind::Search
            && unsafe { wb_fixture_needle(self.ptr(), text.as_ptr()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_terminal_find(&self, stage: u32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_terminal_find(field: *mut c_void, stage: u32) -> bool;
        }
        self.smoke
            && self.kind == Kind::Search
            && unsafe { wb_fixture_terminal_find(self.ptr(), stage) }
    }
}

#[cfg(test)]
mod tests {
    use super::delay_ms;

    #[test]
    fn short_queries_are_measured_in_graphemes() {
        for text in ["a", "中文", "👨‍👨‍👦", "🇨🇳e\u{301}", "中\u{e0100}文"] {
            assert_eq!(delay_ms(text), 300);
        }
        for text in ["", "abc", "🇨🇳e\u{301}好", "中文😀"] {
            assert_eq!(delay_ms(text), 0);
        }
    }
}
