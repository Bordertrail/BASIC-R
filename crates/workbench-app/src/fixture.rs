//! Pointer input for isolated tests on the workbench’s own GPUI windows.
mod cli;
mod driver;
mod smoke;
use super::*;
pub(crate) use driver::Scenario;
use std::cell::RefCell;

// Export only to the harness's temporary directory, never to the project or the log.
pub(crate) fn snapshot_ax(w: &Window, scenario: &str, step: u32) -> bool {
    use std::io::Write;
    let Some(output) = std::env::var_os("WB_FIXTURE_AX_PATH") else {
        return true;
    };
    if std::env::var_os("WB_AX_CHECK").is_none() {
        return true;
    }
    let Some(tree) = w.debug_a11y_tree_json() else {
        return false;
    };
    let path = std::path::PathBuf::from(output).join(format!("ax-{scenario}-{step}.json"));
    std::fs::File::create_new(path)
        .unwrap()
        .write_all(tree.as_bytes())
        .unwrap();
    true
}

// Measure the current frame in the requested GPUI window. A name is only
// meaningful during one synchronous draw. Missing and duplicate controls fail.
struct Target {
    window: WindowId,
    name: &'static str,
    row: Option<usize>,
    bounds: Option<Bounds<Pixels>>,
}
thread_local! {
    static TARGET: RefCell<Option<Target>> = const { RefCell::new(None) };
}

pub(super) fn measure(name: &'static str, frames: &[Bounds<Pixels>], w: &Window) {
    measure_row(name, None, frames, w)
}
pub(super) fn measure_row(
    name: &'static str,
    row: Option<usize>,
    frames: &[Bounds<Pixels>],
    w: &Window,
) {
    TARGET.with_borrow_mut(|slot| {
        let Some(target) = slot else { return };
        if target.name != name
            || target.row != row
            || target.window != w.window_handle().window_id()
        {
            return;
        }
        let bounds = frames
            .iter()
            .find(|b| b.size.width > px(0.) && b.size.height > px(0.))
            .unwrap_or_else(|| panic!("Control has no visible children: {name}"));
        if let Some(previous) = target.bounds {
            assert_eq!(previous, *bounds, "Ambiguous control: {name}");
        }
        target.bounds = Some(*bounds);
    });
}

pub(crate) fn control(name: &'static str, w: &mut Window, cx: &mut App) {
    control_at(name, None, w, cx);
}
pub(crate) fn control_at(name: &'static str, row: Option<usize>, w: &mut Window, cx: &mut App) {
    repeated_clicks(name, row, 1, w, cx);
}

pub(crate) fn repeated_clicks(
    name: &'static str,
    row: Option<usize>,
    times: usize,
    w: &mut Window,
    cx: &mut App,
) {
    control_gesture(name, row, times, None, w, cx);
}

pub(crate) fn control_gesture(
    name: &'static str,
    row: Option<usize>,
    times: usize,
    end: Option<Point<Pixels>>,
    w: &mut Window,
    cx: &mut App,
) {
    w.defer(cx, move |w, cx| {
        let window = w.window_handle().window_id();
        assert!(
            TARGET
                .replace(Some(Target {
                    window,
                    name,
                    row,
                    bounds: None
                }))
                .is_none()
        );
        w.refresh();
        w.draw(cx).clear(cx);
        let bounds = TARGET
            .take()
            .and_then(|t| t.bounds)
            .unwrap_or_else(|| panic!("Missing control {name} row={row:?} on current window"));
        let center = bounds.center();
        assert!(
            Bounds::new(point(px(0.), px(0.)), w.viewport_size()).contains(&center),
            "Control outside window: {name} at {bounds:?}"
        );
        eprintln!("Pointer control={name} window={window:?} at={center:?} row={row:?}");
        // Use the same screen position on the subsequent frame even when
        // the first click disabled the action and removed its hit target.
        for count in 1..=times {
            pointer_path(center, end.unwrap_or(center), count, end.is_some(), w, cx);
        }
        if times > 1 {
            eprintln!("Pointer repeated={name} times={times}");
        }
    });
}

pub(crate) fn click(position: Point<Pixels>, count: usize, w: &mut Window, cx: &mut App) {
    gesture(position, position, count, w, cx);
}

pub(crate) fn gesture(
    position: Point<Pixels>,
    end: Point<Pixels>,
    count: usize,
    w: &mut Window,
    cx: &mut App,
) {
    pointer_path(position, end, count, false, w, cx)
}
fn pointer_path(
    position: Point<Pixels>,
    end: Point<Pixels>,
    count: usize,
    platform_drag: bool,
    w: &mut Window,
    cx: &mut App,
) {
    w.defer(cx, move |w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                click_count: count,
                position,
                ..Default::default()
            }),
            cx,
        );
        // Initiate the drag while still over its handle, then move across
        // the native terminal and release on the next rendered frame.
        if platform_drag {
            w.draw(cx).clear(cx);
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: position + point(px(7.), px(-4.)),
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            assert!(cx.has_active_drag(), "Control did not initiate a drag");
        }
        if end != position {
            w.draw(cx).clear(cx);
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
        }
        if platform_drag {
            w.draw(cx).clear(cx);
            assert!(cx.has_active_drag(), "Drag ended before release");
        }
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                click_count: count,
                position: end,
                ..Default::default()
            }),
            cx,
        );
    });
}
