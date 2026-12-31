use super::*;
use ghostty_host::titles::{self, ProjectFocus};

struct WatchedIndex(std::sync::Weak<workbench_services::search::FileIndex>);
impl Global for WatchedIndex {}

impl Browser {
    fn watching(&self) -> bool {
        (self.events.is_some() || self.watch.is_some()) && self.paused.is_none() && !self.detached
    }
    fn released(&self) -> bool {
        self.detached && self.events.is_none() && self.watch.is_none()
    }
    fn has_path(&self, name: &str) -> bool {
        self.rows.iter().any(|r| r.path == Path::new(name))
    }
}
impl Workbench {
    pub(crate) fn probe_monitor(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let root = self.session.root.clone();
        let child = root.join("子项目");
        let file = Path::new("监测.txt");
        let disk = root.join(file);
        let peer = projects::windows(cx)
            .into_iter()
            .find(|h| h.read(cx).is_ok_and(|s| s.session.root == child));
        let state = &self.browser;
        let focus = titles::project_focus(w);
        let active = focus == ProjectFocus::Owner && w.is_window_active();
        match n {
            1 => {
                if !active || !state.watching() || state.loading {
                    return false;
                }
                std::fs::write(&disk, "初稿").unwrap();
                self.visit(file.into(), None, w, cx);
            }
            2 => {
                if state.loading
                    || !state.document.as_ref().is_some_and(|doc| doc.path == file)
                    || self.source.text().as_deref() != Some("初稿")
                {
                    return false;
                }
                self.source.load("本地编辑");
                self.act(Op::Reload, w, cx);
                assert!(self.modal == Some(Modal::Unsaved));
            }
            3 => {
                if !state.watching()
                    || !titles::fixture_quit_alert(w, 3)
                    || focus != ProjectFocus::Owner
                {
                    return false;
                }
                std::fs::write(&disk, "磁盘变化").unwrap();
            }
            4 => {
                if !state.watching()
                    || !matches!(state.external, Some(Ok(())))
                    || !self.unsaved()
                    || !titles::fixture_quit_alert(w, 3)
                    || self.source.text().as_deref() != Some("本地编辑")
                {
                    return false;
                }
                eprintln!("Monitor sheet_live=true draft=true");
                titles::close_prompt(w, titles::ClosePrompt::TestCancel);
            }
            5 => {
                if !active || self.modal.is_some() || !self.unsaved() {
                    return false;
                }
                let index = self.finder.fixture_index(&root);
                assert!(index.upgrade().is_some());
                cx.set_global(WatchedIndex(index));
                self.switch(Some(child), w, cx);
            }
            6 => {
                let Some(peer) = peer else {
                    return false;
                };
                if focus != ProjectFocus::Other
                    || !state.released()
                    || cx.global::<WatchedIndex>().0.upgrade().is_some()
                    || !state
                        .paused
                        .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
                    || !peer.read(cx).is_ok_and(|s| s.browser.watching())
                {
                    return false;
                }
                eprintln!("Monitor old_filename_index_released=true");
                std::fs::write(root.join("后台新增"), "data").unwrap();
                w.activate_window();
            }
            7 => {
                let Some(peer) = peer else {
                    return false;
                };
                if !active
                    || !state.watching()
                    || !state.has_path("后台新增")
                    || !self.unsaved()
                    || !peer.read(cx).is_ok_and(|s| s.browser.released())
                {
                    return false;
                }
                eprintln!("Monitor switched=true old_released=true returned=true");
                self.show_tools(true, w, cx);
            }
            8 => {
                if !self.tools.visible || state.detached || state.paused.is_none() {
                    return false;
                }
                std::fs::write(root.join("工具页期间"), "data").unwrap();
            }
            9 => {
                if !state.released()
                    || !state
                        .paused
                        .is_some_and(|t| t.elapsed() >= Duration::from_secs(5))
                {
                    return false;
                }
                assert!(!state.has_path("工具页期间"));
                self.show_tools(false, w, cx);
            }
            10 => {
                let Some(peer) = peer else {
                    return false;
                };
                if !active || !state.watching() || !state.has_path("工具页期间") {
                    return false;
                }
                eprintln!("Monitor tools_pause=true released_after_five=true resumed=true");
                let _ = peer.update(cx, |_, v, _| v.minimize_window());
            }
            11 => {
                let Some(peer) = peer else {
                    return false;
                };
                if !active
                    || !peer
                        .update(cx, |_, v, _| titles::fixture_miniaturized(v))
                        .unwrap_or(false)
                {
                    return false;
                }
                if !titles::fixture_visibility(w, 1) {
                    return false;
                }
            }
            12 => {
                let Some(peer) = peer else {
                    return false;
                };
                if focus != ProjectFocus::Inactive
                    || !titles::fixture_visibility(w, 2)
                    || !peer
                        .update(cx, |_, v, _| titles::fixture_visibility(v, 5))
                        .unwrap_or(false)
                    || state.paused.is_none()
                {
                    return false;
                }
                std::fs::write(root.join("隐藏期间"), "hidden").unwrap();
                if !titles::fixture_visibility(w, 3) {
                    return false;
                }
            }
            13 => {
                let Some(peer) = peer else {
                    return false;
                };
                if !active
                    || !titles::fixture_visibility(w, 4)
                    || !state.watching()
                    || !peer
                        .update(cx, |_, v, _| titles::fixture_miniaturized(v))
                        .unwrap_or(false)
                    || !state.has_path("隐藏期间")
                    || self.source.text().as_deref() != Some("本地编辑")
                    || std::fs::read_to_string(&disk).as_deref().ok() != Some("磁盘变化")
                {
                    return false;
                }
                eprintln!("Monitor hidden=true restored=true minimized_unchanged=true");
                projects::close_all(self, cx);
            }
            _ => return false,
        }
        eprintln!("Monitor reached step={n} focus={focus:?}");
        true
    }
}
