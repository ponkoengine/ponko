//! 3D without a window: meshes, materials and models in headless runs,
//! glTF loading, and transforms as JSON.
#![cfg(feature = "3d")]

mod common;

use common::TempAsset;
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::d3::{PointLight, SpotLight, Transform};
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::d3::{Post, ScreenEffect};
use ponko::prelude::*;
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::render::Blend;
use ponko::render::RenderTarget;
use ponko::render::{
    AmbientOcclusion, AntiAliasing, BakeModel, BakedLighting, CloudQuality, ComputePass, DayNight, GlobalIllumination,
    GpuBuffer, GraphicsQuality, InstanceBatch, InstanceBatchOptions, InstanceLevel, LightShaftMode, LodGroup,
    LodHysteresis, LodLevel, LodPick, LodRenderer, LodShadow, Material, MaterialDesc, Mesh, MeshData, Model,
    ModelEmissive, ModelMaterial, Sky, SkyKit, TargetCamera, TargetEffect, Tonemap,
};
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::render::{AutoExposure, DepthOfField, PostVolume};
#[allow(unused_imports)]
use ponko::render::{GpuFeature, GpuTier};
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::render::{LightBakeScene, LightBakeSettings, bake_lighting};
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::terrain::{
    FarTerrain, Heightfield, TerrainHeightMapDesc, TerrainMaterialDesc, TerrainTile, TerrainTileData, TextureKind,
};

// ANCHOR: three_d
/// Turns around its own Y axis, this many radians a second.
#[derive(Component)]
struct Spin(f32);

fn village(ctx: &mut Ctx) {
    let grass = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::hex(0x5E8C4A)).with_roughness(0.9));
    let ground = ctx.gfx.create_mesh(&MeshData::plane(100.0), grass);
    ctx.world.spawn((Transform::default(), Model::new(ground)));

    let house = ctx.gfx.load_mesh("models/house.glb"); // its walls and roof keep their materials
    for i in 0..5 {
        let at = vec3(i as f32 * 4.0 - 8.0, 0.0, -6.0);
        ctx.world.spawn((Transform::at(at), Model::new(house), Spin(0.5)));
    }

    ctx.scene3d.camera.position = vec3(0.0, 6.0, 12.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -4.0));
    ctx.scene3d.lighting.sun_direction = vec3(-0.8, -0.6, -0.4); // late afternoon: long shadows
}

fn spin(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    ctx.world.query::<(&mut Transform, &Spin)>().for_each(|(t, s)| {
        t.rotation *= Quat::from_rotation_y(s.0 * dt);
    });
}
// ANCHOR_END: three_d

#[test]
fn the_guide_village_has_five_spinning_houses() {
    let mut world = Game::new("village", 640, 480)
        .fixed_hz(60)
        .sim_system(spin)
        .run_headless_with(60, village);
    let mut houses = 0;
    world.query::<(&Transform, &Spin)>().for_each(|(t, _)| {
        houses += 1;
        // One second at half a radian a second.
        let (axis, angle) = t.rotation.to_axis_angle();
        assert!((angle - 0.5).abs() < 1e-3 && axis.y > 0.99, "{axis} {angle}");
    });
    assert_eq!(houses, 5);
}

// ANCHOR: sky
/// A misty morning: the sun low in the east, fog lying in the valleys.
fn misty_morning(ctx: &mut Ctx) {
    ctx.scene3d.lighting.sun_direction = Sky::sun_direction_at(7.5);
    ctx.scene3d.sky.haze = 2.0; // a paler sky, a bigger glow around the sun
    ctx.scene3d.sky.fog_density = 0.03; // thick near the ground
    ctx.scene3d.sky.fog_height = 0.0;
    ctx.scene3d.sky.fog_falloff = 10.0; // and thin ten meters up
}
// ANCHOR_END: sky

// ANCHOR: mesh_shadows
/// A meadow: thousands of grass tufts, too small for their shadows to show.
fn plant_meadow(ctx: &mut Ctx, tuft: Mesh) {
    ctx.gfx.set_mesh_shadows(tuft, false); // no shadow map work for grass
    for i in 0..1000 {
        let at = vec3((i % 40) as f32 * 0.5, 0.0, (i / 40) as f32 * 0.5);
        ctx.world.spawn((Transform::at(at), Model::new(tuft)));
    }
}
// ANCHOR_END: mesh_shadows

#[test]
fn grass_can_cast_no_shadow() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        let material = ctx.gfx.default_material();
        let tuft = ctx.gfx.create_mesh(&MeshData::cube(0.1), material);
        assert!(ctx.gfx.mesh_shadows(tuft), "meshes cast shadows at first");
        plant_meadow(ctx, tuft);
        assert!(!ctx.gfx.mesh_shadows(tuft));
        ctx.gfx.set_mesh_shadows(tuft, true);
        assert!(ctx.gfx.mesh_shadows(tuft));
    });
}

// ANCHOR: shadow_mesh
/// A detailed tree with a cheap shadow, a flat sign with none, and a stand-in
/// shadow for a row of fence pieces that cast none themselves.
fn yard(ctx: &mut Ctx, tree: Mesh, blob: Mesh, sign: Mesh, fence: Mesh, fence_shadow: Mesh) {
    ctx.world.spawn((
        Transform::default(),
        Model::new(tree),
        ponko::render::ShadowMesh(Some(blob)),
    ));
    ctx.world.spawn((
        Transform::at(vec3(4.0, 0.0, 0.0)),
        Model::new(sign),
        ponko::render::ShadowMesh(None),
    ));
    for i in 0..10 {
        let at = vec3(i as f32, 0.0, 6.0);
        ctx.world
            .spawn((Transform::at(at), Model::new(fence), ponko::render::ShadowMesh(None)));
    }
    // Only a shadow: no Model.
    ctx.world.spawn((
        Transform::at(vec3(0.0, 0.0, 6.0)),
        ponko::render::ShadowMesh(Some(fence_shadow)),
    ));
}
// ANCHOR_END: shadow_mesh

#[test]
fn shadow_meshes_round_trip_through_scenes() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        yard(ctx, mesh, mesh, mesh, mesh, mesh);
        let only_shadows = ctx
            .world
            .query::<&ponko::render::ShadowMesh>()
            .filter::<Without<Model>>()
            .iter()
            .count();
        assert_eq!(only_shadows, 1);
        let none = ctx
            .world
            .query::<&ponko::render::ShadowMesh>()
            .iter()
            .filter(|s| s.0.is_none())
            .count();
        assert_eq!(none, 11);
        // No shadow, as JSON and back.
        let sign = ctx.world.spawn((Transform::default(), ponko::render::ShadowMesh(None)));
        let json = ctx.world.entity_json(sign).unwrap();
        assert_eq!(json["ShadowMesh"], serde_json::json!({ "mesh": null }), "{json}");
        let other = ctx.world.spawn((Transform::default(),));
        ctx.world
            .set_json(other, "ShadowMesh", json["ShadowMesh"].clone())
            .unwrap();
        assert_eq!(
            ctx.world.get::<ponko::render::ShadowMesh>(other),
            Some(&ponko::render::ShadowMesh(None))
        );
        let unloaded = ctx
            .world
            .set_json(other, "ShadowMesh", serde_json::json!({ "mesh": "nope.glb" }))
            .unwrap_err();
        assert!(unloaded.to_string().contains("isn't loaded"), "{unloaded}");
    });
}

// ANCHOR: distance_fog
/// A big open world fading out far away, glowing toward the sun.
fn far_haze(ctx: &mut Ctx) {
    ctx.scene3d.sky.fog_start = 500.0; // clear up to half a kilometre
    ctx.scene3d.sky.fog_end = 1200.0; // and gone in the haze past 1.2 km
    ctx.scene3d.sky.fog_sun_glow = 0.06; // the haze glows toward the sun
    ctx.scene3d.sky.fog_sun_focus = 0.7; // most of all close around it
}
// ANCHOR_END: distance_fog

// ANCHOR: light_shafts
/// Beams of morning sun through the trees.
fn sunbeams(ctx: &mut Ctx) {
    ctx.scene3d.sky.fog_density = 0.03; // low mist to light up
    ctx.scene3d.sky.fog_sun_glow = 0.1; // glowing in the sun
    ctx.scene3d.sky.light_shafts = 1.0; // but not in the shade
    ctx.scene3d.lighting.shadows = true; // shafts follow the sun's shadows
    ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa; // and smooth out their grain
}
// ANCHOR_END: light_shafts

// ANCHOR: light_shaft_pass
/// The same beams, marched once per block of 2 x 2 pixels in a pass of
/// their own instead of in every surface and every pane of glass.
fn cheaper_sunbeams(ctx: &mut Ctx) {
    sunbeams(ctx);
    ctx.scene3d.sky.light_shaft_mode = LightShaftMode::Half;
}
// ANCHOR_END: light_shaft_pass

// ANCHOR: sky_shader
/// A painted evening sky of the game's own: a gradient whose two colours
/// the game sets, with fog that takes them on.
fn painted_evening(ctx: &mut Ctx) {
    let painted = ctx.gfx.create_sky_shader(
        "painted",
        "fn sky(dir: vec3<f32>) -> vec3<f32> {
            let up = sqrt(clamp(dir.y, 0.0, 1.0));
            return mix(frame.sky_params[0].rgb, frame.sky_params[1].rgb, up);
        }",
    );
    let sky = &mut ctx.scene3d.sky;
    sky.shader = Some(painted); // the background, fog, reflections and ambient light
    sky.shader_params[0] = vec4(1.0, 0.45, 0.2, 0.0); // the horizon
    sky.shader_params[1] = vec4(0.2, 0.15, 0.5, 0.0); // overhead
    sky.fog_density = 0.02; // fog in the painted colours
    ctx.scene3d.lighting.sun_color = Color::hex(0xFFB070); // the sun as authored
}
// ANCHOR_END: sky_shader

#[test]
fn a_sky_shader_is_checked_and_kept_in_the_sky_settings() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        assert_eq!(ctx.scene3d.sky.shader, None, "the built-in sky by default");
        painted_evening(ctx);
        assert!(ctx.scene3d.sky.shader.is_some());
        assert!(
            !ctx.scene3d.sky.authored_ambient,
            "the sky's own ambient light by default"
        );
        let wrong = ctx
            .gfx
            .try_create_sky_shader("wrong", "fn sky(dir: vec3<f32>) -> f32 { return dir.y; }")
            .unwrap_err();
        assert_eq!(wrong.kind(), ErrorKind::Shader);
        assert!(
            wrong.to_string().contains("fn sky(dir: vec3<f32>) -> vec3<f32>"),
            "{wrong}"
        );
        let other = ctx
            .gfx
            .create_sky_shader("plain", "fn sky(d: vec3<f32>) -> vec3<f32> { return vec3<f32>(0.5); }");
        assert_ne!(Some(other), ctx.scene3d.sky.shader, "each shader is its own handle");
    });
}

#[test]
fn a_sky_shader_is_a_handle_that_is_live_until_freed() {
    let file = TempAsset::with_contents(
        "sky.wgsl",
        "fn sky(d: vec3<f32>) -> vec3<f32> { return vec3<f32>(d.y); }",
    );
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let before = ctx.live_counts().sky_shaders;
        let made = ctx
            .gfx
            .create_sky_shader("plain", "fn sky(d: vec3<f32>) -> vec3<f32> { return vec3<f32>(0.5); }");
        let loaded = ctx.gfx.load_sky_shader(file.name());
        assert!(ctx.is_live(made) && ctx.is_live(loaded));
        assert!(!ctx.is_live(<ponko::render::SkyShader as ponko::handle::Handle>::NONE));
        assert_eq!(ctx.live_counts().sky_shaders, before + 2);
        ctx.scene3d.sky.shader = Some(loaded);
        ctx.free(loaded);
        ctx.free(loaded); // freeing again does nothing
        assert!(!ctx.is_live(loaded) && ctx.is_live(made));
        assert_eq!(ctx.live_counts().sky_shaders, before + 1);
        // The file is loaded again as a new shader, never the freed handle.
        let again = ctx.gfx.load_sky_shader(file.name());
        assert_ne!(again, loaded);
        assert!(ctx.is_live(again));
    });
}

// ANCHOR: sky_kit
/// A changeable summer sky: heaped clouds blowing in from the west over a
/// day that passes in four minutes, with the moon and stars at night.
fn summer_sky(ctx: &mut Ctx) -> DayNight {
    let mut kit = SkyKit::default();
    kit.clouds.coverage = 0.45; // about half the sky clouded
    kit.clouds.kind = 0.8; // heaps rather than sheets
    kit.clouds.wind = vec2(8.0, 1.0); // m/s, toward +X
    kit.quality = CloudQuality::Medium; // the default; Flat is a 2D layer
    ctx.scene3d.sky.kit = Some(kit);
    ctx.scene3d.lighting.shadow_sun_step = 0.01; // steady shadows as the sun moves
    let mut day = DayNight::new(7.0); // seven in the morning
    day.hours_per_second = 0.1; // call day.update(ctx) every frame
    day
}
// ANCHOR_END: sky_kit

#[test]
fn the_sky_kit_is_off_by_default_and_the_day_moves_the_sun_and_moon() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        assert_eq!(ctx.scene3d.sky.kit, None, "the built-in atmosphere by default");
        let mut day = summer_sky(ctx);
        day.update(ctx);
        let kit = ctx.scene3d.sky.kit.expect("the kit stays on");
        assert_eq!(kit.clouds.coverage, 0.45, "the day keeps the game's clouds");
        assert!(ctx.scene3d.lighting.sun_direction.y < 0.0, "at seven the sun is up");
        // Half a day later the sun is down and the moon has moved on.
        let phase = kit.moon.phase;
        day.advance(12.0 / day.hours_per_second);
        day.apply(&mut ctx.scene3d);
        assert!(
            ctx.scene3d.lighting.sun_direction.y > 0.0,
            "at seven in the evening the sun is down"
        );
        assert!(ctx.scene3d.sky.kit.unwrap().moon.phase > phase);
    });
}

// ANCHOR: light_shadow_atlas
/// A street at night: a sharp shadow for the lamp beside the player,
/// rough ones for the street lights down the road.
fn street_lights(ctx: &mut Ctx) {
    ctx.scene3d.lighting.light_shadow_atlas = 8192; // room for more shadow views
    ctx.scene3d.lighting.light_shadow_views = 24; // as many as there can be
    let lamp = PointLight {
        color: Color::rgb(1.0, 0.8, 0.6),
        intensity: 40.0,
        range: 12.0,
        shadows: true,
        shadow_resolution: 2048, // always sharp
    };
    ctx.world.spawn((Transform::at(vec3(0.0, 3.0, 0.0)), lamp));
    for i in 0..18 {
        let x = -20.0 + 2.5 * i as f32;
        let at = Transform::at(vec3(x, 5.0, -30.0)).looking_at(vec3(x, 0.0, -29.9));
        // Sized by how big they look: smaller the farther they are.
        let street_light = SpotLight {
            intensity: 60.0,
            range: 8.0,
            shadows: true,
            ..Default::default()
        };
        ctx.world.spawn((at, street_light));
    }
}
// ANCHOR_END: light_shadow_atlas

