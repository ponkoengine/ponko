//! Far representations of dense instanced content (#745): towns of
//! buildings and forests of trees out to 20 km, drawn six ways (every copy
//! in full, the copies only near, per-copy simplified far levels, per-copy
//! plain cards, per-copy baked impostor cards, and merged far cells). Offscreen through
//! a game's own frame (`Game::bench_offscreen`); needs a GPU and the
//! `render` feature:
//!
//! ```sh
//! cargo run --release -p ponko_bench --features render -- render/far
//! ```
//!
//! Settings: `PONKO_FAR_FRAMES` (measured frames, default 240),
//! `PONKO_FAR_WARMUP` (default 60), `PONKO_FAR_CULLING` (`auto`, `gpu` or
//! `cpu`: the copies' batches' path), `PONKO_FAR_SWITCH` (where the far
//! representation starts, m, default 2000), `PONKO_FAR_SHOTS` (a folder:
//! one screenshot per representation, and their differences from `full`).
//! The results and how to read them: `FAR_FIELD.md`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use ponko::prelude::*;
use ponko::render::{
    BatchCulling, FarCellBuilder, InstanceBatchOptions, InstanceLevel, MaterialDesc, Mesh, MeshData, Model, RenderStats,
};

use crate::{Bench, report};

const SIZE: (u32, u32) = (1280, 720);

/// How the content past the switch distance is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Far {
    /// Every copy in full, to the horizon.
    Full,
    /// The copies stop at the switch: nothing beyond (the floor).
    NearOnly,
    /// Each copy switches to its mesh simplified by vertex clustering.
    Simplified,
    /// Each copy switches to two crossed cards in its mean colour: the
    /// geometry and draws of an impostor, without the baked atlas.
    Cards,
    /// Each copy switches to two crossed cards showing a view of the model
    /// baked once with `Graphics::render_icon` (128 px, cut out where the
    /// model isn't, unlit): an impostor's silhouette and texture cost.
    Impostor,
    /// Each 1 km cell's copies, merged and clustered into one mesh (two
    /// levels: a pixel at the switch, and at four times it).
    Merged,
}

impl Far {
    pub const ALL: [Far; 6] = [
        Far::Full,
        Far::NearOnly,
        Far::Simplified,
        Far::Cards,
        Far::Impostor,
        Far::Merged,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Far::Full => "full",
            Far::NearOnly => "near-only",
            Far::Simplified => "simplified",
            Far::Cards => "cards",
            Far::Impostor => "impostor",
            Far::Merged => "merged",
        }
    }
}

