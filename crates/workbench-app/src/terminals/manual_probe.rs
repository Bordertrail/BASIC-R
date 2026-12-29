//! The isolated shell launches a job only at its known prompt. The CLI
//! uses a local provider that accepts no requests and never receives Enter.
use super::*;
use std::path::Path;
impl Workbench {
    pub(crate) fn probe_manual_cli(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cli = self.cli.clone().expect("installed CLI");
        let pane = &self.shells[0];
        let shell = Path::new("/bin/zsh");
        match n {
            0 => {
                if !pane.ready()
                    || !pane.verified(shell)
                    || !pane.probe(c"WB-SHELL-READY", c"WB-SHELL-ERROR", false)
                {
                    return false;
                }
                assert!(pane.draft_target(&self.engine, &cli).is_none());
                assert!(pane.draft_target(&self.engine, shell).is_none());
                assert!(pane.probe(c"/bin/sleep 2 | /bin/cat", c"", true));
            }
            1 => {
                let sleep = Path::new("/bin/sleep");
                if pane.observed_process(sleep).is_none() {
                    return false;
                }
                assert!(!pane.verified(sleep));
                eprintln!("Manual CLI pipeline_rejected=true");
            }
            2 => {
                if !pane.verified(shell) || !pane.ready() {
                    return false;
                }
                assert!(pane.probe(c"codex --no-daemon --sandbox read-only", c"", true));
            }
            3 => {
                if !pane.verified(&cli) || pane.session_footer().is_none() {
                    return false;
                }
                self.read_file("源代码/例子.txt".into(), w, cx);
            }
            4 => {
                if self.browser.document.is_none() {
                    return false;
                }
                // Open immediately, before the periodic layout check runs.
                assert!(!self.terminals.tabs[0].codex);
                self.source.reveal(0, 3);
                self.act(Op::Draft, w, cx);
                assert!(self.draft.contains("前😀"));
                self.cli_probe_target = Some(self.draft_target.as_ref().unwrap().0);
                assert_eq!(self.draft_tab(&Modal::Draft), Some(0));
                self.act(Op::Escape, w, cx);
                assert!(self.shells[0].probe(c"", c"例子.txt", false));
                self.add_terminal(false, Launch::Picker, w, cx);
                assert_eq!(self.active, 1);
                assert!(self.terminals.tabs[0].codex && !self.terminals.tabs[1].codex);
                self.switch_terminal(0, w, cx);
                assert_eq!(self.active, 0);
                eprintln!("Manual CLI checkpoint_on_switch=true isolated=true");
                self.act(Op::Draft, w, cx);
                assert!(self.draft_target.is_some());
            }
            5 => {
                assert!(pane.probe(c"", c"例子.txt", false));
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(pane, c"manual-draft");
            }
            6 => self.act(Op::Insert, w, cx),
            7 => {
                if !pane.probe(c"例子.txt", c"WB-SHELL-ERROR", false) {
                    return false;
                }
                assert!(self.modal.is_none() && pane.probe(c"前😀", c"WB-SHELL-ERROR", false));
                eprintln!(
                    "Manual CLI foreground=true before_checkpoint=true cancelled=true inserted=true"
                );
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(pane, c"manual-filled");
            }
            8..=10 => {
                pane.interrupt_test(&cli);
            }
            11 => {
                if !pane.verified(shell) {
                    return false;
                }
                let old = self.cli_probe_target.unwrap();
                assert!(pane.draft_target(&self.engine, &cli).is_none());
                assert!(!pane.insert_draft(&self.engine, &cli, old, "WB-SHELL-ERROR"));
                self.switch_terminal(1, w, cx);
                assert!(self.shells[1].probe(c"WB-SHELL-READY", c"例子.txt", false));
                self.switch_terminal(0, w, cx);
                assert!(!self.terminals.tabs[0].codex && self.terminals.tabs[0].session.is_none());
                self.act(Op::Draft, w, cx);
                assert!(self.draft_target.is_none());
                self.act(Op::Insert, w, cx);
                assert!(self.modal == Some(Modal::Draft));
                self.act(Op::Escape, w, cx);
            }
            13 => {
                assert!(pane.probe(c"WB-SHELL-READY", c"WB-SHELL-ERROR", false));
                eprintln!("Manual CLI returned=true stale_refused=true shell_clean=true");
                cx.quit();
            }
            _ => {}
        }
        true
    }
}
