//! The terrain height map, through a game's own frame with the offscreen
//! renderer (they skip without a GPU, and where the device or the forced
//! tier has no sampled texture slot left for the map): custom materials read
//! `terrain_height` in the fragment and the vertex stage, a layer placed by
//! the vertex stage stands on the drawn terrain across it and after an edit,
//! a region write uploads that region only, heights outside the map read the
//! height outside, and a device with 16 sampled textures per stage (WebGL2, a
//! browser's WebGPU) reads it in a material slot.
//!
//! Tolerances, stated once: the layer's silhouette is compared with the
//! terrain's, column by column, in pixels of a 320 x 200 frame at about
//! 75 m, where a pixel is 0.4 m: [`SILHOUETTE_TOLERANCE`] (measured: 0 px). The fragment test
//! classifies the ground at the height [`LEVEL`] and checks every pixel
//! whose true ground is more than [`LEVEL_TOLERANCE`] metres from it.
use super::render_test_support::{offscreen_ctx, offscreen_ctx_with_slots};
use super::traffic;
use crate::ctx::Ctx;
use crate::prelude::*;
use crate::render::{Material, MaterialDesc, MeshData, Model};
use crate::terrain::{Heightfield, TerrainHeightMapDesc};

/// Tile heights along a side, a tile's width in metres, and so how far apart
/// the heights are: 1 m.
const N: usize = 65;
const SIZE: f32 = 64.0;
/// The slots the terrain height map takes on a device: see
/// `GpuLimits::terrain_height_slots` (20 where the device has all of them).
const SLOTS: u32 = 20;
/// How many pixels a layer's silhouette may be off the terrain's, in a column.
const SILHOUETTE_TOLERANCE: i32 = 1;
/// The height the fragment test classifies at, and how close to it the
/// classification may differ from the CPU's.
const LEVEL: f32 = 10.0;
const LEVEL_TOLERANCE: f32 = 0.15;
/// The tile's corner in the world: not at the origin, so a mix-up of the map's
/// corner and the tile's shows.
const CORNER: Vec2 = Vec2::new(-20.0, 8.0);

/// Hills 0 to 20 m high.
fn hills() -> Vec<f32> {
    (0..N * N)
        .map(|i| {
            let (x, z) = ((i % N) as f32, (i / N) as f32);
            10.0 + 10.0 * (x * 0.2).sin() * (z * 0.16).cos()
        })
        .collect()
}

/// A 192 x 192 m map, 1 m apart, with the tile in its middle.
fn desc() -> TerrainHeightMapDesc {
    TerrainHeightMapDesc::new(CORNER - Vec2::splat(64.0), Vec2::splat(192.0), [193, 193])
}

fn plain(ctx: &mut Ctx) {
    // One sample, asked for: a device that can't multisample smooths the
    // edges of a frame asking for more, and these tests look at single pixels.
    ctx.scene3d.post.msaa = 1;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.scene3d.sky.fog_end = 1.0e6;
    ctx.scene3d.sky.fog_start = 1.0e6;
    ctx.gfx.clear_color = Color::BLACK;
}

fn unlit(color: Color) -> MaterialDesc {
    let mut desc = MaterialDesc::color(color);
    desc.unlit = true;
    desc
}

/// The frame's pixels.
fn frame(ctx: &mut Ctx, name: &str) -> image::RgbaImage {
    let path = std::env::temp_dir().join(format!(
        "ponko-terrain-height-{name}-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    if let Some(dir) = std::env::var_os("TERRAIN_HEIGHT_KEEP") {
        let _ = std::fs::copy(&path, std::path::Path::new(&dir).join(format!("{name}.png")));
    }
    let _ = std::fs::remove_file(&path);
    shot
}

/// A layer whose vertex stage stands each vertex on the ground.
const STANDS: &str = "fn vertex(v: Vertex) -> Vertex {
    var o = v;
    o.position.y = ponko_terrain_height(v.position.xz);
    return o;
}";

/// A flat sheet at the level, coloured by whether the ground under it is
/// above `LEVEL`: red above, blue not.
const ABOVE: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    o.albedo = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), ponko_terrain_height(s.world.xz) > 10.0);
    return o;
}";

/// A tile, as a game spawns one; its levels all the finest, so what's drawn is the grid.
fn spawn_tile(ctx: &mut Ctx, heights: &[f32], material: Material) -> (Entity, crate::terrain::TerrainTile) {
    let tile = ctx
        .gfx
        .create_terrain_tile(heights, SIZE, material)
        .with_lod_distance(1.0e6);
    let entity = ctx
        .world
        .spawn((crate::d3::Transform::at(vec3(CORNER.x, 0.0, CORNER.y)), tile));
    (entity, tile)
}

/// A flat grid of vertices over a tile's footprint, which `STANDS` moves up.
fn spawn_layer(ctx: &mut Ctx, shader_source: &str, color: Color) -> Entity {
    let shader = ctx.gfx.create_shader("layer", shader_source);
    let mut desc = unlit(color);
    desc.shader = Some(shader);
    let material = ctx.gfx.create_material(desc);
    let mesh = ctx
        .gfx
        .create_mesh(&MeshData::heightfield(&vec![0.0; N * N], SIZE, 1), material);
    ctx.world.spawn((
        crate::d3::Transform::at(vec3(CORNER.x, 0.0, CORNER.y)),
        Model::new(mesh),
    ))
}

