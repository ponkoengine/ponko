//! The picture of the roads: meshes that follow the network.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DVec3, Vec2, Vec3, vec2};
use ponko_ecs::{Component, Entity};

use super::{JointId, PieceId, RoadGround, RoadKind, RoadLane, RoadNetwork};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::d3::Transform;
use crate::random::Noise;
use crate::reflect::NotSaved;
use crate::render::{LodGroup, LodLevel, LodRenderer, Material, MaterialDesc, Mesh, MeshData, Model};
use crate::texture::Texture;
use ponko_render::three::roads::mesh::{Meshes, REPEAT};
use ponko_render::three::roads::network::{SEED, flat, mix};

/// Roads are drawn in squares of this size, so that a town is a few draws.
const SQUARE: f32 = 160.0;
/// How far away sleepers, posts and stop lines are still drawn.
const SMALL: f32 = 420.0;

/// Marks what a [`RoadView`] made: after a load it is gone from the world.
#[derive(Clone, Component)]
#[component(no_reflect)]
struct RoadPart;

/// Draws a [`RoadNetwork`]: the surfaces with their lines, closed crossings,
/// kerbs and pavements, rails and sleepers, fences, walls, and bridges with
/// their piers.
///
/// Make one and call [`update`](Self::update) in every frame. It follows the
/// roads by itself: after a change it draws only the squares anew where
/// something is different, and after an undo or a load it needs no word
/// either.
///
/// ```no_run
/// use ponko::prelude::*;
/// use ponko::roads::{RoadKind, RoadNetwork, RoadView};
///
/// fn hills(at: Vec2) -> f32 { at.x * 0.02 }
///
/// Game::new("Roads", 1280, 720)
///     .setup(|ctx| {
///         ctx.world.insert_resource(RoadNetwork::new(RoadKind::street()));
///         let mut view = RoadView::new(ctx);
///         move |ctx: &mut Ctx| {
///             let roads = ctx.world.remove_resource::<RoadNetwork>().expect("set up");
///             view.update(ctx, &roads, &hills);
///             ctx.world.insert_resource(roads);
///         }
///     })
///     .run();
/// ```
#[derive(Debug)]
pub struct RoadView {
    /// For each kind, its picture and its material.
    looks: Vec<(RoadKind, Texture, Material)>,
    /// Materials the game gave.
    own: BTreeMap<usize, Material>,
    plain: Material,
    solid: Material,
    squares: BTreeMap<(i32, i32), Square>,
    seen: Option<u64>,
}

#[derive(Debug, Default)]
struct Square {
    /// Another number when it has to be drawn anew.
    hash: u64,
    parts: Vec<(Entity, Mesh)>,
}

impl RoadView {
    /// A view that hasn't drawn anything yet.
    #[must_use]
    pub fn new(ctx: &mut Ctx) -> Self {
        let grain = ctx.gfx.create_texture(256, 256, &grain(256));
        let desc = MaterialDesc::color(Color::WHITE).with_weathering(1.0);
        let plain = ctx.gfx.create_material(desc.with_texture(grain).with_roughness(0.92));
        let solid = ctx.gfx.create_material(desc.with_roughness(0.85));
        Self {
            looks: Vec::new(),
            own: BTreeMap::new(),
            plain,
            solid,
            squares: BTreeMap::new(),
            seen: None,
        }
    }

    /// Draws the surface of kind number `kind` with a material of the
    /// game's. Its image goes across the road from left to right once, and
    /// comes again every 8 units along it.
    #[must_use]
    pub fn with_surface(mut self, kind: usize, material: Material) -> Self {
        self.own.insert(kind, material);
        self
    }

    /// Draws what has changed since the last time. `ground` is the ground
    /// without roads, as for [`RoadNetwork::plan`]; the piers of bridges
    /// stand on it.
    pub fn update(&mut self, ctx: &mut Ctx, roads: &RoadNetwork, ground: &impl RoadGround) {
        self.update_on(ctx, roads, ground);
    }

