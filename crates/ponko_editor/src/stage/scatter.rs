//! Scatters on a stage: the engine finds the places of their pieces, and what
//! is painted since then is put into what it made.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ponko::prelude::*;

use super::Stage;
use crate::document::Id;
use crate::scatter::store;

/// A scatter that an entity shows.
struct Shown {
    file: PathBuf,
    /// What changed until then is there.
    seen: u64,
}

#[derive(Default)]
pub(super) struct Scatters {
    shown: BTreeMap<Id, Shown>,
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
