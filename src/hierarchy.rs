//! The entity hierarchy: parents, ordered children, and transforms that
//! follow their parent, in 2D and 3D.
//!
//! ```
//! use ponko::prelude::*;
//!
//! let mut world = World::new();
//! let body = world.spawn((d2::Transform::at(vec2(10.0, 0.0)),));
//! let arm = world.spawn((d2::Transform::at(vec2(12.0, 0.0)),));
//! let hand = world.spawn((d2::Transform::at(vec2(14.0, 0.0)),));
//! world.set_parent(arm, body).unwrap();
//! world.set_parent(hand, arm).unwrap();
//!
//! world.get_mut::<d2::Transform>(body).unwrap().position.y = 5.0;
//! world.update_hierarchy(); // the game does this every tick
//! assert_eq!(world.get::<d2::Transform>(hand).unwrap().position, vec2(14.0, 5.0));
//! assert_eq!(world.descendants(body).collect::<Vec<_>>(), [arm, hand]);
//! assert_eq!(world.ancestors(hand).collect::<Vec<_>>(), [arm, body]);
//! assert_eq!(world.despawn_recursive(body), 3);
//! ```
//!
//! See [Hierarchy](https://ponko.dev/guide/hierarchy.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! The link from a child to its parent is its attachment:
//! [`Attached`](crate::attach::Attached) in 2D, `Attached3D` in 3D (with the
//! `3d` feature). The attachment's offset is the child's transform in its
//! parent's space, and the child's own `Transform` holds where that puts it
//! in the world. A parent keeps its children, in order, in a [`Children`]
//! component that the engine maintains.
//!
//! [`WorldHierarchy`] (in the prelude) reads and edits the tree:
//!
//! | Method | Does |
//! |---|---|
//! | [`set_parent`](WorldHierarchy::set_parent) | links a child to a parent without moving it; last among its siblings |
//! | [`remove_parent`](WorldHierarchy::remove_parent) | makes it a root where it is |
//! | [`set_child_index`](WorldHierarchy::set_child_index) | moves it among its siblings |
//! | [`parent`](WorldHierarchy::parent), [`children`](WorldHierarchy::children) | the links, children in order |
//! | [`descendants`](WorldHierarchy::descendants), [`ancestors`](WorldHierarchy::ancestors) | the subtree depth first, the chain up |
//! | [`despawn_recursive`](WorldHierarchy::despawn_recursive) | an entity and everything under it |
//! | [`set_hidden`](WorldHierarchy::set_hidden), [`set_disabled`](WorldHierarchy::set_disabled) | not drawn, or switched off altogether, with everything under it |
//! | [`update_hierarchy`](WorldHierarchy::update_hierarchy) | brings children lists and transforms up to date |
//!
//! Systems that hold the world through a query, view systems and the
//! threads of a parallel query edit it through [`Commands`](ponko_ecs::Commands) instead:
//! [`CommandsHierarchy`] (in the prelude too) records
//! [`despawn_recursive`](CommandsHierarchy::despawn_recursive) there, which
//! despawns the subtree as it is when the commands are applied.
//!
//! The game runs `update_hierarchy` at the end of every tick
//! ([`systems::follow_attachments`](crate::systems::follow_attachments)).
//! It looks only at what changed since its last run: a parent whose transform moved, an attachment added or
//! edited. A subtree whose root stayed put and whose links didn't change
//! gets no traversal and no transform writes: what remains is the scan
//! for changed attachments, which skips 64 entities at a time where
//! nothing changed, and a look at each root. Removed links leave their old parent's list directly, without a walk
//! over the tree. Attachments inserted directly (`world.insert`, a scene,
//! a prefab, C) join their parent's children list at the next update,
//! after the ones already there, in entity order.
//!
//! An entity whose parent is despawned is despawned too, with everything
//! under it, at the next update; so is a chain of links that loops.

pub use ponko_world::hierarchy::{
    Ancestors, ChildIter, Children, CommandsHierarchy, Descendants, Disabled, EntityName, Hidden, PrefabInstance,
    WorldHierarchy,
};
#[allow(unused_imports)] // some only with physics or `3d`
pub(crate) use ponko_world::hierarchy::{
    Belongings, Blended, Drawn, DrawnPoses, Links, Mode, SERIAL_BUDGET_NS, draw_children_at, hangs_off,
    keep_in_snapshots, list_in_order, prune, settle, update,
};
#[cfg(feature = "3d")]
#[allow(unused_imports)]
pub(crate) use ponko_world::hierarchy::{carry_children, shift_drawn};

#[cfg(test)]
mod switch_test;
