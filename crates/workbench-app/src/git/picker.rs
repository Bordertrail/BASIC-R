use super::*;
use ghostty_host::titles::popover;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    Remote,
    Tag(usize),
    From,
    Into,
    Stash,
    Diff,
    Whole(u64),
}

impl Pick {
    fn list_label(self) -> &'static str {
        tr(match self {
            Self::Remote | Self::Tag(_) => "远程仓库",
            Self::Diff => "差异文件",
            Self::Stash => "储藏",
            Self::From => "来源分支",
            Self::Into => "目标本地分支",
            Self::Whole(_) => "整个文件",
        })
    }
    fn slot(self) -> usize {
        match self {
            Self::Remote => 0,
            Self::Tag(_) => 1,
            Self::Stash => 2,
            Self::Diff => 3,
            Self::From => 4,
            Self::Into => 5,
            Self::Whole(_) => 6,
        }
    }
}

type Anchor = Rc<Cell<Bounds<Pixels>>>;
#[derive(Default)]
pub(super) struct Anchors([Anchor; 7]);
impl Anchors {
    pub(super) fn whole(&self) -> Anchor {
        self.0[Pick::Whole(0).slot()].clone()
    }
}

/// Each presentation keeps the immutable labels from the originating repo.
/// A key event from a previously closed panel must never select a new ref.
struct Options {
    owner: WeakEntity<Workbench>,
    parent: AnyWindowHandle,
    kind: Pick,
    page: Page,
    generation: u64,
    choices: Vec<String>,
    selected: usize,
    highlighted: Cell<usize>,
    anchor: Anchor,
    whole_size: Option<Size<Pixels>>,
    destructive: Option<(usize, Rgba)>,
    keyboard: Cell<bool>,
}
impl Options {
    fn size(&self) -> Size<Pixels> {
        if let Some(size) = self.whole_size {
            return size;
        }
        size(
            px(if self.kind == Pick::Diff { 335. } else { 200. }),
            px((self.choices.len().min(6) * 28 + 8) as f32),
        )
    }
    fn current(&self, owner: &Workbench) -> bool {
        if owner.git.writing
            || owner.git.loading
            || owner.git.page != self.page
            || owner.git.generation != self.generation
        {
            return false;
        }
        match self.kind {
            Pick::Tag(i) => owner.modal == Some(Modal::Ref(RefOp::Push(i))),
            Pick::Stash => owner.modal == Some(Modal::Returning),
            Pick::Remote | Pick::Diff => owner.git.visible && owner.modal.is_none(),
            Pick::From | Pick::Into => false,
            Pick::Whole(id) => {
                owner.modal == Some(Modal::Conflict)
                    && owner.conflict.whole_parent(id) == Some(self.parent)
            }
        }
    }
}
pub(super) struct Popup {
    data: Rc<Options>,
    child: Option<WindowHandle<OptionList>>,
    #[cfg(debug_assertions)]
    pending_key: Option<&'static str>,
}
struct OptionList {
    data: Rc<Options>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}
