//! Which entities belong together as one placed prefab. A click takes the
//! whole; a double click goes inside, to its parts.

use std::collections::HashMap;

use serde_json::Value;

use crate::document::{Document, Id};

/// Each part's prefab, as of a revision of the level.
#[derive(Debug, Default)]
pub struct Prefabs {
    revision: Option<u64>,
    owners: HashMap<Id, Id>,
}

impl Prefabs {
    fn learn(&mut self, doc: &Document) {
        if self.revision == Some(doc.revision()) {
            return;
        }
        self.revision = Some(doc.revision());
        self.owners.clear();
        for &id in doc.ids() {
            if let Some(parts) = doc.component(id, "PrefabParts").and_then(Value::as_array) {
                self.owners.extend(parts.iter().filter_map(|p| Some((p.as_u64()?, id))));
            }
        }
    }

    /// `id`, or the outermost prefab it is a part of: with `inside` one that
    /// was gone into, the outermost part of that one.
    pub fn whole(&mut self, doc: &Document, id: Id, inside: Option<Id>) -> Id {
        self.learn(doc);
        let mut whole = id;
        // A damaged file could have a prefab in itself.
        for _ in 0..self.owners.len() {
            match self.owners.get(&whole) {
                Some(&owner) if Some(whole) != inside && Some(owner) != inside => whole = owner,
                _ => break,
            }
        }
        whole
    }

    /// Whether `id` is `prefab` or a part of it, however deep.
    pub fn is_in(&mut self, doc: &Document, id: Id, prefab: Id) -> bool {
        self.learn(doc);
        let mut at = id;
        for _ in 0..=self.owners.len() {
            if at == prefab {
                return true;
            }
            match self.owners.get(&at) {
                Some(&owner) => at = owner,
                None => break,
            }
        }
        false
    }

    /// The prefab `id` is a part of.
    pub fn owner(&mut self, doc: &Document, id: Id) -> Option<Id> {
        self.learn(doc);
        self.owners.get(&id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Entity;
    use serde_json::json;

    #[test]
    fn a_part_stands_for_its_prefab_until_somebody_goes_inside() {
        let mut doc = Document::new();
        let [hut, door, knob, crab] = doc.edit("Add", |tx| {
            let mut add = |components| tx.spawn(Entity::new(components), None);
            let knob = add(json!({}));
            let door = add(json!({ "PrefabInstance": { "path": "door.json" }, "PrefabParts": [knob] }));
            let hut = add(json!({ "PrefabInstance": { "path": "hut.json" }, "PrefabParts": [door] }));
            [hut, door, knob, add(json!({}))]
        });
        let mut prefabs = Prefabs::default();
        assert_eq!(prefabs.whole(&doc, knob, None), hut);
        assert_eq!(prefabs.whole(&doc, knob, Some(hut)), door);
        assert_eq!(prefabs.whole(&doc, knob, Some(door)), knob);
        assert_eq!(prefabs.whole(&doc, hut, Some(hut)), hut);
        assert_eq!(prefabs.whole(&doc, crab, Some(hut)), crab);
        assert!(prefabs.is_in(&doc, knob, hut) && !prefabs.is_in(&doc, crab, hut));
    }
}
