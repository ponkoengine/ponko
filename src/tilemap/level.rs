//! Levels from level editors: the editor-neutral model ([`Level`]), loading
//! it from Tiled and LDtk files, and spawning it ([`Ctx::spawn_level`]).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use glam::{IVec2, UVec2, Vec2};
use ponko_ecs::{Component, Entity};
use serde_json::Value;

use super::colliders::{Area, merge_shaped};
use super::pictures::{Dressed, OfTileset};
use super::placed::LevelCells;
use super::{
    AnimatedTile, Decoration, LdtkLevel, LdtkWorld, Parallax, TerrainSet, TileAnimation, TileMap, TileOrder, TileShape,
};
use crate::assets::{Assets, Origin};
use crate::camera::Rect;
use crate::color::Color;
use crate::ctx::Ctx;
use crate::ecs::{Sprite, Transform2D};
use crate::error::{Error, ErrorKind};
use crate::hot_reload::Asset;
use crate::light2d::{Occluder2D, TileShadows};
use crate::particles2d::ParticleEmitter2D;
use crate::path::Path;
use crate::reflect::{NotSaved, WorldReflect};
use crate::scene::PrefabParts;
use crate::sheet::SpriteSheet;
use crate::skeleton2d::Skeleton;
use crate::sprite_slice::SpriteSlice;

/// Custom properties from the editor: Tiled's custom properties, LDtk's
/// fields. Values are JSON: numbers, strings, booleans, colors as
/// `"#rrggbb"` / `"#aarrggbb"` strings, Tiled class properties as objects,
/// LDtk arrays, points and entity references as LDtk writes them.
///
/// ```
/// # use ponko::tilemap::LevelObject;
/// # fn f(coin: &LevelObject) {
/// let value = coin.properties.f32("value").unwrap_or(1.0);
/// let hidden = coin.properties.bool("hidden").unwrap_or(false);
/// # }
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties(pub BTreeMap<String, Value>);

impl Properties {
    /// The value named `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }
    /// A string (or file, color, enum) property.
    #[must_use]
    pub fn str(&self, name: &str) -> Option<&str> {
        self.get(name)?.as_str()
    }
    /// A number property.
    #[must_use]
    pub fn f32(&self, name: &str) -> Option<f32> {
        self.get(name)?.as_f64().map(|v| v as f32)
    }
    /// A whole-number property.
    #[must_use]
    pub fn i64(&self, name: &str) -> Option<i64> {
        self.get(name)?.as_i64()
    }
    /// A boolean property.
    #[must_use]
    pub fn bool(&self, name: &str) -> Option<bool> {
        self.get(name)?.as_bool()
    }
    /// A color property (`"#rrggbb"` or Tiled's `"#aarrggbb"`).
    #[must_use]
    pub fn color(&self, name: &str) -> Option<Color> {
        parse_color(self.str(name)?)
    }
    /// No properties.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Every property, by name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }
}

/// The most cells a level's tile layer may have (4096 x 4096): a larger
/// one is refused with [`ErrorKind::Limit`] when the level loads.
pub(crate) const MAX_LAYER_CELLS: u64 = 1 << 24;

/// The most tilesets a level may have: tiles name theirs with a `u16`.
pub(crate) const MAX_TILESETS: usize = u16::MAX as usize;

/// The largest number read from a level file, far more than any level has:
/// a few of them multiplied are still finite as `f32`.
const MAX_NUMBER: f64 = 1e12;

/// The most tiles one tileset of a level may have.
pub(crate) const MAX_TILESET_TILES: u32 = 1 << 20;

/// A tileset of a [`Level`]: one image cut into same-size tiles.
///
/// Tiled's other kind, a collection of images, is one tileset for each image,
/// called `<tileset>/<file name without its ending>`, whose only tile is 0.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Tileset {
    /// Its name in the editor.
    pub name: String,
    /// The image, as an asset name (relative paths resolved against the
    /// level or tileset file).
    pub image: String,
    /// Size of one tile in pixels.
    pub tile_size: UVec2,
    /// Tiles per row.
    pub columns: u32,
    /// Number of tiles.
    pub count: u32,
    /// Pixels around the edge of the image.
    pub margin: u32,
    /// Pixels between tiles.
    pub spacing: u32,
    /// How far its tiles are drawn from their place, in pixels (Tiled's
    /// drawing offset).
    pub offset: Vec2,
    /// Whether tiles are drawn as large as the map's cells (Tiled's tile
    /// render size "grid") and not at their own size.
    pub fits_cell: bool,
    /// Whether a tile drawn at another size than its own keeps its
    /// proportions (Tiled's fill mode "preserve aspect").
    pub keeps_aspect: bool,
    /// The point of an object showing one of its tiles that is at the
    /// object's place in Tiled: `(0, 1)`, the bottom-left corner, unless the
    /// tileset has another object alignment. It is already part of
    /// [`LevelObject::position`].
    pub object_pivot: Vec2,
    /// What the editor says about single tiles (only tiles it says
    /// something about), by tile id.
    pub tiles: BTreeMap<u32, TileInfo>,
    /// Its terrains, whose borders are chosen by themselves (Tiled's terrain
    /// sets).
    pub terrains: Vec<TerrainSet>,
    /// What comes on them by itself.
    pub decorations: Vec<Decoration>,
}

impl TileInfo {
    /// Its animation, as the tile `id` of a [`TileMap`].
    fn animation(&self, id: u32) -> Option<TileAnimation> {
        let tile = u16::try_from(id).ok().filter(|&t| t != TileMap::EMPTY)?;
        let frames: Vec<(u16, f32)> = self.animation.iter().map(|&(f, d)| (f as u16, d)).collect();
        (!frames.is_empty()).then_some(TileAnimation { tile, frames })
    }
}

impl Tileset {
    /// Where its tiles are drawn on cells of `cell` pixels, from the cell's
    /// top-left corner. A tile of another size sits on the cell with its
    /// `pivot` on the cell's.
    fn image_rect(&self, cell: Vec2, pivot: Vec2) -> Rect {
        let tile = self.tile_size.as_vec2().max(Vec2::ONE);
        let scale = if self.fits_cell { cell / tile } else { Vec2::ONE };
        let scale = if self.keeps_aspect {
            Vec2::splat(scale.min_element())
        } else {
            scale
        };
        let size = tile * scale;
        let pivot = if self.fits_cell { Vec2::splat(0.5) } else { pivot };
        let min = (cell - size) * pivot + self.offset * scale;
        Rect { min, max: min + size }
    }
}

/// What the editor says about one tile of a [`Tileset`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct TileInfo {
    /// Its class (Tiled) or empty.
    pub class: String,
    /// Tags (LDtk's enum tags) or empty.
    pub tags: Vec<String>,
    /// Custom properties (LDtk's custom data is the string property `data`).
    pub properties: Properties,
    /// An animation: tile ids of the same tileset and seconds each.
    pub animation: Vec<(u32, f32)>,
    /// Collision shapes drawn on the tile (Tiled), in pixels from its
    /// top-left corner.
    pub shapes: Vec<LevelObject>,
}

/// One tile of a [`TileLayer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlacedTile {
    /// Its cell.
    pub cell: UVec2,
    /// Index into [`Level::tilesets`].
    pub tileset: u16,
    /// The tile in its tileset.
    pub id: u32,
    /// [`TileMap::FLIP_X`] | [`TileMap::FLIP_Y`] | [`TileMap::FLIP_DIAGONAL`].
    pub flip: u8,
    /// How far it is moved from its cell, in pixels: tiles of LDtk's
    /// auto-layer rules with an offset.
    pub offset: IVec2,
}

/// The tiles of a tile layer (and LDtk's IntGrid values).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct TileLayer {
    /// Size in cells.
    pub size: UVec2,
    /// The map's cell that the layer's first one is: the tiles of an infinite
    /// Tiled map may start left of or above `(0, 0)`. It is already part of
    /// [`Layer::offset`]; a tile's own cell counts from it.
    pub origin: IVec2,
    /// Size of a cell in pixels.
    pub cell_size: Vec2,
    /// The point where a tile of another size than the cell sits on it, from
    /// `(0, 0)` for the top-left corners to `(1, 1)`: `(0, 1)` in Tiled.
    pub tile_pivot: Vec2,
    /// The tiles, in no set order. A cell may hold more than one (LDtk
    /// stacks them); later ones are on top.
    pub tiles: Vec<PlacedTile>,
    /// LDtk IntGrid values, one per cell row by row (0 = empty); empty
    /// for other layers.
    pub int_grid: Vec<u32>,
    /// The names of the IntGrid values.
    pub int_grid_names: BTreeMap<u32, String>,
}

/// The shape of a [`LevelObject`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ObjectShape {
    /// A rectangle of the object's size around its position.
    Rect,
    /// An ellipse of the object's size around its position.
    Ellipse,
    /// Just the position.
    Point,
    /// A closed polygon: corners relative to the position.
    Polygon(Vec<Vec2>),
    /// An open line: points relative to the position.
    Polyline(Vec<Vec2>),
}

/// An object of an object layer (Tiled) or an entity (LDtk). Spawned
/// levels put it on the object's entity, so systems can find objects by
/// class or name and read their properties.
///
/// ```
/// # use ponko::prelude::*;
/// # use ponko::tilemap::LevelObject;
/// fn coins(ctx: &mut Ctx) {
///     for (t, obj) in ctx.world.query::<(&ponko::d2::Transform, &LevelObject)>().iter() {
///         if obj.class == "Coin" {
///             let value = obj.properties.i64("value").unwrap_or(1);
///             // ...
///         }
///     }
/// }
/// ```
///
/// A world save holds a prefab object without this component, which is the
/// level file's: the level gives it back when it is spawned around the loaded
/// world ([`LevelOptions::without_saved_objects`]).
#[derive(Clone, Debug, PartialEq, Component)]
#[component(no_reflect)]
#[non_exhaustive]
pub struct LevelObject {
    /// Tiled's object id, or LDtk's `iid` in [`properties`](Self::properties)
    /// (`"iid"`) with this the entity's index in its layer.
    pub id: u64,
    /// Its name (Tiled); LDtk entities have none.
    pub name: String,
    /// Its class or type (Tiled), or its entity identifier (LDtk). A Tiled
    /// object without one that shows a tile has the tile's class.
    pub class: String,
    /// The name of its layer.
    pub layer: String,
    /// Where it is, in level pixels: the center of rectangles, ellipses and
    /// tiles, the point of points, the origin of polygons and lines. A
    /// spawned object's `Transform2D` is here (plus where the level is).
    pub position: Vec2,
    /// Width and height in pixels (zero for points and lines).
    pub size: Vec2,
    /// Radians, clockwise.
    pub rotation: f32,
    /// Its shape.
    pub shape: ObjectShape,
    /// The tile it shows, if any: `(tileset, tile id, flips)`.
    pub tile: Option<(u16, u32, u8)>,
    /// What it shows when that is not just its [`tile`](Self::tile) at the
    /// object's size: several tiles as one picture, or a picture of another
    /// size (LDtk).
    pub picture: Option<ObjectPicture>,
    /// Shown in the editor.
    pub visible: bool,
    /// Custom properties (LDtk fields), plus `"iid"` and `"tags"` for LDtk.
    /// A Tiled object that shows a tile also has the tile's properties, where
    /// it doesn't set them itself.
    pub properties: Properties,
}

impl LevelObject {
    /// What tells it from the level's other objects.
    pub(crate) fn key(&self) -> String {
        let iid = self.properties.str("iid");
        iid.map_or_else(|| self.id.to_string(), str::to_string)
    }
}

