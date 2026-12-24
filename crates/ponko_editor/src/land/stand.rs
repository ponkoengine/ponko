//! What stands on the ground goes up and down with it: houses, trees,
//! lamps. In the middle of a stroke too, so nobody has to guess where they
//! will be.

use std::collections::BTreeMap;

use ponko::prelude::*;

use super::brush::Stroke;
use crate::document::{Document, Id};
use crate::tools::View;
use crate::{placing, transform};

/// The key by which what is moved joins the stroke's step.
const FOLLOWS: u64 = 0x6C61_6E64_0000_0002;
/// More than so many follow at the end of the stroke only.
const LIVE: usize = 400;

/// Something in the reach of the brush.
struct Thing {
    /// How high it was, and the ground there.
    height: f32,
    ground: f32,
    /// How far it went up so far.
    by: f32,
}

#[derive(Default)]
pub struct Standing {
    /// Everything with a place, until the brush comes near.
    all: BTreeMap<Id, Vec3>,
    /// What stands, of what it came near to.
    things: BTreeMap<Id, Thing>,
    moved: bool,
}

impl Standing {
    /// What could stand on the ground of a level when a stroke begins.
    pub fn new(doc: &Document) -> Self {
        let place = |id: Id| {
            let other = doc.component(id, "TerrainFile").is_some();
            let at = (!other).then(|| transform::world_3d(doc, id))??;
            Some((id, at.position))
        };
        Self {
            all: doc.ids().iter().filter_map(|&id| place(id)).collect(),
            ..Self::default()
        }
    }

    /// Whether `id` stands on the ground, not over it or as a part of
    /// something that does.
    fn stands(view: &View, id: Id, at: Vec3, ground: f32) -> bool {
        let room = 0.35;
        match placing::corners(view, id) {
            Some(corners) => {
                let low = corners.iter().map(|c| c.y).fold(f32::INFINITY, f32::min);
                let high = corners.iter().map(|c| c.y).fold(f32::NEG_INFINITY, f32::max);
                let sunk = (high - low) * 0.5;
                (at.y + low - room..=at.y + low + sunk.max(room)).contains(&ground) || (at.y - ground).abs() < room
            }
            None => (at.y - ground).abs() < room,
        }
    }

    /// Has what is within `reach` metres of `middle` follow the ground as
    /// `stroke` changed it.
    pub fn follow(&mut self, view: &mut View, stroke: &mut Stroke, middle: Vec3, reach: f32) {
        let near: Vec<(Id, Vec3)> = self
            .all
            .iter()
            .filter(|(_, at)| (**at - middle).with_y(0.0).length() <= reach)
            .map(|(id, at)| (*id, *at))
            .collect();
        for (id, at) in near {
            self.all.remove(&id);
            let Some(ground) = stroke.height_before(at) else {
                continue;
            };
            // What hangs off something that stands goes with that.
            let mut up = view.doc.entity(id).and_then(|e| e.parent());
            let mut carried = false;
            while let Some(parent) = up {
                carried |= self.things.contains_key(&parent)
                    || self.all.contains_key(&parent) && {
                        let at = self.all[&parent];
                        let ground = stroke.height_before(at);
                        ground.is_some_and(|ground| Self::stands(view, parent, at, ground))
                    };
                up = view.doc.entity(parent).and_then(|e| e.parent());
            }
            if !carried && Self::stands(view, id, at, ground) {
                let height = at.y;
                self.things.insert(
                    id,
                    Thing {
                        height,
                        ground,
                        by: 0.0,
                    },
                );
            }
        }
        if self.things.len() <= LIVE {
            self.apply(view.doc, stroke, 0.004);
        }
    }

    fn apply(&mut self, doc: &mut Document, stroke: &Stroke, least: f32) {
        let mut go = Vec::new();
        for (&id, thing) in &mut self.things {
            let Some(at) = transform::world_3d(doc, id) else {
                continue;
            };
            let Some(now) = stroke.field.height(at.position) else {
                continue;
            };
            let by = now - thing.ground;
            if (by - thing.by).abs() > least {
                thing.by = by;
                go.push((
                    id,
                    d3::Transform {
                        position: at.position.with_y(thing.height + by),
                        ..at
                    },
                ));
            }
        }
        if go.is_empty() {
            return;
        }
        self.moved = true;
        doc.edit_merged(stroke.label(), FOLLOWS, |tx| {
            for (id, at) in go {
                transform::place_3d(tx, id, &at);
            }
        });
    }

    /// Puts everything where the ground is at the end of `stroke`; the key
    /// of the step it is in, if anything moved.
    pub fn end(&mut self, doc: &mut Document, stroke: &Stroke) -> Option<u64> {
        self.apply(doc, stroke, 1e-5);
        self.moved.then_some(FOLLOWS)
    }

    /// Puts everything back.
    pub fn cancel(self, doc: &mut Document) {
        if self.moved {
            doc.take_back(FOLLOWS);
        }
    }
}
