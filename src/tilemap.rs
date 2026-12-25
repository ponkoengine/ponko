//! Tilemaps: grids of tiles from a [`SpriteSheet`], drawn only where the
//! camera looks.
//!
//! See [Tiles](https://ponko.dev/guide/tiles.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `tiles.md`. Game: Ember Hop's Tiled levels,
//! autotiled ground and tile colliders, packaged and played by the list of checks (recorded on
//! macOS). Tests: `tests/tilemaps.rs`, `tests/tiles.rs`, `tests/tilemap_physics.rs`. Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics: the
//! packaged games run in a window on Linux (software Vulkan under Xvfb), macOS and Windows (DirectX
//! 12, WARP when there is no GPU); Coin Dash also runs in headless Chromium and WebKit on WebGL2.
//! Missing: a run on Linux and Windows recorded under `check-results/` for this release (#500,
//! #528); the level is tested until it lands (#474).
//!
//! - [`TileMap`]: one layer of tiles, with [animated tiles](TileMap::animate),
//!   flipped tiles and [parallax](TileMap::parallax).
//! - [`TileShape`]: isometric and hexagonal maps, and which cells are next to
//!   each other in them.
//! - [`AutoTile`]: picks each tile's frame from its neighbours (4- or
//!   8-neighbour bitmasks), for maps built in code.
//! - [`TileMap::solid_rects`] and (feature `physics`) `TileMap::colliders`:
//!   collision from tiles, merged into few rectangles.
//! - [`Level`]: levels made in [Tiled](https://www.mapeditor.org/) (`.tmx`,
//!   `.tmj`) and [LDtk](https://ldtk.io/) (`.ldtk`), spawned with
//!   [`Ctx::spawn_level`](crate::ctx::Ctx::spawn_level): every layer, tileset,
//!   object and custom property, reloaded when the file changes.

#![deny(missing_docs)]

mod autotile;
pub(crate) mod classes;
mod colliders;
mod decoration;
mod grid;
mod ldtk;
mod level;
mod pictures;
mod placed;
#[cfg(feature = "physics")]
mod shapes;
mod terrain;
mod tiled;
mod xml;

pub use autotile::{AutoTile, Neighbours};
pub use classes::{ClassObject, LevelEntity};
pub use decoration::{Decoration, Near, Shown};
pub use grid::TileShape;
pub use ldtk::{LdtkLayout, LdtkLevel, LdtkWorld};
pub(crate) use level::resolve as resolve_relative_asset;
pub(crate) use level::{FromLevel, ReadFile, TilePacking, repack, sheet_of};
pub use level::{
    Layer, LayerKind, Level, LevelLayer, LevelObject, LevelOptions, LevelRoot, ObjectPicture, ObjectShape, PlacedTile,
    Properties, TileInfo, TileLayer, Tileset,
};
pub use pictures::{TilesetPicture, TilesetPictures};
pub(crate) use pictures::{follow_pictures, own_image};
pub(crate) use placed::{ChangedTiles, PlacedMaps, changed_map_tiles, expect_map_tiles, follow_maps, forget_maps};
pub use placed::{LevelTile, TileMapFile};
pub use terrain::{Terrain, TerrainCell, TerrainChange, TerrainKind, TerrainMarks, TerrainSet};
pub use tiled::tiled_json;

use std::cell::RefCell;

use glam::{I64Vec2, IVec2, UVec2, Vec2};

use crate::camera::Rect;
use crate::color::Color;
use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::render::batch::{DrawList, SpriteInstance, uv_region};
use crate::sheet::SpriteSheet;
use crate::texture::{Texture, inside};
use crate::time::RealTime;
use ponko_ecs::{Component, Entity};

/// The order a [`TileMap`] draws its tiles in ([`TileMap::order`]): the later
/// ones cover the earlier ones. As Tiled's "Tile Render Order".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TileOrder {
    /// Row by row from the top, each from the left.
    #[default]
    RightDown,
    /// Row by row from the bottom, each from the left.
    RightUp,
    /// Row by row from the top, each from the right.
    LeftDown,
    /// Row by row from the bottom, each from the right.
    LeftUp,
}

impl TileOrder {
    /// Whether rows are drawn from the right, and from the bottom up.
    fn reversed(self) -> (bool, bool) {
        (
            matches!(self, Self::LeftDown | Self::LeftUp),
            matches!(self, Self::RightUp | Self::LeftUp),
        )
    }
}

