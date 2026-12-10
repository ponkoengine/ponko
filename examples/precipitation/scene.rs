//! The `precipitation` example's scene and controls, apart from its window
//! so `tests/precipitation_example.rs` can run them headless.

#[allow(unused_imports)]
use ponko::d3::*;
use ponko::prelude::*;
use ponko::render::{DayNight, MaterialDesc, MeshData, Precipitation, PrecipitationCover, PrecipitationMap, SkyKit};

/// How the example starts (from the environment, for measuring).
#[derive(Clone, Copy, Debug)]
pub struct Start {
    /// `None`: nothing falls.
    pub snow: Option<bool>,
    pub intensity: f32,
    /// A fixed camera and the clock held at noon.
    pub still: bool,
    /// The camera 800 m up, looking down over the field.
    pub high: bool,
    /// A weather front: rain or snow on one side of the field only.
    pub front: bool,
    /// A second view in the window's corner.
    pub inset: bool,
}

impl Start {
    /// `KIND` (`rain`, `snow`, `none`), `INTENSITY`, `STILL`, `HIGH`,
    /// `FRONT` and `INSET`.
    #[allow(dead_code)] // the headless test starts from `Default`
    pub fn from_env() -> Self {
        let var = |name| std::env::var(name).ok();
        let snow = match var("KIND").as_deref() {
            Some("snow") => Some(true),
            Some("none") => None,
            _ => Some(false),
        };
        let intensity = var("INTENSITY").and_then(|v| v.parse().ok()).unwrap_or(0.6);
        Self {
            snow,
            intensity,
            still: var("STILL").is_some(),
            high: var("HIGH").is_some(),
            front: var("FRONT").is_some(),
            inset: var("INSET").is_some(),
        }
    }
}

impl Default for Start {
    fn default() -> Self {
        Self {
            snow: Some(false),
            intensity: 0.6,
            still: false,
            high: false,
            front: false,
            inset: false,
        }
    }
}

/// The example's state.
pub struct Demo {
    pub day: DayNight,
    pub still: bool,
    pub windy: bool,
    /// The camera high over the field.
    pub high: bool,
    /// The cover grid over the shelter, kept to give every new descriptor.
    pub cover: PrecipitationCover,
    /// A front across the field: wet to the west, dry to the east, given to
    /// every new descriptor while on.
    pub front: Option<PrecipitationMap>,
    /// How far round the circle the camera is, in radians.
    pub turn: f32,
}

/// The shelter's roof: 8 x 8 m at (20, 0, 0), its underside 3.5 m up.
pub const ROOF: (Vec2, f32, f32) = (Vec2::new(20.0, 0.0), 8.0, 3.5);

const GROUND: Color = Color::rgb(0.42, 0.5, 0.3);

/// A front across the 4 km field, points 100 m apart: full to the west of
/// x = -50 m, nothing east of x = 50 m.
fn front() -> PrecipitationMap {
    let columns = 41;
    let amounts: Vec<f32> = (0..columns * columns)
        .map(|i| {
            let x = -2000.0 + (i % columns) as f32 * 100.0;
            if x < 0.0 { 1.0 } else { 0.0 }
        })
        .collect();
    PrecipitationMap::new(vec2(-2000.0, -2000.0), 100.0, columns, amounts)
}

