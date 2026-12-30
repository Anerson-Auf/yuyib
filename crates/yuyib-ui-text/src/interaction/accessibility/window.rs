use std::{num::NonZeroU32, sync::Arc};

use accesskit::{Node, NodeId, Rect, Role, TreeId, TreeInfo, TreeUpdate};

use super::{AccessError, FIELD, ROOT, TextEditor, TextLayout, TextSnapshot};

/// Bound on the number of editors sharing a window provider.
pub const MAX_WINDOW_FIELDS: usize = 8;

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

/// A bounded set of visible fields under one AccessKit window root. Clones
/// of unchanged fields share their geometry and text. Omit hidden fields.
pub struct WindowSnapshot {
    root: Node,
    fields: Vec<Arc<TextSnapshot>>,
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
            focus: ROOT,
        })
    }

    /// Appends a named field in navigation order.
    ///
    /// # Errors
    /// [`AccessError::WrongTarget`] indicates a duplicate identity, an unnamed
    /// field, conflicting focus or more than [`MAX_WINDOW_FIELDS`] children.
    pub fn push(&mut self, field: Arc<TextSnapshot>) -> Result<(), AccessError> {
        let key = field.tree.nodes[1].1.author_id();
        let id = field.field_node();
        if key.is_none()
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

    /// Full tree for activation. Pass the last published window to
    /// [`Self::update_from`] for subsequent updates.
    #[must_use]
    pub fn tree(&self) -> TreeUpdate {
        self.update(None)
    }

    /// Includes the new root, focus and fields whose snapshots changed.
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
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: self.focus,
        }
    }
}

impl From<TextSnapshot> for WindowSnapshot {
    fn from(field: TextSnapshot) -> Self {
        Self {
            root: field.tree.nodes[0].1.clone(),
            focus: field.tree.focus,
            fields: vec![Arc::new(field)],
        }
    }
}
