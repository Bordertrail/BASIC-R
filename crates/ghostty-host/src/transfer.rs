use super::*;
use gpui::{Pixels, Point, point, px};
unsafe extern "C" {
    fn wb_split_drag_image(view: *mut c_void) -> *mut c_void;
    fn wb_split_drag_move(image: *mut c_void, host: *mut c_void, x: f64, y: f64);
    fn wb_split_drag_end(image: *mut c_void);
    fn wb_detached_terminal(ptr: *mut c_void) -> bool;
    fn wb_split_destination(ptr: *mut c_void, x: *mut f64, y: *mut f64) -> isize;
    fn wb_position_split(ptr: *mut c_void, x: f64, y: f64);
}
pub fn destination(w: &Window, pos: Point<Pixels>) -> Option<(isize, Point<Pixels>)> {
    let mut x = f32::from(pos.x) as f64;
    let mut y = f32::from(pos.y) as f64;
    let number = unsafe { wb_split_destination(titles::host(w)?, &mut x, &mut y) };
    (number >= 0).then(|| (number, point(px(x as f32), px(y as f32))))
}
pub fn position(w: &Window, pos: Point<Pixels>) {
    if let Some(host) = titles::host(w) {
        unsafe { wb_position_split(host, f32::from(pos.x) as f64, f32::from(pos.y) as f64) }
    }
}

/// One immutable, terminal-only preview. The panel never takes keyboard
/// focus or participates in hit testing, and owns no PTY or live surface.
pub struct DragImage(Option<std::ptr::NonNull<c_void>>);
impl DragImage {
    pub fn new(pane: &Pane) -> Self {
        Self(std::ptr::NonNull::new(unsafe {
            wb_split_drag_image(pane.terminal())
        }))
    }
    pub fn move_to(&self, w: &Window, pos: Point<Pixels>) {
        if let (Some(image), Some(host)) = (self.0, titles::host(w)) {
            unsafe {
                wb_split_drag_move(
                    image.as_ptr(),
                    host,
                    f32::from(pos.x) as f64,
                    f32::from(pos.y) as f64,
                )
            }
        }
    }
}
impl Drop for DragImage {
    fn drop(&mut self) {
        if let Some(image) = self.0 {
            unsafe { wb_split_drag_end(image.as_ptr()) }
        }
    }
}

/// Unlike a GPUI focus handle this identity survives reattachment. A weak
/// reference cannot keep a closed terminal or replaced service alive.
pub struct ViewIdentity(std::rc::Weak<OwnedView>);
impl ViewIdentity {
    pub fn matches(&self, pane: &Pane) -> bool {
        self.0.ptr_eq(&Rc::downgrade(&pane.owner))
    }
}