const FRAME: (u32, u32) = (320, 200);

fn side_camera(ctx: &mut Ctx) {
    let mut camera = ctx.scene3d.camera;
    camera.position = vec3(CORNER.x + 32.0, 34.0, CORNER.y - 46.0);
    camera.look_at(vec3(CORNER.x + 32.0, 8.0, CORNER.y + 32.0));
    camera.far = 400.0;
    ctx.scene3d.camera = camera;
}

/// For each column, the row of the topmost lit pixel (`None`: black).
fn silhouette(shot: &image::RgbaImage) -> Vec<Option<u32>> {
    (0..shot.width())
        .map(|x| (0..shot.height()).find(|&y| shot.get_pixel(x, y).0[..3].iter().any(|&c| c > 100)))
        .collect()
}

/// How many columns at each end of a silhouette are left out of a
/// comparison: a tile's skirt (the short wall that hides cracks between
/// tiles) rises past the ground there, seen edge-on from the side.
const SKIRT_COLUMNS: usize = 14;

/// The biggest difference in rows between two silhouettes over the columns
/// both cover (but the skirt's), and how many columns that is.
fn compare(a: &[Option<u32>], b: &[Option<u32>]) -> (i32, usize) {
    let both: Vec<usize> = (0..a.len().min(b.len()))
        .filter(|&x| a[x].is_some() && b[x].is_some())
        .collect();
    let kept = both
        .get(SKIRT_COLUMNS..both.len().saturating_sub(SKIRT_COLUMNS))
        .unwrap_or(&[]);
    let worst = kept
        .iter()
        .map(|&x| (a[x].unwrap_or(0) as i32 - b[x].unwrap_or(0) as i32).abs())
        .max()
        .unwrap_or(0);
    (worst, kept.len())
}

/// The device a test runs on.
#[derive(Clone, Copy, PartialEq)]
enum Slots {
    /// As many sampled textures per stage as the adapter has (up to 24):
    /// the map has its slot in the frame group where the adapter has 20.
    Frame,
    /// The default limits: 16 per stage, as WebGL2 and a browser's WebGPU
    /// have, so material shaders read the map in `custom_array0`'s slot.
    Sixteen,
}

/// A game with the map made, the tile of `heights` written into it, and the
/// scene lit plainly; `None` where the test skips.
fn with_map(size: (u32, u32), heights: &[f32]) -> Option<Ctx> {
    with_map_on(size, heights, Slots::Frame)
}

/// [`with_map`] on the device `slots` names.
fn with_map_on(size: (u32, u32), heights: &[f32], slots: Slots) -> Option<Ctx> {
    let mut ctx = match slots {
        Slots::Frame => offscreen_ctx_with_slots(size, SLOTS)?,
        Slots::Sixteen => sixteen(offscreen_ctx(size)?)?,
    };
    plain(&mut ctx);
    ctx.gfx
        .create_terrain_height_map(&desc())
        .expect("a map on this device");
    ctx.gfx
        .write_terrain_heights(&Heightfield::new(heights, SIZE), CORNER)
        .unwrap();
    Some(ctx)
}

/// `ctx` where its device has exactly 16 sampled textures per stage (the
/// default limits ask for 16; a forced tier could ask for fewer).
fn sixteen(ctx: Ctx) -> Option<Ctx> {
    let have = ctx.gfx.gpu_capabilities()?.limits.max_sampled_textures_per_shader_stage;
    if have != 16 {
        super::render_test_support::skip(format_args!(
            "needs 16 sampled textures per stage; this device has {have}"
        ));
        return None;
    }
    Some(ctx)
}

#[test]
fn a_layer_placed_in_the_vertex_stage_stands_on_the_terrain_across_it() {
    stands_on_the_terrain(Slots::Frame);
}

/// WebGL2's and a browser's WebGPU's 16 sampled textures per stage: the
/// vertex stage reads the map in `custom_array0`'s slot.
#[test]
fn with_16_slots_a_layer_placed_in_the_vertex_stage_stands_on_the_terrain() {
    stands_on_the_terrain(Slots::Sixteen);
}

fn stands_on_the_terrain(slots: Slots) {
    let heights = hills();
    let Some(mut ctx) = with_map_on(FRAME, &heights, slots) else {
        return;
    };
    side_camera(&mut ctx);
    let ground = ctx.gfx.create_material(unlit(Color::hex(0x20FF20)));
    let (tile, _) = spawn_tile(&mut ctx, &heights, ground);
    ctx.render_frame();
    let terrain = silhouette(&frame(&mut ctx, "tile"));
    ctx.world.despawn(tile);

    let layer = spawn_layer(&mut ctx, STANDS, Color::hex(0xFF2020));
    let stands = silhouette(&frame(&mut ctx, "layer"));
    let (worst, columns) = compare(&terrain, &stands);
    eprintln!("terrain height map: layer vs terrain silhouette: worst {worst} px over {columns} columns");
    assert!(columns > 150, "both cover most of the frame: {columns}");
    assert!(
        worst <= SILHOUETTE_TOLERANCE,
        "the layer is {worst} px off the terrain (tolerance {SILHOUETTE_TOLERANCE})"
    );

    // The control: the same layer once the map is gone reads no ground, so it
    // lies flat, nowhere near the hills.
    ctx.gfx.free_terrain_height_map();
    let flat = silhouette(&frame(&mut ctx, "flat"));
    let (flat_worst, _) = compare(&terrain, &flat);
    eprintln!("terrain height map: control (no map): worst {flat_worst} px");
    assert!(
        flat_worst > 5 * SILHOUETTE_TOLERANCE,
        "the control must differ from the terrain by far more than the tolerance: {flat_worst} px"
    );
    ctx.world.despawn(layer);
}

