//! A game that takes mods. It sets every animal free that it finds a prefab
//! of under `critters/`, and a mod is a folder that brings more of them or
//! other ones.
//!
//! Run with: `cargo run --example mods`
//!
//! - 1, 2, 3: turn a mod on or off
//! - Enter: start with those mods
//! - Escape: quit
//!
//! The three mods are the folders beside this file: `snails` adds an animal,
//! `giants` replaces the game's crab, and `broken` has a mistake, so it is
//! refused with the reason. Your own: copy one, `ponko pack` it, and start
//! the example with the pack: `cargo run --example mods -- my-mod.pack`.

use ponko::d2::Transform;
use ponko::mods::{ModPack, ModSet, Mods};
use ponko::prelude::*;
use ponko::ui::{UiId, UiLayout};
use serde::{Deserialize, Serialize};

const WIDTH: f32 = 960.0;
const HEIGHT: f32 = 540.0;

/// What a mod's prefabs can use besides the engine's own components: serde
/// makes it one that files can name.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Critter {
    speed: f32,
    way: Vec2,
}

/// The menu: the mods there are, and which are on.
struct Menu {
    mods: Vec<(String, bool)>,
    text: UiId,
    running: bool,
}

/// The files of a mod, built into the program: a browser has no folder to
/// read them from. A game on a computer opens the packs in a folder of the
/// player's with `ModPack::open`.
macro_rules! files {
    ($folder:literal: $($file:literal),+) => {
        vec![$(($file, include_bytes!(concat!($folder, "/", $file)).to_vec())),+]
    };
}

fn open(id: &str) -> ModPack {
    let files = match id {
        "snails" => files!("snails": "mod.json", "critters/snail.json", "critters/snail.png"),
        "giants" => files!("giants": "mod.json", "critters/crab.json"),
        "broken" => files!("broken": "mod.json", "critters/crab.json"),
        path => return ModPack::open(path).unwrap_or_else(|e| panic!("{e}")),
    };
    ModPack::from_files(id, files).expect("the manifests beside this file are right")
}

fn setup(ctx: &mut Ctx) {
    ctx.gfx.clear(Color::hex(0x7fb069));
    let own = std::env::args().skip(1).filter(|arg| arg.ends_with(".pack"));
    let ids = ["snails", "giants", "broken"].map(String::from).into_iter().chain(own);
    let root = ctx.ui.root().layout(UiLayout::auto().padding(12.0)).id();
    let text = ctx.ui.label(root, "").id();
    ctx.ui.show_hud(root);
    ctx.world.insert_resource(Menu {
        mods: ids.map(|id| (id, false)).collect(),
        text,
        running: false,
    });
    show(ctx);
}

/// The mods that are on, in the order they load.
fn chosen(menu: &Menu) -> ModSet {
    let mut set = ModSet::new();
    for (id, on) in &menu.mods {
        if *on {
            set.add(open(id));
        }
    }
    set
}

fn show(ctx: &mut Ctx) {
    let menu = ctx.world.resource::<Menu>();
    let mut lines = vec!["Which mods? Enter starts the game.".to_string()];
    for (i, (id, on)) in menu.mods.iter().enumerate() {
        let name = open(id).manifest().name.clone();
        lines.push(format!("{}  [{}] {name}", i + 1, if *on { "x" } else { "  " }));
    }
    // ANCHOR: problems
    for problem in chosen(menu).problems(&ctx.world) {
        lines.push(problem.to_string());
    }
    // ANCHOR_END: problems
    let text = menu.text;
    ctx.ui.set_text(text, lines.join("\n"));
}

fn choose(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
    if ctx.world.resource::<Menu>().running {
        return;
    }
    let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5];
    let mut changed = false;
    for (i, key) in keys.into_iter().enumerate() {
        if ctx.input.key_pressed(key)
            && let Some((_, on)) = ctx.world.resource_mut::<Menu>().mods.get_mut(i)
        {
            *on = !*on;
            changed = true;
        }
    }
    if changed {
        show(ctx);
    }
    if ctx.input.key_pressed(Key::Enter) {
        start(ctx);
    }
}

fn start(ctx: &mut Ctx) {
    // ANCHOR: start
    let mods = chosen(ctx.world.resource::<Menu>());
    if mods.mount(ctx).is_err() {
        return; // the menu says why
    }
    // The game's own animals and those of the mods.
    let mut random = ctx.random().stream(0);
    let mut animals = Vec::new();
    for file in ctx.assets.files_under("critters/") {
        if file.ends_with(".json") {
            let from = ctx
                .world
                .resource::<Mods>()
                .provider(&file)
                .unwrap_or("the game")
                .to_string();
            animals.push(format!("{file}, from {from}"));
            for _ in 0..8 {
                let at = vec2(random.range(60.0, WIDTH - 60.0), random.range(160.0, HEIGHT - 60.0));
                let way = random.unit_vec2();
                match ctx.spawn_prefab(&file, at) {
                    Ok(animal) => ctx.world.get_mut::<Critter>(animal).expect("each has one").way = way,
                    Err(e) => eprintln!("{e}"),
                }
            }
        }
    }
    // ANCHOR_END: start
    let menu = ctx.world.resource_mut::<Menu>();
    menu.running = true;
    let text = menu.text;
    ctx.ui.set_text(text, animals.join("\n"));
}

fn walk(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    for (t, sprite, critter) in ctx.world.query::<(&mut Transform, &mut Sprite, &mut Critter)>().iter() {
        t.position += critter.way * critter.speed * dt;
        if !(40.0..WIDTH - 40.0).contains(&t.position.x) {
            critter.way.x = (WIDTH / 2.0 - t.position.x).signum() * critter.way.x.abs();
        }
        if !(140.0..HEIGHT - 40.0).contains(&t.position.y) {
            critter.way.y = (HEIGHT / 2.0 - t.position.y).signum() * critter.way.y.abs();
        }
        sprite.flip_x = critter.way.x < 0.0;
    }
}

fn main() {
    Game::new("Ponko: mods", WIDTH as u32, HEIGHT as u32)
        .setup(setup)
        .system(choose)
        .sim_system(walk)
        .run();
}
