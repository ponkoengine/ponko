//! Grass that grows by itself: a [`Grass`] component on ground, or a
//! [`GrassField`] over ground the game has made another way.
//!
//! It is drawn as an instance batch: an instance is a square metre of
//! ground, whose mesh is all the blades on it. The cells of the batch are
//! filled around the cameras and emptied behind them, from the heights and
//! the layers of the ground. Everything else is in `grass.wgsl`: which
//! blades of a square stand there, how they thin out, bend and are lit.

use std::collections::HashMap;

use glam::{DVec3, IVec2, Mat4, Vec2, Vec3, Vec4};
use ponko_ecs::{Component, Entity};
use serde::{Deserialize, Serialize};

use super::terrain_map::{Changes, TerrainMap};
use super::{Material, MaterialDesc, Mesh, MeshData, Shader, TextureArray, TextureKind};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::hierarchy::{Disabled, Hidden, WorldHierarchy as _};
use crate::render::{
    BatchCulling, Blend, GraphicsQuality, InstanceBatch, InstanceBatchOptions, InstanceCell, InstanceLevel,
};
use crate::three::MaterialInputs;

/// Grass on the ground of its entity: thousands of blades that sway in the
/// [wind](crate::render::Wind), bend away from what [pushes](PushesGrass)
/// them, thin out with distance and end in the ground's own color, so that
/// nobody sees where they stop.
///
/// On an entity with a [`TerrainFile`](crate::terrain::TerrainFile), or on a
/// child of one, it grows on the terrain: everywhere, or where the ground is
/// painted with one of its [layers](Self::layer), so a path painted on the
/// terrain stays free. Several children with different grass make a richer
/// meadow. On any other entity it covers a flat [`patch`](Self::patch)
/// around it.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # use ponko::terrain::{Grass, PushesGrass};
/// # fn f(ctx: &mut Ctx, terrain: Entity, player: Entity) {
/// ctx.world.insert(
///     terrain,
///     Grass::default()
///         .on_layer("grass")
///         .blade(0.05, 0.45)
///         .colors(Color::hex(0x2F5D27), Color::hex(0x9CC25A)),
/// );
/// ctx.world.insert(player, PushesGrass::default());
/// # }
/// ```
///
/// How many blades there are follows the player's
/// [graphics quality](crate::render::GraphicsQuality), from 24 a square
/// metre on `Minimal` to 160 on `Ultra`, times [`density`](Self::density);
/// the guide's [Grass](https://ponko.dev/guide/grass.html) page says what
/// they cost. Blades take shadows, but cast none unless
/// [`shadows`](Self::shadows) is on.
#[derive(Debug, Clone, PartialEq, Component, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct Grass {
    /// Where it grows: the layer of the terrain with this picture
    /// (`"grass"` for `grass.png`) or this number, from 0. Empty is
    /// everywhere.
    pub layer: String,
    /// How wide a blade is at its root.
    #[field(range = 0.005..=0.3, unit = "m")]
    pub width: f32,
    /// How long a blade is.
    #[field(range = 0.05..=2.0, unit = "m")]
    pub height: f32,
    /// The color of a blade at its root.
    pub root: Color,
    /// The color of its tip.
    pub tip: Color,
    /// How much of the ground's color it takes, near the camera. Far away
    /// it always ends in the ground's color, unless this is 0.
    #[field(limit = 0.0..=1.0)]
    pub match_ground: f32,
    /// How different the blades are, in length and color.
    #[field(limit = 0.0..=1.0)]
    pub variation: f32,
    /// How much of it there is: 1 is a full meadow, 0.2 single tufts.
    #[field(range = 0.0..=3.0)]
    pub density: f32,
    /// Up to how far away it is drawn.
    #[field(range = 10.0..=200.0, unit = "m")]
    pub distance: f32,
    /// On steeper ground nothing grows.
    #[field(range = 0.0..=90.0, unit = "°")]
    pub max_slope: f32,
    /// How far the wind bends it: 0 is as stiff as reed in ice, 1 is grass.
    #[field(range = 0.0..=2.0)]
    pub sway: f32,
    /// A picture with a transparent background to draw instead of each
    /// blade, `width` by `height` in size: flowers, ferns, ears of corn.
    #[field(asset = "image")]
    pub picture: String,
    /// Whether it casts shadows, which costs about as much again as
    /// drawing it.
    pub shadows: bool,
    /// Without a terrain: how large the flat patch is that it covers, along
    /// x and z, its middle at the entity.
    #[field(range = 1.0..=200.0, unit = "m")]
    pub patch: Vec2,
}

impl Default for Grass {
    fn default() -> Self {
        Self {
            layer: String::new(),
            width: 0.028,
            height: 0.42,
            root: Color::hex(0x35591F),
            tip: Color::hex(0x9DB85A),
            match_ground: 0.35,
            variation: 0.5,
            density: 1.0,
            distance: 60.0,
            max_slope: 42.0,
            sway: 1.0,
            picture: String::new(),
            shadows: false,
            patch: Vec2::splat(16.0),
        }
    }
}

impl Grass {
    /// Only where the terrain shows this [`layer`](Self::layer).
    #[must_use]
    pub fn on_layer(mut self, layer: impl Into<String>) -> Self {
        self.layer = layer.into();
        self
    }

    /// Blades this wide and long.
    #[must_use]
    pub fn blade(mut self, width: f32, height: f32) -> Self {
        (self.width, self.height) = (width, height);
        self
    }

    /// Blades of these colors at the root and at the tip.
    #[must_use]
    pub fn colors(mut self, root: Color, tip: Color) -> Self {
        (self.root, self.tip) = (root, tip);
        self
    }

    /// The same, with [`density`](Self::density).
    #[must_use]
    pub fn density(mut self, density: f32) -> Self {
        self.density = density;
        self
    }

