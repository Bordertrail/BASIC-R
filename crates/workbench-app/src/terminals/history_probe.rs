//! Test-only history comes from an empty local Codex profile. Never type
//! into the composer. Verify the CLI-rendered ID and name for both tabs.
use super::*;

impl Workbench {
    pub(crate) fn history_timeout(&self, step: u32) {
        for (tab, deck) in self.terminals.tabs.iter().zip(&self.shells) {
            let cli = self.cli.as_deref().is_some_and(|p| deck.verified(p));
            eprintln!(
                "CLI history timeout step={step} tab={} active={} running={cli} exited={} footer={} assigned={} title={} missing={} status={:?}",
                tab.id,
                self.terminals.tabs[self.active].id,
                deck.exited(),
                deck.session_footer().is_some(),
                tab.session.is_some(),
                deck.probe(c"会话回放", c"WB-UNEXPECTED", false),
                deck.probe(c"No saved session", c"WB-UNEXPECTED", false),
                deck.status()
            );
        }
    }

    pub(crate) fn probe_cli_history(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let phase = std::env::var("WB_CLI_HISTORY").unwrap();
        let first = phase == "initial";
        let values = std::env::var("WB_HISTORY_IDS").unwrap();
        let ids: Vec<_> = values.split(',').collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        let cli = self.cli.as_deref().unwrap();
        let tab = &self.terminals.tabs[self.active];
        let pane = &self.shells[self.active];
        let labels = [c"会话回放 1", c"会话回放 2"];
        let displayed = || {
            pane.verified(cli)
                && pane.session_footer().as_deref() == Some(ids[tab.id])
                && pane.probe(labels[tab.id], labels[1 - tab.id], false)
        };
        match n {
            0 => {
                assert_eq!(self.shells.len(), 2);
                assert_eq!(self.active, 0);
                for (i, tab) in self.terminals.tabs.iter().enumerate() {
                    assert!(tab.codex && tab.directory == self.session.root);
                    assert_eq!(tab.id, if first { i } else { 1 - i });
                    assert_eq!(tab.session.as_deref(), Some(ids[tab.id]));
                }
                if phase == "early" {
                    // Close as soon as both executables are verified. Do not wait
                    // for a title or footer, type a prompt, or send a turn.
                    if !self.shells.iter().all(|d| d.verified(cli)) {
                        return false;
                    }
                    eprintln!("CLI history preturn=true pinned=true fallback=true");
                    w.remove_window();
                    return true;
                }
                crate::request_fixture_frame(w, cx);
            }
            1 | 3 => {
                if !displayed() {
                    crate::request_fixture_frame(w, cx);
                    return false;
                }
                let target = pane
                    .draft_target(&self.engine, cli)
                    .expect("identified CLI");
                if n == 1 {
                    self.cli_probe_target = Some(target);
                } else {
                    let old = self.cli_probe_target.unwrap();
                    assert_ne!(target.process(), old.process());
                    assert!(!pane.insert_draft(&self.engine, cli, old, "WB-UNEXPECTED"));
                    assert!(pane.probe(labels[tab.id], c"WB-UNEXPECTED", false));
                    eprintln!("CLI history matching=true titles=true isolated=true");
                }
                if first || n == 1 {
                    crate::prepare_snapshot(w, cx);
                    self.engine.fixture_screenshot(
                        pane,
                        if !first {
                            c"history-reopened"
                        } else if n == 1 {
                            c"history-first"
                        } else {
                            c"history-switched"
                        },
                    );
                }
            }
            2 => {
                self.switch_terminal(1, w, cx);
                crate::request_fixture_frame(w, cx);
            }
            4 if first => {
                self.reorder_terminal(1, 0, cx);
                assert_eq!(self.active, 0);
                // Force fresh positive evidence for both tabs. Reordering
                // cannot assign a result to the tab now at its former index.
                for tab in &mut self.terminals.tabs {
                    tab.session = None;
                }
                self.remember_files();
                self.terminals.last_probe = None;
                self.capture_sessions(cx);
                assert!(self.terminals.probing);
            }
            4 => self.switch_terminal(0, w, cx),
            5 if first => {
                if self.terminals.probing {
                    return false;
                }
                for tab in &self.terminals.tabs {
                    assert_eq!(tab.session.as_deref(), Some(ids[tab.id]));
                }
                assert!(displayed());
                // Trigger a close-time lookup independently of live capture.
                // The next process must recover from the actual saved file.
                for tab in &mut self.terminals.tabs {
                    tab.session = None;
                }
                self.remember_files();
                eprintln!("CLI history live=true reordered=true released=true");
                w.remove_window();
            }
            5 => {
                if !displayed() {
                    return false;
                }
                assert_eq!(tab.id, 1);
                eprintln!("CLI history restored=true active=true order=true");
                w.remove_window();
            }
            _ => {}
        }
        true
    }
}