/// Builds the field, the shelter and the sky, and starts the weather.
pub fn setup(ctx: &mut Ctx, start: Start) -> Demo {
    // Both take the weather: wet, they darken and gloss; snow settles on
    // their tops.
    let ground = ctx
        .gfx
        .create_material(MaterialDesc::color(GROUND).with_roughness(0.95).with_weathering(1.0));
    let stone = ctx.gfx.create_material(
        MaterialDesc::color(Color::hex(0xC8C0B0))
            .with_roughness(0.8)
            .with_weathering(1.0),
    );
    let field = ctx.gfx.create_mesh(&MeshData::plane(4000.0), ground);
    ctx.world.spawn((Transform::default(), Model::new(field)));
    let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), stone);
    for i in 0..48 {
        let a = i as f32 * 2.399;
        let r = 10.0 + (i as f32 * 3.7) % 60.0;
        let size = vec3(2.0, 2.0 + (i % 5) as f32 * 1.5, 2.0);
        ctx.world.spawn((
            Transform {
                scale: size,
                ..Transform::at(vec3(a.cos() * r, size.y * 0.5, a.sin() * r))
            },
            Model::new(cube),
        ));
    }
    // The shelter: a roof on four posts, and the cover grid under the roof.
    let (centre, side, height) = ROOF;
    ctx.world.spawn((
        Transform {
            scale: vec3(side, 0.3, side),
            ..Transform::at(vec3(centre.x, height + 0.15, centre.y))
        },
        Model::new(cube),
    ));
    for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let at = vec3(
            centre.x + x * (side * 0.5 - 0.2),
            height * 0.5,
            centre.y + z * (side * 0.5 - 0.2),
        );
        ctx.world.spawn((
            Transform {
                scale: vec3(0.3, height, 0.3),
                ..Transform::at(at)
            },
            Model::new(cube),
        ));
    }
    // Half-metre cells over a 16 m square round the shelter: the roof's
    // underside where it is, nothing overhead elsewhere.
    let cells = 32;
    let corner = centre - Vec2::splat(8.0);
    let heights: Vec<f32> = (0..cells * cells)
        .map(|i| {
            let at = corner + (vec2((i % cells) as f32, (i / cells) as f32) + 0.5) * 0.5;
            let under = (at - centre).abs().max_element() < side * 0.5;
            if under { height } else { f32::NEG_INFINITY }
        })
        .collect();
    let cover = PrecipitationCover::new(corner, 0.5, cells, heights);
    ctx.scene3d.sky.kit = Some(SkyKit::default().with_coverage(0.85));
    ctx.scene3d.sky.fog_density = FOG;
    ctx.scene3d.lighting.shadows = true;
    ctx.scene3d.lighting.shadow_sun_step = 0.01;
    let mut day = DayNight::new(if start.still { 12.0 } else { 9.0 });
    day.hours_per_second = 0.25; // a day in 96 seconds: dusk and night come round
    day.apply(&mut ctx.scene3d);
    let mut demo = Demo {
        day,
        still: start.still,
        windy: false,
        high: start.high,
        cover,
        front: start.front.then(front),
        turn: 0.0,
    };
    if let Some(snow) = start.snow {
        set(ctx, &demo, snow);
        if let Some(p) = &mut ctx.scene3d.precipitation {
            p.intensity = start.intensity;
        }
        // Falling from the first frame, not fading in.
        let at_once = ctx.scene3d.precipitation.clone().map(|p| p.with_fade(0.0));
        ctx.scene3d.weather.advance(at_once.as_ref(), 1.0 / 60.0);
    }
    if start.inset {
        toggle_inset(ctx);
    }
    place_camera(ctx, &mut demo, 0.0);
    demo
}

/// Starts rain (or snow) at the current intensity, with the cover grid.
pub fn set(ctx: &mut Ctx, demo: &Demo, snow: bool) {
    let intensity = ctx
        .scene3d
        .precipitation
        .as_ref()
        .map_or(0.6, |p| p.intensity.max(0.25));
    let p = if snow {
        Precipitation::snow()
    } else {
        Precipitation::rain()
    };
    let wind = if demo.windy { vec2(6.0, 2.0) } else { Vec2::ZERO };
    ctx.scene3d.precipitation = Some(
        p.with_intensity(intensity)
            .with_wind(wind)
            .with_cover(demo.cover.clone())
            .with_map(demo.front.clone()),
    );
}

/// The fog near the ground, and from the high camera.
const FOG: f32 = 0.004;
const HIGH_FOG: f32 = 0.0003;

