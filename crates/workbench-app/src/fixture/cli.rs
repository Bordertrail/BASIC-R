//! Local CLI regressions. Only compiled into the debug window harness.
use super::*;

impl Workbench {
    pub(crate) fn check_question(
        &mut self,
        step: &mut u32,
        retries: &mut u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *step == 0 {
            // Refuse this fixture outside its private test profile. Only fixed
            // strings are used. Never take input from the clipboard or user.
            let profile = std::env::var_os("CODEX_HOME").map(PathBuf::from);
            let port = std::env::var("WB_CLI_QUESTION")
                .ok()
                .and_then(|p| p.parse::<u16>().ok());
            let local = profile.zip(port).is_some_and(|(p, port)| {
                p.file_name().is_some_and(|s| s == "codex")
                    && p.canonicalize()
                        .ok()
                        .is_some_and(|p| p.parent() == self.session.root.parent())
                    && !p.join("auth.json").exists()
                    && std::fs::read_to_string(p.join("config.toml")).is_ok_and(|config| {
                        config.contains("model_provider = \"local_test\"")
                            && config
                                .contains(&format!("base_url = \"http://127.0.0.1:{port}/v1\""))
                    })
            });
            if !local || std::env::var_os("WB_LOCAL_COMPOSER").is_none() {
                w.remove_window();
                return;
            }
            self.act(Op::Tab(2), w, cx);
            *step += 1;
            return;
        }
        *retries += 1;
        if *retries > 160 || self.active != 2 || self.shells.len() != 3 {
            eprintln!(
                "CLI question stopped step={step} active={} verified={}",
                self.active, self.verified
            );
            w.remove_window();
            return;
        }
        let t = &self.shells[2];
        let Some(path) = self.cli.as_deref() else {
            return;
        };
        if *step == 1 {
            if t.session_footer().is_none() || !t.codex_visible() || !self.verified {
                return;
            }
            self.cli_probe_target = t.draft_target(&self.engine, path);
        }
        let Some(target) = self.cli_probe_target else {
            return;
        };
        if t.observed_process(path) != Some(target.process()) || !t.fixture_local_responder() {
            return;
        }
        let visible = |needle| {
            t.probe(needle, c"\u{f702}", false)
                && t.probe(c"", c"\u{f703}", false)
                && t.probe(c"", c"\u{f701}", false)
        };
        let action = match *step {
            1 => c"plan",
            2 if visible(c"/plan") => c"enter",
            3 if visible(c"Plan mode") && !visible(c"/plan") => c"prompt",
            4 if visible(c"wb-local-question-fixture") => c"enter",
            5 if visible(c"WB-Q1-MARK") => c"shift-left",
            6 if visible(c"WB-Q1-MARK") => c"shift-right",
            7 if visible(c"WB-Q1-MARK") => c"right",
            8 if visible(c"WB-Q2-MARK") => c"left",
            9 if visible(c"WB-Q1-MARK") => c"shift-down",
            10 if visible(c"› 2. Beta1") => c"enter",
            11 if visible(c"WB-Q2-MARK") => c"enter",
            12 if visible(c"WB-ANSWERS-OK") => {
                if self.shells[..2]
                    .iter()
                    .all(|p| p.probe(c"", c"wb-local-question-fixture", false))
                {
                    eprintln!("CLI question arrows=true shift=true answers=true isolated=true");
                }
                w.remove_window();
                return;
            }
            _ => return,
        };
        if t.fixture_question_key(action) {
            eprintln!("CLI question key step={step}");
            *step += 1;
            *retries = 0;
        }
    }

