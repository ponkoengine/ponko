//! Tilesets shown with another picture than their own
//! ([`TilesetPictures`]): the ground of another season.

use std::sync::Arc;

use ponko_ecs::Component;
use serde::{Deserialize, Serialize};

use super::level::{Tileset, sheet_with};
use super::{AnimatedTile, TileMap};
use crate::ctx::Ctx;
use crate::error::Error;
use crate::sheet::SpriteSheet;
use crate::texture::Texture;

/// Which tilesets of the game's levels are shown with another picture than
/// the one in their file, by their names: a resource, made by
/// [`Ctx::set_tileset_picture`]. World saves have it, and a level can say it
/// among its `"resources"`:
///
/// ```json
/// "TilesetPictures": { "pictures": [{ "tileset": "ground", "picture": "art/ground_winter.png" }] }
/// ```
#[derive(ponko_macros::Describe, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TilesetPictures {
    /// One for each tileset with another picture.
    pub pictures: Vec<TilesetPicture>,
}

/// One of the [`TilesetPictures`].
#[derive(ponko_macros::Describe, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TilesetPicture {
    /// The name of the tileset in Tiled or LDtk.
    pub tileset: String,
    /// The image it is shown with: its tiles where the tileset's own has
    /// them.
    #[field(asset = "image")]
    pub picture: String,
}

impl TilesetPictures {
    /// The picture for the tileset called `tileset`, if it has another than
    /// its own.
    #[must_use]
    pub fn of(&self, tileset: &str) -> Option<&str> {
        let one = self.pictures.iter().find(|p| p.tileset == tileset)?;
        Some(&one.picture).filter(|p| !p.is_empty()).map(String::as_str)
    }
}

/// On everything of a spawned level that shows tiles: the tileset they are
/// from.
#[derive(Clone, Debug, Component)]
pub(crate) struct OfTileset(pub Arc<Dressed>);

/// A tileset and how it is shown.
#[derive(Clone, Debug)]
pub(crate) struct Dressed {
    /// Without what is said about its tiles.
    set: Tileset,
    pub sheet: SpriteSheet,
    /// The image as it is in its file: the sheet's texture may have the tiles
    /// moved together.
    pub image: Texture,
}

impl Dressed {
    /// `set` with the picture it is to be shown with now. One that can't be
    /// is told, and the tileset's own is shown.
    pub fn new(ctx: &mut Ctx, set: &Tileset) -> Result<Self, Error> {
        let set = Tileset {
            tiles: Default::default(),
            terrains: Vec::new(),
            decorations: Vec::new(),
            ..set.clone()
        };
        let wanted = ctx.world.get_resource::<TilesetPictures>();
        let wanted = wanted.and_then(|p| p.of(&set.name)).map(str::to_string);
        if let Some(picture) = wanted.filter(|p| *p != set.image) {
            match Self::with(ctx, &set, &picture) {
                Ok(dressed) => return Ok(dressed),
                Err(e) => ctx.level_classes.say_once(e.to_string()),
            }
        }
        let image = set.image.clone();
        Self::with(ctx, &set, &image)
    }

    fn with(ctx: &mut Ctx, set: &Tileset, picture: &str) -> Result<Self, Error> {
        let sheet = sheet_with(ctx, set, picture)?;
        let image = if set.margin == 0 && set.spacing == 0 {
            sheet.texture
        } else {
            ctx.gfx.try_load_texture(picture)?
        };
        Ok(Self {
            set: set.clone(),
            sheet,
            image,
        })
    }
}