/// A grid of tiles, each a frame of `sheet` or empty. Put it on an entity
/// with a [`d2::Transform`](crate::d2::Transform): its position is the map's top-left corner (the
/// rotation and scale are ignored). The built-in [`draw_tilemaps`](crate::systems::draw_tilemaps) system
/// draws the tiles the camera can see, so maps can be huge.
///
/// ```
/// # use ponko::prelude::*;
/// # fn setup(ctx: &mut Ctx, tiles: SpriteSheet) {
/// let mut map = ponko::tilemap::TileMap::new(tiles, 200, 100); // 200 × 100 tiles, all empty
/// for x in 0..200 {
///     map.set(x, 99, Some(0)); // a floor of tile 0
/// }
/// ctx.world.spawn((ponko::d2::Transform::at(vec2(0.0, 0.0)), map));
/// # }
/// ```
///
/// Layers are separate maps: give each its own entity and `z`. A map from a
/// level editor comes from [`Ctx::spawn_level`](crate::ctx::Ctx::spawn_level).
#[derive(Debug, Clone, PartialEq, Component)]
#[non_exhaustive]
pub struct TileMap {
    /// The tiles' images: tile `n` is frame `n` of this sheet.
    pub sheet: SpriteSheet,
    /// Map size in tiles.
    pub size: UVec2,
    /// Size of one cell in world units. Default: the sheet's frame size.
    pub tile_size: Vec2,
    /// How the cells lie: in rows and columns (the default), as diamonds or
    /// as hexagons. Set with [`with_shape`](Self::with_shape).
    pub shape: TileShape,
    /// Where a tile's image is drawn, in world units from the top-left corner
    /// of its cell. `None` (the default): it fills the cell. For images that
    /// are bigger than a cell, a tree or a door on a small grid:
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(map: &mut ponko::tilemap::TileMap) {
    /// // 16 x 32 pictures on a 16 x 16 grid, standing on the cell's bottom edge.
    /// map.tile_size = vec2(16.0, 16.0);
    /// map.image_rect = Some(Rect::new(0.0, -16.0, 16.0, 32.0));
    /// # }
    /// ```
    ///
    /// Tiles are drawn row by row, so a tile covers what the rows above it
    /// show. One turned by [`FLIP_DIAGONAL`](Self::FLIP_DIAGONAL) keeps the
    /// image's bottom-left corner, as in Tiled.
    pub image_rect: Option<Rect>,
    /// Which tile covers which, where pictures bigger than a cell overlap:
    /// the order they are drawn in. Default row by row from the top, each
    /// from the left. Isometric and hexagonal maps are always drawn from the
    /// top of the screen down.
    pub order: TileOrder,
    /// Draw order. Default `0`: maps are drawn before sprites, so sprites
    /// with the same `z` are on top. (Keeping every `z` equal also keeps
    /// drawing on its fast path, with no sorting.)
    pub z: f32,
    /// Tint for every tile. Default white.
    pub color: Color,
    /// Frame index per tile, row by row; [`TileMap::EMPTY`] draws nothing.
    ///
    /// `u16` where [`SpriteSheet::frame`] takes a `u32`: on purpose. A map
    /// stores one index per tile, so `u16` halves its memory (a 4096 × 4096
    /// map is 32 MiB instead of 64 MiB), and a tile sheet never needs more
    /// than 65 535 frames. Pass a tile to the sheet with `u32::from(tile)`.
    pub tiles: Vec<u16>,
    /// How far the map moves with the camera: `(1, 1)` (the default) moves
    /// with the world, `(0.5, 0.5)` moves half as far (a far background),
    /// `(0, 0)` stays on the screen. Lines up with the world where the
    /// camera's center is at [`parallax_origin`](Self::parallax_origin).
    pub parallax: Vec2,
    /// Where a parallax map is drawn at its place: when the camera's center
    /// is here. Default `(0, 0)`.
    pub parallax_origin: Vec2,
    /// Draws the map again and again to the left and right, as far as the
    /// camera sees: a sky or hills as wide as the level. Default `false`.
    /// Only what is drawn repeats: [`get`](Self::get) and colliders know the
    /// map once. For square cells only.
    pub repeat_x: bool,
    /// The same up and down.
    pub repeat_y: bool,
    /// Animated tiles: wherever a map holds an animation's
    /// [`tile`](TileAnimation::tile), its frames play instead. Set with
    /// [`animate`](Self::animate).
    pub animations: Vec<TileAnimation>,
    /// Empty (no flipped tiles), or one byte per tile, row by row, of
    /// [`FLIP_X`](Self::FLIP_X), [`FLIP_Y`](Self::FLIP_Y) and
    /// [`FLIP_DIAGONAL`](Self::FLIP_DIAGONAL). Set with
    /// [`set_flipped`](Self::set_flipped).
    pub flips: Vec<u8>,
}

/// One animated tile of a [`TileMap`]: wherever the map holds `tile`, the
/// frames play in a loop, each for its time in seconds. The clock is the
/// game's ([`Time::elapsed`](crate::time::Time::elapsed)), so every copy of
/// the tile is in step.
#[derive(Debug, Clone, PartialEq)]
pub struct TileAnimation {
    /// The tile value the map holds.
    pub tile: u16,
    /// The frames to show and how long each stays, in seconds.
    pub frames: Vec<(u16, f32)>,
}

impl TileAnimation {
    /// The frame showing `seconds` into the animation.
    ///
    /// ```
    /// let water = ponko::tilemap::TileAnimation { tile: 4, frames: vec![(4, 0.5), (5, 0.25)] };
    /// assert_eq!(water.frame_at(0.6), 5);
    /// assert_eq!(water.frame_at(0.8), 4); // loops after 0.75 s
    /// ```
    #[must_use]
    pub fn frame_at(&self, seconds: f64) -> u16 {
        let total: f64 = self.frames.iter().map(|&(_, d)| f64::from(d.max(0.0))).sum();
        let Some(&(first, _)) = self.frames.first() else {
            return self.tile;
        };
        if total <= 0.0 || !seconds.is_finite() {
            return first;
        }
        let mut t = seconds.rem_euclid(total);
        for &(frame, d) in &self.frames {
            let d = f64::from(d.max(0.0));
            if t < d {
                return frame;
            }
            t -= d;
        }
        first
    }
}

/// On an object of a level that shows an animated tile: its
/// [`Sprite`](crate::d2::Sprite) plays the tile's animation, in step with the
/// same tile on the level's tile layers. Take it off to stop the animation.
#[derive(Debug, Clone, PartialEq, Component)]
#[non_exhaustive]
pub struct AnimatedTile {
    /// The tileset's image.
    pub sheet: SpriteSheet,
    /// The tile and its frames.
    pub animation: TileAnimation,
}

impl AnimatedTile {
    /// The sprite of its entity plays `animation` with the frames of `sheet`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::tilemap::{AnimatedTile, TileAnimation};
    /// # fn f(ctx: &mut Ctx, tiles: Texture) {
    /// let sheet = SpriteSheet::new(tiles, 16, 16);
    /// let torch = TileAnimation { tile: 8, frames: vec![(8, 0.1), (9, 0.1), (10, 0.2)] };
    /// ctx.world.spawn((
    ///     d2::Transform::at(vec2(40.0, 40.0)),
    ///     sheet.sprite(8),
    ///     AnimatedTile::new(sheet, torch),
    /// ));
    /// # }
    /// ```
    #[must_use]
    pub const fn new(sheet: SpriteSheet, animation: TileAnimation) -> Self {
        Self { sheet, animation }
    }
}

/// On an entity with a [`Sprite`](crate::d2::Sprite): the sprite follows only
/// part of the camera's movement, as a map with [`TileMap::parallax`] does.
/// Levels put it on the tiles placed on an object layer with parallax. Only
/// the picture moves; the entity stays where it is.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, cloud: Texture) {
/// use ponko::tilemap::Parallax;
/// let far = Parallax { factor: vec2(0.3, 1.0), origin: Vec2::ZERO };
/// ctx.world.spawn((d2::Transform::at(vec2(80.0, 40.0)), d2::Sprite::new(cloud), far));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default, deny_unknown_fields)]
#[repr(C)] // shared with C/C++ (`PonkoParallax`)
pub struct Parallax {
    /// How much of the camera's movement it follows: `(1, 1)` moves with the
    /// world, `(0, 0)` stays on the screen.
    pub factor: Vec2,
    /// The camera center at which it is drawn at its own position.
    pub origin: Vec2,
}

impl Default for Parallax {
    /// Moves with the world.
    fn default() -> Self {
        Self {
            factor: Vec2::ONE,
            origin: Vec2::ZERO,
        }
    }
}

impl Parallax {
    /// How far from its position it is drawn for a camera centered at
    /// `camera_center`.
    pub(crate) fn shift(&self, camera_center: Vec2) -> Vec2 {
        (camera_center - self.origin) * (Vec2::ONE - self.factor)
    }
}

/// Shows the current frame of every [`AnimatedTile`].
pub(crate) fn animate_tile_objects(ctx: &mut Ctx) {
    let (time, real) = (ctx.time.game_time(), ctx.time.elapsed());
    ctx.world
        .query::<(&AnimatedTile, &mut crate::ecs::Sprite, Option<&RealTime>)>()
        .for_each(|(tile, sprite, always)| {
            let time = if always.is_some() { real } else { time };
            let frame = tile.sheet.frame(u32::from(tile.animation.frame_at(time)));
            if sprite.region != Some(frame) {
                sprite.region = Some(frame);
            }
        });
}

impl TileMap {
    /// The tile value for "nothing here".
    pub const EMPTY: u16 = u16::MAX;

