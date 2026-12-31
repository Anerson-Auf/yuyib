//! A single retained component layer with bindings owned by the application.
//! Reflow and input both use the same mounted list state and text measurer.

use super::{
    ApplicationUi, ApplicationUiError, Cell, Rc, UiAction, UiError, UiInputState, UiResponse,
    UiResponseCallback, UiSize, UiTree, WinitUiAdapter,
};
use yuyib_ui::{
    UiLimits,
    components::{ActionMap, Element},
};

#[cfg(test)]
mod tests;

/// Coalesces external model changes for one component layer. Request a
/// redraw separately when using an on-demand event loop.
#[derive(Clone)]
pub struct ComponentRefresh(Rc<Cell<Refresh>>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Refresh {
    Clean,
    Requested,
    PointerCancelled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Overlay,
    Scroll,
    Command,
}

fn change(response: &UiResponse) -> Change {
    let mut result = Change::Overlay;
    for action in response.actions() {
        match action {
            UiAction::Clicked(_) | UiAction::Activated(_) | UiAction::Toggled(_, _) => {
                return Change::Command;
            }
            UiAction::Scrolled(_) => result = Change::Scroll,
            _ => {}
        }
    }
    result
}

impl ComponentRefresh {
    /// Recompose before the next layout, hit test or accessibility snapshot.
    /// Calling this multiple times before a frame still builds the tree once.
    pub fn request(&self) {
        self.0.set(Refresh::Requested);
    }
}

pub(super) struct Components {
    size: UiSize,
    refresh: ComponentRefresh,
    limits: UiLimits,
    source: Box<dyn Source>,
}

impl super::ApplicationUiInput {
    // Drop clicks belonging to the old model once, before the next input
    // event or reflow. New clicks after a resize must still reach the UI.
    pub(super) fn cancel_stale_pointer(&mut self, resized: bool) {
        let UiResponseCallback::Components(layer) = &self.on_response else {
            return;
        };
        if layer.refresh.0.get() == Refresh::Requested {
            layer.refresh.0.set(Refresh::PointerCancelled);
        } else if !resized {
            return;
        }
        self.adapter.discard_pointer_input();
        self.state.clear_pointer();
        self.pixel_remainder = 0.0;
    }
}

// Stage the bindings until layout succeeds. An invalid candidate must never
// leave an old button wired to a new command.
trait Source {
    fn prepare(
        &mut self,
        response: Option<&UiResponse>,
        state: &mut UiInputState,
        size: UiSize,
        limits: UiLimits,
    ) -> Result<UiTree, UiError>;

    fn finish(&mut self, accepted: bool);
}

struct Bound<A, F> {
    render: F,
    actions: ActionMap<A>,
    pending: Option<ActionMap<A>>,
}

impl<A: Clone, F> Source for Bound<A, F>
where
    F: FnMut(Option<A>, &mut UiInputState, UiSize) -> Result<Element<A>, UiError>,
{
    fn prepare(
        &mut self,
        response: Option<&UiResponse>,
        state: &mut UiInputState,
        size: UiSize,
        limits: UiLimits,
    ) -> Result<UiTree, UiError> {
        let action = response.and_then(|event| self.actions.resolve(event));
        let (tree, bindings) = (self.render)(action, state, size)?.build_with_limits(limits)?;
        self.pending = Some(bindings);
        Ok(tree)
    }

    fn finish(&mut self, accepted: bool) {
        if let Some(actions) = self.pending.take()
            && accepted
        {
            self.actions = actions;
        }
    }
}

impl ApplicationUi {
    /// Creates a single layer of typed controls, including virtual lists.
    ///
    /// The callback receives a command for activation, and `None` on first
    /// mount, resize, scrolling or an external [refresh](ComponentRefresh).
    /// Build rows with the supplied state and logical viewport. Reuse an
    /// immutable [key index](yuyib_ui::components::ListKeys) across frames.
    /// Changes to captured application data are the caller's responsibility.
    ///
    /// Buffered interactions use the tree produced by the previous command.
    /// Hover and focus alone do not rebuild. For layered menus and custom
    /// navigation use [ViewState](yuyib_ui::components::ViewState) directly.
    /// Replacing the tree or installing another input handler detaches the
    /// component bindings and their refresh handle.
    ///
    /// # Errors
    ///
    /// Returns errors from initial composition or widget validation.
    pub fn from_components<A: Clone + 'static>(
        adapter: WinitUiAdapter,
        size: UiSize,
        mut render: impl FnMut(Option<A>, &mut UiInputState, UiSize) -> Result<Element<A>, UiError>
        + 'static,
    ) -> Result<Self, UiError> {
        let mut state = UiInputState::default();
        let (tree, actions) = render(None, &mut state, size)?.build()?;
        let components = Components {
            size,
            refresh: ComponentRefresh(Rc::new(Cell::new(Refresh::Clean))),
            limits: UiLimits::default(),
            source: Box::new(Bound {
                render,
                actions,
                pending: None,
            }),
        };
        let mut ui = Self::new(tree)
            .with_input_callback(adapter, UiResponseCallback::Components(components));
        if let Some(input) = &mut ui.input {
            input.state = state;
        }
        Ok(ui)
    }

    /// Returns a handle to notify the layer of changes made outside its
    /// command handler. Only available on [component layers](Self::from_components).
    #[must_use]
    pub fn component_refresh(&self) -> Option<ComponentRefresh> {
        Some(self.components()?.refresh.clone())
    }

    pub(super) fn components(&self) -> Option<&Components> {
        match &self.input.as_ref()?.on_response {
            UiResponseCallback::Components(layer) => Some(layer),
            _ => None,
        }
    }

    pub(super) fn components_dirty(&self) -> bool {
        self.components()
            .is_some_and(|layer| layer.refresh.0.get() != Refresh::Clean)
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    pub(super) fn limit_component_widgets(&mut self, count: usize) {
        if let Some(input) = &mut self.input
            && let UiResponseCallback::Components(layer) = &mut input.on_response
        {
            layer.limits.max_widgets = count;
        }
    }

    pub(super) fn refresh_components(&mut self, size: UiSize) -> Result<(), ApplicationUiError> {
        if self.components_dirty() || self.components().is_some_and(|layer| layer.size != size) {
            self.compose(size, None, false)?;
        }
        Ok(())
    }

    fn compose(
        &mut self,
        size: UiSize,
        response: Option<&UiResponse>,
        scrolling: bool,
    ) -> Result<(), ApplicationUiError> {
        let Some(input) = &mut self.input else {
            return Ok(());
        };
        input.cancel_stale_pointer(false);
        let UiResponseCallback::Components(layer) = &mut input.on_response else {
            return Ok(());
        };
        let mut next = input.state.clone();
        if response.is_none() {
            next.clear_pointer();
        } else if !scrolling {
            next.stop_scroll();
        }
        let dirty = layer.refresh.0.replace(Refresh::Clean);
        let candidate = layer
            .source
            .prepare(response, &mut next, size, layer.limits)
            .map_err(ApplicationUiError::Layout)
            .and_then(|tree| {
                let layout = super::measure_ui(
                    &tree,
                    size,
                    &next,
                    #[cfg(feature = "ui-text")]
                    self.text.as_mut(),
                )?;
                Ok((tree, layout))
            });
        layer.source.finish(candidate.is_ok());
        let (tree, layout) = match candidate {
            Ok(view) => view,
            Err(error) => {
                if dirty != Refresh::Clean || response.is_some() {
                    layer.refresh.request();
                }
                return Err(error);
            }
        };
        if !scrolling {
            next.reconcile(&layout);
        }
        layer.size = size;
        let scroll = next.scroll_layout_fingerprint();
        input.state = next;
        self.install_tree(tree);
        self.layout = Some((size, scroll, layout));
        Ok(())
    }

    pub(super) fn apply_component_response(
        &mut self,
        response: &UiResponse,
        size: UiSize,
    ) -> Result<(), ApplicationUiError> {
        let change = change(response);
        if change != Change::Overlay {
            self.compose(size, Some(response), change == Change::Scroll)?;
        }
        Ok(())
    }

    // Only the typed layer needs a fresh tree between two commands in the
    // same frame. The raw batch callback retains its per-frame contract.
    pub(super) fn flush_component_input(
        &mut self,
        size: UiSize,
        elapsed: std::time::Duration,
    ) -> Result<(), ApplicationUiError> {
        let Some(input) = &self.input else {
            return Ok(());
        };
        if input.adapter.pending_len() == 0 && input.state.scroll_inertia_target().is_none() {
            return Ok(());
        }
        // A rejected mount must not leave the old rows at the new scroll
        // offset. ListKeys shares its immutable index across checkpoints.
        let mut checkpoint = input.state.clone();
        let mut scrolled = false;
        while let Some(input) = &mut self.input {
            let (_, _, layout) = self
                .layout
                .as_ref()
                .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
            let response = input
                .adapter
                .emit_next(&self.tree, layout, &mut input.state)
                .map_err(ApplicationUiError::Input)?;
            let tick = response.is_none();
            let response = if let Some(response) = response {
                response
            } else {
                if std::mem::take(&mut input.suppress_inertia) {
                    input.state.stop_scroll();
                }
                if scrolled || input.state.scroll_inertia_target().is_none() {
                    break;
                }
                super::advance_scroll(&self.tree, layout, &mut input.state, elapsed)
                    .map_err(ApplicationUiError::Layout)?
            };
            let change = change(&response);
            scrolled |= change == Change::Scroll;
            if let Err(error) = self.dispatch_responses(std::slice::from_ref(&response), size) {
                if let Some(input) = &mut self.input {
                    checkpoint.clear_pointer();
                    input.state = checkpoint;
                    input.adapter.discard_pointer_input();
                }
                return Err(error);
            }
            if tick {
                break;
            }
            if change != Change::Overlay
                && let Some(input) = &self.input
                && input.adapter.pending_len() != 0
            {
                checkpoint = input.state.clone();
            }
        }
        Ok(())
    }
}
