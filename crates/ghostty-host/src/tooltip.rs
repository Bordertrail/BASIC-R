//! A tooltip registration lives exactly as long as the corresponding GPUI element.
use gpui::{Bounds, Pixels, SharedString, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{ffi::c_void, ptr::NonNull};

unsafe extern "C" {
    fn wb_help_region(
        view: *mut c_void,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        text: *const u8,
        len: usize,
    ) -> *mut c_void;
    fn wb_remove_help_region(region: *mut c_void);
}

struct Region(NonNull<c_void>);

impl Drop for Region {
    fn drop(&mut self) {
        // Window element state stays on the main thread. The native bridge
        // holds a weak reference to the host in case the window has closed.
        unsafe { wb_remove_help_region(self.0.as_ptr()) }
    }
}

struct Registration {
    bounds: Bounds<Pixels>,
    height: Pixels,
    text: SharedString,
    _region: Region,
}

/// Call during paint from a child of a uniquely identified control.
pub fn paint_help(window: &mut Window, bounds: Bounds<Pixels>, text: SharedString) {
    let bounds = bounds.intersect(&window.content_mask().bounds);
    if text.is_empty() || bounds.is_empty() {
        return;
    }
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(view) = handle.as_raw() else {
        return;
    };
    let height = window.viewport_size().height;
    window.with_global_id("appkit-help".into(), |id, w| {
        w.with_element_state(id, |old: Option<Option<Registration>>, _| {
            let previous = old.flatten();
            if previous
                .as_ref()
                .is_some_and(|r| r.bounds == bounds && r.height == height && r.text == text)
            {
                return ((), previous);
            }
            drop(previous);
            // AppKit uses view-relative points and copies the UTF-8 bytes.
            let ptr = unsafe {
                wb_help_region(
                    view.ns_view.as_ptr(),
                    bounds.origin.x.as_f32().into(),
                    bounds.origin.y.as_f32().into(),
                    bounds.size.width.as_f32().into(),
                    bounds.size.height.as_f32().into(),
                    text.as_ptr(),
                    text.len(),
                )
            };
            (
                (),
                NonNull::new(ptr).map(|p| Registration {
                    bounds,
                    height,
                    text,
                    _region: Region(p),
                }),
            )
        });
    })
}