#[test]
fn light_shadow_atlas_settings_stay_as_set() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        let l = ctx.scene3d.lighting;
        assert_eq!(
            (l.light_shadow_atlas, l.light_shadow_views, l.light_shadow_resolution),
            (4096, 12, 1024)
        );
        street_lights(ctx);
        assert_eq!(ctx.scene3d.lighting.light_shadow_atlas, 8192);
        let hinted: Vec<u32> = ctx
            .world
            .query::<&PointLight>()
            .iter()
            .map(|p| p.shadow_resolution)
            .collect();
        assert_eq!(hinted, [2048]);
        assert_eq!(ctx.world.query::<&SpotLight>().iter().count(), 18);
    });
}

#[test]
fn sky_settings_stay_as_set() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        assert_eq!(ctx.scene3d.sky, Sky::default());
        assert!(ctx.scene3d.sky.atmosphere);
        misty_morning(ctx);
        assert_eq!(ctx.scene3d.sky.fog_density, 0.03);
        assert_eq!(
            (ctx.scene3d.sky.fog_start, ctx.scene3d.sky.fog_end),
            (0.0, 0.0),
            "no distance fog by default"
        );
        far_haze(ctx);
        assert_eq!(ctx.scene3d.sky.fog_end, 1200.0);
        assert_eq!(ctx.scene3d.sky.fog_density, 0.03, "both kinds of fog at once");
        assert_eq!(ctx.scene3d.sky.light_shafts, 0.0, "no light shafts by default");
        sunbeams(ctx);
        assert_eq!(ctx.scene3d.sky.light_shafts, 1.0);
        assert_eq!(
            ctx.scene3d.sky.light_shaft_mode,
            LightShaftMode::InMaterial,
            "marched in the materials by default"
        );
        cheaper_sunbeams(ctx);
        assert_eq!(ctx.scene3d.sky.light_shaft_mode, LightShaftMode::Half);
        let to_sun = -ctx.scene3d.lighting.sun_direction;
        assert!(to_sun.x > 0.0 && to_sun.y > 0.0, "morning: low in the east");
    });
}

// ANCHOR: post
/// A warm, glowing evening look.
fn golden_hour(ctx: &mut Ctx) {
    ctx.scene3d.post.exposure = 0.3; // a third of a stop brighter
    ctx.scene3d.post.bloom = 0.2; // highlights glow
    ctx.scene3d.post.temperature = 0.4; // warmer
    ctx.scene3d.post.saturation = 1.1;
    ctx.scene3d.post.vignette = 0.3; // darker corners
    ctx.scene3d.post.tonemap = Tonemap::AgX;
}
// ANCHOR_END: post

// ANCHOR: lens
/// The rush of speed: colors split at the edges, the middle pinches in.
fn speed_lens(ctx: &mut Ctx, speed: f32) {
    let rush = (speed / 40.0).clamp(0.0, 1.0);
    ctx.scene3d.post.chromatic_aberration = 0.8 * rush;
    ctx.scene3d.post.lens_distortion = -0.26 * rush;
    ctx.scene3d.post.lens_scale = 1.0 + 0.04 * rush; // hide the pulled-in edges
}
// ANCHOR_END: lens

// ANCHOR: split_toning
/// Teal shadows, orange highlights: a film look.
fn teal_and_orange(ctx: &mut Ctx) {
    let tone = &mut ctx.scene3d.post.split_toning;
    tone.shadows = Color::rgb(0.35, 0.55, 0.6);
    tone.highlights = Color::rgb(0.7, 0.5, 0.35);
    tone.balance = 0.1; // a little more of the picture counts as highlights
}
// ANCHOR_END: split_toning

// ANCHOR: depth_of_field
/// Focus on the person the camera talks to; the background melts away.
fn close_up(ctx: &mut Ctx, speaker: Vec3) {
    let dof = &mut ctx.scene3d.post.depth_of_field;
    dof.enabled = true;
    dof.focus_distance = ctx.scene3d.camera.position.distance(speaker);
    dof.focus_range = 0.5; // half a meter either side stays sharp
    dof.blur = 0.015;
}
// ANCHOR_END: depth_of_field

// ANCHOR: auto_exposure
/// The exposure follows the scene: a dark cave brightens over a few
/// seconds, the sun outside darkens it faster.
fn eye_adaptation(ctx: &mut Ctx) {
    ctx.scene3d.post.auto_exposure = AutoExposure {
        enabled: true,
        min: -2.0,           // stops: at most 4x darker than without it...
        max: 3.0,            // ...and 8x brighter
        compensation: 0.5,   // a little brighter than middle grey
        brighten_speed: 1.0, // stops a second
        darken_speed: 3.0,
        ..Default::default()
    };
}
// ANCHOR_END: auto_exposure

// ANCHOR: post_volumes
/// The looks of a level: outdoors everywhere, a cave and a sunset garden.
struct Looks {
    outdoors: Post,
    volumes: Vec<PostVolume>,
}

fn looks() -> Looks {
    let outdoors = Post::default();
    let mut cave = outdoors;
    cave.exposure = 1.0; // eyes adjusted to the dark
    cave.saturation = 0.6;
    cave.split_toning.shadows = Color::rgb(0.35, 0.45, 0.65);
    let mut garden = outdoors;
    garden.temperature = 0.4;
    garden.bloom = 0.2;
    garden.split_toning.highlights = Color::rgb(0.75, 0.5, 0.35);
    Looks {
        outdoors,
        volumes: vec![
            // Boxes: center, size, how far outside they fade out, the look.
            PostVolume::new(vec3(0.0, 2.0, -20.0), vec3(8.0, 6.0, 20.0), 4.0, cave),
            PostVolume::new(vec3(0.0, 2.0, -55.0), vec3(20.0, 10.0, 20.0), 6.0, garden),
        ],
    }
}

/// Every frame, after the camera moved: the look where the camera is.
fn blend_looks(ctx: &mut Ctx) {
    let camera = ctx.scene3d.camera.position;
    let looks = ctx.world.resource::<Looks>();
    ctx.scene3d.post = PostVolume::blend(&looks.outdoors, &looks.volumes, camera);
}
// ANCHOR_END: post_volumes

#[test]
fn split_toning_and_depth_of_field_stay_as_set() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        assert!(ctx.scene3d.post.split_toning.is_neutral(), "off by default");
        assert!(!ctx.scene3d.post.depth_of_field.enabled, "off by default");
        teal_and_orange(ctx);
        assert!(!ctx.scene3d.post.split_toning.is_neutral());
        ctx.scene3d.camera.position = Vec3::ZERO;
        close_up(ctx, vec3(0.0, 0.0, -3.0));
        let dof = ctx.scene3d.post.depth_of_field;
        assert_eq!(dof.focus_distance, 3.0);
        assert_eq!(dof.blur_at(3.4), 0.0, "the speaker is sharp");
        assert_eq!(dof.blur_at(30.0), 0.015, "the background is not");
    });
}

#[test]
fn auto_exposure_stays_as_set() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        assert!(!ctx.scene3d.post.auto_exposure.enabled, "off by default");
        eye_adaptation(ctx);
        let auto = ctx.scene3d.post.auto_exposure;
        assert!(auto.enabled);
        assert_eq!((auto.min, auto.max, auto.center_weight), (-2.0, 3.0, 0.5));
        assert_eq!(auto.target(0.18), 0.5, "middle grey, half a stop brighter");
        assert_eq!(auto.target(100.0), -2.0, "held at min");
    });
}

/// What the camera saw on its walk, a value per tick.
#[derive(Default)]
struct Walk {
    exposures: Vec<f32>,
    temperatures: Vec<f32>,
}

#[test]
fn walking_between_two_volumes_blends_their_looks_smoothly() {
    let world = Game::new("t", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            // From outside, through the cave, to the garden, 20 cm a tick.
            let steps = ctx.world.resource::<Walk>().exposures.len();
            ctx.scene3d.camera.position = vec3(0.0, 1.7, 10.0 - steps as f32 * 0.2);
            blend_looks(ctx);
            let (exposure, temperature) = (ctx.scene3d.post.exposure, ctx.scene3d.post.temperature);
            let walk = ctx.world.resource_mut::<Walk>();
            walk.exposures.push(exposure);
            walk.temperatures.push(temperature);
        })
        .setup(|ctx| {
            ctx.world.insert_resource(looks());
            ctx.world.insert_resource(Walk::default());
        })
        .run_headless(340);
    let walk = world.resource::<Walk>();
    assert_eq!(walk.exposures.len(), 340);
    assert_eq!(walk.exposures[0], 0.0, "outdoors at the start");
    assert!(walk.exposures.contains(&1.0), "the cave's look inside it");
    assert_eq!(*walk.temperatures.last().unwrap(), 0.4, "the garden's look at the end");
    for (name, values, full) in [
        ("exposure", &walk.exposures, 1.0),
        ("temperature", &walk.temperatures, 0.4),
    ] {
        for pair in values.windows(2) {
            // No tick jumps: the fastest fade (4 m) moves at most 1.5x
            // its average slope in one 20 cm step.
            assert!(
                (pair[1] - pair[0]).abs() <= full * 1.5 * 0.2 / 4.0 + 1e-4,
                "{name} jumps: {pair:?}"
            );
        }
    }
}

#[test]
fn lens_settings_stay_as_set() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        speed_lens(ctx, 40.0);
        assert_eq!(ctx.scene3d.post.chromatic_aberration, 0.8);
        assert_eq!(ctx.scene3d.post.lens_distortion, -0.26);
        assert_eq!(ctx.scene3d.post.lens_scale, 1.04);
    });
}

#[test]
fn post_settings_stay_as_set() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        assert_eq!(ctx.scene3d.post, Post::default());
        golden_hour(ctx);
        assert_eq!(ctx.scene3d.post.tonemap, Tonemap::AgX);
        let (w, h, pixels) = Post::neutral_lut(16);
        ctx.scene3d.post.lut = Some(ctx.gfx.create_texture(w, h, &pixels));
        assert_eq!(ctx.scene3d.post.lut.map(|t| (t.width(), t.height())), Some((256, 16)));
    });
}

#[test]
#[should_panic(expected = "2 to 64 steps")]
fn lookup_tables_have_two_to_64_steps() {
    let _ = Post::neutral_lut(1);
}

// ANCHOR: shader
/// Grass that sways in the wind: the higher a vertex, the more it moves.
const WIND: &str = "
fn vertex(v: Vertex) -> Vertex {
    var out = v;
    let sway = sin(frame.time.x * 2.0 + v.position.x) * material.custom[0].x;
    out.position.x += sway * v.uv.y * v.uv.y;
    return out;
}";

fn meadow(ctx: &mut Ctx) {
    let wind = ctx.gfx.create_shader("wind", WIND);
    let grass = ctx.gfx.create_material(
        MaterialDesc::color(Color::hex(0x7FA83C))
            .with_shader(wind)
            .with_double_sided(true)
            .with_custom([vec4(0.2, 0.0, 0.0, 0.0), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO]),
    );
    let blade = ctx.gfx.create_mesh(&MeshData::plane(0.5), grass);
    ctx.world.spawn((Transform::default(), Model::new(blade)));
}
// ANCHOR_END: shader

#[test]
fn shaders_and_their_materials_are_made() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        meadow(ctx);
        let water = ctx.gfx.load_shader("shaders/water.wgsl");
        assert_eq!(ctx.gfx.load_shader("shaders/water.wgsl"), water, "loaded once");
        let lake = ctx.gfx.create_material(
            MaterialDesc::default()
                .with_shader(water)
                .with_blend(Blend::Transparent),
        );
        ctx.gfx
            .update_material(lake, MaterialDesc::default().with_roughness(0.1));
    });
}

#[test]
fn transparent_shaders_can_read_the_scene_behind_them() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        let glass = ctx.gfx.create_shader(
            "glass",
            "fn surface(s: Surface) -> Surface {
                var out = s;
                let deep = scene_distance(s.screen) - distance(s.world, frame.camera.xyz);
                out.emissive = scene_color(s.screen + vec2<f32>(4.0, 0.0)) * exp(-deep);
                out.albedo = scene_position(s.screen) * 0.0 + s.albedo;
                return out;
            }",
        );
        ctx.gfx.create_material(
            MaterialDesc::default()
                .with_shader(glass)
                .with_blend(Blend::Transparent),
        );
    });
}

#[test]
#[should_panic(expected = "fix.wgsl")]
fn shader_errors_say_which_shader() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.gfx
            .create_shader("fix.wgsl", "fn surface(s: Surface) -> Surface { return 1.0; }");
    });
}

#[test]
#[should_panic(expected = "wasn't made by this game")]
fn materials_only_take_this_games_shaders() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let mut shader = None;
        Game::new("v", 1, 1).run_headless_with(0, |c| shader = Some(c.gfx.create_shader("s", "")));
        ctx.gfx.create_material(MaterialDesc::default().with_shader(shader));
    });
}

#[test]
fn loaded_materials_are_found_by_name_and_can_be_changed() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        assert!(ctx.gfx.loaded_materials("walls").is_empty(), "nothing loaded yet");
        let _ = ctx.gfx.load_mesh("models/house.glb");
        let walls = ctx.gfx.loaded_materials("walls");
        assert_eq!(walls.len(), 1);
        let roof = ctx.gfx.loaded_materials("roof");
        assert_eq!(roof.len(), 1);
        assert_ne!(walls[0].0, roof[0].0);
        // Loading the file again makes no new materials.
        let _ = ctx.gfx.load_mesh("models/house.glb");
        assert_eq!(ctx.gfx.loaded_materials("walls").len(), 1);
        // ANCHOR: loaded_materials
        // The house's walls, drawn with a shader of our own: keep what they
        // were made from (textures, colors) and change the shader.
        let weathered = ctx.gfx.create_shader(
            "weathered.wgsl",
            "fn surface(s: Surface) -> Surface { var o = s; o.albedo *= 0.8; o.roughness = 0.95; return o; }",
        );
        for (walls, desc) in ctx.gfx.loaded_materials("walls") {
            ctx.gfx.update_material(walls, desc.with_shader(weathered));
        }
        // ANCHOR_END: loaded_materials
        assert!(ctx.gfx.loaded_materials("no such material").is_empty());
    });
}

#[test]
fn loading_a_model_twice_gives_the_same_mesh() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let a = ctx.gfx.load_mesh("models/house.glb");
        let b = ctx.gfx.load_mesh("models/house.glb");
        assert_eq!(a, b);
        let white = ctx.gfx.default_material();
        let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), white);
        assert_ne!(a, cube);
    });
}

#[test]
#[should_panic(expected = "models/no-such-model.glb")]
fn a_missing_model_names_the_file() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let _ = ctx.gfx.load_mesh("models/no-such-model.glb");
    });
}

#[test]
#[should_panic(expected = "roughness and metallic go from 0 to 1")]
fn materials_check_their_numbers() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let _ = ctx.gfx.create_material(MaterialDesc::default().with_metallic(1.5));
    });
}

#[test]
#[should_panic(expected = "2 colors for 3 corners")]
fn vertex_colors_come_one_per_corner() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let tri = MeshData {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            indices: vec![0, 1, 2],
            colors: vec![Color::RED, Color::WHITE],
            ..Default::default()
        };
        let white = ctx.gfx.default_material();
        let _ = ctx.gfx.create_mesh(&tri, white);
    });
}

#[test]
#[should_panic(expected = "3 per triangle")]
fn meshes_check_their_triangles() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let broken = MeshData {
            positions: vec![Vec3::ZERO; 3],
            indices: vec![0, 1],
            ..Default::default()
        };
        let white = ctx.gfx.default_material();
        let _ = ctx.gfx.create_mesh(&broken, white);
    });
}

