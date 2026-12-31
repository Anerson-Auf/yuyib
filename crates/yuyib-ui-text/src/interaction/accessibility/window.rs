use std::{collections::BTreeMap, num::NonZeroU32, sync::Arc};

use accesskit::{Action, Node, NodeId, Rect, Role, TreeId, TreeInfo, TreeUpdate};

use super::{AccessError, FIELD, ROOT, TextEditor, TextLayout, TextSnapshot};

/// Bound on the number of editors sharing a window provider.
pub const MAX_WINDOW_FIELDS: usize = 8;

/// Visible retained nodes, including list containers, sharing the same window.
pub const MAX_WINDOW_CONTROLS: usize = 256;

// Named editors occupy nonzero high words. Keep controls in the upper
// half of word zero, above the single editor's field and text runs.
const CONTROL_BASE: u64 = 1 << 31;

/// A persistent automation key and a window-local registration number.
/// Keep the number across reflows. Allocate a fresh one on reinsertion,
/// even if an editor with the same automation key previously existed.
#[derive(Clone, Copy, Debug)]
pub struct FieldIdentity<'a> {
    /// Unique instance during this window's lifetime.
    pub instance: NonZeroU32,
    /// Stable, nonlocalized UI Automation identifier.
    pub key: &'a str,
    /// Disabled fields remain readable but cannot receive actions.
    pub enabled: bool,
}

impl FieldIdentity<'_> {
    pub(super) fn identify(
        self,
        field: &mut Node,
        focused: bool,
        stops: usize,
    ) -> Result<NodeId, AccessError> {
        if self.key.trim().is_empty() || self.key.contains('\0') {
            return Err(AccessError::InvalidLabel);
        }
        // The high word identifies the registration. The low word holds
        // the field followed by at most one run per stop (including final LF).
        if stops as u64 > u64::from(u32::MAX) - FIELD.0 {
            return Err(AccessError::InvalidLayout);
        }
        field.set_author_id(self.key);
        if !focused {
            field.set_read_only();
        }
        if !self.enabled {
            if focused {
                return Err(AccessError::WrongTarget);
            }
            field.set_disabled();
            field.clear_actions();
        }
        Ok(NodeId((u64::from(self.instance.get()) << 32) | FIELD.0))
    }
}

impl TextEditor {
    /// Measures this editor's accessibility geometry for a shared window.
    /// The label may be translated or repeated. The key must be unique.
    ///
    /// # Errors
    /// Checks the same constraints as [`Self::access_snapshot`], plus a valid
    /// key, a representable run count and no focus on a disabled control.
    pub fn access_field(
        &self,
        identity: FieldIdentity<'_>,
        label: &str,
        layout: TextLayout<'_>,
        clip: Rect,
        scale: f64,
    ) -> Result<TextSnapshot, AccessError> {
        self.build_snapshot(label, layout, clip, scale, Some(identity))
    }
}

/// Visible fields and retained controls under one AccessKit window root. Clones
/// of unchanged fields share their geometry and text. Omit hidden fields.
pub struct WindowSnapshot {
    root: Node,
    fields: Vec<Arc<TextSnapshot>>,
    controls: BTreeMap<NodeId, Node>,
    focus: NodeId,
}

impl WindowSnapshot {
    /// Creates a window without a focused child.
    ///
    /// # Errors
    /// Returns [`AccessError::InvalidLabel`] for missing or NUL-containing labels.
    pub fn new(label: &str) -> Result<Self, AccessError> {
        if label.trim().is_empty() || label.contains('\0') {
            return Err(AccessError::InvalidLabel);
        }
        let mut root = Node::new(Role::Window);
        root.set_label(label);
        Ok(Self {
            root,
            fields: Vec::new(),
            controls: BTreeMap::new(),
            focus: ROOT,
        })
    }

    /// Appends a named field in navigation order, before retained controls.
    ///
    /// # Errors
    /// [`AccessError::WrongTarget`] indicates a duplicate identity, an unnamed
    /// field, conflicting focus or more than [`MAX_WINDOW_FIELDS`] children.
    pub fn push(&mut self, field: Arc<TextSnapshot>) -> Result<(), AccessError> {
        let key = field.tree.nodes[1].1.author_id();
        let id = field.field_node();
        if !self.controls.is_empty()
            || key.is_none()
            || self.fields.len() == MAX_WINDOW_FIELDS
            || (self.focus != ROOT && field.tree.focus != ROOT)
            || self
                .fields
                .iter()
                .any(|other| other.field_node() == id || other.tree.nodes[1].1.author_id() == key)
        {
            return Err(AccessError::WrongTarget);
        }
        if field.tree.focus == id {
            self.focus = id;
        }
        self.root.push_child(id);
        self.fields.push(field);
        Ok(())
    }