// Keep the surface, its PTY and runtime alive while old frame handles drain.
pub struct Transfer {
    owner: Rc<OwnedView>,
    titles: titles::Titles,
    smoke: bool,
    runtime: Rc<Runtime>,
    attached: std::cell::Cell<bool>,
}
impl Pane {
    pub fn view_identity(&self) -> ViewIdentity {
        ViewIdentity(Rc::downgrade(&self.owner))
    }
    /// Keep the live surface, but never its GPUI attachment. For a closed
    /// window GPUI drops the attachment itself during window teardown.
    pub fn retain_terminal(&self) -> Option<Rc<Transfer>> {
        if self.kind != Kind::Terminal {
            return None;
        }
        self.retain_surface()
    }
    pub fn can_retain_launch(&self) -> bool {
        matches!(self.kind, Kind::Terminal | Kind::ProjectShell | Kind::Codex)
            && !self.close_requested()
            && self.inspector.borrow().is_none()
    }
    /// Only for the original project window's New Window history. A moved
    /// surface is reattached as an ordinary terminal without a Codex target.
    pub fn retain_launch_surface(&self) -> Option<Rc<Transfer>> {
        if !self.can_retain_launch() {
            return None;
        }
        self.retain_surface()
    }
    fn retain_surface(&self) -> Option<Rc<Transfer>> {
        if self.close_requested() {
            return None;
        }
        Some(Rc::new(Transfer {
            owner: self.owner.clone(),
            titles: self.titles.clone(),
            smoke: self.smoke,
            runtime: self._runtime.clone(),
            attached: Default::default(),
        }))
    }
    pub fn can_move_group(&self) -> bool {
        matches!(self.kind, Kind::Terminal | Kind::Service) && self.inspector.borrow().is_none()
    }
    pub fn ready_for_window_move(&self) -> bool {
        self.can_move_group() && self.native_detached()
    }
    pub fn native_detached(&self) -> bool {
        // The bridge checks the NSView's window and parent, including for
        // the native find field that travels with a terminal.
        unsafe { wb_detached_terminal(self.owner.0.as_ptr()) }
    }
    /// Rebind all the native handles or none. A failed destination must
    /// leave the complete tree available to the source window.
    pub fn attach_group(panes: &mut [&mut Pane], w: &mut Window, cx: &mut App) -> bool {
        if !panes.iter().all(|p| p.ready_for_window_move()) {
            return false;
        }
        let mut views = Vec::with_capacity(panes.len());
        for p in panes.iter() {
            // SAFETY: these unique views are retained, detached and have
            // no inspector. No other window can mount them in this call.
            let Ok(view) = (unsafe { NativeView::new(p.owner.0, w, cx) }) else {
                return false;
            };
            views.push(view);
        }
        for (p, view) in panes.iter_mut().zip(views) {
            view.set_background(gpui::rgb(BASE_COLOR.get()), cx);
            p.view = view;
            p.generation = super::next_attachment();
        }
        true
    }
    // Roll back a refused window move only after AppKit has released all
    // native attachments. The original Pane keeps the surface alive.
    pub fn reattach_after_move(&mut self, w: &mut Window, cx: &mut App) -> bool {
        if !self.native_detached() {
            return false;
        }
        // SAFETY: owner retains a live NSView with no parent or window.
        let Ok(view) = (unsafe { NativeView::new(self.owner.0, w, cx) }) else {
            return false;
        };
        view.set_background(gpui::rgb(BASE_COLOR.get()), cx);
        self.view = view;
        self.generation = super::next_attachment();
        true
    }
    pub fn begin_transfer(&mut self, hidden: &Pane) -> Option<Rc<Transfer>> {
        if self.inspector.borrow().is_some() || hidden.kind != Kind::Source {
            return None;
        }
        let token = self.retain_terminal()?;
        // Only the host's dormant editor handle is borrowed while rendering is suspended.
        self.view = hidden.view.clone();
        Some(token)
    }
}
impl Transfer {
    pub fn close_requested(&self) -> bool {
        unsafe { wb_close_requested(self.owner.0.as_ptr()) }
    }
    pub fn ready(&self) -> bool {
        !self.attached.get() && unsafe { wb_detached_terminal(self.owner.0.as_ptr()) }
    }
    pub fn attached(&self) -> bool {
        self.attached.get()
    }
    pub fn attach(&self, w: &mut Window, cx: &mut App) -> Option<Pane> {
        if !self.ready() {
            return None;
        }
        // SAFETY: Rc retains this NSView on the UI thread. AppKit verified that
        // both the old container and the window have released it.
        let view = unsafe { NativeView::new(self.owner.0, w, cx) }.ok()?;
        self.attached.set(true);
        view.set_background(gpui::rgb(BASE_COLOR.get()), cx);
        Some(Pane {
            generation: super::next_attachment(),
            inspector: Default::default(),
            titles: self.titles.clone(),
            view,
            owner: self.owner.clone(),
            kind: Kind::Terminal,
            smoke: self.smoke,
            _runtime: self.runtime.clone(),
        })
    }
}
#[cfg(debug_assertions)]
pub fn fixture_point(w: &Window, number: isize) -> Option<Point<Pixels>> {
    unsafe extern "C" {
        fn wb_fixture_drop_point(ptr: *mut c_void, number: isize, x: *mut f64, y: *mut f64)
        -> bool;
    }
    let (mut x, mut y) = (0., 0.);
    unsafe { wb_fixture_drop_point(titles::host(w)?, number, &mut x, &mut y) }
        .then(|| point(px(x as f32), px(y as f32)))
}
pub fn anchor(w: &Window) -> Option<Point<Pixels>> {
    unsafe extern "C" {
        fn wb_split_anchor(ptr: *mut c_void, x: *mut f64, y: *mut f64);
    }
    let (mut x, mut y) = (0., 0.);
    unsafe { wb_split_anchor(titles::host(w)?, &mut x, &mut y) };
    Some(point(px(x as f32), px(y as f32)))
}
