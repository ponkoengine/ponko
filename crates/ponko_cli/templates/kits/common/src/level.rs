//! Levels: starting a run, going from one level to the next and coming back
//! to a save. A level is a file in `assets/levels`, made in the editor.

use ponko::audio::{Quantize, Song};
use ponko::prelude::*;
use ponko::tilemap::LevelOptions;
use ponko::ui::ToastKind;
use serde::{Deserialize, Serialize};

use crate::{FIRST_LEVEL, HEARTS, Player, Run, Screen, saves};

const TITLE_LEVEL: &str = "levels/title.json";

/// Every level has one entity with this.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Level {
    /// Shown when the level starts.
    pub title: String,
    /// Plays as long as the level lasts.
    #[field(asset = "sound")]
    pub music: String,
}

pub struct Levels;

impl Plugin for Levels {
    fn build(&self, game: Game) -> Game {
        game.on_level(welcome)
    }
}

/// The editor's Play starts in the level that is open there, and that isn't
/// the title.
pub fn first_screen(ctx: &mut Ctx) -> Result<(), Error> {
    ctx.load_start_level()?;
    if player(ctx).is_some() {
        saves::begin(ctx);
        ctx.set_state(Screen::Playing);
    }
    Ok(())
}

/// Shows the name of a level that begins, and plays its music.
fn welcome(ctx: &mut Ctx, began: &LevelBegan) {
    if began.why == LevelWhy::Reloaded {
        return; // It was saved in the editor, and the game goes on.
    }
    let Ok(level) = ctx.world.query::<&Level>().single().cloned() else { return };
    if !level.title.is_empty() {
        ctx.ui.toast(level.title);
    }
    if !level.music.is_empty() {
        let song = ctx.audio.load_stream(&level.music);
        ctx.audio.play_music(Song::new(song).volume(0.6), 1.0, Quantize::Now);
    }
}

/// Starts from the beginning.
pub fn new_run(ctx: &mut Ctx) {
    change(ctx, |ctx| {
        ctx.world.insert_resource(Run::default());
        saves::begin(ctx);
        ctx.forget_levels();
        go(ctx, FIRST_LEVEL)
    });
}

/// Goes to another level and saves there.
pub fn enter(ctx: &mut Ctx, level: &str) {
    let level = level.to_string();
    change(ctx, move |ctx| go(ctx, &level));
}

/// A level the player was in before is as they left it. It begins with all
/// hearts, and so does another try after losing.
fn go(ctx: &mut Ctx, level: &str) -> Result<(), Error> {
    ctx.world.resource_mut::<Run>().hearts = HEARTS;
    ctx.go_to_level(level, LevelOptions::default())?;
    ctx.set_state(Screen::Playing);
    saves::save(ctx);
    Ok(())
}

/// Goes on with the run that was played last.
pub fn continue_run(ctx: &mut Ctx) {
    if saves::pick_latest(ctx) {
        last_save(ctx);
    }
}

/// Goes on where this run was saved. What was on the screen then comes back.
pub fn last_save(ctx: &mut Ctx) {
    change(ctx, saves::load);
}

pub fn back_to_title(ctx: &mut Ctx) {
    change(ctx, |ctx| {
        ctx.set_state(Screen::Title);
        ctx.load_scene(TITLE_LEVEL)
    });
}

/// The end: there is nothing to go on with.
pub fn win(ctx: &mut Ctx) {
    saves::delete(ctx);
    ctx.push_state(Screen::Won);
}

/// Does `work` behind a circle that closes and opens round the player.
fn change(ctx: &mut Ctx, work: impl FnOnce(&mut Ctx) -> Result<(), Error> + 'static) {
    let wipe = ScreenWipe::circle(0.4);
    let wipe = match player(ctx) {
        Some(player) => wipe.centered_on(player),
        None => wipe,
    };
    ctx.wipe(wipe, move |ctx| {
        if let Err(e) = work(ctx) {
            problem(ctx, &e);
        }
        if let Some(player) = player(ctx) {
            ctx.center_wipe(player);
        }
    });
}

fn player(ctx: &mut Ctx) -> Option<Entity> {
    ctx.world.query::<Entity>().filter::<With<Player>>().single().ok()
}

/// Tells the player that something didn't work.
pub fn problem(ctx: &mut Ctx, e: &Error) {
    ponko::error!("{e}");
    ctx.ui.toast(e.to_string()).kind(ToastKind::Error);
}
