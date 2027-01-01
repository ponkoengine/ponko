//! A load menu: every save with its picture, a line of text, when it was made
//! and how long it was played. No world is read for it, and the game keeps no
//! list of its own.
//!
//! Run with: `cargo run --release --example save_slots`

use std::time::Duration;

use ponko::prelude::*;
use ponko::storage::SaveNote;
use ponko::ui::{ScreenMode, UiId};
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Serialize, Deserialize)]
struct Walker;

#[derive(Component, Clone, Serialize, Deserialize)]
struct Shell;

const SIZE: Vec2 = vec2(960.0, 540.0);

fn main() {
    Game::new("Save slots", SIZE.x as u32, SIZE.y as u32)
        .with_bars(Color::BLACK) // the whole picture, whatever the window's shape
        .app_id("ponko-save-slots")
        .setup(setup)
        .system(play)
        .system(load_menu)
        .run();
}

fn setup(ctx: &mut Ctx) {
    let mut keys = ActionMap::default();
    keys.move2d("move");
    keys.button("save", (Key::F5, Key::K, GamepadButton::North));
    keys.button("load", (Key::F9, Key::L, GamepadButton::Start));
    ctx.input.set_actions(keys);
    ctx.world.insert_resource(LoadMenu::default());
    ctx.gfx.clear(Color::hex(0xd9b779));
    // "Continue": the newest save that can be loaded.
    let latest = ctx.storage.latest_slot().ok().flatten();
    if latest.is_none_or(|slot| ctx.load_world(&slot.name).is_err()) {
        new_game(ctx);
    }
    ctx.ui.toast("F5 saves, F9 shows the saves");
}

fn new_game(ctx: &mut Ctx) {
    ctx.world.clear();
    ctx.time.set_playtime(Duration::ZERO);
    ctx.world.spawn((d2::Transform::at(SIZE * 0.5), Walker));
    let mut rng = Rng::new(7);
    for _ in 0..12 {
        let at = vec2(rng.range(40.0, SIZE.x - 40.0), rng.range(150.0, SIZE.y - 40.0));
        ctx.world.spawn((d2::Transform::at(at), Shell));
    }
}

fn play(ctx: &mut Ctx) {
    let step = ctx.input.action_axis2("move") * 260.0 * ctx.time.dt();
    let mut walker = SIZE * 0.5;
    if !ctx.ui.wants_keyboard() {
        for (at, _) in ctx.world.query::<(&mut d2::Transform, &Walker)>().iter() {
            at.position = (at.position + step).clamp(vec2(20.0, 130.0), SIZE - 20.0);
            walker = at.position;
        }
        let mut shells = ctx.world.query::<(Entity, &d2::Transform, &Shell)>();
        let near = |at: Vec2| at.distance(walker) < 28.0;
        let found: Vec<Entity> = shells
            .iter()
            .filter(|(_, at, _)| near(at.position))
            .map(|(e, ..)| e)
            .collect();
        for shell in found {
            ctx.world.despawn(shell);
        }
        // ANCHOR: save
        if ctx.input.action_pressed("save") {
            let left = ctx.world.query::<&Shell>().iter().count();
            let note = SaveNote::text(format!("Beach, {left} shells left")).with_picture();
            // The first name that is free.
            let taken = ctx.storage.world_slots().unwrap_or_default();
            let mut names = (1..).map(|number| format!("slot{number}"));
            let slot = names.find(|name| !taken.contains(name)).unwrap_or_default();
            match ctx.save_slot(&slot, note) {
                Ok(()) => ctx.ui.toast("Saved"),
                Err(e) => ctx.ui.toast(format!("Couldn't save: {e}")),
            };
        }
        // ANCHOR_END: save
    }
    ctx.gfx
        .draw_rect(Rect::new(0.0, 0.0, SIZE.x, 110.0), Color::hex(0x3b8ea5));
    for (at, _) in ctx.world.query::<(&d2::Transform, &Shell)>().iter() {
        ctx.gfx.draw_circle(at.position, 9.0, Color::hex(0xfff1dc));
    }
    for (at, _) in ctx.world.query::<(&d2::Transform, &Walker)>().iter() {
        ctx.gfx.draw_circle(at.position, 18.0, Color::hex(0xc8452f));
    }
}

