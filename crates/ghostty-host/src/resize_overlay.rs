//! Geometry changes use the native monotonic clock. A resize during focus
//! restoration must never flash the overlay once the grace period elapses.
use super::*;
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Overlay {
    pub position: u8,
    pub columns: u32,
    pub rows: u32,
}
fn visible(config: u8, [initial, changed, focused, now]: [f64; 4], duration: u64) -> bool {
    let mode = config >> 4;
    mode != 0
        && (mode == 2 || changed > initial)
        && changed - initial >= 0.5
        && changed - focused >= 0.5
        && now >= changed
        && (now - changed) * 1000. < duration as f64
}
impl Pane {
    pub fn resize_overlay(&self) -> Option<Overlay> {
        unsafe extern "C" {
            fn wb_resize_overlay(view: *mut c_void, times: *mut f64, duration: *mut u64) -> u8;
        }
        let mut times = [0.; 4];
        let mut duration = 0;
        let config =
            unsafe { wb_resize_overlay(self.terminal(), times.as_mut_ptr(), &mut duration) };
        if !visible(config, times, duration) {
            return None;
        }
        let [columns, rows, _, _] = self.metrics();
        (columns > 0 && rows > 0).then_some(Overlay {
            columns,
            rows,
            position: config & 15,
        })
    }
}
#[test]
fn ignores_initial_layout_recent_focus_and_expired_changes() {
    for mode in [0x10, 0x20] {
        assert!(!visible(mode, [1., 1.25, 0., 1.6], 750));
        assert!(!visible(mode, [1., 2., 1.8, 2.5], 750));
        assert!(!visible(mode, [1., 2., 2.1, 2.5], 750));
        assert!(visible(mode, [1., 2., 1.5, 2.749], 750));
        assert!(!visible(mode, [1., 2., 1.5, 2.75], 750));
        assert!(!visible(mode, [1., 2., 1.5, 2.], 0));
    }
    assert!(!visible(6, [1., 2., 1.5, 2.], 750));
}
