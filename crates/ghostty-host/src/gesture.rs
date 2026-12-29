//! Timestamps and key identity come from a window-local AppKit monitor.
#[derive(Default)]
#[repr(C)]
struct Shift {
    key: u16,
    pressed: f64,
    released: f64,
}
const RESET: i32 = 0;
const CAPTURE: i32 = 1;
const KEEP: i32 = 2;
const OPEN: i32 = 3;

impl Shift {
    fn event(&mut self, key: u16, down: bool, now: f64) -> i32 {
        if matches!(key, 56 | 60) {
            if down && self.key == 0 {
                self.key = key;
                self.pressed = now;
                if self.released != 0. && (0.0..=0.45).contains(&(now - self.released)) {
                    return KEEP;
                }
                self.released = 0.;
                return CAPTURE;
            }
            if !down && self.key == key && (0.0..=0.25).contains(&(now - self.pressed)) {
                self.key = 0;
                if self.released != 0. && (0.0..=0.55).contains(&(now - self.released)) {
                    *self = Self::default();
                    return OPEN;
                }
                self.released = now;
                return KEEP;
            }
        }
        *self = Self::default();
        RESET
    }
}

#[unsafe(no_mangle)]
extern "C" fn wb_shift_event(state: *mut Shift, key: u16, down: bool, now: f64) -> i32 {
    // WBQuery owns the zero-initialized, repr(C) state on the main thread.
    unsafe { (*state).event(key, down, now) }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_clean_taps_only() {
        let mut s = Shift::default();
        for (key, down, t, out) in [
            (56, true, 1., CAPTURE),
            (56, false, 1.1, KEEP),
            (60, true, 1.2, KEEP),
            (60, false, 1.3, OPEN),
            (56, true, 2., CAPTURE),
            (0, false, 2.1, RESET),
            (56, false, 2.2, RESET),
            (56, true, 3., CAPTURE),
            (56, false, 3.1, KEEP),
            (56, true, 3.7, CAPTURE),
            (56, false, 4., RESET),
            (56, true, 5., CAPTURE),
            (60, false, 5.1, RESET),
        ] {
            assert_eq!(s.event(key, down, t), out);
        }
    }
}
