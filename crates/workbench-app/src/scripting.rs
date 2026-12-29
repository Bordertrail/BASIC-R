use super::*;
use ghostty_host::{
    scripting::{Details, Request},
    titles,
};
use workbench_core::split::Side;

pub(super) fn install(engine: ghostty_host::WeakEngine, fallback: PathBuf, cx: &mut App) {
    let (tx, rx) = async_channel::bounded(32);
    ghostty_host::scripting::install(move |req| tx.try_send(req).is_ok());
    cx.spawn(async move |cx| {
        while let Ok(req) = rx.recv().await {
            let Some(info) = req.details() else { continue };
            if info
                .directory
                .as_ref()
                .is_some_and(|dir| !dir.is_absolute() || !dir.is_dir())
            {
                continue;
            }
            if &info.code == b"Quik" {
                let Some(engine) = engine.upgrade() else {
                    continue;
                };
                cx.update(|cx| quick_terminal::show(engine, fallback.clone(), cx));
                for _ in 0..60 {
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                    if cx.update(|cx| {
                        projects::all_windows(cx).into_iter().any(|h| {
                            h.update(cx, |s, w, _| {
                                if !titles::quick_host(w) || !titles::quick_visible() {
                                    return false;
                                }
                                let Some(deck) = s.deck() else { return false };
                                deck.publish_tab(w);
                                req.finish(w, None);
                                true
                            })
                            .unwrap_or(false)
                        })
                    }) {
                        break;
                    }
                }
                continue;
            }
            let target = cx.update(|cx| {
                projects::all_windows(cx).into_iter().find(|h| {
                    h.update(cx, |_, w, _| req.matches(w, None))
                        .unwrap_or(false)
                })
            });
            if info.targeted && target.is_none() {
                continue;
            }
            if !matches!(&info.code, b"NWin" | b"NTab") {
                if let Some(h) = target {
                    let _ = h.update(cx, |s, w, cx| s.script_action(&req, info, w, cx));
                }
                continue;
            }
            let Some(engine) = engine.upgrade() else {
                break;
            };
            let (parent, dir) = if let Some(h) = target {
                let Ok(Some((parent, dir))) = h.update(cx, |s, w, _| {
                    // The quick terminal cannot join a native tab group.
                    // BASIC creates a standalone ordinary window for this case.
                    let attach = &info.code == b"NTab" && !titles::quick_host(w);
                    if s.modal.is_some() || (attach && !ordinary::allow_tab(w)) {
                        return None;
                    }
                    Some((
                        if attach {
                            Some(titles::parent(w)?)
                        } else {
                            None
                        },
                        s.deck()
                            .and_then(|d| d.directory())
                            .unwrap_or_else(|| s.session.root.clone()),
                    ))
                }) else {
                    continue;
                };
                (parent, dir)
            } else {
                (
                    None,
                    std::env::home_dir().unwrap_or_else(|| fallback.clone()),
                )
            };
            let Ok(session) =
                Session::open(Some(info.directory.unwrap_or(dir)), fallback.clone(), None)
            else {
                continue;
            };
            let shell = engine.for_directory(&session.root);
            let pending = cx.update(|cx| {
                ordinary::open(
                    session,
                    Some(ordinary::Initial::Script(req.clone())),
                    shell,
                    parent,
                    cx,
                )
            });
            let Ok(h) = pending.await else { continue };
            // AppKit adds native tabs asynchronously after the first rendered frame.
            for _ in 0..60 {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                if h.update(cx, |s, w, _| {
                    if req.details().is_none() {
                        return true;
                    }
                    if parent.is_some() && titles::tab_index(w) < 1 {
                        return false;
                    }
                    s.shells[0].publish_tab(w);
                    req.finish(w, None);
                    true
                })
                .unwrap_or(true)
                {
                    break;
                }
            }
        }
    })
    .detach()
}
impl Workbench {
    fn script_action(
        &mut self,
        req: &Request,
        info: Details,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() || self.git.writing || !req.matches(w, None) {
            return;
        }
        if matches!(&info.code, b"ClWn" | b"ClTb") {
            if self.unsaved() || self.source.composing() || self.editor.saving {
                return;
            }
            if &info.code == b"ClWn" {
                let ids = Self::group_ids(false, w, cx);
                if ids.iter().any(|id| {
                    *id != w.window_handle().window_id()
                        && projects::all_windows(cx)
                            .iter()
                            .find(|h| h.window_id() == *id)
                            .and_then(|h| h.read(cx).ok())
                            .is_none_or(|s| {
                                s.unsaved()
                                    || s.source.composing()
                                    || s.editor.saving
                                    || s.git.writing
                                    || s.modal.is_some()
                            })
                }) {
                    return;
                }
                self.finish_close(false, ids, w, cx);
            } else {
                self.close_authorized(w, cx);
            }
            req.finish(w, None);
            return;
        }
        let Some(focus) = self
            .inspector_panes()
            .find(|p| req.matches(w, Some(p)))
            .map(|p| p.view.focus_handle(cx))
        else {
            return;
        };
        if !self.focus_service_leaf(&focus, w, cx) {
            if titles::quick_host(w) && !titles::quick_visible() {
                titles::quick_present(w, true);
                cx.defer(menu::refresh);
            } else {
                w.activate_window();
            }
            focus.focus(w, cx);
            if let Some(d) = self.deck_mut() {
                d.select_focus(&focus, cx);
            }
        }
        match &info.code {
            b"Fcus" => cx.notify(),
            b"Splt" => {
                let side = match &info.direction {
                    b"GSrt" => Side::Right,
                    b"GSlf" => Side::Left,
                    b"GSup" => Side::Up,
                    b"GSdn" => Side::Down,
                    _ => return,
                };
                let Some(d) = self.deck() else { return };
                let count = d.leaves().count();
                self.split_configured(splits::Operation::Add(side), Some(req), w, cx);
                let Some(d) = self.deck() else { return };
                if d.leaves().count() != count + 1 {
                    return;
                }
                d.publish_tab(w);
                req.finish(w, Some(d));
                return;
            }
            b"Clos" => {
                if self.tools.visible {
                    if !self.close_service(true, w, cx) {
                        return;
                    }
                } else if self.deck().is_some_and(Deck::multiple) {
                    self.split(splits::Operation::Remove, w, cx);
                    let Some(d) = self.deck() else { return };
                    if d.leaves().any(|p| req.matches(w, Some(p))) {
                        return;
                    }
                    d.publish_tab(w);
                } else if self.mode == Mode::Ordinary {
                    self.close_authorized(w, cx)
                } else if let Some(i) = self.pages.selected {
                    if self.source.composing() || self.editor.saving {
                        return;
                    }
                    let Some(plan) = self.pages.plan(i + 2, page_close::Scope::Single) else {
                        return;
                    };
                    self.finish_pages(plan, w, cx);
                } else if self.terminals.tabs[self.active].id != 0 {
                    self.remove_terminal(self.terminals.tabs[self.active].id, w, cx)
                } else {
                    return;
                }
            }
            _ => return,
        }
        req.finish(w, None)
    }
}

