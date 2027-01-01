//! 3D physics: walk around hilly terrain in first person, climb steps,
//! push crates, and knock them over by clicking. The terrain is drawn
//! from the same heights its heightfield collider is made from.
//!
//!   `cargo run --release --example physics3d --features physics3d`
//!
//! The mouse looks, WASD walks, Shift runs, Space jumps; left click shoves
//! the crate you're looking at, right click drops a new crate where you
//! look. What you hit sheds splinters, grit or grass, by its surface. A
//! controller plays it as well. Escape opens the menu, with the
//! speed of the view and its inversion.

#[cfg(feature = "3d")]
use ponko::d3::*;
use ponko::prelude::*;
use ponko::render::{Material, MaterialDesc, MeshData};
use ponko::terrain::{TerrainMaterialDesc, TextureKind};
use ponko::ui::{UiEvent, UiId, UiLayout};

const N: usize = 65;
const SIZE: f32 = 128.0;

fn height(x: f32, z: f32) -> f32 {
    (x * 0.05).sin() * 3.0 + (z * 0.07).cos() * 2.0 + (x * 0.013 + z * 0.021).sin() * 6.0
}

/// The walker.
struct Player {
    id: Entity,
    /// How a dropped crate looks.
    crate_model: Model,
}

// ANCHOR: world
fn build_world(ctx: &mut Ctx) {
    // Ground: a terrain tile and a heightfield from the same heights,
    // both at the tile's corner.
    let corner = vec3(-SIZE / 2.0, 0.0, -SIZE / 2.0);
    let step = SIZE / (N - 1) as f32;
    let heights: Vec<f32> = (0..N * N)
        .map(|i| height(corner.x + (i % N) as f32 * step, corner.z + (i / N) as f32 * step))
        .collect();
    let ground = ctx.physics3d.heightfield(&heights, SIZE);
    let look = grass(ctx);
    ctx.scene3d.sky.land_color = Color::hex(0x356228); // the grass goes on to the horizon
    let tile = ctx.gfx.create_terrain_tile(&heights, SIZE, look);
    ctx.world.spawn((
        Transform::at(corner),
        tile,
        RigidBody::fixed(),
        Collider::mesh(ground),
        Surface::new("grass"),
    ));

    // Stairs: fixed boxes 0.25 m higher each.
    let stone = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x9A948A)));
    let block = ctx.gfx.create_mesh(&MeshData::cube(1.0), stone);
    for i in 0..8 {
        let size = vec3(2.0, 0.25 * (i + 1) as f32, 0.6);
        let at = vec3(6.0, height(6.0, 3.0 + i as f32 * 0.6), 3.0 + i as f32 * 0.6);
        ctx.world.spawn((
            Transform {
                scale: size,
                ..Transform::at(at + Vec3::Y * size.y / 2.0)
            },
            Model::new(block),
            RigidBody::fixed(),
            Collider::cuboid(Vec3::ONE), // as large as the transform's scale
            Surface::new("stone"),
        ));
    }

    // Crates: dynamic, light enough to push.
    let crate_model = ctx.gfx.shape(MeshData::cube(1.0), Color::hex(0xB07A43));
    for i in 0..6 {
        let (x, z) = (-4.0 + i as f32 * 1.5, -6.0);
        ctx.world.spawn((
            Transform::at(vec3(x, height(x, z) + 2.0 + i as f32, z)),
            crate_model,
            RigidBody::dynamic(),
            Collider::cuboid(Vec3::ONE).density(150.0).friction(0.7),
            Velocity::default(),
            Surface::new("wood"),
        ));
    }

    // The walker: a capsule 1.8 m tall, its transform at its feet.
    let mut walker = Character::new(1.8, 0.3);
    walker.step_height = 0.3;
    let start = Transform::at(vec3(0.0, height(0.0, 0.0) + 1.0, 0.0));
    let id = ctx.world.spawn((start, walker, CameraTarget));
    // The engine keeps this camera at the `CameraTarget`'s eyes.
    ctx.world.insert_resource(FirstPersonCamera::default());
    ctx.world.insert_resource(Player { id, crate_model });
}
// ANCHOR_END: world

