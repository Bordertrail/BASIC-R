use super::*;
use gpui::{Bounds, Focusable, Pixels};
use std::cell::Cell;

unsafe extern "C" {
    fn wb_inspector_open(terminal: *mut c_void) -> *mut c_void;
    fn wb_inspector_close(inspector: *mut c_void);
    fn wb_inspector_request(terminal: *mut c_void) -> i32;
    fn wb_inspector_drawn(inspector: *mut c_void) -> bool;
}
#[derive(Clone)]
pub struct Layout {
    pub ratio: Rc<Cell<f32>>,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
}
impl Layout {
    pub fn resize(&self, y: Pixels) {
        let b = self.bounds.get();
        let height = f32::from(b.size.height);
        if height > 0. {
            let limit = (30. / height).min(0.5);
            self.ratio
                .set((f32::from(y - b.origin.y) / height).clamp(limit, 1. - limit));
        }
    }
}
pub(super) struct Inspector {
    view: NativeView,
    owner: OwnedView,
    layout: Layout,
}
impl Drop for Inspector {
    fn drop(&mut self) {
        unsafe { wb_inspector_close(self.owner.0.as_ptr()) }
    }
}
impl Pane {
    pub fn inspector_view(&self) -> Option<(NativeView, Layout)> {
        self.inspector
            .borrow()
            .as_ref()
            .map(|v| (v.view.clone(), v.layout.clone()))
    }
    pub fn inspector_focused(&self, w: &Window, cx: &App) -> bool {
        self.inspector
            .borrow()
            .as_ref()
            .is_some_and(|v| v.view.focus_handle(cx).is_focused(w))
    }
    pub fn inspector_drawn(&self) -> bool {
        cfg!(debug_assertions)
            && self.smoke
            && self
                .inspector
                .borrow()
                .as_ref()
                .is_some_and(|v| unsafe { wb_inspector_drawn(v.owner.0.as_ptr()) })
    }
    pub fn poll_inspector(&self, w: &mut Window, cx: &mut App) -> Result<bool, &'static str> {
        let request = unsafe { wb_inspector_request(self.terminal()) };
        if request == 0 || (request > 0) == self.inspector.borrow().is_some() {
            return Ok(false);
        }
        if request < 0 {
            self.view.focus_handle(cx).focus(w, cx);
            self.inspector.borrow_mut().take();
            return Ok(true);
        }
        let raw = unsafe { wb_inspector_open(self.terminal()) };
        let owner = OwnedView(NonNull::new(raw).ok_or("无法初始化终端检查器的 Metal 渲染器")?);
        let Ok(view) = (unsafe { NativeView::new(owner.0, w, cx) }) else {
            unsafe { wb_inspector_close(raw) };
            return Err("无法创建终端检查器视图");
        };
        let layout = Layout {
            ratio: Rc::new(Cell::new(0.5)),
            bounds: Default::default(),
        };
        let focus = view.focus_handle(cx);
        self.inspector.replace(Some(Inspector {
            view,
            owner,
            layout,
        }));
        w.on_next_frame(move |w, cx| focus.focus(w, cx));
        Ok(true)
    }
}