// ANCHOR: terrain
/// Rolling hills: 3 x 3 tiles of 128 m, each from 65 x 65 heights 2 m
/// apart, sharing their edges, with a pond-sized hole in the middle tile.
/// Grass in the valleys, dirt higher up and rock on the tops.
fn hills(ctx: &mut Ctx) {
    let height = |x: f32, z: f32| (x * 0.02).sin() * 6.0 + (z * 0.03).cos() * 4.0;
    let ground = hill_ground(ctx, height);
    let (n, size) = (65, 128.0);
    for tz in -1..=1 {
        for tx in -1..=1 {
            let corner = vec3(tx as f32 * size, 0.0, tz as f32 * size);
            let heights: Vec<f32> = (0..n * n)
                .map(|i| {
                    let (x, z) = ((i % n) as f32 * 2.0 + corner.x, (i / n) as f32 * 2.0 + corner.z);
                    let hole = tx == 0 && tz == 0 && (vec2(x, z) - vec2(64.0, 64.0)).length() < 6.0;
                    if hole { f32::NAN } else { height(x, z) }
                })
                .collect();
            let tile = ctx.gfx.create_terrain_tile(&heights, size, ground);
            ctx.world.spawn((Transform::at(corner), tile));
        }
    }
    ctx.scene3d.camera.position = vec3(64.0, 30.0, 220.0);
    ctx.scene3d.camera.look_at(vec3(64.0, 0.0, 64.0));
}
// ANCHOR_END: terrain

// ANCHOR: ground_height
/// Trees standing on a 128 m tile: each at the ground's height under it,
/// none over a hole.
fn plant_trees(ctx: &mut Ctx, heights: &[f32], corner: Vec3, tree: Mesh) {
    let ground = Heightfield::new(heights, 128.0);
    for i in 0..20 {
        let (x, z) = ((i * 37 % 128) as f32, (i * 71 % 128) as f32);
        if let Some(y) = ground.height_at(x, z) {
            ctx.world
                .spawn((Transform::at(corner + vec3(x, y, z)), Model::new(tree)));
        }
    }
}
// ANCHOR_END: ground_height

#[test]
fn the_guide_trees_stand_on_the_ground() {
    let mut world = Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let tree = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        // Flat at 3 m, with the first cell's corner cut out.
        let mut heights = vec![3.0; 65 * 65];
        heights[0] = f32::NAN;
        plant_trees(ctx, &heights, vec3(128.0, 0.0, 0.0), tree);
    });
    let trees: Vec<Vec3> = world.query::<&Transform>().iter().map(|t| t.position).collect();
    assert_eq!(trees.len(), 19, "the tree at the corner is over the hole");
    assert!(trees.iter().all(|p| (p.y - 3.0).abs() < 1e-4 && p.x >= 128.0));
}

// ANCHOR: terrain_height
/// Makes the ground readable by shaders: a map of 513 x 513 heights, one every
/// half metre, over the 256 m square the tiles cover. Where nothing is
/// written, a shader reads -2 (the sea).
fn share_ground(ctx: &mut Ctx) -> Result<(), Error> {
    let map = TerrainHeightMapDesc::new(vec2(0.0, 0.0), vec2(256.0, 256.0), [513, 513]).with_outside(-2.0);
    ctx.gfx.create_terrain_height_map(&map)
}

/// A tile that loaded: its ground goes in, whole.
fn ground_loaded(ctx: &mut Ctx, ground: &Heightfield, corner: Vec2) -> Result<(), Error> {
    ctx.gfx.write_terrain_heights(ground, corner)?;
    Ok(())
}

/// A crater dug in the tile: only the square around it is uploaded, not the map.
fn ground_edited(ctx: &mut Ctx, ground: &Heightfield, corner: Vec2, centre: Vec2, radius: f32) -> Result<(), Error> {
    let reach = Vec2::splat(radius);
    ctx.gfx
        .write_terrain_heights_in(ground, corner, centre - reach, centre + reach)?;
    Ok(())
}

/// A tile that streamed out: its square reads the sea again.
fn ground_unloaded(ctx: &mut Ctx, corner: Vec2, size: f32) -> Result<(), Error> {
    ctx.gfx.clear_terrain_heights(corner, corner + Vec2::splat(size))?;
    Ok(())
}
// ANCHOR_END: terrain_height

#[test]
fn the_guide_shares_the_ground_with_shaders_and_follows_edits() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        // Nothing is made, and nothing can be written, until the game asks.
        let ground = Heightfield::new(&vec![3.0; 65 * 65], 128.0);
        assert!(ctx.gfx.terrain_height_map().is_none());
        assert_eq!(
            ground_loaded(ctx, &ground, vec2(0.0, 0.0)).unwrap_err().kind(),
            ErrorKind::Invalid
        );
        share_ground(ctx).unwrap();
        assert_eq!(ctx.gfx.terrain_height_map().unwrap().texels, [513, 513]);
        ground_loaded(ctx, &ground, vec2(0.0, 0.0)).unwrap();
        ground_loaded(ctx, &ground, vec2(128.0, 0.0)).unwrap();
        // A 10 m square is 21 texels a side, half a metre apart, both ends in.
        let uploaded = ctx
            .gfx
            .write_terrain_heights_in(&ground, vec2(0.0, 0.0), vec2(55.0, 55.0), vec2(65.0, 65.0))
            .unwrap();
        assert_eq!(uploaded, 21 * 21);
        ground_edited(ctx, &ground, vec2(0.0, 0.0), vec2(60.0, 60.0), 5.0).unwrap();
        ground_unloaded(ctx, vec2(128.0, 0.0), 128.0).unwrap();
    });
}

// ANCHOR: terrain_material
/// Three ground layers, speckled so they don't look flat (in a game,
/// `ctx.gfx.load_texture_array` from image files), and one weight map over
/// all nine tiles from the heights: red grass, green dirt, blue rock.
fn hill_ground(ctx: &mut Ctx, height: impl Fn(f32, f32) -> f32) -> Material {
    let speckled = |base: [u8; 3]| -> Vec<u8> {
        (0..64 * 64u32)
            .flat_map(|i| {
                let shade = (i.wrapping_mul(2_654_435_761) >> 27) as u8; // 0..31
                [
                    base[0].saturating_add(shade),
                    base[1].saturating_add(shade),
                    base[2].saturating_add(shade),
                    255,
                ]
            })
            .collect()
    };
    let (grass, dirt, rock) = (
        speckled([70, 120, 50]),
        speckled([110, 85, 60]),
        speckled([120, 120, 115]),
    );
    let layers = ctx
        .gfx
        .create_texture_array(64, 64, &[&grass, &dirt, &rock], TextureKind::Color);
    let (cells, area) = (96, 384.0); // 4 m a pixel, from (-128, -128)
    let weights: Vec<u8> = (0..cells * cells)
        .flat_map(|i| {
            let x = (i % cells) as f32 * area / cells as f32 - 128.0;
            let z = (i / cells) as f32 * area / cells as f32 - 128.0;
            let up = ((height(x, z) + 10.0) / 20.0).clamp(0.0, 1.0); // 0 low, 1 high
            let rock = ((up - 0.7) * 4.0).clamp(0.0, 1.0);
            let dirt = (1.0 - (up - 0.5).abs() * 4.0).clamp(0.0, 1.0);
            let grass = 1.0 - rock.max(dirt);
            [grass, dirt, rock, 0.0].map(|w| (w * 255.0) as u8)
        })
        .collect();
    let weights = ctx
        .gfx
        .create_texture_array(cells, cells, &[&weights], TextureKind::Data);
    let desc = TerrainMaterialDesc::new(layers, weights, vec2(-128.0, -128.0), vec2(area, area))
        .with_layer_size([6.0, 4.0, 8.0, 4.0, 4.0, 4.0, 4.0, 4.0]);
    ctx.gfx.create_terrain_material(&desc)
}
// ANCHOR_END: terrain_material

#[test]
fn the_guide_hills_are_nine_tiles_of_four_details() {
    let mut world = Game::new("hills", 640, 480).run_headless_with(1, hills);
    let mut meshes = std::collections::HashSet::new();
    world.query::<&TerrainTile>().for_each(|tile| {
        assert_eq!(tile.lod_distance(), 128.0);
        meshes.extend(tile.lods());
    });
    assert_eq!(
        meshes.len(),
        9 * ponko::terrain::TerrainTile::LODS,
        "every tile and level has its own mesh"
    );
}

// ANCHOR: effect
/// Under water, light fades to deep blue with distance (and the sky above
/// is gone). `material.custom[0].x` is the water's height.
const UNDERWATER: &str = "
fn effect(p: Pixel) -> vec3<f32> {
    if frame.camera.y > material.custom[0].x {
        return p.color; // above the water: nothing changes
    }
    let deep = vec3<f32>(0.02, 0.12, 0.18);
    let fade = 1.0 - exp(-p.distance * 0.08);
    return mix(p.color * vec3<f32>(0.6, 0.9, 1.0), deep, fade);
}";

fn dive(ctx: &mut Ctx) {
    let underwater = ctx.gfx.create_effect("underwater.wgsl", UNDERWATER);
    let lake = ctx.gfx.create_material(MaterialDesc::default().with_custom([
        vec4(2.0, 0.0, 0.0, 0.0), // water at y = 2
        Vec4::ZERO,
        Vec4::ZERO,
        Vec4::ZERO,
    ]));
    ctx.scene3d
        .passes
        .effects
        .push(ScreenEffect::new(underwater).with_material(lake));
}
// ANCHOR_END: effect

// ANCHOR: effect_values
/// The whole picture turns sepia, as far as `amount` says.
const SEPIA: &str = "
/// How old it looks.
var<private> amount: f32 = 1.0; // value 0 to 1
fn effect(p: Pixel) -> vec3<f32> {
    let light = dot(p.color, vec3f(0.2126, 0.7152, 0.0722));
    return mix(p.color, light * vec3f(1.2, 1.0, 0.7), amount);
}";

/// Turns it on and gives what its values are set with.
fn sepia(ctx: &mut Ctx) -> ScreenEffect {
    let shader = ctx.gfx.create_effect("sepia", SEPIA);
    let material = ctx.gfx.create_material(MaterialDesc::default());
    let effect = ScreenEffect::new(shader).with_material(material);
    ctx.scene3d.passes.effects.push(effect);
    effect
}

/// Every frame of a memory that fades in, `t` from 0 to 1.
fn remember(ctx: &mut Ctx, sepia: ScreenEffect, t: f32) {
    ctx.gfx.set_shader_value(sepia, "amount", t);
}
// ANCHOR_END: effect_values

#[test]
fn the_guides_sepia_effect_fades_in_by_name() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let effect = sepia(ctx);
        assert_eq!(ctx.gfx.shader_value(effect, "amount"), Some(1.0.into()));
        for t in [0.0, 0.5] {
            remember(ctx, effect, t);
            assert_eq!(ctx.gfx.shader_value(effect, "amount"), Some(t.into()));
        }
    });
}

// ANCHOR: mirror
/// A still pond: its color is the world mirrored in it, which a target
/// camera below the surface draws into `custom_texture0`, upside down.
const MIRROR: &str = "
fn surface(s: Surface) -> Surface {
    var out = s;
    let uv = s.screen * frame.screen.zw;
    out.emissive = textureSample(custom_texture0, material_sampler, vec2<f32>(uv.x, 1.0 - uv.y)).rgb * 0.9;
    out.albedo = vec3<f32>(0.0);
    return out;
}";

fn pond(ctx: &mut Ctx) {
    let size = ctx.window_size();
    let reflection = ctx.gfx.create_render_target(size.x as u32 / 2, size.y as u32 / 2);
    let mirror = ctx.gfx.create_shader("mirror", MIRROR);
    let water = ctx.gfx.create_material(
        MaterialDesc::default()
            .with_shader(mirror)
            .with_custom_textures([Some(reflection.texture()), None]),
    );
    let surface = ctx.gfx.create_mesh(&MeshData::plane(20.0), water);
    ctx.world.spawn((Transform::default(), Model::new(surface)));
    ctx.scene3d
        .passes
        .target_cameras
        .push(TargetCamera::reflection(ctx.scene3d.camera, reflection, 0.0));
}

/// Every frame: the mirrored camera follows the real one.
fn follow_reflections(ctx: &mut Ctx) {
    for t in &mut ctx.scene3d.passes.target_cameras {
        *t = TargetCamera::reflection(ctx.scene3d.camera, t.target, 0.0);
    }
}
// ANCHOR_END: mirror

// ANCHOR: security_screen
/// Night vision: everything green, brighter in the dark.
const NIGHT_VISION: &str = "
fn effect(p: Pixel) -> vec3<f32> {
    return vec3<f32>(0.0, dot(p.color, vec3<f32>(0.3, 0.6, 0.1)) * 4.0, 0.0);
}";

/// A screen in the guard's office: a camera in the vault shows the vault
/// and nothing of the rooms around it, in night vision, on black.
/// Mipmapped, so it doesn't shimmer seen from across the office.
fn security_screen(ctx: &mut Ctx) -> RenderTarget {
    let screen = ctx.gfx.create_mipmapped_render_target(256, 192);
    let mut eye = ctx.scene3d.camera;
    eye.position = vec3(3.5, 2.8, -6.5);
    let green = ctx.gfx.create_effect("night vision", NIGHT_VISION);
    ctx.scene3d.passes.target_cameras.push(
        TargetCamera::new(eye, screen)
            .with_cull_box(vec3(-4.0, 0.0, -12.0), vec3(4.0, 3.0, -6.0))
            .with_clear(Color::BLACK)
            .with_effect(ScreenEffect::new(green)),
    );
    screen
}
// ANCHOR_END: security_screen

// ANCHOR: item_icons
/// The inventory's slots: one icon per item, drawn once when the bag
/// opens, not every frame. Seen a little more from the side than the
/// default, on a dark slot colour.
fn inventory_slots(ctx: &mut Ctx, items: &[Mesh]) -> Vec<RenderTarget> {
    let look = ponko::render::Icon::new(64)
        .with_from(vec3(1.0, 0.4, 0.6))
        .with_background(Color::rgb(0.08, 0.08, 0.1));
    let bag = ctx.ui.root().id();
    let mut icons = Vec::new();
    for &item in items {
        let icon = ctx.gfx.render_icon(item, &look);
        ctx.ui
            .image(bag, icon.texture())
            .layout(ponko::ui::UiLayout::fixed(64.0, 64.0));
        icons.push(icon);
    }
    icons
}
// ANCHOR_END: item_icons

// ANCHOR: compute
/// Ripples: each texel moves toward the average of its neighbours,
/// overshooting like water. Red is the height now, green the height a
/// frame ago; `material.custom[0]` drops a stone (uv x, uv y, strength).
const RIPPLES: &str = "
fn compute(c: Cell) -> vec4<f32> {
    let around = cell_at(c.pixel + vec2<i32>(1, 0)).x + cell_at(c.pixel - vec2<i32>(1, 0)).x
        + cell_at(c.pixel + vec2<i32>(0, 1)).x + cell_at(c.pixel - vec2<i32>(0, 1)).x;
    var height = (around * 0.5 - c.value.y) * 0.985;
    let drop = material.custom[0];
    if drop.z > 0.0 && distance(c.uv, drop.xy) * f32(c.size.x) < 3.0 {
        height -= drop.z;
    }
    return vec4<f32>(height, c.value.x, 0.0, 0.0);
}";

