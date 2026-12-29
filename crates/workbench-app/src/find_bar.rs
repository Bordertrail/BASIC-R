#[cfg(debug_assertions)]
mod menu_probe;
use super::*;
use ghostty_host::{SourceFind, transfer::ViewIdentity};
use std::{cell::Cell, rc::Rc};

// SurfaceSearchOverlay uses a 180 pt input, 8/50 pt insets, three
// compact buttons, three gaps and an 8 pt border on either side.
const SEARCH_BUTTON: f32 = 18.;
const SEARCH_WIDTH: f32 = 180. + 8. + 50. + 3. * (SEARCH_BUTTON + 4.) + 16.;

// The preview's visibility and its focus binding have separate lifetimes.
// Dismissing an unchanged, newly focused field can leave a request bound to
// the removed editor. Remounting in that state preserves the page responder.
#[derive(Default)]
pub(super) enum PreviewFocus {
    #[default]
    Idle,
    Requested(String),
    Detached,
    Shared,
}

impl PreviewFocus {
    pub(super) fn show(
        &mut self,
        mounted: bool,
        page: bool,
        field: bool,
        query: Option<String>,
    ) -> bool {
        let retain = !mounted && page && matches!(self, Self::Detached);
        if retain || (mounted && page) {
            // The page and mounted field have now shared the responder chain.
            *self = Self::Shared;
        } else if !matches!(self, Self::Shared) {
            *self = match query {
                Some(text) if !field && (mounted || text.is_empty()) => Self::Requested(text),
                _ => Self::Idle,
            };
        }
        !retain
    }

    pub(super) fn dismiss(&mut self, field: bool, query: &str) {
        if let Self::Requested(initial) = self {
            *self = if field && initial == query {
                Self::Detached
            } else {
                Self::Idle
            };
        }
    }
}

#[derive(Default)]
pub(super) struct FindBar {
    // Give Escape a GPUI target without making the field or WebKit first responder.
    pub(super) container: Option<FocusHandle>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    start: Option<Point<Pixels>>,
    offset: Point<Pixels>,
    settling: Option<(std::time::Instant, Point<Pixels>)>,
    #[cfg(debug_assertions)]
    overlay: Rc<Cell<Bounds<Pixels>>>,
    left: bool,
    bottom: bool,
    counts: Option<[isize; 2]>,
    pub native: bool,
    missed: bool,
}
impl FindBar {
    fn watch_missed(&mut self, field: &Pane, cx: &mut Context<Workbench>) {
        if self.native {
            return;
        }
        let missed = field.search_missed();
        if self.missed != missed {
            self.missed = missed;
            cx.notify();
        }
    }

    // Distance between the top-left placement and each other corner.
    // A narrow split may have less than 8 points on either side.
    fn travel(frame: Size<Pixels>) -> Point<Pixels> {
        point(
            (frame.width - px(SEARCH_WIDTH + 16.)).max(px(0.)),
            (frame.height - px(44. + 16.)).max(px(0.)),
        )
    }

    fn origin(&self, travel: Point<Pixels>) -> Point<Pixels> {
        point(
            if self.left { px(0.) } else { travel.x },
            if self.bottom { travel.y } else { px(0.) },
        )
    }

    fn snap(&mut self, delta: Point<Pixels>, frame: Size<Pixels>, animate: bool) {
        let travel = Self::travel(frame);
        let position = self.origin(travel) + delta;
        if travel.x > px(0.) {
            self.left = position.x < travel.x / 2.;
        }
        if travel.y > px(0.) {
            self.bottom = position.y >= travel.y / 2.;
        }
        let relative = position - self.origin(travel);
        self.offset = Point::default();
        self.settling = (animate && relative != Point::default())
            .then(|| (std::time::Instant::now(), relative));
    }

