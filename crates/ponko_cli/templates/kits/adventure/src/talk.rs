//! Talking to somebody. What they say is in their `Talks`, in the level: the
//! editor changes it.

use ponko::d3::*;
use ponko::prelude::*;
use ponko::ui::ScreenMode;
use serde::{Deserialize, Serialize};

use crate::effects::Sounds;
use crate::{KEYS, Run, Screen, player};

const TALK: &str = "ui/talk.json";

/// Somebody to talk to.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Talks {
    pub name: String,
    /// The first time.
    pub first: Vec<String>,
    /// While keys are missing.
    pub again: Vec<String>,
    /// When the player has all keys.
    pub ready: Vec<String>,
}

/// What is said now: the lines that are left.
#[derive(Clone, Default)]
struct Talk {
    name: String,
    lines: Vec<String>,
    /// It has begun, so the button goes on to the next line.
    shown: bool,
}

pub struct Talking;

impl Plugin for Talking {
    fn build(&self, game: Game) -> Game {
        game.state_screen_file(Screen::Talking, TALK, ScreenMode::Modal)
            .pause_in(Screen::Talking)
            .add(Phase::AfterPhysics, begin.run_if(in_state(Screen::Playing)))
            .add(Phase::Frame, show.run_if(in_state(Screen::Talking)))
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.world.insert_resource(Talk::default());
        ctx.world.snapshot_resource::<Talk>();
    }
}

fn begin(ctx: &mut Ctx) {
    let used: Vec<Entity> = ctx.events.read::<Used>().iter().map(|used| used.thing).collect();
    for person in used {
        let Some(talks) = ctx.world.get::<Talks>(person).cloned() else { continue };
        let run = ctx.world.resource_mut::<Run>();
        let lines = match (run.asked, run.keys >= KEYS) {
            (false, _) => talks.first,
            (true, false) => talks.again,
            (true, true) => talks.ready,
        };
        run.asked = true;
        ctx.world.insert_resource(Talk { name: talks.name, lines, shown: false });
        face(ctx, person);
        let sound = ctx.world.resource::<Sounds>().talk;
        ctx.audio.play(sound);
        ctx.push_state(Screen::Talking);
    }
}

/// Turns the person to the player, and lets them move their hands.
fn face(ctx: &mut Ctx, person: Entity) {
    let Some((_, player)) = player::find(ctx) else { return };
    if let Some(t) = ctx.world.get_mut::<Transform>(person) {
        let to = player - t.position;
        t.rotation = Quat::from_rotation_y(to.x.atan2(to.z));
    }
    if let Some(anim) = ctx.world.get_mut::<ponko::anim::CharacterAnimator>(person) {
        anim.play_once("talk");
    }
}

fn show(ctx: &mut Ctx) {
    let Some(screen) = ctx.ui.file_screen(TALK) else { return };
    let next = ctx.ui.action(screen, "next") || ctx.input.action_pressed("use");
    let talk = ctx.world.resource_mut::<Talk>();
    if next && talk.shown && !talk.lines.is_empty() {
        talk.lines.remove(0);
    }
    talk.shown = true;
    let Some(line) = talk.lines.first() else {
        ctx.pop_state::<Screen>();
        return;
    };
    ctx.ui.set(screen, "name", talk.name.as_str());
    ctx.ui.set(screen, "line", line.as_str());
}
