//! Creation-only window settings and live title typography for ordinary terminals.
use super::{CStr, CString, Pane, TRANSPARENCY, Window, c_char, c_void, host};
use workbench_services::appearance::Choice;

#[repr(u8)]
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Style {
    Native,
    Transparent,
    Tabs,
    Hidden,
    Borderless,
}
impl Style {
    fn parse(decoration: &[u8], titlebar: &[u8]) -> Self {
        if decoration == b"none" {
            return Self::Borderless;
        }
        match titlebar {
            b"native" => Self::Native,
            b"tabs" => Self::Tabs,
            b"hidden" => Self::Hidden,
            _ => Self::Transparent,
        }
    }
    fn accepts_tabs(self) -> bool {
        !matches!(self, Self::Borderless | Self::Hidden)
    }
}

/// Screen geometry is in AppKit points and may have a negative global origin.
fn origin([x, y]: [i16; 2], [left, bottom, width, height]: [f64; 4], [w, h]: [f64; 2]) -> [f64; 2] {
    [
        (left + f64::from(x)).max(left).min(left + width - w),
        (bottom + height - f64::from(y) - h)
            .max(bottom)
            .min(bottom + height - h),
    ]
}

/// AppKit points use a bottom-left origin. On a display change BASIC
/// preserves deliberate off-screen placement separately for each axis.
fn fit_changed_screen(frame: &mut [f64; 4], screen: [f64; 4], previous_offset: [f64; 2]) {
    if screen[2] <= 0. || screen[3] <= 0. || !screen.iter().all(|n| n.is_finite()) {
        return;
    }
    for axis in 0..2 {
        frame[axis + 2] = frame[axis + 2].min(screen[axis + 2]);
        if previous_offset[axis] >= 0. {
            frame[axis] = frame[axis].max(screen[axis]);
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn wb_display_change(
    frame: *mut [f64; 4],
    screen: *const [f64; 4],
    offset: *const [f64; 2],
) {
    // The display observer supplies three separate stack arrays for this call.
    unsafe { fit_changed_screen(&mut *frame, *screen, *offset) }
}

/// A new standalone terminal inherits the last ordinary frame. Coordinate
/// and size overrides are independent. Never use a stale display's bounds.
#[repr(C)]
struct Placement {
    screen: [f64; 4],
    frame: [f64; 4],
    minimum: [f64; 2],
    saved: [f64; 4],
}

impl Placement {
    fn apply(&mut self, fixed: Option<[i16; 2]>, inherit_size: bool) {
        let [left, bottom, width, height] = self.screen;
        let [mut x, mut y, mut w, mut h] = self.frame;
        let [previous_x, previous_y, previous_w, previous_h] = self.saved;
        if inherit_size
            && previous_w.is_finite()
            && previous_h.is_finite()
            && previous_w > 0.
            && previous_h > 0.
        {
            w = previous_w.max(self.minimum[0]).min(width);
            h = previous_h.max(self.minimum[1]).min(height);
        }
        if let Some(offset) = fixed {
            [x, y] = origin(offset, self.screen, [w, h]);
        } else if previous_x.is_finite() && previous_y.is_finite() {
            x = previous_x.min(left + width - w).max(left);
            y = previous_y.min(bottom + height - h).max(bottom);
        }
        self.frame = [x, y, w, h];
    }
}

unsafe extern "C" {
    fn wb_pref_read(
        decoration: *mut *const c_char,
        titlebar: *mut *const c_char,
        position: *mut i16,
    ) -> u8;
    fn wb_pref_prepare(
        ptr: *mut c_void,
        style: u8,
        fixed: bool,
        x: i16,
        y: i16,
        parent: isize,
    ) -> bool;
    fn wb_pref_place(
        ptr: *mut c_void,
        compute: unsafe extern "C" fn(i16, i16, bool, bool, *mut Placement),
    );
    fn wb_pref_sync(
        ptr: *mut c_void,
        focused: *mut c_void,
        first: *mut c_void,
        revision: u64,
        family: *const c_char,
        size: u8,
    );
    fn wb_pref_family(revision: u64) -> *const c_char;
}

fn coordinates(mask: u8, pair: [i16; 2]) -> Option<[i16; 2]> {
    (mask == 3).then_some(pair)
}

fn configured() -> (Style, Option<[i16; 2]>) {
    let mut decoration = std::ptr::null();
    let mut titlebar = std::ptr::null();
    let mut pos = [0; 2];
    // Zig owns the enum tag strings for the duration of this main-thread call.
    let mask = unsafe { wb_pref_read(&mut decoration, &mut titlebar, pos.as_mut_ptr()) };
    let style = unsafe {
        Style::parse(
            CStr::from_ptr(decoration).to_bytes(),
            CStr::from_ptr(titlebar).to_bytes(),
        )
    };
    (style, coordinates(mask, pos))
}

pub fn decorations_enabled() -> bool {
    configured().0 != Style::Borderless
}

/// Called from ordinary::open before tabbing. Quick terminals use a separate
/// creation path. A hidden bar opens another standalone terminal on Cmd-T.
pub fn prepare(w: &Window, parent: Option<isize>) -> Option<isize> {
    let ptr = host(w)?;
    let (style, position) = configured();
    let pos = position.unwrap_or_default();
    let allowed = unsafe {
        wb_pref_prepare(
            ptr,
            style as u8,
            position.is_some(),
            pos[0],
            pos[1],
            parent.unwrap_or(0),
        )
    };
    parent.filter(|_| allowed && style.accepts_tabs())
}

unsafe extern "C" fn compute(
    x: i16,
    y: i16,
    fixed: bool,
    inherit_size: bool,
    values: *mut Placement,
) {
    // AppKit supplies a stack-owned Placement for this synchronous callback.
    unsafe { &mut *values }.apply(fixed.then_some([x, y]), inherit_size);
}

/// Queue after default size and before fullscreen. Session restoration, native
/// tab joins and a dragged-out split each supply their own frame.
pub fn place(w: &Window) {
    if let Some(ptr) = host(w) {
        unsafe { wb_pref_place(ptr, compute) }
    }
}

pub fn sync(w: &Window, focused: &Pane, first: &Pane, choice: &Choice) {
    let Some(ptr) = host(w) else { return };
    let revision = TRANSPARENCY.with(|v| v.get().revision);
    let family = choice
        .family
        .as_deref()
        .and_then(|name| CString::new(name).ok());
    unsafe {
        wb_pref_sync(
            ptr,
            focused.terminal(),
            first.terminal(),
            revision,
            family
                .as_ref()
                .map_or(std::ptr::null(), |name| name.as_ptr()),
            choice.size.unwrap_or(0),
        )
    }
}

/// The project strip is rendered by GPUI. A specific project tab font takes
/// precedence over Ghostty's configured window title font.
pub fn fallback_family(w: &Window, choice: &Choice) -> Option<String> {
    if choice.family.is_some() {
        return None;
    }
    host(w)?;
    let name = unsafe { wb_pref_family(TRANSPARENCY.with(|v| v.get().revision)) };
    (!name.is_null()).then(|| {
        unsafe { CStr::from_ptr(name) }
            .to_string_lossy()
            .into_owned()
    })
}

#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug)]
pub enum Probe {
    Native,
    Override,
    Cleared,
    Transparent,
    Glass,
    Hidden,
    Cascade,
    Borderless,
    Tabs,
    Grouped,
}

#[cfg(debug_assertions)]
pub fn test_window(w: &Window, pane: &Pane, check: Probe) -> bool {
    unsafe extern "C" {
        fn wb_pref_test_window(
            ptr: *mut c_void,
            pane: *mut c_void,
            style: u8,
            fixed: bool,
            x: i16,
            y: i16,
            family: *const c_char,
            size: u8,
            grouped: bool,
            glass: bool,
            cascade: bool,
        ) -> bool;
    }
    let original = Some([74, 55]);
    let (style, position, font, size) = match check {
        Probe::Native => (Style::Native, original, Some(c"Menlo"), 0),
        Probe::Override => (Style::Native, original, Some(c"Helvetica"), 18),
        Probe::Cleared => (Style::Native, original, None, 0),
        Probe::Transparent | Probe::Glass => {
            (Style::Transparent, Some([i16::MAX, i16::MIN]), None, 0)
        }
        Probe::Hidden | Probe::Cascade => (Style::Hidden, None, None, 0),
        Probe::Borderless => (Style::Borderless, None, None, 0),
        Probe::Tabs | Probe::Grouped => (Style::Tabs, None, Some(c"Menlo"), 0),
    };
    let [x, y] = position.unwrap_or_default();
    host(w).is_some_and(|ptr| unsafe {
        wb_pref_test_window(
            ptr,
            pane.terminal(),
            style as u8,
            position.is_some(),
            x,
            y,
            font.map_or(std::ptr::null(), CStr::as_ptr),
            size,
            matches!(check, Probe::Grouped),
            matches!(check, Probe::Glass),
            matches!(check, Probe::Cascade),
        )
    })
}

#[cfg(debug_assertions)]
pub fn dismiss_disabled_tabs_alert(w: &Window) -> bool {
    unsafe extern "C" {
        fn wb_pref_test_alert(ptr: *mut c_void) -> bool;
    }
    host(w).is_some_and(|ptr| unsafe { wb_pref_test_alert(ptr) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(debug_assertions)]
    fn zig_reads_native_window_options_without_starting_appkit() -> std::io::Result<()> {
        const CHILD: &str = "WB_PREF_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            unsafe extern "C" {
                fn wb_pref_config_test(path: *const c_char) -> bool;
            }
            let path = std::env::current_dir()?.join("test.conf");
            let path = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
            assert!(unsafe { wb_pref_config_test(path.as_ptr()) });
            return Ok(());
        }
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        std::fs::write(
            root.join("test.conf"),
            "window-decoration = false\nmacos-titlebar-style = tabs\nwindow-position-x = -128\nwindow-position-y = 0\nwindow-title-font-family = Menlo\n",
        )?;
        let output = std::process::Command::new(std::env::current_exe()?)
            .env_clear()
            .env("HOME", &root)
            .env("TMPDIR", &root)
            .env("XDG_CONFIG_HOME", &root)
            .env("PATH", "/usr/bin:/bin")
            .env(CHILD, "1")
            .current_dir(root)
            .arg("--exact")
            .arg(
                concat!(
                    module_path!(),
                    "::zig_reads_native_window_options_without_starting_appkit"
                )
                .split_once("::")
                .unwrap()
                .1,
            )
            .output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }

    #[test]
    fn decoration_precedence_and_hidden_tab_policy() {
        for decoration in [b"auto".as_slice(), b"client", b"server", b""] {
            for (name, expected) in [
                (b"native".as_slice(), Style::Native),
                (b"tabs", Style::Tabs),
                (b"hidden", Style::Hidden),
                (b"transparent", Style::Transparent),
                (b"", Style::Transparent),
            ] {
                let style = Style::parse(decoration, name);
                assert_eq!(style, expected);
                assert_eq!(style.accepts_tabs(), expected != Style::Hidden);
                let undecorated = Style::parse(b"none", name);
                assert_eq!(undecorated, Style::Borderless);
                assert!(!undecorated.accepts_tabs());
            }
        }
    }

    #[test]
    fn only_complete_position_overrides_normal_placement() {
        for mask in 0..=2 {
            assert_eq!(coordinates(mask, [0, 0]), None);
        }
        assert_eq!(coordinates(3, [0, 0]), Some([0, 0]));
        assert_eq!(coordinates(3, [-215, 133]), Some([-215, 133]));
    }

    #[test]
    fn upper_left_visible_offsets_clamp_on_each_display() {
        let screen = [-1920., -126., 1920., 1002.];
        assert_eq!(origin([120, 60], screen, [840., 530.]), [-1800., 286.]);
        assert_eq!(
            origin([i16::MIN, i16::MIN], screen, [840., 530.]),
            [-1920., 346.]
        );
        assert_eq!(
            origin([i16::MAX, i16::MAX], screen, [840., 530.]),
            [-840., -126.]
        );
        assert_eq!(origin([60, 50], screen, [1920., 1002.]), [-1920., -126.]);
        assert_eq!(
            origin([5, 10], [30., 40., 400., 200.], [600., 300.]),
            [-170., -60.]
        );
    }

    #[test]
    fn display_shrink_preserves_only_deliberate_offscreen_edges() {
        let screen = [-1280., 40., 1280., 744.];
        for (previous, expected) in [
            ([10., 35.], [-1280., 40.]),
            ([-0.5, 35.], [-1580., 40.]),
            ([0., -12.], [-1280., -100.]),
            ([-14., -12.], [-1580., -100.]),
        ] {
            let mut frame = [-1580., -100., 1800., 1020.];
            wb_display_change(&mut frame, &screen, &previous);
            assert_eq!(frame, [expected[0], expected[1], 1280., 744.]);
        }
        let mut normal = [-900., 90., 600., 400.];
        fit_changed_screen(&mut normal, screen, [0., 0.]);
        fit_changed_screen(&mut normal, [0.; 4], [0., 0.]);
        assert_eq!(normal, [-900., 90., 600., 400.]);
    }

    #[test]
    fn recorded_geometry_does_not_override_explicit_config() {
        let mut p = Placement {
            screen: [42., 60., 1000., 760.],
            frame: [160., 128., 812., 553.],
            minimum: [220., 120.],
            saved: [72., 114., 600., 340.],
        };
        unsafe { compute(150, 100, true, false, &mut p) }
        assert_eq!(p.frame, [192., 167., 812., 553.]);
        p.apply(None, false);
        assert_eq!(p.frame, [72., 114., 812., 553.]);
        p.apply(Some([150, 100]), true);
        assert_eq!(p.frame, [192., 380., 600., 340.]);
        p.apply(None, true);
        assert_eq!(p.frame, p.saved);
        p.saved = [f64::NAN, 112., 0., -1.];
        p.apply(None, true);
        assert_eq!(p.frame, [72., 114., 600., 340.]);
        p.saved = [-1920., 1200., 2560., 90.];
        p.apply(None, true);
        assert_eq!(p.frame, [42., 700., 1000., 120.]);
    }
}
