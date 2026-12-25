//! Actions that belong together, and one map laid over another.

use super::{Action, ActionMap};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Actions that belong together, such as "On foot" and "Menu", from
/// [`ActionMap::groups`]: for lists of the controls, and for
/// [`ActionMap::shared_bindings`], since a key may do one thing in each group. They
/// don't switch anything on or off by themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionGroup {
    /// What it is called.
    pub name: String,
    /// The names of its actions, in the order they are shown in.
    #[serde(default)]
    pub actions: Vec<String>,
}

impl ActionMap {
    /// Puts actions into the group `name`, in this order, and takes them out
    /// of the groups they were in. Actions without a group belong together
    /// too.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.button("jump", (Key::Space, GamepadButton::South));
    /// map.button("confirm", (Key::Enter, GamepadButton::South));
    /// assert_eq!(map.shared_bindings().len(), 1);
    /// map.group("Menu", ["confirm"]);
    /// assert!(map.shared_bindings().is_empty(), "never at the same time");
    /// ```
    pub fn group(&mut self, name: impl Into<String>, actions: impl IntoIterator<Item = impl Into<String>>) {
        let name = name.into();
        let actions: Vec<String> = actions.into_iter().map(Into::into).collect();
        for group in &mut self.groups {
            group.actions.retain(|action| !actions.contains(action));
        }
        match self.groups.iter_mut().find(|group| group.name == name) {
            Some(group) => group.actions.extend(actions),
            None => self.groups.push(ActionGroup { name, actions }),
        }
        self.groups.retain(|group| !group.actions.is_empty());
    }

    /// The groups, in the order they are shown in.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.group("Menu", ["confirm", "back"]);
    /// assert_eq!(map.groups()[0].actions, ["confirm", "back"]);
    /// ```
    pub fn groups(&self) -> &[ActionGroup] {
        &self.groups
    }

    /// The group that has action `name`, if one does.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.group("Menu", ["confirm"]);
    /// assert_eq!(map.group_of("confirm"), Some("Menu"));
    /// assert_eq!(map.group_of("jump"), None);
    /// ```
    pub fn group_of(&self, name: &str) -> Option<&str> {
        let group = self.groups.iter().find(|g| g.actions.iter().any(|a| a == name))?;
        Some(&group.name)
    }

    /// These bindings with those of `other` over them, also its new actions.
    #[doc(hidden)]
    pub fn overlay(&mut self, other: &ActionMap) {
        for (name, action) in other.iter() {
            self.set(name, action.clone());
        }
        for (&player, own) in &other.players {
            for (name, action) in own {
                self.for_player(player).set(name.clone(), action.clone());
            }
        }
        for group in &other.groups {
            self.group(group.name.clone(), group.actions.iter().cloned());
        }
    }

    /// What is here and isn't, or is otherwise, in `before`.
    #[doc(hidden)]
    pub fn new_since(&self, before: &ActionMap) -> ActionMap {
        let new = |now: &BTreeMap<String, Action>, before: Option<&BTreeMap<String, Action>>| {
            let new = now
                .iter()
                .filter(|(name, action)| before.and_then(|b| b.get(*name)) != Some(action));
            new.map(|(name, action)| (name.clone(), action.clone())).collect()
        };
        let mut out = ActionMap {
            bindings: new(&self.bindings, Some(&before.bindings)),
            groups: self
                .groups
                .iter()
                .filter(|g| !before.groups.contains(g))
                .cloned()
                .collect(),
            ..ActionMap::default()
        };
        for (&player, own) in &self.players {
            let own: BTreeMap<_, _> = new(own, before.players.get(&player));
            if !own.is_empty() {
                out.players.insert(player, own);
            }
        }
        out.sync();
        out
    }
}