#[test]
fn a_layer_follows_an_edit_written_to_the_map_and_only_that_part_is_uploaded() {
    let mut heights = hills();
    let Some(mut ctx) = with_map(FRAME, &heights) else {
        return;
    };
    side_camera(&mut ctx);
    let layer = spawn_layer(&mut ctx, STANDS, Color::hex(0xFF2020));
    ctx.render_frame();
    let before = silhouette(&frame(&mut ctx, "before"));
    ctx.world.despawn(layer);

    // A brush pushes the ground up 12 m in a 9 x 9 block of heights
    // (x 40..48, z 24..32 from the tile's corner).
    for z in 24..=32 {
        for x in 40..=48 {
            heights[z * N + x] += 12.0;
        }
    }
    let edited = Heightfield::new(&heights, SIZE);
    let ground = ctx.gfx.create_material(unlit(Color::hex(0x20FF20)));
    let (tile, _) = spawn_tile(&mut ctx, &heights, ground);
    ctx.render_frame();
    let wanted = silhouette(&frame(&mut ctx, "edited tile"));
    ctx.world.despawn(tile);
    let (changed, _) = compare(&before, &wanted);
    assert!(changed > 5 * SILHOUETTE_TOLERANCE, "the edit must show: {changed} px");

    // The control: the map not yet written, the layer shows the old ground.
    let layer = spawn_layer(&mut ctx, STANDS, Color::hex(0xFF2020));
    let stale = silhouette(&frame(&mut ctx, "stale"));
    let (stale_worst, _) = compare(&wanted, &stale);
    assert!(
        stale_worst > 5 * SILHOUETTE_TOLERANCE,
        "without the write the layer must not follow the edit: {stale_worst} px"
    );

    // Written: the texels of the block, one more on each side (the triangles
    // beside the block are changed too), and no others.
    traffic::take();
    let (min, max) = (CORNER + vec2(39.0, 23.0), CORNER + vec2(49.0, 33.0));
    let texels = ctx.gfx.write_terrain_heights_in(&edited, CORNER, min, max).unwrap();
    let uploaded = traffic::take();
    assert_eq!(texels, 11 * 11);
    assert_eq!(
        uploaded.textures,
        4 * 11 * 11,
        "484 bytes of texels, not the 148 KiB of the map: {uploaded:?}"
    );
    let followed = silhouette(&frame(&mut ctx, "followed"));
    let (worst, columns) = compare(&wanted, &followed);
    eprintln!("terrain height map: after an edit, layer vs edited terrain: worst {worst} px over {columns} columns");
    assert!(
        worst <= SILHOUETTE_TOLERANCE,
        "after the edit the layer is {worst} px off the terrain"
    );
    ctx.world.despawn(layer);
}

/// A sheet of `ABOVE` over the map, seen from straight above: where is it red
/// and where blue, against what the CPU says the ground is.
fn classify(ctx: &mut Ctx, ground: &Heightfield, name: &str) -> (usize, usize, usize) {
    let mut camera = ctx.scene3d.camera;
    camera.position = vec3(CORNER.x + 32.0, 150.0, CORNER.y + 32.0 - 1.0);
    camera.look_at(vec3(CORNER.x + 32.0, 0.0, CORNER.y + 32.0));
    camera.far = 400.0;
    ctx.scene3d.camera = camera;
    let shot = frame(ctx, name);
    let (mut red, mut blue, mut wrong) = (0, 0, 0);
    for y in 0..shot.height() {
        for x in 0..shot.width() {
            let [r, g, b, _] = shot.get_pixel(x, y).0;
            let seen_red = r > 150 && b < 100 && g < 100;
            let seen_blue = b > 150 && r < 100 && g < 100;
            let Some(at) = ctx
                .scene3d
                .camera
                .screen_to_ground(vec2(x as f32 + 0.5, y as f32 + 0.5), 0.0)
            else {
                continue;
            };
            let local = Vec2::new(at.x, at.z) - CORNER;
            // Not on the sheet's edge, where a pixel is part black.
            if local.x < 2.0 || local.y < 2.0 || local.x > SIZE - 2.0 || local.y > SIZE - 2.0 {
                continue;
            }
            let truth = ground.height_at(local.x, local.y).unwrap_or(f32::NAN);
            if truth.is_nan() || (truth - LEVEL).abs() < LEVEL_TOLERANCE {
                continue;
            }
            let above = truth > LEVEL;
            red += usize::from(seen_red);
            blue += usize::from(seen_blue);
            wrong += usize::from((above && !seen_red) || (!above && !seen_blue));
        }
    }
    (red, blue, wrong)
}

#[test]
fn the_fragment_stage_reads_the_same_ground() {
    fragment_reads_the_ground(Slots::Frame);
}

#[test]
fn with_16_slots_the_fragment_stage_reads_the_same_ground() {
    fragment_reads_the_ground(Slots::Sixteen);
}

