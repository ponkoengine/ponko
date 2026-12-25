//! Aseprite sprite atlases with variable-time animations.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn setup(ctx: &mut Ctx) {
//!     let crab = ctx.gfx.load_aseprite("crab.json", false);
//!     let first = crab.sprite(0, None).expect("a frame");
//!     ctx.world.spawn((d2::Transform::default(), first));
//! }
//! ```
//!
//! See [Sprites and animations from Aseprite](https://ponko.dev/guide/drawing.html#sprites-and-animations-from-aseprite) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! Load one with [`Graphics::try_load_aseprite`]. Composited and split-layer exports
//! use the same atlas and animation APIs.

use crate::error::OrPanic as _;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock, RwLockReadGuard};

use glam::{IVec2, Vec2};

use crate::assets::{Image, Origin};
use crate::camera::Rect;
use crate::ecs::Sprite;
use crate::error::{Error, ErrorKind};
use crate::gfx::Graphics;
use crate::hot_reload::Asset;
use crate::sheet::{Clip, SpriteSheet};
use crate::sprite_slice::SpriteSlice;
use crate::texture::Texture;

mod export;

/// One named slice key in an Aseprite canvas. A key stays active until the
/// next key of the same slice.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct AsepriteSlice {
    /// First timeline frame that uses this key (zero-based).
    pub frame: u32,
    /// Rectangle in source-canvas pixels.
    pub bounds: Rect,
    /// Nine-slice center, relative to the top-left of `bounds`.
    pub center: Option<Rect>,
    /// Pivot in pixels relative to the top-left of `bounds`.
    pub pivot: Option<IVec2>,
}

#[derive(Debug)]
struct Atlas {
    sheet: SpriteSheet,
    durations: Vec<u32>,
    layers: Vec<String>,
    clips: Vec<Clip>,
    path: String,
    slices: BTreeMap<String, Vec<AsepriteSlice>>,
}

impl Atlas {
    fn layer_index(&self, layer: Option<&str>) -> Option<usize> {
        match layer {
            None if self.layers.is_empty() => Some(0),
            Some(name) => self.layers.iter().position(|l| l == name),
            None => None,
        }
    }

    fn sprite(&self, frame: u32, layer: Option<&str>) -> Option<Sprite> {
        let count = self.durations.len();
        let frame = frame as usize;
        if frame >= count {
            return None;
        }
        let slot = self.layer_index(layer)? * count + frame;
        Some(self.sheet.sprite(slot as u32))
    }
}

/// Shared handle to an Aseprite sprite atlas and its timeline. Clones
/// see successful hot reloads of the export and its sheet.
#[derive(Clone, Debug)]
pub struct Aseprite(Arc<RwLock<Atlas>>);

impl Aseprite {
    fn atlas(&self) -> RwLockReadGuard<'_, Atlas> {
        self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Number of timeline frames, shared by all split layers.
    #[must_use]
    pub fn frame_count(&self) -> u32 {
        self.atlas().durations.len() as u32
    }

    /// Names of split layers in bottom-to-top order, or empty for a
    /// composited export.
    #[must_use]
    pub fn layers(&self) -> Vec<String> {
        self.atlas().layers.clone()
    }

    /// Authored duration of a timeline frame, in milliseconds.
    #[must_use]
    pub fn frame_duration(&self, frame: u32) -> Option<u32> {
        self.atlas().durations.get(frame as usize).copied()
    }

    /// The sprite for a zero-based frame. Use `None` for a composite
    /// export or a layer name for split exports. Missing cels within a
    /// split layer are transparent. Returns `None` for unknown frames or
    /// layers. The sprite is a snapshot: reselect it after an atlas
    /// layout change, or play it with a
    /// [`SpriteAnimator`](crate::sheet::SpriteAnimator).
    #[must_use]
    pub fn sprite(&self, frame: u32, layer: Option<&str>) -> Option<Sprite> {
        self.atlas().sprite(frame, layer)
    }

    /// The active key of a named slice at `frame`, in canvas coordinates.
    #[must_use]
    pub fn slice(&self, name: &str, frame: u32) -> Option<AsepriteSlice> {
        let atlas = self.atlas();
        atlas.durations.get(frame as usize)?;
        let keys = atlas.slices.get(name)?;
        let i = keys.partition_point(|key| key.frame <= frame);
        keys.get(i.checked_sub(1)?).copied()
    }