/// A one-layer terrain material: grass everywhere.
fn grass(ctx: &mut Ctx) -> Material {
    let mut random = ponko::random::Rng::new(7);
    let green: Vec<u8> = (0..16 * 16)
        .flat_map(|_| {
            let shade = random.range(200.0, 255.0) as u8;
            [
                (60 * shade as u32 / 255) as u8,
                (110 * shade as u32 / 255) as u8,
                40,
                255,
            ]
        })
        .collect();
    let layers = ctx.gfx.create_texture_array(16, 16, &[&green], TextureKind::Color);
    let weights = ctx
        .gfx
        .create_texture_array(1, 1, &[&[255, 0, 0, 0]], TextureKind::Data);
    let corner = vec2(-SIZE / 2.0, -SIZE / 2.0);
    ctx.gfx
        .create_terrain_material(&TerrainMaterialDesc::new(layers, weights, corner, vec2(SIZE, SIZE)))
}

// ANCHOR: walk
/// WASD or the left stick walks the way the walker looks, Shift runs, Space jumps (only
/// from the ground). A simulation system: it runs before each step.
fn walk(ctx: &mut Ctx) {
    let axis = ctx.input.action_axis2("walk");
    let wish = ctx.world.resource::<FirstPersonCamera>().walk_direction(axis);
    let speed = if ctx.input.action_down("run") { 8.0 } else { 4.0 };
    let jump = ctx.input.action_down("jump");
    let id = ctx.world.resource::<Player>().id;
    let Some(c) = ctx.world.get_mut::<Character>(id) else {
        return;
    };
    c.velocity.x = wish.x * speed;
    c.velocity.z = wish.z * speed;
    if c.grounded && jump {
        c.velocity.y = 5.0;
    }
}
// ANCHOR_END: walk

// ANCHOR: queries
/// Left click shoves whatever is in front of the eye, up to 30 m away.
fn shove(ctx: &mut Ctx) -> Option<Hit> {
    let me = ctx.world.resource::<Player>().id;
    let (eye, forward) = (ctx.scene3d.camera.position, ctx.scene3d.camera.rotation * Vec3::NEG_Z);
    let filter = QueryFilter::default().exclude(me);
    let hit = ctx.physics3d.cast_ray(eye, forward, 30.0, filter)?;
    if let Some(mass) = ctx.physics3d.mass(hit.entity) {
        ctx.physics3d
            .apply_impulse_at(hit.entity, forward * mass * 6.0, hit.point);
    }
    Some(hit)
}
// ANCHOR_END: queries

// ANCHOR: chips
/// Bits of what was hit fly off: splinters, grit or blades of grass.
fn chips(ctx: &mut Ctx, hit: &Hit) {
    let (color, count, size) = match ctx.surface(hit).as_str() {
        "wood" => (Color::hex(0xE0B070), 26, 0.05),
        "stone" => (Color::hex(0xD8D4CC), 40, 0.04),
        "grass" => (Color::hex(0x4F8A2C), 34, 0.03),
        _ => return,
    };
    let bits = ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(count)
        .with_lifetime(0.4, 0.9)
        .with_speed(1.5, 4.5)
        .with_shape(ParticleShape::Cone { angle: 0.7 })
        .with_gravity(vec3(0.0, -9.81, 0.0))
        .with_size(size, size * 2.0)
        .with_rotation(0.0, std::f32::consts::TAU)
        .with_colors([color, color.with_alpha(0.0)]);
    let out = Quat::from_rotation_arc(Vec3::Y, hit.normal);
    ctx.world.spawn((
        Transform::at(hit.point).rotated(out),
        ParticleEmitter::new(bits),
        Lifetime::seconds(1.0),
    ));
}
// ANCHOR_END: chips

// ANCHOR: shape_queries
/// Right click drops a crate where a 1 m box pushed from the eye would stop
/// (up to 20 m), moved out of anything it would sink into.
fn drop_crate(ctx: &mut Ctx) {
    let p = ctx.world.resource::<Player>();
    let (me, model) = (p.id, p.crate_model);
    let turn = Quat::from_rotation_y(ctx.world.resource::<FirstPersonCamera>().yaw);
    let (eye, forward) = (ctx.scene3d.camera.position, ctx.scene3d.camera.rotation * Vec3::NEG_Z);
    let not_me = QueryFilter::default().exclude(me);
    let size = Vec3::ONE;
    let travel = ctx
        .physics3d
        .cast_box(eye, size, turn, forward, 20.0, not_me)
        .map_or(20.0, |hit| hit.distance);
    let mut at = eye + forward * travel;
    let mut pushes = Vec::new();
    let shape = Collider::cuboid(size).shape;
    ctx.physics3d.penetrations(shape, at, turn, not_me, &mut pushes);
    if let Some(out) = pushes.first() {
        at += out.normal * out.depth;
    }
    ctx.world.spawn((
        Transform {
            rotation: turn,
            ..Transform::at(at)
        },
        model,
        RigidBody::dynamic(),
        Collider::cuboid(size).density(150.0).friction(0.7),
        Velocity::default(),
        Surface::new("wood"),
    ));
}
// ANCHOR_END: shape_queries