    /// The same, drawn up to [`distance`](Self::distance) metres away.
    #[must_use]
    pub fn distance(mut self, distance: f32) -> Self {
        self.distance = distance;
        self
    }

    /// This [`picture`](Self::picture) instead of blades.
    #[must_use]
    pub fn picture(mut self, picture: impl Into<String>) -> Self {
        self.picture = picture.into();
        self
    }

    /// With every number inside what the shader can draw.
    fn tame(&self) -> Self {
        let mut tame = self.clone();
        let within = |v: &mut f32, low: f32, high: f32, or: f32| {
            *v = if v.is_finite() { v.clamp(low, high) } else { or };
        };
        within(&mut tame.width, 0.002, 5.0, 0.028);
        within(&mut tame.height, 0.01, 10.0, 0.42);
        within(&mut tame.match_ground, 0.0, 1.0, 0.0);
        within(&mut tame.variation, 0.0, 1.0, 0.5);
        within(&mut tame.density, 0.0, 4.0, 1.0);
        within(&mut tame.distance, 4.0, 400.0, 60.0);
        within(&mut tame.max_slope, 0.0, 90.0, 42.0);
        within(&mut tame.sway, 0.0, 4.0, 1.0);
        tame
    }
}

/// Bends the [`Grass`] around its entity, which stands up again some
/// ten seconds later: a player leaves a trail.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, player: Entity) {
/// ctx.world.insert(player, ponko::terrain::PushesGrass { radius: 0.8, ..Default::default() });
/// # }
/// ```
///
/// Only within some 15 m of the main camera, where one sees it.
#[derive(Debug, Clone, Copy, PartialEq, Component, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PushesGrass {
    /// How far around the entity blades bend.
    #[field(range = 0.1..=5.0, unit = "m")]
    pub radius: f32,
    /// How high above the ground the entity's middle may be to reach the
    /// grass: who jumps higher lets it be.
    #[field(range = 0.0..=5.0, unit = "m")]
    pub reach: f32,
}

impl Default for PushesGrass {
    fn default() -> Self {
        Self {
            radius: 0.8,
            reach: 1.3,
        }
    }
}

/// The ground at one place, for a [`GrassField`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrassPoint {
    /// How high the ground is.
    pub height: f32,
    /// How much of the grass grows there, from 0 for none to 1.
    pub density: f32,
    /// The color the ground has there from far away, which the grass takes
    /// on with distance. `None`: the grass keeps its own.
    pub color: Option<Color>,
}

impl GrassPoint {
    /// Full grass on ground at `height`.
    #[must_use]
    pub fn at(height: f32) -> Self {
        Self {
            height,
            density: 1.0,
            color: None,
        }
    }

    /// The same with `density` of the grass.
    #[must_use]
    pub fn with_density(mut self, density: f32) -> Self {
        self.density = density;
        self
    }

    /// The same on ground of this `color`.
    #[must_use]
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }
}

/// How many metres of ground a cell of the batch is wide, and as many
/// instances.
const CELL: usize = 16;
/// Cells away from the cameras by less than the grass's distance and this
/// stay.
const KEEP: f32 = 12.0;
/// How many cells far from the cameras are filled in a frame. Near ones
/// never wait.
const FAR_CELLS: usize = 6;
/// The share of the blades that farther levels of detail have, and from
/// which share of the grass's distance the shader leaves no more of them.
const LEVELS: [(f32, f32); 3] = [(1.0, 0.0), (0.45, 0.20), (0.18, 0.547)];

/// Blades on a square metre at density 1.
fn blades(quality: GraphicsQuality) -> f32 {
    match quality {
        GraphicsQuality::Minimal => 24.0,
        GraphicsQuality::Low => 40.0,
        GraphicsQuality::High => 110.0,
        GraphicsQuality::Ultra => 160.0,
        _ => 70.0,
    }
}

/// [`Grass`] over ground of the game's own: call [`update`](Self::update)
/// once a frame with what the ground is like, and the cells around the
/// cameras fill themselves. For ground from a terrain file the component
/// does all this.
///
/// ```no_run
/// # use ponko::prelude::*;
/// use ponko::terrain::{Grass, GrassField, GrassPoint};
///
/// struct Meadow(GrassField);
///
/// fn grow(ctx: &mut Ctx) {
///     let Some(mut meadow) = ctx.world.remove_resource::<Meadow>() else { return };
///     // Hills made of waves, with grass only above the water at 0.
///     meadow.0.update(ctx, |at| {
///         let height = (at.x * 0.05).sin() * 3.0;
///         (height > 0.0).then(|| GrassPoint::at(height))
///     });
///     ctx.world.insert_resource(meadow);
/// }
/// # fn f(ctx: &mut Ctx) { ctx.world.insert_resource(Meadow(GrassField::new(Grass::default()))); }
/// ```
pub struct GrassField {
    look: Grass,
    parts: Option<Parts>,
    /// By place in the whole world, whatever the origin; `None`: nothing
    /// grows there.
    cells: HashMap<IVec2, Option<InstanceCell>>,
    /// The square metres with grass in them.
    squares: usize,
    /// Changed ground, in the game's coordinates.
    changed: Vec<(Vec2, Vec2)>,
    /// Reused between frames.
    wanted: Vec<(f32, IVec2)>,
}

/// What a field is drawn with.
struct Parts {
    batch: InstanceBatch,
    meshes: [Mesh; 3],
    material: Material,
    desc: MaterialDesc,
    /// What the meshes and levels were made for.
    made_for: MadeFor,
}

#[derive(Clone, PartialEq)]
struct MadeFor {
    blades: usize,
    picture: String,
    distance: f32,
    height: f32,
    shadows: bool,
}