    /// What the slice `name` holds at `frame`, as a sprite of any size: with
    /// "9-slices" on in Aseprite's slice properties its corners keep their
    /// size, and its pivot is the sprite's. Give it a size with
    /// [`with_size`](crate::sprite_slice::SpriteSlice::with_size); it starts
    /// as big as it was drawn. `layer` as in [`sprite`](Self::sprite); `None`
    /// for an unknown slice, frame or layer.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) -> Option<()> {
    /// let tiles = ctx.gfx.load_aseprite("platforms.json", false);
    /// let (sprite, slice) = tiles.nine_slice("Stone", 0, None)?;
    /// ctx.world.spawn((
    ///     d2::Transform::at(vec2(0.0, 300.0)),
    ///     sprite,
    ///     slice.with_size(vec2(480.0, 32.0)).repeat(),
    /// ));
    /// # Some(()) }
    /// ```
    #[must_use]
    pub fn nine_slice(&self, name: &str, frame: u32, layer: Option<&str>) -> Option<(Sprite, SpriteSlice)> {
        let key = self.slice(name, frame)?;
        let mut sprite = self.sprite(frame, layer)?;
        let size = key.bounds.size();
        let canvas = sprite.region.map_or(Vec2::ZERO, |r| r.min);
        sprite.region = Some(Rect {
            min: canvas + key.bounds.min,
            max: canvas + key.bounds.max,
        });
        if let Some(pivot) = key.pivot {
            sprite.pivot = pivot.as_vec2() / size.max(Vec2::ONE);
        }
        let mut slice = SpriteSlice::new(size);
        if let Some(center) = key.center {
            let after = size - center.max;
            slice = slice.borders(center.min.x, center.min.y, after.x, after.y);
        }
        Some((sprite, slice))
    }

    /// The file it was loaded from.
    pub(crate) fn path(&self) -> String {
        self.atlas().path.clone()
    }

    /// Lets `read` see the tags, the whole timeline first.
    pub(crate) fn read_clips<R>(&self, read: impl FnOnce(&[Clip]) -> R) -> R {
        read(&self.atlas().clips)
    }

    /// As [`sprite`](Self::sprite), with an empty one for what isn't there.
    pub(crate) fn frame(&self, frame: u32, layer: Option<&str>) -> Sprite {
        let atlas = self.atlas();
        let nothing = || Sprite::new(atlas.sheet.texture).with_region(Rect::new(0.0, 0.0, 0.0, 0.0));
        atlas.sprite(frame, layer).unwrap_or_else(nothing)
    }
}

/// # Loading Aseprite files
impl Graphics {
    /// Loads an Aseprite JSON Array export and packs its PNG frames into one
    /// atlas. With `split_layers`, export using `--split-layers` and
    /// `--filename-format '{frame}:{layer}'`. Otherwise the export is
    /// treated as one composite layer. Enable `aseprite-source` to read
    /// loose `.aseprite` or `.ase` files directly in development. The same
    /// source path resolves to its sibling `.json` after cooking.
    ///
    /// # Panics
    ///
    /// If [`Self::try_load_aseprite`] returns an error. Use that call for
    /// user-supplied files or optional assets.
    #[track_caller]
    pub fn load_aseprite(&mut self, path: &str, split_layers: bool) -> Aseprite {
        self.try_load_aseprite(path, split_layers).or_panic()
    }

    /// Fallible [`Self::load_aseprite`]. The image is relative to the JSON
    /// and both files are read through the same asset sources as other
    /// assets. Each path and split mode is cached for the game's lifetime.
    /// With hot reload on, edits to the loose source or to either export
    /// file refresh the shared atlas. A failed reload keeps the last
    /// successful atlas.
    ///
    /// # Errors
    ///
    /// An asset error if the source or export is missing, malformed,
    /// unsupported, or too large for the atlas.
    pub fn try_load_aseprite(&mut self, path: &str, split_layers: bool) -> Result<Aseprite, Error> {
        let _loading = crate::slow_frames::loading("load_aseprite", path);
        let key = (path.to_owned(), split_layers);
        if let Some(asset) = self.aseprite.get(&key) {
            return Ok(asset.clone());
        }
        let atlas = self.read_aseprite(path, split_layers, None)?;
        let asset = Aseprite(Arc::new(RwLock::new(atlas)));
        self.aseprite.insert(key, asset.clone());
        Ok(asset)
    }

    pub(crate) fn reload_aseprite(&mut self, path: &str, split_layers: bool) -> Result<Option<Texture>, Error> {
        let Some(asset) = self.aseprite.get(&(path.to_owned(), split_layers)).cloned() else {
            return Ok(None);
        };
        let old = asset.atlas().sheet.texture;
        let atlas = self.read_aseprite(path, split_layers, Some(old))?;
        let texture = atlas.sheet.texture;
        *asset.0.write().unwrap_or_else(std::sync::PoisonError::into_inner) = atlas;
        Ok(Some(texture))
    }