// ANCHOR: menu
/// The menu while it is open: what is in each row.
#[derive(Default)]
struct LoadMenu {
    screen: Option<UiId>,
    /// The row whose "Delete" was pressed once.
    asked: Option<UiId>,
    rows: Vec<(UiId, String, Option<Texture>)>,
}

fn load_menu(ctx: &mut Ctx) {
    if ctx.input.action_pressed("load") && !ctx.ui.wants_keyboard() {
        open_menu(ctx);
    }
    let mut menu = std::mem::take(ctx.world.resource_mut::<LoadMenu>());
    let Some(screen) = menu.screen else { return };
    for (row, name, _) in &menu.rows {
        let mut done = Ok(());
        if ctx.ui.action(*row, "load") {
            done = ctx.load_world(name);
            if done.is_ok() {
                ctx.ui.close(screen);
            }
        } else if ctx.ui.action(*row, "delete") {
            if menu.asked.replace(*row) == Some(*row) {
                done = ctx.storage.delete_world(name);
                if done.is_ok() {
                    ctx.ui.remove(*row);
                }
            } else {
                ctx.ui.set(*row, "delete", "Delete for good?");
            }
        }
        if let Err(e) = done {
            ctx.ui.toast(format!("That didn't work: {e}"));
        }
    }
    if ctx.ui.is_screen(screen) {
        *ctx.world.resource_mut::<LoadMenu>() = menu;
    } else {
        for picture in menu.rows.into_iter().filter_map(|(_, _, picture)| picture) {
            ctx.free(picture);
        }
    }
}

fn open_menu(ctx: &mut Ctx) {
    let slots = ctx.storage.slots().unwrap_or_default();
    let screen = ctx.ui.open("save_slots/menu.json", ScreenMode::Modal);
    ctx.ui.set(screen, "empty", slots.is_empty());
    let mut rows = Vec::new();
    for slot in slots {
        let Some(list) = ctx.ui.find_in(screen, "rows") else {
            break;
        };
        let row = ctx.ui.add_file(list, "save_slots/slot.json");
        let when = match (slot.broken, slot.from_newer_version) {
            (true, _) => "This save is damaged.".to_string(),
            (_, true) => "Made by a newer version of the game.".to_string(),
            _ => format!(
                "{}, played {}",
                ago(slot.ago()),
                long(slot.playtime.unwrap_or_default())
            ),
        };
        ctx.ui.set(
            row,
            "text",
            if slot.text.is_empty() { &slot.name } else { &slot.text }.as_str(),
        );
        ctx.ui.set(row, "when", when);
        ctx.ui.set(row, "loads", slot.loads());
        ctx.ui.set(row, "delete", "Delete");
        let picture = slot.picture(&mut ctx.gfx);
        ctx.ui.set(row, "has_picture", picture.is_some());
        if let Some(picture) = picture {
            ctx.ui.set(row, "picture", picture);
        }
        rows.push((row, slot.name, picture));
    }
    *ctx.world.resource_mut::<LoadMenu>() = LoadMenu {
        screen: Some(screen),
        asked: None,
        rows,
    };
}

fn ago(since: Option<Duration>) -> String {
    match since.map(|since| since.as_secs() / 60) {
        None => "Some time ago".to_string(),
        Some(0) => "Just now".to_string(),
        Some(minutes @ 1..60) => format!("{minutes} min ago"),
        Some(minutes @ 60..1440) => format!("{} h ago", minutes / 60),
        Some(minutes @ 1440..2880) => format!("Yesterday, {} h ago", minutes / 60),
        Some(minutes) => format!("{} days ago", minutes / 1440),
    }
}

fn long(played: Duration) -> String {
    let minutes = played.as_secs() / 60;
    match minutes / 60 {
        0 => format!("{minutes} min"),
        hours => format!("{hours} h {} min", minutes % 60),
    }
}
// ANCHOR_END: menu
