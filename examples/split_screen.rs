//! Split screen: up to four players move a box each across a field, each seen
//! by their own camera in their part of the window, with a minimap in the top
//! middle that shows only icons the players' cameras leave out. A name over
//! each box, held at the edge of the view, leads to the others. A label in
//! each part shows that player's own keys or buttons, and a click names the
//! part it hit and the ground point under it.
//!
//!   `cargo run --release --example split_screen --features 3d`
//!
//! - Space joins with the left half of the keyboard (WASD, Space jumps),
//!   Enter with the right half (arrows, Enter jumps), Start with a
//!   controller (left stick, the bottom face button jumps).
//! - Click: the ground under the mouse, through the camera that draws there.
//! - Escape: quit.
use ponko::camera::{RenderLayers, Viewport};
use ponko::d3::Transform;
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MeshData, Model};

/// The layer only the minimap draws.
const MAP_ICONS: u32 = 1;
/// Driving speed, meters a second.
const SPEED: f32 = 8.0;
/// Meters a second when a jump starts, and how it slows down.
const JUMP: f32 = 7.0;
const GRAVITY: f32 = 20.0;
/// Where a box stands.
const GROUND: f32 = 0.5;
/// How many can play.
const MOST: usize = 4;

/// The players' boxes and their minimap icons.
struct Players {
    boxes: Vec<Entity>,
    icons: Vec<Entity>,
    /// The names over the boxes, one for each view.
    names: Vec<ponko::ui::UiId>,
    /// How fast each one goes up.
    rising: [f32; MOST],
    /// How many parts the window has: two, or one for each player.
    parts: u32,
    /// The last click: which camera drew there, and the ground under it.
    clicked: Option<(String, Vec3)>,
}

/// A copy of `base` behind and above `target`, drawing into `rect`.
fn chase(base: d3::Camera, target: Vec3, rect: Viewport) -> d3::Camera {
    let mut camera = base;
    camera.position = target + vec3(0.0, 6.0, 9.0);
    camera.look_at(target);
    camera.rect = rect;
    camera.layers = RenderLayers::ALL.without(MAP_ICONS);
    camera
}

/// The minimap: straight down over the field, every layer, cheap post.
fn minimap(base: d3::Camera) -> d3::View {
    let mut camera = base;
    camera.position = vec3(0.0, 70.0, 0.0);
    camera.rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    camera.rect = Viewport::new(0.4, 0.0, 0.2, 0.2 * 16.0 / 9.0);
    camera.layers = RenderLayers::ALL;
    camera.far = 200.0;
    let mut post = ponko::d3::Post {
        bloom: 0.0,
        ..default()
    };
    post.ambient_occlusion.enabled = false;
    d3::View::new(camera).with_post(post).with_clear(Color::hex(0x1B2430))
}

/// The actions, once for all: each player has them on their own device.
// ANCHOR: actions
fn actions(ctx: &mut Ctx) {
    let mut map = ActionMap::default();
    map.move2d("move");
    map.button("jump", (Key::Space, Key::Enter, GamepadButton::South));
    ctx.input.set_actions(map);
}
// ANCHOR_END: actions

