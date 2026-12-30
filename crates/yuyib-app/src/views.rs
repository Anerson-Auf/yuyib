//! Resizable views with a CPU extraction boundary and ordered GPU composition.

use std::{
    cell::{Cell, RefCell},
    error::Error,
    fmt,
    rc::Rc,
};
use yuyib_render::{RenderFrame, RenderViewport, RenderViewportError};

/// Hard limit on the number of registered views, including hidden ones.
pub const MAX_VIEWS: usize = 16;

/// Edges relative to the parent viewport in ten-thousandths, from top left.
/// Adjacent views resolve a shared edge once using the same integer rounding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ViewRect([u16; 4]);

impl ViewRect {
    /// Entire parent viewport.
    pub const FULL: Self = Self([0, 0, 10_000, 10_000]);

    /// # Errors
    /// Rejects empty, reversed and out-of-bounds intervals.
    pub fn from_edges(left: u16, top: u16, right: u16, bottom: u16) -> Result<Self, ViewError> {
        if left >= right || top >= bottom || right > 10_000 || bottom > 10_000 {
            return Err(ViewError::InvalidRect);
        }
        Ok(Self([left, top, right, bottom]))
    }

    /// Left, top, right and bottom edges in the same units as [`Self::from_edges`].
    #[must_use]
    pub const fn edges(self) -> [u16; 4] {
        self.0
    }

    /// A positive logical view can round to zero pixels during a resize.
    /// Such a view neither draws nor receives input.
    #[must_use]
    pub fn resolve(self, parent: RenderViewport) -> Option<RenderViewport> {
        let edge = |length: u32, at: u16| {
            u32::try_from((u64::from(length) * u64::from(at) + 5000) / 10_000).ok()
        };
        let [left, top, right, bottom] = self.0;
        let x = edge(parent.width(), left)?;
        let y = edge(parent.height(), top)?;
        RenderViewport::new(
            parent.x().checked_add(x)?,
            parent.y().checked_add(y)?,
            edge(parent.width(), right)? - x,
            edge(parent.height(), bottom)? - y,
        )
        .ok()
    }
}

/// One typed layer. Only extraction receives the source. The draw callback owns
/// its snapshot and cannot keep references to the source or GPU frame.
pub trait ViewLayer<S>: 'static {
    /// Owned data needed to draw a single view once.
    type Snapshot: 'static;
    /// Original error retained by [`ViewError`].
    type Error: Error + Send + Sync + 'static;
    /// # Errors
    /// Failure aborts preparation of the whole stack before the first draw.
    fn extract(
        &mut self,
        source: &mut S,
        viewport: RenderViewport,
    ) -> Result<Self::Snapshot, Self::Error>;
    /// # Errors
    /// Failure stops later layers. The caller still owns presentation.
    fn draw(
        &mut self,
        frame: &mut RenderFrame<'_>,
        snapshot: Self::Snapshot,
    ) -> Result<(), Self::Error>;

    /// Ask an on-demand host for another frame if drawing can make progress.
    fn needs_redraw(&self) -> bool {
        false
    }
}

type Cause = Box<dyn Error + Send + Sync>;

/// Configuration or per-frame failure in a view stack.
#[derive(Debug)]
pub enum ViewError {
    /// Non-positive or out-of-range view bounds.
    InvalidRect,
    /// Names must be unique, nonempty printable strings of at most 128 bytes.
    InvalidName,
    /// The stack already contains [`MAX_VIEWS`] views.
    Limit,
    /// The application source was already mutably or immutably borrowed.
    SourceBorrowed,
    /// The stack has not been prepared, was consumed, or the viewport changed.
    StaleFrame,
    /// The renderer rejected a nested viewport.
    Viewport(RenderViewportError),
    /// The identified layer failed while collecting its snapshot.
    Extract(String, Cause),
    /// The identified layer failed while recording a draw.
    Draw(String, Cause),
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRect => {
                f.write_str("view edges must form a positive rectangle in 0..=10000")
            }
            Self::InvalidName => f.write_str("view name is invalid or already registered"),
            Self::Limit => write!(f, "a stack accepts at most {MAX_VIEWS} views"),
            Self::SourceBorrowed => f.write_str("view source is still borrowed during extraction"),
            Self::StaleFrame => f.write_str("prepare the views again for this viewport"),
            Self::Viewport(e) => e.fmt(f),
            Self::Extract(name, e) => write!(f, "cannot extract view {name}: {e}"),
            Self::Draw(name, e) => write!(f, "cannot draw view {name}: {e}"),
        }
    }
}