    /// An empty `width` × `height` map using `sheet`'s frames as tiles.
    #[must_use]
    pub fn new(sheet: SpriteSheet, width: u32, height: u32) -> Self {
        Self {
            sheet,
            size: UVec2::new(width, height),
            tile_size: sheet.frame_size,
            shape: TileShape::Square,
            image_rect: None,
            order: TileOrder::RightDown,
            z: 0.0,
            color: Color::WHITE,
            tiles: vec![Self::EMPTY; width as usize * height as usize],
            parallax: Vec2::ONE,
            parallax_origin: Vec2::ZERO,
            repeat_x: false,
            repeat_y: false,
            animations: Vec::new(),
            flips: Vec::new(),
        }
    }

    /// The same map with cells of another shape. Their size is
    /// [`tile_size`](Self::tile_size): that of the box around one.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(tiles: SpriteSheet) {
    /// use ponko::tilemap::{TileMap, TileShape};
    /// // Pictures 64 x 96 large, on diamonds of 64 x 32.
    /// let mut island = TileMap::new(tiles, 20, 20).with_shape(TileShape::Isometric);
    /// island.tile_size = vec2(64.0, 32.0);
    /// island.image_rect = Some(Rect::new(0.0, -64.0, 64.0, 96.0));
    /// # }
    /// ```
    #[must_use]
    pub const fn with_shape(mut self, shape: TileShape) -> Self {
        self.shape = shape;
        self
    }

    /// Mirror the tile left to right ([`flips`](Self::flips)).
    pub const FLIP_X: u8 = 1;
    /// Mirror the tile top to bottom.
    pub const FLIP_Y: u8 = 2;
    /// Swap the tile's x and y axes (Tiled's diagonal flip), before the
    /// other two: with `FLIP_X` it turns the tile a quarter clockwise. For
    /// other shapes than hexagons only: there this bit is
    /// [`TURN_60`](Self::TURN_60).
    pub const FLIP_DIAGONAL: u8 = 4;
    /// Turn a hexagonal tile by 60° clockwise around its middle, after it is
    /// mirrored.
    pub const TURN_60: u8 = 4;
    /// Turn a hexagonal tile by 120°, and by 180° together with
    /// [`TURN_60`](Self::TURN_60).
    pub const TURN_120: u8 = 8;
    /// All of these.
    pub(crate) const FLIPS: u8 = 15;

