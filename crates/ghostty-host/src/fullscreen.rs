//! Keep action decoding and the window restoration policy independent of AppKit.
use super::{CStr, Window, c_char, c_void, titles};
pub use workbench_services::workspace::ordinary::FullscreenMode as Mode;

unsafe extern "C" {
    fn wb_fullscreen(ptr: *mut c_void, mode: i32, toggle: bool);
    fn wb_fullscreen_saved(ptr: *mut c_void, bounds: *mut f32) -> i32;
    fn wb_fullscreen_config(initial: bool) -> *const c_char;
}

fn decode(value: &[u8], initial: bool) -> Option<Mode> {
    match (initial, value) {
        (true, b"true") => Some(Mode::Native),
        (true, b"non-native") | (false, b"true") => Some(Mode::NonNative),
        (true, b"non-native-visible-menu") | (false, b"visible-menu") => Some(Mode::VisibleMenu),
        (true, b"non-native-padded-notch") | (false, b"padded-notch") => Some(Mode::PaddedNotch),
        (false, _) => Some(Mode::Native),
        _ => None,
    }
}
fn configured(initial: bool) -> Option<Mode> {
    // The C string is owned by the current Ghostty config. Parse synchronously.
    let ptr = unsafe { wb_fullscreen_config(initial) };
    decode(
        if ptr.is_null() {
            b""
        } else {
            unsafe { CStr::from_ptr(ptr) }.to_bytes()
        },
        initial,
    )
}
pub fn binding_mode(binding: &str) -> Option<Mode> {
    match binding {
        "toggle_fullscreen" => configured(false),
        "toggle_fullscreen:native" => Some(Mode::Native),
        "toggle_fullscreen:non-native" => Some(Mode::NonNative),
        "toggle_fullscreen:visible-menu" => Some(Mode::VisibleMenu),
        "toggle_fullscreen:padded-notch" => Some(Mode::PaddedNotch),
        _ => None,
    }
}
pub fn toggle(w: &Window, binding: &str) {
    if let Some(mode) = binding_mode(binding) {
        toggle_mode(w, mode);
    }
}
pub fn toggle_mode(w: &Window, mode: Mode) {
    if let Some(ptr) = titles::host(w) {
        unsafe { wb_fullscreen(ptr, mode as i32, true) }
    }
}
pub fn initial(w: &Window, from_native: bool) {
    let mode = if from_native {
        Some(Mode::Native)
    } else {
        configured(true)
    };
    if let Some((ptr, mode)) = titles::host(w).zip(mode) {
        unsafe { wb_fullscreen(ptr, mode as i32, false) }
    }
}
pub fn saved(w: &Window, frame: &mut [f32; 4]) -> Option<Mode> {
    let ptr = titles::host(w)?;
    match unsafe { wb_fullscreen_saved(ptr, frame.as_mut_ptr()) } {
        1 => Some(Mode::NonNative),
        2 => Some(Mode::VisibleMenu),
        3 => Some(Mode::PaddedNotch),
        _ if w.is_fullscreen() => Some(Mode::Native),
        _ => None,
    }
}
pub fn blocks_tabs(w: &Window) -> bool {
    titles::host(w)
        .is_some_and(|ptr| unsafe { wb_fullscreen_saved(ptr, std::ptr::null_mut()) != 0 })
}

pub fn project_controls(w: &Window, header_height: f32, restored: bool) {
    unsafe extern "C" {
        fn wb_fullscreen_project_controls(ptr: *mut c_void, header_height: f64, restored: bool);
    }
    if let Some(ptr) = titles::host(w) {
        unsafe { wb_fullscreen_project_controls(ptr, header_height.into(), restored) }
    }
}

#[test]
fn distinct_startup_and_action_modes() {
    assert_eq!(decode(b"true", true), Some(Mode::Native));
    assert_eq!(decode(b"true", false), Some(Mode::NonNative));
    assert_eq!(decode(b"false", true), None);
    assert_eq!(decode(b"false", false), Some(Mode::Native));
    for (name, expected) in [
        ("visible-menu", Mode::VisibleMenu),
        ("padded-notch", Mode::PaddedNotch),
    ] {
        assert_eq!(
            decode(format!("non-native-{name}").as_bytes(), true),
            Some(expected)
        );
        assert_eq!(decode(name.as_bytes(), false), Some(expected));
        assert_eq!(decode(name.as_bytes(), true), None);
    }
}

#[cfg(debug_assertions)]
pub fn test(w: &Window, pane: &super::Pane, mode: Option<Mode>) -> bool {
    unsafe extern "C" {
        fn wb_test_fullscreen(ptr: *mut c_void, pane: *mut c_void, mode: i32) -> bool;
    }
    titles::host(w).is_some_and(|ptr| unsafe {
        wb_test_fullscreen(ptr, pane.terminal(), mode.map_or(-1, |m| m as i32))
    })
}