impl OptionList {
    fn finish(&self, index: Option<usize>, cx: &mut Context<Self>) {
        let data = self.data.clone();
        cx.defer(move |cx| {
            let _ = data.parent.update(cx, |_, w, cx| {
                let _ = data.owner.update(cx, |s, cx| {
                    let Some(p) = s.git.picker.as_ref().filter(|p| Rc::ptr_eq(&p.data, &data))
                    else {
                        return;
                    };
                    let attached = p.child.is_some_and(|child| {
                        child
                            .update(cx, |_, child, _| popover::attached(w, child))
                            .unwrap_or(false)
                    });
                    s.dismiss_git_options(w, cx);
                    #[cfg(debug_assertions)]
                    if data.kind == Pick::Diff && std::env::var_os("WB_PICKERS_TEST").is_some() {
                        eprintln!(
                            "Diff picker finish page={:?} old={} new={index:?} attached={attached} current={}",
                            data.page, data.selected, data.current(s)
                        );
                    }
                    if attached
                        && data.current(s)
                        && let Some(i) = index
                    {
                        s.select_option(&data, i, w, cx);
                    }
                });
            });
        });
    }
    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let i = self.data.highlighted.get();
        let count = self.data.choices.len();
        // The whole-file conflict popover contains buttons, not a ProjectGitList.
        // A move command must not choose a side of a conflict.
        let action = if matches!(self.data.kind, Pick::Whole(_)) {
            navigation::list_key(e, count, Some(i), true)
        } else {
            navigate(e, count, Some(i))
        };
        let action = action.or_else(|| {
            if e.keystroke.modifiers != Modifiers::default() {
                return None;
            }
            match e.keystroke.key.as_str() {
                "pageup" => Some(Navigation::Select(i.saturating_sub(6))),
                "pagedown" => Some(Navigation::Select((i + 6).min(count - 1))),
                _ => None,
            }
        });
        match action {
            Some(Navigation::Select(next)) => {
                self.data.highlighted.set(next);
                self.data.keyboard.set(true);
                self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                cx.notify();
            }
            Some(Navigation::Open) => self.finish(Some(i), cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}
impl Render for OptionList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.data.choices.len();
        let base = fonts::apply(div().font_family(".SystemUIFont").text_size(px(13.)), cx, 0)
            .size_full()
            .bg(theme::surface(PANEL))
            .text_color(theme::foreground(INK))
            .track_focus(&self.focus)
            .on_action(cx.listener(|s, _: &Escape, _, cx| s.finish(None, cx)))
            .on_action(cx.listener(|s, _: &CloseWindow, _, cx| s.finish(None, cx)))
            .on_key_down(cx.listener(Self::key));
        if matches!(self.data.kind, Pick::Whole(_)) {
            let mut menu = base.p(px(10.)).flex().flex_col().items_start().gap(px(10.));
            for (i, label) in self.data.choices.iter().enumerate() {
                menu = menu.child(
                    div()
                        .id(("choose-conflict-side", i))
                        .role(Role::Button)
                        .aria_label(label.clone())
                        .when(
                            self.data.keyboard.get() && self.data.highlighted.get() == i,
                            |d| d.aria_active_descendant(),
                        )
                        .cursor_pointer()
                        .when(
                            self.data.keyboard.get() && self.data.highlighted.get() == i,
                            |d| d.bg(theme::foreground(INK).opacity(0.13)),
                        )
                        .when_some(
                            self.data.destructive.filter(|(idx, _)| *idx == i),
                            |d, (_, color)| d.text_color(color),
                        )
                        .hover(|d| d.bg(theme::foreground(INK).opacity(0.08)))
                        .child(label.clone())
                        .on_click(cx.listener(move |s, _, _, cx| s.finish(Some(i), cx))),
                );
            }
            return menu.id("git-conflict-options");
        }
        base.id("git-option-list")
            .git_list(self.data.kind.list_label())
            .p(px(4.))
            .child(
                uniform_list(
                    "git-options",
                    count,
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let name = &s.data.choices[i];
                                div()
                                    .id(("git-option", i))
                                    .role(Role::Button)
                                    .aria_label(name.clone())
                                    .aria_selected(s.data.selected == i)
                                    .when(i == s.data.highlighted.get(), |d| {
                                        d.aria_active_descendant()
                                    })
                                    .w_full()
                                    .h(px(28.))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .p(px(5.))
                                    .cursor_pointer()
                                    .tooltip(finder::path_help(name.clone()))
                                    .when(i == s.data.highlighted.get(), |d| {
                                        d.bg(theme::foreground(INK).opacity(0.13))
                                    })
                                    .child(
                                        div()
                                            .w(px(12.))
                                            .flex_none()
                                            .opacity(if s.data.selected == i { 1. } else { 0. })
                                            .child(chrome::icon("checkmark", chrome::muted(), 11)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_ellipsis_middle()
                                            .child(name.clone()),
                                    )
                                    .on_click(cx.listener(move |s, _, _, cx| s.finish(Some(i), cx)))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .track_scroll(&self.scroll),
            )
    }
}
impl Workbench {
    fn diff_options(&self) -> (&[String], Option<usize>) {
        match self.git.page {
            Page::Refs => {
                let r = &self.git.refs;
                (
                    &r.paths,
                    r.path
                        .as_ref()
                        .and_then(|name| r.paths.iter().position(|p| p == name)),
                )
            }
            Page::History => {
                let t = &self.git.timeline;
                (&t.paths, t.file)
            }
            _ => (&[], None),
        }
    }
    fn options(&self, kind: Pick) -> (usize, Vec<String>) {
        let b = &self.git.board;
        let r = &self.git.returning;
        match kind {
            Pick::From | Pick::Into => (usize::MAX, Vec::new()),
            Pick::Whole(_) => (
                0,
                self.conflict
                    .whole_choices()
                    .into_iter()
                    .map(|(_, s)| tr(s).to_owned())
                    .collect(),
            ),
            Pick::Stash => (
                r.selected,
                r.entries
                    .iter()
                    .map(|v| format!("{} · {}", v.stash.as_deref().unwrap_or(""), v.subject))
                    .collect(),
            ),
            Pick::Remote => (b.remote, b.remotes.clone()),
            Pick::Tag(i) => (
                i,
                self.git
                    .refs
                    .review
                    .as_ref()
                    .map(|v| v.remotes.clone())
                    .unwrap_or_default(),
            ),
            Pick::Diff => {
                let (paths, selected) = self.diff_options();
                if paths.is_empty() {
                    return (0, vec![]);
                }
                let all = std::iter::once(tr("全部文件").to_owned());
                (
                    selected.map_or(0, |i| i + 1),
                    all.chain(paths.iter().cloned()).collect(),
                )
            }
        }
    }
    pub(super) fn show_options(&mut self, kind: Pick, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.writing || self.git.loading || self.git.board.reviewing {
            return;
        }
        if matches!(kind, Pick::From | Pick::Into) {
            self.branch_menu(kind == Pick::Into, None, w);
            return;
        }
        if self.dismiss_git_options(w, cx) {
            return;
        }
        let (selected, choices) = self.options(kind);
        if choices.is_empty() || selected >= choices.len() {
            return;
        }
        let mut parent = w.window_handle();
        let mut whole_size = None;
        let mut destructive = None;
        if let Pick::Whole(id) = kind {
            let Some(window) = self.conflict.whole_parent(id) else {
                return;
            };
            parent = window;
            let width = choices
                .iter()
                .map(|s| popover::title_width(s).ceil())
                .fold(0f32, f32::max);
            let line =
                (cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13) as f32 * 1.5).ceil();
            whole_size = Some(size(
                px(width + 24.),
                px(10. + choices.len() as f32 * (line + 10.)),
            ));
            destructive = self
                .conflict
                .whole_choices()
                .iter()
                .position(|(i, _)| *i == 0)
                .map(|i| (i, self.git_removed()));
        }
        let data = Rc::new(Options {
            owner: cx.weak_entity(),
            parent,
            whole_size,
            destructive,
            keyboard: Cell::new(false),
            kind,
            page: self.git.page,
            generation: self.git.generation,
            choices,
            selected,
            highlighted: Cell::new(selected),
            anchor: self.git.anchors.0[kind.slot()].clone(),
        });
        if !data.current(self) {
            return;
        }
        self.git.picker = Some(Popup {
            data: data.clone(),
            child: None,
            #[cfg(debug_assertions)]
            pending_key: None,
        });
        let view = data.clone();
        let options = crate::sheet::popover_options(w, data.size(), cx);
        let pending = cx.open_window(options, move |child, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(child, cx);
                child.on_window_should_close(cx, |_, _| false);
                let scroll = UniformListScrollHandle::new();
                scroll.scroll_to_item(selected, ScrollStrategy::Nearest);
                OptionList {
                    data: view,
                    focus,
                    scroll,
                }
            })
        });
        cx.spawn(async move |this, cx| {
            let result = pending.await;
            let mounted = data
                .parent
                .update(cx, |_, parent, cx| {
                    this.update(cx, |s, cx| {
                        if !s
                            .git
                            .picker
                            .as_ref()
                            .is_some_and(|p| Rc::ptr_eq(&p.data, &data))
                        {
                            return false;
                        }
                        if let Ok(handle) = &result
                            && data.current(s)
                            && handle
                                .update(cx, |_, child, _| {
                                    popover::present(parent, child, data.anchor.get(), false)
                                })
                                .unwrap_or(false)
                        {
                            s.git.picker.as_mut().unwrap().child = Some(*handle);
                            cx.notify();
                            return true;
                        }
                        s.dismiss_git_options(parent, cx);
                        false
                    })
                    .unwrap_or(false)
                })
                .unwrap_or(false);
            if !mounted && let Ok(handle) = result {
                let _ = handle.update(cx, |_, child, _| child.remove_window());
            }
        })
        .detach();
    }
    pub(crate) fn close_git_options(&mut self, cx: &mut App) -> bool {
        let Some(popup) = self.git.picker.take() else {
            return false;
        };
        if matches!(popup.data.kind, Pick::Whole(_)) {
            self.conflict.menu = false;
        }
        if let Some(child) = popup.child {
            cx.defer(move |cx| {
                let _ = child.update(cx, |_, w, _| {
                    popover::dismiss(w);
                    w.remove_window();
                });
            });
        }
        true
    }
    pub(crate) fn dismiss_git_options(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.close_git_options(cx) {
            return false;
        }
        cx.notify();
        true
    }
    pub(crate) fn poll_git_options(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.git.picker else { return };
        if !p.data.current(self) {
            self.dismiss_git_options(w, cx);
            return;
        }
        let Some(handle) = p.child else {
            return;
        };
        let anchor = p.data.anchor.get();
        let size = p.data.size();
        if !handle
            .update(cx, |_, child, _| popover::update(child, anchor, size))
            .unwrap_or(false)
        {
            self.dismiss_git_options(w, cx);
            #[cfg(debug_assertions)]
            return;
        }
        #[cfg(debug_assertions)]
        if let Some(key) = p.pending_key {
            let parent = p.data.parent;
            let ready = if parent == w.window_handle() {
                handle
                    .update(cx, |view, child, _| {
                        popover::attached(w, child) && view.focus.is_focused(child)
                    })
                    .unwrap_or(false)
            } else {
                parent
                    .update(cx, |_, w, cx| {
                        handle
                            .update(cx, |view, child, _| {
                                popover::attached(w, child) && view.focus.is_focused(child)
                            })
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
            };
            if ready {
                let diff = p.data.kind == Pick::Diff;
                self.git.picker.as_mut().unwrap().pending_key = None;
                let _ = handle.update(cx, |_, child, cx| {
                    child.defer(cx, move |w, cx| {
                        w.refresh();
                        w.draw(cx).clear(cx);
                        let handled = w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                        if diff {
                            eprintln!("Diff picker key={key} handled={handled}");
                        }
                    });
                });
            }
        }
    }
    fn select_option(&mut self, p: &Options, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let (selected, current) = self.options(p.kind);
        if selected != p.selected
            || current != p.choices
            || index >= current.len()
            || (index == selected && !matches!(p.kind, Pick::Whole(_)))
        {
            return;
        }
        match p.kind {
            Pick::Remote => self.git.board.remote = index,
            Pick::Whole(_) => {
                if let Some(&(side, _)) = self.conflict.whole_choices().get(index) {
                    self.act(Op::Conflict(ConflictOp::Whole(side)), w, cx);
                }
            }
            Pick::From | Pick::Into => return,
            Pick::Stash => self.preview_returning(index, self.git.returning.staged, cx),
            Pick::Tag(_) => self.ref_op(RefOp::Push(index), w, cx),
            Pick::Diff => {
                let file = index.checked_sub(1);
                if self.git.page == Page::Refs {
                    self.inspect_ref(None, file.map(|_| current[index].clone()), cx);
                } else if let Some(i) = self.git.timeline.selected {
                    self.select_revision(i, file, cx);
                }
            }
        }
        cx.notify();
    }
    pub(super) fn git_picker(&self, kind: Pick, label: &'static str, cx: &Context<Self>) -> Div {
        let b = &self.git.board;
        let value = match kind {
            Pick::From => b.source().map(|r| r.name.clone()),
            Pick::Into => b
                .target
                .and_then(|i| b.branches.get(i))
                .map(|r| r.name.clone()),
            Pick::Remote => b.remotes.get(b.remote).cloned(),
            Pick::Whole(_) => None,
            Pick::Tag(i) => self
                .git
                .refs
                .review
                .as_ref()
                .and_then(|s| s.remotes.get(i))
                .cloned(),
            Pick::Stash => self
                .git
                .returning
                .entries
                .get(self.git.returning.selected)
                .map(|r| format!("{} · {}", r.stash.as_deref().unwrap_or(""), r.subject)),
            Pick::Diff => {
                let (paths, index) = self.diff_options();
                Some(
                    index
                        .and_then(|i| paths.get(i))
                        .cloned()
                        .unwrap_or_else(|| tr("全部文件").into()),
                )
            }
        }
        .unwrap_or_else(|| "—".into());
        let enabled = !self.git.loading && !self.git.writing && !self.git.board.reviewing;
        let anchor = self.git.anchors.0[kind.slot()].clone();
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_color(theme::foreground(DIM))
            .when(kind != Pick::Diff && !label.is_empty(), |d| {
                d.child(tr(label))
            })
            .on_children_prepainted(move |frames, _, _| {
                if let Some(button) = frames.last() {
                    anchor.set(*button);
                }
            })
            .child(
                div()
                    .id(("git-choose", kind.slot()))
                    .role(Role::Button)
                    .aria_label(if matches!(kind, Pick::From | Pick::Into) {
                        tr(label)
                    } else {
                        kind.list_label()
                    })
                    .aria_value(value.clone())
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .py(px(4.))
                    .bg(theme::foreground(INK).opacity(0.08))
                    .text_color(theme::foreground(INK))
                    .tooltip(finder::path_help(value.clone()))
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(160.))
                            .truncate()
                            .text_ellipsis_middle()
                            .child(value),
                    )
                    .child(chrome::icon("chevron.down", chrome::muted(), 9))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |s, _, w, cx| s.show_options(kind, w, cx)))
                    })
                    .when(!enabled, |d| d.opacity(0.45)),
            )
    }
    #[cfg(debug_assertions)]
    pub(super) fn whole_picker_ready(
        &self,
        highlighted: usize,
        capture: Option<&std::ffi::CStr>,
        cx: &mut App,
    ) -> bool {
        let Some(p) = &self.git.picker else {
            return false;
        };
        if !matches!(p.data.kind, Pick::Whole(_))
            || p.pending_key.is_some()
            || p.data.highlighted.get() != highlighted
        {
            return false;
        }
        let Some(handle) = p.child else {
            return false;
        };
        p.data
            .parent
            .update(cx, |_, w, cx| {
                handle
                    .update(cx, |s, child, cx| {
                        if !popover::attached(w, child) || !s.focus.is_focused(child) {
                            return false;
                        }
                        if let Some(label) = capture {
                            crate::prepare_snapshot(child, cx);
                            self.engine.fixture_window(child, label);
                        }
                        true
                    })
                    .unwrap_or(false)
            })
            .unwrap_or(false)
    }
    #[cfg(debug_assertions)]
    pub(super) fn queue_option_key(&mut self, key: &'static str) {
        self.git
            .picker
            .as_mut()
            .expect("presented picker")
            .pending_key = Some(key);
    }
}
#[cfg(debug_assertions)]
impl Workbench {
    pub(crate) fn picker_waiting(&self, next: u32, cx: &mut App) -> bool {
        if self.git_review_open() {
            self.git.reviews.refresh_fixture(cx);
        }
        // Timeline rows load asynchronously. The read-only views exist only
        // after a GPUI frame has mounted the corresponding revision.
        if std::env::var_os("WB_PICKERS_TEST").is_some() {
            // Enter is dispatched at the end of an effect cycle. The popup
            // closes in a second, deferred owner update which starts the read.
            // Don't sample the old diff between dispatch and that update.
            if matches!(next.saturating_sub(4), 119 | 126 | 133) && self.git.picker.is_some() {
                return true;
            }
            if next == 4 + 4 && !self.git.refs.labels.iter().all(|label| label.visible()) {
                return true;
            }
            if next == 9 + 4 && !self.can_push_tag(1) {
                return true;
            }
            if next == 116 + 4
                && (!self.git.timeline.hash.visible() || !self.git.timeline.references.visible())
            {
                return true;
            }
            if self.git.timeline.searching()
                || (matches!(next.saturating_sub(4), 162 | 166 | 172 | 176)
                    && self.git_prompt_open())
            {
                return true;
            }
        }
        self.git
            .picker
            .as_ref()
            .is_some_and(|p| p.child.is_none() || p.pending_key.is_some())
            || self.git.loading
            || self.git.writing
            || self.git.board.reviewing
            || self.modal == Some(Modal::Returning)
                && (self.git.returning.loading
                    || self.git.returning.diff.is_none() && self.git.returning.error.is_none())
            || self.git.refs.review.as_ref().is_some_and(|s| {
                s.loading
                    || !s.laid_out.get()
                    || self.git.reviews.tag_labels().is_none_or(|labels| {
                        !labels[0].fixture_attached()
                            || s.error.is_some() && !labels[2].fixture_attached()
                            || s.preview.as_ref().is_some_and(|p| {
                                p.existing.as_ref().is_some_and(|id| id != &p.tag.object)
                                    && !labels[1].fixture_attached()
                            })
                    })
            })
    }
    pub(crate) fn picker_check(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        match step {
            1 => {
                self.select_workspace_pane(true, w, cx);
                crate::request_fixture_frame(w, cx);
            }
            2 => {
                let attached = self.git.page == Page::Board && self.git_list_focus.is_focused(w);
                let actions = w.is_action_available(&ShowFiles, cx)
                    && w.is_action_available(&ShowGit, cx)
                    && w.is_action_available(&menu::SearchProject, cx)
                    && w.is_action_available(&CloseWindow, cx);
                eprintln!("Git overview focused={attached} project_and_close={actions}");
                self.switch_page(Page::Refs, w, cx);
            }
            3 => {
                assert!(
                    self.git
                        .repo
                        .as_ref()
                        .is_some_and(|r| r.status.oid.is_none())
                );
                crate::fixture::control("new-tag", w, cx);
            }
            4 => {
                assert!(self.modal.is_none() && !self.git.writing);
                eprintln!("Ref controls unborn_visible=true disabled=true");
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], c"refs-unborn");
            }
            _ => {}
        }
        if step <= 4 {
            return;
        }
        let step = step - 4;
        let root = self.session.root.clone();
        let git = |args: &[&str]| {
            let r = std::process::Command::new("/usr/bin/git")
                .current_dir(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(r.status.success(), "{args:?} {:?}", r.stderr);
            String::from_utf8(r.stdout).unwrap().trim().to_owned()
        };
        if let Some(label) = match step {
            4 => Some(c"tag-inspector"),
            9 => Some(c"tag-review"),
            12 => Some(c"tag-error"),
            17 => Some(c"tag-existing"),
            21 => Some(c"tag-conflict"),
            185 => Some(c"tag-partial"),
            188 => Some(c"tag-disagreement"),
            26 => Some(c"board-linked"),
            29 => Some(c"board-create"),
            35 => Some(c"board-merge"),
            39 => Some(c"board-confirm"),
            47 => Some(c"board-switch"),
            89 => Some(c"refs-new"),
            96 => Some(c"refs-tag"),
            101 => Some(c"refs-rename"),
            109 => Some(c"refs-stash"),
            117 => Some(c"history-diff-files"),
            122 => Some(c"history-one-file"),
            134 => Some(c"branch-one-file"),
            151 => Some(c"returning-multiple"),
            154 => Some(c"returning-truncated"),
            _ => None,
        } {
            if step == 117 {
                let child = self.git.picker.as_ref().unwrap().child.unwrap();
                child
                    .update(cx, |_, child, cx| {
                        assert!(popover::attached(w, child));
                        assert_eq!(child.viewport_size(), size(px(335.), px(176.)));
                        crate::prepare_snapshot(child, cx);
                        self.engine.fixture_window(child, label);
                    })
                    .unwrap();
            } else if matches!(step, 4 | 122 | 134) {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(&self.shells[0], label);
            } else if !(23..151).contains(&step) {
                self.capture_git_review(label, cx);
            } else if step == 26 {
                crate::prepare_snapshot(w, cx);
                self.engine.fixture_screenshot(&self.shells[0], label);
            } else {
                self.capture_branch(label, cx);
            }
        }
        match step {
            1 => {
                git(&["commit", "--allow-empty", "-m", "标签提交"]);
                git(&["tag", "-a", "v1", "-m", "中文注释"]);
                for dest in ["first", "second", "mirror"] {
                    let path = format!(".git/{dest}.git");
                    git(&["init", "--bare", &path]);
                    if dest != "mirror" {
                        git(&["remote", "add", dest, &path]);
                    }
                    if dest != "first" {
                        git(&["remote", "set-url", "--add", "--push", "second", &path]);
                    }
                }
                self.refresh_git(cx);
                assert!(self.git.visible);
            }
            2 => self.switch_page(Page::Refs, w, cx),
            3 => {
                assert!(self.git.refs.tags.iter().any(|t| t == "v1"));
                self.inspect_ref(Some("v1".into()), None, cx);
            }
            5 => {
                let tag = self.git.refs.tag.as_ref().unwrap();
                assert_eq!(self.git.board.remotes.len(), 2);
                let labels = &self.git.refs.labels;
                assert!(labels[0].copied(&tag.annotation));
                assert!(labels[1].copied(&tag.subject));
                assert!(labels[2].copied(&format!("{} · {} {}", tr("目标"), tag.kind, tag.target)));
                assert!(labels[3].copied(&format!("{} · {}", tr("标签对象"), tag.object)));
                eprintln!("Tag inspector annotation=true subject=true target=true object=true");
                crate::fixture::control("review-tag", w, cx);
            }
            6 => {
                assert!(self.can_push_tag(0));
                let object = git(&["rev-parse", "refs/tags/v1"]);
                let label = format!("{} · {:.12}", tr("本地对象"), object);
                assert!(self.git.reviews.tag_labels().unwrap()[0].fixture_label_copy(&label));
                self.review_key(true, "escape", cx);
            }
            7 => {
                assert!(
                    self.git.picker.is_none() && self.modal == Some(Modal::Ref(RefOp::Push(0)))
                );
                self.review_key(true, "down", cx);
            }
            8 => {
                assert_eq!(self.git.picker.as_ref().unwrap().data.highlighted.get(), 1);
                self.review_key(false, "enter", cx);
            }
            10 => {
                assert!(self.can_push_tag(1) && !self.can_push_tag(0));
                let sheet = self.git.refs.review.as_ref().unwrap();
                assert_eq!(sheet.preview.as_ref().unwrap().destination_count(), 2);
                self.submit_ref(RefOp::Push(0), w, cx);
                assert!(!self.git.writing);
                // Change just the reviewed destination list. All three repositories are empty.
                git(&[
                    "remote",
                    "set-url",
                    "--add",
                    "--push",
                    "second",
                    ".git/first.git",
                ]);
                self.act(Op::Confirm, w, cx);
                assert!(self.git.writing);
                self.act(Op::Escape, w, cx);
                self.act(Op::Ref(RefOp::Push(0)), w, cx);
                assert!(self.modal == Some(Modal::Ref(RefOp::Push(1))));
            }
            11 => {
                let sheet = self.git.refs.review.as_ref().unwrap();
                assert!(sheet.preview.is_none() && !self.can_push_tag(1));
                assert!(
                    self.git.reviews.tag_labels().unwrap()[2]
                        .fixture_label_copy(sheet.error.as_deref().unwrap())
                );
                self.act(Op::Confirm, w, cx);
                assert!(!self.git.writing);
                for dest in ["first", "second", "mirror"] {
                    assert!(git(&[&format!("--git-dir=.git/{dest}.git"), "tag"]).is_empty());
                }
            }
            13 => {
                git(&[
                    "remote",
                    "set-url",
                    "--delete",
                    "--push",
                    "second",
                    "first.git",
                ]);
                self.review_click("tag-recheck", cx);
                assert!(!self.can_push_tag(1));
            }
            14 => {
                assert!(self.can_push_tag(1));
                self.review_click("ref-confirm", cx);
            }
            15 => {
                assert!(self.modal.is_none() && self.git.refs.review.is_none());
                let oid = git(&["rev-parse", "refs/tags/v1"]);
                assert!(git(&["--git-dir=.git/first.git", "tag"]).is_empty());
                for dir in ["second", "mirror"] {
                    assert_eq!(
                        git(&[
                            &format!("--git-dir=.git/{dir}.git"),
                            "rev-parse",
                            "refs/tags/v1"
                        ]),
                        oid
                    );
                }
                assert!(
                    self.git.visible
                        && self.git.repo.is_some()
                        && self.git.refs.tag.as_ref().is_some_and(|t| t.name == "v1"),
                    "refresh after push {:?}",
                    self.git.error
                );
                self.ref_op(RefOp::Push(1), w, cx);
                assert!(self.modal == Some(Modal::Ref(RefOp::Push(1))));
            }
            18 => {
                let sheet = self.git.refs.review.as_ref().unwrap();
                let p = sheet.preview.as_ref().unwrap();
                assert!(p.existing.as_ref() == Some(&p.tag.object) && !self.can_push_tag(1));
                self.act(Op::Confirm, w, cx);
                assert!(!self.git.writing);
                git(&["push", "first", "HEAD:refs/tags/v1"]);
                self.act(Op::Ref(RefOp::Push(0)), w, cx);
                self.act(Op::Ref(RefOp::Push(1)), w, cx);
                self.act(Op::Ref(RefOp::Push(0)), w, cx);
            }
            20 => {
                let object = git(&["rev-parse", "HEAD"]);
                let sheet = self.git.refs.review.as_ref().unwrap();
                let p = sheet.preview.as_ref().unwrap();
                assert!(
                    p.remote == "first"
                        && p.existing.as_ref() == Some(&object)
                        && !self.can_push_tag(0)
                );
                let label = format!("{} · {:.12}", tr("远端对象"), object);
                assert!(self.git.reviews.tag_labels().unwrap()[1].fixture_label_copy(&label));
                self.act(Op::Confirm, w, cx);
                assert!(!self.git.writing);
            }
            21 => self.review_click("ref-confirm", cx),
            22 => {
                assert!(!self.git.writing && self.modal == Some(Modal::Ref(RefOp::Push(0))));
                self.review_click("ref-cancel", cx);
            }
            23 => {
                assert!(self.modal.is_none() && self.git.refs.review.is_none());
                self.ref_op(RefOp::Push(0), w, cx);
            }
            24 => self.review_key(false, "escape", cx),
            25 => {
                assert!(self.modal.is_none() && self.git.refs.review.is_none());
                eprintln!(
                    "Tag controls review=true refresh=true submit=true conflict_blocked=true cancel=true escape=true"
                );
                assert_eq!(
                    git(&["--git-dir=.git/first.git", "rev-parse", "refs/tags/v1"]),
                    git(&["rev-parse", "HEAD"])
                );
                eprintln!(
                    "Tag sheet attached=true stale=true error_copy=true retained=true reload=true conflict=true objects_copy=true dismissed=true"
                );
                eprintln!(
                    "Picker keys=true cancel=true stale=true multiple=true selected=true existing=true"
                );
                git(&["push", "-u", "first", "main"]);
                git(&["branch", "alpha", "first/main"]);
                self.switch_page(Page::Board, w, cx);
            }
            27 => {
                let b = &mut self.git.board;
                let remote = "refs/remotes/first/main";
                assert_eq!(b.branches[b.tracking[remote]].name, "main");
                let alpha = b.branches.iter().position(|r| r.name == "alpha").unwrap();
                b.selected = Some(alpha);
                self.act(Op::Branch(BranchOp::New), w, cx);
                assert_eq!(self.git.board.source().unwrap().name, "main");
                self.act(Op::Branch(BranchOp::Submit), w, cx);
                assert!(self.modal == Some(Modal::Branch(false)) && !self.git.board.reviewing);
            }
            30 => {
                self.probe_branch_menu(false, "first/main", cx);
                assert_eq!(self.git.board.source().unwrap().name, "first/main");
                self.act(Op::Escape, w, cx);
                assert_eq!(self.git.board.selected().unwrap().name, "alpha");
                self.act(Op::Branch(BranchOp::Merge), w, cx);
            }
            32 => {
                self.probe_branch_menu(true, "alpha", cx);
                self.act(Op::Branch(BranchOp::Review), w, cx);
                self.act(Op::Branch(BranchOp::Submit), w, cx);
                assert!(self.modal == Some(Modal::Branch(true)) && !self.git.board.reviewing);
                self.probe_branch_menu(true, "main", cx);
                self.act(Op::Branch(BranchOp::Submit), w, cx);
                assert!(self.modal == Some(Modal::Branch(true)) && !self.git.board.reviewing);
            }
            36 => self.probe_sheet_action(Op::Branch(BranchOp::Review), cx),
            40 => {
                assert!(self.git.board.confirming);
                self.probe_sheet_action(Op::Escape, cx);
            }
            42 => {
                assert!(self.modal.is_none());
                assert_eq!(self.git.board.selected().unwrap().name, "alpha");
                assert_eq!(git(&["branch", "--show-current"]), "main");
                eprintln!(
                    "Board linked=true independent=true same_blocked=true review=true cancelled=true"
                );
                self.act(Op::Branch(BranchOp::Switch), w, cx);
                assert!(
                    self.git.board.reviewing,
                    "Switch did not start: {:?}",
                    self.git.error
                );
            }
            45 => {
                assert!(
                    self.modal == Some(Modal::Switch),
                    "error={:?} reviewing={} pending={} visible={}",
                    self.git.error,
                    self.git.board.reviewing,
                    self.git.board.pending.is_some(),
                    self.git.visible
                );
                self.act(Op::Branch(BranchOp::Commit), w, cx);
                assert!(!self.git.writing && self.git.board.pending.is_some());
                assert!(
                    self.git
                        .board
                        .switch_views()
                        .0
                        .query()
                        .unwrap()
                        .0
                        .contains("??  编辑.txt")
                );
                self.git
                    .board
                    .switch_views()
                    .1
                    .set_query("提交信息", Some("切换前提交😀\n\n第二行说明"));
            }
            48 => {
                assert!(self.git.board.has_commit);
                self.probe_sheet_action(Op::Branch(BranchOp::Commit), cx);
            }
            51 => assert!(self.git.board.pending.is_none() && self.modal.is_none()),
            60 => {
                assert_eq!(git(&["branch", "--show-current"]), "alpha");
                assert_eq!(
                    git(&["log", "main", "-1", "--format=%B"]),
                    "切换前提交😀\n\n第二行说明"
                );
                assert!(git(&["show", "main:编辑.txt"]).contains("before"));
                assert!(!root.join("编辑.txt").exists());
                eprintln!(
                    "Board switch_empty_blocked=true multiline=true untracked=true original_committed=true"
                );
                git(&["branch", "--unset-upstream", "alpha"]);
                self.switch_page(Page::Refs, w, cx);
            }
            64 => {
                let b = &mut self.git.board;
                b.selected = b.branches.iter().position(|v| v.name == "alpha");
                assert!(b.selected().is_some());
                self.branch_actions(Some(RefOp::Delete), w, cx);
                assert!(self.modal.is_none() && !self.git.writing);
                self.branch_actions(Some(RefOp::Actions), w, cx);
                assert!(self.git.writing);
            }
            68 => {
                assert_eq!(
                    git(&["rev-parse", "--abbrev-ref", "@{upstream}"]),
                    "first/main"
                );
                let b = &mut self.git.board;
                b.selected = b.branches.iter().position(|v| v.name == "main");
                self.branch_actions(Some(RefOp::Rename), w, cx);
                assert!(self.modal == Some(Modal::Ref(RefOp::Rename)));
                self.act(Op::Escape, w, cx);
            }
            70 => {
                self.branch_actions(Some(RefOp::Delete), w, cx);
                assert!(self.modal == Some(Modal::Ref(RefOp::Delete)));
            }
            72 | 77 | 82 => {
                use ghostty_host::titles::{self, ClosePrompt};
                assert!(self.git_prompt_open());
                self.act(Op::Confirm, w, cx);
                assert!(self.git_prompt_open() && !self.git.writing && !self.git.board.reviewing);
                titles::close_prompt(
                    w,
                    if step == 82 {
                        ClosePrompt::TestClose
                    } else {
                        ClosePrompt::TestCancel
                    },
                );
            }
            75 | 80 => {
                assert!(self.modal.is_none());
                assert_ne!(git(&["rev-parse", "alpha"]), git(&["rev-parse", "main"]));
                self.act(Op::Ref(RefOp::Merge), w, cx);
                assert!(self.modal == Some(Modal::Ref(RefOp::Merge)));
            }
            86 => {
                assert_eq!(git(&["branch", "--show-current"]), "alpha");
                assert_eq!(git(&["rev-parse", "alpha"]), git(&["rev-parse", "main"]));
                assert!(root.join("编辑.txt").exists());
                eprintln!(
                    "Ref menu current_protected=true upstream=true rename=true delete_cancel=true merge_current=true"
                );
                crate::fixture::control("new-ref", w, cx);
            }
            87 => {
                self.act(Op::Confirm, w, cx);
                assert!(self.modal == Some(Modal::Ref(RefOp::New)) && !self.git.writing);
                self.fill_git_form("  新功能  ", None);
                self.form_click("git-form-option", cx);
            }
            90 => self.form_click("ref-confirm", cx),
            93 => {
                assert_eq!(git(&["branch", "--show-current"]), "新功能");
                crate::fixture::control("new-tag", w, cx);
            }
            94 => self.fill_git_form("  v2  ", Some("说明😀\n第二行")),
            97 => self.form_click("ref-confirm", cx),
            100 => {
                assert_eq!(
                    git(&["for-each-ref", "--format=%(contents)", "refs/tags/v2"]),
                    "说明😀\n第二行"
                );
                self.git.board.selected = self
                    .git
                    .board
                    .branches
                    .iter()
                    .position(|b| b.name == "新功能");
                self.branch_actions(Some(RefOp::Rename), w, cx);
            }
            102 => {
                assert_eq!(self.form_values().unwrap().0, "新功能");
                self.form_click("ref-cancel", cx);
            }
            104 => {
                assert!(self.modal.is_none());
                self.switch_page(Page::Stash, w, cx);
            }
            106 => crate::fixture::control("stash-create", w, cx),
            107 => {
                self.act(Op::Confirm, w, cx);
                assert!(self.modal == Some(Modal::Stash) && !self.git.writing);
                self.fill_git_form("临时修改", None);
                self.form_click("git-form-option", cx);
            }
            110 => {
                assert!(self.git.timeline.untracked);
                self.form_click("ref-cancel", cx);
            }
            112 => {
                assert!(self.modal.is_none() && git(&["stash", "list"]).is_empty());
                eprintln!(
                    "Ref forms empty_blocked=true switched=true annotated=true rename_cancel=true stash_cancel=true"
                );
                for i in 0..7 {
                    std::fs::write(
                        root.join(format!("context-{i}.md")),
                        format!("section {i}\n"),
                    )
                    .unwrap();
                }
                std::fs::write(root.join("中文 文件[0].txt"), "只包含这个文件\n").unwrap();
                std::fs::write(root.join("中文 文件0.txt"), "另一个文件\n").unwrap();
                git(&["add", "-A"]);
                git(&["commit", "-m", "逐文件查看 9 个文件"]);
                self.switch_page(Page::History, w, cx);
            }
            114 => {
                let index = self
                    .git
                    .timeline
                    .data
                    .entries
                    .iter()
                    .position(|r| r.subject == "逐文件查看 9 个文件")
                    .unwrap();
                self.select_revision(index, None, cx);
            }
            115 => crate::request_fixture_frame(w, cx),
            116 => {
                let t = &self.git.timeline;
                let rev = t.current().unwrap();
                assert_eq!(t.paths.len(), 9);
                assert_eq!(t.paths.last().unwrap(), "中文 文件[0].txt");
                assert!(t.hash.copied(&rev.id[..8]));
                assert!(
                    !rev.refs.is_empty() && t.references.copied(&rev.refs.replace(" -> ", " → "))
                );
                self.show_options(Pick::Diff, w, cx);
                self.queue_option_key("end");
            }
            118 | 132 => {
                let p = self.git.picker.as_ref().unwrap();
                assert_eq!(p.data.highlighted.get(), p.data.choices.len() - 1);
                self.queue_option_key("enter");
            }
            121 | 134 => {
                assert!(self.git.picker.is_none());
                let (title, text) = self.diff_context(None).unwrap();
                assert_eq!(title, "中文 文件[0].txt");
                assert!(text.contains("只包含这个文件") && !text.contains("另一个文件"));
                let rendered = self.git.view.text().unwrap();
                assert!(rendered.contains("只包含这个文件") && !rendered.contains("另一个文件"));
            }
            123 => {
                self.show_options(Pick::Diff, w, cx);
                self.queue_option_key("home");
            }
            125 => {
                assert_eq!(self.git.picker.as_ref().unwrap().data.highlighted.get(), 0);
                self.queue_option_key("enter");
            }
            126 => {
                let t = &self.git.timeline;
                let displayed = self.git.view.text().unwrap();
                assert!(
                    self.git.picker.is_none()
                        && t.file.is_none()
                        && t.paths.len() == 9
                        && [&t.diff, &displayed].iter().all(|text| {
                            text.contains("只包含这个文件") && text.contains("另一个文件")
                        }),
                    "History reset picker={} file={:?} paths={} bytes={} displayed={}",
                    self.git.picker.is_some(),
                    t.file,
                    t.paths.len(),
                    t.diff.len(),
                    displayed.len()
                );
                eprintln!("History picker all_paths=9 both_files=true displayed=true");
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], c"history-all-files");
            }
            127 => {
                self.switch_page(Page::Refs, w, cx);
            }
            129 => {
                let b = &mut self.git.board;
                b.selected = b.branches.iter().position(|b| b.name == "main");
                assert!(b.selected.is_some());
                self.inspect_ref(None, None, cx);
            }
            131 => {
                assert_eq!(self.git.refs.paths.len(), 9);
                self.show_options(Pick::Diff, w, cx);
                self.queue_option_key("end");
            }
            135 => {
                self.show_options(Pick::Diff, w, cx);
                self.queue_option_key("home");
            }
            137 => {
                assert_eq!(self.git.picker.as_ref().unwrap().data.highlighted.get(), 0);
                assert!(popover::fixture_outside(w));
            }
            139 => {
                assert!(self.git.picker.is_none() && self.git.refs.path.is_some());
                self.show_options(Pick::Diff, w, cx);
                self.queue_option_key("home");
            }
            141 => {
                assert!(self.git.picker.is_some());
                self.refresh_git(cx);
            }
            143 => {
                assert!(self.git.picker.is_none());
                eprintln!(
                    "Git diff_picker history=true refs=true literal=true copy=true all=true outside=true stale=true"
                );
                use workbench_services::git::{Destination, Preparation};
                assert_eq!(git(&["branch", "--show-current"]), "新功能");
                let file = root.join("context-0.md");
                for label in ["甲", "乙"] {
                    std::fs::write(&file, format!("已暂存 {label}\n")).unwrap();
                    git(&["add", "--", "context-0.md"]);
                    let text = format!("全部修改 {label}\n").repeat(if label == "甲" {
                        20000
                    } else {
                        1
                    });
                    std::fs::write(&file, text).unwrap();
                    git(&["stash", "push", "-m", "Ghostty branch switch to main"]);
                }
                git(&["switch", "main"]);
                let repo = Arc::new(Repository::open(&root).unwrap().unwrap());
                let branch = repo
                    .branches()
                    .unwrap()
                    .into_iter()
                    .find(|b| b.name == "新功能")
                    .unwrap();
                let review = repo.review_switch(Destination::Existing(branch)).unwrap();
                self.switch_and_offer(repo, review, Preparation::Clean, w, cx);
            }
            145 => {
                assert!(
                    self.modal == Some(Modal::Returning) && self.git.returning.entries.len() == 2
                );
                assert!(
                    self.git
                        .returning
                        .diff
                        .as_deref()
                        .unwrap()
                        .contains("+全部修改 乙")
                );
                self.act(Op::ReturnDiff(true), w, cx);
            }
            147 => {
                assert!(
                    self.git
                        .returning
                        .diff
                        .as_deref()
                        .unwrap()
                        .contains("+已暂存 乙")
                );
                self.review_key(true, "down", cx);
            }
            149 => self.review_key(false, "enter", cx),
            151 => {
                let r = &self.git.returning;
                assert_eq!(r.selected, 1);
                assert!(r.diff.as_deref().unwrap().contains("+已暂存 甲"));
                self.act(Op::Confirm, w, cx);
                assert!(!self.git.writing && self.modal == Some(Modal::Returning));
            }
            152 => self.act(Op::ReturnDiff(false), w, cx),
            154 => {
                let r = &self.git.returning;
                assert!(
                    r.truncated
                        && r.diff.as_ref().is_some_and(
                            |d| d.contains("+全部修改 甲") && !d.contains("预览已截断")
                        )
                );
            }
            155 => {
                self.act(Op::ReturnIndex, w, cx);
                assert!(!self.git.returning.index);
                self.act(Op::Confirm, w, cx);
                assert!(self.git.writing);
            }
            158 => {
                assert!(self.modal.is_none());
                assert_eq!(git(&["stash", "list"]).lines().count(), 2);
                assert_eq!(git(&["show", ":context-0.md"]), "section 0");
                assert_eq!(
                    std::fs::read_to_string(root.join("context-0.md")).unwrap(),
                    "全部修改 甲\n".repeat(20000)
                );
                eprintln!(
                    "Returning multiple=true selected=true unseen_refused=true truncated=true index_off=true entries_retained=true"
                );
                // Finish in a clean state in this temporary repository, then
                // exercise both history commands through their real buttons.
                git(&["add", "--", "context-0.md"]);
                git(&["commit", "-qm", "回退后拣选"]);
                git(&["tag", "revision-fixture"]);
                self.switch_page(Page::History, w, cx);
            }
            159 => {
                // Refresh preserves the last selected revision. Select the new
                // commit explicitly, even if the old selection is still visible.
                let target = git(&["rev-parse", "revision-fixture"]);
                let index = self
                    .git
                    .timeline
                    .data
                    .entries
                    .iter()
                    .position(|row| row.id == target)
                    .expect("new commit in refreshed history");
                self.select_revision(index, None, cx);
            }
            160 | 164 | 170 | 174 => {
                assert!(self.modal.is_none() && !self.git.writing && self.git.error.is_none());
                let first = git(&["rev-parse", "revision-fixture"]);
                let current = self.git.timeline.current().expect("selected history item");
                assert_eq!(current.id, first);
                if step < 170 {
                    assert_eq!(git(&["rev-parse", "HEAD"]), first);
                    crate::fixture::control("revision-revert", w, cx);
                } else {
                    assert_eq!(git(&["rev-parse", "HEAD^"]), first);
                    crate::fixture::control("revision-pick", w, cx);
                }
            }
            161 | 165 | 171 | 175 => {
                use ghostty_host::titles::{self, ClosePrompt};
                let expected = if step < 170 {
                    RevisionAction::Revert
                } else {
                    RevisionAction::Pick
                };
                assert!(
                    matches!(&self.modal,Some(Modal::Revision(op,r,_)) if *op==expected && r.subject=="回退后拣选")
                );
                self.act(Op::Confirm, w, cx);
                assert!(self.git_prompt_open() && !self.git.writing);
                titles::close_prompt(
                    w,
                    if step == 161 || step == 171 {
                        ClosePrompt::TestCancel
                    } else {
                        ClosePrompt::TestClose
                    },
                );
            }
            168 => {
                assert_eq!(
                    git(&["rev-parse", "HEAD^"]),
                    git(&["rev-parse", "revision-fixture"])
                );
                assert_eq!(git(&["show", "HEAD:context-0.md"]), "section 0");
                let index = self
                    .git
                    .timeline
                    .data
                    .entries
                    .iter()
                    .position(|r| r.subject == "回退后拣选")
                    .unwrap();
                self.select_revision(index, None, cx);
            }
            178 => {
                assert!(self.modal.is_none() && self.git.error.is_none());
                assert_eq!(
                    git(&["rev-parse", "HEAD^^"]),
                    git(&["rev-parse", "revision-fixture"])
                );
                assert_eq!(
                    git(&["rev-parse", "HEAD^{tree}"]),
                    git(&["rev-parse", "revision-fixture^{tree}"])
                );
                assert_eq!(git(&["stash", "list"]).lines().count(), 2);
                assert_eq!(
                    std::fs::read_to_string(root.join("context-0.md")).unwrap(),
                    "全部修改 甲\n".repeat(20000)
                );
                eprintln!(
                    "History controls revert_cancel=true revert=true pick_cancel=true pick=true tree_equal=true"
                );
                git(&["tag", "partial"]);
                self.switch_page(Page::Refs, w, cx);
            }
            179 => self.refresh_git(cx),
            180 => {
                assert!(self.git.refs.tags.iter().any(|s| s == "partial"));
                self.inspect_ref(Some("partial".into()), None, cx);
            }
            182 => {
                assert_eq!(self.git.refs.tag.as_ref().unwrap().name, "partial");
                assert_eq!(self.git.board.remotes, ["first", "second"]);
                self.ref_op(RefOp::Push(1), w, cx);
            }
            183 => {
                assert!(self.can_push_tag(1));
                git(&[
                    "--git-dir=.git/mirror.git",
                    "config",
                    "receive.hideRefs",
                    "refs/tags/partial",
                ]);
                self.review_click("ref-confirm", cx);
            }
            184 | 187 => {
                assert!(!self.can_push_tag(1));
                let sheet = self.git.refs.review.as_ref().unwrap();
                let reason = sheet.error.as_deref().unwrap();
                assert!(sheet.preview.is_none());
                if step == 184 {
                    assert!(
                        reason.contains("remote rejected") && reason.contains("hidden ref"),
                        "{reason}"
                    );
                } else {
                    assert_eq!(
                        reason,
                        workbench_services::git::Issue::DifferentEndpoints
                            .message(language::english_enabled())
                    );
                }
                assert!(self.git.reviews.tag_labels().unwrap()[2].fixture_label_copy(reason));
                assert_eq!(
                    git(&[
                        "--git-dir=.git/second.git",
                        "rev-parse",
                        "refs/tags/partial"
                    ]),
                    git(&["rev-parse", "HEAD"])
                );
                for untouched in ["first", "mirror"] {
                    assert_eq!(
                        git(&[&format!("--git-dir=.git/{untouched}.git"), "tag"]),
                        "v1"
                    );
                }
            }
            186 => {
                git(&[
                    "--git-dir=.git/mirror.git",
                    "config",
                    "--unset",
                    "receive.hideRefs",
                ]);
                self.review_click("tag-recheck", cx);
            }
            189 => self.review_click("ref-confirm", cx),
            190 => {
                assert!(self.modal == Some(Modal::Ref(RefOp::Push(1))) && !self.git.writing);
                assert_eq!(git(&["--git-dir=.git/mirror.git", "tag"]), "v1");
                self.review_click("ref-cancel", cx);
            }
            191 => {
                assert!(self.modal.is_none() && self.git.refs.review.is_none());
                eprintln!(
                    "Tag partial rejected=true copied=true retained=true reloaded=true blocked=true"
                );
                w.remove_window();
            }
            _ => {}
        }
    }
}
