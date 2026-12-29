//! OSC 9;4 state is local to a surface. Keep the timestamp on receipt so
//! hiding a tab does not extend the indicator's lifetime.
use super::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum State {
    Normal,
    Error,
    Indeterminate,
    Paused,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub state: State,
    pub percent: Option<u8>,
    at: Instant,
}
impl Progress {
    fn decode(state: u8, percent: i8, at: Instant) -> Option<Self> {
        let state = match state {
            1 => State::Normal,
            2 => State::Error,
            3 => State::Indeterminate,
            4 => State::Paused,
            _ => return None,
        };
        let percent = match percent {
            0..=100 => Some(percent as u8),
            _ if state == State::Paused => Some(100),
            _ => None,
        };
        Some(Self { state, percent, at })
    }
    fn live(self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) < Duration::from_secs(15)
    }
}
thread_local! {static REPORTS:RefCell<HashMap<usize,Progress>>=RefCell::new(HashMap::new());}
#[unsafe(no_mangle)]
extern "C" fn wb_progress(view: *mut c_void, state: u8, percent: i8) {
    REPORTS.with_borrow_mut(|reports| {
        let id = view as usize;
        match Progress::decode(state, percent, Instant::now()) {
            Some(report) => {
                reports.insert(id, report);
            }
            None => {
                reports.remove(&id);
            }
        }
    })
}
fn current(view: *mut c_void) -> Option<Progress> {
    REPORTS.with_borrow(|reports| {
        reports
            .get(&(view as usize))
            .copied()
            .filter(|p| p.live(Instant::now()))
    })
}
#[unsafe(no_mangle)]
extern "C" fn wb_ax_progress(view: *mut c_void) -> u16 {
    let Some(report) = current(view) else {
        return 0;
    };
    let state = match report.state {
        State::Normal => 1,
        State::Error => 2,
        State::Indeterminate => 3,
        State::Paused => 4,
    };
    (state << 8) | u16::from(report.percent.unwrap_or(255))
}
impl Pane {
    pub fn progress(&self) -> Option<Progress> {
        current(self.terminal())
    }
}
#[test]
fn progress_expiry_and_unspecified_values() {
    let at = Instant::now();
    let p = Progress::decode(4, -1, at).unwrap();
    assert_eq!(p.percent, Some(100));
    assert!(p.live(at + Duration::from_millis(14999)));
    assert!(!p.live(at + Duration::from_secs(15)));
    assert_eq!(Progress::decode(4, 0, at).unwrap().percent, Some(0));
    assert_eq!(Progress::decode(2, -1, at).unwrap().percent, None);
    assert_eq!(Progress::decode(3, -1, at).unwrap().percent, None);
    assert_eq!(Progress::decode(0, 90, at), None);
}
#[cfg(debug_assertions)]
impl Pane {
    pub fn fixture_sample(&self, step: u32, action: &str) -> Option<[u64; 12]> {
        unsafe extern "C" {
            fn wb_runtime_sample(
                ptr: *mut c_void,
                step: u32,
                action: *const std::ffi::c_char,
                data: *mut u64,
            ) -> bool;
        }
        let mut data = [0; 12];
        let action = std::ffi::CString::new(action).ok()?;
        (self.smoke
            && unsafe {
                wb_runtime_sample(self.terminal(), step, action.as_ptr(), data.as_mut_ptr())
            })
        .then_some(data)
    }
    pub fn fixture_colors<const N: usize>(&self, colors: [u32; N]) -> Option<[u32; N]> {
        unsafe extern "C" {
            fn wb_fixture_colors(
                ptr: *mut c_void,
                colors: *const u32,
                counts: *mut u32,
                n: usize,
            ) -> bool;
        }
        let mut counts = [0; N];
        (self.smoke
            && unsafe {
                wb_fixture_colors(self.terminal(), colors.as_ptr(), counts.as_mut_ptr(), N)
            })
        .then_some(counts)
    }
    pub fn fixture_history_state(&self) -> Option<(u64, u64, bool)> {
        unsafe extern "C" {
            fn wb_fixture_history_state(ptr: *mut c_void, values: *mut u64) -> bool;
        }
        let mut values = [0; 3];
        (self.smoke && unsafe { wb_fixture_history_state(self.terminal(), values.as_mut_ptr()) })
            .then_some((values[0], values[1], values[2] != 0))
    }
    pub fn fixture_accessible(&self, stage: u32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_accessible(view: *mut c_void, stage: u32) -> bool;
        }
        self.smoke && unsafe { wb_fixture_accessible(self.terminal(), stage) }
    }
}