    /// Sets tile `(x, y)` like [`set`](Self::set), flipped by `flip`
    /// ([`FLIP_X`](Self::FLIP_X) | [`FLIP_Y`](Self::FLIP_Y) |
    /// [`FLIP_DIAGONAL`](Self::FLIP_DIAGONAL), `0` for none). Out-of-bounds
    /// positions are ignored.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(map: &mut ponko::tilemap::TileMap) {
    /// use ponko::tilemap::TileMap;
    /// map.set_flipped(2, 3, Some(5), TileMap::FLIP_X); // tile 5, mirrored
    /// assert_eq!(map.flip(2, 3), TileMap::FLIP_X);
    /// # }
    /// ```
    pub fn set_flipped(&mut self, x: u32, y: u32, frame: Option<u16>, flip: u8) {
        if x >= self.size.x || y >= self.size.y {
            return;
        }
        let i = (y * self.size.x + x) as usize;
        self.tiles[i] = frame.unwrap_or(Self::EMPTY);
        if flip != 0 && self.flips.len() != self.tiles.len() {
            self.flips = vec![0; self.tiles.len()];
        }
        if let Some(f) = self.flips.get_mut(i) {
            *f = flip & Self::FLIPS;
        }
    }

    /// How tile `(x, y)` is flipped (`0` if not, or out of bounds).
    #[must_use]
    pub fn flip(&self, x: u32, y: u32) -> u8 {
        if x >= self.size.x || y >= self.size.y {
            return 0;
        }
        self.flips.get((y * self.size.x + x) as usize).copied().unwrap_or(0)
    }

    /// Animates `tile`: wherever the map holds it, `frames` play in a loop,
    /// each `(frame, seconds)`. Replaces the tile's earlier animation; no
    /// frames removes it. Drawing stays as cheap as for still tiles.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(map: &mut ponko::tilemap::TileMap) {
    /// const WATER: u16 = 8;
    /// map.animate(WATER, &[(8, 0.2), (9, 0.2), (10, 0.2)]); // every water tile ripples
    /// # }
    /// ```
    pub fn animate(&mut self, tile: u16, frames: &[(u16, f32)]) {
        self.animations.retain(|a| a.tile != tile);
        if !frames.is_empty() {
            self.animations.push(TileAnimation {
                tile,
                frames: frames.to_vec(),
            });
        }
    }

    /// The map's top-left corner as drawn when its entity is at `position`
    /// and the camera's center at `camera_center`: `position` itself unless
    /// the map has [parallax](Self::parallax).
    #[must_use]
    pub fn drawn_origin(&self, position: Vec2, camera_center: Vec2) -> Vec2 {
        let parallax = Parallax {
            factor: self.parallax,
            origin: self.parallax_origin,
        };
        position + parallax.shift(camera_center)
    }

    /// Where the image of a tile flipped by `flip` is, from its cell's
    /// top-left corner.
    fn image_place(&self, flip: u8) -> Rect {
        match self.image_rect {
            Some(rect) if self.turns_by_60() => rect,
            Some(rect) => turned(rect, flip),
            None => Rect {
                min: Vec2::ZERO,
                max: self.tile_size,
            },
        }
    }

    /// Whether its tiles are turned by 60° and not by a quarter.
    const fn turns_by_60(&self) -> bool {
        matches!(self.shape, TileShape::Hexagon { .. })
    }

    /// Everywhere that images of tiles reach, from their cell's corner.
    fn reach(&self) -> Rect {
        let mut reach = self.image_place(0);
        if self.flips.is_empty() {
            return reach;
        }
        let turned = if self.turns_by_60() {
            let half = Vec2::splat(reach.size().length() * 0.5);
            let middle = reach.center();
            Rect {
                min: middle - half,
                max: middle + half,
            }
        } else {
            self.image_place(Self::FLIP_DIAGONAL)
        };
        reach.min = reach.min.min(turned.min);
        reach.max = reach.max.max(turned.max);
        reach
    }

    /// The cells whose images reach into `view` when the map's top-left
    /// corner is at `origin`: the first and one past the last. Counted on
    /// through its copies where the map repeats.
    fn cells_in(&self, view: Rect, origin: Vec2) -> (Vec2, Vec2) {
        let reach = self.reach();
        // How far images stick out of their cells.
        let (before, after) = (-reach.min, reach.max - self.tile_size);
        let mut lo = ((view.min - origin - after) / self.tile_size).floor();
        let mut hi = ((view.max - origin + before) / self.tile_size).ceil();
        if !self.repeat_x {
            (lo.x, hi.x) = (lo.x.max(0.0), hi.x.min(self.size.x as f32));
        }
        if !self.repeat_y {
            (lo.y, hi.y) = (lo.y.max(0.0), hi.y.min(self.size.y as f32));
        }
        (lo, hi)
    }

    /// Sets tile `(x, y)` to frame `frame`, not flipped, or empties it with
    /// `None`. Out-of-bounds positions are ignored.
    /// [`set_flipped`](Self::set_flipped) places a mirrored or turned tile;
    /// to keep how the cell is flipped, pass it [`flip`](Self::flip).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(map: &mut ponko::tilemap::TileMap) {
    /// map.set(3, 4, Some(7));
    /// map.set(3, 5, None);
    /// # }
    /// ```
    pub fn set(&mut self, x: u32, y: u32, frame: Option<u16>) {
        self.set_flipped(x, y, frame, 0);
    }

    /// The frame at tile `(x, y)`, or `None` if empty or out of bounds.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(map: &ponko::tilemap::TileMap) {
    /// let solid = map.get(10, 2).is_some();
    /// # }
    /// ```
    #[must_use]
    pub fn get(&self, x: u32, y: u32) -> Option<u16> {
        if x >= self.size.x || y >= self.size.y {
            return None;
        }
        let t = self.tiles[(y * self.size.x + x) as usize];
        (t != Self::EMPTY).then_some(t)
    }

