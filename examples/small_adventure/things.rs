//! What the player uses: the key, the gates and the crystal.

// ANCHOR: things
use ponko::d3::*;
use ponko::prelude::*;

use super::parts::{Crystal, DoorKey, Gate};
use super::{Happened, Run, Screen, enter};

pub struct Things;

impl Plugin for Things {
    fn build(&self, game: Game) -> Game {
        game.sim_system(use_things.run_if(in_state(Screen::Playing)))
    }
}

/// `Used` comes when the button is pressed beside something `Usable`.
fn use_things(ctx: &mut Ctx) {
    for used in ctx.events.read::<Used>() {
        let thing = used.thing;
        ctx.later.run(move |ctx| use_thing(ctx, thing));
    }
}

fn use_thing(ctx: &mut Ctx, thing: Entity) {
    let Some(at) = ctx.world.get::<Transform>(thing).map(|t| t.position) else {
        return;
    };
    if ctx.world.has::<DoorKey>(thing) {
        ctx.world.resource_mut::<Run>().key = true;
        ctx.despawn_prefab(thing);
        ctx.events.send(Happened::Took(at));
    } else if ctx.world.has::<Crystal>(thing) {
        ctx.despawn_prefab(thing);
        ctx.events.send(Happened::Took(at));
        ctx.push_state(Screen::Won);
    } else if let Some(gate) = ctx.world.get::<Gate>(thing).cloned() {
        if gate.locked && !ctx.world.resource::<Run>().key {
            ctx.ui.toast("It is locked. The key must be near.");
            ctx.events.send(Happened::Locked(at));
        } else {
            ctx.events.send(Happened::Opened(at));
            enter(ctx, &gate.to);
        }
    }
}
// ANCHOR_END: things
