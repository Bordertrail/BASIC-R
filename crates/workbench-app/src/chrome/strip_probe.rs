use super::*;

impl Workbench {
    fn strip_geometry(&self, w: &Window, width: f32, selected: usize, height: f32) {
        let bar = &self.pages.strip;
        let available = w.viewport_size().width;
        let list = &self.pages.scroll;
        let visible = list.bounds();
        let tab = list.bounds_for_item(selected).expect("visible project tab");
        let x = tab.left() + list.offset().x;
        let controls =
            ghostty_host::titles::fixture_project_controls(w).expect("titlebar controls");
        eprintln!(
            "Strip viewport={available:?} selected={selected} x={x:?} width={:?} visible={:?}..{:?} controls={controls:?}",
            tab.size.width,
            visible.left(),
            visible.right()
        );
        assert_eq!(available, px(width));
        assert_eq!(bar.available, available);
        assert_eq!(bar.selected, Some(selected));
        assert_eq!(bar.labels.len(), 4);
        assert_eq!(self.pages.controls_height, height);
        assert_eq!(tab.size.height, px(height - 8.));
        for (i, (label, actual)) in bar.labels.iter().enumerate() {
            let expected = (ghostty_host::title_width(label)
                + if width <= 550. { 31. } else { 80. }
                + if i == 0 { 16. } else { 0. })
            .clamp(148., 260.);
            assert_eq!(*actual, px(expected));
            assert_eq!(list.bounds_for_item(i).unwrap().size.width, *actual);
        }
        assert_eq!(bar.labels[3].1, px(260.));
        assert!(visible.size.width > px(0.) && visible.left() == px(75.));
        assert!(
            x >= visible.left() - px(1.)
                && x + tab.size.width.min(visible.size.width) <= visible.right() + px(1.)
        );
        for (i, pair) in controls.as_chunks::<2>().0.iter().enumerate() {
            assert!((pair[0] - (20. + 18. * i as f64)).abs() < 0.6);
            assert!((pair[1] - height as f64 * 0.5).abs() <= 1.1);
        }
    }

    fn strip_font(&mut self, large: bool, cx: &mut Context<Self>) {
        let mut new = cx.global::<fonts::Typography>().0.clone();
        new.0[0].size = large.then_some(24);
        assert!(self.engine.apply_style(&new, None));
        cx.global_mut::<fonts::Typography>().0 = new;
        cx.notify();
    }

