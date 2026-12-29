use super::*;

impl Workbench {
    pub(crate) fn position_probe(
        &mut self,
        case: &str,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.browser.document.is_none()
            || self.browser.restoring
            || (step == 0 && !self.shells[0].ready())
        {
            return false;
        }
        let loaded = || {
            self.preview
                && !self.browser.rendering_pending
                && self
                    .web
                    .as_ref()
                    .is_some_and(|p| p.fixture_preview_stats(false)[3] == 1 && p.fixture_attached())
        };
        let source = || !self.preview && self.source.fixture_attached();
        let range = self.source.selection_utf16();
        let y = self.source.scroll_offset();
        match (case, step) {
            ("legacy" | "reopen", 0)
                if source() && range == Some((3, 7)) && (y - 880.).abs() < 2. =>
            {
                eprintln!("Position {case} source=true unicode=true y={y}");
                // Close immediately, before the next periodic checkpoint.
                self.source.restore_position(0, 0, 0.);
                w.remove_window();
            }
            ("zero", 0) if source() && range == Some((0, 0)) && y < 2. => {
                eprintln!("Position zero source=true start=true");
                self.source.restore_position(3, 7, 880.);
                self.act(Op::Preview(true), w, cx);
            }
            ("zero", 1) if loaded() => {
                eprintln!("Position switched_preview=true");
                w.remove_window();
            }
            ("preview" | "legacy-zero", 0) if loaded() => {
                eprintln!("Position {case} rendered=true");
                w.remove_window();
            }
            ("interrupt", 0) if loaded() => self.act(Op::Preview(false), w, cx),
            ("interrupt", 1) if source() => {
                self.source.restore_position(2, 2, 50.);
                self.source.restore_position(4, 6, 880.);
            }
            ("interrupt", 2) if source() && range == Some((3, 7)) && (y - 880.).abs() < 2. => {
                let pid = self.shells[0].fixture_pid();
                assert!(pid > 1 && pid <= i32::MAX as u64);
                eprintln!("M0 pid={pid}");
                eprintln!("Position interrupt ready y={y}");
            }
            _ => return false,
        }
        true
    }
}