    fn update_on(&mut self, ctx: &mut Ctx, roads: &RoadNetwork, ground: &dyn RoadGround) {
        // After a load the entities are gone, whatever has their ids now.
        let lost = self.squares.values().any(|s| {
            s.parts
                .first()
                .is_some_and(|(e, _)| ctx.world.get::<RoadPart>(*e).is_none())
        });
        if lost {
            self.clear(ctx);
        }
        let other_kinds =
            self.looks.len() != roads.kinds().len() || self.looks.iter().zip(roads.kinds()).any(|(a, b)| a.0 != *b);
        if other_kinds {
            self.clear(ctx);
            self.paint(ctx, roads.kinds());
        }
        if self.seen == Some(roads.fingerprint()) {
            return;
        }
        self.seen = Some(roads.fingerprint());
        type Content = (u64, Vec<PieceId>, Vec<JointId>);
        let mut now: BTreeMap<(i32, i32), Content> = BTreeMap::new();
        for (id, piece) in roads.pieces() {
            let middle = piece.at(piece.length() / 2.0).position;
            let square = now.entry(square(middle)).or_insert((SEED, Vec::new(), Vec::new()));
            square.0 = mix(mix(square.0, piece.hash), u64::from(id.0));
            for joint in [piece.from(), piece.to()] {
                square.0 = mix(square.0, roads.joints[&joint].hash);
            }
            square.1.push(id);
        }
        for (id, joint) in roads.joints() {
            let square = now
                .entry(square(joint.position()))
                .or_insert((SEED, Vec::new(), Vec::new()));
            square.0 = mix(square.0, joint.hash);
            // Its corners look like its pieces, and end where they do.
            for piece in joint.pieces() {
                square.0 = mix(square.0, roads.pieces[&piece].hash);
            }
            square.2.push(id);
        }
        let gone: BTreeSet<(i32, i32)> = self.squares.keys().filter(|s| !now.contains_key(s)).copied().collect();
        for at in gone {
            self.free(ctx, at);
        }
        for (at, (hash, pieces, joints)) in now {
            if self.squares.get(&at).is_some_and(|s| s.hash == hash) {
                continue;
            }
            let mut out = Meshes::default();
            for id in pieces {
                roads.draw_piece(&mut out, id, ground);
            }
            for id in joints {
                roads.draw_joint(&mut out, id, ground);
            }
            self.free(ctx, at);
            let parts = self.show(ctx, out);
            self.squares.insert(at, Square { hash, parts });
        }
    }

    /// Takes everything it drew out of the world; the next
    /// [`update`](Self::update) draws it again.
    pub fn clear(&mut self, ctx: &mut Ctx) {
        for at in self.squares.keys().copied().collect::<Vec<_>>() {
            self.free(ctx, at);
        }
        self.seen = None;
    }

    fn free(&mut self, ctx: &mut Ctx, at: (i32, i32)) {
        for (entity, mesh) in self.squares.remove(&at).unwrap_or_default().parts {
            if ctx.world.get::<RoadPart>(entity).is_some() {
                ctx.world.despawn(entity);
            }
            ctx.free(mesh);
        }
    }

    fn paint(&mut self, ctx: &mut Ctx, kinds: &[RoadKind]) {
        for (_, texture, material) in self.looks.drain(..) {
            ctx.free(material);
            ctx.free(texture);
        }
        for kind in kinds {
            let (width, height, pixels) = picture(kind);
            let texture = ctx.gfx.create_texture(width, height, &pixels);
            let desc = MaterialDesc::color(Color::WHITE).with_weathering(1.0);
            let material = ctx.gfx.create_material(desc.with_texture(texture).with_roughness(0.92));
            self.looks.push((kind.clone(), texture, material));
        }
    }

    /// Puts the meshes of a square into the world.
    fn show(&self, ctx: &mut Ctx, out: Meshes) -> Vec<(Entity, Mesh)> {
        let mut parts = Vec::new();
        let mut put = |ctx: &mut Ctx, mut data: MeshData, material: Material, shadows: bool, small: bool| {
            if data.indices.is_empty() {
                return;
            }
            let (min, max) = data
                .positions
                .iter()
                .fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
            let middle = (min + max) / 2.0;
            for p in &mut data.positions {
                *p -= middle;
            }
            let mesh = ctx.gfx.create_mesh(&data, material);
            ctx.gfx.set_mesh_shadows(mesh, shadows);
            let place = Transform::at(ctx.gfx.world_origin().to_local(DVec3::from(middle)));
            let entity = ctx.world.spawn((place, NotSaved, RoadPart));
            if small {
                let size = SQUARE;
                let far = LodLevel::at_distance(SMALL, size, 50f32.to_radians(), vec![LodRenderer::new(mesh)]);
                ctx.world.insert(entity, LodGroup::new(size, vec![far]));
            } else {
                ctx.world.insert(entity, Model::new(mesh));
            }
            parts.push((entity, mesh));
        };
        for (kind, data) in out.lined.into_iter().enumerate() {
            let material = self.own.get(&kind).copied().unwrap_or(self.looks[kind].2);
            put(ctx, data, material, false, false);
        }
        put(ctx, out.plain, self.plain, false, false);
        put(ctx, out.solid, self.solid, true, false);
        put(ctx, out.small, self.solid, true, true);
        parts
    }
}

