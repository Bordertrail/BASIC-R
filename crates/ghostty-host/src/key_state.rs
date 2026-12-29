//! The app runtime delivers sequence and table actions on the surface thread.
//! Copy transient Zig slices synchronously and retire them with the native view.
use super::*;
use std::{cell::RefCell, collections::HashMap};
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Keys {
    pub tables: Vec<String>,
    pub sequence: Vec<String>,
}
impl Keys {
    fn apply(&mut self, event: u8, text: &str) {
        match event {
            1 => self.tables.push(text.to_owned()),
            2 => {
                self.tables.pop();
            }
            3 => self.tables.clear(),
            4 => self.sequence.push(text.to_owned()),
            5 => self.sequence.clear(),
            _ => {}
        }
    }
    pub fn visible(&self) -> bool {
        !self.tables.is_empty() || !self.sequence.is_empty()
    }
}
thread_local! {static KEYS:RefCell<HashMap<usize,Keys>>=RefCell::new(HashMap::new());}
#[unsafe(no_mangle)]
extern "C" fn wb_terminal_key_context(view: *mut c_void) -> bool {
    // Only the focused terminal may override a workspace shortcut with an
    // active table or sequence. Release the borrow before dispatching the key.
    KEYS.with_borrow(|keys| keys.contains_key(&(view as usize)))
}
#[unsafe(no_mangle)]
unsafe extern "C" fn wb_keys(view: *mut c_void, event: u8, data: *const u8, len: usize) {
    let bytes = if data.is_null() || len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    KEYS.with_borrow_mut(|keys| {
        let id = view as usize;
        if event == 0 {
            keys.remove(&id);
            return;
        }
        let state = keys.entry(id).or_default();
        state.apply(event, &String::from_utf8_lossy(bytes));
        if !state.visible() {
            keys.remove(&id);
        }
    });
}
impl Pane {
    pub fn keys(&self) -> Option<Keys> {
        KEYS.with_borrow(|keys| keys.get(&(self.terminal() as usize)).cloned())
    }
    #[cfg(debug_assertions)]
    pub fn fixture_chord(&self, code: u16, ascii: u8) -> bool {
        unsafe extern "C" {
            fn wb_chord(view: *mut c_void, code: u16, ascii: u8) -> bool;
        }
        self.smoke && unsafe { wb_chord(self.terminal(), code, ascii) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_pinyin_table(&self, step: u32) -> i32 {
        unsafe extern "C" {
            fn wb_fixture_pinyin_table(view: *mut c_void, step: u32) -> i32;
        }
        assert!(self.smoke);
        unsafe { wb_fixture_pinyin_table(self.terminal(), step) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_option_table(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_option_table(view: *mut c_void) -> bool;
        }
        self.smoke && unsafe { wb_fixture_option_table(self.terminal()) }
    }
    #[cfg(debug_assertions)]
    pub fn fixture_active_find(&self) -> bool {
        unsafe extern "C" {
            fn wb_fixture_active_find(view: *mut c_void) -> bool;
        }
        self.smoke && unsafe { wb_fixture_active_find(self.terminal()) }
    }
}
#[test]
fn stacked_tables_and_sequences() {
    let mut k = Keys::default();
    for (tag, text) in [(1, "编辑"), (1, "tools"), (4, "⌃X"), (4, "N"), (2, "")] {
        k.apply(tag, text);
    }
    assert_eq!(k.tables, ["编辑"]);
    assert_eq!(k.sequence, ["⌃X", "N"]);
    k.apply(5, "");
    assert!(k.visible());
    k.apply(3, "");
    assert!(!k.visible());
}

#[test]
fn active_shortcuts_are_surface_local_and_retired_on_close() {
    let mut views = [0_u8, 0];
    let a = std::ptr::addr_of_mut!(views[0]).cast();
    let b = std::ptr::addr_of_mut!(views[1]).cast();
    let update = |v, state| unsafe { wb_keys(v, state, std::ptr::null(), 0) };
    update(a, 4);
    assert!(wb_terminal_key_context(a) && !wb_terminal_key_context(b));
    update(a, 5);
    assert!(!wb_terminal_key_context(a));
    update(b, 1);
    update(b, 1);
    update(b, 2);
    assert!(wb_terminal_key_context(b));
    update(b, 0);
    assert!(!wb_terminal_key_context(b));
}
