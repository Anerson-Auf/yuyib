//! Composable views with application-defined actions.
//!
//! Build once per model or viewport change. Keep the action map paired with
//! that tree and pass responses from the ordinary input handlers to it.
//! Rendering and input still use the same retained widgets.
//!
//! ```
//! use yuyib_ui::{WidgetId, UiInputState, Size, KeyboardInput,
//!     handle_keyboard_input, layout_with_input_state};
//! use yuyib_ui::components::{column, button};
//!
//! #[derive(Clone, Debug, PartialEq)]
//! enum Command { Save }
//! let root = WidgetId::from_key("editor");
//! let (tree, actions) = column(root)
//!     .child(button(root.child("save"), "Save", Command::Save))
//!     .build()?;
//! let mut state = UiInputState::default();
//! let layout = layout_with_input_state(&tree, Size::new(240, 80), &state)?;
//! handle_keyboard_input(&tree, &layout, &mut state, KeyboardInput::Tab)?;
//! let event = handle_keyboard_input(&tree, &layout, &mut state, KeyboardInput::Enter)?;
//! assert_eq!(actions.resolve(&event), Some(Command::Save));
//! # Ok::<(), yuyib_ui::UiError>(())
//! ```

mod focus;
mod list;
mod minimap;
mod navigation;
mod slider;
#[cfg(test)]
mod tests;
mod tooltip;
mod view;
#[cfg(test)]
mod view_tests;

pub(super) use focus::{focus_target, reveal_focus};
pub(crate) use list::MountedList;
pub use list::{ListKeys, UniformList, VisibleListRow};
pub use minimap::{Minimap, MinimapAction, MinimapProjection};
pub use navigation::{Choice, Navigation, menu_button, tabs};
pub use slider::{Slider, SliderAction, SliderProjection, SliderWheel};
pub use tooltip::{Tooltip, TooltipPlacement};
pub use view::{View, ViewLayer, ViewState};

use super::{
    Dimension, LayoutConstraints, LayoutKind, UiAction, UiBuilder, UiError, UiLimits, UiResponse,
    UiTree, Widget, WidgetId, WidgetStyle,
};
use std::collections::BTreeMap;

/// A reusable piece of UI. The host owns the model and chooses the action type.
///
/// Components may borrow data while composing. The resulting tree owns its
/// widgets, so a row can be built from a short-lived borrow of a record.
pub trait Component<A> {
    /// Produces an element, including any bindings for its descendants.
    fn render(self) -> Element<A>;
}

impl<A> Component<A> for Widget {
    fn render(self) -> Element<A> {
        Element {
            widget: self,
            bindings: Vec::new(),
        }
    }
}

impl<A> Component<A> for Element<A> {
    fn render(self) -> Self {
        self
    }
}

enum Binding<A> {
    Activate(A),
    Change(Box<dyn Fn(bool) -> A>),
    Tab(WidgetId, A),
    Menu(Vec<Choice<A>>),
}

/// Per-tree bindings for events from the native pointer and keyboard paths.
///
/// Use with the matching tree, including when a platform adapter drains its
/// buffered events. Replace both together when the model changes.
pub struct ActionMap<A>(BTreeMap<WidgetId, Binding<A>>);

impl<A: Clone> ActionMap<A> {
    /// Resolves one semantic command, ignoring hover, focus and press traffic.
    ///
    /// A toggle emits a click or activation followed by a value change. Only
    /// the change carries the new value. Custom pointer details remain available
    /// through the raw response and do not trigger a second command.
    #[must_use]
    pub fn resolve(&self, response: &UiResponse) -> Option<A> {
        response.actions().iter().find_map(|event| match *event {
            UiAction::Clicked(id) | UiAction::Activated(id) => match self.0.get(&id)? {
                Binding::Activate(action) | Binding::Tab(_, action) => Some(action.clone()),
                Binding::Change(_) | Binding::Menu(_) => None,
            },
            UiAction::Toggled(id, value) => match self.0.get(&id)? {
                Binding::Change(change) => Some(change(value)),
                _ => None,
            },
            _ => None,
        })
    }
}

/// A widget and its typed bindings, assembled before tree validation.
#[must_use]
pub struct Element<A> {
    widget: Widget,
    bindings: Vec<(WidgetId, Binding<A>)>,
}

impl<A> Element<A> {
    fn bound(widget: Widget, binding: Binding<A>) -> Self {
        Self {
            bindings: vec![(widget.id(), binding)],
            widget,
        }
    }

    /// Appends a raw widget, another builder, or an application component.
    pub fn child(mut self, child: impl Component<A>) -> Self {
        self.push(child.render());
        self
    }

    /// Appends a finite group in iteration order. Use [`UniformList`] for long lists.
    pub fn children(mut self, children: impl IntoIterator<Item = impl Component<A>>) -> Self {
        for child in children {
            self.push(child.render());
        }
        self
    }

    fn push(&mut self, child: Self) {
        self.widget.children.push(child.widget);
        self.bindings.extend(child.bindings);
    }

