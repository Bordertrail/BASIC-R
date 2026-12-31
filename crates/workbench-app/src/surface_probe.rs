use super::*;
mod runtime;

// Ghostty prunes whole pages. Use a line limit much larger than a
// standard page, then compare the exact offset of the original session.
struct InitialHistory((u64, u64, bool));
impl Global for InitialHistory {}
const OUTPUT: &str = "command = /bin/sh -c 'IFS= read -r line; test \"$line\" = WB-Input && test \"$WB_LOCAL_VAR\" = Ready && test \"$TERM\" = xterm-256color || { echo WB-FAIL; exec /bin/cat; }; /usr/bin/seq 1 20000; echo WB-END; exec /bin/cat'\nterm = xterm-256color\nenv = WB_LOCAL_VAR=Ready\ninput = raw:WB-Input\\n\n";
struct OriginalGrid([u32; 4]);
impl Global for OriginalGrid {}
const PIXELS: &str = r#"command = /bin/sh -c 'stty raw -echo; exec /bin/cat'
background = 101010
foreground = ffffff
bold-color = ff0000
palette = 2=#00ff00
minimum-contrast = 1
selection-background = 0000ff
selection-foreground = ffff00
search-background = ff00ff
search-foreground = 000000
search-selected-background = 00ffff
search-selected-foreground = 800000
cursor-style-blink = false
cursor-color = ff8000
window-padding-balance = false
window-padding-x = 1
window-padding-y = 1
"#;
impl Workbench {
    pub(crate) fn probe_surface_pixels(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if n == 1 {
            self.surface_config(PIXELS, cx);
            self.open_page(false, w, cx);
            return true;
        }
        let Some(p) = self.pages.current() else {
            return false;
        };
        if !p.ready() || p.fixture_pid() == 0 {
            return false;
        }
        let colors = || {
            p.fixture_colors([
                0x101010, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xff00ff, 0x000000,
                0x00ffff, 0x800000, 0xff8000,
            ])
            .unwrap_or_default()
        };
        match n {
            2 => {
                assert!(p.fixture_binding(
                    c"text:WWWWW PIXEL PIXEL \\x1b[1mWWWWW\\x1b[0;32mWWWWW\\x1b[0m\\r\\n"
                ));
            }
            3 => {
                if !p.probe(c"WWWWW PIXEL PIXEL", c"IGNORE", false) {
                    return false;
                }
                let c = colors();
                eprintln!("Surface pixels base={c:?} grid={:?}", p.metrics());
                if c[0] < 5000 || c[1..4].iter().any(|v| *v < 10) {
                    return false;
                }
                cx.set_global(OriginalGrid(p.metrics()));
                assert!(p.fixture_binding(c"search:PIXEL"));
            }
            4 => {
                let c = colors();
                if c[6] < 100 || c[7] < 8 {
                    return false;
                }
                assert!(p.fixture_binding(c"navigate_search:next"));
            }
            5 => {
                let c = colors();
                eprintln!("Surface pixels matches={c:?}");
                if c[6..10].iter().any(|v| *v < 8) {
                    return false;
                }
                assert!(p.fixture_binding(c"end_search"));
            }
            6 => {
                if colors()[6..10].iter().step_by(2).any(|v| *v > 0) {
                    return false;
                }
                assert!(p.fixture_binding(c"select_all"));
            }
            7 => {
                let c = colors();
                eprintln!("Surface pixels selection={c:?}");
                if !p.has_terminal_selection() || c[4] < 200 || c[5] < 10 {
                    return false;
                }
                self.surface_config(&format!("{PIXELS}adjust-cell-width = 25%\nadjust-cell-height = 25%\nwindow-padding-x = 16\nwindow-padding-y = 16\n"),cx);
            }
            8 => {
                let a = cx.global::<OriginalGrid>().0;
                let b = p.metrics();
                if a[2..] != b[2..]
                    || b[0] == 0
                    || b[1] == 0
                    || a[0] <= b[0]
                    || a[1] <= b[1]
                    || !p.probe(c"PIXEL", c"IGNORE", false)
                {
                    return false;
                }
                eprintln!("Surface pixels original={a:?} updated={b:?}");
                self.surface_config(&format!("{PIXELS}adjust-cell-width = 25%\n"), cx);
            }
            9..=12 => {
                let a = cx.global::<OriginalGrid>().0;
                let b = p.metrics();
                let smaller = if n % 2 == 1 { 0 } else { 1 };
                if b[2..] != a[2..]
                    || b[smaller] == 0
                    || b[smaller] >= a[smaller]
                    || b[1 - smaller] != a[1 - smaller]
                {
                    return false;
                }
                let next = match n {
                    9 => "adjust-cell-height = 25%",
                    10 => "window-padding-x = 36",
                    11 => "window-padding-y = 36",
                    _ => "selection-clear-on-copy = true\nselection-clear-on-typing = true",
                };
                eprintln!("Surface pixels independent={n} grid={b:?}");
                self.surface_config(&format!("{PIXELS}{next}\n"), cx);
                // Config.zig limits explicit padding changes to new surfaces.
                match n {
                    10 | 11 => self.open_page(false, w, cx),
                    12 => self.select_page(2, w, cx),
                    _ => {}
                }
            }
            13 | 17 => {
                if p.metrics() != cx.global::<OriginalGrid>().0 {
                    return false;
                }
                assert!(p.fixture_binding(c"select_all"));
            }
            14 | 18 => {
                if !p.has_terminal_selection() {
                    return false;
                }
                assert!(p.fixture_binding(c"copy_to_clipboard"));
            }
            15 | 19 => {
                if p.has_terminal_selection() != (n == 19) {
                    return false;
                }
                assert!(p.fixture_binding(c"select_all"));
            }
            16 | 20 => {
                if !p.has_terminal_selection() || !p.probe(c"选择检查", c"IGNORE", true) {
                    return false;
                }
                if p.has_terminal_selection() != (n == 20) {
                    eprintln!(
                        "Surface pixels selection after input step={n} selected={}",
                        p.has_terminal_selection()
                    );
                    cx.quit();
                    return false;
                }
                if n == 16 {
                    self.surface_config(&format!("{PIXELS}selection-clear-on-copy = false\nselection-clear-on-typing = false\n"),cx);
                }
            }
            21 => {
                if !p.probe(c"选择检查", c"IGNORE", false) {
                    return false;
                }
                eprintln!("Surface pixels selection_copy=true typing=true independent_grid=true");
                eprintln!("Surface pixels output=true selected=true search=true resized=true");
                w.remove_window();
                return true;
            }
            _ => return false,
        }
        crate::request_fixture_frame(w, cx);
        true
    }
    pub(crate) fn surface_config(&mut self, data: &str, cx: &mut Context<Self>) {
        let file = Store::new(self.session.root.join(".git/prefs"))
            .terminal_config()
            .unwrap();
        std::fs::write(&file, data).unwrap();
        self.terminal_config(false, cx);
        assert_eq!(self.notice, "已重新载入终端配置");
    }
    pub(crate) fn surface_options_timeout(&self, n: u32) {
        eprintln!(
            "Surface options timeout step={n} extra={}",
            self.pages.extra.len()
        );
        if let Some(p) = self.pages.current() {
            if std::env::var_os("WB_RUNTIME_TEST").is_some() {
                eprintln!(
                    "Runtime blocked i={} step={} key_target={} marker={}",
                    (n - 1) / 5,
                    (n - 1) % 5,
                    p.fixture_key_target_ready(),
                    p.probe(c"V7", c"IGNORE", false)
                );
            }
            eprintln!(
                "Surface options ready={} pid={} fail={} tail={} history={:?} progress={:?} exit={:?} closed={}",
                p.ready(),
                p.fixture_pid(),
                p.probe(c"WB-FAIL", c"IGNORE", false),
                p.probe(c"WB-END", c"IGNORE", false),
                p.fixture_history_state(),
                p.progress(),
                p.status().exit,
                p.close_requested()
            );
        }
    }
    pub(crate) fn probe_surface_options(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if n == 1 {
            self.surface_config(
                &format!("{OUTPUT}scrollback-limit-lines = 4096\nscrollback-compression = false\n"),
                cx,
            );
            self.open_page(false, w, cx);
            return true;
        }
        let Some(p) = self.pages.current() else {
            return false;
        };
        let tail = || p.probe(c"WB-END", c"WB-FAIL", false);
        let state = p.fixture_history_state();
        let check = |bar: bool, top: bool| {
            state.is_some_and(|(len, offset, shown)| {
                (3584..=4096).contains(&len) && shown == bar && offset == if top { 0 } else { len }
            })
        };
        match n {
            2 => {
                if !tail() || !check(true, false) {
                    return false;
                }
                eprintln!("Surface options line_limit={state:?}");
                assert!(p.fixture_binding(c"text:\\x1b]9;4;1;37\\x07\\r"));
            }
            3 => {
                if p.progress().and_then(|v| v.percent) != Some(37) {
                    return false;
                }
                self.surface_config(
                    "scrollbar = never\nprogress-style = false\nscrollback-limit-lines = 6000\n",
                    cx,
                );
            }
            4 => {
                if !check(false, false) {
                    return false;
                }
                assert!(p.fixture_binding(c"text:\\x1b]9;4;1;78\\x07\\r"));
            }
            5 => {
                if p.progress().is_some() || !check(false, false) {
                    return false;
                }
                assert!(p.fixture_binding(c"scroll_to_top"));
            }
            6 => {
                if !check(false, true) || tail() {
                    return false;
                }
                self.surface_config("scrollbar = system\nprogress-style = true\nscrollback-limit-bytes = unlimited\n",cx);
            }
            7 => {
                if !check(true, true) {
                    return false;
                }
                assert!(p.fixture_binding(c"scroll_to_bottom"));
            }
            8 => {
                if !tail() || !check(true, false) {
                    return false;
                }
                assert!(p.fixture_binding(c"text:\\x1b]9;4;1;98\\x07\\r"));
            }
            9 => {
                if p.progress().and_then(|v| v.percent) != Some(98) || !check(true, false) {
                    return false;
                }
                cx.set_global(InitialHistory(state.unwrap()));
                self.surface_config(&format!("{OUTPUT}scrollback-limit-bytes = 1048576\nscrollback-limit-lines = unlimited\nscrollback-compression = true\n"),cx);
                self.open_page(false, w, cx);
            }
            10 => {
                if !tail()
                    || !state.is_some_and(|(len, offset, visible)| {
                        (1..2048).contains(&len) && len == offset && visible
                    })
                {
                    return false;
                }
                eprintln!("Surface options byte_limit={state:?}");
                self.select_page(2, w, cx);
            }
            11 => {
                if !tail()
                    || !check(true, false)
                    || state != Some(cx.global::<InitialHistory>().0)
                    || self.pages.extra.len() != 2
                {
                    return false;
                }
                eprintln!(
                    "Surface config scroll=true disabled=true history=true command=true environment=true input=true"
                );
                self.surface_config("command = /bin/sh -c 'IFS= read -r line; test \"$line\" = WB-Finish'\nwait-after-command = true\nabnormal-command-exit-runtime = 30000\n",cx);
                self.open_page(false, w, cx);
            }
            12 | 14 => {
                let pid = p.fixture_pid();
                if pid == 0 || !p.ready() {
                    return false;
                }
                eprintln!("M0 pid={pid}");
                assert!(p.fixture_binding(c"text:WB-Finish\\r"));
            }
            13 | 15 => {
                let Some(exit) = p.status().exit else {
                    return false;
                };
                if !p.exited()
                    || p.close_requested()
                    || exit.error != (n == 13)
                    || exit.early_ms.is_some() != (n == 13)
                {
                    return false;
                }
                eprintln!("Surface options step={n} exit={exit:?}");
                if n == 13 {
                    self.surface_config("command = /bin/sh -c 'IFS= read -r line; test \"$line\" = WB-Finish'\nwait-after-command = true\nabnormal-command-exit-runtime = 0\n",cx);
                    self.open_page(false, w, cx);
                } else {
                    eprintln!(
                        "Surface config progress=true hidden=true restored=true threshold=true eof=true"
                    );
                    w.remove_window();
                    return true;
                }
            }
            _ => return false,
        }
        crate::request_fixture_frame(w, cx);
        true
    }
}
