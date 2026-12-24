//! 3D frame extraction: what collecting a world's visible models costs each
//! frame (the CPU side of drawing, before any GPU work), and how many
//! instance bytes the frame would upload.
//!
//! One world of `MODELS` models on a grid, drawn by a camera in the middle
//! with the default sun shadows, in these workloads:
//!
//! - `still`: nothing changes between frames.
//! - `camera`: the camera flies and turns; no model changes.
//! - `mixed`: the camera flies and 1% of the models move every frame.
//! - `dynamic`: the camera flies and every model moves every frame.
//! - `edits`: the camera flies; 100 models are despawned and 100 spawned
//!   every frame.
//! - `rebuild`: the first frame of a new collection (nothing remembered):
//!   the worst case.
//!
//! The collection looks only at the models written since the last frame,
//! as the main view's does. `extract-300k/*` is an open world of 300,000
//! static models under a `still` and a `camera` workload, both that way
//! and comparing every model each frame (`*-compare`, as a target camera's
//! collection does, and every collection did before).
//!
//! `stream-tiles-*` streams a world: among 100,000 models that stay, each
//! with a material of its own, a tile of 4,000 more comes every tenth frame
//! and the oldest of four goes. The tiles use materials and meshes the world
//! has (`known`), or each brings eight meshes and materials nobody drew
//! before (`new`), the usual case while a player travels.

use std::time::{Duration, Instant};

use ponko::d3::Camera as Camera3D;
use ponko::d3::Transform as Transform3D;
use ponko::prelude::{Entity, Vec3, World, vec3};
use ponko::render::ExtractionBench;
use ponko::render::Lighting;
use ponko::render::{Model, ModelMaterial};

use crate::{Bench, report};

const MODELS: usize = 100_000;
const MESHES: u32 = 64;
const SIDE: usize = 400;
const BIG: usize = 300_000;
const BIG_SIDE: usize = 600;
const SPACING: f32 = 4.0;
const WARMUP: usize = 30;
const FRAMES: usize = 120;

fn place(i: usize) -> Vec3 {
    place_in(i, MODELS, SIDE)
}

fn place_in(i: usize, models: usize, side: usize) -> Vec3 {
    let (x, z) = ((i % side) as f32, (i / side) as f32);
    let (wide, deep) = (side as f32, (models / side) as f32);
    vec3((x - wide * 0.5) * SPACING, 0.0, (z - deep * 0.5) * SPACING)
}

struct Scene {
    world: World,
    models: Vec<Entity>,
    extraction: ExtractionBench,
    camera: Camera3D,
    lighting: Lighting,
    frame: usize,
}

fn scene() -> Scene {
    scene_of(MODELS, SIDE)
}

fn scene_of(count: usize, side: usize) -> Scene {
    let extraction = ExtractionBench::new(MESHES);
    let mut world = World::new();
    let models = (0..count)
        .map(|i| {
            let mesh = extraction.mesh((i as u32).wrapping_mul(2_654_435_761) % MESHES);
            world.spawn((Transform3D::at(place_in(i, count, side)), Model::new(mesh)))
        })
        .collect();
    let mut camera = ExtractionBench::camera(1920.0, 1080.0);
    camera.far = 400.0;
    Scene {
        world,
        models,
        extraction,
        camera,
        lighting: Lighting::default(),
        frame: 0,
    }
}

impl Scene {
    /// Moves the camera along a slow circle, looking ahead and a little down.
    fn fly(&mut self) {
        let angle = self.frame as f32 * 0.004;
        let at = vec3(angle.cos() * 120.0, 12.0, angle.sin() * 120.0);
        let ahead = vec3((angle + 0.5).cos() * 150.0, 0.0, (angle + 0.5).sin() * 150.0);
        self.camera.position = at;
        self.camera.look_at(ahead);
    }

    /// Bobs every `every`th model up and down.
    fn bob(&mut self, every: usize) {
        let y = (self.frame % 2) as f32 * 0.25;
        for &e in self.models.iter().step_by(every) {
            self.world.get_mut::<Transform3D>(e).unwrap().position.y = y;
        }
    }

    /// Despawns `n` models and spawns as many.
    fn edit(&mut self, n: usize) {
        for k in 0..n {
            let i = (self.frame * 7919 + k * 104_729) % self.models.len();
            self.world.despawn(self.models[i]);
            let mesh = self.extraction.mesh((i as u32 + self.frame as u32) % MESHES);
            self.models[i] = self.world.spawn((Transform3D::at(place(i)), Model::new(mesh)));
        }
    }
}

