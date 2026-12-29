use super::*;

struct Second;
impl Render for Second {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child("Git")
    }
}
struct Secondary(WindowHandle<Second>);
impl Global for Secondary {}

impl Workbench {
    pub(crate) fn git_foreground_probe(
        &mut self,
        n: u32,
        retry: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        assert!(self.mode == Mode::EditTest);
        let root = self.session.root.clone();
        let file = root.join("编辑.txt");
        let has = |needle: &str| {
            self.git
                .preview
                .as_ref()
                .is_some_and(|p| p.text.contains(needle))
        };
        if retry.is_multiple_of(20) {
            eprintln!(
                "Git switch n={n} retry={retry} active={} loading={} repo={} visible={} key={}",
                w.is_window_active(),
                self.git.loading,
                self.git.repo.is_some(),
                self.git.visible,
                self.shells[0].fixture_key_target_ready()
            );
        }
        if matches!(n, 2 | 4 | 5 | 8) && !w.is_window_active() {
            if retry == 10 {
                cx.activate(true);
                w.activate_window();
            }
            return false;
        }
        match n {
            1 => {
                let git = |args: &[&str]| super::super::list_probe::git_text(&root, args);
                git(&["config", "--local", "user.name", "Fixture"]);
                git(&["config", "--local", "user.email", "fixture@example.invalid"]);
                git(&["add", "--", "编辑.txt"]);
                git(&["commit", "-qm", "base"]);
                std::fs::write(file, "foreground-one\n").unwrap();
                self.act(Op::Git, w, cx);
            }
            2 => {
                if self.git.loading || !w.is_window_active() {
                    return false;
                }
                self.switch_page(Page::Changes, w, cx);
            }
            3 => {
                if self.git.loading {
                    return false;
                }
                let Some(i) = self
                    .git
                    .repo
                    .as_ref()
                    .and_then(|r| r.status.changes.iter().position(|c| c.path == "编辑.txt"))
                else {
                    return false;
                };
                self.select_git(i, false, cx);
            }
            4 => {
                if !has("+foreground-one") || !w.is_window_active() {
                    return false;
                }
                if std::env::var_os("WB_SCREENSHOTS").is_some() {
                    crate::prepare_snapshot(w, cx);
                    self.engine
                        .fixture_screenshot(&self.shells[0], c"git-before-background");
                }
            }
            5 => {
                let bounds = Bounds::centered(None, size(px(420.), px(220.)), cx);
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        ..Default::default()
                    },
                    |w, cx| {
                        cx.set_global(Secondary(w.window_handle().downcast::<Second>().unwrap()));
                        w.activate_window();
                        cx.new(|_| Second)
                    },
                )
                .detach();
            }
            6 => {
                let Some(other) = cx.try_global::<Secondary>().map(|s| s.0) else {
                    return false;
                };
                if w.is_window_active()
                    || !other.update(cx, |_, w, _| w.is_window_active()).unwrap()
                {
                    if retry == 10 {
                        cx.activate(true);
                        other.update(cx, |_, w, _| w.activate_window()).unwrap();
                    }
                    return false;
                }
                std::fs::write(file, "foreground-two\n").unwrap();
                eprintln!("Git background first=false second=true");
            }
            7 => {
                if w.is_window_active() || !has("+foreground-one") {
                    return false;
                }
                self.quick.pending = None;
                w.activate_window();
            }
            8 => {
                if !w.is_window_active() || self.quick.pending.is_none() {
                    return false;
                }
                eprintln!("Git activation invalidated=true");
            }
            9 => {
                if !w.is_window_active() || self.reload_pending_status(cx) || self.quick.loading {
                    return false;
                }
                assert!(
                    self.git
                        .repo
                        .as_ref()
                        .zip(self.quick.repo.as_ref())
                        .is_some_and(|(a, b)| a.status == b.status)
                );
                self.apply_git_refresh(cx);
            }
            10 => {
                if !has("+foreground-two") || has("foreground-one") || self.git.loading {
                    return false;
                }
                self.apply_git_refresh(cx);
                assert!(!self.git.loading);
                if std::env::var_os("WB_SCREENSHOTS").is_some() {
                    crate::prepare_snapshot(w, cx);
                    self.engine
                        .fixture_screenshot(&self.shells[0], c"git-after-activation");
                }
            }
            11 => {
                let other = cx.global::<Secondary>().0;
                other.update(cx, |_, w, _| w.remove_window()).unwrap();
                eprintln!("Git foreground same_status=true refreshed=true once=true");
                w.remove_window();
            }
            _ => unreachable!(),
        }
        true
    }
}