/// Which object of which level a prefab was spawned for. A save holds it in
/// place of the [`LevelObject`].
#[derive(Clone, Debug, PartialEq, Component, serde::Serialize, serde::Deserialize)]
pub(crate) struct FromLevel {
    /// The level's file, and its name in a file of several.
    level: String,
    /// What tells the object from the level's others: its id there.
    object: String,
}

impl FromLevel {
    fn new(level: &Level, object: &LevelObject) -> Self {
        Self {
            level: Self::level(level),
            object: object.key(),
        }
    }

    fn level(level: &Level) -> String {
        let file = level.files.first().map_or("", String::as_str);
        format!("{file}#{}", level.name)
    }
}

/// A part of a tileset's image that a [`LevelObject`] shows.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ObjectPicture {
    /// The part, in pixels of the tileset's image file.
    pub region: Rect,
    /// Where it is drawn, from the object's position.
    pub place: Rect,
    /// How the part fills [`place`](Self::place), if it isn't stretched over
    /// it: LDtk's "Nine-slice" and "Repeat".
    pub slice: Option<SpriteSlice>,
}

/// What a layer holds.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum LayerKind {
    /// Tiles (and LDtk IntGrid values).
    Tiles(TileLayer),
    /// Objects (Tiled) or entities (LDtk).
    Objects(Vec<LevelObject>),
    /// One image (Tiled's image layer), as an asset name.
    Image(String),
}

/// One layer of a [`Level`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Layer {
    /// Its number in a Tiled map, which stays the same whatever becomes of
    /// the others; 0 in other maps.
    pub id: u32,
    /// Its name.
    pub name: String,
    /// Its class (Tiled) or empty.
    pub class: String,
    /// Where it is drawn from the level's top-left, in pixels.
    pub offset: Vec2,
    /// As [`TileMap::parallax`]: `(1, 1)` moves with the world.
    pub parallax: Vec2,
    /// As [`TileMap::repeat_x`]: an image layer with Tiled's "Repeat X".
    pub repeat_x: bool,
    /// As [`TileMap::repeat_y`]: an image layer with Tiled's "Repeat Y".
    pub repeat_y: bool,
    /// 0 transparent to 1 opaque.
    pub opacity: f32,
    /// Multiplied into its tiles' colors.
    pub tint: Color,
    /// Shown in the editor. Hidden layers are not drawn, but still give
    /// collision (collision layers are often hidden), and their objects are
    /// still spawned: without a picture, or as their prefab.
    pub visible: bool,
    /// Custom properties.
    pub properties: Properties,
    /// What it holds.
    pub kind: LayerKind,
}

impl Layer {
    /// What its tiles' colors are multiplied by.
    fn color(&self) -> Color {
        Color {
            a: self.tint.a * self.opacity,
            ..self.tint
        }
    }
}

/// A level from a level editor, read but not spawned: its tilesets, layers
/// (bottom to top), objects and custom properties. Load one with
/// [`Assets::load_level`]; spawn one with [`Ctx::spawn_level`].
///
/// ```no_run
/// # use ponko::prelude::*;
/// # use ponko::tilemap::LevelOptions;
/// # fn f(ctx: &mut Ctx) -> Result<(), Error> {
/// ctx.spawn_level("levels/one.tmx", Vec2::ZERO)?; // into the world, or only read:
/// let level = ctx.assets.load_level("levels/one.tmx", &LevelOptions::default())?;
/// # Ok(())
/// # }
/// ```
///
/// Read from:
///
/// - **Tiled** maps, `.tmx` (XML) and `.tmj` / `.json`: orthogonal, isometric,
///   staggered and hexagonal maps with tile, object, image (repeating too) and group layers; embedded and external tilesets
///   (`.tsx`, `.tsj`); CSV, base64, zlib and gzip tile data; infinite maps;
///   flipped and animated tiles; tile collision shapes; object templates
///   (`.tx`); custom properties everywhere.
/// - **LDtk** projects, `.ldtk` (and their external `.ldtkl` level files):
///   IntGrid, auto-layer, tile and entity layers; tilesets; flipped tiles;
///   entity fields; tile custom data and enum tags; parallax.
///
/// Not read: zstd-compressed tile data, text objects, and the animations and
/// terrains of collections of images; LDtk's level background images.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Level {
    /// The level's name (LDtk) or the file name (Tiled).
    pub name: String,
    /// Authored world placement for an LDtk level.
    pub ldtk: Option<LdtkLevel>,
    /// Size in cells of [`cell_size`](Self::cell_size).
    pub size: UVec2,
    /// Whether it has no edge (Tiled's infinite maps): its layers are as
    /// large as what is on them.
    pub infinite: bool,
    /// The grid's cell size in pixels.
    pub cell_size: Vec2,
    /// How its cells lie: Tiled's map orientation.
    pub shape: TileShape,
    /// The background color, if the editor sets one.
    pub background: Option<Color>,
    /// Where parallax layers line up, in level pixels.
    pub parallax_origin: Vec2,
    /// The order its tiles are drawn in (Tiled's "Tile Render Order").
    pub tile_order: TileOrder,
    /// Custom properties of the map (Tiled) or level fields (LDtk).
    pub properties: Properties,
    /// The tilesets the layers use.
    pub tilesets: Vec<Tileset>,
    /// The layers, bottom to top (Tiled's groups flattened into them).
    pub layers: Vec<Layer>,
    /// Every file it was read from (the level and its tilesets,
    /// templates and level files), as asset names.
    pub files: Vec<String>,
}

/// How [`Ctx::spawn_level_with`] spawns a level. `LevelOptions::default()`
/// spawns every layer and object, and colliders (feature `physics`) for
/// the tile and object layers named `collision` or `collisions` (any case),
/// those with the boolean property `solid` or `collides`, and tiles with that
/// property or with collision shapes. A layer or tile with the boolean property
/// `one_way` is a ledge instead: things jump up through it and stand on it.
/// The property `collision_layer` names the layer their colliders are on.
///
/// Neighbouring layers with the boolean property `y_sort` are drawn as one,
/// sorted by where their tiles and objects stand
/// ([`Graphics::set_y_sort`](crate::gfx::Graphics::set_y_sort)). They get the
/// `z` of the first object layer if it is one of them, else that of the
/// lowest.
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::tilemap::LevelOptions;
/// let options = LevelOptions::default()
///     .prefab("Coin", "prefabs/coin.json") // objects of class Coin are this prefab
///     .solid("Walls") // and the Walls layer (or IntGrid value, or tile tag) is solid
///     .shadows("Walls") // and throws shadows in the light of lamps
///     .one_way("Ledges") // and Ledges are jumped up through
///     .level("Level_1"); // LDtk: this level of the project
/// ```
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LevelOptions {
    /// Prefabs by object class (or name): `(class, prefab path)`.
    pub prefabs: Vec<(String, String)>,
    /// More solid things by name: layers, LDtk IntGrid values, tile classes
    /// and tags.
    pub solid: Vec<String>,
    /// One-way things by name: layers, LDtk IntGrid values, tile classes
    /// and tags.
    pub one_way: Vec<String>,
    /// What blocks 2D light, by name: layers, LDtk IntGrid values, tile
    /// classes and tags.
    pub shadows: Vec<String>,
    /// Collision layers by what they are for: `(name, collision layer)`,
    /// the name of a layer, an LDtk IntGrid value, a tile class or a tag.
    pub collision_layers: Vec<(String, String)>,
    /// The LDtk level to spawn (identifier or iid); the first one if `None`.
    pub level: Option<String>,
    /// Add the selected LDtk level's world position to the spawn origin.
    pub ldtk_position: bool,
    /// LDtk entity classes and their reflected component names.
    pub reflected_entities: Vec<(String, String)>,
    /// No colliders at all.
    pub no_colliders: bool,
    /// None of the objects a world save holds: those spawned as prefabs
    /// (see [`without_saved_objects`](Self::without_saved_objects)).
    pub no_saved_objects: bool,
    /// Classes an entered level doesn't remember
    /// ([`forgets`](Self::forgets)).
    pub forgets: Vec<String>,
    /// Classes an entered level only remembers to be gone
    /// ([`remembers_only_gone`](Self::remembers_only_gone)).
    pub remembers_only_gone: Vec<String>,
    /// The `z` of the layer the objects are on; layers below get one less
    /// each, layers above one more. Default `0`.
    pub z: f32,
}

impl LevelOptions {
    /// The prefab for objects of this class or name.
    fn prefab_of(&self, obj: &LevelObject) -> Option<&String> {
        self.prefabs
            .iter()
            .find(|(class, _)| *class == obj.class || (!obj.name.is_empty() && *class == obj.name))
            .map(|(_, path)| path)
    }

    /// `true` if these options or the object itself say what it becomes.
    fn gives_meaning(&self, obj: &LevelObject) -> bool {
        obj.properties.str("prefab").is_some()
            || self.prefab_of(obj).is_some()
            || self.reflected_entities.iter().any(|(class, _)| *class == obj.class)
    }

    /// Objects of class (or name) `class` are spawned as the prefab at
    /// `path` ([`Ctx::spawn_prefab`]), at the object's place, with their
    /// [`LevelObject`] added. An object's string property `prefab` names a
    /// prefab too.
    #[must_use]
    pub fn prefab(mut self, class: impl Into<String>, path: impl Into<String>) -> Self {
        self.prefabs.push((class.into(), path.into()));
        self
    }
    /// Layers, LDtk IntGrid values, tile classes or tile tags named `name`
    /// (any case) are solid: a layer's tiles, or on an object layer the
    /// shapes drawn there. A name the level doesn't have is printed once.
    #[must_use]
    pub fn solid(mut self, name: impl Into<String>) -> Self {
        self.solid.push(name.into());
        self
    }
    /// Layers, LDtk IntGrid values, tile classes or tile tags named `name`
    /// (any case) are solid only from above: ledges to jump up through and
    /// stand on, as the boolean property `one_way` makes a layer or tile.
    /// This wins where something is solid as well.
    #[must_use]
    pub fn one_way(mut self, name: impl Into<String>) -> Self {
        self.one_way.push(name.into());
        self
    }
    /// Layers, LDtk IntGrid values, tile classes or tile tags named `name`
    /// (any case) block 2D light: lights with `shadows` on cast them from
    /// there, as the boolean property `shadows` on a layer or a tile says in
    /// the map itself. The tile maps get a
    /// [`TileShadows`](crate::d2::TileShadows), so a wall that breaks lets the
    /// light through; objects on such a layer an
    /// [`Occluder`](crate::d2::Occluder) of their shape. A name the level
    /// doesn't have is printed once.
    #[must_use]
    pub fn shadows(mut self, name: impl Into<String>) -> Self {
        self.shadows.push(name.into());
        self
    }
    /// The colliders of layers, LDtk IntGrid values, tile classes or tile
    /// tags named `name` (any case) are on the collision layer `layer`
    /// ([`Game::collision_layers`](crate::game::Game::collision_layers)), as
    /// the property `collision_layer` puts them in Tiled. The others are on
    /// `"default"`.
    #[must_use]
    pub fn collision_layer(mut self, name: impl Into<String>, layer: impl Into<String>) -> Self {
        self.collision_layers.push((name.into(), layer.into()));
        self
    }
    /// For an LDtk project: spawn the level with this identifier or iid.
    #[must_use]
    pub fn level(mut self, name: impl Into<String>) -> Self {
        self.level = Some(name.into());
        self
    }
    /// For LDtk, treat the spawn position as the world origin and place
    /// the selected level at its authored offset from that origin.
    #[must_use]
    pub fn at_ldtk_position(mut self) -> Self {
        self.ldtk_position = true;
        self
    }

    /// Apply the fields of each LDtk entity of this class to the given
    /// registered [reflected component](WorldReflect::reflect). Field
    /// identifiers must match the component's JSON keys. This works on
    /// plain entities and prefab instances. The synthetic `iid` and `tags`
    /// properties are excluded. Invalid values abort the level spawn.
    #[must_use]
    pub fn reflect_entity(mut self, class: impl Into<String>, component: impl Into<String>) -> Self {
        self.reflected_entities.push((class.into(), component.into()));
        self
    }

