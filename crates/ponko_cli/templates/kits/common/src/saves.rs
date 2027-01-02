//! The saved games: each run has its own save, and "Load" lists them with a
//! picture. How the list and its rows look is in `assets/ui/load.json` and
//! `assets/ui/save.json`.

use std::time::Duration;

use ponko::prelude::*;
use ponko::storage::{SaveNote, SaveSlot};
use ponko::ui::{ScreenMode, UiId};

use crate::{Level, level};

/// The name of the save of the run that is being played.
#[derive(Resource, Default)]
#[resource(no_reflect)]
struct Slot(String);

/// The list while it is open.
#[derive(Resource, Default)]
#[resource(no_reflect)]
struct List {
    screen: Option<UiId>,
    rows: Vec<Row>,
}

struct Row {
    id: UiId,
    save: String,
    picture: Option<Texture>,
    /// "Delete" was pressed once.
    asked: bool,
}

pub struct Saves;

impl Plugin for Saves {
    fn build(&self, game: Game) -> Game {
        game.system(buttons)
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.world.insert_resource(Slot::default());
        ctx.world.insert_resource(List::default());
    }
}

/// A new run gets a name that no save has yet.
pub fn begin(ctx: &mut Ctx) {
    let taken = ctx.storage.world_slots().unwrap_or_default();
    let mut names = (1..).map(|number| format!("run{number}"));
    let free = names.find(|name| !taken.contains(name)).unwrap_or_default();
    ctx.world.insert_resource(Slot(free));
    ctx.time.set_playtime(Duration::ZERO);
}

pub fn save(ctx: &mut Ctx) {
    let slot = ctx.world.resource::<Slot>().0.clone();
    let place = ctx.world.query::<&Level>().iter().next().map(|level| level.title.clone());
    let note = SaveNote::text(place.unwrap_or_default()).with_picture();
    if let Err(e) = ctx.save_slot(&slot, note) {
        level::problem(ctx, &e);
    }
}

/// The run as it was saved last.
pub fn load(ctx: &mut Ctx) -> Result<(), Error> {
    let slot = ctx.world.resource::<Slot>().0.clone();
    ctx.load_world(&slot)
}

/// The run is over.
pub fn delete(ctx: &mut Ctx) {
    let slot = ctx.world.resource::<Slot>().0.clone();
    if let Err(e) = ctx.storage.delete_world(&slot) {
        level::problem(ctx, &e);
    }
}

/// The run that was saved last, for "Continue". `false`: there is none.
pub fn pick_latest(ctx: &mut Ctx) -> bool {
    let latest = ctx.storage.latest_slot().ok().flatten();
    if let Some(latest) = &latest {
        ctx.world.insert_resource(Slot(latest.name.clone()));
    }
    latest.is_some()
}

pub fn is_there(ctx: &Ctx) -> bool {
    ctx.storage.latest_slot().is_ok_and(|slot| slot.is_some())
}

/// Shows the list.
pub fn open(ctx: &mut Ctx) {
    let saves = ctx.storage.slots().unwrap_or_default();
    let screen = ctx.ui.open("ui/load.json", ScreenMode::Modal);
    let Some(list) = ctx.ui.find_in(screen, "rows") else { return };
    let mut rows = Vec::new();
    for save in saves {
        let id = ctx.ui.add_file(list, "ui/save.json");
        let picture = save.picture(&mut ctx.gfx);
        if let Some(picture) = picture {
            ctx.ui.set(id, "picture", picture);
        }
        ctx.ui.set(id, "has_picture", picture.is_some());
        ctx.ui.set(id, "text", save.text.as_str());
        ctx.ui.set(id, "when", when(&save));
        ctx.ui.set(id, "loads", save.loads());
        ctx.ui.set(id, "delete", "Delete");
        rows.push(Row { id, save: save.name, picture, asked: false });
    }
    let screen = Some(screen);
    ctx.world.insert_resource(List { screen, rows });
}

fn when(save: &SaveSlot) -> String {
    if save.broken {
        return "This save is damaged".into();
    }
    if save.from_newer_version {
        return "From a newer version of the game".into();
    }
    let minutes = |time: Option<Duration>| time.unwrap_or_default().as_secs() / 60;
    let ago = match minutes(save.ago()) {
        0 => "Just now".into(),
        ago @ 1..60 => format!("{ago} min ago"),
        ago @ 60..1440 => format!("{} h ago", ago / 60),
        ago => format!("{} days ago", ago / 1440),
    };
    format!("{ago}, played {} min", minutes(save.playtime))
}

fn buttons(ctx: &mut Ctx) {
    // The file is written while the game goes on; the disk may refuse it.
    for e in ctx.storage.take_write_errors() {
        level::problem(ctx, &e);
    }
    let mut list = std::mem::take(ctx.world.resource_mut::<List>());
    let Some(screen) = list.screen else { return };
    for row in &mut list.rows {
        if ctx.ui.action(row.id, "load") {
            ctx.world.insert_resource(Slot(row.save.clone()));
            ctx.ui.close(screen);
            level::last_save(ctx);
        } else if ctx.ui.action(row.id, "delete") && !row.asked {
            row.asked = true;
            ctx.ui.set(row.id, "delete", "Really?");
        } else if ctx.ui.action(row.id, "delete") {
            ctx.ui.remove(row.id);
            if let Err(e) = ctx.storage.delete_world(&row.save) {
                level::problem(ctx, &e);
            }
        }
    }
    if ctx.ui.is_screen(screen) {
        ctx.world.insert_resource(list);
    } else {
        for picture in list.rows.iter().filter_map(|row| row.picture) {
            ctx.free(picture);
        }
    }
}
