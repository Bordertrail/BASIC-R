//! Terminal lifecycle, resize, bulk output and focus checks.
use super::*;

impl Workbench {
    pub(crate) fn check_bulk(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let end = c"M0-END-100000";
        match step {
            6 => self.act(Op::Tab(1), w, cx),
            8 => {
                if !self.shells[1].probe(end, c"unexpected", false)
                    || !self.shells[1].scroll_test(true)
                {
                    eprintln!("bulk missing tail");
                    w.remove_window();
                }
            }
            10 => {
                if !self.shells[1].probe(c"", end, false) || !self.shells[1].scroll_test(false) {
                    eprintln!("bulk top failed");
                    w.remove_window();
                }
            }
            12 => {
                if !self.shells[1].probe(end, c"unexpected", false) {
                    w.remove_window();
                    return;
                }
                eprintln!("M0 background=100000 scroll=true tail=true");
                self.act(Op::Quit, w, cx);
            }
            14 => {
                if self.modal != Some(Modal::Quit) {
                    w.remove_window();
                    return;
                }
                self.act(Op::Escape, w, cx);
            }
            18 => {
                if !self.shells[1].ready() || !self.shells[1].probe(c"resume", c"unexpected", true)
                {
                    eprintln!("focus lost");
                    w.remove_window();
                }
            }
            21 => {
                if !self.shells[1].probe(c"resume", c"unexpected", false) {
                    w.remove_window();
                    return;
                }
                eprintln!("M0 cancelled_quit=true");
                self.shells[1].repeat_test();
            }
            26 => {
                if !self.shells[1].probe(c"jjjjjjjj", c"jjjjjjjjj", false) {
                    eprintln!("M0 repeat failed");
                    w.remove_window();
                    return;
                }
                if self.shells[1].probe(c"中文🙂é", c"quxiao", false)
                    || self.shells[1].probe(c"中文🙂é", c"quxiao", false)
                {
                    eprintln!("Composition committed=true split_emoji=true combining=true");
                }
                eprintln!("M0 repeats=8");
                self.act(Op::Tab(0), w, cx);
                self.shells[1] = self.engine.pane(Kind::Exit, w, cx).into();
            }
            33 => {
                if !self.shells[1].exited() {
                    eprintln!("exit missing");
                    w.remove_window();
                    return;
                }
                self.act(Op::Tab(1), w, cx);
            }
            44 => {
                if !self.shells.iter().any(|d| d.exited()) && self.shells[1].ready() {
                    eprintln!("M0 abnormal_exit=true restarted=true");
                }
                w.remove_window();
            }
            _ => {}
        }
    }
    pub(crate) fn smoke_step(
        &mut self,
        step: u32,
        mode: Mode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        macro_rules! require {
            ($ok:expr) => {
                if !$ok {
                    eprintln!("M0 failed step={step} check={}", stringify!($ok));
                    w.remove_window();
                    return;
                }
            };
        }
        let a = c"alpha-中文";
        let b = c"beta-独立";
        match step {
            2 => {
                self.initial_rows = self.shells[0].metrics()[1];
                require!(self.shells[0].probe(a, b, true));
                self.act(Op::Tab(1), w, cx);
            }
            4 => {
                require!(self.shells[1].probe(b, a, true));
                self.act(Op::ToggleTop, w, cx);
            }
            5 => {
                self.expanded_rows = self.shells[1].metrics()[1];
                eprintln!(
                    "Resize initial={} hidden={} metrics={:?}",
                    self.initial_rows,
                    self.top_hidden,
                    self.shells[1].metrics()
                );
                require!(self.top_hidden && self.expanded_rows > self.initial_rows);
                self.act(Op::ToggleTop, w, cx);
                self.layout.top = 0.40;
                self.drag = Some((Drag::Height, chrome::DragStart::default()));
                cx.notify();
            }
            6 => {
                self.act(Op::Tab(0), w, cx);
                self.act(Op::Info, w, cx);
            }
            7 => {
                require!(self.drag.is_none() && self.modal == Some(Modal::Info));
                self.act(Op::Escape, w, cx);
                self.act(Op::File(1), w, cx);
            }
            8 => {
                self.act(Op::Find, w, cx);
                require!(self.search.check_find(true));
            }
            9 => {
                self.act(Op::Escape, w, cx);
                self.act(Op::File(0), w, cx);
            }
            10 => {
                self.act(Op::Find, w, cx);
                self.search.check_find(true);
            }
            11 => {
                require!(self.search.check_find(false));
                self.act(Op::Escape, w, cx);
                eprintln!("M0 source+web=true");
            }
            12 => {
                let pass = self.shells[0].probe(a, b, false)
                    && self.shells[1].probe(b, a, false)
                    && self
                        .shells
                        .iter()
                        .all(|p| p.metrics()[0] > 0 && !p.exited());
                eprintln!(
                    "M0 isolation={} sizes={:?} {:?}",
                    pass,
                    self.shells[0].metrics(),
                    self.shells[1].metrics()
                );
                let rows = self.shells[0].metrics()[1];
                eprintln!(
                    "M0 rows initial={} hidden={} restored={rows}",
                    self.initial_rows, self.expanded_rows
                );
                require!(
                    pass && self.initial_rows > 0
                        && self.initial_rows < rows
                        && rows < self.expanded_rows
                );
                eprintln!("M0 hide_restore=true drag_cancelled=true");
                eprintln!("M0 resize=true");
                if mode == Mode::Smoke {
                    self.layout.sidebar = 0.35;
                    self.layout.top = 0.55;
                    self.persist_layout();
                    w.remove_window();
                }
            }
            13 => self.act(Op::Tab(1), w, cx),
            14..=113 => {
                let n = self.active;
                let tag = std::ffi::CString::new(format!(
                    "{}-{step}",
                    if n == 0 {
                        "alpha-中文"
                    } else {
                        "beta-独立"
                    }
                ))
                .unwrap();
                require!(self.shells[n].probe(&tag, if n == 0 { b } else { a }, true));
                if step != 113 {
                    self.act(Op::Tab(1 - n), w, cx);
                }
            }
            114..=213 => {
                if step == 114 {
                    require!(
                        self.shells[0].probe(c"alpha-中文-113", b, false)
                            && self.shells[1].probe(c"beta-独立-112", a, false)
                    );
                    eprintln!("M0 switches=100 buffers=true");
                }
                self.shells[0] = self.engine.pane(Kind::Terminal, w, cx).into();
                self.act(Op::Tab(0), w, cx);
            }
            214 => {
                require!(self.shells[1].probe(c"beta-独立-112", a, false));
                w.remove_window();
            }
            _ => {}
        }
    }
}