impl GrassField {
    /// A field of grass that looks like `look` (its
    /// [`layer`](Grass::layer) and [`patch`](Grass::patch) say nothing here:
    /// what [`update`](Self::update) is told does).
    #[must_use]
    pub fn new(look: Grass) -> Self {
        Self {
            look,
            parts: None,
            cells: HashMap::new(),
            squares: 0,
            changed: Vec::new(),
            wanted: Vec::new(),
        }
    }

    /// What it looks like.
    #[must_use]
    pub fn look(&self) -> &Grass {
        &self.look
    }

    /// Makes it look like `look` from the next [`update`](Self::update) on.
    pub fn set_look(&mut self, look: Grass) {
        if look.max_slope != self.look.max_slope || look.layer != self.look.layer {
            self.refresh(Vec2::splat(f32::NEG_INFINITY), Vec2::splat(f32::INFINITY));
        }
        self.look = look;
    }

    /// How many square metres around the cameras grass stands on now.
    #[must_use]
    pub fn squares(&self) -> usize {
        self.squares
    }

    /// The ground from `min` to `max` (x and z) has changed: the next
    /// [`update`](Self::update) asks for it again.
    pub fn refresh(&mut self, min: Vec2, max: Vec2) {
        self.changed.push((min, max));
    }

    /// Frees everything it is drawn with. The next [`update`](Self::update)
    /// makes it again.
    pub fn clear(&mut self, ctx: &mut Ctx) {
        self.cells.clear();
        self.changed.clear();
        self.squares = 0;
        if let Some(parts) = self.parts.take() {
            ctx.gfx.free(parts.batch); // its cells with it
            for mesh in parts.meshes {
                ctx.gfx.free(mesh);
            }
            ctx.gfx.free(parts.material);
        }
    }

    /// Grows the grass around the cameras of this frame, on the ground that
    /// `ground` describes for a place (x and z); where it says `None` there
    /// is nothing. Call it once a frame, after the camera moved.
    pub fn update(&mut self, ctx: &mut Ctx, ground: impl Fn(Vec2) -> Option<GrassPoint>) {
        step(ctx);
        let look = self.look.tame();
        self.follow_parts(ctx, &look);
        let Some(parts) = &self.parts else { return };
        let batch = parts.batch;
        let origin = ctx.gfx.world_origin().position();
        self.follow_changes(ctx, origin, batch, &look, &ground);

        let scene = &ctx.scene3d;
        let first = self.cells.is_empty();
        let mut wanted = std::mem::take(&mut self.wanted);
        wanted.clear();
        let mut eyes = 0;
        let places = std::iter::once(scene.camera.position)
            .chain(scene.views.iter().map(|v| v.camera.position))
            .chain(scene.passes.target_cameras.iter().map(|t| t.eye().position));
        for eye in places {
            eyes += 1;
            let eye = DVec3::from(eye) + origin;
            let cell = |at: f64| (at / CELL as f64).floor() as i32;
            let reach = f64::from(look.distance);
            for z in cell(eye.z - reach)..=cell(eye.z + reach) {
                for x in cell(eye.x - reach)..=cell(eye.x + reach) {
                    let key = IVec2::new(x, z);
                    let away = away(key, eye);
                    if away < look.distance && !self.cells.contains_key(&key) {
                        wanted.push((away, key));
                    }
                }
            }
        }
        if !wanted.is_empty() {
            wanted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut far = 0;
            for &(away, key) in &wanted {
                if !first && away > look.distance * 0.5 {
                    far += 1;
                    if far > FAR_CELLS {
                        break;
                    }
                }
                self.fill(ctx, key, origin, batch, &look, &ground);
            }
            self.leave(ctx, origin, look.distance + KEEP, eyes);
        }
        self.wanted = wanted;
    }

    /// Makes what the field is drawn with, again if the look needs others,
    /// and tells the material what changed since the last frame.
    fn follow_parts(&mut self, ctx: &mut Ctx, look: &Grass) {
        let state = &mut ctx.gfx.files3d.grass;
        if let Some(quality) = ctx.scene3d.quality() {
            state.quality = Some(quality);
        }
        let per_metre = blades(state.quality.unwrap_or(GraphicsQuality::Medium));
        // A picture is as wide as many blades.
        let per_metre = if look.picture.is_empty() {
            per_metre
        } else {
            per_metre * 0.06
        };
        let made_for = MadeFor {
            blades: ((per_metre * look.density).round() as usize).clamp(usize::from(look.density > 0.0), 400),
            picture: look.picture.clone(),
            distance: look.distance,
            height: look.height,
            shadows: look.shadows,
        };
        if self.parts.as_ref().is_some_and(|p| p.made_for != made_for) {
            self.clear(ctx);
        }
        if made_for.blades == 0 {
            return;
        }
        let Some((shader, trail)) = shared(ctx) else { return };
        let desc = describe(ctx, look, shader, trail);
        match &mut self.parts {
            Some(parts) => {
                let desc = desc.with_texture(parts.desc.texture);
                if parts.desc != desc {
                    ctx.gfx.update_material(parts.material, desc);
                    parts.desc = desc;
                }
            }
            None => {
                let texture = (!look.picture.is_empty()).then(|| ctx.gfx.load_texture(&look.picture));
                let desc = desc.with_texture(texture);
                self.parts = Some(Parts::make(ctx, look, desc, made_for));
            }
        }
    }