/// The camera: still, looking at the shelter, or circling fast round it
/// and turning (a lap in 12 seconds), to show the particles stay put.
fn place_camera(ctx: &mut Ctx, demo: &mut Demo, dt: f32) {
    let (centre, ..) = ROOF;
    let target = vec3(centre.x, 2.0, centre.y);
    if demo.high {
        // 800 m up and 1.2 km off, over the front: distant streaks below.
        if !demo.still {
            demo.turn += dt * std::f32::consts::TAU / 60.0;
        }
        ctx.scene3d.camera.position = vec3(demo.turn.cos() * 1200.0, 800.0, demo.turn.sin() * 1200.0);
        ctx.scene3d.camera.far = 6000.0;
        ctx.scene3d.camera.look_at(vec3(0.0, 0.0, 0.0));
        // Thinner fog, or 1.4 km of it would hide the ground and the
        // weather on it.
        ctx.scene3d.sky.fog_density = HIGH_FOG;
        return;
    }
    ctx.scene3d.sky.fog_density = FOG;
    if demo.still {
        ctx.scene3d.camera.position = target + vec3(-14.0, 1.0, 10.0);
    } else {
        demo.turn += dt * std::f32::consts::TAU / 12.0;
        let r = 14.0 + 6.0 * (demo.turn * 0.7).sin();
        ctx.scene3d.camera.position = target + vec3(demo.turn.cos() * r, 0.5, demo.turn.sin() * r);
    }
    ctx.scene3d.camera.look_at(target);
}

/// One frame: the keys, the clock and the camera.
pub fn update(ctx: &mut Ctx, demo: &mut Demo) {
    let key = |ctx: &Ctx, k| ctx.input.key_pressed(k);
    if key(ctx, Key::R) {
        set(ctx, demo, false);
    }
    if key(ctx, Key::S) {
        set(ctx, demo, true);
    }
    if key(ctx, Key::W) {
        demo.windy = !demo.windy;
        let wind = if demo.windy { vec2(6.0, 2.0) } else { Vec2::ZERO };
        if let Some(p) = &mut ctx.scene3d.precipitation {
            p.wind = wind;
        }
    }
    if key(ctx, Key::M) {
        demo.front = if demo.front.is_some() { None } else { Some(front()) };
        if let Some(p) = &mut ctx.scene3d.precipitation {
            p.map = demo.front.clone();
        }
    }
    if key(ctx, Key::H) {
        demo.high = !demo.high;
    }
    if key(ctx, Key::V) {
        toggle_inset(ctx);
    }
    for (k, intensity) in [(Key::Num0, 0.0), (Key::Num1, 0.25), (Key::Num2, 0.6), (Key::Num3, 1.0)] {
        if key(ctx, k)
            && let Some(p) = &mut ctx.scene3d.precipitation
        {
            p.intensity = intensity;
        }
    }
    if key(ctx, Key::Space) {
        demo.still = !demo.still;
    }
    if demo.still {
        demo.day.apply(&mut ctx.scene3d);
    } else {
        demo.day.update(ctx);
    }
    let dt = ctx.time.dt();
    place_camera(ctx, demo, dt);
    // The inset looks at the shelter from the other side, wherever the main
    // camera is: it has its own rain round it.
    let (centre, ..) = ROOF;
    if let Some(view) = ctx.scene3d.views.first_mut() {
        view.camera.position = vec3(centre.x + 10.0, 2.5, centre.y - 10.0);
        view.camera.look_at(vec3(centre.x, 2.0, centre.y));
    }
}

/// Shows or hides a second view in the window's top right corner.
pub fn toggle_inset(ctx: &mut Ctx) {
    if ctx.scene3d.views.pop().is_some() {
        return;
    }
    let mut camera = ctx.scene3d.camera;
    camera.rect = ponko::camera::Viewport::new(0.68, 0.02, 0.3, 0.3);
    ctx.scene3d.views.push(View::new(camera));
}
