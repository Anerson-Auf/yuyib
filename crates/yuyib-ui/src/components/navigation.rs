use super::{Binding, Component, Element, UniformList, ViewLayer, button, row};
use crate::{
    ColorToken, Dimension, Insets, LayoutConstraints, LayoutKind, Point, Size, UiError,
    UiInputState, Widget, WidgetId, WidgetStyle, to_i32,
};
use std::num::NonZeroU32;

/// A stable command shared by a tab strip or a popup menu.
#[derive(Clone, Debug)]
pub struct Choice<A> {
    pub(super) id: WidgetId,
    label: String,
    action: A,
    pub(super) enabled: bool,
}

impl<A> Choice<A> {
    /// Use a key scoped to the tab strip or menu, independent of order.
    pub fn new(id: WidgetId, label: impl Into<String>, action: A) -> Self {
        Self {
            id,
            label: label.into(),
            action,
            enabled: true,
        }
    }

    /// Keep a disabled choice visible but skip it during activation and navigation.
    #[must_use]
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub(super) fn map<B>(self, wrap: &impl Fn(A) -> B) -> Choice<B> {
        Choice {
            id: self.id,
            label: self.label,
            action: wrap(self.action),
            enabled: self.enabled,
        }
    }
}

/// Additional commands for [`super::ViewState::navigate`]. The ordinary UI
/// keyboard handler still owns Tab, Shift+Tab, Enter and Space.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Navigation {
    /// Activate the previous tab.
    Left,
    /// Activate the next tab.
    Right,
    /// Focus the previous row or menu item, or open a menu at its last item.
    Up,
    /// Focus the next row or menu item, or open a menu at its first item.
    Down,
    /// Move up by one visible page of a keyed list, without wrapping.
    PageUp,
    /// Move down by one visible page of a keyed list, without wrapping.
    PageDown,
    /// Focus the first available item.
    Home,
    /// Focus the last available item.
    End,
    /// Dismiss a menu without committing a choice.
    Escape,
}

const ROW_HEIGHT: u32 = 44;

fn style(active: bool, enabled: bool) -> WidgetStyle {
    let background = match (active, enabled) {
        (_, false) => ColorToken::Surface,
        (true, true) => ColorToken::Accent,
        (false, true) => ColorToken::SurfaceMuted,
    };
    WidgetStyle::default()
        .with_background(background)
        .with_padding(Insets {
            left: 12,
            top: 8,
            right: 12,
            bottom: 8,
        })
}

/// A finite strip of equal-width tabs. The model owns the selected key.
/// Buttons activate through ordinary pointer and keyboard input. A
/// [`super::ViewState`] additionally handles directional navigation.
pub fn tabs<A>(
    id: WidgetId,
    selected: WidgetId,
    choices: impl IntoIterator<Item = Choice<A>>,
) -> Element<A> {
    row(id)
        .with_constraints(
            LayoutConstraints::auto()
                .with_width(Dimension::Fill)
                .with_height(Dimension::Points(ROW_HEIGHT)),
        )
        .children(choices.into_iter().map(|item| {
            let widget = Widget::button(item.id, item.label)
                .with_style(style(item.id == selected, item.enabled))
                .with_enabled(item.enabled)
                .with_constraints(
                    LayoutConstraints::auto()
                        .with_width(Dimension::Fill)
                        .with_height(Dimension::Fill),
                );
            Element::bound(widget, Binding::Tab(id, item.action))
        }))
}

/// A trigger whose choices are mounted in a separate input layer only while
/// open. Use with [`super::ViewState`]. An empty or entirely disabled menu
/// cannot open. Choice keys must be unique within this menu. Scope them
/// under a distinct key such as `id.child("choices")` to avoid collisions
/// with the trigger, popup and list.
pub fn menu_button<A>(
    id: WidgetId,
    label: impl Into<String>,
    items: impl IntoIterator<Item = Choice<A>>,
) -> Element<A> {
    let items: Vec<_> = items.into_iter().collect();
    let enabled = items.iter().any(|item| item.enabled);
    let widget = Widget::button(id, label)
        .with_style(style(false, enabled))
        .with_enabled(enabled)
        .with_constraints(
            LayoutConstraints::auto()
                .with_width(Dimension::Points(168))
                .with_height(Dimension::Points(ROW_HEIGHT)),
        );
    Element::bound(widget, Binding::Menu(items))
}

pub(super) struct Popup<A> {
    pub trigger: WidgetId,
    pub layer: ViewLayer<A>,
}

// Check even the choices outside the first virtualized page. A duplicate
// discovered only on scroll would make part of an open menu unreachable.
pub(super) fn validate_choices<A>(trigger: WidgetId, items: &[Choice<A>]) -> Result<(), UiError> {
    let list = trigger.child("menu");
    let mut keys = std::collections::HashSet::from([
        trigger,
        trigger.child("overlay"),
        list,
        list.child("content"),
    ]);
    for item in items {
        if !keys.insert(item.id) {
            return Err(UiError::DuplicateWidgetId(item.id));
        }
    }
    Ok(())
}

impl<A: Clone> Popup<A> {
    pub fn mount(
        base: &ViewLayer<A>,
        trigger: WidgetId,
        size: Size,
        mut input: UiInputState,
        reveal: Option<usize>,
    ) -> Result<Self, UiError> {
        let items = base
            .items(trigger)
            .ok_or(UiError::UnknownLayoutWidget(trigger))?;
        let anchor = base
            .layout
            .bounds(trigger)
            .ok_or(UiError::UnknownLayoutWidget(trigger))?;
        let width = anchor.size.width.max(200).min(size.width);
        let height = u32::try_from(items.len())
            .unwrap_or(u32::MAX)
            .saturating_mul(ROW_HEIGHT)
            .min(size.height);
        let x = anchor
            .origin
            .x
            .saturating_add(to_i32(anchor.size.width))
            .saturating_sub(to_i32(width))
            .clamp(0, to_i32(size.width - width));
        let below = anchor.origin.y.saturating_add(to_i32(anchor.size.height));
        let max_top = to_i32(size.height - height);
        let y = if below <= max_top {
            below.max(0)
        } else {
            anchor
                .origin
                .y
                .saturating_sub(to_i32(height))
                .clamp(0, max_top)
        };
        let list = UniformList::new(
            trigger.child("menu"),
            items.len(),
            NonZeroU32::new(ROW_HEIGHT).expect("positive menu row height"),
            height,
        )?;
        if let Some(index) = reveal {
            list.reveal(&mut input, index);
        }
        let menu = list
            .rows(&mut input, |index| {
                let item = &items[index];
                button(item.id, item.label.clone(), item.action.clone())
                    .with_style(style(false, item.enabled))
                    .with_enabled(item.enabled)
            })
            .with_constraints(
                LayoutConstraints::auto()
                    .with_width(Dimension::Points(width))
                    .with_height(Dimension::Points(height))
                    .with_absolute_position(Point::new(x, y)),
            );
        let overlay = Widget::container(trigger.child("overlay"), LayoutKind::Absolute)
            .render()
            .child(menu);
        let mut layer = ViewLayer::build(overlay, size, input)?;
        if let Some(index) = reveal {
            layer.input.focus(&layer.layout, items[index].id);
        }
        Ok(Self { trigger, layer })
    }
}
