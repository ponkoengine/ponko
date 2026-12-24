//! Terrains on a stage: the engine spawns them from their files, and what
//! the brushes change since then is put into what it spawned.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ponko::prelude::*;

use super::Stage;
use crate::document::Id;
use crate::land::store::{self, Since};
use crate::maps;
use crate::shapes::Shape;

/// A terrain that an entity shows.
struct Shown {
    file: PathBuf,
    name: String,
    /// What changed until then is there.
    seen: u64,
    /// What is drawn around it isn't as the ground is.
    reshape: bool,
}

#[derive(Default)]
pub(super) struct Lands {
    shown: BTreeMap<Id, Shown>,
}

impl Stage {
    /// The file of asset `name`, if that stays in the folder.
    pub fn file_of(&self, name: &str) -> Option<PathBuf> {
        crate::studio::inside(self.assets.as_deref()?, name)
    }

    /// Whether there is ground in terrain file `name`.
    ///
    /// # Errors
    /// Says what is wrong with it.
    pub(super) fn can_be_ground(&self, name: &str) -> Result<(), String> {
        let file = self.file_of(name).ok_or("it isn't in the assets folder")?;
        let layers = store::with(&file, |map| map.layers().to_vec())?;
        let pictures = layers
            .iter()
            .flat_map(|layer| [Some(&layer.texture), layer.normal.as_ref()]);
        for picture in pictures.flatten() {
            let asset = maps::beside(Path::new(name), picture);
            let there = self.file_of(&asset.to_string_lossy()).filter(|file| file.is_file());
            let there = there.ok_or_else(|| format!("the picture {picture:?} of a layer isn't there"))?;
            let is_png = there.extension().is_some_and(|end| end.eq_ignore_ascii_case("png"));
            if is_png {
                image::image_dimensions(&there).map_err(|e| format!("the picture {picture:?} of a layer: {e}"))?;
            }
        }
        Ok(())
    }

    /// The shape of terrain file `name`, which entity `id` shows.
    pub(super) fn ground(&mut self, id: Id, name: &str) -> Option<Arc<Shape>> {
        let file = self.file_of(name)?;
        let shown = self.lands.shown.get(&id);
        if shown.is_none_or(|shown| shown.name != name) {
            let shown = Shown {
                file: file.clone(),
                name: name.to_string(),
                seen: store::now(),
                reshape: false,
            };
            self.lands.shown.insert(id, shown);
        }
        if let Some(Some(known)) = self.shapes.get(name) {
            return Some(known.clone());
        }
        let shape = store::with(&file, |map| Shape::of_ground(map, &file)).ok().flatten();
        let shape = shape.map(Arc::new);
        self.shapes.insert(name.to_string(), shape.clone());
        shape
    }

    /// Puts what the brushes changed since the last time into the ground.
    pub(super) fn follow_lands(&mut self) {
        let mut reshaped = Vec::new();
        let applied = &self.applied;
        self.lands.shown.retain(|id, _| applied.contains_key(id));
        for (&id, shown) in &mut self.lands.shown {
            let since = store::since(&shown.file, shown.seen);
            if since == Since::Nothing {
                // Drawing around it can wait for the end of the stroke.
                if std::mem::take(&mut shown.reshape) {
                    reshaped.push((id, shown.name.clone()));
                }
                continue;
            }
            let now = store::now();
            let ctx = self.game.ctx();
            let taken = store::with(&shown.file, |new| {
                ctx.edit_terrain(Entity::from_bits(id), |map| match since {
                    Since::There(ground, weights) => map.take_from(new, ground, weights),
                    _ => map.take_from(new, new.all(), new.all_weights()),
                })
            });
            // One that isn't made yet takes it later.
            if matches!(taken, Ok(Some(()))) {
                (shown.seen, shown.reshape) = (now, true);
            }
            self.frames = self.frames.max(3);
        }
        for (_, name) in &reshaped {
            self.shapes.remove(name);
        }
        for (id, _) in reshaped {
            if let Some(spot) = self.spots.get(&id).cloned() {
                self.place(id, spot);
            }
        }
    }
}