    #[cfg(debug_assertions)]
    pub(super) fn fixture_corner(
        &self,
        left: bool,
        bottom: bool,
        cx: &App,
    ) -> Option<(Point<Pixels>, Point<Pixels>)> {
        if self.start.is_some()
            || self.translation(cx).1
            || self.left != left
            || self.bottom != bottom
        {
            return None;
        }
        let surface = self.bounds.get();
        let bar = self.overlay.get();
        if bar.size != size(px(320.), px(44.)) {
            return None;
        }
        let travel = Self::travel(surface.size);
        let expected = surface.origin + point(px(8.), px(8.)) + self.origin(travel);
        if (bar.left() - expected.x).abs() > px(1.) || (bar.top() - expected.y).abs() > px(1.) {
            return None;
        }
        eprintln!("Find corner left={left} bottom={bottom} width=320 height=44");
        Some((bar.origin + point(px(4.), px(22.)), travel))
    }

    fn translation(&self, cx: &App) -> (Point<Pixels>, bool) {
        if let Some((start, offset)) = self.settling
            && !cx.reduce_motion()
        {
            let factor = 1. - terminals::ease_out(start.elapsed().as_secs_f32() / 0.2);
            if factor > 0. {
                return (point(offset.x * factor, offset.y * factor), true);
            }
        }
        (self.offset, false)
    }
}
// A terminal owns its live AppKit field, including marked text, pending
// search and overlay geometry. Retargeting it would send end_search.
pub(super) struct MovingFinds(Vec<(ViewIdentity, SplitFind)>);
impl MovingFinds {
    pub(super) fn ready(&self) -> bool {
        self.0.iter().all(|(_, f)| f.field.native_detached())
    }
}

pub(super) struct SplitFind {
    pub origin: FocusHandle,
    pub field: Pane,
    bar: FindBar,
}

enum HideTarget {
    Source,
    Preview,
    Terminal(FocusHandle),
    Active,
}

impl Workbench {
    // ProjectFileBrowser's text view implements findHide:, but the native
    // find field does not. In the field, AppKit falls through to the
    // terminal controller, even when both search bars are visible.
    fn hide_target(&self, w: &Window, cx: &App) -> Option<HideTarget> {
        if self.modal.is_some() {
            return None;
        }
        // BASIC's WKWebView handles findHide: even when its find bar is
        // closed. A parked terminal search must not receive that action.
        if self.preview
            && self.file_find_available()
            && self.doc().view.focus_handle(cx).is_focused(w)
        {
            return Some(HideTarget::Preview);
        }
        if self.file_find_available() && !self.preview {
            if self.source.find_source(SourceFind::EditorFocused) {
                return Some(HideTarget::Source);
            }
            if self.find_bar.native {
                let owner = self.deck()?.view.focus_handle(cx);
                return self
                    .split_finds
                    .iter()
                    .any(|f| f.origin == owner)
                    .then_some(HideTarget::Terminal(owner));
            }
        }
        self.search_terminal.map(|_| HideTarget::Active)
    }

    pub(super) fn can_hide_find(&self, w: &Window, cx: &App) -> bool {
        self.hide_target(w, cx).is_some()
    }