    /// The tile containing world point `world`, for a map whose top-left is
    /// at `origin`; `None` outside the map.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn paint(ctx: &mut Ctx, map: &mut ponko::tilemap::TileMap) {
    /// if let Some(tile) = map.tile_at(Vec2::ZERO, ctx.mouse_world()) {
    ///     map.set(tile.x, tile.y, Some(1));
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn tile_at(&self, origin: Vec2, world: Vec2) -> Option<UVec2> {
        if !self.shape.is_square() {
            return self.inside(self.shape.cell_at(world - origin, self.tile_size));
        }
        let t = ((world - origin) / self.tile_size).floor();
        (t.x >= 0.0 && t.y >= 0.0 && t.x < self.size.x as f32 && t.y < self.size.y as f32)
            .then(|| UVec2::new(t.x as u32, t.y as u32))
    }

    /// `cell` if the map has it.
    fn inside(&self, cell: IVec2) -> Option<UVec2> {
        let at = cell.as_uvec2();
        (cell.min_element() >= 0 && at.cmplt(self.size).all()).then_some(at)
    }

    /// The middle of tile `cell` in the world, for a map whose top-left is at
    /// `origin`: where a unit on it stands.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(map: &ponko::tilemap::TileMap) {
    /// let home = map.tile_center(Vec2::ZERO, uvec2(3, 4));
    /// assert_eq!(map.tile_at(Vec2::ZERO, home), Some(uvec2(3, 4)));
    /// # }
    /// ```
    #[must_use]
    pub fn tile_center(&self, origin: Vec2, cell: UVec2) -> Vec2 {
        origin + self.shape.center(cell.as_ivec2(), self.tile_size)
    }

    /// The tiles that share a side with `cell`: 4, or 6 on hexagons, and fewer
    /// at the edge of the map.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(map: &ponko::tilemap::TileMap, unit: UVec2) {
    /// // Tile 3 is water.
    /// let shore = map.neighbours(unit).any(|cell| map.get(cell.x, cell.y) == Some(3));
    /// # }
    /// ```
    pub fn neighbours(&self, cell: UVec2) -> impl Iterator<Item = UVec2> {
        let near = self.shape.neighbours(cell.as_ivec2());
        near.filter_map(|cell| self.inside(cell))
    }

    /// The tiles at most `steps` away from `cell`, over the sides, `cell`
    /// itself included: how far a spell reaches.
    /// [`TileShape::distance`] counts the steps between two.
    pub fn cells_within(&self, cell: UVec2, steps: u32) -> impl Iterator<Item = UVec2> {
        // Past the map's size there is nothing more.
        let most = self.size.x.saturating_add(self.size.y).saturating_mul(2);
        let near = self.shape.cells_within(cell.as_ivec2(), steps.min(most));
        near.filter_map(|cell| self.inside(cell))
    }

    /// The box around all its cells, from its place: what to
    /// [limit](crate::d2::FollowCamera::bounds) a camera to. An isometric map
    /// reaches out to the left of its place.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        self.shape.bounds(self.size, self.tile_size)
    }
}

/// The image of `was` has `now`'s size: a map that is one tile showing all of
/// it (a level's image layer) shows all of it again, at its new size.
pub(crate) fn image_resized(world: &mut ponko_ecs::World, was: Texture, now: Texture) {
    world.query::<&mut TileMap>().for_each(|map| {
        if map.sheet.texture == was && map.sheet.len == 1 && map.sheet.frame_size == was.size() {
            map.sheet = SpriteSheet::new(now, now.width(), now.height());
            map.tile_size *= now.size() / was.size();
        }
    });
}

/// The system behind [`systems::draw_tilemaps`](crate::systems::draw_tilemaps); it keeps
/// this path for its name (`ponko::tilemap::draw_tilemaps`).
pub(crate) fn draw_tilemaps(ctx: &mut Ctx) {
    ctx.follow_masks();
    let list = &mut ctx.gfx.draw_list;
    let levels = ctx.world.query_ref::<&LevelRoot>();
    levels.for_each(|level| list.sort_y_now(&level.by_y));
    // Every camera gets the tiles it sees, at the place parallax gives
    // them for it.
    let mut index = 0;
    while let Some((views, camera)) = ctx.view2d(index) {
        index += 1;
        if camera.layers.intersects(crate::camera::RenderLayers::DEFAULT) {
            ctx.gfx.draw_list.set_views(views);
            draw_tilemaps_in(ctx, camera.visible_rect());
        }
    }
    ctx.gfx.draw_list.set_mask(0);
    ctx.gfx.draw_list.set_views(crate::render::batch::ALL_VIEWS);
}

