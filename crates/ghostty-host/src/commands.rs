//! Copy configured commands while the finalized Zig configuration is alive.
use super::*;
use std::cell::RefCell;
#[derive(Clone)]
pub struct Command {
    pub title: String,
    pub description: String,
    pub key: String,
    pub shortcut: String,
    action: CString,
}
thread_local! {static COMMANDS:RefCell<Vec<Command>>=const{RefCell::new(Vec::new())};}
#[unsafe(no_mangle)]
extern "C" fn wb_commands_reset() {
    COMMANDS.with_borrow_mut(Vec::clear)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn wb_command_entry(
    key: *const c_char,
    action: *const c_char,
    title: *const c_char,
    description: *const c_char,
    shortcut: *const c_char,
) {
    if key.is_null() || action.is_null() || title.is_null() {
        return;
    }
    let string = |ptr: *const c_char| {
        if ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned()
        }
    };
    let command = Command {
        key: string(key),
        shortcut: string(shortcut),
        action: unsafe { CStr::from_ptr(action) }.into(),
        title: string(title),
        description: string(description),
    };
    COMMANDS.with_borrow_mut(|v| v.push(command));
}
pub fn list() -> Vec<Command> {
    COMMANDS.with_borrow(Clone::clone)
}
/// The window retains the callback so a moved surface wakes its new owner.
pub fn watch_terminal_find(w: &Window, wake: impl Fn() + 'static) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    unsafe extern "C" {
        fn wb_watch_terminal_find(host: *mut c_void, wake: &block2::Block<dyn Fn()>);
    }
    if let Ok(handle) = HasWindowHandle::window_handle(w)
        && let RawWindowHandle::AppKit(view) = handle.as_raw()
    {
        let wake = block2::RcBlock::new(wake);
        unsafe { wb_watch_terminal_find(view.ns_view.as_ptr(), &wake) }
    }
}
impl Pane {
    pub fn run_command(&self, command: &Command) -> bool {
        unsafe { wb_terminal_command(self.terminal(), command.action.as_ptr()) }
    }
}

impl Command {
    pub fn binding(&self) -> &str {
        self.action.to_str().unwrap_or_default()
    }
}

unsafe extern "C" {
    fn wb_allow_host_actions(ptr: *mut c_void);
    fn wb_take_host_action(
        ptr: *mut c_void,
        out: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    );
}
impl Pane {
    pub fn take_hover_focus(&self) -> bool {
        unsafe extern "C" {
            fn wb_take_hover_focus(ptr: *mut c_void) -> bool;
        }
        unsafe { wb_take_hover_focus(self.terminal()) }
    }
    pub fn allow_host_actions(&self) {
        unsafe { wb_allow_host_actions(self.terminal()) }
    }
    pub fn take_terminal_find(&self) -> Option<String> {
        unsafe extern "C" {
            fn wb_pending_terminal_find(ptr: *mut c_void) -> bool;
        }
        if !unsafe { wb_pending_terminal_find(self.terminal()) } {
            return None;
        }
        self.take_host_action()
    }
    pub fn take_host_action(&self) -> Option<String> {
        let mut value: Option<String> = None;
        unsafe { wb_take_host_action(self.terminal(), utf8_output(&mut value), receive_utf8) }
        value
    }
    pub fn fixture_binding(&self, binding: &CStr) -> bool {
        self.smoke && unsafe { wb_terminal_command(self.terminal(), binding.as_ptr()) }
    }
}

#[unsafe(no_mangle)]
extern "C" fn wb_shortcut_commands(
    out: *mut c_void,
    emit: extern "C" fn(*mut c_void, *const c_char, *const c_char, *const c_char, *const c_char),
) {
    for command in list() {
        if let (Ok(title), Ok(desc), Ok(key)) = (
            CString::new(command.title),
            CString::new(command.description),
            CString::new(command.key),
        ) {
            emit(
                out,
                command.action.as_ptr(),
                title.as_ptr(),
                desc.as_ptr(),
                key.as_ptr(),
            );
        }
    }
}
#[cfg(debug_assertions)]
impl Pane {
    pub fn fixture_modifiers(&self, a: &Pane, b: &Pane, zoomed: bool) -> bool {
        unsafe extern "C" {
            fn wb_fixture_modifiers(
                focus: *mut c_void,
                a: *mut c_void,
                b: *mut c_void,
                zoomed: bool,
            ) -> bool;
        }
        unsafe { wb_fixture_modifiers(self.terminal(), a.terminal(), b.terminal(), zoomed) }
    }
    pub fn fixture_pointer(&self, stage: u32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_pointer(ptr: *mut c_void, stage: u32) -> bool;
        }
        unsafe { wb_fixture_pointer(self.terminal(), stage) }
    }
}
