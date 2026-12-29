use super::*;

impl Workbench {
    pub(super) fn terminal_find_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let p = &self.shells[self.active];
        let searching = self.search_terminal == Some(true)
            && self.search_origin == Some(p.view.focus_handle(cx));
        let input = searching
            && self.search.view.focus_handle(cx).is_focused(w)
            && self.search.search_focused();
        macro_rules! verify {
            ($result:expr) => {
                if !$result {
                    eprintln!("Terminal find failed step={n}");
                    w.remove_window();
                    return true;
                }
            };
        }
        match n {
            1 => {
                p.view.focus_handle(cx).focus(w, cx);
                verify!(self.search.fixture_terminal_find(0));
            }
            2 => {
                if !p.ready() {
                    return false;
                }
                verify!(p.probe(c"终端😀", c"", true));
            }
            3 => {
                if !p.ready() || !p.probe(c"终端😀", c"", false) {
                    return false;
                }
                // Use the event that Ghostty generates for custom start_search keys.
                verify!(p.fixture_binding(c"start_search"));
            }
            4 => {
                if !input
                    || !self.search.fixture_terminal_find(1)
                    || self.search.search_counts()[1] < 1
                {
                    return false;
                }
                verify!(self.search.fixture_terminal_find(8));
                w.dispatch_action(Box::new(Escape), cx);
            }
            5 => {
                if !searching || !p.ready() || !self.search.has_terminal_needle() {
                    return false;
                }
                eprintln!("Find binding=true private=true read=true escape_focus=true");
                self.act(Op::Find, w, cx);
            }
            6 => {
                if !input {
                    return false;
                }
                verify!(self.search.fixture_terminal_find(1));
                eprintln!("Find reopened=true selected_utf16=true");
                verify!(self.search.fixture_terminal_find(2));
            }
            7 => {
                if !input
                    || !self.search.fixture_terminal_find(3)
                    || self.search.search_counts()[1] < 1
                {
                    return false;
                }
                verify!(self.search.fixture_terminal_find(4));
            }
            8 => {
                if !input || !self.search.fixture_terminal_find(1) {
                    return false;
                }
                verify!(self.search.fixture_terminal_find(5));
            }
            9 => {
                if !input
                    || self.search.has_terminal_needle()
                    || self.search.search_counts() != [-1, -1]
                {
                    return false;
                }
                w.dispatch_action(Box::new(Escape), cx);
            }
            10 => {
                if self.search_terminal.is_some() || !p.ready() {
                    return false;
                }
                eprintln!("Find activation=true selected_all=true empty_closed=true");
                verify!(p.fixture_binding(c"select_all"));
            }
            11 => {
                if !p.has_terminal_selection() {
                    return false;
                }
                // The originating selection can disappear before the next event loop.
                verify!(p.fixture_binding(c"search_selection"));
                verify!(p.probe(c"新输入", c"", true));
                verify!(!p.has_terminal_selection());
            }
            12 => {
                if !input || !self.search.fixture_terminal_find(6) {
                    return false;
                }
                eprintln!("Find queued_selection=true changed=true unicode=true");
                w.dispatch_action(Box::new(menu::HideFind), cx);
            }
            13 => {
                if self.search_terminal.is_some() || !p.ready() {
                    return false;
                }
                verify!(self.search.fixture_terminal_find(0));
                self.act(Op::Find, w, cx);
            }
            14..=18 => {
                if !searching {
                    return false;
                }
                let left = matches!(n, 15 | 16);
                let bottom = matches!(n, 15 | 17);
                let Some((start, travel)) = self.find_bar.fixture_corner(left, bottom, cx) else {
                    return false;
                };
                if n == 18 {
                    eprintln!("Find corner_roundtrip=true");
                    crate::fixture::control("term-next", w, cx);
                } else {
                    // Release slightly shy of each corner to exercise ease-out.
                    let dx = travel.x - px(12.);
                    let dy = travel.y - px(12.);
                    let end = match n {
                        14 => start + point(-dx, dy),
                        16 => start + point(dx, dy),
                        _ => start - point(px(0.), dy),
                    };
                    crate::fixture::gesture(start, end, 1, w, cx);
                }
            }
            19 => {
                if !searching || self.search.search_counts()[0] != 0 {
                    return false;
                }
                crate::fixture::control("term-prev", w, cx);
            }
            20 => {
                let [i, count] = self.search.search_counts();
                if !searching || count < 1 || i != count - 1 {
                    return false;
                }
                crate::fixture::control("term-close", w, cx);
            }
            21 => {
                if self.search_terminal.is_some() || !p.ready() {
                    return false;
                }
                eprintln!("Find buttons=true closed=true origin=true");
                w.remove_window();
            }
            _ => return false,
        }
        if n < 21 {
            crate::request_fixture_frame(w, cx);
        }
        true
    }
}