/// Draws the tiles inside `view`, what a camera sees.
fn draw_tilemaps_in(ctx: &mut Ctx, view: Rect) {
    let center = (view.min + view.max) * 0.5;
    let time = ctx.time.game_time();
    let (list, resized) = (&mut ctx.gfx.draw_list, &ctx.gfx.resized);
    list.start_tags();
    ctx.world
        .query::<(Entity, &Transform2D, &TileMap, Option<&crate::sprite_mask::Masked>)>()
        .filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>()
        .for_each(|(e, t, map, masked)| {
            list.tag(e);
            let by_y = list.sorts_y(map.z);
            list.set_mask(masked.map_or(0, |m| m.chain));
            let origin = if map.parallax == Vec2::ONE {
                t.position
            } else {
                map.drawn_origin(t.position, center)
            };
            if !map.shape.is_square() {
                FRAME_OF.with_borrow_mut(|frame_of| {
                    animation_frames(map, time, frame_of);
                    draw_lines(list, resized.get(map.sheet.texture), map, view, origin, frame_of);
                });
                return;
            }
            let ts = map.tile_size;
            let size = map.size.as_vec2();
            let (lo, hi) = map.cells_in(view, origin);
            if lo.x >= hi.x || lo.y >= hi.y || size.min_element() == 0.0 {
                return;
            }
            // A copy smaller than a pixel, over a whole screen, is no picture.
            let repeats = map.repeat_x || map.repeat_y;
            let few = (hi - lo).element_product() <= MOST_REPEATED;
            if repeats && !few {
                return;
            }
            // Which copies of the map are in view: just the map itself, unless
            // it repeats.
            let (first, last) = ((lo / size).floor().as_i64vec2(), (hi / size).ceil().as_i64vec2());
            let tex = map.sheet.texture;
            let now = resized.get(tex);
            let tex_size = now.unwrap_or(tex).size().max(Vec2::ONE);
            // A tile an image that got smaller no longer has isn't drawn.
            let gone = |frame: Rect| now.is_some_and(|now| !inside(frame, now).size().cmpgt(Vec2::ZERO).all());
            let color = map.color.to_rgba8();
            let uv_size = (map.sheet.frame_size / tex_size).into();
            let (lo, hi) = (lo.as_i64vec2(), hi.as_i64vec2());
            FRAME_OF.with_borrow_mut(|frame_of| {
                animation_frames(map, time, frame_of);
                for copy in (first.y..last.y).flat_map(|y| (first.x..last.x).map(move |x| I64Vec2::new(x, y))) {
                    let base = copy * map.size.as_i64vec2();
                    // Where the lines between tiles are: a tile's right edge is
                    // computed as its neighbor's left one, also in the next copy
                    // of the map, so no gap opens between them.
                    let line = |x: u32, y: u32| origin + (base + UVec2::new(x, y).as_i64vec2()).as_vec2() * ts;
                    let from = (lo - base).max(I64Vec2::ZERO).as_uvec2();
                    let to = (hi - base).min(map.size.as_i64vec2()).as_uvec2();
                    let (xs, ys) = (from.x..to.x, from.y..to.y);
                    if map.animations.is_empty() && map.flips.is_empty() && map.image_rect.is_none() {
                        // The common case, kept exactly as cheap as before animations.
                        for y in ys {
                            let row = (y * map.size.x) as usize;
                            let first = list.len();
                            for x in xs.clone() {
                                let tile = map.tiles[row + x as usize];
                                if tile == TileMap::EMPTY {
                                    continue;
                                }
                                let frame = map.sheet.frame(u32::from(tile));
                                if gone(frame) {
                                    continue;
                                }
                                let (min, max) = (line(x, y), line(x + 1, y + 1));
                                let instance =
                                    SpriteInstance::new(min.into(), (max - min).into(), [0.0, 0.0], 0.0, color)
                                        .with_uv(uv_region((frame.min / tex_size).into(), uv_size));
                                list.push(tex.id, map.z, instance);
                            }
                            // A row of tiles stands at the lower edge of its cells.
                            if by_y {
                                list.stand_at(first, list.len() - first, line(0, y + 1).y);
                            }
                        }
                        continue;
                    }
                    let (left, up) = map.order.reversed();
                    for y in ys {
                        let y = if up { from.y + to.y - 1 - y } else { y };
                        let row = (y * map.size.x) as usize;
                        let first = list.len();
                        for x in xs.clone() {
                            let x = if left { from.x + to.x - 1 - x } else { x };
                            let i = row + x as usize;
                            let mut tile = map.tiles[i];
                            if tile == TileMap::EMPTY {
                                continue;
                            }
                            if let Some(&shown) = frame_of.get(usize::from(tile)) {
                                tile = shown;
                            }
                            let frame = map.sheet.frame(u32::from(tile));
                            if gone(frame) {
                                continue;
                            }
                            let uv = uv_region((frame.min / tex_size).into(), uv_size);
                            let flip = map.flips.get(i).copied().unwrap_or(0);
                            let (min, max) = if map.image_rect.is_some() {
                                let (at, image) = (line(x, y), map.image_place(flip));
                                (at + image.min, at + image.max)
                            } else {
                                (line(x, y), line(x + 1, y + 1))
                            };
                            let (corner, size, rotation) = flipped(flip, min, max);
                            let instance = SpriteInstance::new(corner.into(), size.into(), [0.0, 0.0], rotation, color);
                            list.push(tex.id, map.z, instance.with_uv(uv));
                        }
                        if by_y {
                            list.stand_at(first, list.len() - first, line(0, y + 1).y);
                        }
                    }
                }
            });
        });
    list.end_tags(|_| None);
}