fn drive(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
    if let Some(player) = ctx.input.join(MOST) {
        let players = ctx.world.resource_mut::<Players>();
        players.parts = players.parts.max(player as u32 + 1);
        layout(ctx);
    }
    let dt = ctx.time.dt();
    let players = ctx.world.resource::<Players>();
    let (boxes, icons, count) = (players.boxes.clone(), players.icons.clone(), players.parts as usize);
    for i in 0..count {
        // ANCHOR: player
        let input = ctx.input.player(i);
        let step = input.action_axis2("move") * SPEED * dt;
        let jump = input.action_pressed("jump");
        // ANCHOR_END: player
        let rising = &mut ctx.world.resource_mut::<Players>().rising[i];
        *rising -= GRAVITY * dt;
        let mut up = *rising;
        let Some(t) = ctx.world.get_mut::<Transform>(boxes[i]) else {
            continue;
        };
        t.position += vec3(step.x, up * dt, step.y);
        if t.position.y <= GROUND {
            t.position.y = GROUND;
            up = if jump { JUMP } else { 0.0 };
        }
        let at = t.position;
        ctx.world.resource_mut::<Players>().rising[i] = up;
        if let Some(t) = ctx.world.get_mut::<Transform>(icons[i]) {
            t.position = at + vec3(0.0, 2.0, 0.0);
        }
        // Player one is the main camera, the others views 0..; the
        // minimap is the last view.
        let camera = if i == 0 {
            &mut ctx.scene3d.camera
        } else {
            &mut ctx.scene3d.views[i - 1].camera
        };
        *camera = chase(*camera, at.with_y(GROUND), camera.rect);
    }
}

/// Gives each player a part of the window: halves for two, quarters for
/// more, the minimap on top.
fn layout(ctx: &mut Ctx) {
    let players = ctx.world.resource::<Players>();
    let count = players.parts;
    let boxes = players.boxes.clone();
    let at = |ctx: &Ctx, i: usize| ctx.world.get::<Transform>(boxes[i]).map_or(Vec3::ZERO, |t| t.position);
    let base = ctx.scene3d.camera;
    ctx.scene3d.camera = chase(base, at(ctx, 0), Viewport::split(count, 0));
    ctx.scene3d.views.clear();
    for i in 1..count as usize {
        let camera = chase(base, at(ctx, i), Viewport::split(count, i as u32));
        ctx.scene3d.views.push(d3::View::new(camera));
    }
    let ui = &mut ctx.ui;
    let old = std::mem::take(&mut ctx.world.resource_mut::<Players>().names);
    old.into_iter().for_each(|name| ui.remove(name));
    let mut names = Vec::new();
    for view in 0..count as usize {
        for i in (0..count as usize).filter(|&i| i != view) {
            let name = ui.label(ui.world_layer(), format!("Player {}", i + 1));
            let name = name.pin_to(boxes[i], Vec3::Y).in_view(view).at_edges(12.0);
            names.push(name.id());
        }
    }
    ctx.world.resource_mut::<Players>().names = names;
    ctx.scene3d.views.push(minimap(base));
}

/// A label in each player's part of the window, and the last click.
fn hud(ctx: &mut Ctx) {
    let mut rects = vec![ctx.scene3d.camera.screen_rect()];
    let views = ctx.scene3d.views.len().saturating_sub(1);
    rects.extend(ctx.scene3d.views[..views].iter().map(|v| v.camera.screen_rect()));
    // Lines between the players' parts, down from the minimap, and round that.
    let map = ctx.scene3d.views.last().map_or(rects[0], |v| v.camera.screen_rect());
    let mut lines = vec![
        (map.min, vec2(map.min.x, map.max.y)),
        (vec2(map.min.x, map.max.y), map.max),
        (vec2(map.max.x, map.min.y), map.max),
    ];
    for r in &rects {
        if r.min.x > 0.0 {
            lines.push((vec2(r.min.x, r.min.y.max(map.max.y)), vec2(r.min.x, r.max.y)));
        }
        if r.min.y > 0.0 {
            lines.push((r.min, vec2(r.max.x, r.min.y)));
        }
    }
    for (from, to) in lines {
        ctx.gfx.draw_line(from, to, 4.0, Color::hex(0x1B2430));
    }
    for (i, rect) in rects.iter().enumerate() {
        let at = vec2(rect.min.x + 12.0, rect.max.y - 52.0);
        let input = ctx.input.player(i);
        let text = if input.device().is_none() {
            format!("Player {}:\nSpace, Enter or Start to join", i + 1)
        } else if !input.connected() {
            format!("Player {}:\nconnect your controller", i + 1)
        } else {
            let (walk, jump) = (input.action_glyphs("move"), input.action_glyphs("jump"));
            format!("Player {}:\n{walk} moves, {jump} jumps", i + 1)
        };
        ctx.gfx.draw_text(&text, at, 18.0, Color::WHITE);
    }
    if ctx.input.mouse_pressed(MouseButton::Left) {
        let mouse = ctx.input.mouse_pos();
        let camera = ctx.scene3d.camera_at(mouse);
        let name = if camera.layers == RenderLayers::ALL {
            "the minimap".to_string()
        } else {
            let i = rects.iter().position(|r| r.contains(mouse)).unwrap_or(0);
            format!("player {}", i + 1)
        };
        let ground = camera.screen_to_ground(mouse, 0.0);
        ctx.world.resource_mut::<Players>().clicked = ground.map(|g| (name, g));
    }
    if let Some((name, ground)) = &ctx.world.resource::<Players>().clicked {
        let text = format!("clicked {name}'s view at ({:.1}, {:.1})", ground.x, ground.z);
        ctx.gfx.draw_text(&text, vec2(12.0, 12.0), 18.0, Color::WHITE);
    }
}

