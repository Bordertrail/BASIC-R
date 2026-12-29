//! A read-only AppKit text view stays with the window where selection began.
//! Mount it only when the corresponding label actually appears.
use super::*;

#[derive(Default)]
pub(super) struct Label(std::cell::OnceCell<Pane>);

impl Label {
    pub(super) fn mount(&self, engine: &Engine, w: &mut Window, cx: &mut App) -> &Pane {
        self.0.get_or_init(|| {
            let pane = engine.pane(Kind::Query, w, cx);
            pane.view.reserve_action::<CloseWindow>();
            pane.view.reserve_action::<Escape>();
            pane
        })
    }
    pub(super) fn sheet_error(
        &self,
        message: Option<&str>,
        owner: &Workbench,
        w: &mut Window,
        cx: &mut App,
        inset: f32,
        height: f32,
    ) -> Option<Div> {
        let value = message?;
        let pane = self.mount(&owner.engine, w, cx);
        Some(text(
            pane,
            value,
            f32::from(w.viewport_size().width) - inset * 2.,
            owner.git_removed(),
            theme::surface(PANEL),
            height,
        ))
    }
    #[cfg(debug_assertions)]
    pub(super) fn visible(&self) -> bool {
        self.0.get().is_some_and(Pane::fixture_attached)
    }
    #[cfg(debug_assertions)]
    pub(super) fn copied(&self, expected: &str) -> bool {
        self.0.get().is_some_and(|p| p.fixture_label_copy(expected))
    }
}

pub(super) fn text(pane: &Pane, value: &str, width: f32, ink: Rgba, fill: Rgba, limit: f32) -> Div {
    let height = pane
        .selectable_label(value, width.floor().max(1.))
        .min(limit);
    display(pane, height, ink, fill)
}

pub(super) fn caption(
    pane: &Pane,
    value: &str,
    width: f32,
    ink: Rgba,
    fill: Rgba,
    limit: f32,
) -> Div {
    let height = pane
        .selectable_caption(value, width.floor().max(1.))
        .min(limit);
    display(pane, height, ink, fill)
}

pub(super) fn lines(
    pane: &Pane,
    value: &str,
    width: f32,
    ink: Rgba,
    count: u32,
    middle: bool,
) -> Div {
    let height = pane.selectable_lines(value, width.floor().max(1.), count, middle);
    display(pane, height, ink, theme::surface(PANEL))
}

fn display(pane: &Pane, height: f32, ink: Rgba, fill: Rgba) -> Div {
    pane.message_background(u32::from(fill) >> 8);
    pane.label_color(u32::from(ink) >> 8);
    div()
        .w_full()
        .flex_none()
        .h(px(height))
        .child(pane.view.clone())
}