/// Deterministic hash noise in 0..1.
fn noise(i: u32, salt: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Appends `part` moved by `at` and coloured `color` to `mesh`.
fn append(mesh: &mut MeshData, part: &MeshData, at: Mat4, color: Color) {
    let first = mesh.positions.len() as u32;
    mesh.positions
        .extend(part.positions.iter().map(|&p| at.transform_point3(p)));
    let normal = at.inverse().transpose();
    mesh.normals.extend(
        part.normals
            .iter()
            .map(|&n| normal.transform_vector3(n).normalize_or(Vec3::Y)),
    );
    mesh.colors.extend(std::iter::repeat_n(color, part.positions.len()));
    mesh.indices.extend(part.indices.iter().map(|i| i + first));
}

/// A house about 10 x 8 x 12 m: walls, a pitched roof, a chimney and
/// sixteen window boxes (about 230 triangles), coloured by its corners.
pub fn building() -> MeshData {
    let mut mesh = MeshData::default();
    let cube = MeshData::cube(1.0);
    let wall = Color::rgb(0.85, 0.8, 0.7);
    append(
        &mut mesh,
        &cube,
        Mat4::from_scale_rotation_translation(vec3(10.0, 8.0, 12.0), Quat::IDENTITY, vec3(0.0, 4.0, 0.0)),
        wall,
    );
    // The roof: a prism over the walls.
    let roof = Color::rgb(0.6, 0.2, 0.15);
    let r = MeshData {
        positions: vec![
            vec3(-5.5, 8.0, 6.5),
            vec3(5.5, 8.0, 6.5),
            vec3(0.0, 12.0, 6.5),
            vec3(-5.5, 8.0, -6.5),
            vec3(5.5, 8.0, -6.5),
            vec3(0.0, 12.0, -6.5),
        ],
        indices: vec![0, 1, 2, 4, 3, 5, 0, 2, 5, 0, 5, 3, 1, 4, 5, 1, 5, 2],
        ..Default::default()
    };
    let flat = flat_shaded(&r);
    append(&mut mesh, &flat, Mat4::IDENTITY, roof);
    append(
        &mut mesh,
        &cube,
        Mat4::from_scale_rotation_translation(vec3(1.0, 3.0, 1.0), Quat::IDENTITY, vec3(2.5, 11.5, 2.0)),
        Color::rgb(0.4, 0.35, 0.3),
    );
    let glass = Color::rgb(0.15, 0.2, 0.3);
    for i in 0..16 {
        let (side, row, col) = (i / 8, (i / 4) % 2, i % 4);
        let z = if side == 0 { 6.05 } else { -6.05 };
        append(
            &mut mesh,
            &cube,
            Mat4::from_scale_rotation_translation(
                vec3(1.2, 1.5, 0.2),
                Quat::IDENTITY,
                vec3(-3.6 + col as f32 * 2.4, 2.2 + row as f32 * 3.5, z),
            ),
            glass,
        );
    }
    mesh
}

/// A tree about 9 m high: a trunk and a canopy of two spheres (about 290
/// triangles).
pub fn tree() -> MeshData {
    let mut mesh = MeshData::default();
    append(
        &mut mesh,
        &MeshData::cube(1.0),
        Mat4::from_scale_rotation_translation(vec3(0.5, 3.0, 0.5), Quat::IDENTITY, vec3(0.0, 1.5, 0.0)),
        Color::rgb(0.35, 0.25, 0.15),
    );
    let leaves = Color::rgb(0.2, 0.45, 0.15);
    append(
        &mut mesh,
        &MeshData::sphere(2.6, 10),
        Mat4::from_translation(vec3(0.0, 4.8, 0.0)),
        leaves,
    );
    append(
        &mut mesh,
        &MeshData::sphere(1.8, 8),
        Mat4::from_translation(vec3(0.0, 7.0, 0.0)),
        leaves,
    );
    mesh
}

/// Every triangle with corners of its own and its face's normal.
fn flat_shaded(mesh: &MeshData) -> MeshData {
    let mut out = MeshData::default();
    for t in mesh.triangles() {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        let n = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let first = out.positions.len() as u32;
        out.positions.extend([a, b, c]);
        out.normals.extend([n; 3]);
        out.indices.extend([first, first + 1, first + 2]);
    }
    out
}

/// Two cards crossed at right angles, both ways round, as tall and wide as
/// `mesh`'s bounds, in its mean corner colour: an impostor's geometry.
fn cards(mesh: &MeshData) -> MeshData {
    let (min, max) = mesh
        .positions
        .iter()
        .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), &p| {
            (lo.min(p), hi.max(p))
        });
    let n = mesh.colors.len().max(1) as f32;
    let sum = mesh
        .colors
        .iter()
        .fold([0.0f32; 3], |s, c| [s[0] + c.r, s[1] + c.g, s[2] + c.b]);
    let color = Color::rgb(sum[0] / n, sum[1] / n, sum[2] / n);
    let mut out = MeshData::default();
    let (cx, cz) = ((min.x + max.x) * 0.5, (min.z + max.z) * 0.5);
    let (hx, hz) = ((max.x - min.x) * 0.5, (max.z - min.z) * 0.5);
    for (a, b) in [
        (vec3(cx - hx, 0.0, cz), vec3(cx + hx, 0.0, cz)),
        (vec3(cx, 0.0, cz - hz), vec3(cx, 0.0, cz + hz)),
    ] {
        for flip in [false, true] {
            let (a, b) = if flip { (b, a) } else { (a, b) };
            let quad = [
                a + Vec3::Y * min.y,
                b + Vec3::Y * min.y,
                b + Vec3::Y * max.y,
                a + Vec3::Y * max.y,
            ];
            let normal = (quad[1] - quad[0]).cross(quad[3] - quad[0]).normalize_or(Vec3::Y);
            let first = out.positions.len() as u32;
            out.positions.extend(quad);
            out.normals.extend([normal; 4]);
            out.colors.extend([color; 4]);
            out.indices
                .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
    }
    out
}

