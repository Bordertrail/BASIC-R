//! AppKit's tab and window placement history. Each record travels with its
//! parked Shell, never with a row number or the currently focused terminal.
use super::*;
use std::ptr::NonNull;

unsafe extern "C" {
    fn wb_project_tab_closed(index: usize, window: u64) -> *mut c_void;
    fn wb_project_tab_restore(state: *mut c_void) -> usize;
    fn wb_project_tab_reclose(state: *mut c_void, index: usize) -> bool;
    fn wb_project_undo_launch(state: *mut c_void, window: u64) -> bool;
    fn wb_project_redo_launch(state: *mut c_void) -> u64;
    fn wb_release_project_undo(state: *mut c_void);
    fn wb_attach_project_history(state: *mut c_void, host: *mut c_void);
    fn wb_branch_window_history();
}

pub struct TabHistory(NonNull<c_void>);
impl TabHistory {
    pub fn close(index: usize, w: &Window) -> Option<Self> {
        let id = w.window_handle().window_id().as_u64();
        NonNull::new(unsafe { wb_project_tab_closed(index, id) }).map(Self)
    }
    pub fn restore(&mut self) -> Option<usize> {
        let index = unsafe { wb_project_tab_restore(self.0.as_ptr()) };
        (index != isize::MAX as usize).then_some(index)
    }
    pub fn reclose(&mut self, index: usize) -> bool {
        unsafe { wb_project_tab_reclose(self.0.as_ptr(), index) }
    }
    pub fn undo_launch(&mut self, w: &Window) -> bool {
        unsafe { wb_project_undo_launch(self.0.as_ptr(), w.window_handle().window_id().as_u64()) }
    }
    pub fn redo_launch(&mut self, window: gpui::WindowId) -> bool {
        unsafe { wb_project_redo_launch(self.0.as_ptr()) == window.as_u64() }
    }
    pub fn attach(self, w: &Window) {
        if let Some(view) = host(w) {
            unsafe { wb_attach_project_history(self.0.as_ptr(), view) }
        }
    }
}
impl Drop for TabHistory {
    fn drop(&mut self) {
        unsafe { wb_release_project_undo(self.0.as_ptr()) }
    }
}
pub fn branch_window_history() {
    unsafe { wb_branch_window_history() }
}