    /// Spawn no colliders, even with the `physics` feature.
    #[must_use]
    pub fn without_colliders(mut self) -> Self {
        self.no_colliders = true;
        self
    }
    /// Spawn none of the objects a world save holds: those of a class
    /// given a [`prefab`](Self::prefab) (or with a `prefab` property).
    /// Everything else a level spawns carries [`NotSaved`], so world saves
    /// hold only the prefab objects, with their state (a coin collected is
    /// gone, a door opened stays open). After loading such a save, spawn
    /// the level again with this option: the tiles, colliders and plain
    /// objects come from the file, the prefab objects from the save.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// use ponko::tilemap::LevelOptions;
    /// # fn f(ctx: &mut Ctx) -> Result<(), Error> {
    /// let options = LevelOptions::default().prefab("Coin", "prefabs/coin.json");
    /// ctx.spawn_level_with("levels/one.tmx", Vec2::ZERO, options.clone())?;
    /// ctx.save_world("slot1")?; // the coins, not the level
    ///
    /// // Later: the saved coins, and the level around them.
    /// ctx.load_world("slot1")?;
    /// ctx.spawn_level_with("levels/one.tmx", Vec2::ZERO, options.without_saved_objects())?;
    /// # Ok(()) }
    /// ```
    #[must_use]
    pub fn without_saved_objects(mut self) -> Self {
        self.no_saved_objects = true;
        self
    }
    /// Objects of class (or name) `class` are as in the file each time the
    /// level is [entered](Ctx::enter_level): enemies that come back. In a
    /// glTF level it is a node's name or the path of its prefab.
    ///
    /// ```
    /// # use ponko::tilemap::LevelOptions;
    /// let options = LevelOptions::default().prefab("Bat", "prefabs/bat.json").forgets("Bat");
    /// ```
    #[must_use]
    pub fn forgets(mut self, class: impl Into<String>) -> Self {
        self.forgets.push(class.into());
        self
    }
    /// Of objects of class (or name) `class` a level that is
    /// [entered](Ctx::enter_level) again only remembers which are gone; the
    /// others are as in the file: crates that are whole again where they
    /// weren't broken, and smaller saves.
    #[must_use]
    pub fn remembers_only_gone(mut self, class: impl Into<String>) -> Self {
        self.remembers_only_gone.push(class.into());
        self
    }
    /// The `z` of the objects' layer (see [`z`](Self::z)).
    #[must_use]
    pub fn at_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    fn collision_layer_of(&self, name: &str) -> Option<&str> {
        let named = |(n, _): &&(String, String)| n.eq_ignore_ascii_case(name);
        self.collision_layers
            .iter()
            .find(named)
            .map(|(_, layer)| layer.as_str())
    }

    fn names_solid(&self, name: &str) -> bool {
        name.eq_ignore_ascii_case("collision") || name.eq_ignore_ascii_case("collisions") || has_name(&self.solid, name)
    }
}

/// The property that puts the colliders of a layer or a tile on a collision
/// layer.
const COLLISION_LAYER: &str = "collision_layer";

/// The property of a layer, a tile or an object that blocks 2D light.
const SHADOWS: &str = "shadows";

/// Whether `names` has `name`, in any case.
fn has_name(names: &[String], name: &str) -> bool {
    names.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// Whether a tile's class or one of its tags is in `names`.
fn tile_named(names: &[String], info: &TileInfo) -> bool {
    has_name(names, &info.class) || info.tags.iter().any(|tag| has_name(names, tag))
}

/// On the root entity of a spawned level: where it came from and what was
/// spawned for it. Despawn the level with
/// [`Ctx::despawn_level`]; editing the file (with hot reload on) spawns it
/// again in place.
#[derive(Clone, Debug, PartialEq, Component)]
#[non_exhaustive]
pub struct LevelRoot {
    /// The level file, as passed to [`Ctx::spawn_level`].
    pub path: String,
    /// How it was spawned.
    pub options: LevelOptions,
    /// The level's own custom properties.
    pub properties: Properties,
    /// Every entity spawned for it: layers, objects and colliders.
    pub entities: Vec<Entity>,
    /// The authored offset applied at spawn, zero when placement is local.
    pub(crate) ldtk_offset: Vec2,
    /// The depths it sorts by y while it is there.
    pub(super) by_y: Vec<f32>,
}

/// On each collider of a spawned level: the layer it is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Component)]
#[cfg_attr(not(feature = "physics"), allow(dead_code))]
pub(super) struct BodyOf(pub usize);

/// What a solid thing in a level is: its collision layer, if it says one, and
/// what it is made of.
type SolidKind<'a> = (Option<&'a str>, &'a str);

/// A collider of a level, where it is and what it is made of.
#[cfg(feature = "physics")]
pub(super) type LevelBody = (
    Transform2D,
    crate::physics::Collider,
    crate::collision::SurfaceId,
    BodyOf,
);

/// On each layer entity of a spawned level: the layer's name and custom
/// properties. A tile layer may be several entities (one per tileset), all
/// with the same `LevelLayer`.
#[derive(Clone, Debug, PartialEq, Component)]
#[non_exhaustive]
pub struct LevelLayer {
    /// The layer's name.
    pub name: String,
    /// Its class (Tiled) or empty.
    pub class: String,
    /// Its index in [`Level::layers`] (bottom to top).
    pub index: usize,
    /// Its custom properties.
    pub properties: Properties,
}

impl LevelLayer {
    pub(super) fn of(index: usize, layer: &Layer) -> Self {
        Self {
            name: layer.name.clone(),
            class: layer.class.clone(),
            index,
            properties: layer.properties.clone(),
        }
    }
}

/// On each [`TileMap`] of a spawned level: the tileset its tiles are from,
/// and whether they are moved from their cells ([`PlacedTile::offset`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Component)]
pub(super) struct TilesOf {
    pub tileset: u16,
    pub moved: bool,
}

// ---- JSON helpers shared by the readers ----------------------------------

/// A number, also from a string (XML attributes arrive as strings). `None`
/// for "nan", "inf" and what is out of any level's range too.
pub(super) fn num(v: &Value, key: &str) -> Option<f64> {
    let n = match v.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    };
    n.filter(|n| n.abs() <= MAX_NUMBER)
}

/// [`num`] or `default`.
pub(super) fn num_or(v: &Value, key: &str, default: f64) -> f64 {
    num(v, key).unwrap_or(default)
}

/// A boolean, also from `0`/`1` and `"true"`/`"false"`.
pub(super) fn flag(v: &Value, key: &str, default: bool) -> bool {
    match v.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !matches!(s.trim(), "0" | "false" | ""),
        _ => default,
    }
}

/// A string, or `""`.
pub(super) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `#rrggbb` or `#aarrggbb` (Tiled puts alpha first).
pub(super) fn parse_color(s: &str) -> Option<Color> {
    let hex = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(hex, 16).ok()?;
    let byte = |shift: u32| ((v >> shift) & 0xff) as f32 / 255.0;
    match hex.len() {
        6 => Some(Color::rgba(byte(16), byte(8), byte(0), 1.0)),
        8 => Some(Color::rgba(byte(16), byte(8), byte(0), byte(24))),
        _ => None,
    }
}

pub(crate) use crate::assets::beside as resolve;

pub(super) fn decode_error(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Decode, message)
}

/// Reads level files through the asset sources, remembering each one.
pub(super) struct Reader<'a> {
    assets: &'a Assets,
    pub files: Vec<ReadFile>,
}

impl Reader<'_> {
    pub fn bytes(&mut self, name: &str) -> Result<Vec<u8>, Error> {
        let found = self.assets.asset_sources.find(name)?;
        let file = match &found.origin {
            Origin::File(path) => Some(path.clone()),
            Origin::Source { .. } => None,
        };
        let bytes = found.into_bytes().map_err(|e| e.with_path(name))?;
        if !self.files.iter().any(|(n, _)| n == name) {
            self.files.push((name.to_string(), file));
        }
        Ok(bytes)
    }

    pub fn text(&mut self, name: &str) -> Result<String, Error> {
        String::from_utf8(self.bytes(name)?).map_err(|e| decode_error(format!("{name} is not UTF-8 text: {e}")))
    }
}

/// A file a level was read from: its asset name and, when it is a file on
/// disk, its path (for hot reload).
pub(crate) type ReadFile = (String, Option<PathBuf>);

impl Level {
    /// Reads `path`, telling the format by its extension: `.tmx` and `.tmj`
    /// (or other `.json`) are Tiled maps, `.ldtk` LDtk projects. Also
    /// returns the files read and where they are on disk.
    pub(crate) fn read(assets: &Assets, path: &str, options: &LevelOptions) -> Result<(Level, Vec<ReadFile>), Error> {
        let mut reader = Reader {
            assets,
            files: Vec::new(),
        };
        let text = reader.text(path)?;
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let level = match ext.as_str() {
            "tmx" => super::tiled::read_tmx(&text, path, &mut reader),
            "tmj" | "json" => super::tiled::read_tmj(&text, path, &mut reader),
            "ldtk" => super::ldtk::read(&text, path, options.level.as_deref(), &mut reader),
            _ => Err(Error::new(
                ErrorKind::Unsupported,
                format!("{path}: not a level file Ponko reads (.tmx, .tmj, .json or .ldtk)"),
            )),
        };
        // Its tilesets' pictures follow the limits of the source the level file came from.
        let limits = assets.asset_sources.image_limits();
        let in_source = |f: &dyn Fn() -> Result<(), Error>| match assets.asset_sources.locate(path) {
            Some(origin) => limits.scope(&origin, f),
            None => f(),
        };
        let mut level = level
            .and_then(|level| in_source(&|| level.check_sizes()).map(|()| level))
            .map_err(|e| e.context(path).with_path(path))?;
        level.files = reader.files.iter().map(|(n, _)| n.clone()).collect();
        Ok((level, reader.files))
    }

    /// Fails with [`ErrorKind::Limit`] for sizes that would allocate
    /// without bound once the level is spawned: a tile layer of more than
    /// [`MAX_LAYER_CELLS`] cells, a tileset of more than
    /// [`MAX_TILESET_TILES`] tiles, or tiles or a tileset sheet past the
    /// image size limit. A level file is a few bytes of text for any of
    /// those. Fails with [`ErrorKind::Decode`] for places that are no numbers.
    fn check_sizes(&self) -> Result<(), Error> {
        let limit = |message: String| Error::new(ErrorKind::Limit, message);
        for layer in &self.layers {
            if !layer.offset.is_finite() || !layer.parallax.is_finite() {
                return Err(decode_error(format!(
                    "layer {:?} has an offset or parallax out of range",
                    layer.name
                )));
            }
            if let LayerKind::Objects(objects) = &layer.kind
                && let Some(o) = objects.iter().find(|o| !o.position.is_finite())
            {
                return Err(decode_error(format!(
                    "object {} of layer {:?} is at a place out of range",
                    o.id, layer.name
                )));
            }
            if let LayerKind::Tiles(tiles) = &layer.kind {
                let cells = u64::from(tiles.size.x) * u64::from(tiles.size.y);
                if cells > MAX_LAYER_CELLS {
                    return Err(limit(format!(
                        "layer {:?} is {} x {} cells, more than the {MAX_LAYER_CELLS} a layer may have",
                        layer.name, tiles.size.x, tiles.size.y
                    )));
                }
            }
        }
        for set in &self.tilesets {
            if set.count > MAX_TILESET_TILES {
                return Err(limit(format!(
                    "tileset {:?} has {} tiles, more than {MAX_TILESET_TILES}",
                    set.name, set.count
                )));
            }
            let what = format!("tileset {:?}", set.name);
            let (tw, th) = (u64::from(set.tile_size.x), u64::from(set.tile_size.y));
            crate::assets::check_image_size(tw, th, &set.image, &what)?;
            if set.margin != 0 || set.spacing != 0 {
                // Its tiles are copied next to each other into a sheet.
                let columns = u64::from(set.columns.max(1));
                let rows = u64::from(set.count).div_ceil(columns).max(1);
                crate::assets::check_image_size(columns * tw, rows * th, &set.image, &what)?;
            }
        }
        Ok(())
    }