/// The simulated heights, for a water material to read, and the material
/// that drops stones into them.
fn ripples(ctx: &mut Ctx) -> (RenderTarget, Material) {
    let heights = ctx.gfx.create_render_target(256, 256);
    let ripples = ctx.gfx.create_compute("ripples", RIPPLES);
    let stones = ctx.gfx.create_material(MaterialDesc::default());
    ctx.scene3d
        .passes
        .compute
        .push(ComputePass::new(ripples, heights).with_material(stones));
    (heights, stones)
}

/// Drops a stone at `uv` (0 to 1 across the water) this frame; `strength`
/// 0 drops none.
fn drop_stone(ctx: &mut Ctx, stones: Material, uv: Vec2, strength: f32) {
    let stone = uv.extend(strength).extend(0.0);
    ctx.gfx.update_material(
        stones,
        MaterialDesc::default().with_custom([stone, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO]),
    );
}
// ANCHOR_END: compute

#[test]
fn the_guide_ripples_run_on_a_render_target() {
    Game::new("ripples", 64, 64).run_headless_with(1, |ctx| {
        let (heights, stones) = ripples(ctx);
        drop_stone(ctx, stones, vec2(0.5, 0.5), 1.0);
        assert!(ctx.is_live(heights));
        assert_eq!(ctx.scene3d.passes.compute.len(), 1);
        assert_eq!(ctx.scene3d.passes.compute[0].material, Some(stones));
    });
}

#[test]
#[should_panic(expected = "ripples.wgsl")]
fn compute_errors_say_which_pass() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.gfx
            .create_compute("ripples.wgsl", "fn compute(c: Cell) -> f32 { return 1.0; }");
    });
}

#[test]
fn the_guide_pond_mirrors_the_camera() {
    Game::new("pond", 64, 64).run_headless_with(0, |ctx| {
        pond(ctx);
        ctx.scene3d.camera.position = vec3(3.0, 5.0, 1.0);
        follow_reflections(ctx);
        let below = &ctx.scene3d.passes.target_cameras[0];
        assert!(ctx.is_live(below.target));
        assert_eq!(below.target.width(), 32);
        assert_eq!(below.camera.position, vec3(3.0, -5.0, 1.0));
        assert_eq!(below.clip_plane, Some(vec4(0.0, 1.0, 0.0, 0.0)));
    });
}

#[test]
fn the_guide_townsfolk_share_a_mesh_and_wear_their_own_shirts() {
    Game::new("town", 64, 64).run_headless_with(0, |ctx| {
        // A body whose top half is the shirt.
        let mut body = MeshData::cube(1.0);
        body.colors = body
            .positions
            .iter()
            .map(|p| Color::rgba(1.0, 1.0, 1.0, if p.y > 0.0 { 1.0 } else { 0.0 }))
            .collect();
        let people = townsfolk(ctx, &body);
        assert_eq!(people.len(), 3);
        let models: Vec<Model> = people.iter().map(|&e| *ctx.world.get::<Model>(e).unwrap()).collect();
        assert!(models.iter().all(|m| m.mesh == models[0].mesh), "one mesh");
        assert_eq!(models[1].color, Color::hex(0x2874A6));
    });
}

#[test]
fn the_guide_inventory_draws_one_icon_per_item() {
    Game::new("bag", 64, 64).run_headless_with(0, |ctx| {
        let white = ctx.gfx.default_material();
        let sword = ctx.gfx.create_mesh(&MeshData::cube(1.0), white);
        let shield = ctx.gfx.create_mesh(&MeshData::sphere(0.5, 8), white);
        let icons = inventory_slots(ctx, &[sword, shield]);
        assert_eq!(icons.len(), 2);
        assert!(icons.iter().all(|i| ctx.is_live(*i) && i.width() == 64));
        assert_ne!(icons[0], icons[1]);
        assert!(ctx.world.is_empty(), "nothing is spawned for an icon");
        assert!(ctx.scene3d.passes.target_cameras.is_empty(), "nor a target camera");
    });
}

#[test]
fn the_guide_security_screen_sees_only_the_vault_in_green() {
    Game::new("vault", 64, 64).run_headless_with(0, |ctx| {
        let screen = security_screen(ctx);
        assert!(ctx.is_live(screen));
        assert_eq!(screen.width(), 256);
        let camera = &ctx.scene3d.passes.target_cameras[0];
        assert_eq!(camera.cull_box, Some((vec3(-4.0, 0.0, -12.0), vec3(4.0, 3.0, -6.0))));
        assert_eq!(camera.clear, Some(Color::BLACK));
        assert_eq!(camera.effects.len(), 1);
        assert!(ctx.scene3d.passes.effects.is_empty(), "the main view keeps its own");
    });
}

#[test]
#[should_panic(expected = "render target size must not be zero")]
fn render_targets_need_a_size() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.gfx.create_render_target(0, 16);
    });
}

#[test]
#[should_panic(expected = "not updated with pixels")]
fn render_targets_take_no_pixels() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let target = ctx.gfx.create_render_target(1, 1);
        ctx.gfx.update_texture(target.texture(), &[0; 4]);
    });
}

#[test]
fn the_guide_effect_is_added_once() {
    let mut effects = Vec::new();
    Game::new("dive", 64, 64).run_headless_with(2, |ctx| {
        dive(ctx);
        effects = ctx.scene3d.passes.effects.clone();
    });
    assert_eq!(effects.len(), 1);
    assert!(effects[0].material.is_some());
}

#[test]
fn effect_errors_say_which_effect() {
    let err = std::panic::catch_unwind(|| {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let _ = ctx
                .gfx
                .create_effect("broken.wgsl", "fn effect(p: Pixel) -> vec3<f32> { return p; }");
        });
    })
    .unwrap_err();
    let message = err.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(message.contains("broken.wgsl"), "{message}");
}

#[test]
fn effects_read_every_pixel_field() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let all = ctx.gfx.create_effect(
            "all.wgsl",
            "fn effect(p: Pixel) -> vec3<f32> {
                let far = select(p.distance, 0.0, p.sky);
                let near = scene_color(p.screen + vec2<f32>(1.0, 0.0));
                return p.color + near * 0.1 + p.world * 0.0 + vec3<f32>(p.uv, far * material.custom[0].x);
            }",
        );
        assert_ne!(
            all,
            ctx.gfx
                .create_effect("other.wgsl", "fn effect(p: Pixel) -> vec3<f32> { return p.color; }")
        );
    });
}

#[test]
fn texture_arrays_hold_one_image_per_layer() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let red = [255, 0, 0, 255].repeat(4);
        let blue = [0, 0, 255, 255].repeat(4);
        let tints = ctx.gfx.create_texture_array(2, 2, &[&red, &blue], TextureKind::Color);
        assert_eq!((tints.width(), tints.height(), tints.layers()), (2, 2, 2));
        let wind = ctx.gfx.create_shader(
            "layers.wgsl",
            "fn surface(s: Surface) -> Surface { var o = s; o.albedo = textureSample(custom_array0, material_sampler, s.uv, 1).rgb; return o; }",
        );
        let mut custom_arrays = [None; 3];
        custom_arrays[0] = Some(tints);
        let _ = ctx.gfx.create_material(MaterialDesc::default().with_shader(wind).with_custom_arrays(custom_arrays));
    });
}

#[test]
#[should_panic(expected = "layer 1 of a 2 x 2 texture array needs 16 bytes")]
fn texture_array_layers_are_all_one_size() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let _ = ctx
            .gfx
            .create_texture_array(2, 2, &[&[0; 16], &[0; 12]], TextureKind::Data);
    });
}

#[test]
fn terrain_materials_check_their_layers() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let image = [128u8; 16];
        let five = ctx.gfx.create_texture_array(2, 2, &[&image[..]; 5], TextureKind::Color);
        let one_weight = ctx.gfx.create_texture_array(2, 2, &[&image], TextureKind::Data);
        let two_weights = ctx.gfx.create_texture_array(2, 2, &[&image[..]; 2], TextureKind::Data);
        let nine = ctx.gfx.create_texture_array(2, 2, &[&image[..]; 9], TextureKind::Color);
        let desc = |layers, weights| TerrainMaterialDesc::new(layers, weights, Vec2::ZERO, vec2(10.0, 10.0));
        let err = |ctx: &mut Ctx, d: TerrainMaterialDesc| {
            let e = ctx.gfx.try_create_terrain_material(&d).unwrap_err();
            assert_eq!(e.kind(), ErrorKind::Invalid);
            e.message().to_string()
        };
        assert!(err(ctx, desc(five, one_weight)).contains("need 2 weight images"));
        assert!(err(ctx, desc(nine, two_weights)).contains("at most 8 layers"));
        let mut no_size = desc(five, two_weights);
        no_size.weights_size = Vec2::ZERO;
        assert!(err(ctx, no_size).contains("size must be above 0"));
        let few_normals = desc(five, two_weights).with_normals(one_weight);
        assert!(err(ctx, few_normals).contains("need 5 normal maps"));
        // Two terrain materials share the one built-in shader.
        let a = ctx.gfx.create_terrain_material(&desc(five, two_weights));
        let b = ctx.gfx.create_terrain_material(&desc(five, two_weights));
        assert_ne!(a, b);
    });
}

#[test]
#[should_panic(expected = "size must be above 0")]
fn terrain_tiles_need_a_size() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let white = ctx.gfx.default_material();
        let _ = ctx.gfx.create_terrain_tile(&[0.0; 4], 0.0, white);
    });
}

#[test]
fn transforms_are_reflected_as_json() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let e = ctx.world.spawn((Transform::at(vec3(1.0, 2.0, 3.0)).scaled(2.0),));
        let json = ctx.world.get_json(e, "Transform3D").unwrap();
        assert_eq!(json["position"], serde_json::json!([1.0, 2.0, 3.0]));
        assert_eq!(json["scale"], serde_json::json!([2.0, 2.0, 2.0]));
        ctx.world
            .set_json(e, "Transform3D", serde_json::json!({"position": [0.0, 5.0, 0.0]}))
            .unwrap();
        assert_eq!(ctx.world.get::<Transform>(e).unwrap().position, vec3(0.0, 5.0, 0.0));
    });
}

// ANCHOR: streaming
/// Ground that loads around the camera: tiles 128 m wide within 600 m,
/// built on worker threads, freed past 800 m, and coarse far ground
/// beyond them.
struct Ground {
    cells: ponko::streaming::CellStreamer,
    tiles: std::collections::HashMap<(i32, i32), Tile>,
    material: Material,
    far: FarTerrain,
}

enum Tile {
    Building(ponko::streaming::Job<TerrainTileData>),
    Live(Entity, TerrainTile),
}

fn hill(x: f32, z: f32) -> f32 {
    (x * 0.01).sin() * (z * 0.013).cos() * 20.0
}

impl Ground {
    fn new(material: Material) -> Self {
        // The far ground: 8 km around the start, a height every 32 m.
        let n = 257;
        let heights: Vec<f32> = (0..n * n)
            .map(|i| hill(-4096.0 + (i % n) as f32 * 32.0, -4096.0 + (i / n) as f32 * 32.0))
            .collect();
        Self {
            cells: ponko::streaming::CellStreamer::new(128.0, 600.0, 800.0),
            tiles: Default::default(),
            material,
            far: FarTerrain::new(&heights, n, vec2(-4096.0, -4096.0), 32.0, 128.0, material),
        }
    }

    /// Every frame: start up to 4 tiles, drop the far ones, and put up to
    /// 2 finished ones in the world.
    fn update(&mut self, ctx: &mut Ctx) {
        self.cells.update(ctx.scene3d.camera.position, 4);
        for &cell in self.cells.to_load() {
            let corner = self.cells.corner(cell);
            let job = ponko::streaming::Job::spawn(move || {
                // 65 x 65 heights, 2 m apart.
                let heights: Vec<f32> = (0..65 * 65)
                    .map(|i| hill(corner.x + (i % 65) as f32 * 2.0, corner.z + (i / 65) as f32 * 2.0))
                    .collect();
                TerrainTileData::new(&heights, 128.0)
            });
            self.tiles.insert(cell, Tile::Building(job));
        }
        for cell in self.cells.to_drop() {
            if let Some(Tile::Live(entity, tile)) = self.tiles.remove(cell) {
                ctx.world.despawn(entity);
                ctx.free(tile);
                self.far.uncut(*cell);
            }
        }
        let mut uploads = 0;
        for (&cell, tile) in &mut self.tiles {
            if let Tile::Building(job) = tile
                && uploads < 2
                && let Some(data) = job.take()
            {
                let made = ctx.gfx.upload_terrain_tile(&data, self.material);
                let entity = ctx.world.spawn((Transform::at(self.cells.corner(cell)), made));
                *tile = Tile::Live(entity, made);
                // Shown now: cut the far ground away under it.
                self.far.cut(cell);
                uploads += 1;
            }
        }
        self.far.update(ctx);
    }
}
// ANCHOR_END: streaming

#[test]
fn the_guide_ground_streams_in_and_out() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mut ground = Ground::new(material);
        let live = |g: &Ground| g.tiles.values().filter(|t| matches!(t, Tile::Live(..))).count();
        // Until everything around the start is in.
        for _ in 0..10_000 {
            ground.update(ctx);
            if ground.tiles.len() == ground.cells.loaded_count()
                && live(&ground) == ground.tiles.len()
                && ground.cells.to_load().is_empty()
            {
                break;
            }
            std::thread::yield_now();
        }
        let first = live(&ground);
        assert!(first > 20, "{first} tiles");
        assert!(
            ground.cells.loaded().all(|c| ground.far.is_cut(c)),
            "far ground cut under every tile"
        );
        assert_eq!(ground.far.mesh_count(), 16);
        // Far away: the old tiles are freed.
        ctx.scene3d.camera.position = vec3(10_000.0, 0.0, 0.0);
        ground.update(ctx);
        assert_eq!(ground.cells.to_drop().len(), first);
        assert!(ground.tiles.keys().all(|&(x, _)| x > 50));
        assert!(!ground.far.is_cut((0, 0)), "filled in again behind");
    });
}

#[test]
fn models_of_loaded_meshes_save_and_load_by_file_name() {
    let temp = TempAsset::new("three-scene.json");
    let file = temp.name();
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let house = ctx.gfx.load_mesh("models/house.glb");
        let red = Color::rgb(1.0, 0.0, 0.0);
        let e = ctx
            .world
            .spawn((Transform::at(vec3(1.0, 2.0, 3.0)), Model::new(house).with_color(red)));
        assert_eq!(ctx.world.get_json(e, "Model").unwrap()["mesh"], "models/house.glb");
        let white = ctx.gfx.default_material();
        let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), white);
        ctx.world.spawn((Transform::default(), Model::new(cube)));
        ctx.save_scene(file).unwrap();
    });
    let result = std::panic::catch_unwind(|| {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            ctx.load_scene(file).unwrap();
            let house = ctx.gfx.load_mesh("models/house.glb");
            let models: Vec<(Transform, Model)> = ctx
                .world
                .query::<(&Transform, &Model)>()
                .iter()
                .map(|(t, m)| (*t, *m))
                .collect();
            assert_eq!(models.len(), 1, "the made-in-code cube has no file to name");
            assert_eq!(models[0].1.mesh, house, "loaded with the scene");
            assert_eq!(models[0].1.color, Color::rgb(1.0, 0.0, 0.0));
            assert_eq!(models[0].0.position, vec3(1.0, 2.0, 3.0));
        });
    });
    drop(temp);
    result.unwrap();
}