fn fragment_reads_the_ground(slots: Slots) {
    let heights = hills();
    let Some(mut ctx) = with_map_on((160, 160), &heights, slots) else {
        return;
    };
    let ground = Heightfield::new(&heights, SIZE);
    let sheet = spawn_layer(&mut ctx, ABOVE, Color::WHITE);
    // The sheet is the tile's footprint, flat at 0.
    ctx.render_frame();
    let (red, blue, wrong) = classify(&mut ctx, &ground, "above");
    eprintln!("terrain height map: fragment stage: {red} red, {blue} blue, {wrong} wrong");
    assert!(
        red > 1000 && blue > 1000,
        "both sides of the level show: {red} red, {blue} blue"
    );
    assert_eq!(
        wrong, 0,
        "every pixel more than {LEVEL_TOLERANCE} m from the level agrees with the CPU"
    );

    // The control: with no map every height reads 0, below the level.
    ctx.gfx.free_terrain_height_map();
    let (red, _, wrong) = classify(&mut ctx, &ground, "no map");
    assert_eq!(red, 0, "nothing is above the level without a map");
    assert!(wrong > 1000, "the control must disagree with the CPU: {wrong}");
    ctx.world.despawn(sheet);
}

/// Where the camera's ray through the pixel `at` meets the ground `ground`
/// (a tile at `CORNER`): marched in quarter-metre steps from the camera.
fn ground_under(camera: &crate::three::Camera3D, ground: &Heightfield, at: Vec2) -> Option<(Vec2, f32)> {
    let (origin, direction) = camera.screen_ray(at);
    let mut t = 0.0;
    while t < 400.0 {
        let p = origin + direction * t;
        let local = Vec2::new(p.x, p.z) - CORNER;
        if let Some(h) = ground.height_at(local.x, local.y)
            && p.y <= h
        {
            return Some((local, h));
        }
        t += 0.25;
    }
    None
}

/// The cookbook's ground layer (`assets/shaders/ground_layer.wgsl`, as shipped)
/// over the hills: drawn only where the ground is below the water line.
/// Seen from above it is red where the ground is below `LEVEL` and the
/// tile's green where it is above: checked pixel by pixel against the CPU's
/// ground at the point each pixel looks at.
fn puddles(ctx: &mut Ctx) -> Entity {
    let shader = ctx
        .gfx
        .create_shader("ground layer", include_str!("../../assets/shaders/ground_layer.wgsl"));
    let mut desc = unlit(Color::hex(0xFF2020)).with_blend(crate::render::Blend::Transparent);
    desc.shader = Some(shader);
    desc.custom[0] = vec4(0.05, LEVEL, 0.3, 0.0);
    let material = ctx.gfx.create_material(desc);
    let mesh = ctx
        .gfx
        .create_mesh(&MeshData::heightfield(&vec![0.0; N * N], SIZE, 1), material);
    ctx.gfx
        .set_mesh_gpu_bounds(mesh, vec3(SIZE * 0.5, 0.0, SIZE * 0.5), SIZE);
    ctx.world.spawn((
        crate::d3::Transform::at(vec3(CORNER.x, 0.0, CORNER.y)),
        Model::new(mesh),
    ))
}

/// How many pixels look at ground clearly below the water line and show the
/// layer, and how many disagree with the CPU (either way).
fn puddles_seen(ctx: &mut Ctx, ground: &Heightfield, name: &str) -> (usize, usize, usize) {
    let mut camera = ctx.scene3d.camera;
    camera.position = vec3(CORNER.x + 32.0, 100.0, CORNER.y + 32.0 - 1.0);
    camera.look_at(vec3(CORNER.x + 32.0, 0.0, CORNER.y + 32.0));
    camera.far = 400.0;
    ctx.scene3d.camera = camera;
    let shot = frame(ctx, name);
    let (mut shown, mut checked, mut wrong) = (0, 0, 0);
    for y in (0..shot.height()).step_by(2) {
        for x in (0..shot.width()).step_by(2) {
            let Some((local, truth)) = ground_under(&camera, ground, vec2(x as f32 + 0.5, y as f32 + 0.5)) else {
                continue;
            };
            // Clear of the tile's edge and of the water line's fade, and of the
            // layer's own height above the ground.
            if local.x < 3.0 || local.y < 3.0 || local.x > SIZE - 3.0 || local.y > SIZE - 3.0 {
                continue;
            }
            if truth > LEVEL - 0.1 && truth < LEVEL + 0.5 || truth < LEVEL && truth > LEVEL - 0.35 {
                continue;
            }
            let [r, g, _, _] = shot.get_pixel(x, y).0;
            let layer = r > 150 && g < 100;
            let tile = g > 150 && r < 100;
            checked += 1;
            if truth < LEVEL {
                shown += usize::from(layer);
                wrong += usize::from(!layer);
            } else {
                wrong += usize::from(!tile);
            }
        }
    }
    (shown, checked, wrong)
}

#[test]
fn the_cookbook_ground_layer_lies_on_the_terrain_and_shows_below_the_water_line() {
    ground_layer(Slots::Frame);
}

/// The cookbook's layer as a browser draws it: a see-through material that
/// reads the map in both stages, with 16 sampled textures per stage.
#[test]
fn with_16_slots_the_cookbook_ground_layer_lies_on_the_terrain() {
    ground_layer(Slots::Sixteen);
}