    /// Whether layer `index` is drawn sorted by y.
    fn sorts_y(&self, index: usize) -> bool {
        let layer = self.layers.get(index);
        layer.is_some_and(|l| l.properties.bool("y_sort") == Some(true))
    }

    /// The layers below the objects' layer count down from `options.z`,
    /// those above up: the `z` of layer `index`. Neighbours sorted by y share
    /// one.
    pub(super) fn layer_z(&self, index: usize, options: &LevelOptions) -> f32 {
        let objects = self
            .layers
            .iter()
            .position(|l| matches!(l.kind, LayerKind::Objects(_)))
            .unwrap_or(self.layers.len().saturating_sub(1));
        let mut index = index;
        if self.sorts_y(index) {
            let from = (0..index)
                .rev()
                .take_while(|&i| self.sorts_y(i))
                .last()
                .unwrap_or(index);
            let to = (index..self.layers.len())
                .take_while(|&i| self.sorts_y(i))
                .last()
                .unwrap_or(index);
            index = if (from..=to).contains(&objects) { objects } else { from };
        }
        options.z + index as f32 - objects as f32
    }

    /// The `z` of map number `i` of layer `index`: just above the one before,
    /// but one with it where they are sorted by y.
    pub(super) fn map_z(&self, index: usize, options: &LevelOptions, i: usize) -> f32 {
        let step = if self.sorts_y(index) { 0.0 } else { 1e-3 };
        self.layer_z(index, options) + i as f32 * step
    }

    /// Where the tiles of tileset `set` are drawn in the cells of `tiles`.
    pub(super) fn tile_place(&self, set: u16, tiles: &TileLayer) -> Rect {
        self.tilesets[usize::from(set)].image_rect(tiles.cell_size, tiles.tile_pivot)
    }

    /// An empty map for the tiles of tileset `set` on `layer`.
    pub(super) fn tile_map(
        &self,
        layer: &Layer,
        tiles: &TileLayer,
        set: u16,
        sheet: SpriteSheet,
        parallax_origin: Vec2,
    ) -> TileMap {
        let mut map = TileMap::new(sheet, tiles.size.x, tiles.size.y);
        let cell = tiles.cell_size;
        map.tile_size = cell;
        map.shape = self.shape;
        let image = self.tile_place(set, tiles);
        let set = &self.tilesets[usize::from(set)];
        // Turned tiles don't fill cells that aren't square.
        let fills = Rect {
            min: Vec2::ZERO,
            max: cell,
        };
        if image != fills || cell.x != cell.y {
            map.image_rect = Some(image);
        }
        map.order = self.tile_order;
        map.parallax = layer.parallax;
        map.parallax_origin = parallax_origin;
        map.color = layer.color();
        for (&id, tile) in &set.tiles {
            map.animations.extend(tile.animation(id));
        }
        map
    }

    pub(super) fn tile_info(&self, tileset: u16, id: u32) -> Option<&TileInfo> {
        self.tilesets.get(usize::from(tileset))?.tiles.get(&id)
    }

    /// Whether a tile's image is exactly its cell, for each tileset.
    fn cell_sized(&self, tiles: &TileLayer) -> Vec<bool> {
        let (min, max) = (Vec2::ZERO, tiles.cell_size);
        // A picture is never a diamond or a hexagon.
        let on_cell =
            |set: &Tileset| self.shape.is_square() && set.image_rect(max, tiles.tile_pivot) == Rect { min, max };
        self.tilesets.iter().map(on_cell).collect()
    }

    /// Whether a tile fills its cell for collision: a solid layer, the
    /// boolean property `solid` or `collides`, a class or tag `options`
    /// names, or a collision shape covering the whole tile (when that is the
    /// whole cell, `cell_sized`).
    fn tile_is_solid(&self, layer_solid: bool, t: &PlacedTile, cell_sized: &[bool], options: &LevelOptions) -> bool {
        if layer_solid {
            return true;
        }
        let Some(info) = self.tile_info(t.tileset, t.id) else {
            return false;
        };
        let size = self.tilesets[usize::from(t.tileset)].tile_size.as_vec2();
        info.properties.bool("solid") == Some(true)
            || info.properties.bool("collides") == Some(true)
            || tile_named(&options.solid, info)
            || cell_sized[usize::from(t.tileset)] && info.shapes.iter().any(|s| covers(s, size))
    }

    pub(super) fn layer_is_solid(layer: &Layer, options: &LevelOptions) -> bool {
        options.names_solid(&layer.name)
            || layer.properties.bool("solid") == Some(true)
            || layer.properties.bool("collides") == Some(true)
    }

    fn layer_is_one_way(layer: &Layer, options: &LevelOptions) -> bool {
        has_name(&options.one_way, &layer.name) || layer.properties.bool("one_way") == Some(true)
    }

    /// Whether a tile is solid only from above: a one-way layer, the
    /// boolean property `one_way`, or a class or tag `options` names.
    fn tile_is_one_way(&self, layer_one_way: bool, t: &PlacedTile, options: &LevelOptions) -> bool {
        layer_one_way
            || self
                .tile_info(t.tileset, t.id)
                .is_some_and(|info| info.properties.bool("one_way") == Some(true) || tile_named(&options.one_way, info))
    }

    fn layer_casts(layer: &Layer, options: &LevelOptions) -> bool {
        has_name(&options.shadows, &layer.name) || layer.properties.bool(SHADOWS) == Some(true)
    }

    /// Whether tiles like this one block light, whatever layer they are on.
    fn tile_casts(info: &TileInfo, options: &LevelOptions) -> bool {
        info.properties.bool(SHADOWS) == Some(true) || tile_named(&options.shadows, info)
    }

    /// What blocks light in tile layer `index`, for a map with the tiles of
    /// `tileset`: the tiles, and the cells with such an IntGrid value.
    pub(super) fn map_shadows(&self, layer: &Layer, tileset: u16, options: &LevelOptions) -> Option<TileShadows> {
        if Self::layer_casts(layer, options) {
            return Some(TileShadows::all());
        }
        let set = &self.tilesets[usize::from(tileset)];
        let mut tiles = set.tiles.iter().filter(|(_, info)| Self::tile_casts(info, options));
        let tiles: Vec<u16> = tiles.by_ref().filter_map(|(&id, _)| u16::try_from(id).ok()).collect();
        let cells: Vec<u32> = Self::casting_values(layer, options).collect();
        (!tiles.is_empty() || !cells.is_empty()).then(|| TileShadows::of(tiles).and_cells(cells))
    }

    /// The cells of a layer whose IntGrid value blocks light.
    fn casting_values<'a>(layer: &'a Layer, options: &'a LevelOptions) -> impl Iterator<Item = u32> + 'a {
        let grid = match &layer.kind {
            LayerKind::Tiles(tiles) => Some(tiles),
            _ => None,
        };
        let all = Self::layer_casts(layer, options);
        let cells = grid
            .into_iter()
            .flat_map(|t| t.int_grid.iter().zip(0u32..).map(move |(v, i)| (t, v, i)));
        cells.filter_map(move |(t, value, cell)| {
            let named = || {
                t.int_grid_names
                    .get(value)
                    .is_some_and(|n| has_name(&options.shadows, n))
            };
            (*value != 0 && (all || named())).then_some(cell)
        })
    }

    /// The cells of a layer that block light and show no tile of a map: with
    /// an IntGrid value alone, or on a hidden layer.
    fn unseen_shadows(&self, layer: &Layer, options: &LevelOptions) -> Vec<bool> {
        let LayerKind::Tiles(tiles) = &layer.kind else {
            return Vec::new();
        };
        let mut cells = vec![false; (tiles.size.x * tiles.size.y) as usize];
        for cell in Self::casting_values(layer, options) {
            if let Some(casts) = cells.get_mut(cell as usize) {
                *casts = true;
            }
        }
        let all = Self::layer_casts(layer, options);
        for t in &tiles.tiles {
            if t.cell.x >= tiles.size.x || t.cell.y >= tiles.size.y {
                continue;
            }
            let casts = || {
                self.tile_info(t.tileset, t.id)
                    .is_some_and(|info| Self::tile_casts(info, options))
            };
            let cell = (t.cell.y * tiles.size.x + t.cell.x) as usize;
            // Shown, its map knows.
            cells[cell] = !layer.visible && (cells[cell] || all || casts());
        }
        cells
    }

    /// The shape an object blocks light with, before its `scale`.
    fn object_shadow(&self, layer: &Layer, o: &LevelObject, scale: Vec2, options: &LevelOptions) -> Option<Occluder2D> {
        let of_tile = |(set, id, _)| {
            self.tile_info(set, id)
                .is_some_and(|info| Self::tile_casts(info, options))
        };
        if !Self::layer_casts(layer, options)
            && o.properties.bool(SHADOWS) != Some(true)
            && !o.tile.is_some_and(of_tile)
        {
            return None;
        }
        let half = o.size * 0.5 / scale.abs().max(Vec2::splat(1e-6));
        Some(match &o.shape {
            ObjectShape::Rect => Occluder2D::rect(half * 2.0),
            ObjectShape::Ellipse => {
                let sides = (0..24).map(|i| Vec2::from_angle(i as f32 * std::f32::consts::TAU / 24.0) * half);
                Occluder2D::polygon(&sides.collect::<Vec<_>>())
            }
            ObjectShape::Polygon(points) => Occluder2D::polygon(points),
            ObjectShape::Polyline(points) => Occluder2D::path(points),
            ObjectShape::Point => return None,
        })
    }

    /// The collision layer of a map layer's colliders, by its property or
    /// its name in `options`.
    fn layer_collides_as<'a>(layer: &'a Layer, options: &'a LevelOptions) -> Option<&'a str> {
        let own = layer.properties.str(COLLISION_LAYER);
        own.or_else(|| options.collision_layer_of(&layer.name))
    }

    /// The same for a tile, which knows better than its layer.
    fn tile_collides_as<'a>(&'a self, t: &PlacedTile, options: &'a LevelOptions) -> Option<&'a str> {
        let info = self.tile_info(t.tileset, t.id)?;
        let named = || {
            let mut names = std::iter::once(&info.class).chain(&info.tags);
            names.find_map(|name| options.collision_layer_of(name))
        };
        info.properties.str(COLLISION_LAYER).or_else(named)
    }

    /// Whether a one-way tile has shapes that say which part of it holds: a
    /// thin plank at its top.
    fn has_partial_shapes(&self, t: &PlacedTile, cell_sized: &[bool]) -> bool {
        let set = usize::from(t.tileset);
        let size = self.tilesets[set].tile_size.as_vec2();
        let full = |s| cell_sized[set] && covers(s, size);
        self.tile_info(t.tileset, t.id)
            .is_some_and(|info| !info.shapes.is_empty() && !info.shapes.iter().any(full))
    }

