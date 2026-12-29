use super::*;
use ghostty_host::titles::popover;

impl Workbench {
    pub(crate) fn probe_key_badge(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let p = &self.shells[self.active];
        let focus = p.view.focus_handle(cx);
        let badge = self
            .badges
            .keys
            .iter()
            .find(|v| v.0 == focus)
            .map(|v| v.1.read(cx));
        let Some(other) = self.shells.get(1 - self.active) else {
            return false;
        };
        if other.keys().is_some() {
            return false;
        }
        let button = |top: bool, table: bool| {
            let b = badge?;
            let frame = b.anchor.get();
            if frame.size.width < px(20.)
                || frame.size.height < px(12.)
                || b.top != top
                || b.leaving.is_some()
                || b.pending
                || b.help.is_some()
                || b.settling.is_some()
                || (table && b.keys.tables != ["desk"])
                || (!table && b.keys.sequence != ["⌃X"])
                || b.appeared.elapsed() < Duration::from_millis(410)
            {
                return None;
            }
            Some(frame)
        };
        match n {
            1 => {
                focus.focus(w, cx);
                let file = Store::new(self.session.root.join(".git/prefs"))
                    .terminal_config()
                    .unwrap();
                std::fs::write(file,"notify-on-command-finish = always\nnotify-on-command-finish-action = bell,notify\nnotify-on-command-finish-after = 2s\nbell-features = title,border\nkeybind = ctrl+x>ctrl+y=reset_font_size\nkeybind = desk/ctrl+d=deactivate_key_table\n").unwrap();
                self.terminal_config(false, cx);
            }
            2 => {
                if !p.ready() || !p.fixture_chord(7, b'x') {
                    return false;
                }
            }
            3 | 7 | 12 => {
                let Some(r) = button(n == 7, n == 12) else {
                    return false;
                };
                eprintln!("Key indicator click={n} bounds={r:?}");
                crate::fixture::click(r.center(), 1, w, cx);
            }
            4 | 8 | 13 => {
                let Some(h) = badge.and_then(|b| b.help) else {
                    return false;
                };
                if !h
                    .update(cx, |view, child, cx| {
                        if !popover::attached(w, child)
                            || child.viewport_size().width != px(400.)
                            || (child.viewport_size().height - view.height.get()).abs() > px(1.)
                            || view.table != (n == 13)
                            || view.sequence != (n != 13)
                        {
                            crate::request_fixture_frame(child, cx);
                            return false;
                        }
                        eprintln!(
                            "Key indicator help={n} attached=true size={:?}",
                            child.viewport_size()
                        );
                        if n == 8 {
                            child.dispatch_action(Box::new(Escape), cx);
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    return false;
                }
                if n == 4 && !popover::fixture_outside(w) {
                    return false;
                }
                if n == 13 && !p.fixture_chord(2, b'd') {
                    return false;
                }
            }
            5 | 6 => {
                let Some(r) = button(false, false) else {
                    return false;
                };
                let end = r.center() - point(px(0.), px(if n == 5 { 49. } else { 64. }));
                eprintln!("Key indicator drag={n} from={:?} to={end:?}", r.center());
                crate::fixture::gesture(r.center(), end, 1, w, cx);
            }
            9 => {
                if button(true, false).is_none() {
                    return false;
                }
                if !p.fixture_chord(16, b'y') {
                    return false;
                }
            }
            10 | 14 => {
                if p.keys().is_some() || badge.is_some() || cx.windows().len() != 1 {
                    return false;
                }
                if n == 14 {
                    eprintln!(
                        "Key indicator table=true sequence=true isolated=true threshold=true outside=true escape=true released=true"
                    );
                    assert!(p.fixture_notice());
                    assert!(p.fixture_ring(true));
                    self.badges.attention.expected = Some(focus);
                }
            }
            11 => {
                if !p.fixture_binding(c"activate_key_table:desk") {
                    return false;
                }
            }
            15 => {
                if !self.badges.attention.check(&focus, true, false, cx)
                    || !p.bell().title()
                    || other.bell().border()
                {
                    return false;
                }
                assert!(p.fixture_ring(false));
            }
            16 => {
                if !self.badges.attention.check(&focus, false, false, cx)
                    || p.bell().title()
                    || other.ready()
                {
                    return false;
                }
                assert!(other.fixture_present(false));
            }
            17 => {
                if !p.ready()
                    || other.ready()
                    || self.badges.attention.expected.as_ref() == Some(&focus)
                    || !focus.is_focused(w)
                    || !self.badges.attention.check(&focus, false, false, cx)
                {
                    return false;
                }
                assert!(other.fixture_present(true));
            }
            18 => {
                if !p.ready()
                    || other.ready()
                    || self.badges.attention.expected.as_ref() != Some(&focus)
                    || !focus.is_focused(w)
                    || !self.badges.attention.check(&focus, false, true, cx)
                {
                    return false;
                }
            }
            19 => {
                if !focus.is_focused(w) || !self.badges.attention.check(&focus, false, false, cx) {
                    return false;
                }
                eprintln!(
                    "Terminal attention border=true notification=true highlight=true painted=true isolated=true settled=true"
                );
                self.engine.fixture_fail_next_terminal();
                let failed = self.engine.pane(Kind::Terminal, w, cx);
                assert!(
                    failed.initialization_failed() && failed.fixture_pid() == 0 && !failed.busy()
                );
                terminals::configure(&failed);
                self.pages.order.insert(0, true);
                self.pages.extra.push(failed.into());
                self.pages.epoch += 1;
                self.select_page(2, w, cx);
            }
            20 => {
                if self
                    .pages
                    .current()
                    .is_none_or(|pane| !pane.initialization_failed())
                    || self.focused_terminal(w, cx).is_some()
                {
                    return false;
                }
                crate::fixture::control("terminal-error", w, cx);
            }
            21 => {
                assert_eq!(self.pages.visible_slots(), [0, 1, 2]);
                self.close_tab_action(w, cx);
                assert!(matches!(self.modal, Some(Modal::ClosePages(_))));
                self.act(Op::Confirm, w, cx);
                assert!(self.pages.extra.is_empty() && self.modal.is_none());
                // The failed shell was the rightmost tab. Its left neighbor
                // is Tools. Return to the project before testing its renderer.
                assert_eq!(self.active_page_slot(), 1);
                assert!(self.shells.iter().all(|shell| !shell.exited()));
                eprintln!("Terminal errors successor=tools project_alive=true");
                self.select_page(0, w, cx);
            }
            22 => {
                if !p.ready() {
                    return false;
                }
                assert!(p.fixture_unhealthy(true));
            }
            23 => {
                if !self
                    .badges
                    .status
                    .iter()
                    .any(|(f, status)| *f == focus && status.unhealthy)
                {
                    return false;
                }
                crate::fixture::control("renderer-error", w, cx);
            }
            24 => {
                assert!(p.fixture_unhealthy(false));
            }
            25 => {
                if !self.badges.status.is_empty() || !p.ready() || p.exited() || other.exited() {
                    return false;
                }
                eprintln!(
                    "Terminal errors no_pty=true close=true renderer=true recovered=true peers_alive=true"
                );
                assert!(p.fixture_binding(c"set_tab_title:定位中文😀"));
            }
            26 => {
                if p.titles.custom_tab() != Some("定位中文😀") || w.window_title() != "定位中文😀"
                {
                    return false;
                }
                assert!(other.titles.custom_tab().is_none());
                assert!(p.fixture_binding(c"text:\\x1b]2;标题一\\x07\\x1b]2;标题二😀\\x07\\r"));
            }
            27 => {
                if p.titles.display(false, "") != "标题二😀" {
                    return false;
                }
                assert_eq!(p.titles.display(true, ""), "定位中文😀");
                assert_ne!(other.titles.display(false, ""), "标题二😀");
                assert!(p.fixture_binding(c"set_tab_title:"));
            }
            28 => {
                if p.titles.custom_tab().is_some() {
                    return false;
                }
                assert_eq!(p.titles.display(true, ""), "标题二😀");
                eprintln!("Terminal titles command=true osc_latest=true reset=true scope=true");
                assert!(p.fixture_binding(c"text:\\x1b[2J\\x1b[H\\x1b]8;;https://example.invalid/destination\\x07HOVER-LABEL\\x1b]8;;\\x07\\rhttps://example.invalid/plain\\r"));
            }
            29 => return p.fixture_hover_link(1),
            30..=32 => {
                let Some((_, link)) = self.badges.links.iter().find(|(k, _)| k == &focus) else {
                    return false;
                };
                let link = link.read(cx);
                let b = link.bounds.get();
                if link.text.as_ref() != "https://example.invalid/destination"
                    || b.size.width < px(60.)
                    || b.size.height != px(26.)
                    || other.hovered_link().is_some()
                {
                    return false;
                }
                if n == 32 {
                    return !link.right && p.fixture_hover_link(0);
                }
                if link.right != (n == 31) {
                    return false;
                }
                let pos = if n == 30 {
                    b.center()
                } else {
                    point(px(400.), px(120.))
                };
                w.defer(cx, move |w, cx| {
                    w.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: pos,
                            ..Default::default()
                        }),
                        cx,
                    );
                });
            }
            33 => {
                if !self.badges.links.is_empty() || p.hovered_link().is_some() {
                    return false;
                }
                return p.fixture_hover_link(2);
            }
            34 => {
                if !self.badges.links.iter().any(|(f, b)| {
                    f == &focus && b.read(cx).text.as_ref() == "https://example.invalid/plain"
                }) {
                    return false;
                }
                assert!(p.fixture_hover_link(0));
            }
            35 => {
                if !self.badges.links.is_empty() {
                    return false;
                }
                eprintln!(
                    "Terminal links osc8=true hover_flip=true plain=true exit=true isolated=true"
                );
            }
            36..=65 => {
                let (config, active, visible) = [
                    ("link-previews = osc8", [true, true], [true, false]),
                    ("link-previews = false", [true, true], [false, false]),
                    ("link-osc8 = false", [false, true], [false, true]),
                    ("link-url = false", [true, false], [true, false]),
                    ("", [true, true], [true, true]),
                ][((n - 36) / 6) as usize];
                let step = (n - 36) % 6;
                match step {
                    0 => {
                        if !self.badges.links.is_empty()
                            || p.hovered_link().is_some()
                            || p.fixture_hover_link(3)
                        {
                            return false;
                        }
                        let file = Store::new(self.session.root.join(".git/prefs"))
                            .terminal_config()
                            .unwrap();
                        std::fs::write(file, format!("{config}\n")).unwrap();
                        self.terminal_config(false, cx);
                        assert_eq!(self.notice, "已重新载入终端配置");
                    }
                    1 | 3 => return p.fixture_hover_link(if step == 1 { 1 } else { 2 }),
                    2 | 4 => {
                        let i = (step / 2 - 1) as usize;
                        let expected = visible[i].then_some(
                            [
                                "https://example.invalid/destination",
                                "https://example.invalid/plain",
                            ][i],
                        );
                        let shown = self
                            .badges
                            .links
                            .iter()
                            .find(|(f, _)| f == &focus)
                            .map(|(_, b)| b.read(cx).text.as_ref());
                        if p.fixture_hover_link(3) != active[i]
                            || p.hovered_link().as_deref() != expected
                            || shown != expected
                            || other.hovered_link().is_some()
                        {
                            return false;
                        }
                        assert!(p.fixture_hover_link(0));
                    }
                    _ => {
                        if !self.badges.links.is_empty()
                            || p.hovered_link().is_some()
                            || p.fixture_hover_link(3)
                        {
                            return false;
                        }
                        eprintln!(
                            "Link reload config={config:?} active={active:?} previews={visible:?}"
                        );
                    }
                }
            }
            66 => {
                eprintln!(
                    "Link settings osc8_only=true disabled=true url_toggle=true osc8_toggle=true defaults=true"
                );
                w.remove_window();
            }
            _ => return false,
        }
        if n != 66 {
            crate::request_fixture_frame(w, cx);
        }
        true
    }
    pub(crate) fn badge_timeout(&self, n: u32, cx: &App) {
        eprintln!(
            "Key indicator timeout step={n} keys={:?} windows={}",
            self.shells[self.active].keys(),
            cx.windows().len()
        );
        eprintln!(
            "Link test pointer={} hovered={:?} labels={:?}",
            self.shells[self.active].fixture_hover_link(3),
            self.shells[self.active].hovered_link(),
            self.badges
                .links
                .iter()
                .map(|(_, b)| {
                    let b = b.read(cx);
                    (b.text.clone(), b.right, b.bounds.get())
                })
                .collect::<Vec<_>>()
        );
        for (_, b) in &self.badges.keys {
            let b = b.read(cx);
            eprintln!(
                "Key indicator top={} frame={:?} height={:?} popup={} pending={} drag={:?}",
                b.top,
                b.anchor.get(),
                b.height.get(),
                b.help.is_some(),
                b.pending,
                b.drag
            );
        }
    }
}
