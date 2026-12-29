//! Own at most one successful Carbon acquisition. Never release another
//! component's acquisition, including after an OS error.
use std::cell::Cell;
#[derive(Default, Clone, Copy)]
struct State {
    global: bool,
    owned: bool,
}
impl State {
    fn update(&mut self, active: bool, scoped: bool, change: impl FnOnce(bool) -> bool) -> bool {
        let wanted = active && (self.global || scoped);
        if wanted != self.owned {
            if !change(wanted) {
                return false;
            }
            self.owned = wanted;
        }
        true
    }
}
thread_local! { static STATE:Cell<State>=Cell::default(); }
unsafe extern "C" {
    fn wb_change_input(on: bool) -> bool;
    fn wb_choose_input(on: bool);
}
#[unsafe(no_mangle)]
extern "C" fn wb_reconcile_input(active: bool, scoped: bool) {
    let mut state = STATE.get();
    if !state.update(active, scoped, |on| unsafe { wb_change_input(on) }) {
        eprintln!("macOS 安全键盘输入状态切换失败");
    }
    STATE.set(state)
}
#[unsafe(no_mangle)]
extern "C" fn wb_global_input(value: bool) {
    STATE.set(State {
        global: value,
        ..STATE.get()
    })
}
#[unsafe(no_mangle)]
extern "C" fn wb_input_preference() -> bool {
    STATE.get().global
}
#[unsafe(no_mangle)]
extern "C" fn wb_input_owned() -> bool {
    STATE.get().owned
}
pub fn selected() -> bool {
    wb_input_preference()
}
pub fn toggle() {
    unsafe { wb_choose_input(!selected()) }
}
#[test]
fn focus_balance_and_errors() {
    let mut state = State::default();
    let mut calls = vec![];
    for (global, active, scoped) in [
        (false, true, false),
        (false, true, true),
        (true, true, true),
        (true, true, false),
        (true, false, true),
        (true, false, false),
        (true, true, false),
        (false, true, true),
        (false, true, false),
    ] {
        state.global = global;
        assert!(state.update(active, scoped, |on| {
            calls.push(on);
            true
        }));
    }
    assert_eq!(calls, [true, false, true, false]);
    assert!(!state.update(true, true, |_| false));
    assert!(state.update(false, false, |_| panic!("unowned release")));
    assert!(state.update(true, true, |_| true));
    assert!(!state.update(false, false, |_| false));
    assert!(state.owned);
    assert!(state.update(false, false, |on| !on));
    assert!(!state.owned);
}