    /// The objects of a solid (or `one_way`) object layer that collide: all
    /// but those that become a prefab, which brings its own collider.
    fn colliding_objects<'a>(
        layer: &'a Layer,
        options: &'a LevelOptions,
        one_way: bool,
    ) -> impl Iterator<Item = &'a LevelObject> {
        let ledge = Self::layer_is_one_way(layer, options);
        let objects = match &layer.kind {
            LayerKind::Objects(objects) if ledge == one_way && (ledge || Self::layer_is_solid(layer, options)) => {
                objects.as_slice()
            }
            _ => &[],
        };
        let prefab = |o: &LevelObject| o.properties.str("prefab").is_some() || options.prefab_of(o).is_some();
        objects.iter().filter(move |o| !prefab(o))
    }

    /// The rectangle of an object that is one, upright, and not the shapes
    /// drawn on a tile.
    fn upright_rect(&self, o: &LevelObject) -> Option<Rect> {
        let shaped = |(set, id, _)| self.tile_info(set, id).is_some_and(|t| !t.shapes.is_empty());
        let plain = o.shape == ObjectShape::Rect && o.rotation == 0.0 && !o.tile.is_some_and(shaped);
        (plain && o.size.min_element() > 0.0 && o.size.is_finite() && o.position.is_finite()).then(|| Rect {
            min: o.position - o.size * 0.5,
            max: o.position + o.size * 0.5,
        })
    }

    /// What to tell about the names in `wanted`, each with the method that
    /// was given it, that this level has nothing for.
    fn unknown_names<'a>(&self, wanted: impl IntoIterator<Item = (&'static str, &'a String)>) -> Vec<String> {
        let mut known: Vec<&str> = Vec::new();
        for layer in &self.layers {
            match &layer.kind {
                LayerKind::Tiles(tiles) => {
                    known.push(&layer.name);
                    known.extend(tiles.int_grid_names.values().map(String::as_str));
                }
                LayerKind::Objects(_) => known.push(&layer.name),
                LayerKind::Image(_) => {}
            }
        }
        for info in self.tilesets.iter().flat_map(|set| set.tiles.values()) {
            known.push(&info.class);
            known.extend(info.tags.iter().map(String::as_str));
        }
        let mut out = Vec::new();
        for (method, name) in wanted {
            if known.iter().any(|k| k.eq_ignore_ascii_case(name)) {
                continue;
            }
            let image = |l: &&Layer| l.name.eq_ignore_ascii_case(name) && matches!(l.kind, LayerKind::Image(_));
            let why = if self.layers.iter().any(|l| image(&l)) {
                "is an image layer, which has no tiles or objects".to_string()
            } else {
                let close = crate::suggest::suggestions(name, &known);
                let hint = close
                    .first()
                    .map(|c| format!("; did you mean `{c}`?"))
                    .unwrap_or_default();
                format!("is no layer, IntGrid value, tile class or tag{hint}")
            };
            out.push(format!("LevelOptions::{method}: `{name}` {why}"));
        }
        out
    }

    /// The solid parts of the level as rectangles in level pixels, merged
    /// into few per layer (see [`LevelOptions`] for what is solid). For
    /// your own collision; with the `physics` feature
    /// [`Ctx::spawn_level`] makes colliders of them.
    ///
    /// Tiles with collision shapes that don't cover them are left out
    /// here, and so is what isn't an upright rectangle on a solid object
    /// layer; spawned levels give such shapes their own colliders. One-way
    /// tiles are in [`one_way_rects`](Self::one_way_rects).
    ///
    /// Of an isometric or hexagonal map they are the boxes around the cells.
    #[must_use]
    pub fn solid_rects(&self, options: &LevelOptions) -> Vec<Rect> {
        self.solid_areas(options, false, None)
            .into_iter()
            .map(|(area, ..)| area.rect)
            .collect()
    }

    /// The parts of the level that hold only from above, as
    /// [`solid_rects`](Self::solid_rects) gives the solid ones: one
    /// rectangle for each run of such tiles in a row.
    #[must_use]
    pub fn one_way_rects(&self, options: &LevelOptions) -> Vec<Rect> {
        self.solid_areas(options, true, None)
            .into_iter()
            .map(|(area, ..)| area.rect)
            .collect()
    }

    /// What a tile is made of: its class.
    fn tile_surface(&self, t: &PlacedTile) -> &str {
        self.tile_info(t.tileset, t.id).map_or("", |info| &info.class)
    }

    /// The solid areas with the collision layer and the surface of each and
    /// the index of the layer it is from; of layer `only`, or of all.
    fn solid_areas<'a>(
        &'a self,
        options: &'a LevelOptions,
        one_way: bool,
        only: Option<usize>,
    ) -> Vec<(Area, SolidKind<'a>, usize)> {
        let mut out = Vec::new();
        for (index, layer) in self.layers.iter().enumerate() {
            if only.is_some_and(|only| only != index) {
                continue;
            }
            let layer_as = Self::layer_collides_as(layer, options);
            for o in Self::colliding_objects(layer, options, one_way) {
                if let Some(Rect { min, max }) = self.upright_rect(o) {
                    let (min, max) = (min + layer.offset, max + layer.offset);
                    let name = o.properties.str(COLLISION_LAYER).or(layer_as);
                    let corners = Vec::new();
                    out.push((
                        Area {
                            rect: Rect { min, max },
                            corners,
                        },
                        (name, o.class.as_str()),
                        index,
                    ));
                }
            }
            let LayerKind::Tiles(tiles) = &layer.kind else {
                continue;
            };
            let mut does = Does::new(self, layer, tiles, options);
            let (w, h) = (tiles.size.x, tiles.size.y);
            let area = |cells| Area::new(self.shape, cells, tiles.cell_size).moved(layer.offset);
            // The collision layers and surfaces met, and for each cell the
            // number of its own, from 1; 0 for nothing there.
            let mut kinds: Vec<SolidKind> = Vec::new();
            let mut picked = Vec::new();
            for t in &tiles.tiles {
                let does = does.tile(t);
                if does.fills && does.ledge == one_way && t.cell.x < w && t.cell.y < h {
                    if picked.is_empty() {
                        picked = vec![0; (w * h) as usize];
                    }
                    let name = (self.tile_collides_as(t, options).or(layer_as), self.tile_surface(t));
                    if t.offset != IVec2::ZERO {
                        let cell = area([t.cell.x, t.cell.y, 1, 1]);
                        out.push((cell.moved(t.offset.as_vec2()), name, index));
                        continue;
                    }
                    picked[(t.cell.y * w + t.cell.x) as usize] = kind(&mut kinds, name);
                }
            }
            for (i, &v) in tiles.int_grid.iter().enumerate() {
                let name = tiles.int_grid_names.get(&v);
                let ledge = does.layer_one_way || name.is_some_and(|n| has_name(&options.one_way, n));
                let fills = ledge || does.layer_solid || name.is_some_and(|n| options.names_solid(n));
                if v != 0 && fills && ledge == one_way && i < (w * h) as usize {
                    if picked.is_empty() {
                        picked = vec![0; (w * h) as usize];
                    }
                    // Of the tile there, if one is solid too, else its own name.
                    let made_of = match picked[i] as usize {
                        0 => name.map_or("", String::as_str),
                        there => kinds[there - 1].1,
                    };
                    let name = name.and_then(|n| options.collision_layer_of(n));
                    picked[i] = kind(&mut kinds, (name.or(layer_as), made_of));
                }
            }
            for (k, &name) in kinds.iter().enumerate() {
                let picked = |x, y| picked[(y * w + x) as usize] == k as u32 + 1;
                let all = merge_shaped(self.shape, [w, h], one_way, picked);
                out.extend(all.into_iter().map(|cells| (area(cells), name, index)));
            }
        }
        out
    }
}

/// What a kind of tile does on a layer.
#[derive(Clone, Copy)]
struct Tile {
    /// It holds only from above.
    ledge: bool,
    /// All of its cell is solid, or holds.
    fills: bool,
}

/// What the tiles of a layer do, worked out once for each kind: a layer can
/// have millions of them.
struct Does<'a> {
    level: &'a Level,
    options: &'a LevelOptions,
    layer_solid: bool,
    layer_one_way: bool,
    cell_sized: Vec<bool>,
    /// By tileset and tile.
    known: Vec<Vec<Option<Tile>>>,
}

impl<'a> Does<'a> {
    fn new(level: &'a Level, layer: &Layer, tiles: &TileLayer, options: &'a LevelOptions) -> Self {
        Self {
            level,
            options,
            layer_solid: Level::layer_is_solid(layer, options),
            layer_one_way: Level::layer_is_one_way(layer, options),
            cell_sized: level.cell_sized(tiles),
            known: vec![Vec::new(); level.tilesets.len()],
        }
    }

    fn tile(&mut self, t: &PlacedTile) -> Tile {
        let (known, id) = (&self.known[usize::from(t.tileset)], t.id as usize);
        if let Some(Some(tile)) = known.get(id) {
            return *tile;
        }
        let ledge = self.level.tile_is_one_way(self.layer_one_way, t, self.options);
        let fills = if ledge {
            !self.level.has_partial_shapes(t, &self.cell_sized)
        } else {
            self.level
                .tile_is_solid(self.layer_solid, t, &self.cell_sized, self.options)
        };
        let tile = Tile { ledge, fills };
        if t.id < MAX_TILESET_TILES {
            let known = &mut self.known[usize::from(t.tileset)];
            if known.len() <= id {
                known.resize(id + 1, None);
            }
            known[id] = Some(tile);
        }
        tile
    }
}

/// Joins rectangles of the same kind and height that stand side by side.
#[cfg(feature = "physics")]
fn join_rows<K: Copy + PartialOrd>(mut rects: Vec<(K, Rect)>) -> Vec<(K, Rect)> {
    let key = |(kind, r): &(K, Rect)| (*kind, r.min.y, r.max.y, r.min.x);
    rects.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<(K, Rect)> = Vec::with_capacity(rects.len());
    for (kind, r) in rects {
        match out.last_mut() {
            Some((k, last))
                if *k == kind && (last.min.y, last.max.y) == (r.min.y, r.max.y) && r.min.x <= last.max.x + 0.01 =>
            {
                last.max.x = last.max.x.max(r.max.x);
            }
            _ => out.push((kind, r)),
        }
    }
    out
}

/// Whether collision shape `s` covers a whole `size` tile.
fn covers(s: &LevelObject, size: Vec2) -> bool {
    s.shape == ObjectShape::Rect
        && s.rotation == 0.0
        && (s.position - s.size * 0.5).abs().max_element() < 0.5
        && (s.size - size).abs().max_element() < 0.5
}

impl Assets {
    /// Reads an LDtk project's worlds and level placements without loading
    /// the separate level files or any textures. Use a level's iid with
    /// [`LevelOptions::level`] to select it unambiguously.
    ///
    /// # Errors
    ///
    /// Returns an asset error if the project is missing, unreadable, or
    /// cannot be decoded as LDtk.
    pub fn load_ldtk_worlds(&self, path: &str) -> Result<Vec<LdtkWorld>, Error> {
        let (_, input) = self.read_text(path)?;
        super::ldtk::read_worlds(&input).map_err(|e| e.context(path).with_path(path))
    }

