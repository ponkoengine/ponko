//! A fox drawn in Aseprite, with its tags, its frame times, its layers and
//! a slice, all as they are in the file.
//!
//! Run with: `cargo run --example aseprite`
//!
//! `assets/sprites/fox.aseprite` is the drawing. `ponko cook` (or Aseprite's
//! own export with split layers) made `fox.json` and `fox.png` from it, which
//! is what the game loads. In a debug build, save them again while this runs
//! and the fox changes.
//!
//! - Left, Right: run (the tag `Run`)
//! - Space: jump (the tag `Jump`)
//! - C: another color for the scarf, which is a layer of its own
//! - S: show the slice `Body`, a box the artist drew for hits
//! - Escape: quit

use ponko::aseprite::Aseprite;
use ponko::attach::Attached;
use ponko::d2::Transform;
use ponko::prelude::*;
use ponko::ui::UiLayout;

/// How large a pixel of the drawing is.
const SCALE: f32 = 12.0;
const GROUND: f32 = 420.0;
const SCARVES: [u32; 4] = [0xe4572e, 0x3f8fd2, 0x5aa348, 0xf2c94c];

#[derive(Component, Default)]
struct Fox {
    /// How fast it goes up or down.
    up: f32,
}

#[derive(Component)]
struct Scarf;

struct Drawing {
    atlas: Aseprite,
    scarf: usize,
    body: bool,
}

fn setup(ctx: &mut Ctx) {
    ctx.gfx.clear(Color::hex(0x9fd3e8));
    // ANCHOR: layers
    // `true`: each layer is a sprite of its own.
    let atlas = ctx.gfx.load_aseprite("sprites/fox.json", true);
    let mut place = Transform::at(vec2(480.0, GROUND));
    place.scale = Vec2::splat(SCALE);
    let fox = ctx.world.spawn((
        place,
        SpriteAnimator::new(SpriteClips::aseprite(&atlas, Some("Fox")), "Idle"),
        Fox::default(),
    ));
    ctx.world.spawn((
        place,
        SpriteAnimator::new(SpriteClips::aseprite(&atlas, Some("Scarf")), "Idle"),
        Attached::to(fox),
        Scarf,
    ));
    // ANCHOR_END: layers
    let help = "Left, Right: run    Space: jump\nC: scarf    S: slice";
    let root = ctx.ui.root().layout(UiLayout::auto().padding(12.0)).id();
    ctx.ui.label(root, help);
    ctx.ui.show_hud(root);
    ctx.world.insert_resource(Drawing {
        atlas,
        scarf: 0,
        body: false,
    });
}

fn play(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
    let dt = ctx.time.frame_dt();
    let way = f32::from(ctx.input.key_down(Key::Right)) - f32::from(ctx.input.key_down(Key::Left));
    let jump = ctx.input.key_pressed(Key::Space);

    let Ok((fox, t)) = ctx.world.query::<(&mut Fox, &mut Transform)>().single() else {
        return;
    };
    t.position.x = (t.position.x + way * 300.0 * dt).clamp(80.0, 880.0);
    if way != 0.0 {
        t.scale.x = SCALE * way;
    }
    if jump && t.position.y >= GROUND {
        fox.up = 900.0;
    }
    t.position.y = (t.position.y - fox.up * dt).min(GROUND);
    fox.up = if t.position.y < GROUND {
        fox.up - 2600.0 * dt
    } else {
        0.0
    };
    let scale = t.scale;
    let tag = match (t.position.y < GROUND, way != 0.0) {
        (true, _) => "Jump",
        (false, true) => "Run",
        (false, false) => "Idle",
    };
    // Both layers play the same tag, so they stay together.
    for animator in ctx.world.query::<&mut SpriteAnimator>().iter() {
        animator.play(tag);
    }

    let drawing = ctx.world.resource_mut::<Drawing>();
    drawing.scarf = (drawing.scarf + usize::from(ctx.input.key_pressed(Key::C))) % SCARVES.len();
    drawing.body ^= ctx.input.key_pressed(Key::S);
    let color = Color::hex(SCARVES[drawing.scarf]);
    for (sprite, t) in ctx
        .world
        .query::<(&mut Sprite, &mut Transform)>()
        .filter::<With<Scarf>>()
        .iter()
    {
        sprite.color = color;
        t.scale = scale;
    }
}

fn draw(ctx: &mut Ctx) {
    ctx.gfx
        .draw_rect(Rect::new(0.0, GROUND + SCALE * 8.0, 960.0, 540.0), Color::hex(0x63a353));
    let Ok(t) = ctx.world.query::<&Transform>().filter::<With<Fox>>().single().copied() else {
        return;
    };
    let drawing = ctx.world.resource::<Drawing>();
    // ANCHOR: slice
    if drawing.body
        && let Some(body) = drawing.atlas.slice("Body", 0)
    {
        // In pixels of the drawing, which is 16 wide and high. The scale
        // turns it round with the fox.
        let from = t.position + (body.bounds.min - 8.0) * t.scale;
        let to = t.position + (body.bounds.max - 8.0) * t.scale;
        let corners = [from, vec2(to.x, from.y), to, vec2(from.x, to.y)];
        for i in 0..4 {
            ctx.gfx
                .draw_line(corners[i], corners[(i + 1) % 4], 3.0, Color::hex(0xd83a4a));
        }
    }
    // ANCHOR_END: slice
}

fn main() {
    Game::new("Ponko: a fox from Aseprite", 960, 540)
        .with_bars(Color::BLACK) // the whole picture, whatever the window's shape
        .default_texture_filter(TextureFilter::Nearest) // pixel art
        .setup(setup)
        .system(play)
        .system(draw)
        .run();
}
