//! Has the rooms of a level be seen from outside: what stands before them
//! isn't drawn. It still keeps the light out, as in the game.

use std::sync::Arc;

use ponko::camera::RenderLayers;
use ponko::d3;
use ponko::prelude::*;

use super::Stage;
use crate::document::Id;
use crate::ids::ById;
use crate::places::Body;
use crate::rooms::{Before, Rooms};
use crate::shapes::Shape;

/// The layer of what the view leaves out.
pub const LEFT_OUT: RenderLayers = RenderLayers::layer(31);
/// The layer of what stands in for it.
const TWINS: u32 = 30;
/// What the view draws.
pub const OPEN: RenderLayers = RenderLayers::ALL.without(31);
/// What the game would draw.
pub const CLOSED: RenderLayers = RenderLayers::ALL.without(TWINS);

#[derive(Default)]
pub struct Open {
    /// `None` until they are looked for.
    rooms: Option<Rooms>,
    /// What they are of.
    stood: Vec<(Id, d3::Transform, Arc<Shape>)>,
    /// The level has a ground: its houses are looked at from outside.
    outdoors: bool,
    /// Something changed since then.
    pub stale: bool,
    before: Before,
    /// The layers that what isn't drawn was on.
    layers: ById<Option<RenderLayers>>,
    /// What is drawn of a block map in its place.
    twins: ById<Entity>,
}

impl Stage {
    /// Whether `id` isn't drawn, as it stands before a room.
    pub fn is_left_out(&self, id: Id) -> bool {
        self.open.before.things.contains(&id)
    }

    /// Leaves out what `eye` has to look through to see the rooms, but for
    /// those of `kept`; nothing without an eye. On a terrain the houses stay
    /// closed until something in a room of theirs is among `kept`. While
    /// something `moves`, the rooms are where they were.
    pub fn see_inside(&mut self, eye: Option<Vec3>, kept: &[Id], moves: bool) {
        let Some(eye) = eye else {
            (self.open.rooms, self.open.stood) = (None, Vec::new());
            self.leave_out(Before::default(), false);
            return;
        };
        let mut new = false;
        if self.open.rooms.is_none() || self.open.stale && !moves {
            self.open.stale = false;
            new = self.find_rooms();
        }
        let Some(rooms) = &self.open.rooms else { return };
        if self.open.outdoors && !kept.iter().any(|id| self.is_in_a_room(*id, rooms)) {
            self.leave_out(Before::default(), new);
            return;
        }
        let mut before = rooms.before(eye);
        before
            .things
            .retain(|id| !kept.contains(self.owners.get(id).unwrap_or(id)));
        self.leave_out(before, new);
    }

    fn is_in_a_room(&self, id: Id, rooms: &Rooms) -> bool {
        let Some(spot) = self.spots.get(&id) else { return false };
        let middle = spot.body.as_ref().filter(|body| !body.shape.is_ground());
        let middle = middle.map(|body| body.at.matrix().transform_point3(body.shape.middle()));
        let is_map = self
            .applied
            .get(&id)
            .is_some_and(|e| e.get(crate::blocks::NAME).is_some());
        !is_map
            && middle
                .or_else(|| Some(spot.solid?.position))
                .is_some_and(|at| rooms.hold(at))
    }

    fn block_map(&self, id: Id) -> Option<BlockMap> {
        crate::blocks::read(self.applied.get(&id)?.get(crate::blocks::NAME)?).ok()
    }