/// Draws the tiles of a map whose cells aren't square, from the top of the
/// screen down: a tile covers those behind it. `now` is its texture if that
/// has another size now.
fn draw_lines(list: &mut DrawList, now: Option<Texture>, map: &TileMap, view: Rect, origin: Vec2, frame_of: &[u16]) {
    let (tex, cell) = (map.sheet.texture, map.tile_size);
    let tex_size = now.unwrap_or(tex).size().max(Vec2::ONE);
    let gone = |frame: Rect| now.is_some_and(|now| !inside(frame, now).size().cmpgt(Vec2::ZERO).all());
    let uv_size = (map.sheet.frame_size / tex_size).into();
    let (color, by_60) = (map.color.to_rgba8(), map.turns_by_60());
    let by_y = list.sorts_y(map.z);
    let seen = Rect {
        min: view.min - origin,
        max: view.max - origin,
    };
    for line in map.shape.lines(seen, cell, map.reach(), map.size.as_ivec2()) {
        let first = list.len();
        for i in 0..line.count {
            let at = line.from + line.step * i;
            let n = at.y as usize * map.size.x as usize + at.x as usize;
            let mut tile = map.tiles[n];
            if tile == TileMap::EMPTY {
                continue;
            }
            if let Some(&shown) = frame_of.get(usize::from(tile)) {
                tile = shown;
            }
            let frame = map.sheet.frame(u32::from(tile));
            if gone(frame) {
                continue;
            }
            let flip = map.flips.get(n).copied().unwrap_or(0);
            let (corner, image) = (origin + map.shape.corner(at, cell), map.image_place(flip));
            let (min, max) = (corner + image.min, corner + image.max);
            let instance = if by_60 && flip != 0 {
                let mirrored = |bit: u8| if flip & bit == 0 { 1.0 } else { -1.0 };
                let size = (max - min) * Vec2::new(mirrored(TileMap::FLIP_X), mirrored(TileMap::FLIP_Y));
                SpriteInstance::new(
                    ((min + max) * 0.5).into(),
                    size.into(),
                    [0.5, 0.5],
                    turn_of(flip),
                    color,
                )
            } else {
                let (corner, size, rotation) = flipped(flip, min, max);
                SpriteInstance::new(corner.into(), size.into(), [0.0, 0.0], rotation, color)
            };
            let uv = uv_region((frame.min / tex_size).into(), uv_size);
            list.push(tex.id, map.z, instance.with_uv(uv));
        }
        // They stand where a unit on such a cell does, in its middle.
        if by_y {
            let y = origin.y + map.shape.center(line.from, cell).y;
            list.stand_at(first, list.len() - first, y);
        }
    }
}

/// How far `flip` turns a hexagonal tile.
fn turn_of(flip: u8) -> f32 {
    let by = |bit: u8, degrees: f32| if flip & bit == 0 { 0.0 } else { degrees };
    (by(TileMap::TURN_60, 60.0) + by(TileMap::TURN_120, 120.0)).to_radians()
}

/// The most tiles drawn for one repeating map: more than any screen needs
/// (every pixel of a 1440p one).
const MOST_REPEATED: f32 = 4_000_000.0;

thread_local! {
    /// Scratch for [`draw_tilemaps`]: the frame each tile value shows now,
    /// reused so drawing animated maps doesn't allocate every frame.
    static FRAME_OF: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
}

/// Fills `frame_of[tile]` with the frame `tile` shows at `time`: itself, or
/// its animation's current frame. Empty when the map has no animations.
fn animation_frames(map: &TileMap, time: f64, frame_of: &mut Vec<u16>) {
    frame_of.clear();
    let Some(highest) = map.animations.iter().map(|a| a.tile).max() else {
        return;
    };
    frame_of.extend(0..=highest);
    for a in &map.animations {
        frame_of[usize::from(a.tile)] = a.frame_at(time);
    }
}

/// `rect` as an image flipped by `flip` covers it: a diagonal flip swaps its
/// width and height and leaves its bottom-left corner where it is.
pub(crate) fn turned(rect: Rect, flip: u8) -> Rect {
    if flip & TileMap::FLIP_DIAGONAL == 0 {
        return rect;
    }
    let size = rect.max - rect.min;
    Rect {
        min: Vec2::new(rect.min.x, rect.max.y - size.x),
        max: Vec2::new(rect.min.x + size.y, rect.max.y),
    }
}

/// From the pixels of a `size` image to where they are when it is drawn on
/// `rect` flipped by `flip`, as [`draw_tilemaps`] draws a tile on a map of
/// `shape`.
#[cfg(feature = "physics")]
pub(crate) fn image_to_cell(size: Vec2, rect: Rect, flip: u8, shape: TileShape) -> glam::Affine2 {
    if matches!(shape, TileShape::Hexagon { .. }) {
        let mirrored = |bit: u8| if flip & bit == 0 { 1.0 } else { -1.0 };
        let mirror = Vec2::new(mirrored(TileMap::FLIP_X), mirrored(TileMap::FLIP_Y));
        return glam::Affine2::from_scale_angle_translation(mirror * rect.size() / size, turn_of(flip), rect.center())
            * glam::Affine2::from_translation(size * -0.5);
    }
    let rect = turned(rect, flip);
    let place = |mut p: Vec2| {
        if flip & TileMap::FLIP_DIAGONAL != 0 {
            p = Vec2::new(p.y, p.x);
        }
        if flip & TileMap::FLIP_X != 0 {
            p.x = 1.0 - p.x;
        }
        if flip & TileMap::FLIP_Y != 0 {
            p.y = 1.0 - p.y;
        }
        rect.min + p * (rect.max - rect.min)
    };
    let origin = place(Vec2::ZERO);
    glam::Affine2::from_cols(
        (place(Vec2::X) - origin) / size.x,
        (place(Vec2::Y) - origin) / size.y,
        origin,
    )
}

