//! Two colliders and where they are to each other, for
//! `Ctx::why_no_contact`.

use ponko_world::collision::{BodyKind, CollisionGroups, CollisionLayer};

/// One of the two, as the physics world has it.
pub struct Side {
    pub kind: BodyKind,
    pub character: bool,
    pub sensor: bool,
    pub one_way: bool,
    pub ccd: bool,
    pub layer: CollisionLayer,
    pub groups: CollisionGroups,
    /// Its shape has no size, or its mesh is gone.
    pub empty: bool,
    /// Switched off: far from every collider focus.
    pub streamed_out: bool,
    /// How far it moves in one step.
    pub step: f32,
    /// How thick its collider is where it is thinnest.
    pub thickness: f32,
    /// How far its collider is from its transform.
    pub offset: f32,
}

/// The two, and where they are to each other.
pub struct Pair {
    pub sides: [Side; 2],
    /// Between the colliders; 0 when they overlap.
    pub distance: f32,
    pub touching: bool,
}
