use super::*;

// The isolated HOME and .zshrc are created by check.py. All project shells
// use the bundle startup shim. Splits and extra pages run the configured cat.
fn login(p: &Pane) -> bool {
    p.ready()
        && p.verified(std::path::Path::new("/bin/zsh"))
        && p.probe(c"WB-EXIT-READY", c"WB-HOME-MISMATCH", false)
}
fn sample(p: &Pane) {
    let pid = p.fixture_pid();
    assert_ne!(pid, 0);
    eprintln!("M0 pid={pid}");
}
fn finish_cat(p: &Pane) -> bool {
    p.ready() && cat_eof(p)
}
fn cat_eof(p: &Pane) -> bool {
    if p.observed_process(std::path::Path::new("/bin/cat"))
        .is_none()
    {
        return false;
    }
    sample(p);
    assert!(p.fixture_binding(c"text:\\x04"));
    true
}

impl Workbench {
    pub(crate) fn probe_project_exit(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let d = &self.shells[self.active];
        match step {
            0 => {
                if !login(d) {
                    return false;
                }
                sample(d);
                self.split(Operation::Add(Side::Right), w, cx);
            }
            1 => {
                if !d.multiple() || d.primary() || !finish_cat(d) {
                    return false;
                }
                self.act(Op::AddTerminal(false), w, cx);
            }
            2 => {
                if self.active != 1 || self.shells[0].multiple() || !login(d) {
                    return false;
                }
                sample(d);
                self.split(Operation::Add(Side::Down), w, cx);
            }
            3 => {
                if !d.multiple() || d.primary() || !d.ready() {
                    return false;
                }
                self.split(Operation::Move(Side::Up), w, cx);
            }
            4 => {
                if !d.primary() || !login(d) || !d.probe(c"cd -- 源代码", c"", true) {
                    return false;
                }
            }
            5 => {
                let path = self.session.root.join("源代码");
                if d.directory() != Some(path.clone())
                    || d.project_shell_directory() != Some(path.clone())
                {
                    return false;
                }
                self.remember_files();
                assert_eq!(self.session.browser.terminals[1].directory, path);
                self.split(Operation::Move(Side::Down), w, cx);
            }
            6 => {
                if d.primary() || !d.ready() || d.focus_id(w, cx) != Some(1) {
                    return false;
                }
                let path = self.session.root.join("源代码");
                assert_eq!(d.leftmost().project_shell_directory(), Some(path));
                // The system cat can deny PROC_PIDVNODEPATHINFO. Assert the
                // physical directory printed in its PTY before exec as well
                // as the directory the project actually saves.
                let expected =
                    std::ffi::CString::new(self.session.root.as_os_str().as_encoded_bytes())
                        .unwrap();
                if !d.probe(&expected, c"源代码", false) {
                    return false;
                }
                if let Some(path) = d.directory() {
                    assert_eq!(path, self.session.root);
                }
                assert_eq!(
                    d.project_shell_directory().as_ref(),
                    Some(&self.session.root)
                );
                eprintln!("Project directory physical_pwd=true");
                self.remember_files();
                assert_eq!(
                    self.session.browser.terminals[1].directory,
                    self.session.root
                );
                eprintln!("Project directory left=true focused=true stored=true");
                self.read_file("源代码/另一个.txt".into(), w, cx);
            }
            7 => {
                if self.source.text().as_deref() != Some("other") || !self.file_find_available() {
                    return false;
                }
                self.open_search(false, w, cx);
            }
            8 => {
                if !self.source.find_source(SourceFind::Visible) {
                    return false;
                }
                d.view.focus_handle(cx).focus(w, cx);
            }
            9 => {
                if !d.view.focus_handle(cx).is_focused(w) || self.parked_document.is_none() {
                    return false;
                }
                self.open_search_with(true, "源", w, cx);
            }
            10 => {
                if !self.search.view.focus_handle(cx).is_focused(w)
                    || !self.source.find_source(SourceFind::Visible)
                    || self.search_origin != Some(d.view.focus_handle(cx))
                    || !d.multiple()
                    || d.primary()
                    || !cat_eof(d)
                {
                    return false;
                }
            }
            11 => {
                if d.multiple() || !d.primary() || d.focus_id(w, cx) != Some(0) || !login(d) {
                    return false;
                }
                let preserved =
                    self.parked_document.is_some() && self.source.find_source(SourceFind::Visible);
                let released = self.search_origin.is_none() && self.search_terminal.is_none();
                eprintln!("Project EOF document={preserved} released={released}");
                eprintln!("Project exit parked=true visible=true focus=true");
                assert!(d.probe(c"exit 0", c"", true));
                self.clear_document_find();
            }
            12 => {
                if !d.exited() || d.close_requested() || self.active != 1 {
                    return false;
                }
                self.switch_terminal(0, w, cx);
            }
            13 => {
                if !login(d) {
                    return false;
                }
                self.switch_terminal(1, w, cx);
            }
            14 => {
                if self.active != 1
                    || !d.ready()
                    || !d.exited()
                    || d.close_requested()
                    || !d.probe(c"exit 0", c"WB-HOME-MISMATCH", false)
                {
                    return false;
                }
                eprintln!("Project exit wait=true switched=true preserved=true");
                assert!(d.probe(c"WAIT-END", c"", true));
                self.switch_terminal(0, w, cx);
                self.open_search(true, w, cx);
            }
            15 => {
                if self.shells.len() != 1
                    || self.terminals.tabs.len() != 1
                    || self.active != 0
                    || self.search_terminal != Some(true)
                    || !self.search.view.focus_handle(cx).is_focused(w)
                {
                    return false;
                }
                self.act(Op::Escape, w, cx);
                crate::fixture::control("new-page", w, cx);
            }
            16 => {
                if self.pages.selected != Some(0) || !finish_cat(&self.pages.extra[0]) {
                    return false;
                }
                self.new_page(w, cx);
            }
            17 => {
                if self.pages.extra.len() != 1
                    || self.pages.selected != Some(0)
                    || !finish_cat(&self.pages.extra[0])
                {
                    return false;
                }
            }
            18 => {
                if !self.pages.extra.is_empty() || self.pages.selected.is_some() {
                    return false;
                }
                if self.tools.visible {
                    assert_eq!(self.pages.visible_slots(), [0, 1]);
                    eprintln!("Project exit successor=tools");
                    self.select_page(0, w, cx);
                    return false;
                }
                if !login(d) {
                    return false;
                }
                eprintln!("Project exit pages=true search=true isolated=true");
                assert!(d.probe(c"exit 0", c"", true));
            }
            19 => {
                if !d.ready() || !d.exited() || d.close_requested() {
                    return false;
                }
                assert!(d.probe(c"WAIT-END", c"", true));
                self.act(Op::AddTerminal(false), w, cx);
            }
            20 => {
                if self.active != 1 || !login(d) || !self.shells[0].needs_launch() {
                    return false;
                }
                sample(d);
                self.switch_terminal(0, w, cx);
            }
            21 => {
                if !d.needs_launch()
                    || self.deck().is_some()
                    || self.current_codex()
                    || !self.terminals.tabs[0].codex
                    || d.fixture_pid() != 0
                {
                    return false;
                }
                crate::fixture::control("新建 Codex 会话", w, cx);
            }
            22 => {
                // Mode::Files deliberately launches another isolated shell.
                // The real CLI's launch, recovery and history use separate runs.
                if self.shells.len() != 2 || self.active != 0 || d.needs_launch() || !login(d) {
                    return false;
                }
                sample(d);
                eprintln!("Project exit launcher=true empty=true new=true");
                self.switch_terminal(1, w, cx);
            }
            23 => {
                if !login(d) {
                    return false;
                }
                assert!(d.probe(c"exit 0", c"", true));
            }
            24 => {
                if !d.ready() || !d.exited() || d.close_requested() {
                    return false;
                }
                assert!(d.probe(c"WAIT-END", c"", true));
                self.switch_terminal(0, w, cx);
            }
            25 => {
                if self.shells.len() != 1 || !login(d) {
                    return false;
                }
                self.read_file("源代码/另一个.txt".into(), w, cx);
            }
            26 => {
                if self.source.text().as_deref() != Some("other") {
                    return false;
                }
                self.source.load("保留未保存编辑😀");
                d.view.focus_handle(cx).focus(w, cx);
            }
            27 => {
                if !login(d) || !self.unsaved() {
                    return false;
                }
                assert!(d.probe(c"exit 0", c"", true));
            }
            28 => {
                if !d.ready() || !d.exited() || d.close_requested() {
                    return false;
                }
                assert!(d.probe(c"WAIT-END", c"", true));
            }
            29 | 34 => {
                use ghostty_host::titles::{self, ClosePrompt};
                if self.modal != Some(Modal::Unsaved) || !titles::fixture_quit_alert(w, 3) {
                    return false;
                }
                titles::close_prompt(
                    w,
                    if step == 29 {
                        ClosePrompt::TestCancel
                    } else {
                        ClosePrompt::TestClose
                    },
                );
            }
            30 | 31 => {
                if self.modal.is_some()
                    || self.pages.closed[0]
                    || !self.unsaved()
                    || self.source.text().as_deref() != Some("保留未保存编辑😀")
                    || std::fs::read_to_string(self.session.root.join("源代码/另一个.txt"))
                        .as_deref()
                        .ok()
                        != Some("other")
                {
                    return false;
                }
                if step == 31 {
                    crate::fixture::control("select-main-shell", w, cx);
                }
            }
            32 => {
                if !login(d) || !self.unsaved() || self.shells.len() != 1 {
                    return false;
                }
                sample(d);
                eprintln!("Project retry explicit=true draft=true");
                assert!(d.probe(c"exit 0", c"", true));
            }
            33 => {
                if !d.ready() || !d.exited() || d.close_requested() {
                    return false;
                }
                assert!(d.probe(c"WAIT-END", c"", true));
            }
            35 => {
                if self.modal.is_some()
                    || !self.pages.closed[0]
                    || !self.tools.visible
                    || self.unsaved()
                    || std::fs::read_to_string(self.session.root.join("源代码/另一个.txt"))
                        .as_deref()
                        .ok()
                        != Some("保留未保存编辑😀")
                {
                    return false;
                }
                eprintln!(
                    "Project exit selected_root=true cancelled=true kept=true save=true tools=true"
                );
                w.remove_window();
            }
            _ => return false,
        }
        eprintln!("Project exit step={step} ok");
        true
    }
}
