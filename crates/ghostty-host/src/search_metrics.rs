//! Timing hooks linked only into the isolated measurement executable.
use super::*;
unsafe extern "C" {
    fn wb_search_time_started();
    fn wb_search_time_first();
    fn wb_search_time_layout(n: i32, complete: bool, x: f32, y: f32, width: f32, height: f32);
    fn wb_search_time_poll(ptr: *mut c_void) -> i32;
}
pub fn started() {
    // SAFETY: records an atomic host clock timestamp only.
    unsafe { wb_search_time_started() }
}
pub fn first() {
    // SAFETY: worker-safe first timestamp, no window access.
    unsafe { wb_search_time_first() }
}
pub fn row(index: i32, complete: bool, frame: gpui::Bounds<gpui::Pixels>) {
    // SAFETY: prepaint on the sheet's main thread, value arguments only.
    unsafe {
        wb_search_time_layout(
            index,
            complete,
            frame.origin.x.into(),
            frame.origin.y.into(),
            frame.size.width.into(),
            frame.size.height.into(),
        )
    }
}
pub fn poll(field: &Pane) -> i32 {
    assert!(field.smoke && field.kind == Kind::Query);
    // SAFETY: field is live on the main thread. The native observer holds
    // only a weak view reference and filters for the current process.
    unsafe { wb_search_time_poll(field.ptr()) }
}