    /// Asks for the ground that changed again.
    fn follow_changes(
        &mut self,
        ctx: &mut Ctx,
        origin: DVec3,
        batch: InstanceBatch,
        look: &Grass,
        ground: &impl Fn(Vec2) -> Option<GrassPoint>,
    ) {
        if self.changed.is_empty() {
            return;
        }
        let mut changed = std::mem::take(&mut self.changed);
        let old: Vec<IVec2> = self.cells.keys().copied().collect();
        for key in old {
            let min = corner(key, origin);
            let max = min + Vec2::splat(CELL as f32);
            // Slopes are measured a metre beyond the edge.
            let touches =
                |&(from, to): &(Vec2, Vec2)| from.cmple(max + Vec2::ONE).all() && to.cmpge(min - Vec2::ONE).all();
            if changed.iter().any(touches) {
                self.fill(ctx, key, origin, batch, look, ground);
            }
        }
        changed.clear();
        self.changed = changed;
    }

    /// Puts grass on the cell `key`, instead of what was there.
    fn fill(
        &mut self,
        ctx: &mut Ctx,
        key: IVec2,
        origin: DVec3,
        batch: InstanceBatch,
        look: &Grass,
        ground: &impl Fn(Vec2) -> Option<GrassPoint>,
    ) {
        let squares = squares(key, corner(key, origin), look, ground);
        let old = self.cells.get(&key).copied().flatten();
        self.squares -= old.and_then(|c| ctx.gfx.instance_cell_len(c)).unwrap_or(0);
        self.squares += squares.places.len();
        let cell = if squares.places.is_empty() {
            if let Some(old) = old {
                ctx.gfx.free(old);
            }
            None
        } else {
            Some(
                ctx.gfx
                    .put_instance_cell(batch, old, &squares.places, &squares.colors, &squares.dense),
            )
        };
        self.cells.insert(key, cell);
    }

    /// Frees the cells farther than `keep` from every camera.
    fn leave(&mut self, ctx: &mut Ctx, origin: DVec3, keep: f32, eyes: usize) {
        let mut places = Vec::with_capacity(eyes);
        places.push(ctx.scene3d.camera.position);
        places.extend(ctx.scene3d.views.iter().map(|v| v.camera.position));
        places.extend(ctx.scene3d.passes.target_cameras.iter().map(|t| t.eye().position));
        let gfx = &mut ctx.gfx;
        let squares = &mut self.squares;
        self.cells.retain(|&key, cell| {
            let near = |&eye: &Vec3| away(key, DVec3::from(eye) + origin) < keep;
            let stays = places.iter().any(near);
            if !stays && let Some(cell) = cell.take() {
                *squares -= gfx.instance_cell_len(cell).unwrap_or(0);
                gfx.free(cell);
            }
            stays
        });
    }
}

/// The corner of a cell, in the game's coordinates.
fn corner(key: IVec2, origin: DVec3) -> Vec2 {
    let at = |cell: i32, origin: f64| (f64::from(cell) * CELL as f64 - origin) as f32;
    Vec2::new(at(key.x, origin.x), at(key.y, origin.z))
}

/// How far a cell is from `eye` along the ground, in lasting coordinates.
fn away(key: IVec2, eye: DVec3) -> f32 {
    let beside = |cell: i32, eye: f64| {
        let from = f64::from(cell) * CELL as f64;
        (from - eye).max(eye - from - CELL as f64).max(0.0)
    };
    beside(key.x, eye.x).hypot(beside(key.y, eye.z)) as f32
}

/// The square metres of a cell with grass on them.
#[derive(Default)]
struct Squares {
    places: Vec<Mat4>,
    colors: Vec<Color>,
    dense: Vec<Vec4>,
}

fn squares(key: IVec2, corner: Vec2, look: &Grass, ground: &impl Fn(Vec2) -> Option<GrassPoint>) -> Squares {
    // The points of the cell and one more on every side, for the slopes.
    const N: usize = CELL + 3;
    let mut points = [None; N * N];
    let mut any = false;
    for (i, point) in points.iter_mut().enumerate() {
        let at = Vec2::new((i % N) as f32 - 1.0, (i / N) as f32 - 1.0);
        *point = ground(corner + at).filter(|p| p.height.is_finite());
        any |= point.is_some_and(|p| p.density > 0.0);
    }
    let mut out = Squares::default();
    if !any {
        return out;
    }
    let steep = look.max_slope.min(89.9).to_radians().tan();
    let height = |x: usize, z: usize| points[z * N + x].map(|p: GrassPoint| p.height);
    let density = |x: usize, z: usize| {
        let Some(point) = points[z * N + x] else { return 0.0 };
        let slope = |before: Option<f32>, after: Option<f32>| match (before, after) {
            (Some(a), Some(b)) => (b - a) * 0.5,
            (Some(a), None) => point.height - a,
            (None, Some(b)) => b - point.height,
            (None, None) => 0.0,
        };
        let along_x = slope(height(x - 1, z), height(x + 1, z));
        let along_z = slope(height(x, z - 1), height(x, z + 1));
        let slope = along_x.hypot(along_z);
        // Thinner towards the steepest it grows on.
        let grows = ((steep - slope) / (steep * 0.2).max(0.001)).clamp(0.0, 1.0);
        point.density.clamp(0.0, 1.0) * grows
    };
    for z in 0..CELL {
        for x in 0..CELL {
            let corners = [(x, z), (x + 1, z), (x, z + 1), (x + 1, z + 1)];
            let dense = corners.map(|(x, z)| density(x + 1, z + 1));
            if dense.iter().all(|d| *d <= 0.01) {
                continue;
            }
            let four = corners.map(|(x, z)| points[(z + 1) * N + x + 1]);
            let known = four.iter().flatten();
            let count = known.clone().count() as f32;
            let middle = known.clone().map(|p| p.height).sum::<f32>() / count;
            let [a, b, c, d] = four.map(|p| p.map_or(middle, |p| p.height));
            let (along_x, along_z) = ((b + d - a - c) * 0.5, (c + d - a - b) * 0.5);
            // The same blades turned four ways, so that one doesn't see
            // them repeat.
            let quarter = scramble(key * CELL as i32 + IVec2::new(x as i32, z as i32)) % 4;
            let (cos, sin) = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)][quarter as usize];
            let at = |x: f32, z: f32| Vec4::new(x, x * along_x + z * along_z, z, 0.0);
            let up = Vec3::new(-along_x, 1.0, -along_z).normalize();
            let place = corner + Vec2::new(x as f32 + 0.5, z as f32 + 0.5);
            out.places.push(Mat4::from_cols(
                at(cos, sin),
                up.extend(0.0),
                at(-sin, cos),
                Vec4::new(place.x, middle, place.y, 1.0),
            ));
            let color = known.filter_map(|p| p.color).reduce(|a, b| a.lerp(b, 0.5));
            out.colors.push(color.unwrap_or_else(|| look.root.lerp(look.tip, 0.55)));
            out.dense.push(Vec4::from_array(dense));
        }
    }
    out
}