fn setup(ctx: &mut Ctx) {
    actions(ctx);
    ctx.scene3d.lighting.sun_direction = vec3(-0.5, -1.0, -0.35);
    ctx.scene3d.sky.land_color = Color::hex(0x5E8C4A); // the grass goes on to the horizon
    let grass = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::hex(0x5E8C4A)).with_roughness(0.9));
    let field = ctx.gfx.create_mesh(&MeshData::plane(120.0), grass);
    ctx.world.spawn((Transform::default(), Model::new(field)));
    let rock = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x8A8178)));
    let pillar = ctx.gfx.create_mesh(&MeshData::cube(1.0), rock);
    for i in 0..24 {
        let angle = i as f32 * 0.9;
        let mut t = Transform::at(vec3(
            angle.cos() * (10.0 + i as f32 * 1.5),
            1.5,
            angle.sin() * (10.0 + i as f32 * 1.5),
        ));
        t.scale = vec3(1.5, 3.0, 1.5);
        ctx.world.spawn((t, Model::new(pillar)));
    }

    let colors = [0xE04040, 0x40A0E0, 0xE0C040, 0xA060E0];
    let mut boxes = Vec::new();
    let mut icons = Vec::new();
    for (i, color) in colors.into_iter().enumerate() {
        let paint = ctx.gfx.create_material(MaterialDesc::color(Color::hex(color)));
        let body = ctx.gfx.create_mesh(&MeshData::cube(1.0), paint);
        let at = vec3(i as f32 * 4.0 - 6.0, 0.5, 0.0);
        boxes.push(ctx.world.spawn((Transform::at(at), Model::new(body))));
        // A big flat marker over the box, on the minimap's layer only, and
        // without a shadow: that would be on the ground in every view.
        let mut glow = MaterialDesc::color(Color::hex(color));
        glow.emissive = Color::hex(color);
        let glow = ctx.gfx.create_material(glow);
        let marker = ctx.gfx.create_mesh(&MeshData::cube(1.0), glow);
        let mut t = Transform::at(at + vec3(0.0, 2.0, 0.0));
        t.scale = vec3(4.0, 0.2, 4.0);
        let on_map = RenderLayers::layer(MAP_ICONS);
        icons.push(
            ctx.world
                .spawn((t, Model::new(marker), on_map, ponko::render::ShadowMesh(None))),
        );
    }
    ctx.world.insert_resource(Players {
        boxes,
        icons,
        names: Vec::new(),
        rising: [0.0; MOST],
        parts: 2,
        clicked: None,
    });
    layout(ctx);
}

fn main() {
    Game::new("Ponko: split screen", 1280, 720)
        .system(drive)
        .system(hud)
        .setup(setup)
        .run();
}