/// The field of view `impostor` bakes with: narrow, so the view is close
/// to a parallel projection.
const BAKE_FOV: f32 = 0.1;
/// The baked view's width and height in pixels.
const BAKE_SIZE: u32 = 128;

/// The sphere `Graphics::render_icon` frames a mesh by: around its box's
/// centre, holding every corner.
fn sphere(mesh: &MeshData) -> (Vec3, f32) {
    let (min, max) = mesh
        .positions
        .iter()
        .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), &p| {
            (lo.min(p), hi.max(p))
        });
    let center = (min + max) * 0.5;
    let radius = mesh.positions.iter().map(|p| p.distance(center)).fold(0.0, f32::max);
    (center, radius)
}

/// Two crossed cards, each the square `render_icon` fills when it frames
/// `mesh` from +Z through `BAKE_FOV`, textured with that view.
fn impostor_cards(mesh: &MeshData) -> MeshData {
    let (c, r) = sphere(mesh);
    let distance = r / (BAKE_FOV * 0.5).sin() * 1.05;
    let h = distance * (BAKE_FOV * 0.5).tan();
    let mut out = MeshData::default();
    for (right, normal) in [(Vec3::X, Vec3::Z), (Vec3::Z, -Vec3::X)] {
        let first = out.positions.len() as u32;
        out.positions.extend([
            c - right * h - Vec3::Y * h,
            c + right * h - Vec3::Y * h,
            c + right * h + Vec3::Y * h,
            c - right * h + Vec3::Y * h,
        ]);
        out.normals.extend([normal; 4]);
        out.uvs
            .extend([vec2(0.0, 1.0), vec2(1.0, 1.0), vec2(1.0, 0.0), vec2(0.0, 0.0)]);
        out.indices
            .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    out
}

/// What the scene holds: the copies' transforms and tints, by kind.
pub struct Content {
    pub buildings: Vec<Mat4>,
    pub building_tints: Vec<Color>,
    pub trees: Vec<Mat4>,
}

/// Towns and forests scattered over the view's wedge from 300 m to 20 km,
/// evenly by area: 48 towns of 600 houses within 350 m, and 64 forests of
/// 1,000 trees within 300 m (92,800 copies).
pub fn content() -> Content {
    let mut c = Content {
        buildings: Vec::new(),
        building_tints: Vec::new(),
        trees: Vec::new(),
    };
    let spot = |i: u32, salt: u32| {
        // Even by area between 300 m and 20 km, within 42 degrees of -Z.
        let (near, far) = (300.0f32, 20_000.0f32);
        let d = (near * near + noise(i, salt) * (far * far - near * near)).sqrt();
        let a = (noise(i, salt + 1) - 0.5) * 2.0 * 42f32.to_radians();
        vec2(a.sin() * d, -a.cos() * d)
    };
    for town in 0..48 {
        let centre = spot(town, 11);
        for h in 0..600u32 {
            let k = town * 1000 + h;
            let r = 350.0 * noise(k, 3).sqrt();
            let a = noise(k, 4) * std::f32::consts::TAU;
            let p = centre + vec2(a.cos(), a.sin()) * r;
            let turn = Quat::from_rotation_y((noise(k, 5) * 4.0).floor() * std::f32::consts::FRAC_PI_2 + a);
            let scale = Vec3::new(1.0, 0.8 + noise(k, 6) * 0.8, 1.0);
            c.buildings
                .push(Mat4::from_scale_rotation_translation(scale, turn, vec3(p.x, 0.0, p.y)));
            let shade = 0.8 + noise(k, 7) * 0.2;
            c.building_tints
                .push(Color::rgb(shade, shade, shade * (0.9 + noise(k, 8) * 0.1)));
        }
    }
    for forest in 0..64 {
        let centre = spot(forest, 23);
        for t in 0..1000u32 {
            let k = forest * 1000 + t;
            let r = 300.0 * noise(k, 13).sqrt();
            let a = noise(k, 14) * std::f32::consts::TAU;
            let p = centre + vec2(a.cos(), a.sin()) * r;
            let s = 0.8 + noise(k, 15) * 0.5;
            c.trees.push(Mat4::from_scale_rotation_translation(
                Vec3::splat(s),
                Quat::from_rotation_y(noise(k, 16) * std::f32::consts::TAU),
                vec3(p.x, 0.0, p.y),
            ));
        }
    }
    c
}

/// How the bench draws: which far representation, where it starts, and the
/// copies' batches' culling path.
#[derive(Clone, Copy, Debug)]
pub struct Setup {
    pub far: Far,
    pub switch: f32,
    pub culling: BatchCulling,
    /// The simplifying grid, in pixels at the distance a level starts.
    pub grid: f32,
}

/// What a scene put on the GPU and what building it cost.
#[derive(Clone, Debug, Default)]
pub struct Built {
    /// Bytes of mesh data made for the far representation (positions,
    /// normals, colours and indices as `MeshData` holds them).
    pub far_mesh_bytes: usize,
    /// Bytes of the copies' instance data (80 bytes a copy, all batches).
    pub instance_bytes: usize,
    /// Batches made.
    pub batches: usize,
    /// Far triangles made (every far mesh once).
    pub far_triangles: usize,
    /// Time spent simplifying and merging, in ms.
    pub build_ms: f64,
}

fn mesh_bytes(m: &MeshData) -> usize {
    m.positions.len() * 12 + m.normals.len() * 12 + m.colors.len() * 16 + m.indices.len() * 4
}

/// How high the camera is: a hill or a low flight, from where towns 2 to
/// 20 km away cover the rows from the horizon to the middle of the view.
pub const EYE: f32 = 300.0;
/// Where the camera looks: the ground this far ahead.
const AIM: f32 = 2_500.0;

/// The camera: `EYE` up, looking at the ground `AIM` ahead toward -Z,
/// swaying a little side to side.
pub fn camera(ctx: &mut Ctx, frame: u64) {
    let cam = &mut ctx.scene3d.camera;
    cam.position = vec3(0.0, EYE, 0.0);
    cam.far = 30_000.0;
    let sway = (frame as f32 * 0.01).sin() * 0.05;
    cam.look_at(vec3(sway.sin() * AIM, 0.0, -sway.cos() * AIM));
}

/// The fraction of the view's height (from the top) at which the ground
/// `distance` ahead shows, for a view `fov_y` high.
fn row_of(distance: f32, fov_y: f32) -> f32 {
    let below = (EYE / distance).atan() - (EYE / AIM).atan();
    0.5 + below / fov_y
}

/// A batch made a few frames after setup: one whose material shows a
/// baked view, made once the bake's frame has drawn.
pub struct Deferred {
    levels: Vec<InstanceLevel>,
    transforms: Vec<Mat4>,
    tints: Vec<Color>,
    options: InstanceBatchOptions,
}

impl Deferred {
    /// Makes the batch.
    pub fn create(self, ctx: &mut Ctx) {
        ctx.gfx
            .create_instance_batch_levels(&self.levels, &self.transforms, &self.tints, self.options);
    }
}

/// Builds the scene into `ctx`; batches that must wait for a bake are
/// returned for `Deferred::create`.
pub fn build(ctx: &mut Ctx, setup: Setup, deferred: &mut Vec<Deferred>) -> Built {
    let content = content();
    let mut built = Built::default();
    ctx.scene3d.lighting.sun_direction = vec3(-0.4, -0.7, -0.5).normalize();
    let ground_mat = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::rgb(0.35, 0.42, 0.28)).with_roughness(1.0));
    let ground = ctx.gfx.create_mesh(&MeshData::plane(80_000.0), ground_mat);
    ctx.world.spawn((ponko::d3::Transform::default(), Model::new(ground)));
    let white = ctx.gfx.create_material(MaterialDesc::default().with_roughness(0.9));
    let fov = ctx.scene3d.camera.fov_y;
    let pixel = FarCellBuilder::pixel_size(setup.switch, fov, SIZE.1 as f32) * setup.grid;
    let kinds = [
        (building(), content.buildings.clone(), content.building_tints.clone()),
        (tree(), content.trees.clone(), Vec::new()),
    ];
    let started = std::time::Instant::now();
    for (data, transforms, tints) in &kinds {
        let full = ctx.gfx.create_mesh(data, white);
        let near = |end: f32| InstanceLevel {
            mesh: full,
            min_distance: 0.0,
            max_distance: end,
            camera: true,
            shadows: true,
        };
        let far_level = |mesh: Mesh, from: f32| InstanceLevel {
            mesh,
            min_distance: from,
            max_distance: f32::INFINITY,
            camera: true,
            shadows: false,
        };
        let levels = match setup.far {
            Far::Full => vec![near(f32::INFINITY)],
            Far::NearOnly | Far::Merged => vec![near(setup.switch)],
            Far::Simplified => {
                let simple = data.clustered(pixel);
                built.far_mesh_bytes += mesh_bytes(&simple);
                built.far_triangles += simple.indices.len() / 3;
                let mesh = ctx.gfx.create_mesh(&simple, white);
                vec![near(setup.switch), far_level(mesh, setup.switch)]
            }
            Far::Cards => {
                let card = cards(data);
                built.far_mesh_bytes += mesh_bytes(&card);
                built.far_triangles += card.indices.len() / 3;
                let mesh = ctx.gfx.create_mesh(&card, white);
                vec![near(setup.switch), far_level(mesh, setup.switch)]
            }
            Far::Impostor => {
                let source = ctx.gfx.create_mesh(data, white);
                let mut icon = ponko::render::Icon::new(BAKE_SIZE).with_from(Vec3::Z);
                icon.fov_y = BAKE_FOV;
                let view = ctx.gfx.render_icon(source, &icon);
                let card = impostor_cards(data);
                built.far_mesh_bytes += mesh_bytes(&card) + (BAKE_SIZE * BAKE_SIZE * 4) as usize;
                built.far_triangles += card.indices.len() / 3;
                let material = ctx.gfx.create_material(
                    MaterialDesc::default()
                        .with_texture(Some(view.texture()))
                        .with_blend(ponko::render::Blend::Cutout)
                        .with_double_sided(true)
                        .with_unlit(true),
                );
                let mesh = ctx.gfx.create_mesh(&card, material);
                vec![near(setup.switch), far_level(mesh, setup.switch)]
            }
        };
        let options = InstanceBatchOptions {
            culling: setup.culling,
            ..Default::default()
        };
        if setup.far == Far::Impostor {
            deferred.push(Deferred {
                levels,
                transforms: transforms.clone(),
                tints: tints.clone(),
                options,
            });
        } else {
            ctx.gfx
                .create_instance_batch_levels(&levels, transforms, tints, options);
        }
        built.batches += 1;
        built.instance_bytes += transforms.len() * 80;
    }
    if setup.far == Far::Merged {
        // One builder per 1 km cell holding copies.
        let cell = 1024.0;
        let mut cells: std::collections::BTreeMap<(i32, i32), FarCellBuilder> = Default::default();
        for (data, transforms, tints) in &kinds {
            let mut by_cell: std::collections::BTreeMap<(i32, i32), (Vec<Mat4>, Vec<Color>)> = Default::default();
            for (i, t) in transforms.iter().enumerate() {
                let p = t.w_axis;
                let key = ((p.x / cell).floor() as i32, (p.z / cell).floor() as i32);
                let entry = by_cell.entry(key).or_default();
                entry.0.push(*t);
                if let Some(&tint) = tints.get(i) {
                    entry.1.push(tint);
                }
            }
            for (key, (ts, cs)) in by_cell {
                let origin = vec3((key.0 as f32 + 0.5) * cell, 0.0, (key.1 as f32 + 0.5) * cell);
                cells
                    .entry(key)
                    .or_insert_with(|| FarCellBuilder::new(origin))
                    .add(data, Color::WHITE, &ts, &cs);
            }
        }
        let coarse = FarCellBuilder::pixel_size(setup.switch * 4.0, fov, SIZE.1 as f32) * setup.grid;
        for builder in cells.values() {
            let fine = builder.build(pixel);
            let rough = builder.build(coarse);
            if fine.indices.is_empty() || rough.indices.is_empty() {
                continue;
            }
            built.far_mesh_bytes += mesh_bytes(&fine) + mesh_bytes(&rough);
            built.far_triangles += (fine.indices.len() + rough.indices.len()) / 3;
            let fine_mesh = ctx.gfx.create_mesh(&fine, white);
            let rough_mesh = ctx.gfx.create_mesh(&rough, white);
            let start = builder.switch_distance(setup.switch);
            let levels = [
                InstanceLevel {
                    mesh: fine_mesh,
                    min_distance: start,
                    max_distance: setup.switch * 4.0,
                    camera: true,
                    shadows: false,
                },
                InstanceLevel {
                    mesh: rough_mesh,
                    min_distance: setup.switch * 4.0,
                    max_distance: f32::INFINITY,
                    camera: true,
                    shadows: false,
                },
            ];
            ctx.gfx.create_instance_batch_levels(
                &levels,
                &[Mat4::from_translation(builder.center())],
                &[],
                InstanceBatchOptions {
                    cast_shadows: false,
                    ..Default::default()
                },
            );
            built.batches += 1;
        }
    }
    built.build_ms = started.elapsed().as_secs_f64() * 1e3;
    built
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    frame: Duration,
    stats: RenderStats,
}

