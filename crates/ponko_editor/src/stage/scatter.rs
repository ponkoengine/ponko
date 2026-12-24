//! Scatters on a stage: the engine finds the places of their pieces, and what
//! is painted since then is put into what it made.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ponko::prelude::*;
use ponko::terrain::ScatterPiece;

use super::Stage;
use crate::document::Id;
use crate::scatter::store;
use crate::tools::gizmo::Ray;

/// A scatter that an entity shows.
struct Shown {
    file: PathBuf,
    /// What changed until then is there.
    seen: u64,
}

#[derive(Default)]
pub(super) struct Scatters {
    shown: BTreeMap<Id, Shown>,
    /// What is under the pointer: where that is, how far away, and whose.
    under: Option<(Vec2, f32, Id)>,
}

impl Stage {
    /// Notes that entity `id` shows scatter file `name`.
    ///
    /// # Errors
    /// Says what is wrong with the file.
    pub(super) fn show_scatter(&mut self, id: Id, name: &str) -> Result<(), String> {
        let file = self.file_of(name).ok_or("it isn't in the assets folder")?;
        store::with(&file, |_| ())?;
        let seen = store::now();
        self.scatters.shown.insert(id, Shown { file, seen });
        Ok(())
    }

    /// How many pieces entity `id` shows.
    pub fn scatter_count(&mut self, id: Id) -> usize {
        self.game.ctx().scatter_count(Entity::from_bits(id))
    }

    /// The first scattered piece that `ray` meets, and how far away.
    pub fn scatter_hit(&mut self, ray: &Ray) -> Option<(f32, ScatterPiece)> {
        self.game.ctx().scatter_hit(ray.from, ray.dir)
    }

    /// The box around the places of all pieces of entity `id`.
    pub fn scatter_box(&mut self, id: Id) -> Option<(Vec3, Vec3)> {
        if !self.scatters.shown.contains_key(&id) {
            return None;
        }
        let all = self.game.ctx().scatter_near(Vec3::ZERO, 1e6);
        let own = all.iter().filter(|piece| piece.scatter.to_bits() == id);
        let places = own.map(|piece| (piece.transform.position - 1.0, piece.transform.position + 2.0));
        places.reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    /// Looks which scatter has a piece at point `at` of the view, for
    /// [`Self::scatter_at`].
    pub fn look_for_scatter(&mut self, at: Vec2, ray: &Ray) {
        let any = !self.scatters.shown.is_empty();
        let hit = if any { self.scatter_hit(ray) } else { None };
        self.scatters.under = hit.map(|(far, piece)| (at, far, piece.scatter.to_bits()));
    }

    /// The scatter with a piece at point `at` of the view, where the pointer
    /// is, and how far away the piece is.
    pub fn scatter_at(&self, at: Vec2) -> Option<(f32, Id)> {
        let (place, far, id) = self.scatters.under?;
        (place == at).then_some((far, id))
    }

    /// Puts what was painted since the last time into the scatters.
    pub(super) fn follow_scatters(&mut self) {
        let applied = &self.applied;
        self.scatters
            .shown
            .retain(|id, _| applied.get(id).is_some_and(|entity| entity.has("ScatterFile")));
        for (&id, shown) in &mut self.scatters.shown {
            let now = store::now();
            let Some(new) = store::changed_since(&shown.file, shown.seen) else {
                continue;
            };
            let taken = self.game.ctx().edit_scatter(Entity::from_bits(id), |map| *map = new);
            // One that isn't made yet takes it later.
            if taken.is_some() {
                shown.seen = now;
            }
            self.frames = self.frames.max(3);
        }
    }
}
