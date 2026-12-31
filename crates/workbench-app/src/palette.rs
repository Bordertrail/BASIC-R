use super::*;
use ghostty_host::commands::{self, Command};

// Keep named keys (Space, F12) together after the modifier glyphs.
fn shortcut_symbols(label: &str) -> impl Iterator<Item = &str> {
    let split = label
        .find(|c: char| !"⌃⌥⇧⌘".contains(c))
        .unwrap_or(label.len());
    let (mods, key) = label.split_at(split);
    mods.char_indices()
        .map(|(i, c)| &mods[i..i + c.len_utf8()])
        .chain((!key.is_empty()).then_some(key))
}
#[core::prelude::v1::test]
fn shortcut_keys_are_not_split_into_letters() {
    assert_eq!(
        shortcut_symbols("⌃⌥⇧⌘F12").collect::<Vec<_>>(),
        ["⌃", "⌥", "⇧", "⌘", "F12"]
    );
    assert_eq!(shortcut_symbols("⌘SPACE").last(), Some("SPACE"));
    assert_eq!(shortcut_symbols("⌘中").last(), Some("中"));
}

#[derive(Clone)]
enum Target {
    Update(updates::UpdateCommand),
    Command(Command),
    Jump(Option<WindowHandle<Workbench>>, FocusHandle),
}
struct Entry {
    title: String,
    detail: String,
    target: Target,
    color: Option<u32>,
}
pub(super) struct Palette {
    pub field: Pane,
    entries: Vec<Entry>,
    query: String,
    rows: Vec<usize>,
    selected: Option<usize>,
    scroll: ScrollHandle,
}
fn indices(text: &str, q: &str) -> Option<Vec<std::ops::Range<usize>>> {
    if q.is_empty() {
        return Some(vec![]);
    }
    use unicode_segmentation::UnicodeSegmentation;
    if let Some(range) = workbench_services::collation::command_match(text, q) {
        let mut units = 0;
        let mut spans = Vec::new();
        for (i, cluster) in text.grapheme_indices(true) {
            let end = units + cluster.encode_utf16().count();
            if units < range.end && end > range.start {
                spans.push(i..i + cluster.len())
            }
            units = end;
            if units >= range.end {
                break;
            }
        }
        return Some(spans);
    }
    let mut letters = q.graphemes(true).peekable();
    let mut spans = Vec::new();
    let mut initial = true;
    for (i, cluster) in text.grapheme_indices(true) {
        if initial
            && letters
                .peek()
                .is_some_and(|c| cluster.to_lowercase() == c.to_lowercase())
        {
            letters.next();
            spans.push(i..i + cluster.len());
            if letters.peek().is_none() {
                return Some(spans);
            }
        }
        initial = cluster.trim().is_empty();
    }
    None
}
fn matches(text: &str, q: &str) -> bool {
    indices(text, q).is_some()
}
fn highlight(text: &str, q: &str, accent: u32) -> StyledText {
    let spans = indices(text, &q.trim().to_lowercase()).unwrap_or_default();
    StyledText::new(text.to_owned()).with_highlights(spans.into_iter().map(|r| {
        (
            r,
            HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                color: Some(rgb(accent).into()),
                ..Default::default()
            },
        )
    }))
}
pub(super) fn split_action(action: &str) -> Option<splits::Operation> {
    use splits::Operation::*;
    use workbench_core::split::Side::*;
    Some(match action {
        "toggle_split_zoom" => Zoom,
        "equalize_splits" => Equal,
        "goto_split:previous" => Cycle(true),
        "goto_split:next" => Cycle(false),
        _ => {
            let (kind, side) = action.split_once(':')?;
            let (side, amount) = if kind == "resize_split" {
                let (side, value) = side.split_once(',')?;
                (side, value.parse::<u16>().ok()?)
            } else {
                (side, 0)
            };
            let dir = match side {
                "left" => Left,
                "right" => Right,
                "up" => Up,
                "down" => Down,
                _ => return None,
            };
            match kind {
                "new_split" => Add(dir),
                "resize_split" => Resize(dir, amount),
                "goto_split" => Move(dir),
                _ => return None,
            }
        }
    })
}
// Ghostty.Command.isSupported excludes exactly these macOS-inapplicable
// actions. All other configured actions are dispatched to their original
// surface through the host or through libghostty's binding API.
fn supported(key: &str) -> bool {
    !matches!(
        key,
        "toggle_tab_overview"
            | "toggle_window_decorations"
            | "prompt_window_title"
            | "show_gtk_inspector"
    )
}
fn selection(previous: Option<usize>, q: &str) -> Option<usize> {
    match previous {
        None | Some(0) if q.trim().is_empty() => None,
        _ => Some(previous.unwrap_or_default()),
    }
}
fn visible_selection(selected: Option<usize>, count: usize) -> Option<usize> {
    Some(selected?.min(count.checked_sub(1)?))
}
fn move_selection(previous: Option<usize>, count: usize, up: bool) -> Option<usize> {
    if count == 0 {
        return previous;
    }
    Some(if up {
        previous
            .unwrap_or(count)
            .checked_sub(1)
            .unwrap_or(count - 1)
    } else {
        previous.filter(|i| *i < count - 1).map_or(0, |i| i + 1)
    })
}
fn color_score(rgb: u32, colors: &[u32]) -> f64 {
    colors
        .iter()
        .map(|&value| {
            let delta = |shift: u32| {
                (f64::from((rgb >> shift) & 255) - f64::from((value >> shift) & 255)) / 255.
            };
            let distance =
                (2. * delta(16).powi(2) + 4. * delta(8).powi(2) + 3. * delta(0).powi(2)).sqrt();
            1. - distance / 1.5
        })
        .fold(0., f64::max)
}
#[core::prelude::v1::test]
fn palette_color_distance() {
    assert_eq!(color_score(0xffaa00, &[0, 0xffaa00]), 1.);
    assert_eq!(color_score(0, &[0xffffff]), 0.);
    assert_eq!(color_score(0, &[]), 0.);
    assert!(color_score(0, &[0x600000]) > color_score(0, &[0x006000]));
}
impl Palette {
    #[cfg(debug_assertions)]
    pub(super) fn single_jump_to(&self, target: &FocusHandle, name: &str) -> bool {
        let [i] = self.rows.as_slice() else {
            return false;
        };
        self.entries.get(*i).is_some_and(|entry| {
            entry.title == name && matches!(&entry.target,Target::Jump(None, id) if id == target)
        })
    }
    pub fn new(field: Pane) -> Self {
        field.palette_input();
        Self {
            field,
            entries: vec![],
            query: String::new(),
            rows: vec![],
            selected: None,
            scroll: Default::default(),
        }
    }
    fn filter(&mut self, query: String) {
        let q = query.trim().to_lowercase();
        let colors = if !q.is_empty() && self.entries.iter().any(|e| e.color.is_some()) {
            ghostty_host::titles::named_colors()
                .into_iter()
                .filter_map(|(name, rgb)| q.contains(&name).then_some(rgb))
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        let mut ordered = vec![];
        for (i, e) in self.entries.iter().enumerate() {
            let text = if matches(&e.title, &q) {
                3
            } else if matches(&e.detail, &q) {
                if matches!(e.target, Target::Jump(..)) {
                    2
                } else {
                    1
                }
            } else {
                0
            };
            let color = e.color.map_or(0., |rgb| color_score(rgb, &colors));
            if text > 0 || color > 0. {
                ordered.push((i, color, text));
            }
        }
        if !q.is_empty() {
            ordered.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.cmp(&a.2)));
        }
        self.rows = ordered.into_iter().map(|(i, _, _)| i).collect();
        self.selected = selection(self.selected, &q);
        self.query = query;
        self.scroll
            .scroll_to_item(self.visible_selection().unwrap_or(0));
    }
    fn visible_selection(&self) -> Option<usize> {
        visible_selection(self.selected, self.rows.len())
    }
    fn navigate(&mut self, up: bool) {
        self.selected = move_selection(self.selected, self.rows.len(), up);
        if let Some(next) = self.visible_selection() {
            self.scroll.scroll_to_item(next);
        }
    }
}
impl Workbench {
    fn jumps(&self, handle: Option<WindowHandle<Self>>, cx: &App, entries: &mut Vec<Entry>) {
        for (i, p) in self
            .shells
            .iter()
            .chain(self.pages.extra.iter())
            .enumerate()
        {
            if i < self.shells.len() && self.pages.closed[0] {
                continue;
            }
            let name = if i >= self.shells.len() {
                format!("Shell {}", i - self.shells.len() + 1)
            } else {
                self.terminals
                    .tabs
                    .get(i)
                    .map(terminals::label)
                    .unwrap_or_else(|| format!("Shell {}", i + 1))
            };
            for p in p.leaves() {
                let name = p.titles.display(true, &name);
                let detail = p
                    .directory()
                    .unwrap_or_else(|| self.session.root.clone())
                    .display()
                    .to_string();
                let detail = std::env::home_dir()
                    .and_then(|dir| {
                        std::path::Path::new(&detail)
                            .strip_prefix(dir)
                            .ok()
                            .map(|p| std::path::Path::new("~").join(p).display().to_string())
                    })
                    .unwrap_or(detail);
                let detail = if name.contains(&detail) {
                    String::new()
                } else {
                    detail
                };
                entries.push(Entry {
                    title: format!("Focus: {name}"),
                    detail,
                    color: self.pages.tab_color,
                    target: Target::Jump(handle, p.view.focus_handle(cx)),
                });
            }
        }
    }
    pub(super) fn toggle_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal == Some(Modal::Palette) {
            return self.act(Op::Escape, w, cx);
        }
        if self.focused_terminal(w, cx).is_none() {
            return;
        }
        let mut entries = commands::list()
            .into_iter()
            .filter(|c| supported(&c.key))
            .map(|c| Entry {
                title: c.title.clone(),
                detail: c.description.clone(),
                color: None,
                target: Target::Command(c),
            })
            .collect::<Vec<_>>();
        self.jumps(None, cx, &mut entries);
        for h in projects::all_windows(cx) {
            if h.window_id() != w.window_handle().window_id()
                && let Ok(s) = h.read(cx)
            {
                s.jumps(Some(h), cx, &mut entries)
            }
        }
        entries.sort_by_cached_key(|e| workbench_services::collation::CommandTitle::new(&e.title));
        entries.splice(
            0..0,
            updates::commands(cx).into_iter().map(|c| Entry {
                title: c.title.clone(),
                detail: c.detail.into(),
                color: None,
                target: Target::Update(c),
            }),
        );
        self.palette.entries = entries;
        self.palette.selected = None;
        self.palette.filter(String::new());
        self.palette.field.set_query(tr("执行命令…"), Some(""));
        self.open_modal(Modal::Palette, w, cx);
        self.palette.field.view.focus_handle(cx).focus(w, cx)
    }
    pub(super) fn poll_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.palette;
        let Some((text, cmd)) = p.field.query() else {
            return;
        };
        if text != p.query {
            p.filter(text);
            cx.notify()
        }
        match cmd {
            -1 | 1 => {
                p.navigate(cmd < 0);
                cx.notify()
            }
            2 => {
                let i = p.visible_selection();
                self.run_palette(i, w, cx)
            }
            3 => self.act(Op::Escape, w, cx),
            _ => (),
        }
    }
    pub(super) fn present_requested(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() || self.source.composing() {
            return;
        }
        let incoming = self
            .shells
            .iter()
            .chain(&self.pages.extra)
            .flat_map(Deck::leaves)
            .chain(self.tools.service_panes())
            .find_map(|p| {
                p.take_present()
                    .map(|reason| (p.view.focus_handle(cx), reason))
            });
        if let Some((focus, reason)) = incoming {
            if ghostty_host::titles::quick_host(w) {
                ghostty_host::titles::quick_present(w, true);
            }
            self.jump_to(
                focus,
                reason == ghostty_host::notifications::Presentation::Highlight,
                w,
                cx,
            );
        }
    }
    pub(super) fn jump_to(
        &mut self,
        focus: FocusHandle,
        highlight: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() || self.source.composing() {
            return;
        }
        if self.mode == Mode::Ordinary {
            if !self.shells[0].select_focus(&focus, cx) {
                return;
            }
            self.shells[0].show(true);
            focus.focus(w, cx);
        } else if !self.pages.closed[0]
            && let Some(i) = self
                .shells
                .iter_mut()
                .position(|d| d.select_focus(&focus, cx))
        {
            self.select_page(0, w, cx);
            // A presentation request only selects a live terminal. It must
            // never restart an exited shell or start a replacement Codex.
            self.focus_existing_terminal(i, w, cx);
        } else if let Some(i) = self
            .pages
            .extra
            .iter_mut()
            .position(|d| d.select_focus(&focus, cx))
        {
            self.select_page(i + 2, w, cx)
        } else if !self.focus_service_leaf(&focus, w, cx) {
            return;
        }
        w.activate_window();
        cx.notify();
        if highlight {
            self.highlight_terminal(focus.clone(), cx);
            // The palette or native sheet may finish tearing down after us.
            // Retry lost focus once without undoing another deliberate click.
            cx.spawn_in(w, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                crate::sheet::update_origin(&this, cx, |s, w, cx| {
                    if s.modal.is_none()
                        && !s.source.composing()
                        && w.focused(cx).is_none()
                        && s.deck().is_some_and(|d| d.view.focus_handle(cx) == focus)
                    {
                        focus.focus(w, cx);
                    }
                });
            })
            .detach();
        }
    }
    fn close_from_palette(&mut self, binding: &str, w: &mut Window, cx: &mut Context<Self>) {
        let scope = match binding {
            "close_tab:other" => page_close::Scope::Others,
            "close_tab:right" => page_close::Scope::Right,
            "close_tab" | "close_tab:this" => return self.close_tab_action(w, cx),
            _ => return,
        };
        if self.mode == Mode::Ordinary {
            self.request_native_tabs(scope, w, cx);
        } else {
            let slot = self
                .pages
                .selected
                .map_or(usize::from(self.tools.visible), |i| i + 2);
            self.request_pages(slot, scope, w, cx);
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn palette_binding(
        &mut self,
        action: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.toggle_palette(w, cx);
        if self.modal != Some(Modal::Palette) {
            return false;
        }
        if action == "move_tab:1"
            && let Some(color) = self.pages.tab_color
        {
            let best = ghostty_host::titles::named_colors()
                .into_iter()
                .map(|(name, rgb)| (name, color_score(color, &[rgb])))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((name, score)) = best
                && score > 0.
            {
                self.palette.filter(name.to_uppercase());
                let first = self
                    .palette
                    .rows
                    .first()
                    .map(|&id| &self.palette.entries[id]);
                if first.is_some_and(|v| {
                    v.color == Some(color) && matches!(v.target, Target::Jump(None, _))
                }) {
                    eprintln!("Palette named_color=true ranked=true");
                }
                self.palette.filter(String::new());
            }
        }
        let index=self.palette.rows.iter().position(|&i|matches!(&self.palette.entries[i].target,Target::Command(c) if c.binding()==action));
        if index.is_none() {
            let missing = commands::list()
                .into_iter()
                .filter(|c| !supported(&c.key))
                .map(|c| c.key)
                .collect::<std::collections::BTreeSet<_>>();
            eprintln!("Palette missing={action} excluded={missing:?}");
        }
        self.run_palette(index, w, cx);
        index.is_some()
    }
    #[cfg(debug_assertions)]
    pub(super) fn palette_fixture(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let file = Store::new(self.session.root.join(".git/prefs"))
            .terminal_config()
            .unwrap();
        match step {
            943 => {
                let base = include_str!("../../../resources/terminal.conf");
                std::fs::write(&file,format!("{base}\nkeybind = desk/ctrl+d=deactivate_key_table\ncommand-palette-entry = title:WB Desk Custom,description:临时组合键,action:activate_key_table:desk\ncommand-palette-entry = title:WB Unavailable,action:toggle_tab_overview\n")).unwrap();
                self.terminal_config(false, cx);
                self.engine.config_errors().0 == 0
            }
            944 => {
                self.toggle_palette(w, cx);
                if self.modal != Some(Modal::Palette) {
                    return false;
                }
                let p = &mut self.palette;
                let configured = commands::list();
                let expected = configured.iter().filter(|cmd| supported(&cmd.key)).count();
                let actual = p
                    .entries
                    .iter()
                    .filter(|entry| matches!(entry.target, Target::Command(_)))
                    .count();
                if actual != expected
                    || !configured.iter().any(|v| v.title == "WB Unavailable")
                    || p.entries.iter().any(|v| v.title == "WB Unavailable")
                {
                    return false;
                }
                p.navigate(true);
                let last = p.selected;
                p.filter(" 临时组合键 ".into());
                if p.visible_selection() != Some(0) || p.rows.len() != 1 {
                    return false;
                }
                p.filter("WB_NO_MATCH_DELTA".into());
                if p.visible_selection().is_some() || p.selected != last {
                    return false;
                }
                p.filter(String::new());
                if p.selected != last || last != p.rows.len().checked_sub(1) {
                    return false;
                }
                p.navigate(false);
                if p.visible_selection() != Some(0) {
                    return false;
                }
                p.filter("WB Desk Custom".into());
                if p.rows.len() != 1 {
                    return false;
                }
                eprintln!(
                    "Palette configured={actual} filtered={} cursor_restored=true no_match=true",
                    configured.len() - actual
                );
                let choice = p.visible_selection();
                self.run_palette(choice, w, cx);
                self.modal.is_none()
            }
            945 => {
                let target = &self.shells[self.active];
                let ok = target.keys().is_some_and(|v| v.tables == ["desk"])
                    && self.shells[1 - self.active].keys().is_none()
                    && target.fixture_binding(c"deactivate_key_table");
                std::fs::write(&file, include_str!("../../../resources/terminal.conf")).unwrap();
                self.terminal_config(false, cx);
                if ok {
                    eprintln!(
                        "Palette custom_table=true isolated=true original_config_restored=true"
                    );
                }
                ok
            }
            _ => false,
        }
    }

    pub(super) fn run_palette(
        &mut self,
        index: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal != Some(Modal::Palette) {
            return;
        }
        let p = &self.palette;
        let target = index
            .and_then(|i| p.rows.get(i))
            .map(|&i| p.entries[i].target.clone());
        let original = self.previous.clone();
        self.act(Op::Escape, w, cx);
        match target {
            Some(Target::Update(c)) => c.run(cx),
            Some(Target::Jump(None, f)) => self.jump_to(f, true, w, cx),
            Some(Target::Jump(Some(h), f)) => {
                let _ = h.update(cx, |s, w, cx| s.jump_to(f, true, w, cx));
            }
            Some(Target::Command(c)) => {
                let Some(p) = self.focused_terminal(w, cx) else {
                    return;
                };
                if Some(p.view.focus_handle(cx)) != original {
                    return;
                }
                if !self.host_binding(c.binding(), w, cx)
                    && self
                        .focused_terminal(w, cx)
                        .is_some_and(|pane| !pane.run_command(&c))
                {
                    self.notice = format!("{} · {}", c.title, tr("命令不可用"));
                }
                cx.notify()
            }
            None => (),
        }
    }
    pub(super) fn host_binding(
        &mut self,
        binding: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = self.focused_terminal(w, cx) else {
            return false;
        };
        let key = binding.split(':').next().unwrap_or_default();
        if let Some(op) = split_action(binding) {
            self.split(op, w, cx);
            return true;
        }
        match key {
            "prompt_surface_title" | "prompt_tab_title" => {
                self.change_title(key == "prompt_tab_title", w, cx)
            }
            "copy_title_to_clipboard" => {
                let title = p.titles.display(false, "");
                if !title.is_empty() {
                    self.engine.copy(title);
                }
            }
            "open_config" => self.terminal_config(true, cx),
            "undo" | "redo" => {
                if !self.undo_terminal(key == "redo", w, cx) {
                    ghostty_host::undo(key == "redo")
                }
            }
            "close_surface" => self.act(Op::Close, w, cx),
            "close_window" | "close_all_windows" => {
                self.request_close(key == "close_all_windows", w, cx)
            }
            "close_tab" => self.close_from_palette(binding, w, cx),
            "move_tab" => {
                if let Some(n) = binding
                    .strip_prefix("move_tab:")
                    .and_then(|s| s.parse().ok())
                {
                    if self.mode == Mode::Ordinary {
                        ghostty_host::titles::shift_tab(w, n);
                    } else if !ghostty_host::fullscreen::blocks_tabs(w)
                        && self.pages.shift(self.active_page_slot(), n)
                    {
                        cx.notify();
                    }
                }
            }
            "move_tab_to_new_window" => {
                if self.mode != Mode::Ordinary {
                    self.detach_active_page(w, cx);
                } else if ghostty_host::titles::tab_index(w) > 0 {
                    w.move_tab_to_new_window();
                }
            }
            "goto_window" => {
                ghostty_host::titles::cycle_terminal_window(w, binding == "goto_window:previous");
            }
            "toggle_visibility" => ghostty_host::titles::toggle_visibility(),
            "reset_window_size" => {
                ghostty_host::titles::default_size(w, p, true);
            }
            "toggle_window_float_on_top" | "float_window" => {
                use ghostty_host::titles;
                if !titles::quick_host(w) {
                    titles::set_floating(
                        w,
                        match binding {
                            "float_window:on" => true,
                            "float_window:off" => false,
                            _ => !titles::floating(Some(w)),
                        },
                    );
                    cx.defer(menu::refresh);
                }
            }
            "end_search" => self.clear_find(),
            "navigate_search" => self.act(Op::Match(binding == "navigate_search:previous"), w, cx),
            "new_window" => self.new_window(false, w, cx),
            "new_tab" => self.new_page(w, cx),
            "toggle_command_palette" => self.toggle_palette(w, cx),
            "goto_tab" | "previous_tab" | "next_tab" | "last_tab" => {
                let (current, count) = if self.mode == Mode::Ordinary {
                    (
                        ghostty_host::titles::tab_index(w).saturating_sub(1).max(0) as usize,
                        w.tabbed_windows().map_or(0, |tabs| tabs.len()),
                    )
                } else {
                    let slots = self.project_group(w);
                    let active = self
                        .pages
                        .selected
                        .map_or(usize::from(self.tools.visible), |i| i + 2);
                    (
                        slots.iter().position(|n| *n == active).unwrap_or(0),
                        slots.len(),
                    )
                };
                if let Some(index) = tab_destination(binding, current, count) {
                    self.select_visible(index, w, cx)
                }
            }
            "inspector" if matches!(binding, "inspector" | "inspector:toggle") => {
                w.dispatch_action(Box::new(menu::Inspector), cx)
            }
            "toggle_quick_terminal" => w.dispatch_action(Box::new(menu::QuickTerminal), cx),
            "toggle_maximize" => w.zoom_window(),
            "toggle_fullscreen" => self.toggle_page_fullscreen(binding, w, cx),
            "quit" => self.act(Op::Quit, w, cx),
            "check_for_updates" => w.dispatch_action(Box::new(menu::CheckUpdates), cx),
            "reload_config" => self.terminal_config(false, cx),
            "start_search" => self.open_search_with(
                true,
                binding.strip_prefix("start_search:").unwrap_or(""),
                w,
                cx,
            ),
            "search_selection" => {
                if p.has_terminal_selection() {
                    self.open_search(true, w, cx);
                    self.search.find_selected();
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
    fn palette_row(
        &self,
        i: usize,
        entry: &Entry,
        accent: u32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = &self.palette;
        let active = palette.visible_selection() == Some(i);
        let emphasis = matches!(&entry.target,Target::Update(c) if c.icon.is_some());
        let secondary = theme::foreground(DIM);
        let mut selected = rgb(accent);
        selected.a = 0.2;
        let mut hover = secondary;
        hover.a = 0.2;
        let q = palette.query.trim();
        let subtitle = if matches(&entry.title, q) { "" } else { q };
        div()
            .control_row("command-item", i)
            .role(Role::Button)
            .aria_label(entry.title.clone())
            .aria_selected(active)
            .w_full()
            .flex_none()
            .rounded(px(5.))
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(8.))
            .when(active, |d| d.bg(selected))
            .when(!active, |d| d.hover(move |d| d.bg(hover)))
            .when(emphasis, |d| {
                d.font_weight(FontWeight::MEDIUM).when(!active, |d| {
                    d.border(px(1.5))
                        .border_color(rgb(accent).opacity(0.3))
                        .p(px(6.5))
                })
            })
            .when_some(entry.color, |d, color| {
                d.child(div().flex_none().size(px(8.)).rounded_full().bg(rgb(color)))
            })
            .when_some(
                match &entry.target {
                    Target::Jump(..) => Some("rectangle.on.rectangle"),
                    Target::Update(c) => c.icon,
                    _ => None,
                },
                |d, icon| {
                    d.child(chrome::icon(
                        icon,
                        if emphasis {
                            accent
                        } else {
                            u32::from(secondary) >> 8
                        },
                        14,
                    ))
                },
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().child(highlight(&entry.title, q, accent)))
                    .when(!entry.detail.is_empty(), |d| {
                        d.child(
                            fonts::interface_caption(div(), cx)
                                .text_color(secondary)
                                .child(highlight(&entry.detail, subtitle, accent)),
                        )
                    }),
            )
            .map(|row| match &entry.target {
                Target::Update(c) if !c.badge.is_empty() => row.child(
                    fonts::interface_caption(div(), cx)
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .px(px(7.))
                        .py(px(3.))
                        .rounded_full()
                        .bg(rgb(accent).opacity(0.15))
                        .text_color(rgb(accent))
                        .child(c.badge.clone()),
                ),
                Target::Command(c) if !c.shortcut.is_empty() => row.child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(1.))
                        .text_color(secondary)
                        .children(shortcut_symbols(&c.shortcut).map(|symbol| {
                            div().min_w(px(13.)).text_center().child(symbol.to_owned())
                        })),
                ),
                _ => row,
            })
            .when(
                !matches!(entry.target, Target::Jump(..)) && !entry.detail.is_empty(),
                |row| row.tooltip(finder::path_help(entry.detail.clone())),
            )
            .on_click(cx.listener(move |s, _, w, cx| s.run_palette(Some(i), w, cx)))
    }

    pub(super) fn palette_sheet(&self, w: &Window, cx: &Context<Self>) -> Div {
        let p = &self.palette;
        let accent = ghostty_host::system_accent();
        let font_size = cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(20) as f32;
        let height = (font_size * 1.2 + 32.).ceil().max(48.);
        let card = fonts::apply(div(), cx, 0)
            .w(px(500.))
            .max_w_full()
            .rounded(px(10.))
            .overflow_hidden()
            .bg(rgb(ghostty_host::terminal_colors().0))
            .border_1()
            .border_color(theme::foreground(INK).opacity(0.21))
            .shadow(vec![
                BoxShadow::new(px(0.), px(12.), rgba(0x00000040).into()).blur_radius(px(32.)),
            ])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(px(16.))
                    .py(px(13.))
                    .h(px(height))
                    .border_b_1()
                    .border_color(theme::rule())
                    .child(p.field.view.clone()),
            )
            .when(p.rows.is_empty(), |d| {
                d.child(
                    div()
                        .p(px(16.))
                        .text_color(theme::foreground(DIM))
                        .child(tr("没有匹配项")),
                )
            })
            .when(!p.rows.is_empty(), |d| {
                d.child(
                    div()
                        .id("command-results")
                        .max_h(px(200.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(10.))
                        .overflow_y_scroll()
                        .track_scroll(&p.scroll)
                        .children(p.rows.iter().enumerate().filter_map(|(i, index)| {
                            Some(self.palette_row(i, p.entries.get(*index)?, accent, cx))
                        })),
                )
            });
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(w.viewport_size().height * 0.05 + px(16.))
            .px(px(16.))
            .track_focus(&self.modal_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| s.act(Op::Escape, w, cx)),
            )
            .child(card)
    }
}