// ANCHOR: model_material
/// One uploaded ball in three looks, and a house with only its roof changed.
fn recolored(ctx: &mut Ctx, house: Mesh, gold: Material, rust: Material) {
    let ball = ctx.gfx.create_plain_mesh(&MeshData::sphere(0.5, 32));
    let at = |x: f32| Transform::at(vec3(x, 0.0, 0.0));
    ctx.world.spawn((at(0.0), Model::new(ball))); // plain white
    ctx.world.spawn((at(1.0), Model::new(ball), ModelMaterial(gold)));
    ctx.world.spawn((at(2.0), Model::new(ball), ModelMaterial(rust)));
    // The roof only; the walls keep the material from the file.
    ctx.world.spawn((
        at(6.0),
        Model::new(house),
        ponko::render::ModelMaterials::new(&[("roof", rust)]),
    ));
}
// ANCHOR_END: model_material

// ANCHOR: masked_tint
/// Townsfolk from one mesh and one material, each in a shirt of their
/// own: the body's vertex colours mark the shirt with alpha 1 and the
/// rest with alpha 0, so the model's colour tints only the shirt.
fn townsfolk(ctx: &mut Ctx, body: &MeshData) -> Vec<Entity> {
    let cloth = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::WHITE).with_masked_tint(true));
    let person = ctx.gfx.create_mesh(body, cloth);
    let shirts = [Color::hex(0xB03A2E), Color::hex(0x2874A6), Color::hex(0x239B56)];
    let mut people = Vec::new();
    for (i, shirt) in shirts.into_iter().enumerate() {
        let at = Transform::at(vec3(i as f32 * 1.5, 0.0, 0.0));
        people.push(ctx.world.spawn((at, Model::new(person).with_color(shirt))));
    }
    people
}
// ANCHOR_END: masked_tint

// ANCHOR: stencil
/// Crossing glass strips that blend once where they overlap, and a crate
/// with an outline only around it.
fn stencil_effects(ctx: &mut Ctx) {
    use ponko::render::{Blend, Stencil};
    let glass = ctx.gfx.create_material(
        MaterialDesc::color(Color::rgba(0.3, 0.7, 1.0, 0.45))
            .with_blend(Blend::Transparent)
            .with_stencil(Stencil::once(1)),
    );
    let strip = ctx.gfx.create_mesh(&MeshData::cube(1.0), glass);
    for scale in [vec3(3.0, 0.5, 0.05), vec3(0.5, 3.0, 0.05)] {
        ctx.world.spawn((
            Transform {
                scale,
                ..Transform::at(vec3(-3.0, 1.0, 0.0))
            },
            Model::new(strip),
        ));
    }
    // The crate marks the stencil; its larger copy draws after it (order 1),
    // only where the crate didn't.
    let wood = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::hex(0xB07A45)).with_stencil(Stencil::mark(2)));
    let glow = ctx.gfx.create_material(
        MaterialDesc::color(Color::BLACK)
            .with_emissive(Color::hex(0xFFD040))
            .with_stencil(Stencil::outside(2).with_order(1)),
    );
    let body = ctx.gfx.create_mesh(&MeshData::cube(1.4), wood);
    let outline = ctx.gfx.create_mesh(&MeshData::cube(1.55), glow);
    ctx.world.spawn((Transform::default(), Model::new(body)));
    ctx.world.spawn((Transform::default(), Model::new(outline)));
}
// ANCHOR_END: stencil

#[test]
fn stencil_materials_are_made_headless() {
    Game::new("t", 1, 1).run_headless_with(2, |ctx| {
        let before = ctx.live_counts().materials;
        stencil_effects(ctx);
        assert_eq!(ctx.live_counts().materials, before + 3);
        assert_eq!(ctx.world.query::<&Model>().iter().count(), 4);
    });
}

#[test]
fn one_plain_mesh_is_drawn_in_each_models_material() {
    Game::new("t", 1, 1).run_headless_with(2, |ctx| {
        let gold = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0xFFC83D)));
        let rust = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x8A4B2A)));
        let house = ctx.gfx.load_mesh("models/house.glb");
        ctx.gfx.default_material();
        let (before, materials) = (ctx.live_counts().meshes, ctx.live_counts().materials);
        recolored(ctx, house, gold, rust);
        // Three balls and three looks from one uploaded mesh, which has the
        // default material: no new one is made for it.
        assert_eq!(ctx.live_counts().meshes, before + 1);
        assert_eq!(ctx.live_counts().materials, materials);
        assert_eq!(ctx.world.query::<(&Model, &ModelMaterial)>().iter().count(), 2);
        let listed: Vec<_> = ctx
            .world
            .query::<&ponko::render::ModelMaterials>()
            .iter()
            .flat_map(|m| m.parts().collect::<Vec<_>>())
            .collect();
        assert_eq!(listed, vec![(ponko::render::ModelPart::from("roof"), rust)]);
        // Bad data is an error before anything is made.
        let mut broken = MeshData::cube(1.0);
        broken.indices.pop();
        let e = ctx.gfx.try_create_plain_mesh(&broken).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Invalid);
        assert!(e.to_string().contains("create_plain_mesh: 35 indices"), "{e}");
        assert_eq!(ctx.live_counts().meshes, before + 1);
    });
}

#[test]
fn model_material_overrides_save_and_load_by_file_and_material_name() {
    let temp = TempAsset::new("material-scene.json");
    let file = temp.name();
    let house_file = "models/house.glb"; // part 0 "walls", part 1 "roof"
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let house = ctx.gfx.load_mesh(house_file);
        let (walls, roof) = (
            ctx.gfx.loaded_materials("walls")[0].0,
            ctx.gfx.loaded_materials("roof")[0].0,
        );
        let at = |x: f32| Transform::at(vec3(x, 0.0, 0.0));
        let all_roof = ctx.world.spawn((at(1.0), Model::new(house), ModelMaterial(roof)));
        let swapped = ctx.world.spawn((
            at(2.0),
            Model::new(house),
            ponko::render::ModelMaterials::new(&[(1, walls), (0, roof)]),
        ));
        // A material made in code has no file to name: not saved.
        let paint = ctx.gfx.create_material(MaterialDesc::color(Color::rgb(1.0, 0.0, 0.0)));
        let painted = ctx.world.spawn((
            at(3.0),
            Model::new(house),
            ModelMaterial(paint),
            ponko::render::ModelMaterials::new(&[(0, roof), (1, paint)]),
        ));
        assert_eq!(
            ctx.world.get_json(all_roof, "ModelMaterial").unwrap(),
            serde_json::json!({ "mesh": house_file, "material": "roof" })
        );
        assert_eq!(
            ctx.world.get_json(swapped, "ModelMaterials").unwrap(),
            serde_json::json!({ "parts": [
                { "part": 0, "mesh": house_file, "material": "roof" },
                { "part": 1, "mesh": house_file, "material": "walls" },
            ] })
        );
        assert!(ctx.world.get_json(painted, "ModelMaterial").is_err());
        assert!(ctx.world.get_json(painted, "ModelMaterials").is_err());
        ctx.save_scene(file).unwrap();
    });
    let result = std::panic::catch_unwind(|| {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            // The scene names the file, so loading it loads the materials.
            ctx.load_scene(file).unwrap();
            let (walls, roof) = (
                ctx.gfx.loaded_materials("walls")[0].0,
                ctx.gfx.loaded_materials("roof")[0].0,
            );
            let mut got: Vec<(f32, Option<ModelMaterial>, Option<ponko::render::ModelMaterials>)> = ctx
                .world
                .query::<(
                    &Transform,
                    &Model,
                    Option<&ModelMaterial>,
                    Option<&ponko::render::ModelMaterials>,
                )>()
                .iter()
                .map(|(t, _, m, parts)| (t.position.x, m.copied(), parts.cloned()))
                .collect();
            got.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(
                got,
                vec![
                    (1.0, Some(ModelMaterial(roof)), None),
                    (
                        2.0,
                        None,
                        Some(ponko::render::ModelMaterials::new(&[(0, roof), (1, walls)]))
                    ),
                    (3.0, None, None),
                ]
            );

            // By number in the file, and the errors name what's wrong.
            let e = ctx.world.spawn((Transform::default(),));
            let by_number = serde_json::json!({ "mesh": house_file, "material": 0 });
            ctx.world.set_json(e, "ModelMaterial", by_number).unwrap();
            assert_eq!(ctx.world.get::<ModelMaterial>(e), Some(&ModelMaterial(walls)));
            let unknown = serde_json::json!({ "mesh": house_file, "material": "door" });
            let err = ctx.world.set_json(e, "ModelMaterial", unknown).unwrap_err().to_string();
            assert!(
                err.contains("has no material \"door\"") && err.contains("\"walls\", \"roof\""),
                "{err}"
            );
            let unloaded = serde_json::json!({ "parts": [{ "part": 0, "mesh": "nope.glb", "material": 0 }] });
            let err = ctx
                .world
                .set_json(e, "ModelMaterials", unloaded)
                .unwrap_err()
                .to_string();
            assert!(err.contains("ctx.gfx.load_mesh(\"nope.glb\")"), "{err}");

            // A freed material is no longer named.
            ctx.free(roof);
            let again = serde_json::json!({ "mesh": house_file, "material": "roof" });
            assert!(ctx.world.set_json(e, "ModelMaterial", again).is_err());
        });
    });
    drop(temp);
    result.unwrap();
}

#[test]
fn models_name_meshes_that_must_be_files() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let e = ctx.world.spawn((Transform::default(),));
        let err = ctx
            .world
            .set_json(e, "Model", serde_json::json!({ "color": Color::WHITE }));
        assert!(err.unwrap_err().to_string().contains("\"mesh\""));
        let err = ctx
            .world
            .set_json(e, "Model", serde_json::json!({ "mesh": "nope.glb" }));
        assert!(err.unwrap_err().to_string().contains("ctx.gfx.load_mesh(\"nope.glb\")"));
    });
}

#[test]
fn occlusion_culling_is_off_until_turned_on() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        assert!(!ctx.scene3d.camera.occlusion_culling);
        // ANCHOR: occlusion
        // A town or a forest: skip what houses, hills and trunks hide.
        ctx.scene3d.camera.occlusion_culling = true;
        // ANCHOR_END: occlusion
        // Headless, there's no depth to cull with: everything in view is drawn.
        let white = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), white);
        ctx.world.spawn((Transform::default(), Model::new(mesh)));
        ctx.scene3d.camera.position = vec3(0.0, 0.0, 5.0);
        ctx.scene3d.camera.look_at(Vec3::ZERO);
        assert_eq!(ctx.perf.render_stats().occluded, 0);
    });
}

#[test]
fn a_three_color_ambient_is_set_on_the_flat_sky() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        assert_eq!(ctx.scene3d.sky.equator_color, None);
        // ANCHOR: trilight
        // A flat sky (no atmosphere): a blue sky, a green-grey horizon and brown ground.
        ctx.scene3d.sky.atmosphere = false;
        ctx.scene3d.sky.sky_color = Color::hex(0x8FB3D9);
        ctx.scene3d.sky.equator_color = Some(Color::hex(0x8C9A86));
        ctx.scene3d.sky.ground_color = Color::hex(0x4D4135);
        // ANCHOR_END: trilight
        assert!(ctx.scene3d.sky.equator_color.is_some());
    });
}

#[test]
fn lod_groups_pick_levels_by_screen_height() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let white = ctx.gfx.default_material();
        let high = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 32), white);
        let low = ctx.gfx.create_mesh(&MeshData::cube(2.0), white);
        // ANCHOR: lod
        // A 2 m object: the sphere until it's 25% of the screen's height,
        // the cube down to 3%, then nothing. The sphere crossfades into the
        // cube over the top quarter of its range.
        let group = LodGroup::new(
            2.0,
            vec![
                LodLevel::new(0.25, vec![LodRenderer::new(high)]).with_fade(0.25),
                LodLevel::new(0.03, vec![LodRenderer::new(low)]),
            ],
        );
        let e = ctx.world.spawn((Transform::default(), group));
        // Lower quality: drop detail at 70% of the distance.
        ctx.scene3d.lod.bias = 0.7;
        // ANCHOR_END: lod
        let group = ctx.world.get::<LodGroup>(e).unwrap().clone();
        let at = |ctx: &mut Ctx, d: f32| {
            ctx.scene3d.camera.position = vec3(0.0, 0.0, d);
            ctx.scene3d.camera.look_at(Vec3::ZERO);
            group.pick_for(&Transform::default(), &ctx.scene3d.camera, &ctx.scene3d.lod)
        };
        ctx.scene3d.lod.bias = 1.0;
        assert_eq!(at(ctx, 2.0), LodPick::Level(0));
        assert_eq!(at(ctx, 10.0), LodPick::Level(1));
        assert_eq!(at(ctx, 100.0), LodPick::Culled);
        assert!(matches!(
            at(ctx, 6.4),
            LodPick::Fade {
                from: 0,
                to: Some(1),
                ..
            }
        ));
        // A distance to the screen height and back.
        let fov = ctx.scene3d.camera.fov_y;
        let d = LodGroup::distance_at(2.0, 0.25, fov);
        assert!((LodGroup::screen_height_at(2.0, d, fov) - 0.25).abs() < 1e-5);
        ctx.scene3d.lod.bias = 0.7;
        assert_eq!(at(ctx, 5.0), LodPick::Level(1), "the bias drops detail sooner");
    });
}

#[test]
fn lod_groups_of_loaded_meshes_save_and_load_by_file_name() {
    let temp = TempAsset::new("lod-scene.json");
    let file = temp.name();
    let group = |house: Mesh| {
        LodGroup::new(
            8.0,
            vec![
                LodLevel::new(0.3, vec![LodRenderer::new(house).with_color(Color::rgb(1.0, 0.0, 0.0))]).with_fade(0.2),
                LodLevel::new(
                    0.05,
                    vec![LodRenderer::new(house).with_offset(Transform::at(vec3(0.0, 1.0, 0.0)))],
                )
                .with_shadow(LodShadow::Casters(vec![])),
            ],
        )
        .with_center(vec3(0.0, 4.0, 0.0))
    };
    Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
        let house = ctx.gfx.load_mesh("models/house.glb");
        ctx.world.spawn((Transform::at(vec3(1.0, 2.0, 3.0)), group(house)));
        // A group with a mesh made in code has no file to name: not saved.
        let white = ctx.gfx.default_material();
        let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), white);
        ctx.world.spawn((
            Transform::default(),
            LodGroup::new(1.0, vec![LodLevel::new(0.1, vec![LodRenderer::new(cube)])]),
        ));
        ctx.save_scene(file).unwrap();
    });
    let result = std::panic::catch_unwind(move || {
        Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
            ctx.load_scene(file).unwrap();
            let house = ctx.gfx.load_mesh("models/house.glb");
            let groups: Vec<LodGroup> = ctx.world.query::<&LodGroup>().iter().cloned().collect();
            assert_eq!(groups, vec![group(house)], "loaded with the scene, its mesh with it");
        });
    });
    drop(temp);
    result.unwrap();
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let e = ctx.world.spawn((Transform::default(),));
        let level = serde_json::json!({ "levels": [{ "screen_height": 0.1, "renderers": [{ "mesh": "nope.glb" }] }] });
        let err = ctx.world.set_json(e, "LodGroup", level);
        assert!(err.unwrap_err().to_string().contains("ctx.gfx.load_mesh(\"nope.glb\")"));
    });
}