/// Shows every tileset with the picture the world has for it, after that
/// changed.
pub(crate) fn follow_pictures(ctx: &mut Ctx) {
    let wanted = ctx.world.get_resource::<TilesetPictures>();
    let same = wanted.map_or(ctx.tileset_pictures.pictures.is_empty(), |p| *p == ctx.tileset_pictures);
    if same {
        return;
    }
    let wanted = wanted.cloned().unwrap_or_default();
    let shown = std::mem::replace(&mut ctx.tileset_pictures, wanted);
    // Each tileset of each level once.
    let mut dressed: Vec<(Arc<Dressed>, Arc<Dressed>)> = Vec::new();
    let mut found: Vec<Arc<Dressed>> = Vec::new();
    ctx.world
        .query::<&OfTileset>()
        .include_disabled()
        .for_each(|OfTileset(of)| {
            if shown.of(&of.set.name) != ctx.tileset_pictures.of(&of.set.name)
                && !found.iter().any(|f| Arc::ptr_eq(f, of))
            {
                found.push(of.clone());
            }
        });
    for was in found {
        match Dressed::new(ctx, &was.set) {
            Ok(now) => dressed.push((was, Arc::new(now))),
            Err(e) => ctx.level_classes.say_once(e.to_string()),
        }
    }
    ctx.world
        .query::<(
            &mut OfTileset,
            Option<&mut TileMap>,
            Option<&mut crate::ecs::Sprite>,
            Option<&mut AnimatedTile>,
        )>()
        .include_disabled()
        .for_each(|(of, map, sprite, animated)| {
            let Some((was, now)) = dressed.iter().find(|(was, _)| Arc::ptr_eq(was, &of.0)) else {
                return;
            };
            // What the game gave another picture itself keeps it.
            let to = |texture: Texture| match texture {
                t if t == was.sheet.texture => now.sheet.texture,
                t if t == was.image => now.image,
                t => t,
            };
            if let Some(map) = map {
                map.sheet.texture = to(map.sheet.texture);
            }
            if let Some(sprite) = sprite {
                sprite.texture = to(sprite.texture);
            }
            if let Some(animated) = animated {
                animated.sheet.texture = to(animated.sheet.texture);
            }
            of.0 = now.clone();
        });
}

/// The name of the tileset's own image for a tile that shows it with another
/// picture: for the memory of a level, which outlasts the season.
pub(crate) fn own_image(world: &ponko_ecs::World, e: ponko_ecs::Entity) -> Option<&str> {
    let OfTileset(of) = world.get::<OfTileset>(e)?;
    let texture = world.get::<crate::ecs::Sprite>(e)?.texture;
    (texture == of.image || texture == of.sheet.texture).then_some(&of.set.image)
}

/// # Pictures of tilesets
impl Ctx {
    /// Shows the tileset called `tileset` with the image `picture` instead of
    /// its own, in every level that is there and in those that come: the
    /// ground of another season. `None` gives it its own back.
    ///
    /// The image has its tiles where the tileset's own has them. The world
    /// remembers it ([`TilesetPictures`]): it stays through level changes and
    /// is part of world saves.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
    /// ctx.set_tileset_picture("ground", Some("art/ground_winter.png"))?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// If the image can't be loaded, or is too small for the tiles of a
    /// level that is there. Everything then stays as it was.
    pub fn set_tileset_picture(&mut self, tileset: &str, picture: Option<&str>) -> Result<(), Error> {
        if let Some(picture) = picture {
            self.gfx.try_load_texture(picture)?;
            let mut sets: Vec<Arc<Dressed>> = Vec::new();
            self.world
                .query::<&OfTileset>()
                .include_disabled()
                .for_each(|OfTileset(of)| {
                    if of.set.name == tileset && !sets.iter().any(|s| Arc::ptr_eq(s, of)) {
                        sets.push(of.clone());
                    }
                });
            for of in sets {
                sheet_with(self, &of.set, picture)?;
            }
        }
        if self.world.get_resource::<TilesetPictures>().is_none() {
            self.world.insert_resource(TilesetPictures::default());
        }
        let pictures = &mut self.world.resource_mut::<TilesetPictures>().pictures;
        pictures.retain(|p| p.tileset != tileset);
        if let Some(picture) = picture {
            pictures.push(TilesetPicture {
                tileset: tileset.to_string(),
                picture: picture.to_string(),
            });
        }
        follow_pictures(self);
        Ok(())
    }
}
