use super::*;

const CONTENT: &str = "一行\n😀中文\n";
const OTHER: &str = "编辑.txt";
const FILTER: &str = "编辑";

impl Workbench {
    pub(crate) fn probe_path_tree(
        &mut self,
        kind: &str,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let opened = |path: &str| {
            self.browser
                .document
                .as_ref()
                .is_some_and(|d| d.path == Path::new(path))
        };
        let (name, token, offset) = match kind {
            "line" => (
                "路径/子/跳转 验证.txt",
                c"终端 `路径/子/跳转 验证.txt:2:3`",
                5,
            ),
            "plain" => ("路径/子/跳转 验证.txt", c"终端 `路径/子/跳转 验证.txt`", 0),
            "zero" => (
                "路径/子/跳转 验证.txt.md",
                c"终端 `路径/子/跳转 验证.txt.md:0:3`",
                2,
            ),
            _ => unreachable!(),
        };
        let target = Path::new(name);
        let selected = || {
            self.tree_target() == (target.into(), false, 1)
                && self.files.selection.anchor.as_deref() == Some(target)
                && self.browser.filter_open
                && self.browser.filter.is_empty()
                && self.browser.expanded.contains(Path::new("路径"))
                && self.browser.expanded.contains(Path::new("路径/子"))
        };
        let preserved = || {
            self.files.selection.items.len() == 2
                && self.files.selection.items.contains(Path::new(OTHER))
                && self.files.selection.items.contains(Path::new("路径"))
                && self.files.selection.anchor.as_deref() == Some(Path::new(OTHER))
                && self.browser.filter == FILTER
        };
        let terminal = &self.shells[self.active];
        match n {
            1 if terminal.ready() => {
                for pane in &self.shells {
                    eprintln!("M0 pid={}", pane.fixture_pid());
                }
                std::fs::create_dir_all(self.session.root.join(target.parent().unwrap())).unwrap();
                std::fs::write(self.session.root.join(target), CONTENT).unwrap();
                self.read_file(OTHER.into(), w, cx);
            }
            2 if opened(OTHER) && !self.browser.loading => {
                self.act(Op::Filter, w, cx);
                self.filter.set_query(tr("筛选文件"), Some(FILTER));
                self.poll_filter(w, cx);
                self.files.selection.one(OTHER.into());
                self.files.selection.items.insert("路径".into());
                self.source.load("未保存😀");
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
            }
            3 if preserved() && terminal.view.focus_handle(cx).is_focused(w) => {
                if !terminal.probe(token, c"unexpected", true) {
                    return false;
                }
            }
            4 if terminal.probe(c"跳转 验证.txt", c"unexpected", false)
                && terminal.path_click_test() => {}
            5 if self.modal == Some(Modal::Unsaved) => {
                self.act(Op::Escape, w, cx);
            }
            6 if self.modal.is_none()
                && opened(OTHER)
                && preserved()
                && self.source.text().as_deref() == Some("未保存😀") =>
            {
                eprintln!("Path tree cancel=true selection=true draft=true");
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
            }
            7 if terminal.view.focus_handle(cx).is_focused(w) && terminal.path_click_test() => {}
            8 if self.modal == Some(Modal::Unsaved) => self.act(
                if kind == "zero" {
                    Op::SaveAndContinue
                } else {
                    Op::Discard
                },
                w,
                cx,
            ),
            9 if opened(name)
                && !self.browser.loading
                && (self.preview || self.source.fixture_attached()) =>
            {
                let caret = self.source.selection_utf16();
                eprintln!(
                    "Path tree kind={kind} caret={caret:?} source={} located={} filter={:?} expanded={:?}",
                    !self.preview && self.source.fixture_attached(),
                    selected(),
                    self.browser.filter,
                    self.browser.expanded
                );
                if !selected() || self.preview || caret != Some((offset, offset)) {
                    w.remove_window();
                    return true;
                }
                self.browser.expanded.clear();
                self.filter.set_query(tr("筛选文件"), Some(FILTER));
                self.poll_filter(w, cx);
                self.refresh_tree(cx);
                self.shells[self.active].view.focus_handle(cx).focus(w, cx);
            }
            10 if self.browser.filter == FILTER
                && !self.browser.loading
                && terminal.view.focus_handle(cx).is_focused(w)
                && terminal.path_click_test() => {}
            11 if selected() && !self.browser.loading => {
                eprintln!("Path tree same_file=true");
                self.filter.set_query(tr("筛选文件"), Some(FILTER));
                self.poll_filter(w, cx);
                self.files.selection.one(OTHER.into());
                self.files.selection.items.insert("路径".into());
                self.browser.expanded.clear();
                self.refresh_tree(cx);
            }
            12 if preserved() && !self.browser.loading => {
                fixture::control_at("tab-open", Some(0), w, cx);
            }
            13 if opened(OTHER) && !self.browser.loading && preserved() => {
                fixture::control_at("tab-open", Some(1), w, cx);
            }
            14 if opened(name)
                && !self.browser.loading
                && preserved()
                && self.browser.expanded.is_empty() =>
            {
                eprintln!("Path tree tabs=true multi_selection=true collapsed=true");
                self.navigate(Direction::Back, w, cx);
            }
            15 if opened(OTHER) && !self.browser.loading && preserved() => {
                self.navigate(Direction::Forward, w, cx)
            }
            16 if opened(name)
                && !self.browser.loading
                && preserved()
                && self.browser.expanded.contains(Path::new("路径/子")) =>
            {
                self.act(Op::Locate, w, cx);
            }
            17 if selected() && !self.browser.loading && self.tree_focus.is_focused(w) => {
                let expected = if kind == "zero" {
                    "\u{feff}未保存😀"
                } else {
                    "\u{feff}before\r\n"
                };
                let editor = std::fs::read(self.session.root.join(OTHER)).unwrap();
                let destination = std::fs::read(self.session.root.join(target)).unwrap();
                let unchanged = destination == CONTENT.as_bytes() && editor == expected.as_bytes();
                if kind == "zero" && unchanged {
                    eprintln!("Path tree saved=true");
                }
                eprintln!("Path tree history=true explicit=true unchanged={unchanged}");
                w.remove_window();
            }
            _ => return false,
        }
        true
    }
}
