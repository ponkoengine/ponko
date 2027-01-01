//! What sound wants to know of the walls of a world: physics says it.

use glam::Vec3;
use ponko_ecs::Entity;

/// A physics world, as sound sees it. Lengths are the world's own.
pub trait Space {
    /// How long a metre is.
    const METRE: f32;
    /// Everything lies at `z` 0.
    const FLAT: bool;
    /// Goes up when something that stands still comes, goes or changes.
    fn fixed_changes(&self) -> u64;
    /// `point`, moved out of a wall it is just inside of, and the thing that
    /// moves it is inside of (a player's body, a car, a door that creaks).
    fn settle(&self, point: Vec3) -> (Vec3, Option<Entity>);
    /// Whether nothing solid is on the line; nothing is, seen from inside
    /// something solid.
    fn clear(&self, from: Vec3, to: Vec3, seen: Seen) -> bool;
    /// How far along the line the next surface is, from outside or inside.
    fn surface(&self, from: Vec3, to: Vec3, seen: Seen) -> Option<(f32, Entity)>;
    /// Whether nothing that stands still is in the box.
    fn empty(&self, min: Vec3, max: Vec3) -> bool;
    /// The solid things in the box that can move.
    fn movers(&self, min: Vec3, max: Vec3, out: &mut Vec<Mover>);
}

/// Which things count.
#[derive(Clone, Copy, Default)]
pub struct Seen {
    pub through: [Option<Entity>; 2],
    pub fixed_only: bool,
}

/// A solid thing that can move, and where it is.
#[derive(Clone, Copy, PartialEq)]
pub struct Mover {
    pub entity: Entity,
    pub min: Vec3,
    pub max: Vec3,
    /// Its place and turn.
    pub pose: [f32; 7],
}