fn ground_layer(slots: Slots) {
    let heights = hills();
    let Some(mut ctx) = with_map_on((200, 200), &heights, slots) else {
        return;
    };
    let ground = Heightfield::new(&heights, SIZE);
    let paint = ctx.gfx.create_material(unlit(Color::hex(0x20FF20)));
    spawn_tile(&mut ctx, &heights, paint);
    let layer = puddles(&mut ctx);
    ctx.render_frame();
    let (shown, checked, wrong) = puddles_seen(&mut ctx, &ground, "puddles");
    eprintln!("terrain height map: ground layer: {shown} puddle pixels, {checked} checked, {wrong} wrong");
    assert!(
        shown > 800 && checked > 2000,
        "dips and hilltops both show: {shown}, {checked}"
    );
    assert!(
        wrong * 500 <= checked,
        "{wrong} of {checked} pixels disagree with the CPU about where the layer shows (tolerance: 0.2%, for the \
         ray march's quarter-metre steps at a slope)"
    );

    // The control: with no map the layer reads the ground at 0 everywhere, so
    // it floats 5 cm above the plane: buried under the hills, not on them.
    ctx.gfx.free_terrain_height_map();
    let (control_shown, _, control_wrong) = puddles_seen(&mut ctx, &ground, "puddles no map");
    eprintln!("terrain height map: ground layer control: {control_shown} shown, {control_wrong} wrong");
    assert!(
        control_wrong > 800,
        "the control must disagree with the CPU's ground: {control_wrong}"
    );
    ctx.world.despawn(layer);
}

/// A shader that opts into the extra material images and reads the map:
/// green where the ground at the origin is 5 m and the extra image is white
/// (an empty slot reads white), else red.
const WITH_IMAGES: &str = "// ponko: material inputs + textures
fn surface(s: Surface) -> Surface {
    var o = s;
    let white = textureLoad(custom_texture2, vec2<i32>(0), 0).r > 0.9;
    o.albedo = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), white && abs(ponko_terrain_height(vec2<f32>(0.0)) - 5.0) < 0.01);
    o.unlit = true;
    return o;
}";

/// A game on a device limited to `slots` sampled textures per stage; `None`
/// (a skip) where the adapter has fewer.
fn game_with_exactly(slots: u32) -> Option<Ctx> {
    let gpu = super::render_test_support::gpu_with(|adapter| {
        if adapter.limits().max_sampled_textures_per_shader_stage < slots {
            return Err(format!(
                "this adapter has fewer than {slots} sampled textures per stage"
            ));
        }
        Ok(wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_sampled_textures_per_shader_stage: slots,
                ..wgpu::Limits::default()
            },
            ..Default::default()
        })
    })?;
    if gpu.device.limits().max_sampled_textures_per_shader_stage < slots {
        super::render_test_support::skip(format!(
            "this GPU tier has fewer than {slots} sampled textures per stage"
        ));
        return None;
    }
    let mut ctx = Ctx::new(1.0 / 60.0, vec2(64.0, 64.0));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, (64, 64)));
    plain(&mut ctx);
    ctx.scene3d.post.tonemap = crate::render::Tonemap::None;
    ctx.scene3d.post.bloom = 0.0;
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 5.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    Some(ctx)
}

fn center(ctx: &mut Ctx, name: &str) -> [u8; 3] {
    let shot = frame(ctx, name);
    let [r, g, b, _] = shot.get_pixel(32, 32).0;
    [r, g, b]
}

#[test]
fn the_normal_just_outside_a_raised_height_map_points_up() {
    let Some(mut ctx) = with_map((64, 64), &hills()) else {
        return;
    };
    let map = TerrainHeightMapDesc::new(Vec2::ZERO, Vec2::ONE, [2, 2]);
    ctx.gfx.create_terrain_height_map(&map).unwrap();
    ctx.gfx
        .write_terrain_heights(&Heightfield::new(&[8.0; 4], 1.0), Vec2::ZERO)
        .unwrap();
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 5.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    ctx.scene3d.post.tonemap = crate::render::Tonemap::None;
    let shader = ctx.gfx.create_shader(
        "outside normal",
        "
        fn surface(s: Surface) -> Surface {
            var o = s;
            o.albedo = vec3<f32>(ponko_terrain_normal(vec2<f32>(-0.25, 0.5)).y, 0.0, 0.0);
            return o;
        }",
    );
    let material = ctx.gfx.create_material(unlit(Color::WHITE).with_shader(shader));
    let ball = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 16), material);
    ctx.world.spawn((crate::d3::Transform::default(), Model::new(ball)));
    let [red, _, _] = center(&mut ctx, "outside normal");
    ctx.gfx.free_terrain_height_map();
    let [up, _, _] = center(&mut ctx, "up normal");
    assert!(up > 230, "the up normal is drawn: {up}");
    assert!(red.abs_diff(up) <= 2, "outside normal: {red}, up: {up}");
}

