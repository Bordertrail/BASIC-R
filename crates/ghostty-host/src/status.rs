use super::*;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Status {
    pub unhealthy: bool,
    pub exit: Option<Exit>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exit {
    pub early_ms: Option<u64>,
    pub error: bool,
    pub cell_height: u32,
}
impl Exit {
    fn decode([elapsed, code, threshold, cell]: [u64; 4]) -> Option<Self> {
        (elapsed > 0).then_some(Self {
            early_ms: (elapsed <= threshold).then_some(elapsed),
            error: code != 0 || elapsed <= threshold,
            cell_height: cell as u32,
        })
    }
}
/// Match the system duration formatter used in the process exit banner.
pub fn exit_duration(ms: u64) -> String {
    unsafe extern "C" {
        fn wb_exit_duration(
            ms: u64,
            natural: bool,
            output: *mut c_void,
            receive: extern "C" fn(*mut c_void, *const u8, usize),
        );
    }
    let mut text = None;
    unsafe { wb_exit_duration(ms, ms > 1000, utf8_output(&mut text), receive_utf8) }
    text.unwrap_or_else(|| format!("{ms} ms"))
}

#[test]
fn early_exit_uses_provided_units_through_one_second() {
    let normal = |ms| {
        exit_duration(ms)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(normal(25), "25 ms");
    assert_eq!(normal(1000), "1,000 ms");
    let seconds = normal(1500);
    assert!(
        seconds.starts_with("1.5 ") && !seconds.contains("ms"),
        "{seconds}"
    );
}

impl Pane {
    pub fn overlay_colors(&self) -> [u32; 3] {
        unsafe extern "C" {
            fn wb_overlay_colors(ptr: *mut c_void, out: *mut u32);
        }
        let mut colors = [0; 3];
        unsafe { wb_overlay_colors(self.terminal(), colors.as_mut_ptr()) }
        colors
    }
    pub fn mark_service(&self) {
        unsafe extern "C" {
            fn wb_mark_service(view: *mut c_void);
        }
        unsafe { wb_mark_service(self.terminal()) }
    }
    pub fn status(&self) -> Status {
        unsafe extern "C" {
            fn wb_terminal_status(view: *mut c_void, values: *mut u64) -> bool;
        }
        let mut values = [0; 4];
        let unhealthy = unsafe { wb_terminal_status(self.terminal(), values.as_mut_ptr()) };
        Status {
            unhealthy,
            exit: Exit::decode(values),
        }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_unhealthy(&self, unhealthy: bool) -> bool {
        unsafe extern "C" {
            fn wb_fixture_unhealthy(view: *mut c_void, unhealthy: bool) -> bool;
        }
        self.smoke && unsafe { wb_fixture_unhealthy(self.terminal(), unhealthy) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_export(&self) -> bool {
        unsafe extern "C" {
            fn wb_test_export(view: *mut c_void) -> bool;
        }
        self.smoke && unsafe { wb_test_export(self.terminal()) }
    }
}
#[test]
fn exit_message_runtime_and_status() {
    assert!(Exit::decode([0, 1, 250, 10]).is_none());
    let early = Exit::decode([250, 0, 250, 15]).unwrap();
    assert!(early.error && early.early_ms == Some(250));
    assert!(!Exit::decode([251, 0, 250, 15]).unwrap().error);
    let failed = Exit::decode([300, 127, 250, 15]).unwrap();
    assert!(failed.error && failed.early_ms.is_none());
}

#[derive(Clone, Copy, Debug)]
pub struct SplitColors {
    pub divider: u32,
    pub fill: u32,
    pub opacity: f32,
}
fn divider(bg: u32) -> u32 {
    let [_, r, g, b] = bg.to_be_bytes();
    let luma = 299 * r as u32 + 587 * g as u32 + 114 * b as u32;
    let factor = if luma > 127500 { 92 } else { 60 };
    let darken = |v: u8| ((v as u32 * factor + 50) / 100) as u8;
    u32::from_be_bytes([0, darken(r), darken(g), darken(b)])
}
pub fn split_colors() -> SplitColors {
    unsafe extern "C" {
        fn wb_split_colors(colors: *mut u32) -> f64;
    }
    let mut colors = [0; 3];
    let opacity = unsafe { wb_split_colors(colors.as_mut_ptr()) };
    let [bg, line, fill] = colors;
    SplitColors {
        divider: if line == u32::MAX { divider(bg) } else { line },
        fill,
        opacity: (1. - opacity).clamp(0., 1.) as f32,
    }
}
impl Pane {
    pub fn surface_background(&self) -> u32 {
        unsafe extern "C" {
            fn wb_surface_bg(view: *mut c_void) -> u32;
        }
        unsafe { wb_surface_bg(self.terminal()) }
    }
}
#[test]
fn split_separator_uses_background_luminance() {
    assert_eq!(divider(0xffffff), 0xebebeb);
    assert_eq!(divider(0x646464), 0x3c3c3c);
    assert_eq!(divider(0xff0000), 0x990000);
    assert_eq!(divider(0x00ff00), 0x00eb00);
}
impl Pane {
    pub fn set_parked(&self, parked: bool) {
        unsafe extern "C" {
            fn wb_park_terminal(view: *mut c_void, parked: bool);
        }
        unsafe { wb_park_terminal(self.terminal(), parked) }
    }
    pub fn grab_handle(&self, split: bool) -> Option<bool> {
        unsafe extern "C" {
            fn wb_grab_handle(view: *mut c_void, split: bool) -> u8;
        }
        match unsafe { wb_grab_handle(self.terminal(), split) } {
            0 => None,
            1 => Some(false),
            _ => Some(true),
        }
    }
}
pub fn undo_timeout_ms() -> u64 {
    unsafe extern "C" {
        fn wb_undo_timeout() -> u64;
    }
    unsafe { wb_undo_timeout() }
}