pub fn run(b: &mut Bench) {
    type Change = fn(&mut Scene);
    let workloads: [(&str, Change); 5] = [
        ("still", |s| {
            if s.frame == 0 {
                s.fly();
            }
        }),
        ("camera", |s| s.fly()),
        ("mixed", |s| {
            s.fly();
            s.bob(100);
        }),
        ("dynamic", |s| {
            s.fly();
            s.bob(1);
        }),
        ("edits", |s| {
            s.fly();
            s.edit(100);
        }),
    ];
    for (name, change) in workloads {
        let name = format!("extract-100k/{name}");
        if b.skips(&name) {
            continue;
        }
        let mut s = scene();
        let mut times = Vec::with_capacity(FRAMES);
        let (mut uploaded, mut sample) = (0, Default::default());
        for i in 0..WARMUP + FRAMES {
            change(&mut s);
            let t = Instant::now();
            sample = s.extraction.collect(&mut s.world, &s.camera, &s.lighting);
            let took = t.elapsed();
            let bytes = s.extraction.sync_uploads();
            if i >= WARMUP {
                times.push(took);
                uploaded += bytes;
            }
            s.frame += 1;
        }
        b.report(report::Record::new(&name, report::Kind::Steady, WARMUP, &mut times));
        println!(
            "    {} visible + {} shadow instances in {} runs; {:.1} KiB of instances uploaded per frame; {:.1} KiB kept",
            sample.visible,
            sample.shadow,
            sample.runs,
            uploaded as f64 / FRAMES as f64 / 1024.0,
            sample.state_bytes as f64 / 1024.0
        );
    }
    // An open world of static models: what a frame costs when little or
    // nothing changed, following changes and comparing every model.
    let big: [(&str, Change, bool); 4] = [
        (
            "still",
            |s| {
                if s.frame == 0 {
                    s.fly()
                }
            },
            true,
        ),
        (
            "still-compare",
            |s| {
                if s.frame == 0 {
                    s.fly()
                }
            },
            false,
        ),
        ("camera", |s| s.fly(), true),
        ("camera-compare", |s| s.fly(), false),
    ];
    for (name, change, follow) in big {
        let name = format!("extract-300k/{name}");
        if b.skips(&name) {
            continue;
        }
        let mut s = scene_of(BIG, BIG_SIDE);
        s.extraction.follow_changes(follow);
        let mut times = Vec::with_capacity(FRAMES);
        let (mut followed, mut visits, mut sample) = (0, 0, Default::default());
        for i in 0..WARMUP + FRAMES {
            change(&mut s);
            let t = Instant::now();
            sample = s.extraction.collect(&mut s.world, &s.camera, &s.lighting);
            let took = t.elapsed();
            if i >= WARMUP {
                times.push(took);
                let (incremental, visited) = s.extraction.followed();
                followed += usize::from(incremental);
                visits += visited;
            }
            s.frame += 1;
        }
        b.report(report::Record::new(&name, report::Kind::Steady, WARMUP, &mut times));
        println!(
            "    {} visible + {} shadow instances; {followed} of {FRAMES} frames looked only at what changed ({visits} models looked at)",
            sample.visible, sample.shadow
        );
    }
    // The first frame of a collection that remembers nothing.
    let name = "extract-100k/rebuild";
    if !b.skips(name) {
        let mut s = scene();
        s.fly();
        let mut times: Vec<Duration> = (0..10 + 1)
            .map(|_| {
                s.extraction = ExtractionBench::new(MESHES);
                let t = Instant::now();
                s.extraction.collect(&mut s.world, &s.camera, &s.lighting);
                t.elapsed()
            })
            .skip(1)
            .collect();
        b.report(report::Record::new(name, report::Kind::Fresh, 1, &mut times));
    }
    for (name, new) in [("stream-tiles-100k/known", false), ("stream-tiles-100k/new", true)] {
        if !b.skips(name) {
            stream(b, name, new);
        }
    }
}

/// Models a streamed tile holds, how often one comes, and how many are there.
const TILE: usize = 4_000;
const TILE_EVERY: usize = 10;
const TILES: usize = 4;
/// Meshes, each with its own material, that a tile brings.
const TILE_MESHES: usize = 8;

fn stream(b: &mut Bench, name: &str, new: bool) {
    let mut s = scene();
    let material = |i: usize| ModelMaterial(ExtractionBench::material(i as u32 % 16));
    for (i, &e) in s.models.iter().enumerate() {
        s.world.insert(e, material(i));
    }
    let mut tiles = std::collections::VecDeque::new();
    let mut looks: Vec<(ponko::render::Mesh, ModelMaterial)> = (0..TILE_MESHES)
        .map(|i| (s.extraction.mesh(i as u32), material(i)))
        .collect();
    let (mut all, mut with_tile) = (Vec::new(), Vec::new());
    let warmup = TILE_EVERY * (TILES + 1);
    for i in 0..warmup + FRAMES * 5 {
        s.fly();
        let tile = i % TILE_EVERY == 0;
        if tile {
            if new {
                for (k, look) in looks.iter_mut().enumerate() {
                    let id = (16 + i / TILE_EVERY * TILE_MESHES + k) as u32;
                    *look = (s.extraction.add_mesh(), ModelMaterial(ExtractionBench::material(id)));
                }
            }
            let models: Vec<Entity> = (0..TILE)
                .map(|k| {
                    let at = place(k * 7 % MODELS) + Vec3::Y * 2.0;
                    let (mesh, material) = looks[k % TILE_MESHES];
                    s.world.spawn((Transform3D::at(at), Model::new(mesh), material))
                })
                .collect();
            tiles.push_back(models);
            if tiles.len() > TILES {
                for e in tiles.pop_front().into_iter().flatten() {
                    s.world.despawn(e);
                }
            }
        }
        let t = Instant::now();
        s.extraction.collect(&mut s.world, &s.camera, &s.lighting);
        let took = t.elapsed();
        if i >= warmup {
            all.push(took);
            if tile {
                with_tile.push(took);
            }
        }
        s.frame += 1;
    }
    b.report(report::Record::new(name, report::Kind::Steady, warmup, &mut all));
    let ms = |times: &[Duration], q: f64| times[((times.len() - 1) as f64 * q).round() as usize].as_secs_f64() * 1e3;
    with_tile.sort_unstable();
    all.sort_unstable();
    println!(
        "    every frame: p50 {:.2}, p99 {:.2}, worst {:.2} ms; frames with a tile: p50 {:.2}, worst {:.2} ms",
        ms(&all, 0.5),
        ms(&all, 0.99),
        ms(&all, 1.0),
        ms(&with_tile, 0.5),
        ms(&with_tile, 1.0),
    );
}