/// The extra material images (`// ponko: material inputs + textures`) need
/// three more slots than the frame group uses. A device with exactly that
/// many (22 with decals, probes and reflections) has no frame slot left for
/// the map, so a shader that reads the map and the images has the map in
/// `custom_array0`'s slot; one slot more has the frame slot. Both read the
/// map and the images in one pipeline.
#[test]
fn the_extra_material_images_and_the_map_read_together_with_or_without_the_frame_slot() {
    for slots in [22, 23] {
        let Some(mut ctx) = game_with_exactly(slots) else {
            return;
        };
        ctx.gfx
            .create_terrain_height_map(&TerrainHeightMapDesc::new(
                vec2(-8.0, -8.0),
                Vec2::splat(16.0),
                [17, 17],
            ))
            .expect("a map whatever the slots");
        ctx.gfx
            .write_terrain_heights(&Heightfield::new(&[5.0; 4], 16.0), vec2(-8.0, -8.0))
            .unwrap();
        let shader = ctx.gfx.create_shader("images", WITH_IMAGES);
        let material = ctx.gfx.create_material(MaterialDesc::default().with_shader(shader));
        let ball = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 16), material);
        ctx.world.spawn((crate::d3::Transform::default(), Model::new(ball)));
        let [r, g, _] = center(&mut ctx, &format!("images {slots}"));
        assert!(
            g > 170 && r < 30,
            "{slots} slots: the map and the extra image read together: {r} {g}"
        );
        // The control: without the map the ground reads 0, not 5: red, but drawn.
        ctx.gfx.free_terrain_height_map();
        let [r, g, _] = center(&mut ctx, &format!("images {slots} no map"));
        assert!(r > 170 && g < 30, "{slots} slots, no map: {r} {g}");
    }
}

/// Reads the map at the origin (5 m there): green when it does, red when
/// it reads the height outside (0).
const READS_MAP: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    o.albedo = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(ponko_terrain_height(vec2<f32>(0.0)) - 5.0) < 0.01);
    o.unlit = true;
    return o;
}";

/// The same, and its own first texture array, which it keeps.
const READS_MAP_AND_FIRST_ARRAY: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    let white = textureSampleLevel(custom_array0, material_sampler, vec2<f32>(0.5), 0, 0.0).r > 0.9;
    o.albedo = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), white && abs(ponko_terrain_height(vec2<f32>(0.0)) - 5.0) < 0.01);
    o.albedo.b = select(0.0, 1.0, white);
    o.unlit = true;
    return o;
}";

/// With 16 sampled textures per stage (WebGL2, a browser's WebGPU) the map
/// is made, a material shader reads it in place of `custom_array0`, and
/// one that reads `custom_array0` itself keeps that array and reads no map
/// (as every shader did there before), in the same frame. Materials made
/// before the first shader that reads the map, and after, draw.
#[test]
fn with_16_slots_a_material_reads_the_map_unless_it_reads_its_first_array() {
    let Some(mut ctx) = game_with_exactly(16) else { return };
    // A material that exists before any shader reads the map.
    let early = ctx.gfx.create_material(unlit(Color::WHITE));
    ctx.gfx
        .create_terrain_height_map(&TerrainHeightMapDesc::new(
            vec2(-8.0, -8.0),
            Vec2::splat(16.0),
            [17, 17],
        ))
        .expect("a map with 16 slots");
    ctx.gfx
        .write_terrain_heights(&Heightfield::new(&[5.0; 4], 16.0), vec2(-8.0, -8.0))
        .unwrap();
    let keeps = ctx.gfx.create_shader("keeps its array", READS_MAP_AND_FIRST_ARRAY);
    let keeper = ctx.gfx.create_material(MaterialDesc::default().with_shader(keeps));
    let ball = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 16), keeper);
    let entity = ctx.world.spawn((crate::d3::Transform::default(), Model::new(ball)));
    let [r, g, b] = center(&mut ctx, "keeps its array");
    assert!(
        r > 170 && g < 30 && b > 170,
        "custom_array0 reads (white: blue on), the map doesn't (red): {r} {g} {b}"
    );
    ctx.world.despawn(entity);

    let reads = ctx.gfx.create_shader("reads the map", READS_MAP);
    let reader = ctx.gfx.create_material(MaterialDesc::default().with_shader(reads));
    let ball = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 16), reader);
    let entity = ctx.world.spawn((crate::d3::Transform::default(), Model::new(ball)));
    let [r, g, _] = center(&mut ctx, "reads the map");
    assert!(g > 170 && r < 30, "the map reads 5 m in the material slot: {r} {g}");
    ctx.world.despawn(entity);

    // The early material, switched to the reading shader, draws with it.
    ctx.gfx
        .update_material(early, MaterialDesc::default().with_shader(reads));
    let ball = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 16), early);
    let entity = ctx.world.spawn((crate::d3::Transform::default(), Model::new(ball)));
    let [r, g, _] = center(&mut ctx, "early material");
    assert!(
        g > 170 && r < 30,
        "a material made before the shader reads it too: {r} {g}"
    );

    // A new map replaces the old: the materials see the new one (and its
    // height: 9 m now, so red).
    ctx.gfx
        .create_terrain_height_map(&TerrainHeightMapDesc::new(
            vec2(-8.0, -8.0),
            Vec2::splat(16.0),
            [17, 17],
        ))
        .unwrap();
    ctx.gfx
        .write_terrain_heights(&Heightfield::new(&[9.0; 4], 16.0), vec2(-8.0, -8.0))
        .unwrap();
    let [r, g, _] = center(&mut ctx, "new map");
    assert!(r > 170 && g < 30, "the new map's 9 m is read: {r} {g}");
    ctx.world.despawn(entity);
}