    /// Looks up a field by action target. Run IDs and the root are never targets.
    #[must_use]
    pub fn field(&self, id: NodeId) -> Option<&Arc<TextSnapshot>> {
        self.fields.iter().find(|field| field.field_node() == id)
    }

    /// True while the window has an editor with a live IME preview.
    #[must_use]
    pub fn is_composing(&self) -> bool {
        self.fields.iter().any(|field| field.marked.is_some())
    }

    /// Whether a field currently owns the logical text selection.
    #[must_use]
    pub fn has_text_focus(&self) -> bool {
        self.field(self.focus).is_some()
    }

    /// Appends a leaf button, checkbox, switch or slider. Keep a positive 31-bit
    /// registration number while the control is mounted. Use a fresh number
    /// after removal. The node supplies the name, bounds and role-specific state.
    /// Controls are disabled during composition.
    ///
    /// A [slider](Role::Slider) has no toggle. Supply a numeric range from zero
    /// to a positive `u32` step count, an integer value in that range, a step
    /// of one and a jump of `steps.div_ceil(10)`, all represented as `f64`.
    /// Enabled sliders support focus, set value, increment and decrement.
    ///
    /// # Errors
    /// Rejects an invalid or duplicate registration, unsupported role, missing
    /// label or geometry, invalid slider properties, conflicting focus or more
    /// than [`MAX_WINDOW_CONTROLS`].
    pub fn push_control(
        &mut self,
        instance: NonZeroU32,
        node: Node,
        focused: bool,
    ) -> Result<NodeId, AccessError> {
        self.insert_control(instance, node, focused, Placement::Root)
    }

    /// Publishes a non-interactive status line under the window root.
    /// Supply a [status](Role::Status) with a label and visible bounds.
    /// The default live setting is polite. Reuse the registration when
    /// the message changes so a consumer can announce just that update.
    /// The node never takes focus or inherits actions from its builder.
    ///
    /// # Errors
    /// Applies the geometry, name and registration limits of [`Self::push_control`]
    /// and rejects a different role or a checked state.
    pub fn push_status(
        &mut self,
        instance: NonZeroU32,
        mut node: Node,
    ) -> Result<NodeId, AccessError> {
        if node.live().is_none() {
            node.set_live(accesskit::Live::Polite);
        }
        self.insert_control(instance, node, false, Placement::Status)
    }

    /// Appends a named, non-interactive list. Its size includes unmounted
    /// records. Only visible rows need to be [published](Self::push_list_row).
    /// Both the container and each visible control use one slot in the
    /// [window budget](MAX_WINDOW_CONTROLS).
    ///
    /// # Errors
    ///
    /// Rejects an invalid registration, label or bounds, a non-list role
    /// or a count outside the Windows signed property range.
    pub fn push_list(
        &mut self,
        instance: NonZeroU32,
        node: Node,
        count: usize,
    ) -> Result<NodeId, AccessError> {
        self.insert_control(instance, node, false, Placement::List(count))
    }

    /// Appends a visible button, checkbox, switch or slider at its zero-based index
    /// in the full list. The Windows adapter exposes a one-based position.
    ///
    /// # Errors
    ///
    /// In addition to [control validation](Self::push_control), rejects a
    /// missing list, an out-of-range index or rows outside reading order.
    pub fn push_list_row(
        &mut self,
        list: NodeId,
        index: usize,
        instance: NonZeroU32,
        node: Node,
        focused: bool,
    ) -> Result<NodeId, AccessError> {
        self.insert_control(instance, node, focused, Placement::Row(list, index))
    }