    /// Sets the root widget's layout constraints.
    pub fn with_constraints(mut self, constraints: LayoutConstraints) -> Self {
        self.widget.constraints = constraints;
        self
    }

    /// Sets the root widget's style.
    pub fn with_style(mut self, style: WidgetStyle) -> Self {
        self.widget.style = style;
        self
    }

    /// Sets the root widget's caption options, retaining all bindings.
    pub fn with_caption(mut self, caption: super::CaptionStyle) -> Self {
        self.widget.caption = caption;
        self
    }

    /// Sets the root widget's [accessible name](Widget::with_accessible_label),
    /// retaining its visible caption, bindings and descendants.
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.widget = self.widget.with_accessible_label(label);
        self
    }

    /// Enables or disables this control, leaving descendants independent.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.widget.enabled = enabled;
        self
    }

    /// Wraps a reusable component's local commands in the parent's action type.
    /// Use a pure conversion. Fixed commands are mapped during composition,
    /// value changes when [`ActionMap::resolve`] receives the proposed value.
    pub fn map<B>(self, wrap: impl Fn(A) -> B + Clone + 'static) -> Element<B>
    where
        A: 'static,
    {
        let bindings = self
            .bindings
            .into_iter()
            .map(|(id, binding)| {
                let mapped = match binding {
                    Binding::Activate(action) => Binding::Activate(wrap(action)),
                    Binding::Tab(group, action) => Binding::Tab(group, wrap(action)),
                    Binding::Menu(items) => {
                        Binding::Menu(items.into_iter().map(|item| item.map(&wrap)).collect())
                    }
                    Binding::Change(change) => {
                        let wrap = wrap.clone();
                        Binding::Change(Box::new(move |value| wrap(change(value))))
                    }
                };
                (id, mapped)
            })
            .collect();
        Element {
            widget: self.widget,
            bindings,
        }
    }

    /// Validates the retained tree and enables pointer focus and keyboard reveal.
    ///
    /// # Errors
    ///
    /// Returns the same structural and budget errors as [`UiBuilder::build`].
    pub fn build(self) -> Result<(UiTree, ActionMap<A>), UiError> {
        self.build_with_limits(UiLimits::default())
    }

    /// Builds with explicit widget and depth budgets, including raw children.
    ///
    /// # Errors
    ///
    /// Duplicate keys, malformed trees and exhausted budgets fail before any
    /// binding can replace another binding with the same ID.
    pub fn build_with_limits(self, limits: UiLimits) -> Result<(UiTree, ActionMap<A>), UiError> {
        let mut tree = UiBuilder {
            root: self.widget,
            limits,
        }
        .build()?;
        for (trigger, binding) in &self.bindings {
            if let Binding::Menu(items) = binding {
                navigation::validate_choices(*trigger, items)?;
            }
        }
        tree.component_focus = true;
        Ok((tree, ActionMap(self.bindings.into_iter().collect())))
    }
}

/// A column filling its available space.
pub fn column<A>(id: WidgetId) -> Element<A> {
    container(id, LayoutKind::Column)
}

/// A row filling its available space.
pub fn row<A>(id: WidgetId) -> Element<A> {
    container(id, LayoutKind::Row)
}

fn container<A>(id: WidgetId, kind: LayoutKind) -> Element<A> {
    Widget::container(id, kind)
        .with_constraints(
            LayoutConstraints::auto()
                .with_width(Dimension::Fill)
                .with_height(Dimension::Fill),
        )
        .render()
}

/// A button with the same command for a click, Enter or Space.
pub fn button<A>(id: WidgetId, label: impl Into<String>, action: A) -> Element<A> {
    Element::bound(Widget::button(id, label), Binding::Activate(action))
}

/// An interactive container. Interactive descendants keep their own bindings.
pub fn custom<A>(id: WidgetId, layout: LayoutKind, action: A) -> Element<A> {
    Element::bound(Widget::custom(id, layout), Binding::Activate(action)).with_constraints(
        LayoutConstraints::auto()
            .with_width(Dimension::Fill)
            .with_height(Dimension::Fill),
    )
}

/// A checkbox emitting the proposed checked value. Rebuild from the updated model.
pub fn checkbox<A>(
    id: WidgetId,
    label: impl Into<String>,
    checked: bool,
    change: impl Fn(bool) -> A + 'static,
) -> Element<A> {
    Element::bound(
        Widget::checkbox(id, label, checked),
        Binding::Change(Box::new(change)),
    )
    .with_constraints(LayoutConstraints::auto().with_width(Dimension::Fill))
}

/// A toggle emitting the proposed value through the same path as [`checkbox`].
pub fn toggle<A>(
    id: WidgetId,
    label: impl Into<String>,
    checked: bool,
    change: impl Fn(bool) -> A + 'static,
) -> Element<A> {
    Element::bound(
        Widget::toggle(id, label, checked),
        Binding::Change(Box::new(change)),
    )
    .with_constraints(LayoutConstraints::auto().with_width(Dimension::Fill))
}