/// With 16 sampled textures per stage, a shader reloaded to start reading
/// the map (a game's hot reload) moves its materials to the map's material
/// slot; reloaded back, they draw with their usual group again.
#[test]
fn with_16_slots_a_shader_reloaded_to_read_the_map_reads_it() {
    let Some(mut ctx) = game_with_exactly(16) else { return };
    ctx.gfx
        .create_terrain_height_map(&TerrainHeightMapDesc::new(
            vec2(-8.0, -8.0),
            Vec2::splat(16.0),
            [17, 17],
        ))
        .unwrap();
    ctx.gfx
        .write_terrain_heights(&Heightfield::new(&[5.0; 4], 16.0), vec2(-8.0, -8.0))
        .unwrap();
    const BLUE: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    o.albedo = vec3<f32>(0.0, 0.0, 1.0);
    o.unlit = true;
    return o;
}";
    let shader = ctx.gfx.create_shader("reloaded", BLUE);
    let material = ctx.gfx.create_material(MaterialDesc::default().with_shader(shader));
    let ball = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 16), material);
    ctx.world.spawn((crate::d3::Transform::default(), Model::new(ball)));
    let [r, g, b] = center(&mut ctx, "before the reload");
    assert!(b > 170 && r < 30 && g < 30, "blue first: {r} {g} {b}");
    ctx.gfx.reload_shader(shader.id, "reloaded", READS_MAP).unwrap();
    let [r, g, _] = center(&mut ctx, "reloaded to read the map");
    assert!(g > 170 && r < 30, "the reloaded shader reads the map: {r} {g}");
    ctx.gfx.reload_shader(shader.id, "reloaded", BLUE).unwrap();
    let [r, g, b] = center(&mut ctx, "reloaded back");
    assert!(b > 170 && r < 30 && g < 30, "back to blue: {r} {g} {b}");
}

/// Compute passes and sky shaders have no frame binding for the map, so the
/// helpers they call read nothing (as on a device without the slot) instead
/// of failing the pipeline; a screen effect has the frame group and reads it.
/// (With the fallback removed, the compute pass was rejected: "binding 11 is
/// not available in the pipeline layout".)
#[test]
fn effects_compute_passes_and_sky_shaders_may_call_the_helpers_and_read_nothing() {
    let Some(mut ctx) = with_map((64, 64), &hills()) else {
        return;
    };
    assert!(
        ctx.gfx.terrain_height_map().is_some(),
        "the map is made: the slot is there"
    );
    let effect =
        "fn effect(p: Pixel) -> vec3<f32> { return p.color + vec3<f32>(ponko_terrain_height(vec2<f32>(0.0))); }";
    ctx.gfx.try_create_effect("height effect", effect).expect("an effect");
    let compute = "fn compute(c: Cell) -> vec4<f32> { return vec4<f32>(ponko_terrain_height(vec2<f32>(0.0))); }";
    ctx.gfx
        .try_create_compute("height compute", compute)
        .expect("a compute pass");
    let sky = "fn sky(dir: vec3<f32>) -> vec3<f32> { return vec3<f32>(ponko_terrain_height(dir.xz), 0.0, 0.0); }";
    ctx.gfx.try_create_sky_shader("height sky", sky).expect("a sky shader");
}

#[test]
fn heights_outside_the_map_read_the_height_outside() {
    // A map over a quarter of the sheet; outside it reads 12 m (above the level).
    let heights = hills();
    let Some(mut ctx) = offscreen_ctx_with_slots((160, 160), SLOTS) else {
        return;
    };
    plain(&mut ctx);
    let map = TerrainHeightMapDesc::new(CORNER, Vec2::splat(SIZE / 2.0), [33, 33]).with_outside(12.0);
    ctx.gfx.create_terrain_height_map(&map).unwrap();
    // Written: the tile's near quarter; the rest of the map and all outside it is unwritten.
    let ground = Heightfield::new(&heights, SIZE);
    ctx.gfx.write_terrain_heights(&ground, CORNER).unwrap();
    let sheet = spawn_layer(&mut ctx, ABOVE, Color::WHITE);
    ctx.render_frame();
    let mut camera = ctx.scene3d.camera;
    camera.position = vec3(CORNER.x + 32.0, 150.0, CORNER.y + 31.0);
    camera.look_at(vec3(CORNER.x + 32.0, 0.0, CORNER.y + 32.0));
    ctx.scene3d.camera = camera;
    let shot = frame(&mut ctx, "outside");
    let mut outside_red = 0;
    let mut outside = 0;
    for y in 0..shot.height() {
        for x in 0..shot.width() {
            let Some(at) = camera.screen_to_ground(vec2(x as f32 + 0.5, y as f32 + 0.5), 0.0) else {
                continue;
            };
            let local = Vec2::new(at.x, at.z) - CORNER;
            // Inside the sheet, beyond the map's far edges (and a texel's worth of margin).
            if (2.0..SIZE - 2.0).contains(&local.x)
                && (2.0..SIZE - 2.0).contains(&local.y)
                && (local.x > SIZE / 2.0 + 1.0 || local.y > SIZE / 2.0 + 1.0)
            {
                outside += 1;
                let [r, g, b, _] = shot.get_pixel(x, y).0;
                outside_red += usize::from(r > 150 && b < 100 && g < 100);
            }
        }
    }
    assert!(outside > 1500, "most of the sheet is beyond the map: {outside}");
    assert_eq!(
        outside_red, outside,
        "beyond the map every height is the 12 m outside, above the level"
    );

    // The control: with the height outside at 0, the same pixels are blue.
    let map = map.with_outside(0.0);
    ctx.gfx.create_terrain_height_map(&map).unwrap();
    let shot = frame(&mut ctx, "outside zero");
    let red = shot
        .pixels()
        .filter(|p| p.0[0] > 150 && p.0[1] < 100 && p.0[2] < 100)
        .count();
    assert_eq!(
        red, 0,
        "with outside 0, and nothing written, no height is above the level"
    );
    ctx.world.despawn(sheet);
}

