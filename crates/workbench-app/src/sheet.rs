use super::*;
use ghostty_host::titles::{self, SheetAction};

pub(crate) fn popover_options(w: &Window, initial: Size<Pixels>, cx: &App) -> WindowOptions {
    let display_id = w.display(cx).map(|d| d.id());
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            initial,
        ))),
        display_id,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        titlebar: None,
        is_resizable: false,
        is_minimizable: false,
        is_movable: false,
        show: false,
        focus: false,
        ..Default::default()
    }
}

// AppKit rounds both edges of a frame outward. Rounding the origin first
// prevents a one-point size drift on displays with an odd usable height.
pub(super) fn centered(dimensions: Size<Pixels>, cx: &App) -> Bounds<Pixels> {
    let mut bounds = Bounds::centered(None, dimensions, cx);
    bounds.origin = point(bounds.origin.x.round(), bounds.origin.y.round());
    bounds
}

pub(super) fn fit(
    ideal: Size<Pixels>,
    minimum: Size<Pixels>,
    available: Option<Size<Pixels>>,
) -> Size<Pixels> {
    available.map_or(ideal, |area| {
        size(
            (area.width - px(32.))
                .floor()
                .clamp(minimum.width, ideal.width),
            (area.height - px(80.))
                .floor()
                .clamp(minimum.height, ideal.height),
        )
    })
}

// AppKit can hide an attached sheet when its parent is removed without
// consulting shouldClose. Its GPUI handle still counts as an open window.
// Observe only the owning GPUI window and unsubscribe with the child entity.
pub(crate) fn bind_to_parent<T: Render>(
    owner: AnyWindowHandle,
    parent: isize,
    child: &mut Window,
    cx: &mut Context<T>,
) {
    child.on_window_should_close(cx, |_, _| false);
    let handle = child.window_handle().downcast::<T>().unwrap();
    #[cfg(debug_assertions)]
    crate::git::parents::watch(handle, owner, parent, cx);
    let subscription = cx.on_window_closed(move |cx, closed| {
        if closed == owner.window_id() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, w, cx| {
                    if titles::config_sheet(w, parent, SheetAction::Finished) {
                        if !titles::close_host_window(w) {
                            w.remove_window();
                        }
                    } else {
                        dismiss(parent, w, cx);
                    }
                });
            });
        }
    });
    cx.on_release(move |_, _| drop(subscription)).detach();
}

// AppKit must resign the native field and deliver any queued key changes
// before GPUI drops this window. Keep the handle alive through endSheet.
pub(super) fn dismiss<T: 'static>(parent: isize, w: &mut Window, cx: &mut Context<T>) {
    titles::config_sheet(w, parent, SheetAction::End);
    let handle = w.window_handle().downcast::<T>().unwrap();
    cx.spawn(async move |_, cx| {
        for n in 0..90 {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            if cx.update(|cx| {
                handle
                    .update(cx, |_, w, _| {
                        if n == 89 || titles::config_sheet(w, parent, SheetAction::Finished) {
                            if !titles::close_host_window(w) {
                                w.remove_window();
                            }
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(true)
            }) {
                break;
            }
        }
    })
    .detach();
}

// GPUI tracks the most recent window to draw an entity. That can be a sheet
// which has since closed, especially when the parent is occluded. Use the
// window captured by spawn_in and retain only a weak reference to the owner.
pub(super) fn update_origin<T: 'static>(
    owner: &WeakEntity<T>,
    cx: &mut AsyncWindowContext,
    apply: impl FnOnce(&mut T, &mut Window, &mut Context<T>),
) {
    let _ = cx.update(|w, cx| {
        let _ = owner.update(cx, |state, cx| apply(state, w, cx));
    });
}