#[core::prelude::v1::test]
fn initial_and_substring_search() {
    assert_eq!(indices("İ😀 文档", "😀").unwrap()[0], 2..6);
    assert!(matches("Toggle Read-Only Mode", "trm"));
    assert!(matches("Toggle Read-Only Mode", "read-o"));
    assert!(!matches("Toggle Read-Only Mode", "tmr"));
    assert!(matches("Focus: 工作区", "工作"));
    assert!(matches("Straße", "STRASSE"));
    assert_eq!(indices("👩‍💻 Cafe\u{301}", "é").unwrap()[0], 15..18);
    assert_eq!(indices("👩‍💻 Test", "👩‍💻t").unwrap()[0], 0..11);
}

#[core::prelude::v1::test]
fn preserves_selection_and_trims_queries() {
    assert_eq!(selection(None, "  "), None);
    assert_eq!(selection(None, " cmd "), Some(0));
    let cursor = selection(Some(4), "x");
    assert_eq!(visible_selection(cursor, 2), Some(1));
    assert_eq!(visible_selection(cursor, 0), None);
    assert_eq!(visible_selection(selection(cursor, ""), 9), Some(4));
    assert_eq!(selection(Some(0), ""), None);
    assert_eq!(move_selection(cursor, 0, true), Some(4));
    assert_eq!(move_selection(cursor, 2, true), Some(3));
    assert_eq!(move_selection(cursor, 2, false), Some(0));
    assert_eq!(move_selection(None, 3, true), Some(2));
    assert_eq!(move_selection(None, 3, false), Some(0));
    assert_eq!(move_selection(Some(0), 3, true), Some(2));
    assert_eq!(move_selection(Some(2), 3, false), Some(0));
}
#[core::prelude::v1::test]
fn mac_command_filter_keeps_configured_terminal_actions() {
    for key in [
        "toggle_tab_overview",
        "toggle_window_decorations",
        "prompt_window_title",
        "show_gtk_inspector",
    ] {
        assert!(!supported(key));
    }
    for key in [
        "search",
        "adjust_selection",
        "scroll_to_row",
        "cursor_key",
        "set_surface_title",
        "set_tab_title",
        "activate_key_table",
        "activate_key_table_once",
        "deactivate_key_table",
        "end_key_sequence",
        "new_split",
        "goto_split",
        "show_on_screen_keyboard",
    ] {
        assert!(supported(key));
    }
}

fn tab_destination(binding: &str, current: usize, count: usize) -> Option<usize> {
    if count == 0 || current >= count {
        return None;
    }
    match binding {
        "previous_tab" | "goto_tab:-1" => Some((current + count - 1) % count),
        "next_tab" | "goto_tab:-2" => Some((current + 1) % count),
        "last_tab" | "goto_tab:-3" => Some(count - 1),
        _ => binding
            .strip_prefix("goto_tab:")?
            .parse::<usize>()
            .ok()?
            .checked_sub(1)
            .filter(|i| *i < count),
    }
}
#[core::prelude::v1::test]
fn terminal_tabs_resolve_visible_slots() {
    assert_eq!(tab_destination("goto_tab:-1", 0, 3), Some(2));
    assert_eq!(tab_destination("next_tab", 2, 3), Some(0));
    assert_eq!(tab_destination("goto_tab:2", 0, 3), Some(1));
    assert_eq!(tab_destination("goto_tab:0", 0, 3), None);
    assert_eq!(tab_destination("goto_tab:3", 0, 2), None);
    assert_eq!(tab_destination("last_tab", 0, 0), None);
}