// ANCHOR: look
/// Every frame: the mouse, a stick or a finger turns the head, and the
/// buttons act on what it looks at. The engine puts the camera at the
/// walker's eyes. An open menu has the mouse and the buttons to itself.
fn eyes(ctx: &mut Ctx) {
    ctx.world.resource_mut::<FirstPersonCamera>().look_input(&ctx.input);
    if ctx.ui.wants_keyboard() {
        return; // the menu is open
    }
    if ctx.input.action_pressed("shove") {
        if let Some(hit) = shove(ctx) {
            chips(ctx, &hit);
        }
        // The shove throws the view up a little.
        let eyes = ctx.world.resource_mut::<FirstPersonCamera>();
        eyes.kick(1.5f32.to_radians(), 0.2);
    }
    if ctx.input.action_pressed("drop") {
        drop_crate(ctx);
    }
    if ctx.input.action_pressed("menu") {
        ctx.ui.push_modal(ctx.world.resource::<Menu>().root);
        ctx.time.pause();
    }
}
// ANCHOR_END: look

/// The pause menu: how the player likes to look around.
struct Menu {
    root: UiId,
    speed: UiId,
    invert: UiId,
    quit: UiId,
}

fn build_menu(ctx: &mut Ctx) {
    let ui = &mut ctx.ui;
    let layout = UiLayout::centered(340.0, 300.0).padding(24.0).gap(12.0);
    let root = ui.root().layout(layout).id();
    ui.title(root, "Paused").layout(UiLayout::row(36.0));
    ui.label(root, "Mouse and stick speed").layout(UiLayout::row(22.0));
    let speed = ui
        .slider(root)
        .layout(UiLayout::row(24.0))
        .value(0.5) // the rig's own speed
        .accessible_name("Mouse and stick speed")
        .id();
    let invert = ui
        .toggle(root, "Up looks down")
        .layout(UiLayout::row(28.0))
        .value(0.0)
        .id();
    ui.button(root, "Go on").layout(UiLayout::row(40.0)).closes_screen();
    let quit = ui.button(root, "Quit").layout(UiLayout::row(40.0)).id();
    ctx.world.insert_resource(Menu {
        root,
        speed,
        invert,
        quit,
    });
}

/// What the player does in the menu. Escape closes it as "Go on" does.
fn menu(ctx: &mut Ctx) {
    while let Some(event) = ctx.ui.next_event() {
        let menu = ctx.world.resource::<Menu>();
        match event {
            UiEvent::Changed(id) if id == menu.speed => {
                // From a quarter to four times as fast.
                let speed = 4f32.powf(ctx.ui.value(id).unwrap_or(0.5) * 2.0 - 1.0);
                (ctx.input.look.mouse, ctx.input.look.stick) = (speed, speed);
            }
            UiEvent::Changed(id) if id == menu.invert => {
                let on = ctx.ui.value(id) == Some(1.0);
                (ctx.input.look.invert_mouse_y, ctx.input.look.invert_stick_y) = (on, on);
            }
            UiEvent::ScreenPopped(id) if id == menu.root => ctx.time.resume(),
            UiEvent::Clicked(id) if id == menu.quit => ctx.quit(),
            _ => {}
        }
    }
}

/// What the keys, the mouse and a controller do. The view needs no action.
fn controls(ctx: &mut Ctx) {
    let mut map = ActionMap::default();
    map.move2d("walk");
    map.button("run", (Key::LeftShift, GamepadButton::LeftStick));
    map.button("jump", (Key::Space, GamepadButton::South));
    map.button("shove", (MouseButton::Left, GamepadButton::RightTrigger));
    map.button("drop", (MouseButton::Right, GamepadButton::LeftTrigger));
    map.button("menu", (Key::Escape, GamepadButton::Start));
    ctx.input.set_actions(map);
}

fn main() {
    // ANCHOR: setup
    Game::new("Ponko: 3D physics", 1280, 720)
        .physics3d(vec3(0.0, -9.81, 0.0)) // m/s², +Y up; 50 steps a second
        .sim_system(walk)
        .system(eyes)
        .system(menu)
        // ANCHOR_END: setup
        .setup(|ctx| {
            build_world(ctx);
            build_menu(ctx);
            controls(ctx);
            ctx.input.capture_mouse(true);
        })
        .run();
}
