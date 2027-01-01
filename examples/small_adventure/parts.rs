//! What the level and prefab files put on things. The rules are in the other
//! files.

// ANCHOR: parts
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

/// The one the keys move. `prefabs/player.json` has it, with the engine's
/// parts beside it.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    pub pulsed: Recent,
    pub hurt: Recent,
}

#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct DoorKey {}

/// Leads to another level.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    #[field(asset = "level")]
    pub to: String,
    /// Wants the key.
    pub locked: bool,
}

/// What the player came for.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Crystal {}

/// Runs after the player and bites.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Crawler {
    #[field(range = 1..=20)]
    pub health: u32,
    /// How near the player has to come.
    #[field(unit = "m", range = 1.0..=30.0, handle = "radius")]
    pub notice: f32,
    pub hit: Recent,
}
// ANCHOR_END: parts
