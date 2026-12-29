use super::*;

struct Files(tempfile::TempDir);
impl Global for Files {}
impl Workbench {
    pub(crate) fn terminal_drop_check(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::EditTest || std::env::var_os("WB_DROP_TEST").is_none() {
            return;
        }
        if n == 1 {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("tree#path.txt"), "tree#path.txt").unwrap();
            let pending = configured_shell(&self.engine, dir.path().to_owned(), None, cx).unwrap();
            cx.set_global(Files(dir));
            cx.activate(true);
            cx.spawn(async move |_, _| {
                pending.await.unwrap();
            })
            .detach();
            return;
        }
        if n == 50 {
            if projects::all_windows(cx).len() == 1
                && self.shells.iter().all(|d| d.probe(c"", c"YES_DROP", false))
            {
                eprintln!(
                    "Terminal drop files=true text=true guard=true confirm=true first_click=true split=true"
                );
            }
            w.remove_window();
            return;
        }
        if !matches!(
            n,
            3 | 5 | 7 | 10 | 13 | 14 | 17 | 20 | 23 | 26 | 28 | 30 | 32 | 36 | 37 | 41 | 45
        ) {
            return;
        }
        let dir = cx.global::<Files>().0.path().to_owned();
        let valid = projects::all_windows(cx)
            .into_iter()
            .filter(|h| h.window_id() != w.window_handle().window_id())
            .any(|h| {
                h.update(cx, |s, w, cx| {
                    if s.mode != Mode::Ordinary {
                        return false;
                    }
                    let deck = &s.shells[0];
                    let p = deck.leftmost();
                    eprintln!(
                        "Terminal drop step={n} primary={} focus={} clip={} dialog={}",
                        deck.primary(),
                        p.view.focus_handle(cx).is_focused(w),
                        p.clip_token(),
                        s.modal == Some(Modal::TerminalClipboard)
                    );
                    match n {
                        3 | 30 => {
                            cx.activate(true);
                            w.activate_window();
                            deck.view.focus_handle(cx).focus(w, cx);
                            w.refresh();
                            true
                        }
                        5 | 10 | 14 | 32 | 37 => p.drop_fixture(n, &dir),
                        7 => {
                            p.probe(c"drag\\ 1\\?.md", c"UNUSED_FALLBACK", false)
                                && p.drop_fixture(n, &dir)
                        }
                        13 => {
                            p.drop_fixture(n, &dir)
                                && p.probe(c"TEXT_DROP", c"BLOCKED", false)
                                && p.probe(c"拖入😀", c"REPLACED", false)
                        }
                        17 | 23 => {
                            let expected = if n == 17 { "DENIED_DROP" } else { "YES_DROP" };
                            if s.modal != Some(Modal::TerminalClipboard)
                                || !p.clip_request().is_some_and(|r| r.text.contains(expected))
                            {
                                return false;
                            }
                            s.act(if n == 17 { Op::Escape } else { Op::Confirm }, w, cx);
                            true
                        }
                        20 => {
                            p.probe(c"TEXT_DROP", c"DENIED_DROP", false) && p.drop_fixture(n, &dir)
                        }
                        26 => {
                            let target = p.view.focus_handle(cx);
                            let file = relocate::DragFile {
                                root: s.session.root.clone(),
                                path: "tree#path.txt".into(),
                            };
                            let invalid = relocate::DragFile {
                                root: s.session.root.clone(),
                                path: "../tree#path.txt".into(),
                            };
                            p.probe(c"YES_DROP", c"DENIED_DROP", false)
                                && p.probe(c"第二行", c"REPLACED", false)
                                && !s.drop_tree_file(&invalid, &target, w, cx)
                                && s.drop_tree_file(&file, &target, w, cx)
                        }
                        28 => {
                            if !p.probe(c"tree\\#path.txt", c"REPLACED", false) {
                                return false;
                            }
                            s.split(
                                splits::Operation::Add(workbench_core::split::Side::Right),
                                w,
                                cx,
                            );
                            true
                        }
                        36 | 41 => deck.primary() && p.drop_fixture(n, &dir),
                        45 => {
                            let split = deck.multiple()
                                && deck
                                    .leaves()
                                    .nth(1)
                                    .is_some_and(|other| other.probe(c"", c"YES_DROP", false));
                            if split {
                                s.close_authorized(w, cx);
                            }
                            split
                        }
                        _ => false,
                    }
                })
                .unwrap_or(false)
            });
        if !valid {
            eprintln!("Terminal drop failed step={n}");
            cx.quit();
        }
    }
}