#[cfg(debug_assertions)]
impl Workbench {
    pub(super) fn intent_check(&mut self, step: u32, cx: &mut Context<Self>) {
        unsafe extern "C" {
            fn wb_intent_probe(phase: i32) -> i32;
        }
        let probe = |phase| unsafe { wb_intent_probe(phase) };
        let state = probe(0);
        let policy = |mode: &str, custom: bool| {
            let path = self.session.root.join(".git/shortcuts.conf");
            let commands = if custom {
                "command-palette-entry = title:1 自定义,description:第一个,action:text:WB:ONE\n\
                 command-palette-entry = title:2 自定义,description:第二个,action:text:WB:TWO\n"
            } else {
                ""
            };
            std::fs::write(
                &path,
                format!(
                    "macos-shortcuts = {mode}\nmacos-applescript = false\ncopy-on-select = none\n{commands}"
                ),
            )
            .unwrap();
            self.engine
                .update_style(&Default::default(), None, Some(&path))
                .is_some()
        };
        let ok = match step {
            1 => policy("deny", false) && probe(1) == 1,
            3 => state == 100 && policy("allow", true) && probe(2) == 1,
            12 => {
                state == 100
                    && self.shells[self.active]
                        .terminal_command(ghostty_host::TerminalCommand::ToggleReadOnly)
            }
            15 => self.shells[self.active].locked() && policy("allow", false) && probe(3) == 1,
            19 => state == 100 && probe(5) == 1,
            55 => state == 100 && probe(4) == 1,
            80 => {
                if state == 100 {
                    eprintln!(
                        "Intents denied=true input=true split=true stale=true locked=true quick=true window=true tab=true environment=true"
                    );
                }
                cx.quit();
                return;
            }
            _ => state >= 0,
        };
        if !ok {
            eprintln!("Intent failure step={step} state={state}");
            cx.quit();
        }
    }
}
