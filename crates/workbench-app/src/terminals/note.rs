use super::*;
use ghostty_host::titles::{ContextMenu, FilePrompt};
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn text(tab: &TerminalTab) -> Option<&str> {
    tab.note.as_deref().filter(|s| tab.codex && !s.is_empty())
}

// Key by persistent tab ID, independent of order, focus and the foreground
// process. The tab, its drag image, VoiceOver and the help region share text.
#[derive(Default)]
pub(super) struct Labels(std::collections::HashMap<usize, (SharedString, SharedString)>);

impl Labels {
    pub(super) fn update(&mut self, tab: &TerminalTab) {
        let Some(note) = tab.note.as_deref().filter(|s| !s.is_empty()) else {
            self.remove(tab.id);
            return;
        };
        let full = SharedString::from(note.to_owned());
        let short = match note.grapheme_indices(true).nth(10) {
            Some((end, _)) => format!("{}…", &note[..end]).into(),
            None => full.clone(),
        };
        self.0.insert(tab.id, (short, full));
    }

    pub(super) fn remove(&mut self, id: usize) {
        self.0.remove(&id);
    }

    pub(super) fn title(
        &self,
        tab: &TerminalTab,
        custom: Option<&str>,
    ) -> (SharedString, Option<SharedString>) {
        if tab.codex
            && let Some((short, full)) = self.0.get(&tab.id)
        {
            return (short.clone(), Some(full.clone()));
        }
        (
            custom
                .map(str::to_owned)
                .unwrap_or_else(|| label(tab))
                .into(),
            None,
        )
    }
}

impl Workbench {
    pub(super) fn codex_note_menu(&mut self, id: usize, w: &Window) {
        if self.modal.is_some() || self.terminals.drag.is_some() {
            return;
        }
        let Some(tab) = self.terminals.tabs.iter().find(|t| t.id == id && t.codex) else {
            return;
        };
        let action = if text(tab).is_some() {
            tr("编辑备注…")
        } else {
            tr("添加备注…")
        };
        #[cfg(not(debug_assertions))]
        let fixture = None;
        #[cfg(debug_assertions)]
        let fixture = self.terminals.note_answer.map(|_| 0);
        self.terminals.note_menu =
            ContextMenu::open(w, &[(action.into(), 0)], fixture).map(|menu| (id, menu));
    }

    pub(crate) fn poll_codex_note(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        // Native menus and prompts can outlive a tab's position or focus.
        // Resolve the clicked tab by ID at both boundaries, never by active index.
        if let Some(Modal::CodexNote(id)) = self.modal {
            let Some(answer) = self
                .terminals
                .note_prompt
                .as_ref()
                .and_then(FilePrompt::poll)
            else {
                return true;
            };
            if let Some(value) = answer
                && let Some(tab) = self
                    .terminals
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == id && t.codex)
            {
                let value = value.replace(char::is_control, " ");
                let trimmed = value.trim();
                tab.note = (!trimmed.is_empty()).then(|| trimmed.to_owned());
                self.terminals.labels.update(tab);
                self.remember_files();
            }
            self.act(Op::Escape, w, cx);
            return true;
        }
        let Some((id, menu)) = &self.terminals.note_menu else {
            return false;
        };
        let Some(choice) = menu.poll() else {
            return false;
        };
        let id = *id;
        self.terminals.note_menu = None;
        if choice != Some(0) || self.modal.is_some() {
            return false;
        }
        let Some(tab) = self.terminals.tabs.iter().find(|t| t.id == id && t.codex) else {
            return false;
        };
        let Some(prompt) = FilePrompt::show(
            w,
            [
                tr("Codex 标签备注"),
                tr("输入备注，留空可清除"),
                tr("确定"),
                tr("取消"),
            ],
            Some(text(tab).unwrap_or_default()),
        ) else {
            return false;
        };
        #[cfg(debug_assertions)]
        if let Some(answer) = self.terminals.note_answer.take() {
            assert!(prompt.answer(answer, None));
        }
        self.terminals.note_prompt = Some(prompt);
        self.open_modal(Modal::CodexNote(id), w, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Labels, TerminalTab, text};

    #[test]
    fn note_preserves_full_text_and_counts_graphemes() {
        let mut labels = Labels::default();
        let mut tab = TerminalTab {
            codex: true,
            id: 3,
            ..Default::default()
        };
        assert_eq!(labels.title(&tab, None).0.as_ref(), "Codex 3");
        assert_eq!(labels.title(&tab, Some("custom")).0.as_ref(), "custom");
        for (full, short) in [
            ("测试", "测试"),
            ("一二三四五六七八九十", "一二三四五六七八九十"),
            ("一二三四五六七八九十甲", "一二三四五六七八九十…"),
            ("12345678e\u{301}👩🏽‍💻多余", "12345678e\u{301}👩🏽‍💻…"),
        ] {
            tab.note = Some(full.into());
            labels.update(&tab);
            assert_eq!(labels.title(&tab, None).1.as_deref(), Some(full));
            assert_eq!(labels.title(&tab, Some("custom")).0.as_ref(), short);
            assert_eq!(text(&tab), Some(full));
        }
        tab.codex = false;
        assert_eq!(labels.title(&tab, None).0.as_ref(), "Shell 3");
        assert_eq!(text(&tab), None);
        assert!(labels.title(&tab, None).1.is_none());
        tab.codex = true;
        assert!(labels.title(&tab, None).1.is_some());
        tab.note = None;
        labels.update(&tab);
        assert!(labels.title(&tab, None).1.is_none());
        assert!(labels.0.is_empty());
    }
}
