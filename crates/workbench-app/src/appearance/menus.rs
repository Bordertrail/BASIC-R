//! Anchored NSMenus can extend beyond the narrow sheet and follow the system
//! scrolling, keyboard navigation, accessibility and cancellation behavior.
use super::*;
use ghostty_host::titles::ContextMenu;
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use workbench_services::appearance::{Fonts, PRESETS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picker {
    Main,
    Background,
    Extension,
    Family,
    Size,
}
impl Picker {
    fn id(self) -> &'static str {
        match self {
            Self::Main => "appearance",
            Self::Background => "toggle-bg",
            Self::Extension => "ext",
            Self::Family => "family",
            Self::Size => "size",
        }
    }
}

pub(super) type Frames = Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>;
pub(super) struct Pending {
    menu: ContextMenu,
    picker: Picker,
    options: Vec<Option<Op>>,
    epoch: u64,
}

impl Workbench {
    pub(crate) fn style_control(&self, id: &'static str) -> Div {
        let frames = self.settings.frames.clone();
        div().on_children_prepainted(move |items, _, _| {
            if let Some(bounds) = items.iter().copied().reduce(|a, b| a.union(&b)) {
                frames.borrow_mut().insert(id, bounds);
            }
        })
    }
    pub(crate) fn style_picker(&self, picker: Picker, cx: &Context<Self>) -> Stateful<Div> {
        let id = picker.id();
        self.style_control(id)
            .id(id)
            .role(Role::Button)
            .cursor_pointer()
            .on_click(cx.listener(move |s, _, w, cx| {
                s.begin_picker(picker, w, cx);
            }))
    }

    fn separate_background_menu(&self) -> bool {
        self.mode == Mode::Ordinary || self.restored_tab()
    }

    fn style_choices(&self, picker: Picker) -> Vec<(String, u8, Option<Op>)> {
        use fonts::Action as Face;
        use theme::Action as Theme;
        let checked = |active| if active { 16 } else { 0 };
        match picker {
            Picker::Main => [
                ("窗口背景", Op::Theme(Theme::Background)),
                ("字体…", Op::Font(Face::Open)),
                ("文件树配色…", Op::Color(Action::Colors)),
                ("语言…", Op::Theme(Theme::Language)),
            ]
            .into_iter()
            .skip(usize::from(self.separate_background_menu()))
            .map(|(name, op)| (tr(name).into(), 0, Some(op)))
            .collect(),
            Picker::Extension => self
                .settings
                .draft
                .extensions()
                .into_iter()
                .enumerate()
                .map(|(i, key)| {
                    (
                        format!(".{key}"),
                        checked(key == self.settings.active),
                        Some(Op::Color(Action::Pick(i))),
                    )
                })
                .collect(),
            Picker::Background => {
                let selected = theme::choice();
                let mut items = vec![(tr("窗口背景").into(), 4, None)];
                items.extend(PRESETS.iter().enumerate().map(|(i, (label, color))| {
                    (
                        tr(label).into(),
                        checked(!selected.custom && selected.rgb == *color),
                        Some(Op::Theme(Theme::Preset(i))),
                    )
                }));
                if let Some(color) = selected.rgb.filter(|_| selected.custom) {
                    items.push((format!("{} #{color:06X}", tr("自定义")), 16, None));
                }
                items.push((String::new(), 1, None));
                items.push((tr("自定义颜色…").into(), 0, Some(Op::Theme(Theme::Custom))));
                items
            }
            Picker::Family => {
                let choice = &self.fonts.draft.0[self.fonts.role];
                let mut items = vec![(
                    tr("默认").into(),
                    checked(choice.family.is_none()),
                    Some(Op::Font(Face::PickFamily(0))),
                )];
                items.extend(self.fonts.families().enumerate().map(|(i, name)| {
                    (
                        name.to_owned(),
                        checked(choice.family.as_deref() == Some(name)),
                        Some(Op::Font(Face::PickFamily(i + 1))),
                    )
                }));
                items
            }
            Picker::Size => {
                let choice = &self.fonts.draft.0[self.fonts.role];
                let mut items = vec![(
                    tr("默认").into(),
                    checked(choice.size.is_none()),
                    Some(Op::Font(Face::PickSize(None))),
                )];
                items.extend((8..=Fonts::MAX[self.fonts.role]).map(|n| {
                    (
                        format!("{n} pt"),
                        checked(choice.size == Some(n)),
                        Some(Op::Font(Face::PickSize(Some(n)))),
                    )
                }));
                items
            }
        }
    }

    #[cfg(debug_assertions)]
    pub(crate) fn capture_appearance_trigger(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::EditTest || std::env::var_os("WB_SCREENSHOTS").is_none() {
            return;
        }
        self.settings.fixture_pick = Some(usize::MAX);
        self.begin_picker(Picker::Main, w, cx);
    }
    fn begin_picker(&mut self, picker: Picker, w: &mut Window, cx: &mut Context<Self>) {
        if self.fonts.saving || self.settings.saving || self.settings.menu.is_some() {
            return;
        }
        let valid = match picker {
            Picker::Main => self.modal.is_none(),
            Picker::Background => {
                (self.modal == Some(Modal::Background) && !self.background.custom)
                    || (self.modal.is_none() && self.separate_background_menu())
            }
            Picker::Extension => self.modal == Some(Modal::FileColors),
            Picker::Family | Picker::Size => self.modal == Some(Modal::Fonts),
        };
        if !valid {
            return;
        }
        let Some(mut bounds) = self.settings.frames.borrow().get(picker.id()).copied() else {
            return;
        };
        let (labels, options): (Vec<_>, Vec<_>) = self
            .style_choices(picker)
            .into_iter()
            .map(|(title, flags, op)| ((title, flags), op))
            .unzip();
        #[cfg(debug_assertions)]
        let fixture = self.settings.fixture_pick.take();
        #[cfg(not(debug_assertions))]
        let fixture = None;
        let popup = !matches!(picker, Picker::Main | Picker::Background);
        // A borderless menu opens beneath its control, not on the last
        // text baseline. The stored frame is the union of the label and glyphs.
        if !popup && self.separate_background_menu() && self.modal.is_none() {
            bounds.origin.x += px(if picker == Picker::Main { 3. } else { 5. });
            bounds.size.height += px(8.);
        }
        let Some(menu) = ContextMenu::picker(w, &labels, fixture, bounds, popup) else {
            return;
        };
        self.settings.menu = Some(Pending {
            menu,
            picker,
            options,
            epoch: self.settings.sheets.epoch,
        });
        if picker == Picker::Main || (picker == Picker::Background && self.modal.is_none()) {
            self.open_modal(Modal::Appearance, w, cx);
        }
    }

    pub(super) fn poll_style_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(pending) = &self.settings.menu else {
            return false;
        };
        let Some(reply) = pending.menu.poll() else {
            return true;
        };
        let pending = self.settings.menu.take().unwrap();
        if pending.epoch != self.settings.sheets.epoch {
            return true;
        }
        if let Some(action) = reply.and_then(|i| pending.options.get(i).copied().flatten()) {
            if pending.picker == Picker::Background && self.modal == Some(Modal::Appearance) {
                if matches!(action, Op::Theme(theme::Action::Custom)) {
                    self.open_modal(Modal::Background, w, cx);
                    self.background.direct = true;
                } else {
                    self.close_background(w, cx);
                }
            }
            self.act(action, w, cx);
        } else if matches!(pending.picker, Picker::Main | Picker::Background)
            && self.modal == Some(Modal::Appearance)
        {
            self.close_background(w, cx);
        }
        true
    }
}
