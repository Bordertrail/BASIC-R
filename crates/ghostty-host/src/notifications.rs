//! Per-surface delivery. A notification may request navigation, never input.
use super::*;
#[unsafe(no_mangle)]
extern "C" fn wb_finish_actions(
    mode: u8,
    focused: bool,
    duration_ns: u64,
    threshold_ms: u64,
    actions: u32,
) -> u32 {
    let enabled = match mode {
        2 => true,
        1 => !focused,
        _ => false,
    };
    if enabled && duration_ns / 1_000_000 >= threshold_ms {
        actions & 3
    } else {
        0
    }
}
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Bell(pub u8);
impl Bell {
    pub fn title(self) -> bool {
        self.0 & 8 != 0
    }
    pub fn border(self) -> bool {
        self.0 & 16 != 0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    Notification,
    Highlight,
}
impl Pane {
    #[cfg(debug_assertions)]
    pub fn fixture_present(&self, highlight: bool) -> bool {
        unsafe extern "C" {
            fn wb_fixture_present(view: *mut c_void, highlight: bool) -> bool;
        }
        unsafe { wb_fixture_present(self.terminal(), highlight) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_ring(&self, on: bool) -> bool {
        unsafe extern "C" {
            fn wb_fixture_ring(view: *mut c_void, on: bool) -> bool;
        }
        unsafe { wb_fixture_ring(self.terminal(), on) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_notice(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_notice(view: *mut c_void) -> bool;
        }
        unsafe { wb_fixture_notice(self.terminal()) }
    }
    pub fn bell(&self) -> Bell {
        unsafe extern "C" {
            fn wb_bell_flags(view: *mut c_void) -> u8;
        }
        Bell(unsafe { wb_bell_flags(self.terminal()) })
    }
    pub fn take_present(&self) -> Option<Presentation> {
        unsafe extern "C" {
            fn wb_take_present(view: *mut c_void) -> u8;
        }
        match unsafe { wb_take_present(self.terminal()) } {
            1 => Some(Presentation::Notification),
            2 => Some(Presentation::Highlight),
            _ => None,
        }
    }
    pub fn command_finished(&self) -> bool {
        unsafe extern "C" {
            fn wb_take_finished(view: *mut c_void) -> bool;
        }
        unsafe { wb_take_finished(self.terminal()) }
    }
}
#[test]
fn finish_is_scoped_and_measured_in_nanoseconds() {
    assert_eq!(wb_finish_actions(0, false, u64::MAX, 0, 3), 0);
    assert_eq!(wb_finish_actions(1, true, 5_000_000_000, 5000, 1), 0);
    assert_eq!(wb_finish_actions(1, false, 4_999_999_999, 5000, 3), 0);
    assert_eq!(wb_finish_actions(1, false, 5_000_000_000, 5000, 3), 3);
    assert_eq!(wb_finish_actions(2, true, 5_000_000_000, 5000, 2), 2);
    assert_eq!(wb_finish_actions(2, false, u64::MAX, u64::MAX, 3), 0);
    assert!(Bell(12).title() && !Bell(12).border());
}