impl Error for ViewError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Extract(_, e) | Self::Draw(_, e) => Some(e.as_ref()),
            Self::Viewport(e) => Some(e),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Config {
    name: String,
    rect: Cell<ViewRect>,
    visible: Cell<bool>,
    interactive: Cell<bool>,
}

/// A local handle that can be used from application or input callbacks.
/// Visibility and geometry are sampled together at the start of extraction.
#[derive(Clone, Debug)]
pub struct ViewHandle(Rc<Config>);

impl ViewHandle {
    /// Stable caller-defined identifier.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.0.name
    }
    /// Current placement relative to the parent.
    #[must_use]
    pub fn rect(&self) -> ViewRect {
        self.0.rect.get()
    }
    /// Change placement for subsequent frames and hit tests.
    pub fn set_rect(&self, rect: ViewRect) {
        self.0.rect.set(rect);
    }
    /// A hidden layer has no extraction, drawing or input cost.
    pub fn set_visible(&self, visible: bool) {
        self.0.visible.set(visible);
    }
    /// Return whether the layer is enabled.
    #[must_use]
    pub fn visible(&self) -> bool {
        self.0.visible.get()
    }
    /// Allow a pointer to pass through decorative overlays.
    pub fn set_interactive(&self, interactive: bool) {
        self.0.interactive.set(interactive);
    }
    /// Resolve a visible, nonempty view in physical pixels.
    #[must_use]
    pub fn viewport(&self, parent: RenderViewport) -> Option<RenderViewport> {
        self.visible()
            .then(|| self.rect().resolve(parent))
            .flatten()
    }
}

/// Routing handles in back-to-front order. Clone after registering all layers.
#[derive(Clone, Debug, Default)]
pub struct ViewLayout(Vec<ViewHandle>);

impl ViewLayout {
    /// Enumerate views in painting order.
    pub fn views(&self) -> impl DoubleEndedIterator<Item = &ViewHandle> {
        self.0.iter()
    }
    /// Return the topmost interactive layer and its local physical coordinates.
    #[must_use]
    pub fn hit_test(
        &self,
        parent: RenderViewport,
        point: [f64; 2],
    ) -> Option<(&ViewHandle, [f64; 2])> {
        self.views()
            .rev()
            .filter(|h| h.0.interactive.get())
            .find_map(|h| {
                let at = h.viewport(parent)?.local_position(point[0], point[1])?;
                Some((h, at))
            })
    }
}

trait Slot<S> {
    fn extract(&mut self, source: &mut S, view: RenderViewport) -> Result<(), Cause>;
    fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<(), Cause>;
    fn clear(&mut self);
    fn needs_redraw(&self) -> bool;
}

struct TypedSlot<S, L: ViewLayer<S>> {
    layer: L,
    snapshot: Option<L::Snapshot>,
}

impl<S, L: ViewLayer<S>> Slot<S> for TypedSlot<S, L> {
    fn extract(&mut self, source: &mut S, view: RenderViewport) -> Result<(), Cause> {
        self.snapshot = Some(self.layer.extract(source, view)?);
        Ok(())
    }
    fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<(), Cause> {
        self.layer
            .draw(frame, self.snapshot.take().ok_or(ViewError::StaleFrame)?)?;
        Ok(())
    }
    fn clear(&mut self) {
        self.snapshot = None;
    }
    fn needs_redraw(&self) -> bool {
        self.layer.needs_redraw()
    }
}

/// Ordered views over one CPU source. A source may be an ECS world, a document,
/// or another host-owned model. Clone [`Self::layout`] for pointer routing.
pub struct ViewLayers<S> {
    layout: ViewLayout,
    slots: Vec<Box<dyn Slot<S>>>,
    active: Vec<(usize, RenderViewport)>,
    prepared: Option<RenderViewport>,
    redraw: bool,
}

impl<S> Default for ViewLayers<S> {
    fn default() -> Self {
        Self {
            layout: ViewLayout::default(),
            slots: Vec::new(),
            active: Vec::new(),
            prepared: None,
            redraw: false,
        }
    }
}