#[test]
fn temporal_antialiasing_is_a_setting_and_can_forget_its_history() {
    Game::new("taa settings", 64, 64).run_headless_with(1, |ctx| {
        assert_eq!(ctx.scene3d.post.taa_sharpness, 0.25);
        // ANCHOR: taa
        ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa;
        ctx.scene3d.post.taa_sharpness = 0.3; // it softens the image a little
        // After teleporting the camera (or an object), forget the old view:
        ctx.scene3d.camera.position = vec3(400.0, 3.0, 0.0);
        ctx.gfx.reset_temporal_history();
        // ANCHOR_END: taa
        assert_eq!(ctx.scene3d.post.anti_aliasing, AntiAliasing::Taa);
    });
}

#[test]
fn one_teleported_model_drops_only_its_own_motion() {
    Game::new("reset motion", 64, 64).run_headless_with(1, |ctx| {
        ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa;
        let hero = ctx.world.spawn((Transform::default(),));
        // ANCHOR: reset_motion
        // Teleport one object: only its motion is dropped, the rest of the
        // picture keeps its temporal history.
        ctx.world.get_mut::<Transform>(hero).unwrap().position = vec3(100.0, 0.0, 0.0);
        ctx.gfx.reset_motion(hero);
        // ANCHOR_END: reset_motion
        // Many in one frame are fine: past a limit the whole history resets.
        for _ in 0..10_000 {
            ctx.gfx.reset_motion(hero);
        }
    });
}

#[test]
fn ao_and_aa_settings_start_as_high_and_can_be_set() {
    Game::new("post settings", 64, 64).run_headless_with(0, |ctx| {
        // Multisampling smooths the edges; the occlusion is the cheap kind.
        assert_eq!(ctx.scene3d.post.anti_aliasing, AntiAliasing::None);
        assert!(ctx.scene3d.post.ambient_occlusion.enabled);
        assert!(ctx.scene3d.post.ao_half_resolution && !ctx.scene3d.post.ao_temporal);
        // ANCHOR: ao_aa
        ctx.scene3d.post.ao_half_resolution = true;
        ctx.scene3d.post.ao_temporal = true;
        ctx.scene3d.post.ambient_occlusion = AmbientOcclusion {
            enabled: true,
            radius: 1.5,
            intensity: 1.0,
            slices: 3,
            steps: 6,
        };
        ctx.scene3d.post.contact_shadows = 0.3; // small, sharp sun shadows under feet and props
        ctx.scene3d.post.anti_aliasing = AntiAliasing::Smaa;
        // ANCHOR_END: ao_aa
        assert_eq!(ctx.scene3d.post.ambient_occlusion.radius, 1.5);
        assert_eq!(ctx.scene3d.post.contact_shadows, 0.3);
    });
}

#[test]
fn screen_space_reflections_are_on_for_smooth_surfaces() {
    Game::new("ssr settings", 64, 64).run_headless_with(0, |ctx| {
        assert_eq!((ctx.scene3d.post.ssr, ctx.scene3d.post.ssr_max_distance), (1.0, 30.0));
        // ANCHOR: ssr
        // Wet streets and polished floors reflect what's on screen.
        ctx.scene3d.post.ssr = 1.0; // the default; 0 turns them off
        ctx.scene3d.post.ssr_max_distance = 40.0; // world units along the reflected ray
        ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa; // smooths their grain
        // Glossy surfaces blur it: full strength up to roughness 0.35, gone by 0.6.
        let wet = MaterialDesc::color(Color::rgb(0.2, 0.2, 0.22)).with_roughness(0.1);
        // ANCHOR_END: ssr
        assert_eq!(
            (ctx.scene3d.post.ssr, ctx.scene3d.post.ssr_max_distance, wet.roughness),
            (1.0, 40.0, 0.1)
        );
        ctx.scene3d.set_quality(GraphicsQuality::Medium);
        assert_eq!(ctx.scene3d.post.ssr, 0.0, "medium turns them off");
        ctx.scene3d.set_quality(GraphicsQuality::High);
        assert_eq!(ctx.scene3d.post.ssr, 1.0, "high turns them on");
        assert!(!ctx.scene3d.post.ssr_thin_objects, "high leaves thin objects off");
        ctx.scene3d.set_quality(GraphicsQuality::Ultra);
        assert!(ctx.scene3d.post.ssr_thin_objects, "ultra turns them on");
        // ANCHOR: ssr_thin
        // Without TAA: railings, cables and poles stay whole in reflections.
        ctx.scene3d.post.anti_aliasing = AntiAliasing::Smaa;
        ctx.scene3d.post.ssr_thin_objects = true; // 0.2 ms and more at 1440p; only Ultra has it on
        // ANCHOR_END: ssr_thin
        assert_eq!(ctx.scene3d.quality(), Some(GraphicsQuality::Ultra));
        ctx.scene3d.post.ssr_thin_objects = false;
        assert_eq!(ctx.scene3d.quality(), None, "custom without them");
        ctx.scene3d.set_quality(GraphicsQuality::Ultra);
        assert!(!ctx.scene3d.post.ssr_transparent, "no preset turns them on");
        // ANCHOR: ssr_transparent
        // Water and glass reflect the scene too (each such pixel marches its own ray).
        ctx.scene3d.post.ssr_transparent = true;
        let pond = MaterialDesc::color(Color::rgba(0.2, 0.35, 0.4, 0.6))
            .with_roughness(0.05)
            .with_blend(Blend::Transparent);
        // ANCHOR_END: ssr_transparent
        assert_eq!(pond.blend, Blend::Transparent);
        assert_eq!(
            ctx.scene3d.quality(),
            Some(GraphicsQuality::Ultra),
            "a preset leaves them as they are"
        );
    });
}

#[test]
fn a_render_scale_below_one_is_rebuilt_over_frames_unless_asked_otherwise() {
    Game::new("upscaler settings", 64, 64).run_headless_with(0, |ctx| {
        use ponko::render::Upscaler;
        // ANCHOR: upscaler
        // Two thirds of the pixels across, rebuilt to the window's resolution over frames.
        ctx.scene3d.post.render_scale = 0.67;
        // ANCHOR_END: upscaler
        assert_eq!(ctx.scene3d.post.upscaler, Upscaler::Temporal);
        for weak in [GraphicsQuality::Minimal, GraphicsQuality::Low] {
            ctx.scene3d.set_quality(weak);
            assert_eq!(
                ctx.scene3d.post.upscaler,
                Upscaler::Bilinear,
                "the cheapest on the weakest"
            );
        }
        let back = ponko::d3::Post::lerp(&ctx.scene3d.post, &ponko::d3::Post::default(), 0.25);
        assert_eq!(back.upscaler, Upscaler::Bilinear, "a choice switches halfway");
    });
}

#[test]
fn global_illumination_is_on_from_high_up() {
    Game::new("gi settings", 64, 64).run_headless_with(0, |ctx| {
        assert!(ctx.scene3d.lighting.gi.enabled, "what a game starts with");
        // ANCHOR: gi
        // Sunlight bounces off walls and floors onto other surfaces.
        ctx.scene3d.lighting.gi = GlobalIllumination {
            enabled: true,
            extent: vec3(48.0, 16.0, 48.0), // the probe grid around the camera
            spacing: 2.0,                   // a probe every 2 world units
            probes_per_frame: 4,            // how many look around each frame
            intensity: 1.0,
            reach: 48.0,      // how far the light goes on, coarser, past the grid
            sky_indoors: 0.0, // how much of the sky's light is in closed rooms too
        };
        // ANCHOR_END: gi
        assert_eq!(ctx.scene3d.lighting.gi.probe_counts(), [25, 9, 25]);
        for quality in GraphicsQuality::ALL {
            ctx.scene3d.set_quality(quality);
            let on = quality >= GraphicsQuality::High;
            assert_eq!(ctx.scene3d.lighting.gi.enabled, on, "{quality:?}");
        }
        assert_eq!(
            ctx.scene3d.lighting.gi.extent,
            vec3(48.0, 16.0, 48.0),
            "and keeps the rest"
        );
    });
}

#[test]
fn baked_lighting_lights_the_models_it_was_baked_for() {
    Game::new("baked lighting", 64, 64).run_headless_with(0, |ctx| {
        bake_a_wall(ctx).expect("bakes");
    });
}

fn bake_a_wall(ctx: &mut Ctx) -> Result<(), Error> {
    ctx.scene3d.lighting.sun_direction = vec3(-1.0, -1.0, 0.2);
    // ANCHOR: baked
    // Offline (a tool, a build step): the static models and the lights.
    let mut floor = MeshData::plane(8.0);
    let mut wall = MeshData::cube(1.0);
    for p in &mut wall.positions {
        *p *= vec3(0.3, 3.0, 8.0); // a wall 0.3 thick, 3 high, 8 long
    }
    for mesh in [&mut floor, &mut wall] {
        mesh.generate_lightmap_uvs(4.0); // or a glTF file's second UV set
    }
    let red = MaterialDesc::color(Color::rgb(0.9, 0.1, 0.1));
    let mut scene = LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
    scene.add(BakeModel::new(&floor, Mat4::IDENTITY)); // entry 0
    let at = Mat4::from_translation(vec3(-2.0, 1.5, 0.0));
    scene.add(BakeModel::new(&wall, at).with_material(&red)); // entry 1
    scene.add_lights_from(&mut ctx.world);
    let settings = LightBakeSettings::default().with_texels_per_unit(4.0);
    let baked = bake_lighting(&scene, &settings.with_samples(32))?;
    let bytes = baked.to_bytes(); // save them with the level

    // In the game: the same models, each with its entry's lightmap.
    let baked = BakedLighting::from_bytes(&bytes)?;
    let floor_material = ctx.gfx.create_material(MaterialDesc::default());
    let floor_mesh = ctx.gfx.create_mesh(&floor, floor_material);
    let floor_lightmap = baked.lightmap(0).expect("entry 0 is lightmapped");
    ctx.world
        .spawn((Transform::default(), Model::new(floor_mesh), floor_lightmap));
    let wall_material = ctx.gfx.create_material(red);
    let wall_mesh = ctx.gfx.create_mesh(&wall, wall_material);
    let wall_lightmap = baked.lightmap(1).expect("entry 1 is lightmapped");
    ctx.world.spawn((
        Transform::at(vec3(-2.0, 1.5, 0.0)),
        Model::new(wall_mesh),
        wall_lightmap,
    ));
    ctx.gfx.set_baked_lighting(Some(&baked))?; // None turns it off
    // ANCHOR_END: baked
    assert_eq!(baked.pages(), 1);
    assert!(
        baked.probe_light(vec3(1.0, 1.0, 0.0), Vec3::Y).is_some(),
        "moving models get probes"
    );
    ctx.gfx.set_baked_lighting(None)?;
    Ok(())
}

#[test]
fn quality_presets_switch_at_run_time() {
    Game::new("quality", 64, 64).run_headless_with(0, |ctx| {
        // ANCHOR: quality
        // An options menu: "Auto", as every game starts ...
        ctx.scene3d.set_auto_quality();
        // ... or a preset, which from then on nothing else changes ...
        ctx.scene3d.set_quality(GraphicsQuality::Medium);
        // ... then change single settings on top of it: they are the
        // ordinary ones in ctx.scene3d.post and ctx.scene3d.lighting.
        ctx.scene3d.post.render_scale = 0.8; // draw the 3D scene at 80% and scale it up
        ctx.scene3d.post.sharpen = 0.3;
        ctx.scene3d.lighting.shadow_resolution = 4096;
        ctx.scene3d.post.ambient_occlusion.radius = 2.0;
        let preset = ctx.scene3d.quality(); // None: custom
        // ANCHOR_END: quality
        assert_eq!(preset, None);
        assert_eq!(ctx.scene3d.post.render_scale, 0.8);
        assert_eq!(ctx.scene3d.lighting.shadow_resolution, 4096);
        assert_eq!(ctx.scene3d.post.render_size((1000, 500)), (800, 400));
    });
}

/// The guide's GPU tier example: the preset for the GPU, and what a tier
/// lacks without such a GPU.
#[test]
fn quality_follows_the_gpu_tier() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        // ANCHOR: gpu_tiers
        // What the engine would guess for this GPU, without measuring.
        match ctx.gfx.gpu_capabilities() {
            Some(caps) => ctx.scene3d.set_recommended_quality(caps),
            None => ctx.scene3d.set_recommended_quality(&GpuTier::Desktop.report()), // no GPU opened (headless)
        }
        // What a weaker GPU lacks, with no such GPU at hand: the report of
        // the tier's floor, each missing feature with its fallback and reason.
        let baseline = GpuTier::Baseline.report();
        for f in baseline.features.iter().filter(|f| !f.available) {
            println!(
                "{:?}: {} ({})",
                f.feature,
                f.fallback.as_deref().unwrap_or("-"),
                f.reason.as_deref().unwrap_or("-")
            );
        }
        // ANCHOR_END: gpu_tiers
        assert_eq!(ctx.scene3d.quality(), Some(GraphicsQuality::High));
        assert!(!baseline.available(GpuFeature::Decals));
        assert_eq!(
            GpuTier::Baseline.unavailable_features(),
            [
                GpuFeature::Timestamps,
                GpuFeature::GpuSkinning,
                GpuFeature::GlobalIllumination,
                GpuFeature::Decals,
                GpuFeature::FrameGeneration
            ]
        );
    });
}

/// The scene format the Unity importer writes for a LOD group loads.
#[test]
fn lod_groups_in_the_importers_json_shape_load() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.gfx.load_mesh("models/house.glb");
        let part = |y: f32| {
            serde_json::json!({
                "mesh": "models/house.glb",
                "offset": { "position": [0.0, y, -1.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0] },
            })
        };
        let json = serde_json::json!({
            "size": 4.0,
            "center": [0.0, 1.0, -2.0],
            "levels": [
                { "screen_height": 0.6, "fade_width": 0.25, "renderers": [part(1.0)], "shadow": "Same" },
                { "screen_height": 0.3, "fade_width": 0.0, "renderers": [part(0.0)], "shadow": { "Casters": [part(2.0)] } },
                { "screen_height": 0.1, "fade_width": 0.5, "renderers": [], "shadow": { "Casters": [] } },
            ],
        });
        let e = ctx.world.spawn((Transform::default(),));
        ctx.world.set_json(e, "LodGroup", json).unwrap();
        let group = ctx.world.get::<LodGroup>(e).unwrap();
        assert_eq!(group.levels.len(), 3);
        assert_eq!(group.levels[0].renderers[0].offset.position, vec3(0.0, 1.0, -1.0));
        assert!(matches!(&group.levels[1].shadow, LodShadow::Casters(c) if c.len() == 1));
        assert_eq!(group.center, vec3(0.0, 1.0, -2.0));
    });
}

#[test]
fn lod_hysteresis_is_a_scene_component() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let e = ctx.world.spawn((Transform::default(),));
        ctx.world.set_json(e, "LodHysteresis", serde_json::json!(0.1)).unwrap();
        assert_eq!(ctx.world.get::<LodHysteresis>(e), Some(&LodHysteresis(0.1)));
    });
}

/// What the Unity importer writes for an animated cross-fade.
#[test]
fn lod_fade_time_is_a_scene_component() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let e = ctx.world.spawn((Transform::default(),));
        ctx.world.set_json(e, "LodFadeTime", serde_json::json!(0.5)).unwrap();
        assert_eq!(
            ctx.world.get::<ponko::render::LodFadeTime>(e),
            Some(&ponko::render::LodFadeTime(0.5))
        );
        let saved = ctx.world.save().unwrap();
        ctx.world.clear();
        ctx.world.load(&saved).unwrap();
        let back = ctx.world.query::<&ponko::render::LodFadeTime>().iter().next().copied();
        assert_eq!(back, Some(ponko::render::LodFadeTime(0.5)));
    });
}