#[test]
fn a_game_that_never_asks_has_no_map_and_uploads_no_heights() {
    let Some(mut ctx) = offscreen_ctx_with_slots((64, 64), SLOTS) else {
        return;
    };
    plain(&mut ctx);
    let ground = ctx.gfx.create_material(unlit(Color::hex(0x20FF20)));
    spawn_tile(&mut ctx, &hills(), ground);
    ctx.render_frame();
    traffic::take();
    ctx.render_frame();
    let still = traffic::take();
    assert!(ctx.gfx.terrain_height_map().is_none());
    assert_eq!(still.textures, 0, "a settled frame uploads no texels: {still:?}");
    assert!(
        !listed(&ctx).iter().any(|a| a.label == "terrain height map"),
        "no image is allocated for a map nobody made"
    );
}

/// Every allocation the renderer counts.
fn listed(ctx: &Ctx) -> Vec<super::memory::GpuAllocation> {
    ctx.gfx.renderer.as_ref().expect("a renderer").gpu_memory_listed(true).1
}

#[test]
fn the_map_is_counted_in_the_gpu_memory_report_once_made() {
    let heights = hills();
    let Some(ctx) = with_map((64, 64), &heights) else {
        return;
    };
    let map = listed(&ctx).into_iter().find(|a| a.label == "terrain height map");
    let map = map.expect("the image is listed");
    assert_eq!(map.bytes, desc().bytes(), "193 x 193 texels of 4 bytes");
}

/// A floor that shows how much sun reaches it (1 lit, 0 in shadow), unlit.
const SUN_MASK: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    o.unlit = true;
    o.albedo = vec3<f32>(0.0);
    o.emissive = vec3<f32>(sunlight(s.world, s.normal));
    return o;
}";

/// A block under the floor that its vertex stage lifts by the ground's
/// height where the model is.
const LIFTED: &str = "fn vertex(v: Vertex) -> Vertex {
    var o = v;
    o.position.y += ponko_terrain_height(v.origin.xz);
    return o;
}";

#[test]
fn geometry_the_vertex_stage_lifts_casts_its_shadow_where_it_is_drawn() {
    let Some(mut ctx) = offscreen_ctx_with_slots((128, 128), SLOTS) else {
        return;
    };
    plain(&mut ctx);
    let lighting = &mut ctx.scene3d.lighting;
    lighting.sun_direction = vec3(1.0, -1.0, 0.0);
    lighting.shadows = true;
    // 6 m of ground under a 16 m square around the origin.
    let map = TerrainHeightMapDesc::new(vec2(-8.0, -8.0), Vec2::splat(16.0), [17, 17]);
    ctx.gfx.create_terrain_height_map(&map).unwrap();
    let hill = Heightfield::new(&[6.0; 17 * 17], 16.0);
    ctx.gfx.write_terrain_heights(&hill, vec2(-8.0, -8.0)).unwrap();

    let mask = ctx.gfx.create_shader("sun mask", SUN_MASK);
    let mut desc = MaterialDesc::color(Color::WHITE);
    desc.shader = Some(mask);
    let floor_material = ctx.gfx.create_material(desc);
    let floor = ctx.gfx.create_mesh(&MeshData::plane(60.0), floor_material);
    ctx.world
        .spawn((crate::d3::Transform::at(Vec3::ZERO), Model::new(floor)));
    let lift = ctx.gfx.create_shader("lifted", LIFTED);
    let mut desc = MaterialDesc::color(Color::WHITE);
    desc.shader = Some(lift);
    let block_material = ctx.gfx.create_material(desc);
    let block = ctx.gfx.create_mesh(&MeshData::cube(3.0), block_material);
    // Under the floor, where it casts nothing; lifted 6 m it is above it.
    ctx.world
        .spawn((crate::d3::Transform::at(vec3(0.0, -3.0, 0.0)), Model::new(block)));

    let mut camera = ctx.scene3d.camera;
    camera.position = vec3(3.0, 18.0, -1.0);
    camera.look_at(vec3(3.0, 0.0, 0.0));
    camera.far = 200.0;
    ctx.scene3d.camera = camera;
    // The block's shadow covers x 0 to 6 on the floor; the block itself, from
    // above, only x -1.5 to 1.5: the floor at x 4 is lit or shadowed, unhidden.
    let at = camera.world_to_screen(vec3(4.0, 0.0, 0.0)).expect("on screen");
    let sample = |shot: &image::RgbaImage| shot.get_pixel(at.x as u32, at.y as u32).0[0];
    ctx.render_frame();
    let shadowed = sample(&frame(&mut ctx, "shadow"));
    // The control: without the map the block stays under the floor.
    ctx.gfx.free_terrain_height_map();
    let lit = sample(&frame(&mut ctx, "no shadow"));
    eprintln!("terrain height map: floor at the shadow's place: {shadowed} with the map, {lit} without");
    assert!(lit > 200, "the floor is lit when nothing is above it: {lit}");
    assert!(
        shadowed < 60,
        "the block lifted by the map shades the floor: {shadowed}"
    );
}