    /// Looks for the rooms, unless everything stands as it did.
    fn find_rooms(&mut self) -> bool {
        let maps = self
            .spots
            .iter()
            .filter_map(|(&id, spot)| Some((id, spot.solid?, self.block_map(id)?)));
        let maps: Vec<_> = maps.collect();
        let bodies = self.spots.iter().filter_map(|(&id, spot)| {
            let body = spot.body.as_ref()?;
            Some((id, body.at, body.shape.clone()))
        });
        let mut stands: Vec<_> = bodies
            .filter(|(id, ..)| maps.iter().all(|(map, ..)| map != id))
            .collect();
        stands.sort_unstable_by_key(|(id, ..)| *id);
        let stood = &self.open.stood;
        let same = stands.len() == stood.len()
            && (stands.iter().zip(stood)).all(|(a, b)| (a.0, a.1) == (b.0, b.1) && Arc::ptr_eq(&a.2, &b.2));
        if same && maps.is_empty() && self.open.rooms.as_ref().is_some_and(Rooms::is_without_blocks) {
            return false;
        }
        self.open.outdoors = stands.iter().any(|(_, _, shape)| shape.is_ground());
        let bodies = stands.iter().map(|(id, at, shape)| (*id, at, shape));
        self.open.rooms = Some(Rooms::new(bodies, &maps));
        self.open.stood = stands;
        true
    }

    /// Has everything be drawn but `before`; `new` if the maps may be others.
    fn leave_out(&mut self, before: Before, new: bool) {
        let was = std::mem::take(&mut self.open.before);
        if was != before {
            self.frames = self.frames.max(2);
        }
        let mut maps: Vec<Id> = was.cells.keys().chain(before.cells.keys()).copied().collect();
        maps.sort_unstable();
        maps.dedup();
        for id in maps {
            if new || was.cells.get(&id) != before.cells.get(&id) {
                self.cut_open(id, &before);
            } else if let (Some(twin), Some(at)) = (self.open.twins.get(&id), self.spots.get(&id).and_then(|s| s.solid))
            {
                // It may be on the move.
                self.game.ctx().world.insert(*twin, at);
            }
        }
        let out = LEFT_OUT;
        let world = &mut self.game.ctx().world;
        self.open.layers.retain(|id, was| {
            let e = Entity::from_bits(*id);
            let stays = before.things.contains(id) || before.cells.contains_key(id);
            if !stays && world.get::<RenderLayers>(e) == Some(&out) {
                match *was {
                    Some(was) => drop(world.insert(e, was)),
                    None => drop(world.remove::<RenderLayers>(e)),
                }
            }
            stays
        });
        for &id in before.things.iter().chain(before.cells.keys()) {
            let e = Entity::from_bits(id);
            let on = world.get::<RenderLayers>(e).copied();
            // One that changed was made anew.
            if on != Some(out) && world.is_alive(e) {
                self.open.layers.insert(id, on);
                world.insert(e, out);
            }
        }
        self.open.before = before;
    }

    /// Shows block map `id` without the blocks of it that are `before` a
    /// room.
    fn cut_open(&mut self, id: Id, before: &Before) {
        let at = self.spots.get(&id).and_then(|spot| spot.solid);
        let cut = before.cells.get(&id).zip(self.block_map(id)).zip(at);
        let Some(((cells, mut map), at)) = cut else {
            if let Some(twin) = self.open.twins.remove(&id) {
                self.game.ctx().world.despawn(twin);
            }
            let whole = self.game.ctx().block_map_surface(Entity::from_bits(id));
            self.stand_as(id, whole);
            return;
        };
        for &(cell, floor) in cells {
            if floor {
                map.set_floor(cell, None);
            } else {
                map.set(cell, None);
            }
        }
        let ctx = self.game.ctx();
        let twin = *self
            .open
            .twins
            .entry(id)
            .or_insert_with(|| ctx.world.spawn((at, RenderLayers::layer(TWINS))));
        ctx.world.insert(twin, at);
        ctx.world.insert(twin, map);
        let shown = ctx.block_map_surface(twin);
        self.stand_as(id, shown);
    }

    /// Has a click meet `surface` for `id`.
    fn stand_as(&mut self, id: Id, surface: Option<ponko::render::MeshData>) {
        let shape = surface.and_then(|surface| Shape::new(&surface)).map(Arc::new);
        if let Some(spot) = self.spots.get_mut(&id)
            && let Some(at) = spot.solid
        {
            spot.body = shape.map(|shape| Body::new(at, shape));
        }
    }
}
