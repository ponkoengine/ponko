//! A field of 4,900 detailed rocks drawn with levels of detail made by
//! simplifying the rock's mesh: `cargo run --example mesh_levels --features
//! mesh-simplify`. Escape quits.
//!
//! The rock (about 20,000 triangles) is simplified at start-up into three
//! cheaper copies, each about a quarter of the one before;
//! `MeshLevels::lod_group` picks the distance each takes over from how far
//! its surface moved and the rock's size, and the whole field is one
//! instance batch of those levels. `PONKO_MESH_LEVELS=off` draws the full
//! rock everywhere instead, to compare: run either with
//! `PONKO_BENCH=600` (and `--release`) for frame times and triangle counts.
//! A game that ships its models cooked gets the same levels from
//! `ponko cook`'s `"lods"` setting and `Graphics::load_mesh_levels`,
//! without simplifying at start-up.
use ponko::prelude::*;
use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData, MeshLevel, MeshLevels, SimplifyOptions};

/// Rocks along each side of the field.
const SIDE: usize = 70;
/// Metres between neighbours.
const SPACING: f32 = 8.0;

/// A lumpy rock about 3 m across: a sphere of `segments` around, its
/// radius changing with direction.
fn rock(segments: u32) -> MeshData {
    let mut mesh = MeshData::sphere(1.0, segments);
    for p in &mut mesh.positions {
        let d = p.normalize();
        let lumps = (4.0 * d.x).sin() * (3.0 * d.y).cos() + 0.5 * (7.0 * d.z).sin() * (5.0 * d.x).cos();
        // Snapped to a tenth of a millimetre, so corners split along the
        // texture seam are at exactly one place and simplify as one.
        *p = (d * vec3(1.5, 1.0, 1.3) * (1.0 + 0.2 * lumps) * 1e4).round() / 1e4;
    }
    mesh.normals.clear(); // worked out from the lumpy shape
    mesh
}

fn quit_on_escape(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
}

fn main() {
    Game::new("Mesh levels", 1280, 720)
        .setup(|ctx| {
            ctx.scene3d.camera.position = vec3(0.0, 12.0, 20.0);
            ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -150.0));
            ctx.scene3d.camera.far = 1_000.0;
            let meadow = Color::hex(0x8A9A66);
            ctx.scene3d.sky.land_color = meadow; // goes on to the horizon
            let ground = ctx.gfx.shape(MeshData::plane(1_600.0), meadow);
            ctx.world
                .spawn((ponko::d3::Transform::at(vec3(0.0, -0.4, 0.0)), ground));
            let stone = ctx.gfx.create_material(
                MaterialDesc::default()
                    .with_color(Color::rgb(0.55, 0.52, 0.48))
                    .with_roughness(0.9),
            );
            let full = rock(140);
            let size = full.extent();
            let mut levels = vec![MeshLevel::new(ctx.gfx.create_mesh(&full, stone), 0.0)];
            if std::env::var("PONKO_MESH_LEVELS").as_deref() != Ok("off") {
                for ratio in [0.25, 0.0625, 0.015] {
                    let options = SimplifyOptions::default().with_ratio(ratio).with_max_error(0.1);
                    let cheaper = full.simplified(&options).expect("a valid mesh");
                    println!(
                        "level {}: {} triangles, surface moved up to {:.1} cm",
                        levels.len(),
                        cheaper.data.triangles().len(),
                        cheaper.error * 100.0
                    );
                    levels.push(MeshLevel::new(ctx.gfx.create_mesh(&cheaper.data, stone), cheaper.error));
                }
            }
            println!("level 0: {} triangles", full.triangles().len());
            let group = MeshLevels::new(size, levels).lod_group();
            let bands = group
                .instance_levels(1.0, ctx.scene3d.camera.fov_y, &ctx.scene3d.lod)
                .expect("levels from one mesh always make a batch");
            for (i, band) in bands.iter().enumerate().filter(|(_, b)| b.camera) {
                println!(
                    "level {i} from {:.0} m to {:.0} m",
                    band.min_distance, band.max_distance
                );
            }
            let transforms: Vec<Mat4> = (0..SIDE * SIDE)
                .map(|i| {
                    let (x, z) = ((i % SIDE) as f32, (i / SIDE) as f32);
                    let at = vec3((x - SIDE as f32 / 2.0) * SPACING, 0.0, -z * SPACING);
                    Mat4::from_rotation_translation(Quat::from_rotation_y(i as f32 * 2.4), at)
                })
                .collect();
            ctx.gfx
                .create_instance_batch_levels(&bands, &transforms, &[], InstanceBatchOptions::default());
        })
        .system(quit_on_escape)
        .run();
}