fn number(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

fn median(mut values: Vec<f64>) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// Mean absolute difference (0..255) between two screenshots over the rows
/// from `top` to `bottom` (fractions of the height), and the fraction of
/// pixels there that differ by more than 24.
fn image_diff(a: &std::path::Path, b: &std::path::Path, top: f32, bottom: f32) -> Option<(f64, f64)> {
    let a = image::open(a).ok()?.to_rgb8();
    let b = image::open(b).ok()?.to_rgb8();
    if a.dimensions() != b.dimensions() {
        return None;
    }
    let (w, h) = a.dimensions();
    let (y0, y1) = ((top * h as f32) as u32, (bottom * h as f32) as u32);
    let (mut sum, mut off, mut n) = (0.0f64, 0usize, 0usize);
    for y in y0..y1 {
        for x in 0..w {
            let (p, q) = (a.get_pixel(x, y), b.get_pixel(x, y));
            let d = (0..3)
                .map(|i| (i32::from(p[i]) - i32::from(q[i])).unsigned_abs())
                .sum::<u32>() as f64
                / 3.0;
            sum += d;
            off += usize::from(d > 24.0);
            n += 1;
        }
    }
    Some((sum / n as f64, off as f64 / n as f64))
}

/// Runs the representations the filter keeps.
pub fn run(b: &mut Bench) {
    let frames = number("PONKO_FAR_FRAMES", 240).max(1);
    let warmup = number("PONKO_FAR_WARMUP", 60);
    let switch = number("PONKO_FAR_SWITCH", 2000) as f32;
    let grid = std::env::var("PONKO_FAR_GRID")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|g| g.is_finite() && *g > 0.0)
        .unwrap_or(1.0);
    let culling = match std::env::var("PONKO_FAR_CULLING").as_deref() {
        Ok("gpu") => BatchCulling::PreferGpu,
        Ok("cpu") => BatchCulling::PreferCpu,
        _ => BatchCulling::Auto,
    };
    let shots = std::env::var_os("PONKO_FAR_SHOTS").map(PathBuf::from);
    let mut header = false;
    for far in Far::ALL {
        let name = format!("render/far {}", far.name());
        if b.skips(&name) {
            continue;
        }
        let samples = Rc::new(RefCell::new(Vec::<Sample>::new()));
        let built = Rc::new(RefCell::new(Built::default()));
        let adapter = Rc::new(RefCell::new(String::new()));
        let shot = shots.as_ref().map(|dir| dir.join(format!("{}.png", far.name())));
        let total = (warmup + frames + 2) as u64;
        let (s, bl, ad, sh) = (samples.clone(), built.clone(), adapter.clone(), shot.clone());
        let setup = Setup {
            far,
            switch,
            culling,
            grid,
        };
        let waiting = Rc::new(RefCell::new(Vec::<Deferred>::new()));
        let wait = waiting.clone();
        let result = Game::new("far field", SIZE.0, SIZE.1)
            .bench_offscreen()
            .system(move |ctx: &mut Ctx| {
                let frame = ctx.time.frame();
                camera(ctx, frame);
                if frame == 3 {
                    for d in wait.borrow_mut().drain(..) {
                        d.create(ctx);
                    }
                }
            })
            .bench_after_frame(move |ctx, elapsed| {
                let frame = ctx.time.frame();
                if ad.borrow().is_empty() {
                    *ad.borrow_mut() = ctx.bench_adapter().unwrap_or_default();
                }
                if frame as usize > warmup {
                    s.borrow_mut().push(Sample {
                        frame: elapsed,
                        stats: ctx.perf.render_stats(),
                    });
                }
                if frame as usize == warmup
                    && let Some(path) = &sh
                {
                    ctx.gfx.save_screenshot(path.clone());
                }
            })
            .try_run_headless(total, move |ctx| {
                *bl.borrow_mut() = build(ctx, setup, &mut waiting.borrow_mut());
            });
        if let Err(reason) = result {
            println!("{name:<40} skipped: {reason}");
            return;
        }
        let samples = samples.borrow();
        let built = built.borrow();
        if !header {
            header = true;
            println!(
                "render/far: {} x {}, {warmup} warm-up + {frames} measured frames, switch at {switch} m, grid {grid} px, culling {culling:?}, on {}",
                SIZE.0,
                SIZE.1,
                adapter.borrow()
            );
            println!("    | far | frame ms | cpu ms | gpu ms | far tris made | far MiB | build ms | batches |");
        }
        let mut times: Vec<Duration> = samples.iter().map(|s| s.frame).collect();
        b.report(report::Record::new(
            &format!("{name} frame"),
            report::Kind::Steady,
            warmup,
            &mut times,
        ));
        let med = |f: fn(&Sample) -> f64| median(samples.iter().map(f).collect());
        println!(
            "    | {} | {:.2} | {:.2} | {:.2} | {} | {:.2} | {:.0} | {} |",
            far.name(),
            med(|s| s.frame.as_secs_f64() * 1e3),
            med(|s| f64::from(s.stats.cpu_ms)),
            median(samples.iter().filter_map(|s| s.stats.gpu_ms.map(f64::from)).collect()),
            built.far_triangles,
            built.far_mesh_bytes as f64 / (1 << 20) as f64,
            built.build_ms,
            built.batches,
        );
    }
    if let Some(dir) = shots {
        let full = dir.join("full.png");
        let fov = 60f32.to_radians();
        let (top, bottom) = (row_of(20_000.0, fov), row_of(switch, fov));
        println!("    | far | mean diff, far rows | pixels off >24, far rows |");
        for far in &Far::ALL[1..] {
            let other = dir.join(format!("{}.png", far.name()));
            // The rows past the switch: from 20 km down to the switch.
            if let Some((mean, off)) = image_diff(&full, &other, top, bottom) {
                println!("    | {} | {mean:.2} | {:.1}% |", far.name(), off * 100.0);
            }
        }
    }
}