    /// Reads the level at `path` (Tiled `.tmx` / `.tmj`, LDtk `.ldtk`) and
    /// the files it uses, without spawning anything: for tools, or to read
    /// a level's data your own way. See [`Level`] for what is read.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) -> Result<(), Error> {
    /// let level = ctx.assets.load_level("levels/one.tmx", &ponko::tilemap::LevelOptions::default())?;
    /// for layer in &level.layers {
    ///     println!("{}", layer.name);
    /// }
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`] if a file is missing,
    /// [`Unsupported`](ErrorKind::Unsupported) for a format or feature
    /// Ponko doesn't read, [`Decode`](ErrorKind::Decode) for a broken file.
    /// The error's path is `path`.
    pub fn load_level(&self, path: &str, options: &LevelOptions) -> Result<Level, Error> {
        let _loading = crate::slow_frames::loading("load_level", path);
        Level::read(self, path, options).map(|(level, _)| level)
    }
}

/// How a tileset with a margin or spacing is cut: what a texture its tiles
/// are packed into depends on, besides the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TilePacking {
    tile: UVec2,
    columns: u32,
    count: u32,
    margin: u32,
    spacing: u32,
}

impl TilePacking {
    /// `image`'s tiles side by side: width, height and RGBA8 pixels.
    fn pack(&self, image: &crate::assets::Image) -> (u32, u32, Vec<u8>) {
        let UVec2 { x: tw, y: th } = self.tile;
        let columns = self.columns.max(1);
        let rows = self.count.div_ceil(columns).max(1);
        let (w, h) = (columns * tw, rows * th);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for i in 0..self.count {
            let (cx, cy) = (i % columns, i / columns);
            // Past any image when the numbers are.
            let at = |cell: u32, tile: u32| {
                let step = tile.saturating_add(self.spacing);
                self.margin.saturating_add(cell.saturating_mul(step))
            };
            let (sx, sy) = (at(cx, tw), at(cy, th));
            for row in 0..th {
                let (src_y, dst_y) = (sy.saturating_add(row), cy * th + row);
                if src_y >= image.height || sx.saturating_add(tw) > image.width {
                    continue;
                }
                let src = ((src_y * image.width + sx) * 4) as usize;
                let dst = ((dst_y * w + cx * tw) * 4) as usize;
                let len = (tw * 4) as usize;
                rgba[dst..dst + len].copy_from_slice(&image.rgba[src..src + len]);
            }
        }
        (w, h, rgba)
    }
}

/// `set`'s texture, its tiles packed side by side (GPU sampling would show
/// the gaps). Like a texture loaded by name, every level shares it and it
/// stays until the game frees it.
fn packed_texture(ctx: &mut Ctx, set: &Tileset, picture: &str) -> Result<crate::texture::Texture, Error> {
    let packing = TilePacking {
        tile: set.tile_size,
        columns: set.columns,
        count: set.count,
        margin: set.margin,
        spacing: set.spacing,
    };
    let origin = ctx.assets.asset_sources.locate(picture);
    let key = origin.map(|origin| (origin, packing));
    if let Some(texture) = key.as_ref().and_then(|key| ctx.gfx.packed_tilesets.get(key)) {
        return Ok(*texture);
    }
    let what = format!("tileset {} image \"{}\"", set.name, picture);
    let image = ctx
        .assets
        .load_with(picture, |bytes| crate::assets::decode_image(bytes, picture, &what))?;
    // Past any image when the numbers are.
    let step = set.tile_size.x.saturating_add(set.spacing);
    let across = set.columns.saturating_mul(step).saturating_add(set.margin);
    if picture != set.image && image.width.saturating_add(set.spacing) < across {
        return Err(other_layout(set, picture, image.width, image.height));
    }
    let (w, h, rgba) = packing.pack(&image);
    let texture = ctx.gfx.create_texture(w, h, &rgba);
    ctx.gfx
        .asset_ledger
        .own(crate::inventory::AssetClass::Texture, texture.id, picture);
    if let Some(key) = key {
        if let Origin::File(file) = &key.0 {
            let asset = Asset::PackedTileset(texture, packing);
            ctx.assets.watcher.watch(picture, file.clone(), asset);
        }
        ctx.gfx.packed_tilesets.insert(key, texture);
    }
    Ok(texture)
}

/// Packs the changed image of a tileset into its texture again.
pub(crate) fn repack(
    gfx: &mut crate::gfx::Graphics,
    texture: crate::texture::Texture,
    packing: TilePacking,
    image: &crate::assets::Image,
) {
    let (_, _, rgba) = packing.pack(image);
    gfx.update_texture(texture, &rgba);
}

/// How far a map's tiles stick out over the rows above them. The maps of a
/// layer go just above each other, the one that does the most last.
pub(super) fn over(map: &TileMap) -> f32 {
    map.image_rect.map_or(0.0, |r| -r.min.y)
}

/// How the tiles placed on an object layer are drawn.
struct ObjectLook {
    z: f32,
    color: Color,
    parallax: Option<Parallax>,
    visible: bool,
}

/// A tileset's frames as a sheet: the image as it is, or, for images with
/// a margin or spacing, its tiles copied next to each other.
pub(crate) fn sheet_of(ctx: &mut Ctx, set: &Tileset) -> Result<SpriteSheet, Error> {
    sheet_with(ctx, set, &set.image)
}

fn other_layout(set: &Tileset, picture: &str, width: u32, height: u32) -> Error {
    decode_error(format!(
        "tileset {}: {picture} ({width} x {height}) hasn't its {} tiles where {} has them",
        set.name, set.count, set.image
    ))
}

/// The same with the image `picture` in place of the tileset's own.
pub(super) fn sheet_with(ctx: &mut Ctx, set: &Tileset, picture: &str) -> Result<SpriteSheet, Error> {
    let (tw, th) = (set.tile_size.x, set.tile_size.y);
    if tw == 0 || th == 0 {
        return Err(decode_error(format!("tileset {} has empty tiles", set.name)));
    }
    let texture = if set.margin == 0 && set.spacing == 0 {
        ctx.gfx.try_load_texture(picture)?
    } else {
        packed_texture(ctx, set, picture)?
    };
    if tw > texture.width() || th > texture.height() {
        return Err(decode_error(format!(
            "tileset {}: {tw} x {th} tiles don't fit its {} x {} image {}",
            set.name,
            texture.width(),
            texture.height(),
            picture
        )));
    }
    let sheet = SpriteSheet::new(texture, tw, th);
    if picture != set.image && (sheet.columns != set.columns || sheet.len < set.count) {
        return Err(other_layout(set, picture, texture.width(), texture.height()));
    }
    Ok(sheet)
}

/// # Tile levels
impl Ctx {
    /// Spawns the level at `path` (a Tiled `.tmx` / `.tmj` map or an LDtk
    /// `.ldtk` project) with its top-left corner at `at`, as
    /// [`spawn_level_with`](Self::spawn_level_with) with
    /// `LevelOptions::default()`.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Platformer", 800, 600)
    ///     .setup(|ctx| {
    ///         ctx.spawn_level("levels/one.tmx", Vec2::ZERO).expect("level");
    ///         |_ctx: &mut Ctx| {}
    ///     })
    ///     .run();
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Assets::load_level`], and the error of a texture or prefab
    /// that can't be loaded. Nothing is spawned then.
    pub fn spawn_level(&mut self, path: &str, at: Vec2) -> Result<Entity, Error> {
        self.spawn_level_with(path, at, LevelOptions::default())
    }

    /// Spawns the level at `path` with its top-left corner at `at`:
    ///
    /// - a root entity with a [`LevelRoot`] and a `Transform2D` at `at`;
    /// - each tile layer as [`TileMap`]s (one per tileset it uses), with
    ///   its tilesets' textures, animated and flipped tiles, offset,
    ///   parallax, opacity and tint, and a [`LevelLayer`]; layers are
    ///   stacked by `z` (see [`LevelOptions::z`]);
    /// - each object or entity as an entity with a `Transform2D` and its
    ///   [`LevelObject`]: the prefab [`LevelOptions::prefab`] names for its
    ///   class, or else a `Sprite` if it shows a tile;
    /// - with the `physics` feature, fixed colliders for the solid tiles
    ///   (see [`LevelOptions`]), merged into few rectangles, and one-way
    ///   ones for its ledges.
    ///
    /// Everything but the prefab objects carries [`NotSaved`]: world saves
    /// hold the prefab objects (the game's state), not what the file
    /// rebuilds. To load such a save, load it, then spawn the level again
    /// with [`LevelOptions::without_saved_objects`].
    ///
    /// With [hot reload](crate::game::Game::hot_reload) on, editing the
    /// level (or a tileset or template it uses) despawns what it spawned
    /// and spawns it again, in place; a file that doesn't load keeps the
    /// old level and prints why. [`Assets::reloaded_files`] lists `path`
    /// that frame.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// use ponko::tilemap::LevelOptions;
    /// # fn setup(ctx: &mut Ctx) {
    /// let options = LevelOptions::default().prefab("Coin", "prefabs/coin.json").level("Level_0");
    /// ctx.spawn_level_with("world.ldtk", Vec2::ZERO, options).expect("level");
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// As [`spawn_level`](Self::spawn_level).
    pub fn spawn_level_with(&mut self, path: &str, at: Vec2, options: LevelOptions) -> Result<Entity, Error> {
        let _loading = crate::slow_frames::loading("spawn_level", path);
        let (level, files) = self.read_map(path, &options)?;
        let ldtk_offset = ldtk_offset(&level, &options);
        let at = at + ldtk_offset;
        let entities = self
            .spawn_level_parts(&level, at, &options)
            .map_err(|e| e.with_path(path))?;
        let root = self.world.spawn((Transform2D::at(at), NotSaved));
        self.root_level(root, path, options, level, entities, files);
        Ok(root)
    }

    /// Makes `root` the root of a level that was just spawned.
    fn root_level(
        &mut self,
        root: Entity,
        path: &str,
        options: LevelOptions,
        level: Level,
        entities: Vec<Entity>,
        files: Vec<ReadFile>,
    ) {
        let sorted = (0..level.layers.len()).filter(|&i| level.sorts_y(i));
        let level_root = LevelRoot {
            by_y: sorted.map(|i| level.layer_z(i, &options)).collect(),
            path: path.to_string(),
            ldtk_offset: ldtk_offset(&level, &options),
            options,
            properties: level.properties.clone(),
            entities,
        };
        self.world.insert(root, level_root);
        self.world.insert(root, LevelCells::new(level));
        for file in files.into_iter().filter_map(|(_, file)| file) {
            self.assets.watcher.watch(path, file, Asset::Level);
        }
    }

    /// Spawns the level at `path` for the entity `root`, which is at `at`
    /// already.
    pub(super) fn spawn_level_on(
        &mut self,
        root: Entity,
        at: Vec2,
        path: &str,
        options: LevelOptions,
    ) -> Result<(), Error> {
        let (level, files) = self.read_map(path, &options)?;
        let entities = self
            .spawn_level_parts(&level, at, &options)
            .map_err(|e| e.with_path(path))?;
        self.root_level(root, path, options, level, entities, files);
        Ok(())
    }

    /// Despawns a level spawned with [`spawn_level`](Self::spawn_level),
    /// [`spawn_scene`](Self::spawn_scene) or
    /// [`enter_level`](Self::enter_level): its root and everything spawned
    /// for it, with prefabs' parts and children, and what
    /// [belongs to it](crate::prelude::BelongsToLevel). `false` if `root`
    /// isn't a level's root.
    ///
    /// A level that was entered doesn't remember what happened since:
    /// [`leave_level`](Self::leave_level) does.
    pub fn despawn_level(&mut self, root: Entity) -> bool {
        if !self.is_level(root) {
            return false;
        }
        self.despawn_with_all(root);
        true
    }

    /// Spawns `level`'s layers, objects and colliders at `at`; returns what
    /// it spawned. Despawns it all again on an error.
    fn spawn_level_parts(&mut self, level: &Level, at: Vec2, options: &LevelOptions) -> Result<Vec<Entity>, Error> {
        let mut spawned = Vec::new();
        let result = self.spawn_level_into(level, at, options, &mut spawned);
        if result.is_err() {
            for &e in &spawned {
                self.world.despawn(e);
            }
        }
        result.map(|()| spawned)
    }

    fn spawn_level_into(
        &mut self,
        level: &Level,
        at: Vec2,
        options: &LevelOptions,
        spawned: &mut Vec<Entity>,
    ) -> Result<(), Error> {
        // Sheets for the tilesets the level uses.
        let mut sheets: Vec<Option<Arc<Dressed>>> = vec![None; level.tilesets.len()];
        let mut sheet = |ctx: &mut Ctx, i: u16| -> Result<Arc<Dressed>, Error> {
            let slot = &mut sheets[usize::from(i)];
            if let Some(s) = slot {
                return Ok(s.clone());
            }
            let s = Arc::new(Dressed::new(ctx, &level.tilesets[usize::from(i)])?);
            *slot = Some(s.clone());
            Ok(s)
        };
        let parallax_origin = at + level.parallax_origin;
        let mut unknown = std::collections::BTreeMap::new();
        // The prefab objects that a loaded save brought.
        let mut saved = std::collections::HashMap::<String, Vec<Entity>>::new();
        if options.no_saved_objects {
            let name = FromLevel::level(level);
            for (e, from) in self.world.query::<(Entity, &FromLevel)>().iter() {
                if from.level == name {
                    saved.entry(from.object.clone()).or_default().push(e);
                }
            }
        }
        for (index, layer) in level.layers.iter().enumerate() {
            let z = level.layer_z(index, options);
            let info = LevelLayer::of(index, layer);
            let color = layer.color();
            let origin = at + layer.offset;
            match &layer.kind {
                LayerKind::Tiles(tiles) if layer.visible => {
                    // One map per tileset and offset, and another where
                    // tiles stack.
                    let mut maps: Vec<((u16, IVec2), TileMap)> = Vec::new();
                    for t in &tiles.tiles {
                        if t.cell.x >= tiles.size.x || t.cell.y >= tiles.size.y {
                            continue;
                        }
                        let free = maps
                            .iter()
                            .position(|(of, m)| *of == (t.tileset, t.offset) && m.get(t.cell.x, t.cell.y).is_none());
                        let i = match free {
                            Some(i) => i,
                            None => {
                                let s = sheet(self, t.tileset)?;
                                let mut map = level.tile_map(layer, tiles, t.tileset, s.sheet, parallax_origin);
                                if t.offset != IVec2::ZERO {
                                    let cell = Rect {
                                        min: Vec2::ZERO,
                                        max: tiles.cell_size,
                                    };
                                    let image = map.image_rect.get_or_insert(cell);
                                    image.min += t.offset.as_vec2();
                                    image.max += t.offset.as_vec2();
                                }
                                maps.push(((t.tileset, t.offset), map));
                                maps.len() - 1
                            }
                        };
                        let frame = u16::try_from(t.id).ok().filter(|&f| f != TileMap::EMPTY);
                        maps[i].1.set_flipped(t.cell.x, t.cell.y, frame, t.flip);
                    }
                    let over = |(of, map): &((u16, IVec2), TileMap)| of.1.y as f32 + over(map);
                    maps.sort_by(|a, b| over(a).total_cmp(&over(b)));
                    for (i, ((set, offset), mut map)) in maps.into_iter().enumerate() {
                        map.z = level.map_z(index, options, i);
                        let of = TilesOf {
                            tileset: set,
                            moved: offset != IVec2::ZERO,
                        };
                        let shadows = level.map_shadows(layer, of.tileset, options);
                        let dressed = OfTileset(sheet(self, set)?);
                        let e = self
                            .world
                            .spawn((Transform2D::at(origin), map, info.clone(), of, dressed, NotSaved));
                        spawned.push(e);
                        if let Some(shadows) = shadows {
                            self.world.insert(e, shadows);
                        }
                    }
                }
                LayerKind::Image(image) if layer.visible => {
                    let tex = self.gfx.try_load_texture(image)?;
                    let mut map = TileMap::new(SpriteSheet::new(tex, tex.width(), tex.height()), 1, 1);
                    map.set(0, 0, Some(0));
                    (map.repeat_x, map.repeat_y) = (layer.repeat_x, layer.repeat_y);
                    map.parallax = layer.parallax;
                    map.parallax_origin = parallax_origin;
                    map.color = color;
                    map.z = z;
                    spawned.push(self.world.spawn((Transform2D::at(origin), map, info.clone(), NotSaved)));
                }
                LayerKind::Objects(objects) => {
                    let parallax = (layer.parallax != Vec2::ONE).then_some(Parallax {
                        factor: layer.parallax,
                        origin: parallax_origin,
                    });
                    let look = ObjectLook {
                        z,
                        color,
                        parallax,
                        visible: layer.visible,
                    };
                    for obj in objects {
                        if cfg!(debug_assertions)
                            && !obj.class.is_empty()
                            && !self.level_classes.knows(&obj.class)
                            && !options.gives_meaning(obj)
                        {
                            *unknown.entry(obj.class.as_str()).or_default() += 1;
                        }
                        if !saved.is_empty() {
                            for e in saved.remove(&obj.key()).unwrap_or_default() {
                                self.world.insert(e, obj.clone());
                            }
                        }
                        if let Some(e) = self.spawn_level_object(level, obj, origin, &look, options, &mut sheet)? {
                            spawned.push(e);
                            let own = |t: &Transform2D| level.object_shadow(layer, obj, t.scale, options);
                            if let Some(shadow) = self.world.get::<Transform2D>(e).and_then(own) {
                                self.world.insert(e, shadow);
                            }
                            if level.ldtk.is_some() {
                                for (_, component) in options
                                    .reflected_entities
                                    .iter()
                                    .filter(|(class, _)| *class == obj.class)
                                {
                                    let fields = obj
                                        .properties
                                        .iter()
                                        .filter(|(name, _)| !matches!(*name, "iid" | "tags"))
                                        .map(|(name, value)| (name.to_owned(), value.clone()))
                                        .collect();
                                    self.world
                                        .set_json(e, component, Value::Object(fields))
                                        .map_err(|err| {
                                            Error::from(err).context(format_args!("LDtk entity {}", obj.class))
                                        })?;
                                }
                            }
                            self.apply_level_class(e, level, obj)?;
                        }
                    }
                }
                _ => {}
            }
        }
        self.level_classes.report_unknown(&unknown);
        for layer in &level.layers {
            let LayerKind::Tiles(tiles) = &layer.kind else { continue };
            let unseen = level.unseen_shadows(layer, options);
            if unseen.contains(&true) {
                let around =
                    crate::light2d::around_cells(level.shape, tiles.size, tiles.cell_size, |cell| unseen[cell]);
                let at = Transform2D::at(at + layer.offset);
                spawned.push(self.world.spawn((at, around, NotSaved)));
            }
        }
        let file = level.files.first().unwrap_or(&level.name);
        for problem in level.unknown_names(options.shadows.iter().map(|n| ("shadows", n))) {
            self.level_classes.say_once(format!("level {file}: {problem}"));
        }
        #[cfg(feature = "physics")]
        if !options.no_colliders {
            self.spawn_level_colliders(level, at, options, spawned);
        }
        Ok(())
    }

    fn spawn_level_object(
        &mut self,
        level: &Level,
        obj: &LevelObject,
        origin: Vec2,
        look: &ObjectLook,
        options: &LevelOptions,
        sheet: &mut impl FnMut(&mut Ctx, u16) -> Result<Arc<Dressed>, Error>,
    ) -> Result<Option<Entity>, Error> {
        let position = origin + obj.position;
        let own = obj.properties.str("prefab").map(str::to_string);
        let prefab = own.or_else(|| options.prefab_of(obj).cloned());
        if let Some(path) = prefab {
            // A world save holds it (it isn't `NotSaved`).
            if options.no_saved_objects {
                return Ok(None);
            }
            let e = if obj.rotation == 0.0 {
                self.spawn_prefab(&path, position)?
            } else {
                let t = Transform2D {
                    rotation: obj.rotation,
                    ..Transform2D::at(position)
                };
                self.spawn_prefab(&path, t)?
            };
            self.raise_prefab(e, look, &obj.layer);
            self.world.insert(e, obj.clone());
            self.world.insert(e, FromLevel::new(level, obj));
            return Ok(Some(e));
        }
        let transform = Transform2D {
            rotation: obj.rotation,
            ..Transform2D::at(position)
        };
        let mut transform = transform;
        let (mut sprite, mut slice) = (None, None);
        let (mut animated, mut sheet_of_tile) = (None, None);
        let mut dressed = None;
        if let Some((set, id, flip)) = obj.tile
            && obj.visible
            && look.visible
            && usize::from(set) < level.tilesets.len()
        {
            let of = sheet(self, set)?;
            let s = of.sheet;
            let set = &level.tilesets[usize::from(set)];
            let mut shown = s.sprite(id).with_z(look.z).with_color(look.color);
            let mut scale = obj.size / s.frame_size.max(Vec2::ONE);
            if let Some(picture) = obj.picture {
                let size = (picture.place.max - picture.place.min).max(Vec2::splat(1e-3));
                // The image itself: `s` may have its tiles moved together.
                shown.texture = of.image;
                shown.region = Some(picture.region);
                shown.pivot = -picture.place.min / size;
                slice = picture.slice;
                scale = if slice.is_some() {
                    Vec2::ONE
                } else {
                    size / (picture.region.max - picture.region.min).max(Vec2::ONE)
                };
            }
            sprite = Some(shown);
            dressed = Some(OfTileset(of));
            if set.keeps_aspect {
                scale = Vec2::splat(scale.min_element());
            }
            animated = set.tiles.get(&id).and_then(|tile| tile.animation(id));
            if animated.is_some() {
                sheet_of_tile = Some(s);
            }
            if flip & TileMap::FLIP_X != 0 {
                scale.x = -scale.x;
            }
            if flip & TileMap::FLIP_Y != 0 {
                scale.y = -scale.y;
            }
            transform.scale = scale;
        }
        let e = self.world.spawn((transform, obj.clone(), NotSaved));
        // Something to go along.
        match &obj.shape {
            ObjectShape::Polyline(points) => {
                self.world.insert(e, Path::straight(points.iter().copied()));
            }
            ObjectShape::Polygon(points) => {
                self.world.insert(e, Path::straight(points.iter().copied()).closed());
            }
            _ => {}
        }
        if let Some(sprite) = sprite {
            self.world.insert(e, sprite);
            if let Some(dressed) = dressed {
                self.world.insert(e, dressed);
            }
            if let Some(slice) = slice {
                self.world.insert(e, slice);
            }
            if let Some(parallax) = look.parallax {
                self.world.insert(e, parallax);
            }
        }
        if let (Some(animation), Some(sheet)) = (animated, sheet_of_tile) {
            self.world.insert(e, AnimatedTile { sheet, animation });
        }
        Ok(Some(e))
    }

    /// Puts what the prefab at `root` draws on the layer it was placed on:
    /// that much further up, and following the camera as the layer does.
    fn raise_prefab(&mut self, root: Entity, look: &ObjectLook, layer: &str) {
        let z = look.z;
        let mut left_behind = false;
        let mut members = vec![root];
        if let Some(parts) = self.world.get::<PrefabParts>(root) {
            members.extend(&parts.0);
        }
        for e in members {
            if let Some(sprite) = self.world.get_mut::<Sprite>(e) {
                sprite.z += z;
            }
            if let Some(map) = self.world.get_mut::<TileMap>(e) {
                map.z += z;
                if let Some(parallax) = look.parallax
                    && map.parallax == Vec2::ONE
                {
                    (map.parallax, map.parallax_origin) = (parallax.factor, parallax.origin);
                }
            }
            if let Some(parallax) = look.parallax
                && self.world.has::<Sprite>(e)
                && !self.world.has::<Parallax>(e)
            {
                self.world.insert(e, parallax);
            }
            if let Some(emitter) = self.world.get_mut::<ParticleEmitter2D>(e) {
                emitter.settings.z += z;
                left_behind = true;
            }
            if let Some(skeleton) = self.world.get_mut::<Skeleton>(e) {
                skeleton.z += z;
                left_behind = true;
            }
        }
        if left_behind && look.parallax.is_some() {
            self.level_classes.say_once(format!(
                "object layer `{layer}` has parallax: particles and skeletons of the prefabs on it stay in the world, \
                 only sprites and tiles follow it"
            ));
        }
    }

    /// Fixed colliders: merged rectangles for the solid and the one-way
    /// cells, the collision shapes of tiles whose shapes don't cover them,
    /// and what is drawn on solid object layers.
    #[cfg(feature = "physics")]
    fn spawn_level_colliders(&mut self, level: &Level, at: Vec2, options: &LevelOptions, spawned: &mut Vec<Entity>) {
        let file = level.files.first().unwrap_or(&level.name);
        let wanted = (options.solid.iter().map(|n| ("solid", n)))
            .chain(options.one_way.iter().map(|n| ("one_way", n)))
            .chain(options.collision_layers.iter().map(|(n, _)| ("collision_layer", n)));
        for problem in level.unknown_names(wanted) {
            self.level_classes.say_once(format!("level {file}: {problem}"));
        }
        for body in self.level_bodies(level, at, options, None) {
            spawned.push(self.spawn_level_body(body));
        }
    }

    #[cfg(feature = "physics")]
    pub(super) fn spawn_level_body(&mut self, (transform, collider, surface, of): LevelBody) -> Entity {
        let body = crate::physics::RigidBody::fixed();
        let e = self.world.spawn((transform, body, collider, of, NotSaved));
        if !surface.is_empty() {
            self.world.insert(e, crate::collision::Surface::new(surface));
        }
        e
    }

    /// The colliders of layer `only` of the level, or of all of it.
    #[cfg(feature = "physics")]
    pub(super) fn level_bodies(
        &mut self,
        level: &Level,
        at: Vec2,
        options: &LevelOptions,
        only: Option<usize>,
    ) -> Vec<LevelBody> {
        use super::classes::LevelClasses;
        use super::shapes::{self, Piece, Placed};
        use crate::collision::CollisionLayer;
        use crate::physics::Collider;
        use glam::Affine2;
        use std::rc::Rc;
        let mut bodies = Vec::new();
        let on = |name: Option<&str>| name.map_or_else(CollisionLayer::default, CollisionLayer::from);
        for one_way in [false, true] {
            for (area, (name, made_of), layer) in level.solid_areas(options, one_way, only) {
                let (transform, _, collider) = area.body(at);
                let collider = Collider {
                    one_way: one_way.then_some(Vec2::NEG_Y),
                    ..collider.layer(on(name))
                };
                bodies.push((transform, collider, made_of.into(), BodyOf(layer)));
            }
        }
        let file = level.files.first().unwrap_or(&level.name);
        let mut spawn =
            |layer: usize, transform: Transform2D, collider: Collider, ledge: bool, (name, made_of): (_, &str)| {
                let collider = Collider {
                    // Up in the world, whichever way the shape is turned.
                    one_way: ledge.then(|| Vec2::from_angle(-transform.rotation).rotate(Vec2::NEG_Y)),
                    ..collider.layer(on(name))
                };
                bodies.push((transform, collider, made_of.into(), BodyOf(layer)));
            };
        // The shapes drawn on a tile, cut into colliders when it is first met.
        let mut cuts: BTreeMap<(u16, u32), Rc<[Piece]>> = BTreeMap::new();
        let mut cut_tile = |says: &mut LevelClasses, set: u16, id: u32| -> Rc<[Piece]> {
            let cut = cuts.entry((set, id)).or_insert_with(|| {
                let shapes = level.tile_info(set, id).map_or(&[][..], |info| &info.shapes);
                let mut pieces = Vec::new();
                for shape in shapes {
                    match shapes::cut(shape) {
                        Ok(cut) => pieces.extend(cut),
                        Err(why) => says.say_once(format!(
                            "level {file}: tileset {:?}, tile {id}: a collision shape is left out: {why}",
                            level.tilesets[usize::from(set)].name
                        )),
                    }
                }
                pieces.into()
            });
            Rc::clone(cut)
        };
        let mut placed = Vec::new();
        for (index, layer) in level.layers.iter().enumerate() {
            if only.is_some_and(|only| only != index) {
                continue;
            }
            let layer_as = Level::layer_collides_as(layer, options);
            for ledge in [false, true] {
                for o in Level::colliding_objects(layer, options, ledge) {
                    if level.upright_rect(o).is_some() {
                        continue; // as above
                    }
                    let mut pieces: Rc<[Piece]> = Rc::new([]);
                    let mut to = Affine2::from_translation(at + layer.offset);
                    if let Some((set, id, flip)) = o.tile {
                        pieces = cut_tile(&mut self.level_classes, set, id);
                        if !pieces.is_empty() {
                            let (min, max) = (o.size * -0.5, o.size * 0.5);
                            let size = level.tilesets[usize::from(set)].tile_size.as_vec2().max(Vec2::ONE);
                            to = to
                                * Affine2::from_angle_translation(o.rotation, o.position)
                                * super::image_to_cell(size, Rect { min, max }, flip, TileShape::Square);
                        }
                    }
                    if pieces.is_empty() {
                        match shapes::cut(o) {
                            Ok(cut) => pieces = cut.into(),
                            Err(why) => self.level_classes.say_once(format!(
                                "level {file}: object {} of the solid layer {:?} is left out: {why}",
                                o.id, layer.name
                            )),
                        }
                    }
                    let name = (o.properties.str(COLLISION_LAYER).or(layer_as), o.class.as_str());
                    pieces.iter().for_each(|piece| piece.place(&to, &mut placed));
                    for (transform, collider) in placed.drain(..).map(Placed::body) {
                        spawn(index, transform, collider, ledge, name);
                    }
                }
            }
            let LayerKind::Tiles(tiles) = &layer.kind else {
                continue;
            };
            let mut does = Does::new(level, layer, tiles, options);
            // Upright rectangles, to join the ones side by side: a body that
            // slides along doesn't catch on an edge between two tiles.
            let mut flat: Vec<((bool, SolidKind), Rect)> = Vec::new();
            for t in &tiles.tiles {
                let shapeless = level
                    .tile_info(t.tileset, t.id)
                    .is_none_or(|info| info.shapes.is_empty());
                if shapeless || t.cell.x >= tiles.size.x || t.cell.y >= tiles.size.y {
                    continue;
                }
                let Tile { ledge, fills } = does.tile(t);
                if fills {
                    continue; // its cell, as above
                }
                let set = &level.tilesets[usize::from(t.tileset)];
                let image = set.image_rect(tiles.cell_size, tiles.tile_pivot);
                let size = set.tile_size.as_vec2().max(Vec2::ONE);
                let corner = level.shape.corner(t.cell.as_ivec2(), tiles.cell_size);
                let cell = layer.offset + corner + t.offset.as_vec2();
                let to = Affine2::from_translation(at + cell) * super::image_to_cell(size, image, t.flip, level.shape);
                let name = (level.tile_collides_as(t, options).or(layer_as), level.tile_surface(t));
                for piece in cut_tile(&mut self.level_classes, t.tileset, t.id).iter() {
                    piece.place(&to, &mut placed);
                }
                for piece in placed.drain(..) {
                    if let Placed::Rect(r) = piece {
                        flat.push(((ledge, name), r));
                    } else {
                        let (transform, collider) = piece.body();
                        spawn(index, transform, collider, ledge, name);
                    }
                }
            }
            for ((ledge, name), r) in join_rows(flat) {
                let (transform, collider) = Placed::Rect(r).body();
                spawn(index, transform, collider, ledge, name);
            }
        }
        bodies
    }

    /// Spawns every level loaded from `path` again (hot reload). On an
    /// error the old ones stay.
    pub(crate) fn reload_level(&mut self, path: &str) -> Result<(), String> {
        let roots: Vec<_> = self
            .world
            .query::<(Entity, &Transform2D, &LevelRoot)>()
            .include_disabled()
            .iter()
            .filter(|(_, _, r)| r.path == path)
            .map(|(e, t, r)| (e, t.position - r.ldtk_offset, r.clone()))
            .collect();
        let mut replacements = Vec::new();
        let result = (|| -> Result<(), Error> {
            for (root, origin, old) in roots {
                let (level, files) = Level::read(&self.assets, path, &old.options)?;
                let offset = ldtk_offset(&level, &old.options);
                let at = origin + offset;
                let entities = self.spawn_level_parts(&level, at, &old.options)?;
                replacements.push((root, at, old, level, entities, files));
            }
            Ok(())
        })();
        if let Err(e) = result {
            for (.., entities, _) in replacements {
                for entity in entities {
                    self.world.despawn(entity);
                }
            }
            return Err(e.to_string());
        }
        for (root, at, old, level, entities, files) in replacements {
            self.respawn_entered(root, |ctx| {
                for entity in old.entities {
                    ctx.despawn_with_all(entity);
                }
                ctx.root_level(root, path, old.options, level, entities, files);
                if let Some(t) = ctx.world.get_mut::<Transform2D>(root) {
                    t.position = at;
                }
            });
        }
        Ok(())
    }
}