/// A number that looks like chance, the same for the same place.
fn scramble(at: IVec2) -> u32 {
    let mut n = (at.x as u32).wrapping_mul(0x8DA6_B343) ^ (at.y as u32).wrapping_mul(0xD816_3841);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    n ^ (n >> 15)
}

impl Parts {
    fn make(ctx: &mut Ctx, look: &Grass, desc: MaterialDesc, made_for: MadeFor) -> Self {
        let material = ctx.gfx.create_material(desc);
        // How far a blade reaches from its square.
        let reach = 0.75 + look.height * 1.9 + look.width * 4.0;
        let mut levels = Vec::with_capacity(3);
        let meshes = std::array::from_fn(|i| {
            let (share, from) = LEVELS[i];
            let count = ((made_for.blades as f32 * share).ceil() as usize).max(1);
            let mesh = ctx.gfx.create_mesh(
                &blade_mesh(count, made_for.blades, 3 - i, !look.picture.is_empty()),
                material,
            );
            ctx.gfx.set_mesh_gpu_bounds(mesh, Vec3::Y * look.height * 0.4, reach);
            // A square's blades are up to this much nearer than its middle.
            let start = |from: f32| if from > 0.0 { from * look.distance + 1.0 } else { 0.0 };
            levels.push(InstanceLevel {
                mesh,
                min_distance: start(from),
                max_distance: LEVELS.get(i + 1).map_or(f32::INFINITY, |next| start(next.1)),
                camera: true,
                shadows: look.shadows,
            });
            mesh
        });
        let options = InstanceBatchOptions::default()
            .with_cell_size(CELL as f32)
            .with_max_distance(look.distance + 1.0)
            .with_cast_shadows(look.shadows)
            .with_bounced_light(false) // the ground does, in the same color
            // Many small meshes at three distances: one draw each this way,
            // hundreds the other.
            .with_culling(BatchCulling::PreferGpu);
        let batch = ctx.gfx.create_instance_batch_levels(&levels, &[], &[], options);
        Self {
            batch,
            meshes,
            material,
            desc,
            made_for,
        }
    }
}

/// The first `count` of `of` blades on a square metre, with `rows` pieces
/// each, or as many pictures.
fn blade_mesh(count: usize, of: usize, rows: usize, pictures: bool) -> MeshData {
    let mut mesh = MeshData::default();
    for i in 0..count {
        // Spread evenly however many of them are left (Roberts' R2 sequence).
        let at = |step: f64| ((0.5 + step * (i + 1) as f64).fract() - 0.5) as f32;
        let place = Vec3::new(at(0.754_877_666_246_692_8), 0.0, at(0.569_840_290_998_053_3));
        let rank = (i as f32 + 0.5) / of as f32;
        let chance = (scramble(IVec2::new(i as i32, 77)) >> 8) as f32 / 16_777_216.0;
        let first = mesh.positions.len() as u32;
        let mut corner = |across: f32, down: f32| {
            mesh.positions.push(place);
            mesh.normals.push(Vec3::Y);
            mesh.uvs.push(Vec2::new(across, down));
            mesh.uvs1.push(Vec2::new(rank, chance));
        };
        for row in 0..rows {
            // Closer together toward the tip, where it bends most.
            let up = (row as f32 / rows as f32).powf(0.85);
            corner(0.0, 1.0 - up);
            corner(1.0, 1.0 - up);
        }
        if pictures {
            corner(0.0, 0.0);
            corner(1.0, 0.0);
        } else {
            corner(0.5, 0.0);
        }
        for row in 0..rows as u32 {
            let a = first + row * 2;
            mesh.indices.extend([a, a + 1, a + 2]);
            if pictures || row + 1 < rows as u32 {
                mesh.indices.extend([a + 1, a + 3, a + 2]);
            }
        }
    }
    mesh
}

fn describe(ctx: &Ctx, look: &Grass, shader: Shader, trail: TextureArray) -> MaterialDesc {
    let state = &ctx.gfx.files3d.grass;
    let linear = |c: Color, w: f32| {
        let [r, g, b, _] = c.to_linear();
        Vec4::new(r as f32, g as f32, b as f32, w)
    };
    let wind = ctx.scene3d.wind;
    let velocity = calm(wind.velocity);
    let custom = [
        linear(look.root, look.width),
        linear(look.tip, look.height),
        Vec4::new(
            look.distance,
            look.variation,
            look.match_ground,
            f32::from(u8::from(!look.picture.is_empty())),
        ),
        Vec4::new(velocity.x, velocity.y, wind.gusts.clamp(0.0, 1.0), look.sway),
    ];
    let lasting = lasting(ctx.gfx.world_origin().position());
    let middle = state.trail.as_ref().map_or(Vec2::ZERO, |t| t.middle_in_game(lasting));
    let inputs = MaterialInputs::default()
        .with_value(
            0,
            Vec4::new(state.gone.x, state.gone.y, state.gone_before.x, state.gone_before.y),
        )
        .with_value(1, Vec4::new(lasting.x, lasting.y, middle.x, middle.y));
    let mut desc = MaterialDesc::default()
        .with_roughness(0.75)
        .with_double_sided(true)
        // Lines round every blade would be nothing but lines.
        .with_outlined(false)
        .with_shader(Some(shader))
        .with_custom(custom)
        .with_custom_arrays([Some(trail), None, None])
        .with_custom_inputs(Some(inputs));
    if !look.picture.is_empty() {
        desc.blend = Blend::Cutout;
    }
    desc
}

