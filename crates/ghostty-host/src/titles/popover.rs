//! The GPUI panel keeps its own responder chain and Metal surface. AppKit
//! provides the arrow, screen-edge placement and window tracking.
use super::host;
use gpui::{Bounds, Pixels, Size, Window};
use std::ffi::{c_char, c_void};

unsafe extern "C" {
    fn wb_popover_show(
        parent: *mut c_void,
        child: *mut c_void,
        rect: *const f32,
        above: bool,
    ) -> bool;
    fn wb_popover_update(child: *mut c_void, rect: *const f32, width: f32, height: f32) -> bool;
    fn wb_popover_close(child: *mut c_void);
    fn wb_popover_attached(parent: *mut c_void, child: *mut c_void) -> bool;
    fn wb_popover_title_width(text: *const c_char) -> f32;
}
fn rect(b: Bounds<Pixels>) -> [f32; 4] {
    [b.origin.x, b.origin.y, b.size.width, b.size.height].map(Pixels::as_f32)
}
/// Anchor is expressed in logical points from the top-left of the GPUI view.
pub fn present(parent: &Window, child: &Window, anchor: Bounds<Pixels>, above: bool) -> bool {
    host(parent)
        .zip(host(child))
        .is_some_and(|(p, c)| unsafe { wb_popover_show(p, c, rect(anchor).as_ptr(), above) })
}
/// Returns false when presentation has ended (including an outside click).
pub fn update(child: &Window, anchor: Bounds<Pixels>, size: Size<Pixels>) -> bool {
    host(child).is_some_and(|c| unsafe {
        wb_popover_update(
            c,
            rect(anchor).as_ptr(),
            size.width.as_f32(),
            size.height.as_f32(),
        )
    })
}
pub fn attached(parent: &Window, child: &Window) -> bool {
    host(parent)
        .zip(host(child))
        .is_some_and(|(p, c)| unsafe { wb_popover_attached(p, c) })
}
pub fn dismiss(child: &Window) {
    if let Some(c) = host(child) {
        unsafe { wb_popover_close(c) }
    }
}
pub fn title_width(text: &str) -> f32 {
    let title = std::ffi::CString::new(text).unwrap_or_default();
    unsafe { wb_popover_title_width(title.as_ptr()) }
}
#[cfg(debug_assertions)]
pub fn fixture_outside(parent: &Window) -> bool {
    unsafe extern "C" {
        fn wb_fixture_popover_outside(ptr: *mut c_void) -> bool;
    }
    host(parent).is_some_and(|p| unsafe { wb_fixture_popover_outside(p) })
}
