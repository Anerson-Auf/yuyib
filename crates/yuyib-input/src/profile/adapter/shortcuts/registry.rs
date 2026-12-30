use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    path::Path,
    time::Duration,
};

use yuyib_ui::WidgetId;

use super::{
    Binding, MAX_SHORTCUTS, ShortcutError, ShortcutMap, ShortcutScope, WinitProfileAdapter,
};
use crate::{
    InputProfile, ShortcutProfile, ShortcutProfileError, profile::shortcut_profile::valid_name,
};

struct Command<A> {
    scope: Option<String>,
    action: A,
}

/// Host-owned catalog of typed actions and their stable names. Each name has
/// one assignment. Register aliases to bind more keys to the same action.
/// Only the host chooses a window or panel for an action. A file cannot change
/// that decision. The live [`ShortcutMap`] is still the only event route.
pub struct ShortcutRegistry<A> {
    commands: BTreeMap<String, Command<A>>,
    profile: ShortcutProfile,
    map: ShortcutMap<A>,
}

impl<A> ShortcutRegistry<A> {
    /// Start with an empty registry. The timeout belongs to the host, not the file.
    ///
    /// # Errors
    /// Same timeout requirements as [`ShortcutMap::new`].
    pub fn new(timeout: Duration) -> Result<Self, ShortcutError> {
        Ok(Self {
            commands: BTreeMap::new(),
            profile: ShortcutProfile::default(),
            map: ShortcutMap::new(timeout)?,
        })
    }

    /// Register a window command. Names are case-sensitive, start with an
    /// ASCII letter and follow the device profile's identifier rules.
    ///
    /// # Errors
    /// Rejects invalid or repeated names and more than [`MAX_SHORTCUTS`] commands.
    pub fn register(&mut self, command: &str, action: A) -> Result<(), ShortcutProfileError> {
        self.define(command, None, action)
    }

    /// Register a command local to a named panel, even while the panel is closed.
    /// Panel names are independent of widget IDs and follow command name rules.
    ///
    /// # Errors
    /// As for [`Self::register`]. Also rejects an invalid scope name.
    pub fn register_in(
        &mut self,
        scope: &str,
        command: &str,
        action: A,
    ) -> Result<(), ShortcutProfileError> {
        if !valid_name(scope) {
            return Err(ShortcutProfileError::InvalidScope);
        }
        self.define(command, Some(scope.to_owned()), action)
    }

    fn define(
        &mut self,
        name: &str,
        scope: Option<String>,
        action: A,
    ) -> Result<(), ShortcutProfileError> {
        if !valid_name(name) {
            return Err(ShortcutProfileError::InvalidCommand);
        }
        if self.commands.contains_key(name) {
            return Err(ShortcutProfileError::DuplicateCommand(name.to_owned()));
        }
        if self.commands.len() == MAX_SHORTCUTS {
            return Err(ShortcutError::Full.into());
        }
        self.commands
            .insert(name.to_owned(), Command { scope, action });
        Ok(())
    }

    /// The last successfully installed assignments, including closed panels.
    /// Clone for editing or save this snapshot outside the event loop.
    #[must_use]
    pub const fn profile(&self) -> &ShortcutProfile {
        &self.profile
    }

    /// Pass to [`WinitProfileAdapter::route_shortcut_event`] for this window.
    #[must_use]
    pub const fn map(&self) -> &ShortcutMap<A> {
        &self.map
    }
}

impl<A: Clone> ShortcutRegistry<A> {
    /// Replace all assignments together. Resolve each named panel once against
    /// the current view. `None` keeps its bindings dormant, never window-wide.
    /// Success cancels a pending sequence without clearing IME or device state.
    ///
    /// # Errors
    /// Unknown commands, aliased panel IDs, duplicate or ambiguous shortcuts
    /// (even in a closed panel) and device conflicts preserve the active map,
    /// saved assignments and pending sequence.
    pub fn apply(
        &mut self,
        input: &mut WinitProfileAdapter,
        candidate: ShortcutProfile,
        resolve: impl FnMut(&str) -> Option<WidgetId>,
    ) -> Result<(), ShortcutProfileError> {
        let map = self.compile(input.profile(), &candidate, resolve)?;
        self.install(input, candidate, map);
        Ok(())
    }