impl<S: 'static> ViewLayers<S> {
    /// Append a layer above the previous ones.
    ///
    /// # Errors
    /// Rejects invalid or duplicate names and stacks exceeding [`MAX_VIEWS`].
    pub fn add<L: ViewLayer<S>>(
        &mut self,
        name: impl Into<String>,
        rect: ViewRect,
        layer: L,
    ) -> Result<ViewHandle, ViewError> {
        let name = name.into();
        if self.slots.len() >= MAX_VIEWS {
            return Err(ViewError::Limit);
        }
        if name.trim().is_empty()
            || name.len() > 128
            || name.chars().any(char::is_control)
            || self.layout.views().any(|v| v.name() == name)
        {
            return Err(ViewError::InvalidName);
        }
        self.discard();
        let handle = ViewHandle(Rc::new(Config {
            name,
            rect: Cell::new(rect),
            visible: Cell::new(true),
            interactive: Cell::new(true),
        }));
        self.layout.0.push(handle.clone());
        self.slots.push(Box::new(TypedSlot {
            layer,
            snapshot: None,
        }));
        Ok(handle)
    }

    /// Current registration order. Clones share their individual handles.
    #[must_use]
    pub const fn layout(&self) -> &ViewLayout {
        &self.layout
    }

    fn discard(&mut self) {
        self.prepared = None;
        for (i, _) in self.active.drain(..) {
            self.slots[i].clear();
        }
    }

    /// Capture all enabled views. A second call supersedes any pending frame.
    ///
    /// # Errors
    /// A source error drops every pending snapshot, including earlier views.
    pub fn prepare(&mut self, source: &mut S, parent: RenderViewport) -> Result<(), ViewError> {
        self.redraw = false;
        self.discard();
        self.active.extend(
            self.layout
                .views()
                .enumerate()
                .filter_map(|(i, h)| Some((i, h.viewport(parent)?))),
        );
        for &(i, viewport) in &self.active {
            if let Err(cause) = self.slots[i].extract(source, viewport) {
                let name = self.layout.0[i].name().to_owned();
                self.discard();
                return Err(ViewError::Extract(name, cause));
            }
        }
        self.prepared = Some(parent);
        Ok(())
    }

    /// Consume the current frame once, painting from back to front.
    ///
    /// # Errors
    /// Fails on stale geometry, missing snapshots and the first layer error.
    /// The stack must be prepared again even after a failed draw.
    pub fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<(), ViewError> {
        let result = self.draw_once(frame);
        self.redraw = result.is_ok()
            && self
                .active
                .iter()
                .any(|&(i, _)| self.slots[i].needs_redraw());
        self.discard();
        result
    }

    /// True if a view drawn in the last successful frame requested more work.
    #[must_use]
    pub const fn needs_redraw(&self) -> bool {
        self.redraw
    }

    fn draw_once(&mut self, frame: &mut RenderFrame<'_>) -> Result<(), ViewError> {
        if self.prepared.take() != Some(frame.viewport()) {
            return Err(ViewError::StaleFrame);
        }
        for &(i, viewport) in &self.active {
            let layer = &mut self.slots[i];
            let result = if viewport == frame.viewport() {
                layer.draw(frame)
            } else {
                frame
                    .with_viewport(viewport, |sub| layer.draw(sub))
                    .map_err(ViewError::Viewport)?
            };
            result.map_err(|cause| ViewError::Draw(self.layout.0[i].name().to_owned(), cause))?;
        }
        Ok(())
    }
}

pub(super) trait LayerHost {
    fn prepare(&mut self, parent: RenderViewport) -> Result<(), ViewError>;
    fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<bool, ViewError>;
}

struct Host<S, T, F> {
    state: Rc<RefCell<T>>,
    project: F,
    layers: ViewLayers<S>,
}

impl<S: 'static, T, F: FnMut(&mut T) -> &mut S> LayerHost for Host<S, T, F> {
    fn prepare(&mut self, parent: RenderViewport) -> Result<(), ViewError> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| ViewError::SourceBorrowed)?;
        self.layers.prepare((self.project)(&mut state), parent)
    }
    fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<bool, ViewError> {
        self.layers.draw(frame)?;
        Ok(self.layers.needs_redraw())
    }
}

impl super::Application {
    /// Extract from shared application state before graph execution. Its borrow
    /// ends before any view draws. Overlays and native UI follow the views.
    #[must_use]
    pub fn view_layers<S: 'static>(self, state: Rc<RefCell<S>>, layers: ViewLayers<S>) -> Self {
        self.view_layers_with(state, layers, |source| source)
    }

    /// As [`Self::view_layers`], projecting an owned part of a larger state.
    #[must_use]
    pub fn view_layers_with<S: 'static, T: 'static>(
        mut self,
        state: Rc<RefCell<T>>,
        layers: ViewLayers<S>,
        project: impl FnMut(&mut T) -> &mut S + 'static,
    ) -> Self {
        self.views = Some(Box::new(Host {
            state,
            project,
            layers,
        }));
        self
    }
}

#[cfg(test)]
mod tests;
