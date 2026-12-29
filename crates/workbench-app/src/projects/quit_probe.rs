//! Drive only the isolated project windows created by check.py. Exercise
//! NSApplication.terminate independently of the GPUI Quit menu action.
use super::*;
use ghostty_host::titles::{self, ClosePrompt::*};

fn with_peer(
    cx: &mut App,
    path: &Path,
    f: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>) -> bool,
) -> bool {
    windows(cx)
        .into_iter()
        .find(|h| h.read(cx).is_ok_and(|s| s.session.root == path))
        .and_then(|h| h.update(cx, f).ok())
        .unwrap_or(false)
}

fn select(s: &Workbench, w: &Window, kind: i32, answer: titles::ClosePrompt) -> bool {
    if s.modal
        != Some(if kind == 3 {
            Modal::Unsaved
        } else {
            Modal::Quit
        })
        || !titles::fixture_quit_alert(w, kind)
    {
        return false;
    }
    titles::close_prompt(w, answer);
    true
}

impl Workbench {
    pub(crate) fn quit_probe(
        &mut self,
        scenario: &str,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.engine.fixture_pending() {
            return false;
        }
        let root = self.session.root.clone();
        let one = root.join("子项目");
        let two = root.join("另一路/子项目");
        let file = one.join("保存.txt");
        let draft = "退出前的草稿😀\n";
        let recent = cx.global::<WorkspaceCatalog>().0.recent().to_vec();
        let live = windows(cx).len();
        let active = w.is_window_active() && cx.active_window() == Some(w.window_handle());
        // The background variant exercises the same OS request without
        // making acceptance assertions about keyboard focus.
        let background = scenario == "quit-background";
        let scenario = if background { "quit-dialog" } else { scenario };
        match (scenario, n) {
            ("quit-dialog", 1) => {
                if (!background && !active) || !self.shells.iter().any(Deck::busy) {
                    return false;
                }
                self.visit("子项目/保存.txt".into(), None, w, cx);
            }
            ("quit-dialog", 2) => {
                if !self
                    .browser
                    .document
                    .as_ref()
                    .is_some_and(|d| d.text == "disk")
                {
                    return false;
                }
                self.source.load(draft);
                self.act(Op::Review, w, cx);
            }
            ("quit-dialog", 3) => {
                if !self.review_ready(cx) || !titles::attached_sheet(w) {
                    return false;
                }
                titles::fixture_request_quit();
            }
            ("quit-dialog", 4) => {
                if !titles::fixture_quit_alert(w, 3) {
                    return false;
                }
                titles::fixture_request_quit();
            }
            ("quit-dialog", 5) => {
                if !titles::fixture_quit_alert(w, 3)
                    || self.modal != Some(Modal::Unsaved)
                    || self.source.text().as_deref() != Some(draft)
                    || !self.unsaved()
                {
                    eprintln!(
                        "Quit repeat alert={} attached={} prompt={} draft={} dirty={} modal={} focus={:?}",
                        titles::fixture_quit_alert(w, 3),
                        titles::attached_sheet(w),
                        self.modal == Some(Modal::Unsaved),
                        self.source.text().as_deref() == Some(draft),
                        self.unsaved(),
                        self.modal.is_some(),
                        titles::project_focus(w)
                    );
                    return false;
                }
                return select(self, w, 3, TestCancel);
            }
            ("quit-dialog", 6) => {
                if (!background && !active)
                    || self.modal.is_some()
                    || titles::attached_sheet(w)
                    || !self.unsaved()
                    || self.source.text().as_deref() != Some(draft)
                {
                    return false;
                }
                self.act(Op::Quit, w, cx);
            }
            ("quit-dialog", 7) => return select(self, w, 3, TestDiscard),
            ("quit-dialog", 8) => {
                if std::fs::read_to_string(&file).as_deref().ok() != Some("disk")
                    || !select(self, w, 1, TestClose)
                {
                    return false;
                }
                eprintln!(
                    "Quit sheet=true duplicate_ignored=true cancel_intact=true discard_preserved_disk=true focus_checked={}",
                    !background
                );
            }
            ("quit-reopen", 1) => {
                let Some(parent) = root.parent() else {
                    return false;
                };
                if live != 2
                    || recent != [parent.to_owned(), root.clone()]
                    || !active
                    || !self.shells[0].ready()
                    || std::fs::read_to_string(root.join("保存.txt"))
                        .as_deref()
                        .ok()
                        != Some(draft)
                    || !with_peer(cx, parent, |s, _, _| {
                        s.shells.iter().all(|d| d.fixture_pid() != 0)
                    })
                {
                    return false;
                }
                eprintln!("Quit reopened=true active=true draft=true order=true");
                close_all(self, cx);
            }
            ("quit-review", 1) => {
                if !active || !self.shells.iter().any(Deck::busy) {
                    return false;
                }
                titles::fixture_request_quit();
            }
            ("quit-review", 2) => {
                if !titles::fixture_quit_alert(w, 1) {
                    return false;
                }
                self.engine.fixture_window(w, c"quit-single");
            }
            ("quit-review", 3) => return select(self, w, 1, TestCancel),
            ("quit-review", 4) => {
                if self.modal.is_some() || !active || !self.shells[0].ready() {
                    return false;
                }
                eprintln!("Quit system=true single=true cancelled=true focus=true");
                self.switch(Some(one), w, cx);
            }
            ("quit-review", 5) => {
                return with_peer(cx, &one, |s, v, cx| {
                    if !v.is_window_active() || !s.shells.iter().any(Deck::busy) {
                        return false;
                    }
                    s.visit("保存.txt".into(), None, v, cx);
                    true
                });
            }
            ("quit-review", 6) => {
                if !with_peer(cx, &one, |s, _, _| {
                    if !s
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.path == Path::new("保存.txt"))
                    {
                        return false;
                    }
                    s.source.load(draft);
                    s.unsaved()
                }) {
                    return false;
                }
                w.activate_window();
            }
            ("quit-review", 7) => {
                if !active || self.modal.is_some() {
                    return false;
                }
                assert!(titles::test_perform_close(w));
            }
            ("quit-review", 8) => {
                return with_peer(cx, &one, |s, v, _| {
                    if !s.unsaved() || !titles::fixture_quit_alert(v, 3) {
                        return false;
                    }
                    s.engine.fixture_window(v, c"quit-unsaved");
                    true
                });
            }
            ("quit-review", 9) => {
                return with_peer(cx, &one, |s, v, _| select(s, v, 3, TestCancel));
            }
            ("quit-review", 10) => {
                if !with_peer(cx, &one, |s, _, _| s.modal.is_none() && s.unsaved()) {
                    return false;
                }
                self.act(Op::Quit, w, cx);
            }
            ("quit-review", 11) => {
                return with_peer(cx, &one, |s, v, _| {
                    if !s.unsaved()
                        || s.source.text().as_deref() != Some(draft)
                        || std::fs::read_to_string(&file).as_deref().ok() != Some("disk")
                    {
                        return false;
                    }
                    select(s, v, 3, TestClose)
                });
            }
            ("quit-review", 12) => {
                return with_peer(cx, &one, |s, v, _| {
                    if s.unsaved()
                        || std::fs::read_to_string(&file).as_deref().ok() != Some(draft)
                        || !titles::fixture_quit_alert(v, 2)
                    {
                        return false;
                    }
                    eprintln!(
                        "Quit red=true peer=true cancel_preserved=true save_resumed=true disk=true"
                    );
                    s.engine.fixture_window(v, c"quit-review");
                    true
                });
            }
            ("quit-review", 13) => {
                return with_peer(cx, &one, |s, v, _| select(s, v, 2, TestCancel));
            }
            ("quit-review", 14 | 19) => {
                return with_peer(cx, &one, |s, v, cx| {
                    if live != 2
                        || !v.is_window_active()
                        || s.modal.is_some()
                        || !s.shells.iter().any(Deck::busy)
                        || recent.last() != Some(&one)
                    {
                        return false;
                    }
                    // Dispatch after the driver returns its own window to GPUI.
                    cx.defer(|cx| cx.dispatch_action(&Quit));
                    true
                });
            }
            ("quit-review", 15 | 20) => {
                return with_peer(cx, &one, |s, v, _| select(s, v, 2, TestClose));
            }
            ("quit-review", 16 | 21) => {
                return with_peer(cx, &one, |s, v, _| select(s, v, 1, TestClose));
            }
            ("quit-review", 17) => {
                if live != 1 || recent != [root] {
                    return false;
                }
                return select(self, w, 1, TestCancel);
            }
            ("quit-review", 18) => {
                if self.modal.is_some() || live != 1 || !active || !self.shells[0].ready() {
                    return false;
                }
                eprintln!("Quit review_cancelled=true closed_one=true remaining=true");
                self.switch(Some(one), w, cx);
            }
            ("quit-review", 22) => {
                if live != 1 || !select(self, w, 1, TestClose) {
                    return false;
                }
                eprintln!("Quit accepted=true reviewed=2");
            }
            ("quit-direct", 1) => {
                if !active || !self.shells.iter().any(Deck::busy) {
                    return false;
                }
                self.switch(Some(one), w, cx);
            }
            ("quit-direct", 2) => {
                if !with_peer(cx, &one, |s, v, _| {
                    v.is_window_active() && s.shells.iter().any(Deck::busy)
                }) {
                    return false;
                }
                w.activate_window();
            }
            ("quit-direct", 3 | 8) => {
                if !active || self.modal.is_some() || recent.last() != Some(&root) {
                    return false;
                }
                if n == 8 {
                    assert!(titles::test_perform_close(w));
                } else {
                    self.act(Op::Quit, w, cx);
                }
            }
            ("quit-direct", 4) => {
                if !titles::fixture_quit_alert(w, 2) {
                    return false;
                }
                if !with_peer(cx, &one, |s, v, cx| {
                    s.switch(Some(two.clone()), v, cx);
                    true
                }) {
                    return false;
                }
            }
            ("quit-direct", 5) => {
                if live != 3
                    || !with_peer(cx, &two, |s, v, _| {
                        v.is_window_active() && s.shells.iter().any(Deck::busy)
                    })
                {
                    return false;
                }
                return select(self, w, 2, TestDiscard);
            }
            ("quit-direct", 6) => {
                if self.modal.is_some() || live != 3 {
                    return false;
                }
                w.activate_window();
            }
            ("quit-direct", 7) => {
                if !active || recent != [one, two, root] {
                    return false;
                }
                eprintln!("Quit changed_window_set=true stale_rejected=true live=3");
            }
            ("quit-direct", 9) => {
                if live != 3 || !select(self, w, 2, TestDiscard) {
                    return false;
                }
                eprintln!("Quit direct=true processes=true");
            }
            _ => return false,
        }
        true
    }
}