/// Wind the shader can work with.
fn calm(velocity: Vec2) -> Vec2 {
    if velocity.is_finite() {
        velocity.clamp_length_max(60.0)
    } else {
        Vec2::ZERO
    }
}

/// What to add to the game's x and z for coordinates that stay the same
/// when the world's origin moves, as far as patterns in the grass need it.
fn lasting(origin: DVec3) -> Vec2 {
    let wrap = |v: f64| v.rem_euclid(8192.0) as f32;
    Vec2::new(wrap(origin.x), wrap(origin.z))
}

// ---- what all grass shares ----

/// What the grass of a game shares.
#[derive(Default)]
pub(crate) struct GrassState {
    shader: Option<Shader>,
    trail: Option<Trail>,
    /// How far the wind has gone, and had in the frame before.
    gone: Vec2,
    gone_before: Vec2,
    /// The frame it was last moved on in.
    frame: Option<u64>,
    /// The last quality preset the game had: with settings of its own the
    /// grass stays as it was.
    quality: Option<GraphicsQuality>,
    grown: Vec<Grown>,
    /// Where the things that push grass were.
    pushers: Vec<(Entity, Vec3)>,
}

/// The field of an entity with [`Grass`].
struct Grown {
    entity: Entity,
    /// The entity whose ground it grows on, and where that is in the whole
    /// world.
    ground: Entity,
    place: DVec3,
    field: GrassField,
    /// Where the ground changed, from its corner.
    changes: Vec<(Vec2, Vec2)>,
}

/// How grass around the camera is pushed, as a picture that wraps around.
struct Trail {
    array: TextureArray,
    /// Which way and how far, 0 to 1.
    push: Vec<Vec2>,
    pixels: Vec<u8>,
    /// The texel in the middle, in lasting coordinates.
    middle: IVec2,
    /// Whether anything is pushed.
    active: bool,
}

const TRAIL: i32 = 128;
const TEXELS_PER_METRE: f32 = 4.0;
/// How many seconds grass that lies flat takes to stand again.
const RISES: f32 = 9.0;

impl Trail {
    fn make(ctx: &mut Ctx) -> Self {
        let push = vec![Vec2::ZERO; (TRAIL * TRAIL) as usize];
        let pixels = [128, 128, 0, 255].repeat(push.len());
        let side = TRAIL as u32;
        Self {
            array: ctx.gfx.create_texture_array(side, side, &[&pixels], TextureKind::Data),
            push,
            pixels,
            middle: IVec2::ZERO,
            active: false,
        }
    }

    fn middle_in_game(&self, lasting: Vec2) -> Vec2 {
        self.middle.as_vec2() / TEXELS_PER_METRE - lasting
    }

    fn slot(at: IVec2) -> usize {
        (at.y.rem_euclid(TRAIL) * TRAIL + at.x.rem_euclid(TRAIL)) as usize
    }

    /// Moves the picture's middle to `at`, in lasting coordinates.
    fn follow(&mut self, at: Vec2) {
        // In steps, so that a slow walk doesn't clear a line every frame.
        let step = 8;
        let to = (at * TEXELS_PER_METRE / step as f32).round().as_ivec2() * step;
        let by = to - self.middle;
        let from = std::mem::replace(&mut self.middle, to);
        if by == IVec2::ZERO || !self.active {
            return;
        }
        let half = TRAIL / 2;
        let was_in =
            |at: IVec2| (at - from).cmpge(IVec2::splat(-half)).all() && (at - from).cmplt(IVec2::splat(half)).all();
        for z in to.y - half..to.y + half {
            for x in to.x - half..to.x + half {
                let at = IVec2::new(x, z);
                if !was_in(at) {
                    self.push[Self::slot(at)] = Vec2::ZERO;
                }
            }
        }
    }

    /// Lets the grass stand up again for `dt` seconds.
    fn rise(&mut self, dt: f32) {
        if !self.active {
            return;
        }
        let rises = dt / RISES;
        let mut any = false;
        for push in &mut self.push {
            if *push != Vec2::ZERO {
                let much = push.length();
                *push *= (much - rises).max(0.0) / much;
                any |= much > rises;
            }
        }
        self.active = any;
    }

    /// Pushes the grass within `radius` of `at`, in lasting coordinates, by
    /// something that moves `along` (a direction, or zero).
    fn stamp(&mut self, at: Vec2, radius: f32, along: Vec2) {
        let radius = radius.clamp(0.05, 8.0);
        let low = ((at - radius) * TEXELS_PER_METRE).floor().as_ivec2();
        let high = ((at + radius) * TEXELS_PER_METRE).ceil().as_ivec2();
        let half = TRAIL / 2;
        for z in low.y.max(self.middle.y - half)..high.y.min(self.middle.y + half) {
            for x in low.x.max(self.middle.x - half)..high.x.min(self.middle.x + half) {
                let texel = IVec2::new(x, z);
                let away = (texel.as_vec2() + 0.5) / TEXELS_PER_METRE - at;
                let part = away.length() / radius;
                if part >= 1.0 {
                    continue;
                }
                let much = 1.0 - (part * part * part);
                let push = &mut self.push[Self::slot(texel)];
                if much >= push.length() * 0.95 {
                    *push = (away / radius + along * 0.6).normalize_or(Vec2::X) * much;
                    self.active = true;
                }
            }
        }
    }

