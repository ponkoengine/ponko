//! Particles: the effects to start from, how they play in the view of a
//! level or a prefab, and the bar for that. An effect is a prefab in which
//! everything gives off particles; there is no page or format of its own.

pub mod bar;
pub mod gallery;
pub mod player;
pub mod ready;

use crate::document::{Document, Entity};
use crate::icons;

pub use player::Player;

pub const EMITTERS: [&str; 2] = ["ParticleEmitter2D", "ParticleEmitter3D"];

/// The component of `entity` that gives off particles.
pub fn emitter_of(entity: &Entity) -> Option<&'static str> {
    EMITTERS.into_iter().find(|name| entity.has(name))
}

/// Whether nothing with these components can be seen but particles.
fn only_emits<'a>(mut components: impl Iterator<Item = &'a String>) -> bool {
    components.all(|name| {
        let bones = ["EntityName", "Transform2D", "Transform3D", "Attached", "Attached3D"];
        bones.contains(&name.as_str()) || EMITTERS.contains(&name.as_str())
    })
}

/// Whether `doc` is an effect: a prefab of nothing but emitters.
pub fn is_effect(doc: &Document) -> bool {
    let entities = || doc.ids().iter().filter_map(|&id| doc.entity(id));
    doc.is_prefab()
        && entities().all(|entity| entity.prefab().is_none() && only_emits(entity.components.keys()))
        && entities().any(|entity| emitter_of(entity).is_some())
}

/// What stands for `doc` in its tab.
pub fn icon_of(doc: &Document) -> &'static str {
    if is_effect(doc) {
        icons::FIRE
    } else if doc.is_prefab() {
        icons::PACKAGE
    } else {
        icons::MAP_TRIFOLD
    }
}

/// The same of the text of a prefab's file.
pub fn is_effect_file(text: &str) -> bool {
    // Most prefabs are told apart by this alone.
    EMITTERS.iter().any(|name| text.contains(name)) && Document::parse(text).is_ok_and(|doc| is_effect(&doc))
}