    /// Validate an edit, sync and replace its file, then install it. This
    /// explicit synchronous operation belongs outside per-frame input routing.
    /// Use a dedicated shortcut path in an application-owned directory.
    ///
    /// # Errors
    /// Validation runs before any write. A failed save keeps the old table,
    /// pending key and destination intact.
    pub fn apply_and_save(
        &mut self,
        input: &mut WinitProfileAdapter,
        candidate: ShortcutProfile,
        path: impl AsRef<Path>,
        resolve: impl FnMut(&str) -> Option<WidgetId>,
    ) -> Result<(), ShortcutProfileError> {
        let map = self.compile(input.profile(), &candidate, resolve)?;
        candidate.save(path)?;
        self.install(input, candidate, map);
        Ok(())
    }

    fn install(
        &mut self,
        input: &mut WinitProfileAdapter,
        candidate: ShortcutProfile,
        map: ShortcutMap<A>,
    ) {
        self.map = map;
        self.profile = candidate;
        input.cancel_shortcut();
    }

    /// Rebuild the live map on panel open, close or ID replacement. Call
    /// before routing to the new view. No disk access or change to assignments.
    ///
    /// # Errors
    /// Same atomic validation as [`Self::apply`]. Keep the old view on failure.
    pub fn remount(
        &mut self,
        input: &mut WinitProfileAdapter,
        resolve: impl FnMut(&str) -> Option<WidgetId>,
    ) -> Result<(), ShortcutProfileError> {
        self.map = self.compile(input.profile(), &self.profile, resolve)?;
        input.cancel_shortcut();
        Ok(())
    }

    /// Explicit synchronous load for startup. During interactive use, read a
    /// [`ShortcutProfile`] on a worker and [`Self::apply`] it on the host.
    ///
    /// # Errors
    /// File errors and validation failures leave the working state intact.
    pub fn load(
        &mut self,
        input: &mut WinitProfileAdapter,
        path: impl AsRef<Path>,
        resolve: impl FnMut(&str) -> Option<WidgetId>,
    ) -> Result<(), ShortcutProfileError> {
        self.apply(input, ShortcutProfile::load(path)?, resolve)
    }

    fn compile(
        &self,
        devices: &InputProfile,
        profile: &ShortcutProfile,
        mut resolve: impl FnMut(&str) -> Option<WidgetId>,
    ) -> Result<ShortcutMap<A>, ShortcutProfileError> {
        let mut next = ShortcutMap::new(self.map.timeout)?;
        let mut scopes = BTreeMap::new();
        let mut mounted = BTreeSet::new();
        let mut dormant = BTreeMap::new();
        for (name, keys) in profile.bindings() {
            let Some(command) = self.commands.get(name) else {
                return Err(ShortcutProfileError::UnknownCommand(name.clone()));
            };
            let rejected = |reason| ShortcutProfileError::Binding {
                command: name.clone(),
                reason,
            };
            let scope = if let Some(panel) = command.scope.as_deref() {
                let id = match scopes.entry(panel) {
                    Entry::Occupied(entry) => *entry.get(),
                    Entry::Vacant(entry) => {
                        let id = resolve(panel);
                        if let Some(id) = id
                            && !mounted.insert(id)
                        {
                            return Err(ShortcutProfileError::ScopeCollision(id));
                        }
                        *entry.insert(id)
                    }
                };
                let Some(id) = id else {
                    // Validate using the same prefix rules without inventing a
                    // widget ID or exposing a closed panel to the event path.
                    Binding::insert(dormant.entry((panel, keys.first)), *keys, ())
                        .map_err(rejected)?;
                    continue;
                };
                ShortcutScope::Within(id)
            } else {
                ShortcutScope::Window
            };
            next.insert(scope, *keys, command.action.clone())
                .map_err(rejected)?;
        }
        next.check_profile(devices)?;
        Ok(next)
    }
}