    fn upload(&mut self, ctx: &mut Ctx) {
        for (pixel, push) in self.pixels.as_chunks_mut::<4>().0.iter_mut().zip(&self.push) {
            let byte = |v: f32| (v * 127.0 + 128.0).round().clamp(0.0, 255.0) as u8;
            (pixel[0], pixel[1]) = (byte(push.x), byte(push.y));
        }
        let side = [TRAIL as u32; 2];
        // It is this large, and lives as long as the game.
        let _ = ctx
            .gfx
            .try_update_texture_array(self.array, [0, 0], side, &[&self.pixels]);
    }
}

/// The shader and the trail, made for the first grass.
fn shared(ctx: &mut Ctx) -> Option<(Shader, TextureArray)> {
    if ctx.gfx.files3d.grass.shader.is_none() {
        let source = include_str!("grass.wgsl");
        match ctx.gfx.try_create_shader("grass", source) {
            Ok(shader) => ctx.gfx.files3d.grass.shader = Some(shader),
            Err(e) => {
                ponko_base::messages::say_plain(ponko_base::messages::Level::Error, Some("grass"), &e.to_string());
                return None;
            }
        }
    }
    if ctx.gfx.files3d.grass.trail.is_none() {
        let trail = Trail::make(ctx);
        ctx.gfx.files3d.grass.trail = Some(trail);
    }
    let state = &ctx.gfx.files3d.grass;
    Some((state.shader?, state.trail.as_ref()?.array))
}

/// Moves the wind and the trail on, once a frame.
fn step(ctx: &mut Ctx) {
    let frame = ctx.time.frame();
    if ctx.gfx.files3d.grass.frame.replace(frame) == Some(frame) {
        return;
    }
    let dt = ctx.time.frame_dt();
    let state = &mut ctx.gfx.files3d.grass;
    state.gone_before = state.gone;
    // Gusts run faster than the air near the ground.
    state.gone += calm(ctx.scene3d.wind.velocity) * dt * 1.6;
    if state.gone.abs().max_element() > 8192.0 {
        state.gone = Vec2::ZERO;
        state.gone_before = Vec2::ZERO;
    }

    let Some(mut trail) = state.trail.take() else { return };
    let mut pushers = std::mem::take(&mut state.pushers);
    let was_active = trail.active;
    let lasting = lasting(ctx.gfx.world_origin().position());
    let eye = ctx.scene3d.camera.position;
    trail.follow(Vec2::new(eye.x, eye.z) + lasting);
    trail.rise(dt);
    let mut now = Vec::with_capacity(pushers.len());
    ctx.world
        .query::<(Entity, &Transform3D, &PushesGrass)>()
        .iter()
        .for_each(|(e, t, pushes)| now.push((e, t.position, *pushes)));
    for &(e, at, pushes) in &now {
        let flat = Vec2::new(at.x, at.z);
        if !at.is_finite() || (flat - Vec2::new(eye.x, eye.z)).length() > 20.0 {
            continue;
        }
        let reaches = height_under(ctx, flat).is_none_or(|ground| at.y - ground < pushes.reach);
        if reaches {
            let before = pushers.iter().find(|(p, _)| *p == e).map_or(at, |(_, before)| *before);
            let moved = Vec2::new(at.x - before.x, at.z - before.z);
            let along = if moved.length() > 0.002 {
                moved.normalize()
            } else {
                Vec2::ZERO
            };
            trail.stamp(flat + lasting, pushes.radius, along);
        }
    }
    pushers.clear();
    pushers.extend(now.iter().map(|&(e, at, _)| (e, at)));
    if trail.active || was_active {
        trail.upload(ctx);
    }
    let state = &mut ctx.gfx.files3d.grass;
    state.trail = Some(trail);
    state.pushers = pushers;
}

use super::terrain_file::{ground_of, height_under, read_map};