    pub(super) fn hide_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.hide_target(w, cx) {
            Some(HideTarget::Preview) => self.document_control(Op::Escape, w, cx),
            Some(HideTarget::Source) => {
                if !self.source.composing() && self.source.find_source(SourceFind::Visible) {
                    self.clear_document_find();
                    cx.notify();
                }
            }
            Some(HideTarget::Terminal(owner)) => {
                self.switch_find(&owner, w, cx);
                self.end_active_find();
                owner.focus(w, cx);
                cx.notify();
            }
            Some(HideTarget::Active) => self.act(Op::Escape, w, cx),
            None => {}
        }
    }

    pub(super) fn file_find_available(&self) -> bool {
        !self.git.visible
            && !self.tools.visible
            && !self.top_hidden
            && self.pages.selected.is_none()
            && self.browser.document.is_some()
    }

    pub(super) fn clear_document_find(&mut self) {
        self.discard_parked_document();
        if self.search_terminal == Some(false) {
            self.end_active_find();
        }
    }

    pub(super) fn discard_parked_document(&mut self) {
        if let Some(doc) = self.parked_document.take() {
            if doc.bar.native && self.source.find_source(SourceFind::Visible) {
                self.source.find_source(SourceFind::Hide);
            }
            if let Some(query) = doc.field.preview_query() {
                self.browser.preview_query = query;
            }
            doc.field.search_in(None, "", "");
        }
    }

    // Page navigation replaces document controls, but a terminal and its
    // native search field live until that particular leaf is closed.
    pub(super) fn focus_page_target(
        &mut self,
        focus: FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_document_find();
        self.switch_find(&focus, w, cx);
        focus.focus(w, cx);
    }

    pub(super) fn switch_find(
        &mut self,
        focus: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_origin.as_ref() == Some(focus)
            || (self.search_terminal.is_none()
                && self.parked_document.is_none()
                && self.split_finds.is_empty())
        {
            return;
        }
        let files = self.file_find_available();
        let document = files && &self.doc().view.focus_handle(cx) == focus;
        let next = if document {
            self.parked_document.take()
        } else {
            self.split_finds
                .iter()
                .position(|f| &f.origin == focus)
                .map(|i| self.split_finds.swap_remove(i))
        };
        if self.search_terminal == Some(false) && !files {
            if next.is_none() {
                return;
            }
            self.end_active_find();
        }
        if next.is_none() && self.search_terminal.is_none() {
            return;
        }
        let (field, bar, origin) = if let Some(next) = next {
            (next.field, next.bar, Some(next.origin))
        } else {
            let field = self.engine.pane(Kind::Search, w, cx);
            Self::reserve_pane(&field);
            field.view.reserve_action::<Escape>();
            (field, FindBar::default(), None)
        };
        let field = std::mem::replace(&mut self.search, field);
        let bar = std::mem::replace(&mut self.find_bar, bar);
        if let Some(origin) = self.search_origin.take() {
            let previous = SplitFind { origin, field, bar };
            if self.search_terminal == Some(true) {
                self.split_finds.push(previous);
            } else {
                self.parked_document = Some(previous);
            }
        }
        self.search_terminal = origin.as_ref().map(|_| !document);
        self.search_origin = origin;
        cx.notify();
    }

    // Transfer the original field and bar, never a copy of the query. A
    // second wb_target would end the surface's search and reset its index.
    pub(super) fn take_moving_find(
        &mut self,
        origin: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<SplitFind> {
        if self.search_origin.as_ref() == Some(origin) {
            self.switch_find(&self.modal_focus.clone(), w, cx);
        }
        let index = self.split_finds.iter().position(|f| &f.origin == origin)?;
        let mut moving = self.split_finds.swap_remove(index);
        // Drop the source GPUI attachment. The native view remains owned by
        // the field until AppKit releases it and a new window attaches it.
        moving.field.view = self.source.view.clone();
        Some(moving)
    }

    fn find_owners(&self) -> impl Iterator<Item = &Pane> {
        self.shells
            .iter()
            .filter(|_| !self.pages.closed[0])
            .chain(&self.pages.extra)
            .flat_map(splits::Deck::find_owners)
            .chain(self.tools.tree.find_owners())
    }

    pub(super) fn take_page_finds(
        &mut self,
        origins: Vec<(ViewIdentity, FocusHandle)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> MovingFinds {
        self.clear_document_find();
        self.take_background_finds(origins, w, cx)
    }

    pub(super) fn take_background_finds(
        &mut self,
        origins: Vec<(ViewIdentity, FocusHandle)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> MovingFinds {
        MovingFinds(
            origins
                .into_iter()
                .filter_map(|(id, focus)| {
                    self.take_moving_find(&focus, w, cx)
                        .map(|field| (id, field))
                })
                .collect(),
        )
    }

    pub(super) fn restore_page_finds(
        &mut self,
        fields: &mut MovingFinds,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore_background_finds(fields, w, cx);
        if let Some(deck) = self.deck() {
            self.switch_find(&deck.view.focus_handle(cx), w, cx);
        }
    }

    pub(super) fn restore_background_finds(
        &mut self,
        fields: &mut MovingFinds,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (id, field) in fields.0.drain(..) {
            let focus = self
                .find_owners()
                .find(|p| id.matches(p))
                .map(|p| p.view.focus_handle(cx));
            if let Some(focus) = focus {
                self.reattach_find(field, focus, w, cx);
            } else {
                field.field.search_in(None, "", "");
            }
        }
        cx.notify();
    }

    pub(super) fn restore_moving_find(
        &mut self,
        moving: SplitFind,
        origin: FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reattach_find(moving, origin.clone(), w, cx);
        self.switch_find(&origin, w, cx);
    }

    fn reattach_find(
        &mut self,
        mut moving: SplitFind,
        origin: FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if moving.field.search_ended() {
            return;
        }
        if !moving.field.reattach_after_move(w, cx) {
            moving.field.search_in(None, "", "");
            log::warn!("无法恢复移动分屏的查找栏");
            return;
        }
        Self::reserve_pane(&moving.field);
        moving.field.view.reserve_action::<Escape>();
        moving.origin = origin;
        self.split_finds.push(moving);
    }

    #[cfg(debug_assertions)]
    pub(super) fn parked_counts(
        &self,
        pane: &Pane,
        attached: bool,
        cx: &App,
    ) -> Option<[isize; 2]> {
        self.split_finds
            .iter()
            .find(|f| {
                f.origin == pane.view.focus_handle(cx) && f.field.fixture_attached() == attached
            })
            .map(|f| f.field.search_counts())
    }

    // Keep the no-results label in step with WKWebView's debounced search.
    // Use the existing input tick, without scanning the terminal owners.
    pub(super) fn watch_preview_result(&mut self, cx: &mut Context<Self>) {
        if self.preview && self.file_find_available() {
            if let Some(doc) = &mut self.parked_document {
                doc.bar.watch_missed(&doc.field, cx);
            } else if self.search_terminal == Some(false) {
                self.find_bar.watch_missed(&self.search, cx);
            }
        }
    }

    pub(super) fn watch_find(&mut self, cx: &mut Context<Self>) {
        if self.parked_document.as_ref().is_some_and(|doc| {
            !self.file_find_available()
                || doc.origin != self.doc().view.focus_handle(cx)
                || (doc.bar.native && !self.source.find_source(SourceFind::Visible))
        }) {
            self.discard_parked_document();
            cx.notify();
        } else if let Some(doc) = &mut self.parked_document {
            doc.bar.watch_missed(&doc.field, cx);
        }
        if self.search_terminal == Some(false) {
            self.find_bar.watch_missed(&self.search, cx);
        }
        if !self.split_finds.is_empty() {
            let mut fields = std::mem::take(&mut self.split_finds);
            fields.retain_mut(|f| {
                // Hidden tabs and undoable splits retain the original field.
                // Replaced and expired panes must release it even if their
                // slot number has already been reused.
                let live = self
                    .find_owners()
                    .any(|p| p.view.focus_handle(cx) == f.origin);
                if !live || f.field.search_ended() {
                    f.field.search_in(None, "", "");
                    cx.notify();
                    return false;
                }
                let counts = Some(f.field.search_counts());
                if counts != f.bar.counts {
                    f.bar.counts = counts;
                    cx.notify();
                }
                true
            });
            self.split_finds = fields;
        }
        if self.find_bar.native && !self.source.find_source(SourceFind::Visible) {
            self.clear_find();
            cx.notify();
        }
        if self.search_terminal == Some(true) {
            let status = Some(self.search.search_counts());
            if status != self.find_bar.counts {
                self.find_bar.counts = status;
                cx.notify();
            }
        }
    }
    pub(super) fn has_global_find(&self) -> bool {
        self.search_terminal == Some(false)
            && !self.find_bar.native
            && (self.git.visible || self.tools.visible || self.browser.document.is_none())
    }
    pub(super) fn shows_document_find(&self) -> bool {
        self.parked_document
            .as_ref()
            .is_some_and(|doc| !doc.bar.native)
            || self.search_terminal == Some(false) && !self.find_bar.native
    }

    fn document_control(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        // Preview buttons act on the document even when the field does not
        // own focus. In particular, do not redirect Next to a live shell.
        if self.preview && self.file_find_available() && self.shows_document_find() {
            if let Op::Match(backwards) = op {
                let field = self
                    .parked_document
                    .as_ref()
                    .map_or(&self.search, |doc| &doc.field);
                field.search_step(backwards);
                return;
            }
            if matches!(op, Op::Escape) && self.parked_document.is_some() {
                self.discard_parked_document();
                cx.notify();
                return;
            }
        }
        if self.parked_document.is_some() {
            let owner = self.doc().view.focus_handle(cx);
            self.switch_find(&owner, w, cx);
        }
        if self.search_terminal == Some(false) {
            if !self.preview || !self.file_find_available() {
                self.search.view.focus_handle(cx).focus(w, cx);
            }
            self.act(op, w, cx);
        }
    }

    fn preview_button(button: Stateful<Div>) -> Stateful<Div> {
        let (base, down) = if chrome::dark() {
            (0x57595c, 0x737578)
        } else {
            (0xffffff, 0xe2e2e2)
        };
        button
            .h(px(20.))
            .rounded(px(5.))
            .bg(rgb(base))
            .shadow_sm()
            .text_color(theme::foreground(INK))
            .active(move |d| d.bg(rgb(down)))
    }

    pub(super) fn document_find(&self, w: &Window, cx: &Context<Self>) -> Div {
        let (field, bar) = self
            .parked_document
            .as_ref()
            .map_or((&self.search, &self.find_bar), |doc| (&doc.field, &doc.bar));
        let preview = self.preview && self.file_find_available();
        let focused = preview && w.is_window_active() && field.view.focus_handle(cx).is_focused(w);
        let interface_size = cx.global::<fonts::Typography>().0.0[0].size.unwrap_or(13);
        let height = if preview {
            (f32::from(interface_size) + 8.).max(21.)
        } else {
            24.
        };
        let done = if preview {
            Self::preview_button(
                div()
                    .control_id("done")
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(8.))
                    .child(tr("完成"))
                    .on_click(cx.listener(|s, _, w, cx| s.document_control(Op::Escape, w, cx))),
            )
        } else {
            Self::widget(
                "done",
                "完成",
                false,
                Op::Escape,
                cx,
                Self::document_control,
            )
        }
        .role(Role::Button)
        .aria_label(tr("完成"));
        Self::bar()
            .when_some(bar.container.as_ref(), |d, focus| d.track_focus(focus))
            .gap(px(6.))
            .px(px(6.))
            .h(px(height + 12.))
            .when(preview, |d| d.border_b_0())
            .bg(theme::surface(PANEL))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .h(px(height))
                    .when(preview, |d| {
                        let ring =
                            focused.then(|| ghostty_host::keyboard_focus_color(chrome::dark()));
                        field.preview_find_ring(ring);
                        let color = if let Some(color) = ring {
                            rgba(color)
                        } else {
                            theme::rule()
                        };
                        d.child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, _, w, _| {
                                    w.paint_quad(gpui::quad(
                                        bounds.dilate(px(if focused { 2. } else { 0.5 })),
                                        px(if focused { 3. } else { 1. }),
                                        gpui::transparent_black(),
                                        px(if focused { 2. } else { 0.5 }),
                                        color,
                                        gpui::BorderStyle::Solid,
                                    ));
                                },
                            )
                            .absolute()
                            .inset_0(),
                        )
                    })
                    .child(field.view.clone()),
            )
            .when(bar.missed, |d| {
                d.child(
                    div()
                        .when(preview, |d| d.mr(px(-0.5)))
                        .text_color(theme::foreground(chrome::muted()))
                        .child(tr("没有匹配项")),
                )
            })
            .child(self.find_control("previous-match", "chevron.up", Op::Match(true), None, cx))
            .child(self.find_control("next-match", "chevron.down", Op::Match(false), None, cx))
            .child(done)
    }
    fn find_control(
        &self,
        id: &'static str,
        symbol: &'static str,
        op: Op,
        owner: Option<FocusHandle>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let terminal = owner.is_some();
        let preview = !terminal && self.preview && self.file_find_available();
        let title = match op {
            Op::Match(true) => "上一个匹配项",
            Op::Match(false) => "下一个匹配项",
            _ => "关闭",
        };
        let shade = if chrome::dark() { 0xffffff00 } else { 0 };
        let inactive = owner
            .as_ref()
            .and_then(|owner| self.split_finds.iter().position(|f| &f.origin == owner));
        match inactive {
            Some(row) => div().control_row(id, row),
            None => div().control_id(id),
        }
        .role(Role::Button)
        .aria_label(tr(title))
        .w(px(if terminal { SEARCH_BUTTON } else { 22. }))
        .h(px(if terminal { 26. } else { 22. }))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if terminal { 6. } else { 4. }))
        .cursor_pointer()
        .when(!preview, |d| {
            d.hover(move |d| {
                if terminal {
                    d.bg(rgba(shade | 26))
                } else {
                    d.bg(theme::surface(0x303743))
                }
            })
            .tooltip(finder::help(title))
        })
        .when(terminal, |d| d.active(move |d| d.bg(rgba(shade | 51))))
        .when(preview, |d| Self::preview_button(d.w(px(30.5))))
        .when(terminal, |d| d.group("search-button"))
        .child(if terminal {
            let ink = if chrome::dark() { 0xffffff } else { 0 };
            chrome::icon(symbol, ink, 11)
                .size(px(14.))
                .opacity(0.46)
                .group_hover("search-button", |d| d.opacity(0.9))
        } else if preview {
            chrome::icon(symbol, INK, 12)
        } else {
            chrome::icon(symbol, chrome::muted(), 11)
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |s, _, w, cx| {
            if let Some(owner) = &owner {
                s.select_split_find(owner, w, cx);
                if s.search_origin.as_ref() != Some(owner) {
                    return;
                }
                s.search.view.focus_handle(cx).focus(w, cx);
                s.act(op, w, cx)
            } else {
                s.document_control(op, w, cx);
            }
        }))
    }
    pub(super) fn drop_tree_file(
        &self,
        file: &relocate::DragFile,
        target: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if file.root != self.session.root
            || file.path.as_os_str().is_empty()
            || !file
                .path
                .components()
                .all(|p| matches!(p, std::path::Component::Normal(_)))
        {
            return false;
        }
        let path = file.root.join(&file.path);
        path.symlink_metadata().is_ok() && self.drop_terminal_path(&path, target, w, cx)
    }
    fn drop_terminal_path(
        &self,
        path: &std::path::Path,
        target: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal.is_some() || self.source.composing() {
            return false;
        }
        if let Some(pane) = self
            .deck()
            .and_then(|d| d.leaves().find(|p| p.view.focus_handle(cx) == *target))
            && pane.drop_project_path(path)
        {
            target.focus(w, cx);
            return true;
        }
        false
    }
    pub(super) fn terminal_surface(
        &self,
        pane: &Pane,
        cx: &Context<Self>,
        decorate: impl FnOnce(Div) -> Div,
    ) -> Div {
        let surface = decorate(self.terminal_content(pane, cx));
        let Some((inspector, layout)) = pane.inspector_view() else {
            return surface;
        };
        let bounds = layout.bounds.clone();
        let ratio = layout.ratio.get();
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .child(div().absolute().inset_0())
            .on_children_prepainted(move |frames, _, _| {
                if let Some(frame) = frames.first() {
                    bounds.set(*frame);
                }
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(relative(ratio))
                    .pb(px(2.))
                    .flex()
                    .flex_col()
                    .child(surface),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .h(relative(1. - ratio))
                    .pt(px(2.))
                    .child(inspector),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(relative(ratio))
                    .mt(px(-2.))
                    .h(px(4.))
                    .w_full()
                    .bg(rgb(ghostty_host::status::split_colors().divider))
                    .cursor_row_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            if e.click_count == 2 {
                                layout.ratio.set(0.5);
                            } else {
                                s.inspector_drag = Some(layout.clone());
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
    }
    fn terminal_content(&self, pane: &Pane, cx: &Context<Self>) -> Div {
        // NativeView blocks hit testing behind it. Paint the drop listener
        // above the view, below search and split controls. AppKit handles
        // external drops and delivers mouse reports to the native terminal.
        let target = pane.view.focus_handle(cx);
        let tree_target = target.clone();
        let press_target = target.clone();
        let receiver = div()
            .absolute()
            .inset_0()
            // AppKit can use the first press solely to activate the window.
            // Focus the hit terminal before that happens, without consuming the
            // event or manufacturing a mouse button report for the process.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    if (e.first_mouse || !w.is_window_active())
                        && s.modal.is_none()
                        && !w.default_prevented()
                    {
                        press_target.focus(w, cx);
                    }
                }),
            )
            .on_drop(cx.listener(move |s, file: &relocate::DragFile, w, cx| {
                s.drop_tree_file(file, &tree_target, w, cx);
            }))
            .on_drop(cx.listener(move |s, file: &tools::ArtifactDrag, w, cx| {
                if let Some(path) = file.path_in(&s.session.root) {
                    s.drop_terminal_path(&path, &target, w, cx);
                }
            }));
        let surface = div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .child(pane.view.clone())
            .child(receiver)
            .map(|d| self.key_badge(d, pane, cx))
            .when(pane.locked(), |d| self.readonly_badge(d, pane, cx));
        let owner = pane.view.focus_handle(cx);
        let (field, state) =
            if self.search_terminal == Some(true) && self.search_origin.as_ref() == Some(&owner) {
                (&self.search, &self.find_bar)
            } else if let Some(f) = self.split_finds.iter().find(|f| f.origin == owner) {
                (&f.field, &f.bar)
            } else {
                return surface;
            };
        let dragged = owner.clone();
        // Ghostty supplies a base even with no explicit window color. In
        // dark mode the default search surface is independent of that base.
        let panel = if theme::current().is_none() && chrome::dark() {
            rgb(0x232220)
        } else {
            theme::surface(0x242831)
        };
        let fill = panel.blend(rgba(if chrome::dark() {
            0xffffff16
        } else {
            0x00000019
        }));
        field.terminal_find_background(u32::from(fill) >> 8);
        // Match the plain text field inside SurfaceSearchOverlay's 28 pt
        // backing. Larger interface fonts may use the vertical padding.
        let field_height = fonts::interface_height(cx).clamp(16., 24.);
        let count = match state.counts.unwrap_or([-1, -1]) {
            [-1, -1] => String::new(),
            [i, n] => format!(
                "{}/{}",
                if i < 0 {
                    "-".into()
                } else {
                    (i + 1).to_string()
                },
                if n < 0 { "?".into() } else { n.to_string() }
            ),
        };
        let bounds = state.bounds.clone();
        #[cfg(debug_assertions)]
        let measured = state.overlay.clone();
        let (offset, animating) = state.translation(cx);
        let overlay = div()
            .absolute()
            .w(px(SEARCH_WIDTH))
            .max_w_full()
            .h(px(44.))
            .rounded(px(8.))
            .shadow_md()
            .occlude()
            .when(state.left, |d| d.left(px(8.) + offset.x))
            .when(!state.left, |d| d.right(px(8.) - offset.x))
            .when(state.bottom, |d| d.bottom(px(8.) - offset.y))
            .when(!state.bottom, |d| d.top(px(8.) + offset.y))
            .flex()
            .items_center()
            .p(px(8.))
            .gap(px(4.))
            .bg(panel)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    s.select_split_find(&dragged, w, cx);
                    if s.search_origin.as_ref() != Some(&dragged) {
                        return;
                    }
                    s.search.view.focus_handle(cx).focus(w, cx);
                    let (offset, _) = s.find_bar.translation(cx);
                    s.find_bar.settling = None;
                    s.find_bar.start = Some(e.position - offset);
                    s.find_bar.offset = offset;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .relative()
                    .h(px(28.))
                    .rounded(px(6.))
                    .bg(fill)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .ml(px(7.5))
                            .mr(px(50.5))
                            .h(px(field_height))
                            .child(field.view.clone()),
                    )
                    .child(
                        div()
                            .font_family(".SystemUIFont")
                            .text_size(px(11.))
                            .absolute()
                            .right(px(8.))
                            .text_color(if chrome::dark() {
                                rgb(0xffffff).opacity(0.55)
                            } else {
                                rgb(0).opacity(0.55)
                            })
                            .child(count),
                    ),
            )
            .child(self.find_control(
                "term-next",
                "chevron.up",
                Op::Match(false),
                Some(owner.clone()),
                cx,
            ))
            .child(self.find_control(
                "term-prev",
                "chevron.down",
                Op::Match(true),
                Some(owner.clone()),
                cx,
            ))
            .child(self.find_control("term-close", "xmark", Op::Escape, Some(owner), cx));
        // Split handles and shading are appended after the search bar. Its
        // frame cannot be inferred from the last child of the terminal.
        #[cfg(debug_assertions)]
        let overlay = overlay.child(
            canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        );
        surface
            .child(overlay)
            .on_children_prepainted(move |frames, w, _| {
                if animating {
                    w.request_animation_frame();
                }
                if let Some(frame) = frames.first() {
                    bounds.set(*frame);
                }
            })
    }
    pub(super) fn drag_search(&self, layout: Div, cx: &Context<Self>) -> Div {
        if self.find_bar.start.is_none() {
            return layout;
        }
        layout.child(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                    if let Some(origin) = s.find_bar.start {
                        if e.pressed_button == Some(MouseButton::Left) {
                            s.find_bar.offset = e.position - origin;
                        } else {
                            s.find_bar.start = None;
                            s.find_bar.offset = Point::default();
                        }
                        cx.notify();
                    }
                })),
        )
    }
    pub(super) fn finish_find_drag(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        if e.button != MouseButton::Left {
            return;
        }
        let state = &mut self.find_bar;
        if let Some(start) = state.start.take() {
            let frame = state.bounds.get();
            let delta = e.position - start;
            state.snap(delta, frame.size, !cx.reduce_motion());
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FindBar, PreviewFocus};
    use gpui::{point, px, size};

    #[test]
    fn remount_preserves_document_responder_until_explicit_refocus() {
        let mut focus = PreviewFocus::default();
        let query = || Some("网页😀".to_owned());
        assert!(focus.show(true, false, false, query()));
        focus.dismiss(true, "网页😀");
        assert!(!focus.show(false, true, false, query()));
        assert!(focus.show(true, true, false, query()));
        focus.dismiss(true, "网页😀");
        assert!(focus.show(false, true, false, query()));
    }

    #[test]
    fn edited_query_or_non_document_responder_does_not_retain_detached_focus() {
        for (text, page) in [("新查找", true), ("", false)] {
            let mut focus = PreviewFocus::default();
            assert!(focus.show(false, true, false, Some(String::new())));
            focus.dismiss(true, text);
            assert!(focus.show(false, page, false, Some(text.to_owned())));
        }
    }

    #[test]
    fn closest_corner_uses_the_dragged_bar_center_and_preserves_small_splits() {
        let mut b = FindBar::default();
        let frame = size(px(848.), px(260.));
        let delta = |x, y| point(px(x), px(y));
        assert_eq!(FindBar::travel(frame), delta(512., 200.));
        b.snap(delta(-256., 100.), frame, true);
        assert!(!b.left && b.bottom);
        assert_eq!(b.settling.unwrap().1, delta(-256., -100.));
        b.snap(delta(-257., -101.), frame, true);
        assert!(b.left && !b.bottom);
        assert_eq!(b.settling.unwrap().1, delta(255., 99.));
        b.snap(delta(257., 101.), frame, false);
        assert!(!b.left && b.bottom && b.settling.is_none());
        b.snap(delta(-80., -90.), size(px(140.), px(44.)), false);
        assert!(!b.left && b.bottom);
        b.snap(delta(-490., 0.), frame, false);
        assert!(b.left && b.bottom);
    }
}