    fn insert_control(
        &mut self,
        instance: NonZeroU32,
        mut node: Node,
        focused: bool,
        placement: Placement,
    ) -> Result<NodeId, AccessError> {
        let id = NodeId(CONTROL_BASE + u64::from(instance.get()));
        if id.0 > u64::from(u32::MAX)
            || self.controls.len() >= MAX_WINDOW_CONTROLS
            || self.controls.contains_key(&id)
            || self.fields.first().is_some_and(|s| {
                s.field_node() == FIELD && s.tree.nodes.len() as u64 >= CONTROL_BASE
            })
            || node.is_hidden()
            || !node.children().is_empty()
        {
            return Err(AccessError::WrongTarget);
        }
        node.clear_size_of_set();
        node.clear_position_in_set();
        let parent = match placement {
            Placement::Status => {
                if node.role() != Role::Status || node.toggled().is_some() {
                    return Err(AccessError::WrongTarget);
                }
                None
            }
            Placement::List(count) => {
                if node.role() != Role::List
                    || node.toggled().is_some()
                    || i32::try_from(count).is_err()
                {
                    return Err(AccessError::WrongTarget);
                }
                node.set_size_of_set(count);
                None
            }
            Placement::Root | Placement::Row(_, _) if !valid_leaf(&node) => {
                return Err(AccessError::WrongTarget);
            }
            Placement::Root => None,
            Placement::Row(list, index) => {
                let parent = self.controls.get(&list).ok_or(AccessError::WrongTarget)?;
                if parent.role() != Role::List
                    || index >= parent.size_of_set().unwrap_or(0)
                    || parent
                        .children()
                        .last()
                        .and_then(|id| self.controls.get(id))
                        .and_then(Node::position_in_set)
                        .is_some_and(|last| last >= index)
                {
                    return Err(AccessError::WrongTarget);
                }
                if parent.is_disabled() {
                    node.set_disabled();
                }
                node.set_position_in_set(index);
                Some(list)
            }
        };
        if node
            .label()
            .is_none_or(|name| name.trim().is_empty() || name.contains('\0'))
        {
            return Err(AccessError::InvalidLabel);
        }
        if node
            .bounds()
            .is_none_or(|r| r.is_empty() || !super::runs::valid(r))
        {
            return Err(AccessError::InvalidGeometry);
        }
        if self.is_composing() && node.role() != Role::Status {
            node.set_disabled();
        }
        node.clear_actions();
        if !matches!(node.role(), Role::List | Role::Status) && !node.is_disabled() {
            node.add_action(Action::Focus);
            if node.role() == Role::Slider {
                node.add_action(Action::SetValue);
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
            } else {
                node.add_action(Action::Click);
            }
        }
        if focused {
            if self.focus != ROOT || node.is_disabled() {
                return Err(AccessError::WrongTarget);
            }
            self.focus = id;
        }
        if let Some(parent) = parent {
            self.controls
                .get_mut(&parent)
                .ok_or(AccessError::WrongTarget)?
                .push_child(id);
        } else {
            self.root.push_child(id);
        }
        self.controls.insert(id, node);
        Ok(id)
    }

    /// Returns only current control nodes, never editors or text runs.
    #[must_use]
    pub fn control(&self, id: NodeId) -> Option<&Node> {
        self.controls.get(&id)
    }

    /// Full tree for activation. Pass the last published window to
    /// [`Self::update_from`] for subsequent updates.
    #[must_use]
    pub fn tree(&self) -> TreeUpdate {
        self.update(None)
    }

    /// Includes the new root, focus and fields or controls that changed.
    /// The root's child list removes omitted fields and all their runs.
    #[must_use]
    pub fn update_from(&self, previous: &Self) -> TreeUpdate {
        self.update(Some(previous))
    }

    fn update(&self, previous: Option<&Self>) -> TreeUpdate {
        let mut nodes = vec![(ROOT, self.root.clone())];
        for field in &self.fields {
            if previous
                .and_then(|prior| prior.field(field.field_node()))
                .is_some_and(|old| Arc::ptr_eq(old, field))
            {
                continue;
            }
            nodes.extend_from_slice(&field.tree.nodes[1..]);
        }
        for (&id, node) in &self.controls {
            if previous.and_then(|prior| prior.control(id)) != Some(node) {
                nodes.push((id, node.clone()));
            }
        }
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: self.focus,
        }
    }
}

fn valid_leaf(node: &Node) -> bool {
    match (node.role(), node.toggled()) {
        (Role::Button, None) | (Role::CheckBox | Role::Switch, Some(_)) => true,
        (Role::Slider, None) => {
            let Some(steps) = node.max_numeric_value() else {
                return false;
            };
            (1.0..=f64::from(u32::MAX)).contains(&steps)
                && steps.fract() == 0.0
                && node.min_numeric_value() == Some(0.0)
                && node.numeric_value_step() == Some(1.0)
                && node.numeric_value_jump() == Some((steps / 10.0).ceil())
                && node
                    .numeric_value()
                    .is_some_and(|value| valid_slider_value(value, steps))
        }
        _ => false,
    }
}

pub(super) fn valid_slider_value(value: f64, steps: f64) -> bool {
    value.is_finite() && value.fract() == 0.0 && (0.0..=steps).contains(&value)
}

enum Placement {
    Root,
    Status,
    List(usize),
    Row(NodeId, usize),
}

impl From<TextSnapshot> for WindowSnapshot {
    fn from(field: TextSnapshot) -> Self {
        Self {
            root: field.tree.nodes[0].1.clone(),
            focus: field.tree.focus,
            fields: vec![Arc::new(field)],
            controls: BTreeMap::new(),
        }
    }
}