fn square(at: Vec3) -> (i32, i32) {
    let at = (flat(at) / SQUARE).floor();
    (at.x as i32, at.y as i32)
}

/// How bright asphalt is at a place, around 1, the same again after `REPEAT`
/// units each way.
fn asphalt(at: Vec2) -> f32 {
    let (fine, broad) = (Noise::new(3), Noise::new(4));
    let look = |p: Vec2| fine.at(p * 22.0) * 0.10 + fine.at(p * 7.0) * 0.05 + broad.at(p * 0.9) * 0.09;
    // Over the last quarter it fades into what lies before the start.
    let fade = |v: f32| ((v / REPEAT - 0.75) * 4.0).clamp(0.0, 1.0);
    let (u, v) = (fade(at.x), fade(at.y));
    let row = |y: f32| look(vec2(at.x, y)) * (1.0 - u) + look(vec2(at.x - REPEAT, y)) * u;
    1.0 + row(at.y) * (1.0 - v) + row(at.y - REPEAT) * v
}

fn byte(linear: f32) -> u8 {
    (crate::three::to_srgb(linear.clamp(0.0, 1.0)) * 255.0).round() as u8
}

/// The image of a surface without lines.
fn grain(size: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let light = asphalt(vec2(x as f32, y as f32) / size as f32 * REPEAT) * 0.85;
            let light = byte(light);
            pixels.extend([light, light, light, 255]);
        }
    }
    pixels
}

/// The image of a kind's surface: its colour, its grain and its lines.
fn picture(kind: &RoadKind) -> (u32, u32, Vec<u8>) {
    let width = ((kind.width * 36.0) as u32).next_power_of_two().clamp(32, 1024);
    let height = if kind.look.paint.is_some() { 512 } else { 256 };
    let paint = kind.look.paint.map(crate::three::linear);
    let lines = lines(kind);
    let half = kind.width / 2.0;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let at = vec2(
                (x as f32 + 0.5) / width as f32 * kind.width,
                y as f32 / height as f32 * REPEAT,
            );
            let side = at.x - half;
            let mut light = asphalt(vec2(at.x.rem_euclid(REPEAT), at.y)) * 0.85;
            if paint.is_some() {
                // Where the wheels go it is worn lighter, between them darker.
                let near = kind.lanes.iter().fold(f32::MAX, |n, l| n.min((side - l.side).abs()));
                light *= 1.0 - 0.10 * (1.0 - near / 0.5).clamp(0.0, 1.0)
                    + 0.06 * (1.0 - (near - 0.85).abs() / 0.35).clamp(0.0, 1.0);
            }
            let mut color = [light; 3];
            if let Some(paint) = paint {
                // As wide as they are, with an edge of one pixel.
                let pixel = kind.width / width as f32;
                let mut on = 0.0f32;
                for line in &lines {
                    if line.dashed && at.y >= 3.4 {
                        continue;
                    }
                    let far = (side - line.side).abs() - 0.07;
                    on = on.max((1.0 - far / pixel).clamp(0.0, 1.0));
                }
                // Worn a little.
                let on = on * (0.86 + 0.14 * light.min(1.0));
                let own = kind.look.surface.map_or([1.0; 4], crate::three::linear);
                for (c, (paint, own)) in color.iter_mut().zip(paint.iter().zip(own)) {
                    // Its own colour comes on below.
                    *c += (paint / own.max(0.01) - *c) * on;
                }
            }
            let own = kind.look.surface.map_or([1.0; 4], crate::three::linear);
            pixels.extend([
                byte(color[0] * own[0]),
                byte(color[1] * own[1]),
                byte(color[2] * own[2]),
                255,
            ]);
        }
    }
    (width, height, pixels)
}

struct Line {
    side: f32,
    dashed: bool,
}

/// Where a kind has lines: along its edges, dashed between lanes, and where
/// two or more lanes meet as many that come towards them, a double one.
fn lines(kind: &RoadKind) -> Vec<Line> {
    let mut lines = Vec::new();
    if kind.look.edge_lines {
        let side = kind.width / 2.0 - 0.3;
        lines.extend([side, -side].map(|side| Line { side, dashed: false }));
    }
    let mut lanes: Vec<RoadLane> = kind.lanes.clone();
    lanes.sort_by(|a, b| a.side.total_cmp(&b.side));
    for pair in lanes.windows(2) {
        let side = (pair[0].side + pair[1].side) / 2.0;
        if pair[0].back != pair[1].back && lanes.len() > 2 {
            lines.extend([0.12, -0.12].map(|by| Line {
                side: side + by,
                dashed: false,
            }));
        } else {
            lines.push(Line { side, dashed: true });
        }
    }
    lines
}