    pub(crate) fn check_cli(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let local = std::env::var_os("WB_LOCAL_COMPOSER").is_some();
        match step {
            1 => self.act(Op::Tab(2), w, cx),
            2..=9 if self.shells.len() != 3 || self.shells[2].exited() => {
                eprintln!("CLI launch failed {}", self.notice);
                w.remove_window();
            }
            10 => {
                if self.shells.len() != 3 || !self.shells[2].codex_visible() || !self.verified {
                    eprintln!("CLI target={} tui=false", self.verified);
                    w.remove_window();
                    return;
                }
                let path = self.cli.as_deref().unwrap();
                let Some(id) = self.shells[2].draft_target(&self.engine, path) else {
                    w.remove_window();
                    return;
                };
                if self.shells[1].insert_draft(&self.engine, path, id, "拒绝普通终端")
                    || self.shells[2].insert_draft(
                        &self.engine,
                        std::path::Path::new("/bin/sh"),
                        id,
                        "拒绝路径不匹配",
                    )
                    || self.shells[2].insert_draft(&self.engine, path, id, "拒绝换行\r")
                {
                    w.remove_window();
                    return;
                }
                self.cli_probe_target = Some(id);
                #[cfg(debug_assertions)]
                self.probe_checkpoint(true);
                eprintln!("CLI target=true tui=true guarded=true");
                self.act(Op::Draft, w, cx);
                self.act(Op::Escape, w, cx);
                if self.modal.is_some() || !self.notice.is_empty() {
                    w.remove_window();
                    return;
                }
                self.act(Op::Draft, w, cx);
                self.act(Op::Copy, w, cx);
                if self.notice != tr("已复制草稿") {
                    w.remove_window();
                    return;
                }
                eprintln!("CLI cancel=true private_copy=true");
                self.act(Op::Tab(1), w, cx);
            }
            11 => {
                if self.verified || self.active != 1 {
                    w.remove_window();
                    return;
                }
                self.act(Op::Tab(2), w, cx);
            }
            12 => {
                if !self.verified || !self.shells[2].codex_visible() {
                    w.remove_window();
                    return;
                }
                if local {
                    self.tools.visible = true;
                    self.shells[2].show(false);
                    self.act(Op::Draft, w, cx);
                    eprintln!("CLI session_visible={}", self.draft_target.is_some());
                    self.draft = "Workbench草稿验证42".into();
                    self.act(Op::Insert, w, cx);
                    eprintln!("CLI local queued={}", self.modal.is_none());
                    if self.modal.is_none() && !self.tools.visible && self.active == 2 {
                        eprintln!("CLI task_primary=true returned=true");
                    }
                    return;
                }
                if !self
                    .cli
                    .as_deref()
                    .is_some_and(|p| self.shells[2].interrupt_test(p))
                {
                    w.remove_window();
                }
            }
            17 if local => {
                if self.modal.is_none()
                    && self.shells[2].probe(c"Workbench草稿验证42", c"拒绝", false)
                {
                    eprintln!("CLI composer=true inserted=true preserved=true");
                }
                self.act(Op::Tab(3), w, cx);
            }
            44 if local => {
                let path = self.cli.as_deref().unwrap();
                let a = &self.shells[2];
                let Some(b) = self.shells.get(3) else {
                    w.remove_window();
                    return;
                };
                let Some(first) = a.draft_target(&self.engine, path) else {
                    w.remove_window();
                    return;
                };
                eprintln!(
                    "CLI second_verified={} second_footer={}",
                    self.verified,
                    b.session_footer().is_some()
                );
                if !self.verified
                    || a.session_footer().is_none()
                    || b.session_footer().is_none()
                    || a.session_footer() == b.session_footer()
                    || b.insert_draft(&self.engine, path, first, "拒绝跨进程")
                    || !b.probe(c"", c"Workbench草稿验证42", false)
                {
                    w.remove_window();
                    return;
                }
                self.act(Op::Draft, w, cx);
                self.draft = "第二会话草稿84".into();
                if let Some((_, session)) = &mut self.draft_target {
                    *session = self.shells[2].session_footer().unwrap_or_default();
                }
                self.act(Op::Insert, w, cx);
                if self.modal != Some(Modal::Draft) || self.draft_target.is_some() {
                    w.remove_window();
                    return;
                }
                self.act(Op::Escape, w, cx);
                self.collect_item(basket::Item::diff("a.rs", "+中文"), cx);
                self.act(Op::Basket, w, cx);
            }
            #[cfg(debug_assertions)]
            50 if local => {
                self.probe_basket_insert(cx);
            }
            58 if local => {
                if self.basket.request.is_empty()
                    && self.basket.input.is_none()
                    && self.basket.items.len() == 1
                    && self.draft.contains("第二会话草稿84")
                    && self.draft.contains("+中文")
                    && self.shells[3].view.focus_handle(cx).is_focused(w)
                {
                    eprintln!("CLI basket=true request_reset=true retained=true focus=true");
                }
                if self.modal.is_none()
                    && self.shells[3].probe(c"第二会话草稿84", c"Workbench草稿验证42", false)
                    && self.shells[2].probe(c"Workbench草稿验证42", c"第二会话草稿84", false)
                {
                    eprintln!("CLI two_sessions=true stale_refused=true isolated=true");
                }
                self.act(Op::Tab(1), w, cx);
            }
            59 if local => {
                self.act(Op::Draft, w, cx);
                if !self.draft_redirected() || self.draft_tab(&Modal::Draft) != Some(2) {
                    eprintln!("CLI no project target from shell");
                    w.remove_window();
                    return;
                }
                self.act(Op::Escape, w, cx);
                if self.active != 1 || self.modal.is_some() {
                    w.remove_window();
                    return;
                }
                self.act(Op::Draft, w, cx);
                self.draft = "主会话填入63".into();
            }
            60 if local => self.act(Op::Insert, w, cx),
            62 if local => {
                if self.active == 2
                    && self.modal.is_none()
                    && self.shells[2].view.focus_handle(cx).is_focused(w)
                    && self.shells[2].probe(c"主会话填入63", c"第二会话草稿84", false)
                    && self.shells[1].probe(c"", c"主会话填入63", false)
                    && self.shells[3].probe(c"第二会话草稿84", c"主会话填入63", false)
                {
                    eprintln!("CLI shell_primary=true cancel_preserved=true isolated=true");
                }
            }
            63..=65 if local => {
                for pane in &self.shells[2..] {
                    pane.interrupt_test(self.cli.as_deref().unwrap());
                }
            }
            24 if local => {}
            27 if local => {}
            24 | 76 => {
                let cli = self.cli.as_deref().unwrap();
                let old = self.cli_probe_target.unwrap();
                let returned = self.shells[2..].iter().all(|pane| {
                    !pane.exited()
                        && pane.verified(std::path::Path::new("/bin/zsh"))
                        && pane.draft_target(&self.engine, cli).is_none()
                        && !pane.insert_draft(&self.engine, cli, old, "拒绝旧会话草稿")
                });
                if self.verified || !returned {
                    eprintln!(
                        "CLI shell return failed verified={} exited={}",
                        self.verified,
                        self.shells[2].exited()
                    );
                    w.remove_window();
                    return;
                }
                if self.modal.is_some() || self.active != 2 {
                    eprintln!("CLI unexpected state before exit active={}", self.active);
                    w.remove_window();
                    return;
                }
                if local {
                    self.shells.pop();
                }
                #[cfg(debug_assertions)]
                self.probe_checkpoint(false);
                eprintln!("CLI exited=true shell_return=true stale_refused=true");
                self.act(Op::Tab(0), w, cx);
                self.shells.pop();
            }
            27 | 79 => {
                if !self.verified
                    && self.shells.len() == 2
                    && self.shells.iter().all(|p| {
                        p.probe(c"", c"resources/welcome.html", false)
                            && p.probe(c"", c"Workbench草稿验证42", false)
                    })
                {
                    eprintln!("CLI switched=true closed=true shell_clean=true");
                }
                w.remove_window();
            }
            _ => {}
        }
    }
}