#[test]
fn shadow_only_survives_a_saved_and_loaded_world() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let body = ctx.world.spawn((Transform::default(), ponko::render::ShadowOnly));
        let plain = ctx.world.spawn((Transform::default(),));
        assert_eq!(ctx.world.get_json(body, "ShadowOnly").unwrap(), serde_json::Value::Null);
        let save = ctx.world.save().unwrap();
        ctx.world.clear();
        ctx.world.load(&save).unwrap();
        assert!(ctx.world.has::<ponko::render::ShadowOnly>(body));
        assert!(!ctx.world.has::<ponko::render::ShadowOnly>(plain));
    });
}

#[test]
fn scene_files_with_shadow_only_spawn_it() {
    let file = TempAsset::new("shadow-only-scene.json");
    let scene = serde_json::json!({
        "format": "ponko-world",
        "version": 1,
        "entities": [
            { "entity": 0, "components": {
                "Transform3D": { "position": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0] },
                "ShadowOnly": null,
            } },
        ],
        "resources": {},
    });
    file.write(&serde_json::to_string(&scene).unwrap());
    let name = file.name().to_string();
    Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
        ctx.load_scene(&name).unwrap();
        let count = ctx.world.query::<&ponko::render::ShadowOnly>().iter().count();
        assert_eq!(count, 1);
    });
}

// ANCHOR: gpu_buffers
fn gpu_particles(ctx: &mut Ctx) -> GpuBuffer {
    let items = ctx.gfx.create_gpu_buffer(128, &[]);
    let update = ctx
        .gfx
        .create_compute("particles", "fn update(i: u32) { items[i].y += frame.time.y; }");
    ctx.scene3d.passes.compute.push(ComputePass::for_buffer(update, items));
    let shader = ctx.gfx.create_shader(
        "particles",
        "fn vertex(v: Vertex) -> Vertex { var o = v; o.position += items[v.instance_index].xyz; return o; }",
    );
    let material = ctx.gfx.create_material(MaterialDesc::default().with_shader(shader));
    let mesh = ctx.gfx.create_mesh(&MeshData::cube(0.05), material);
    ctx.gfx.set_mesh_gpu_buffer(mesh, items, 128);
    // The emitter's extent around its entity, for culling.
    ctx.gfx.set_mesh_gpu_bounds(mesh, Vec3::ZERO, 20.0);
    // Each particle's own motion for TAA: the buffer keeps its last frame.
    ctx.gfx.set_gpu_buffer_motion(items, true);
    ctx.world.spawn((Transform::default(), Model::new(mesh)));
    items
}
// ANCHOR_END: gpu_buffers
#[test]
fn gpu_buffers_support_headless_setup_and_writes() {
    Game::new("buffers", 1, 1).run_headless_with(1, |ctx| {
        let b = gpu_particles(ctx);
        assert_eq!(ctx.gfx.gpu_buffer_len(b), Some(128));
        ctx.gfx.write_gpu_buffer(b, 127, &[Vec4::ONE]);
        ctx.gfx.write_gpu_buffer(b, 128, &[]);
        assert_eq!(ctx.scene3d.passes.compute[0].buffer, Some(b));
    });
}
// ANCHOR: readback
/// Burning cells per region: each texel of a 4 x 4 target adds up the
/// 16 x 16 block of the 64 x 64 fire grid under it (red is 1 where a cell
/// burns). The grid is the material's texture.
const COUNT_FIRE: &str = "
fn compute(c: Cell) -> vec4<f32> {
    var burning = 0.0;
    for (var y = 0; y < 16; y++) {
        for (var x = 0; x < 16; x++) {
            burning += textureLoad(base_texture, c.pixel * 16 + vec2<i32>(x, y), 0).x;
        }
    }
    return vec4<f32>(burning, 0.0, 0.0, 0.0);
}";

struct FireReport {
    regions: RenderTarget,
    pending: Option<ponko::render::Readback>,
    /// Burning cells in each region, a few frames old.
    burning: [f32; 16],
}

/// Setup: after the fire's own compute pass, every frame.
fn count_fire(ctx: &mut Ctx, fire: RenderTarget) {
    let regions = ctx.gfx.create_render_target(4, 4);
    let count = ctx.gfx.create_compute("count fire", COUNT_FIRE);
    let grid = ctx
        .gfx
        .create_material(MaterialDesc::default().with_texture(fire.texture()));
    ctx.scene3d
        .passes
        .compute
        .push(ComputePass::new(count, regions).with_material(grid));
    ctx.world.insert_resource(FireReport {
        regions,
        pending: None,
        burning: [0.0; 16],
    });
}

/// A frame system: one read in flight, asked again once it is answered.
fn read_fire(ctx: &mut Ctx) {
    let report = ctx.world.resource_mut::<FireReport>();
    let regions = report.regions;
    let pending = *report
        .pending
        .get_or_insert_with(|| ctx.gfx.read_render_target(regions, uvec2(0, 0), uvec2(4, 4)));
    let Some(answer) = ctx.gfx.readback(pending) else {
        return; // still on the GPU: keep the last numbers
    };
    if let Ok(texels) = answer {
        for (burning, texel) in report.burning.iter_mut().zip(texels) {
            *burning = texel.x;
        }
    }
    report.pending = None;
}
// ANCHOR_END: readback
#[test]
fn fire_counts_are_asked_for_each_frame_and_headless_keeps_the_last() {
    let world = Game::new("fire", 1, 1)
        .headless_frames(true)
        .setup(|ctx| {
            let fire = ctx.gfx.create_render_target(64, 64);
            count_fire(ctx, fire);
        })
        .system(read_fire)
        .run_headless(4);
    let report = world.resource::<FireReport>();
    // Headless runs no compute passes: every read fails and is asked again.
    assert_eq!(report.burning, [0.0; 16]);
}
#[test]
fn freed_gpu_buffers_reuse_slots_under_new_ids_and_drop_their_passes() {
    Game::new("buffers", 1, 1).run_headless_with(0, |ctx| {
        let b = ctx.gfx.create_gpu_buffer(4, &[]);
        let other = ctx.gfx.create_gpu_buffer(2, &[]);
        let update = ctx.gfx.create_compute("up", "fn update(i: u32) { items[i].x += 1.0; }");
        ctx.scene3d.passes.compute.push(ComputePass::for_buffer(update, b));
        ctx.scene3d.passes.compute.push(ComputePass::for_buffer(update, other));
        ctx.free(b);
        assert_eq!(ctx.gfx.gpu_buffer_len(b), None);
        assert_eq!(
            ctx.scene3d.passes.compute.len(),
            1,
            "only the other buffer's pass is left"
        );
        assert_eq!(ctx.scene3d.passes.compute[0].buffer, Some(other));
        ctx.free(b); // again: nothing
        let again = ctx.gfx.create_gpu_buffer(8, &[]);
        assert_ne!(again, b, "the freed slot comes back under a new id");
        assert_eq!(ctx.gfx.gpu_buffer_len(again), Some(8));
        assert_eq!(ctx.gfx.gpu_buffer_len(b), None, "so the old handle stays dead");
        assert!(!ctx.is_live(b));
        ctx.free(b); // a stale free leaves the new buffer alone
        assert_eq!(ctx.gfx.gpu_buffer_len(again), Some(8));
        let next = ctx.gfx.create_gpu_buffer(1, &[]);
        assert_eq!(ponko::__ffi::id(next), 2, "then a new slot");
    });
}
#[test]
#[should_panic(expected = "GPU buffer was freed or belongs to another game; create a live buffer")]
fn a_freed_gpu_buffer_rejects_writes() {
    Game::new("buffers", 1, 1).run_headless_with(0, |ctx| {
        let b = ctx.gfx.create_gpu_buffer(1, &[]);
        ctx.free(b);
        ctx.gfx.write_gpu_buffer(b, 0, &[Vec4::ONE]);
    });
}
#[test]
#[should_panic(expected = "reduce offset or data length")]
fn gpu_buffer_writes_validate_ranges() {
    Game::new("buffers", 1, 1).run_headless_with(0, |ctx| {
        let b = ctx.gfx.create_gpu_buffer(1, &[]);
        ctx.gfx.write_gpu_buffer(b, 1, &[Vec4::ONE]);
    });
}

// ANCHOR: gpu_instances
fn persistent_instances(ctx: &mut Ctx, mesh: Mesh) {
    let transforms = (0..100_000)
        .map(|i| Mat4::from_translation(vec3((i % 1000) as f32, 0.0, (i / 1000) as f32)))
        .collect::<Vec<_>>();
    let batch = ctx.gfx.create_instance_batch(
        mesh,
        &transforms,
        InstanceBatchOptions::default().with_max_distance(500.0),
    );
    assert_eq!(ctx.gfx.instance_batch_len(batch), Some(100_000));
    assert!(ctx.gfx.update_instance_batch(batch, &[Mat4::IDENTITY]));
    ctx.gfx.free(batch);
    assert_eq!(ctx.gfx.instance_batch_len(batch), None);
    assert!(!ctx.gfx.update_instance_batch(batch, &[]));
    ctx.gfx.free(batch);
}
// ANCHOR_END: gpu_instances
#[test]
fn hundred_thousand_static_instances_need_no_entities() {
    Game::new("static instances", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.create_material(MaterialDesc::default());
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        persistent_instances(ctx, mesh);
        assert_eq!(ctx.world.len(), 0);
    });
}

#[test]
fn target_effects_run_headless_and_keep_their_settings() {
    let mut kept = Vec::new();
    Game::new("t", 64, 64).run_headless_with(2, |ctx| {
        if ctx.scene3d.passes.target_effects.is_empty() {
            let copy = ctx
                .gfx
                .create_effect("copy", "fn effect(p: Pixel) -> vec3<f32> { return p.color; }");
            let target = ctx.gfx.create_render_target(16, 16);
            let gone = ctx.gfx.create_render_target(16, 16);
            ctx.free(gone);
            ctx.scene3d.passes.target_effects.push(TargetEffect::new(copy, target));
            // A freed render target: skipped, not an error. (A texture that
            // isn't a render target doesn't compile.)
            ctx.scene3d.passes.target_effects.push(TargetEffect::new(copy, gone));
        }
        kept = ctx.scene3d.passes.target_effects.clone();
    });
    assert_eq!(kept.len(), 2);
    assert!(kept.iter().all(|e| e.material.is_none()));
}

// ANCHOR: instance_levels
fn leveled_instances(ctx: &mut Ctx, near: Mesh, far: Mesh) {
    let levels = [
        InstanceLevel {
            mesh: near,
            min_distance: 0.0,
            max_distance: 25.0,
            camera: true,
            shadows: false,
        },
        InstanceLevel {
            mesh: far,
            min_distance: 25.0,
            max_distance: 100.0,
            camera: true,
            shadows: true,
        },
        InstanceLevel {
            mesh: far,
            min_distance: 0.0,
            max_distance: 25.0,
            camera: false,
            shadows: true,
        },
    ];
    let batch = ctx
        .gfx
        .create_instance_batch_levels(&levels, &[Mat4::IDENTITY], &[Color::RED], Default::default());
    assert_eq!(ctx.gfx.instance_batch_len(batch), Some(1));
    assert!(ctx.is_live(batch));
    assert!(
        ctx.gfx
            .update_instance_batch_colors(batch, &[Mat4::IDENTITY; 2], &[Color::BLUE; 2])
    );
    assert_eq!(ctx.gfx.instance_batch_len(batch), Some(2));
    assert!(ctx.gfx.update_instance_batch(batch, &[Mat4::IDENTITY]));
    ctx.gfx.free(batch);
    assert!(!ctx.is_live(batch));
    assert!(!ctx.gfx.update_instance_batch_colors(batch, &[], &[]));
    assert_eq!(ctx.gfx.instance_batch_len(batch), None);
    ctx.gfx.free(batch);
}
// ANCHOR_END: instance_levels

// ANCHOR: instance_emissive
fn street_lamps(ctx: &mut Ctx) {
    // One lamp mesh and one material that glows warm.
    let bulb = MaterialDesc::color(Color::rgb(0.2, 0.2, 0.2)).with_emissive(Color::rgb(1.0, 0.8, 0.5));
    let bulb_material = ctx.gfx.create_material(bulb);
    let lamp = ctx.gfx.create_mesh(&MeshData::cube(0.4), bulb_material);
    let street: Vec<Mat4> = (0..8)
        .map(|i| Mat4::from_translation(vec3(i as f32 * 12.0, 4.0, 0.0)))
        .collect();
    let lamps = ctx
        .gfx
        .create_instance_batch(lamp, &street, InstanceBatchOptions::default());
    // Daytime: every lamp off. Each copy's strength multiplies the
    // material's emission: 0 dark, 1 as the material says.
    ctx.gfx.set_instance_emissive(lamps, 0, &[0.0; 8]);
    // Dusk: they come on, except the broken fourth one.
    ctx.gfx
        .set_instance_emissive(lamps, 0, &[1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    // Later only the fourth is repaired: one instance is uploaded again.
    ctx.gfx.set_instance_emissive(lamps, 3, &[1.0]);
    assert_eq!(ctx.gfx.instance_emissive(lamps, 3), Some(1.0));
    // A lamp that is an entity of its own does the same with ModelEmissive.
    let porch = ctx
        .world
        .spawn((Transform::at(vec3(0.0, 2.0, 6.0)), Model::new(lamp), ModelEmissive(0.0)));
    ctx.world.insert(porch, ModelEmissive(1.0));
}
// ANCHOR_END: instance_emissive

#[test]
fn instance_and_model_emissive_set_each_copys_glow() {
    Game::new("lamps", 1, 1).run_headless_with(1, |ctx| {
        street_lamps(ctx);
    });
}

#[test]
#[should_panic(expected = "instance emissive: first 7 + 2 values is past the 8 instances")]
fn instance_emissive_past_the_instances_panics() {
    Game::new("lamps", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &[Mat4::IDENTITY; 8], InstanceBatchOptions::default());
        ctx.gfx.set_instance_emissive(batch, 7, &[1.0, 1.0]);
    });
}

#[test]
#[should_panic(expected = "instance emissive strengths must be finite and >= 0")]
fn negative_instance_emissive_panics() {
    Game::new("lamps", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &[Mat4::IDENTITY], InstanceBatchOptions::default());
        ctx.gfx.set_instance_emissive(batch, 0, &[-1.0]);
    });
}

#[test]
fn instance_emissive_follows_the_given_order_and_resets_with_new_transforms() {
    Game::new("lamps", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        // Out of cell order: far apart, the last first.
        let at = [vec3(200.0, 0.0, 0.0), vec3(0.0, 0.0, 0.0), vec3(100.0, 0.0, 0.0)].map(Mat4::from_translation);
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &at, InstanceBatchOptions::default());
        assert!(ctx.gfx.set_instance_emissive(batch, 0, &[0.5, 0.0, 2.0]));
        let got: Vec<_> = (0..3).map(|i| ctx.gfx.instance_emissive(batch, i)).collect();
        assert_eq!(got, [Some(0.5), Some(0.0), Some(2.0)]);
        assert_eq!(ctx.gfx.instance_emissive(batch, 3), None);
        assert!(ctx.gfx.update_instance_batch(batch, &at));
        assert_eq!(
            ctx.gfx.instance_emissive(batch, 0),
            Some(1.0),
            "new transforms: back to 1"
        );
        ctx.gfx.free(batch);
        assert!(!ctx.gfx.set_instance_emissive(batch, 0, &[1.0]), "freed");
        assert_eq!(ctx.gfx.instance_emissive(batch, 0), None);
    });
}