/// The instance position, size and rotation that draw a tile from `min` to
/// `max` flipped by `flip`, with the pivot at the image's top-left corner:
/// placed by a corner, not the center, so that the tile's edges are exactly
/// its neighbors'. A diagonal flip is a quarter turn with one axis
/// mirrored: the shader turns `(x, y)` into `(-y, x)` at +90°.
fn flipped(flip: u8, min: Vec2, max: Vec2) -> (Vec2, Vec2, f32) {
    let (fx, fy) = (flip & TileMap::FLIP_X != 0, flip & TileMap::FLIP_Y != 0);
    let (left, right) = if fx { (max.x, min.x) } else { (min.x, max.x) };
    let (top, bottom) = if fy { (max.y, min.y) } else { (min.y, max.y) };
    let corner = Vec2::new(left, top);
    if flip & TileMap::FLIP_DIAGONAL == 0 {
        (corner, Vec2::new(right - left, bottom - top), 0.0)
    } else {
        // Turned a quarter: the x extent on screen comes from the size's y.
        (
            corner,
            Vec2::new(bottom - top, left - right),
            std::f32::consts::FRAC_PI_2,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where texture corner `corner` (0..1 each way) lands, as the sprite
    /// shader places it, relative to the tile's center.
    fn lands(flip: u8, corner: Vec2) -> Vec2 {
        let (at, size, rot) = flipped(flip, Vec2::splat(-8.0), Vec2::splat(8.0));
        let local = corner * size;
        let (s, c) = rot.sin_cos();
        let p = at + Vec2::new(local.x * c - local.y * s, local.x * s + local.y * c);
        Vec2::new(p.x.round(), p.y.round())
    }

    /// Every copy starts exactly where the one before ends, and together they
    /// reach over the whole view.
    #[test]
    fn a_repeating_map_covers_the_view_without_gaps() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
        let tex = Texture::new(1, 32, 24);
        let mut map = TileMap::new(SpriteSheet::new(tex, 32, 24), 3, 2);
        map.tiles.fill(0);
        map.parallax = Vec2::new(0.5, 0.25);
        (map.repeat_x, map.repeat_y) = (true, true);
        let e = ctx.world.spawn((Transform2D::at(Vec2::new(7.3, -4.1)), map));
        let drawn = |ctx: &mut Ctx| {
            ctx.gfx.draw_list.clear();
            draw_tilemaps(ctx);
            let (sprites, _) = ctx.gfx.draw_list.finish();
            let edges = |axis: usize| {
                let mut all: Vec<[f32; 2]> = sprites
                    .iter()
                    .map(|s| [s.pos[axis], s.pos[axis] + s.size[axis]])
                    .collect();
                all.sort_by(|a, b| a[0].total_cmp(&b[0]));
                all.dedup();
                all
            };
            let (xs, ys) = (edges(0), edges(1));
            assert_eq!(xs.len() * ys.len(), sprites.len(), "a full grid");
            for pair in xs.windows(2).chain(ys.windows(2)) {
                assert!((pair[0][1] - pair[1][0]).abs() < 0.002, "a seam: {pair:?}");
            }
            let last = |e: &[[f32; 2]]| e[e.len() - 1][1];
            Rect {
                min: Vec2::new(xs[0][0], ys[0][0]),
                max: Vec2::new(last(&xs), last(&ys)),
            }
        };
        for (at, zoom) in [
            (Vec2::ZERO, 1.0),
            (Vec2::new(5123.37, -812.61), 1.0),
            (Vec2::new(5123.62, -812.4), 0.3),
            (Vec2::new(-9000.1, 77.7), 2.5),
        ] {
            ctx.camera.position = at;
            ctx.camera.zoom = zoom;
            let (view, covered) = (ctx.camera.visible_rect(), drawn(&mut ctx));
            assert!(
                covered.min.cmple(view.min).all() && covered.max.cmpge(view.max).all(),
                "{covered:?} over {view:?}"
            );
        }
        // One way only: a band as high as the map.
        ctx.world.get_mut::<TileMap>(e).unwrap().repeat_y = false;
        ctx.camera.position = Vec2::ZERO;
        ctx.camera.zoom = 1.0;
        let band = drawn(&mut ctx);
        assert!((band.max.y - band.min.y - 48.0).abs() < 0.002);
        assert!(band.min.x <= 0.0 && band.max.x >= 800.0);
    }

    #[test]
    fn flips_put_the_texture_corners_where_tiled_puts_them() {
        let (tl, tr) = (Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0));
        let (bl, half) = (Vec2::new(0.0, 1.0), 8.0);
        // No flip: the texture's top-left is at the tile's top-left.
        assert_eq!(lands(0, tl), Vec2::new(-half, -half));
        assert_eq!(lands(TileMap::FLIP_X, tl), Vec2::new(half, -half));
        assert_eq!(lands(TileMap::FLIP_Y, tl), Vec2::new(-half, half));
        // Diagonal: x and y swap, so the top-right goes to the bottom-left.
        assert_eq!(lands(TileMap::FLIP_DIAGONAL, tl), Vec2::new(-half, -half));
        assert_eq!(lands(TileMap::FLIP_DIAGONAL, tr), Vec2::new(-half, half));
        assert_eq!(lands(TileMap::FLIP_DIAGONAL, bl), Vec2::new(half, -half));
        // Diagonal then x: a quarter turn clockwise (top-left to top-right).
        let cw = TileMap::FLIP_DIAGONAL | TileMap::FLIP_X;
        assert_eq!(lands(cw, tl), Vec2::new(half, -half));
        assert_eq!(lands(cw, tr), Vec2::new(half, half));
        // Diagonal then y: a quarter turn counterclockwise.
        let ccw = TileMap::FLIP_DIAGONAL | TileMap::FLIP_Y;
        assert_eq!(lands(ccw, tl), Vec2::new(-half, half));
    }

    #[test]
    fn animation_frames_follow_the_clock_and_leave_other_tiles_alone() {
        let tex = crate::texture::Texture::new(1, 64, 16);
        let mut map = TileMap::new(SpriteSheet::new(tex, 16, 16), 2, 2);
        let mut frames = Vec::new();
        animation_frames(&map, 0.0, &mut frames);
        assert!(frames.is_empty());
        map.animate(2, &[(2, 0.5), (3, 0.5)]);
        animation_frames(&map, 0.75, &mut frames);
        assert_eq!(frames, [0, 1, 3]);
        animation_frames(&map, 1.25, &mut frames);
        assert_eq!(frames, [0, 1, 2]);
        map.animate(2, &[]);
        assert!(map.animations.is_empty());
    }
}