    fn read_aseprite(&mut self, path: &str, split_layers: bool, old: Option<Texture>) -> Result<Atlas, Error> {
        let max = if self.headless {
            8192
        } else {
            self.renderer().max_texture_size()
        };
        let settings = self.image_settings(path)?;
        let (export, image, origins) = self.read_aseprite_data(path, split_layers, max)?;
        let packed = export
            .pack(&image, split_layers, max)
            .map_err(|err| err.with_path(path))?;
        let w = packed.size.x;
        let h = packed.size.y;
        let texture = match old {
            Some(was) => {
                let texture = Texture::new(was.id, w, h);
                self.put_pixels(was, texture, &packed.rgba);
                texture
            }
            None => self.create_texture(w, h, &packed.rgba),
        };
        self.dress_texture(texture, &settings);
        let kind = Asset::Aseprite(split_layers);
        self.watcher.forget_named(path, kind);
        for origin in origins {
            if let Origin::File(file) = origin {
                self.watcher.watch(path, file, kind);
            }
        }
        Ok(Atlas {
            sheet: SpriteSheet::new(texture, packed.canvas.x, packed.canvas.y),
            durations: packed.durations,
            layers: packed.layers,
            clips: packed.clips,
            path: path.to_owned(),
            slices: packed.slices,
        })
    }

    fn read_aseprite_data(
        &self,
        path: &str,
        #[cfg_attr(
            not(feature = "aseprite-source"),
            expect(unused_variables, reason = "for loose sources")
        )]
        split_layers: bool,
        #[cfg_attr(
            not(feature = "aseprite-source"),
            expect(unused_variables, reason = "for loose sources")
        )]
        max: u32,
    ) -> Result<(export::Export, Image, Vec<Origin>), Error> {
        let Some((stem, _)) = path
            .rsplit_once('.')
            .filter(|(_, ext)| ext.eq_ignore_ascii_case("aseprite") || ext.eq_ignore_ascii_case("ase"))
        else {
            return self.read_aseprite_export(path);
        };
        // A loose source file in development; anything else (a pack, a
        // cooked build) reads the export the cook wrote beside it.
        #[cfg(feature = "aseprite-source")]
        match self.asset_sources.find(path) {
            Ok(found) if matches!(found.origin, Origin::File(_)) => {
                let mut origins = vec![found.origin.clone()];
                let bytes = found.into_bytes().map_err(|error| error.with_path(path))?;
                // A tileset linked to another file reads it through the
                // asset sources, and that file is watched as well.
                let sheet = ponko_aseprite::decode_linked(path, &bytes, split_layers, max, &mut |linked| {
                    let found = self.asset_sources.find(linked).map_err(|error| error.to_string())?;
                    origins.push(found.origin.clone());
                    found.into_bytes().map_err(|error| error.with_path(linked).to_string())
                })
                .map_err(|error| Error::decode(path, error))?;
                let export =
                    ponko_base::floats::read(&sheet.export).map_err(|error| Error::decode(path, error.to_string()))?;
                let image = Image {
                    width: sheet.width,
                    height: sheet.height,
                    rgba: sheet.rgba,
                };
                return Ok((export, image, origins));
            }
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let json = format!("{stem}.json");
        self.read_aseprite_export(&json).map_err(|error| {
            if error.kind() != ErrorKind::NotFound || error.path() != Some(json.as_str()) {
                return error;
            }
            let how = if cfg!(feature = "aseprite-source") {
                "cook the assets (`ponko cook`) or keep the source file loose in `assets/`"
            } else {
                "cook the assets (`ponko cook`) or turn on ponko's `aseprite-source` feature to read it directly"
            };
            error.context(format_args!(
                "{path} is an Aseprite source and {json} isn't beside it: {how}"
            ))
        })
    }

    /// Reads a JSON Array export and its sheet.
    fn read_aseprite_export(&self, json_path: &str) -> Result<(export::Export, Image, Vec<Origin>), Error> {
        let found = self.asset_sources.find(json_path)?;
        let source = found.origin.clone();
        let input = found.into_text(json_path)?;
        let export = export::Export::parse(&input, json_path)?;
        let image_path = crate::tilemap::resolve_relative_asset(json_path, &export.meta.image);
        let found = self.asset_sources.find(&image_path)?;
        let image_source = found.origin.clone();
        let image_bytes = found.into_bytes().map_err(|err| err.with_path(&image_path))?;
        let image = self.asset_sources.image_limits().scope(&image_source, || {
            crate::assets::decode_image(&image_bytes, &image_path, &image_path)
        })?;
        Ok((export, image, vec![source, image_source]))
    }
}