/// Grows the grass of every entity with [`Grass`] that is seen, just before
/// the frame is drawn.
pub(crate) fn draw(ctx: &mut Ctx) {
    if ctx.gfx.renderer.is_none() {
        return;
    }
    let mut found: Vec<(Entity, Grass, Vec3)> = Vec::new();
    ctx.world
        .query::<(Entity, &Grass)>()
        .iter()
        .for_each(|(e, grass)| found.push((e, grass.clone(), Vec3::ZERO)));
    if found.is_empty() && ctx.gfx.files3d.grass.grown.is_empty() {
        return;
    }
    let mut grown = std::mem::take(&mut ctx.gfx.files3d.grass.grown);
    for mut gone in grown.extract_if(.., |g| !found.iter().any(|(e, ..)| *e == g.entity)) {
        gone.field.clear(ctx);
    }
    let origin = ctx.gfx.world_origin().position();
    for (entity, look, _) in found {
        let hidden = |e: Entity| ctx.world.has::<Hidden>(e) || ctx.world.has::<Disabled>(e);
        let has_ground = |e: &Entity| ctx.world.has::<super::TerrainFile>(*e);
        let parent = ctx.world.parent(entity);
        let ground = std::iter::once(entity).chain(parent).find(has_ground);
        let shown = !hidden(entity) && !ground.is_some_and(hidden);
        let known = grown.iter().position(|g| g.entity == entity);
        let from_file = ground.and_then(|e| ground_of(ctx, e));
        let place = match &from_file {
            Some((corner, ..)) => Some(*corner),
            // Its terrain isn't there yet.
            None if ground.is_some() => None,
            None => ctx.world.get::<Transform3D>(entity).map(|t| t.position),
        };
        let (true, Some(place)) = (shown, place.filter(|p| p.is_finite())) else {
            if let Some(known) = known {
                grown.swap_remove(known).field.clear(ctx);
            }
            continue;
        };
        let (on, lasting_place) = (ground.unwrap_or(entity), DVec3::from(place) + origin);
        let known = known.unwrap_or_else(|| {
            grown.push(Grown {
                entity,
                ground: on,
                place: lasting_place,
                field: GrassField::new(look.clone()),
                changes: Vec::new(),
            });
            grown.len() - 1
        });
        let one = &mut grown[known];
        if one.ground != on || one.place.distance(lasting_place) > 0.001 {
            one.field.clear(ctx);
            (one.ground, one.place) = (on, lasting_place);
        }
        if *one.field.look() != look {
            if one.field.look().patch != look.patch {
                one.field.clear(ctx);
            }
            one.field.set_look(look.clone());
        }
        let corner = Vec2::new(place.x, place.z);
        for (min, max) in one.changes.drain(..) {
            one.field.refresh(corner + min, corner + max);
        }
        match from_file {
            Some((corner, map, colors)) => {
                let map = read_map(&map);
                let layer = layer_of(&map, &look.layer);
                one.field.update(ctx, |at| {
                    let mut point = on_terrain(&map, layer, &colors, at - Vec2::new(corner.x, corner.z))?;
                    point.height += corner.y;
                    Some(point)
                });
            }
            None => {
                let half = look.patch.abs() * 0.5;
                let middle = Vec2::new(place.x, place.z);
                one.field.update(ctx, |at| {
                    let within = (at - middle).abs().cmple(half).all();
                    within.then(|| GrassPoint::at(place.y))
                });
            }
        }
    }
    ctx.gfx.files3d.grass.grown = grown;
}

/// Where grass grows on a terrain.
#[derive(Clone, Copy)]
enum On {
    Everywhere,
    Layer(usize),
    Nowhere,
}

/// The layer that `name` (a picture without its ending, or a number) means.
fn layer_of(map: &TerrainMap, name: &str) -> On {
    let name = name.trim();
    if name.is_empty() {
        return On::Everywhere;
    }
    let stem = |path: &str| {
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
        file.split('.').next().unwrap_or(file).to_lowercase()
    };
    let layers = map.layers();
    let by_name = layers
        .iter()
        .position(|l| l.texture == name || stem(&l.texture) == stem(name));
    let by_number = || name.parse().ok().filter(|n| *n < layers.len());
    by_name.or_else(by_number).map_or(On::Nowhere, On::Layer)
}

/// The ground of `map` at a place on it.
fn on_terrain(map: &TerrainMap, layer: On, colors: &[Color], at: Vec2) -> Option<GrassPoint> {
    let height = map.height_at(at.x, at.y)?;
    let side = map.weight_side();
    if colors.is_empty() || side < 2 {
        let density = f32::from(u8::from(matches!(layer, On::Everywhere)));
        return Some(GrassPoint::at(height).with_density(density));
    }
    let on_weights = (at / map.size() * (side - 1) as f32).clamp(Vec2::ZERO, Vec2::splat((side - 1) as f32));
    let first = on_weights.floor().min(Vec2::splat((side - 2) as f32));
    let part = on_weights - first;
    let (x, z) = (first.x as usize, first.y as usize);
    let mut shares = [0.0_f32; super::terrain::TERRAIN_LAYERS];
    for (x, z, much) in [
        (x, z, (1.0 - part.x) * (1.0 - part.y)),
        (x + 1, z, part.x * (1.0 - part.y)),
        (x, z + 1, (1.0 - part.x) * part.y),
        (x + 1, z + 1, part.x * part.y),
    ] {
        for (share, weight) in shares.iter_mut().zip(map.weights_at(x, z)) {
            *share += much * f32::from(weight);
        }
    }
    let all: f32 = shares.iter().sum();
    if all <= 0.0 {
        shares[0] = 1.0; // unpainted: the first layer shows
    } else {
        shares.iter_mut().for_each(|s| *s /= all);
    }
    let mut light = [0.0_f32; 3];
    for (share, color) in shares.iter().zip(colors) {
        for (light, c) in light.iter_mut().zip(color.to_linear()) {
            *light += share * c as f32;
        }
    }
    let density = match layer {
        On::Everywhere => 1.0,
        On::Layer(layer) => ((shares[layer] - 0.35) / 0.4).clamp(0.0, 1.0),
        On::Nowhere => 0.0,
    };
    Some(
        GrassPoint::at(height)
            .with_density(density)
            .with_color(super::texture_array::from_linear(light)),
    )
}

/// The ground of terrain entity `ground` changed: its grass follows.
pub(crate) fn ground_changed(state: &mut GrassState, ground: Entity, map: &TerrainMap, changes: Changes) {
    if state.grown.is_empty() || changes == Changes::default() {
        return;
    }
    let mut rects = Vec::new();
    if changes.layers {
        rects.push((Vec2::ZERO, Vec2::splat(map.size())));
    }
    let weight_step = map.size() / (map.weight_side().max(2) - 1) as f32;
    for (rect, step) in [(changes.ground, map.spacing()), (changes.weights, weight_step)] {
        if !rect.is_empty() {
            let at = |x: usize, z: usize| Vec2::new(x as f32, z as f32) * step;
            rects.push((at(rect.x0, rect.z0) - step, at(rect.x1, rect.z1)));
        }
    }
    for grown in state.grown.iter_mut().filter(|g| g.ground == ground) {
        grown.changes.extend_from_slice(&rects);
    }
}