fn ldtk_offset(level: &Level, options: &LevelOptions) -> Vec2 {
    if options.ldtk_position {
        level.ldtk.as_ref().map_or(Vec2::ZERO, |l| l.position)
    } else {
        Vec2::ZERO
    }
}

/// The number of `name` in `kinds`, from 1, added if it is new.
fn kind<'a>(kinds: &mut Vec<SolidKind<'a>>, name: SolidKind<'a>) -> u32 {
    let i = kinds.iter().position(|k| *k == name).unwrap_or_else(|| {
        kinds.push(name);
        kinds.len() - 1
    });
    i as u32 + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_resolve_against_the_file_that_names_them() {
        assert_eq!(resolve("levels/one.tmx", "../tiles/ground.png"), "tiles/ground.png");
        assert_eq!(resolve("levels/one.tmx", "./ground.tsx"), "levels/ground.tsx");
        assert_eq!(resolve("one.tmx", "ground.png"), "ground.png");
        assert_eq!(resolve("/tmp/x/one.tmx", "../t.png"), "/tmp/t.png");
        // A file of the game's names only others of the game's.
        assert_eq!(resolve("a/b.tmx", "../../t.png"), "t.png");
    }

    #[test]
    fn windows_paths_resolve_against_their_folder_on_every_os() {
        // A level loaded from an absolute Windows path finds its tileset
        // next to it, not in `assets/`.
        assert_eq!(
            resolve(r"C:\Users\RUNNER~1\Temp\lvl\level.tmx", "ground.tsx"),
            "C:/Users/RUNNER~1/Temp/lvl/ground.tsx"
        );
        // Mixed separators, as from `concat!(env!("CARGO_MANIFEST_DIR"), "/../x")`.
        assert_eq!(
            resolve(r"D:\a\repo\crates\c/../../tests/level.tmx", r"..\tiles\t.png"),
            "D:/a/repo/tiles/t.png"
        );
        assert_eq!(resolve(r"levels\one.tmx", "ground.tsx"), "levels/ground.tsx");
        // `..` stops at the drive and at the root.
        assert_eq!(resolve(r"C:\one.tmx", "../../t.png"), "C:/t.png");
        assert_eq!(resolve("/one.tmx", "../t.png"), "/t.png");
        // Absolute references stay absolute.
        assert_eq!(resolve(r"C:\a\one.tmx", r"D:\t.png"), "D:/t.png");
    }

    #[test]
    fn colors_read_with_alpha_first_as_tiled_writes_them() {
        let c = parse_color("#80ff0000").unwrap();
        assert!((c.a - 128.0 / 255.0).abs() < 1e-6 && c.r == 1.0 && c.g == 0.0);
        assert_eq!(parse_color("#00ff00"), Some(Color::rgba(0.0, 1.0, 0.0, 1.0)));
        assert_eq!(parse_color("nope"), None);
    }
}