// ANCHOR: instance_custom
const PALETTE: &str = include_str!("fixtures/shaders/instance-palette.wgsl");

/// One mesh in two parts, marked by its vertex colours: red for the body,
/// green for the trim (the top half).
fn two_part_mesh() -> MeshData {
    let mut mesh = MeshData::cube(1.0);
    mesh.colors = mesh
        .positions
        .iter()
        .map(|p| {
            if p.y > 0.25 {
                Color::rgb(0.0, 1.0, 0.0)
            } else {
                Color::rgb(1.0, 0.0, 0.0)
            }
        })
        .collect();
    mesh
}

fn painted_robots(ctx: &mut Ctx) -> InstanceBatch {
    let shader = ctx.gfx.create_shader("palette", PALETTE);
    let material = ctx.gfx.create_material(MaterialDesc::default().with_shader(shader));
    let mesh = ctx.gfx.create_mesh(&two_part_mesh(), material);
    let line: Vec<Mat4> = (0..4)
        .map(|i| Mat4::from_translation(vec3(i as f32 * 2.0, 0.0, 0.0)))
        .collect();
    let robots = ctx
        .gfx
        .create_instance_batch(mesh, &line, InstanceBatchOptions::default());
    // Each robot's body and trim, as palette entries: red and white, blue
    // and yellow, yellow and blue, white and red.
    let teams = [
        vec4(0.0, 3.0, 0.0, 0.0),
        vec4(1.0, 2.0, 0.0, 0.0),
        vec4(2.0, 1.0, 0.0, 0.0),
        vec4(3.0, 0.0, 0.0, 0.0),
    ];
    ctx.gfx.set_instance_custom(robots, 0, &teams);
    // One changes team later: that instance alone is uploaded again.
    ctx.gfx.set_instance_custom(robots, 2, &[teams[0]]);
    // One steps forward: that instance alone is uploaded again, and its
    // colours go with it.
    let forward = Mat4::from_translation(vec3(2.0, 0.0, 1.0));
    ctx.gfx.set_instance_transforms(robots, 1, &[forward]);
    robots
}
// ANCHOR_END: instance_custom

#[test]
fn the_guides_robots_take_their_colours_and_moves() {
    Game::new("robots", 1, 1).run_headless_with(1, |ctx| {
        let robots = painted_robots(ctx);
        assert_eq!(ctx.gfx.instance_custom(robots, 2), Some(vec4(0.0, 3.0, 0.0, 0.0)));
        assert_eq!(
            ctx.gfx.instance_transform(robots, 1),
            Some(Mat4::from_translation(vec3(2.0, 0.0, 1.0)))
        );
    });
}

#[test]
fn instance_transforms_move_copies_by_stable_index_and_keep_their_data() {
    Game::new("moves", 1, 1).run_headless_with(2, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        // Out of cell order: far apart, the last first.
        let at = [vec3(200.0, 0.0, 0.0), vec3(0.0, 0.0, 0.0), vec3(100.0, 0.0, 0.0)].map(Mat4::from_translation);
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &at, InstanceBatchOptions::default());
        assert!(ctx.gfx.set_instance_emissive(batch, 0, &[0.5, 0.0, 2.0]));
        assert!(ctx.gfx.set_instance_custom(batch, 2, &[vec4(7.0, 0.0, 0.0, 1.0)]));
        let moved = [
            Mat4::from_scale_rotation_translation(Vec3::splat(2.0), Quat::from_rotation_y(1.0), vec3(5.0, 1.0, 0.0)),
            Mat4::from_translation(vec3(300.0, 0.0, 0.0)),
        ];
        assert!(ctx.gfx.set_instance_transforms(batch, 1, &moved));
        assert_eq!(ctx.gfx.instance_transform(batch, 0), Some(at[0]), "not moved");
        assert!(
            ctx.gfx
                .instance_transform(batch, 1)
                .unwrap()
                .abs_diff_eq(moved[0], 1e-6)
        );
        assert_eq!(ctx.gfx.instance_transform(batch, 2), Some(moved[1]));
        assert_eq!(ctx.gfx.instance_transform(batch, 3), None);
        // Each copy keeps its glow and its custom value where it went.
        let glow: Vec<_> = (0..3).map(|i| ctx.gfx.instance_emissive(batch, i)).collect();
        assert_eq!(glow, [Some(0.5), Some(0.0), Some(2.0)]);
        assert_eq!(ctx.gfx.instance_custom(batch, 2), Some(vec4(7.0, 0.0, 0.0, 1.0)));
        // Moved many times between frames: the last one wins.
        for x in 0..5000 {
            ctx.gfx
                .set_instance_transforms(batch, 0, &[Mat4::from_translation(vec3(x as f32, 0.0, 0.0))]);
        }
        assert_eq!(
            ctx.gfx.instance_transform(batch, 0),
            Some(Mat4::from_translation(vec3(4999.0, 0.0, 0.0)))
        );
        ctx.gfx.free(batch);
        assert!(!ctx.gfx.set_instance_transforms(batch, 0, &moved[..1]), "freed");
        assert_eq!(ctx.gfx.instance_transform(batch, 0), None);
    });
}

#[test]
#[should_panic(expected = "instance transforms: first 2 + 2 transforms is past the 3 instances")]
fn instance_transforms_past_the_instances_panic() {
    Game::new("moves", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &[Mat4::IDENTITY; 3], InstanceBatchOptions::default());
        ctx.gfx.set_instance_transforms(batch, 2, &[Mat4::IDENTITY; 2]);
    });
}

#[test]
#[should_panic(expected = "instances require finite affine transforms")]
fn a_projective_instance_transform_panics() {
    Game::new("moves", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &[Mat4::IDENTITY], InstanceBatchOptions::default());
        let mut projective = Mat4::IDENTITY;
        projective.x_axis.w = 1.0;
        ctx.gfx.set_instance_transforms(batch, 0, &[projective]);
    });
}

#[test]
fn instance_custom_values_follow_the_given_order_and_reset_with_new_transforms() {
    Game::new("custom", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let at = [vec3(200.0, 0.0, 0.0), vec3(0.0, 0.0, 0.0), vec3(100.0, 0.0, 0.0)].map(Mat4::from_translation);
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &at, InstanceBatchOptions::default());
        assert_eq!(ctx.gfx.instance_custom(batch, 1), Some(Vec4::ZERO), "zero until set");
        let values = [vec4(1.0, 2.0, 3.0, 4.0), Vec4::ZERO, vec4(-1.0, 0.5, 16_777_216.0, 0.0)];
        assert!(ctx.gfx.set_instance_custom(batch, 0, &values));
        let got: Vec<_> = (0..3).map(|i| ctx.gfx.instance_custom(batch, i)).collect();
        assert_eq!(got, values.map(Some));
        assert_eq!(ctx.gfx.instance_custom(batch, 3), None);
        // Moving keeps them; new transforms set them back to zero.
        assert!(ctx.gfx.set_instance_transforms(batch, 0, &at[1..2]));
        assert_eq!(ctx.gfx.instance_custom(batch, 0), Some(values[0]));
        assert!(ctx.gfx.update_instance_batch(batch, &at));
        assert_eq!(
            ctx.gfx.instance_custom(batch, 0),
            Some(Vec4::ZERO),
            "new transforms: back to zero"
        );
        ctx.gfx.free(batch);
        assert!(!ctx.gfx.set_instance_custom(batch, 0, &[Vec4::ONE]), "freed");
        assert_eq!(ctx.gfx.instance_custom(batch, 0), None);
    });
}

#[test]
#[should_panic(expected = "instance custom values: first 3 + 1 values is past the 3 instances")]
fn instance_custom_values_past_the_instances_panic() {
    Game::new("custom", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &[Mat4::IDENTITY; 3], InstanceBatchOptions::default());
        ctx.gfx.set_instance_custom(batch, 3, &[Vec4::ONE]);
    });
}

#[test]
#[should_panic(expected = "instance custom values must be finite; pack integers as floats")]
fn a_nan_instance_custom_value_panics() {
    Game::new("custom", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &[Mat4::IDENTITY], InstanceBatchOptions::default());
        ctx.gfx.set_instance_custom(batch, 0, &[vec4(f32::NAN, 0.0, 0.0, 0.0)]);
    });
}

#[test]
fn multilevel_batches_keep_handle_lifecycle_without_entities() {
    Game::new("levels", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.create_material(MaterialDesc::default());
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        leveled_instances(ctx, mesh, mesh);
        assert_eq!(ctx.world.len(), 0);
    });
}

#[test]
#[should_panic(expected = "instance colors must be empty or match transform count")]
fn instance_colors_reject_mismatched_lengths() {
    Game::new("levels", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.create_material(MaterialDesc::default());
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        ctx.gfx.create_instance_batch_levels(
            &[InstanceLevel {
                mesh,
                min_distance: 0.0,
                max_distance: 10.0,
                camera: true,
                shadows: true,
            }],
            &[Mat4::IDENTITY],
            &[Color::WHITE; 2],
            Default::default(),
        );
    });
}

#[test]
fn batch_culling_setter_accepts_live_and_empty_batches_and_rejects_freed_handles() {
    use ponko::render::{BatchCulling, InstanceBatch};
    Game::new("batch culling", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.create_material(Default::default());
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let batch = ctx.gfx.create_instance_batch(mesh, &[], Default::default());
        for mode in [BatchCulling::Auto, BatchCulling::PreferGpu, BatchCulling::PreferCpu] {
            assert!(ctx.gfx.set_instance_batch_culling(batch, mode));
        }
        ctx.gfx.free(batch);
        assert!(!ctx.gfx.set_instance_batch_culling(batch, BatchCulling::Auto));
        assert!(
            !ctx.gfx
                .set_instance_batch_culling(InstanceBatch::NONE, BatchCulling::Auto)
        );
    });
}

#[test]
fn quality_autotune_is_scene_opt_in_and_headless_stays_fixed() {
    // ANCHOR: quality-autotune
    use ponko::render::QualityAutotune;
    Game::new("Quality policy", 640, 360).run_headless_with(2, |ctx| {
        assert!(ctx.quality_autotune_status().is_none()); // default: off
        ctx.scene3d.set_quality_autotune(Some(QualityAutotune {
            target_gpu_ms: 1000.0 / 60.0,
            min_render_scale: 0.6,
            max_render_scale: 1.0,
            min_shadow_resolution: 512,
            max_shadow_resolution: 2048,
        }));
        // An options-menu choice always wins, including same-value writes.
        ctx.scene3d.pin_shadow_resolution(2048);
        // Freeze before a deterministic screenshot sequence and its warm-up.
        ctx.scene3d.freeze_quality_autotune(true);
        let status = ctx.quality_autotune_status().unwrap();
        assert!(status.shadow_resolution_pinned);
        assert_eq!(status.changes, 0); // headless never tunes
        ctx.scene3d.freeze_quality_autotune(false);
        ctx.scene3d.set_quality_autotune(None); // retain choices, stop tuning
    });
    // ANCHOR_END: quality-autotune
}

/// The middle of the shape and how far it reaches each way.
fn reach(mesh: &MeshData) -> (Vec3, Vec3) {
    let low = mesh.positions.iter().copied().fold(Vec3::INFINITY, Vec3::min);
    let high = mesh.positions.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
    ((low + high) / 2.0, (high - low) / 2.0)
}

#[test]
fn simple_shapes_are_closed_and_face_outward() {
    for (name, mesh, half) in [
        ("cuboid", MeshData::cuboid(vec3(4.0, 0.2, 2.0)), vec3(2.0, 0.1, 1.0)),
        ("capsule", MeshData::capsule(1.8, 0.35), vec3(0.35, 0.9, 0.35)),
        ("short capsule", MeshData::capsule(0.2, 0.5), vec3(0.5, 0.5, 0.5)),
        ("cylinder", MeshData::cylinder(2.0, 0.25), vec3(0.25, 1.0, 0.25)),
        ("cone", MeshData::cone(1.0, 0.5), vec3(0.5, 0.5, 0.5)),
        ("torus", MeshData::torus(1.0, 0.2), vec3(1.2, 0.2, 1.2)),
    ] {
        mesh.check().unwrap();
        assert_eq!(
            (mesh.normals.len(), mesh.uvs.len()),
            (mesh.positions.len(), mesh.positions.len())
        );
        let (middle, reached) = reach(&mesh);
        assert!(
            middle.length() < 1e-4 && (reached - half).length() < 1e-4,
            "{name}: {reached}"
        );
        let mut volume = 0.0;
        for t in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            let face = (b - a).cross(c - a);
            let normal: Vec3 = t.iter().map(|&i| mesh.normals[i as usize]).sum();
            assert!(
                face.length() > 1e-9 && face.dot(normal) > 0.0,
                "{name}: a triangle faces inward"
            );
            volume += a.dot(b.cross(c)) / 6.0;
        }
        // Every edge is shared by two triangles that run along it opposite ways.
        let at = |i: u32| (mesh.positions[i as usize] * 1e4).round().as_ivec3().to_array();
        let mut edges = std::collections::HashMap::new();
        for t in mesh.indices.as_chunks::<3>().0 {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry((at(a), at(b))).or_insert(0) += 1;
                *edges.entry((at(b), at(a))).or_insert(0) -= 1;
            }
        }
        assert!(edges.values().all(|n| *n == 0), "{name} has a hole");
        assert!(volume > 0.0, "{name}: {volume}");
    }
}

#[test]
fn a_shape_asked_for_again_is_the_same_mesh_in_the_same_material() {
    Game::new("grey boxes", 64, 64).run_headless_with(0, |ctx| {
        let before = ctx.gfx.live_counts();
        let first = ctx.gfx.shape(MeshData::cube(1.0), Color::hex(0xF29A4A));
        for _ in 0..100 {
            assert_eq!(ctx.gfx.shape(MeshData::cube(1.0), Color::hex(0xF29A4A)), first);
        }
        let ball = ctx.gfx.shape(MeshData::sphere(0.5, 16), Color::hex(0xF29A4A));
        let blue = ctx.gfx.shape(MeshData::cube(1.0), Color::hex(0x5AA9E6));
        assert!(ball.mesh != first.mesh && blue.mesh != first.mesh);
        let after = ctx.gfx.live_counts();
        assert_eq!(after.meshes - before.meshes, 3);
        assert_eq!(after.materials - before.materials, 2);
        // Freed, it is made anew.
        ctx.gfx.free(first.mesh);
        let again = ctx.gfx.shape(MeshData::cube(1.0), Color::hex(0xF29A4A));
        assert!(again.mesh != first.mesh && ctx.is_live(again.mesh));
    });
}

#[test]
fn a_terrain_hangs_down_no_further_than_its_cracks_need() {
    let depth = |heights: &[f32], step| {
        let data = MeshData::heightfield(heights, 8.0, step);
        -data.positions.iter().map(|p| p.y).fold(f32::INFINITY, f32::min)
    };
    // A hill inside a flat edge: only the seam is hidden.
    let mut hill = [0.0; 9 * 9];
    hill[4 * 9 + 4] = 5.0;
    for step in [1, 2, 8] {
        let deep = depth(&hill, step);
        assert!(deep > 0.0 && deep < 0.2, "step {step}: {deep}");
    }
    // A bump on the edge: a coarser neighbour runs 3 below it.
    let mut bump = [0.0; 9 * 9];
    bump[3] = 3.0;
    assert!(depth(&bump, 1) >= 3.0);
}