    pub(crate) fn probe_strip(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        let resize = |w: &mut Window, width: f32| w.resize(size(px(width), px(575.)));
        if matches!(n, 7 | 14 | 23 | 25 | 62) {
            assert!(crate::fixture::snapshot_ax(w, "strip", n));
        }
        match n {
            1 => {
                eprintln!("Strip project={}", projects::name(&self.session.root));
                self.pages.strip_initial_frame = Some(w.bounds());
                ghostty_host::titles::fixture_activate_accessibility(w);
                ordinary::install_dock(&self.engine, self.session.root.clone(), cx);
                w.dispatch_action(Box::new(menu::NewPage), cx);
            }
            3 => {
                let file = Store::new(self.session.root.join(".git/prefs"))
                    .terminal_config()
                    .unwrap();
                std::fs::write(file, "window-new-tab-position = end\n").unwrap();
                self.terminal_config(false, cx);
                assert!(ghostty_host::titles::append_tab());
                self.select_page(0, w, cx);
                self.open_page(false, w, cx);
                assert_eq!(self.pages.visible_slots(), [0, 1, 2, 3]);
                eprintln!("Project strip append=true current=true moved=true");
            }
            2 => {
                assert_eq!(Some(w.bounds()), self.pages.strip_initial_frame);
                assert_eq!(self.pages.visible_slots(), [0, 2, 1]);
                assert!(self.host_binding("move_tab:1", w, cx));
                assert_eq!(self.pages.visible_slots(), [0, 1, 2]);
                self.pages.extra[0].set_tab_title("工作内容 — 😀 e\u{301}");
            }
            4 => {
                assert_eq!(Some(w.bounds()), self.pages.strip_initial_frame.take());
                eprintln!("Project strip stable_frame=true inserted=true appended=true");
                self.pages.extra[1]
                    .set_tab_title("很长的标题，保留首尾及文字中间的省略号 — 示例命令与结果 2026");
                resize(w, 551.);
            }
            7 => self.strip_geometry(w, 551., 3, 46.),
            8 => self.select_visible(2, w, cx),
            10 => self.strip_geometry(w, 551., 2, 46.),
            11 => resize(w, 550.),
            14 => self.strip_geometry(w, 550., 2, 46.),
            15 => self.workspace_key(false, w, cx),
            16 => resize(w, 480.),
            17 => crate::fixture::control("project-switch-arrow", w, cx),
            18 | 22 | 61 => {
                assert!(self.modal == Some(Modal::Projects));
                self.act(Op::Escape, w, cx);
                assert!(self.modal.is_none());
                if n == 61 {
                    eprintln!("Project switch icon=true title=true chevron=true");
                }
            }
            19 => {
                self.strip_geometry(w, 480., 0, 46.);
                eprintln!("Project strip compact=true shortcut=true long_title=true controls=true");
            }
            20 => {
                self.strip_font(true, cx);
                resize(w, 920.);
            }
            21 => crate::fixture::control("project-switch-name", w, cx),
            23 => self.strip_geometry(w, 920., 0, 49.),
            24 => {
                let list = &self.pages.scroll;
                let tab = list.bounds_for_item(1).unwrap();
                crate::fixture::click(tab.center() + list.offset(), 1, w, cx);
            }
            25 => {
                assert!(self.tools.visible);
                crate::fixture::control("project-switch-arrow", w, cx);
            }
            26 => {
                assert!(self.modal == Some(Modal::Projects));
                assert_eq!(self.active_page_slot(), 1);
                self.act(Op::Escape, w, cx);
                assert_eq!(self.active_page_slot(), 1);
                self.strip_font(false, cx);
                self.select_visible(3, w, cx);
                resize(w, 480.);
            }
            27..=57 => resize(w, 480. + ((n - 26) * 41 % 496) as f32),
            59 => {
                self.strip_geometry(w, 480. + (31 * 41 % 496) as f32, 3, 46.);
                self.select_visible(0, w, cx);
                resize(w, 1120.);
            }
            60 => crate::fixture::control("project-switch-icon", w, cx),
            62 => {
                self.strip_geometry(w, 1120., 0, 46.);
                assert_eq!(self.pages.selected, None);
                assert!(!self.tools.visible && self.shells[self.active].ready());
                eprintln!("Project strip resizes=32 active=true font=true restored=true");
            }
            // 1120 x 575 with the standard 46-point titlebar. The visible
            // gutters start at (337, 359). Initiate each drag in its overhang.
            64 => {
                assert_eq!(self.layout, Layout::default());
                crate::fixture::click(point(px(335.), px(199.)), 1, w, cx);
            }
            65 => {
                assert!(self.drag.is_none() && self.layout == Layout::default());
                crate::fixture::gesture(
                    point(px(344.), px(199.)),
                    point(px(350.), px(199.)),
                    1,
                    w,
                    cx,
                );
            }
            66 => {
                assert!(self.drag.is_none() && self.layout == Layout::default());
                crate::fixture::gesture(
                    point(px(335.), px(199.)),
                    point(px(495.), px(199.)),
                    1,
                    w,
                    cx,
                );
            }
            67 => {
                assert!(self.drag.is_none());
                assert!((self.layout.sidebar - 441. / 1061.).abs() < 0.0001);
                assert_eq!(self.layout.top, 0.6);
                // At this size the new visible gap is 492..497.
                crate::fixture::click(point(px(499.), px(199.)), 2, w, cx);
            }
            68 => {
                assert_eq!(self.layout, Layout::default());
                crate::fixture::gesture(
                    point(px(770.), px(366.)),
                    point(px(770.), px(301.)),
                    1,
                    w,
                    cx,
                );
            }
            69 => {
                assert!(self.drag.is_none());
                assert!((self.layout.top - 250. / 519.).abs() < 0.0001);
                assert_eq!(self.layout.sidebar, 0.27);
                crate::fixture::click(point(px(770.), px(296.)), 2, w, cx);
            }
            70 => {
                assert_eq!(self.layout.top, 0.5);
                assert!(self.drag.is_none());
                self.adjust_workspace(Drag::Width, true, w, cx);
                self.adjust_workspace(Drag::Height, false, w, cx);
                assert!((self.layout.sidebar - 0.295).abs() < 0.0001);
                assert!((self.layout.top - 0.475).abs() < 0.0001);
                eprintln!(
                    "Project divider edges=4 click=true threshold=true reset=true adjustable=true"
                );
                self.select_page(3, w, cx);
            }
            71 => crate::fixture::control("project-switch-arrow", w, cx),
            72 => {
                assert!(self.modal == Some(Modal::Projects));
                assert_eq!(self.active_page_slot(), 3);
                self.act(Op::Escape, w, cx);
                assert_eq!(self.active_page_slot(), 3);
                crate::fixture::control("project-switch-name", w, cx);
            }
            73 => {
                assert!(self.modal.is_none());
                assert_eq!(self.active_page_slot(), 0);
                eprintln!("Project arrow tools=true shell=true cancel=true label_selects=true");
                assert!(ghostty_host::titles::test_perform_close(w));
            }
            77 => {
                assert!(matches!(self.modal, Some(Modal::Quit)));
                assert!(ghostty_host::titles::attached_sheet(w));
                self.act(Op::Escape, w, cx);
            }
            82 => {
                assert_eq!(self.pages.extra.len(), 2);
                assert!(self.modal.is_none() && !ghostty_host::titles::attached_sheet(w));
                assert_eq!(self.pages.visible_slots(), [0, 1, 2, 3]);
                assert_eq!(self.active_page_slot(), 0);
                eprintln!("Project controls red=quit cancel=true siblings=3");
                w.dispatch_action(Box::new(menu::DockTab), cx);
            }
            85.. => self.probe_detach(n, w, cx),
            _ => {}
        }
        cx.notify();
        crate::request_fixture_frame(w, cx);
        if let Some(name) = match n {
            10 => Some(c"strip-wide"),
            14 => Some(c"strip-compact"),
            19 => Some(c"strip-narrow"),
            23 => Some(c"strip-large"),
            62 => Some(c"strip-restored"),
            _ => None,
        } {
            self.engine.fixture_screenshot(
                self.pages.current().unwrap_or(&self.shells[self.active]),
                name,
            );
        }
    }
}
