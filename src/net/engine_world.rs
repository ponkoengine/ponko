//! The engine's side of lockstep sessions: the world hash peers compare,
//! the world a joining player gets, and loading it there.

use ponko_ecs::World;

use super::engine::{Engine, HashParts, Pending, Work, WorldCopy};
use super::join::{Arrival, JoinState, Payload};
use crate::jobs::Job;
use crate::reflect::{SaveFormat, WorldCapture, WorldHashParts};

/// The world hash, the world save and the job threads.
pub(crate) struct EngineWorld;

impl From<WorldHashParts> for HashParts {
    fn from(WorldHashParts { total, parts }: WorldHashParts) -> Self {
        Self { total, parts }
    }
}

impl Engine for EngineWorld {
    fn hash(&self, world: &World) -> HashParts {
        WorldHashParts::of(world).into()
    }

    fn copy(&self, world: &World) -> Box<dyn FnOnce() -> WorldCopy + Send> {
        // Only a copy here; the hash, the save and the arrangement are made
        // from it later (`WorldCapture`).
        let mut capture = WorldCapture::new();
        capture.capture(world);
        Box::new(move || WorldCopy {
            hash: capture.hash_parts().into(),
            state: capture
                .save()
                .map(|save| {
                    let mut arrangement = Vec::new();
                    capture.save_arrangement(&mut arrangement);
                    drop(capture);
                    (SaveFormat::Binary.encode(&save), arrangement)
                })
                .map_err(|e| e.to_string()),
        })
    }

    fn spawn(&self, work: Work) -> Pending {
        let mut job = Job::spawn(work);
        Box::new(move || job.is_done().then(|| job.take()).flatten())
    }
}

/// Loads `arrival` into the game: the engine's world as a scene load
/// replaces it (its table in `Ctx::load_scene` says what is replaced and
/// what is kept), then arranged as the host's; or the game's own state
/// through its `JoinState`.
pub(crate) fn load(
    ctx: &mut crate::ctx::Ctx,
    arrival: &Arrival,
    game: Option<&mut dyn JoinState>,
) -> Result<(), String> {
    match (&arrival.payload, game) {
        (Payload::Game(bytes), Some(game)) => Ok(game.restore(&mut ctx.world, bytes)?),
        (Payload::Game(_), None) => Err("the host sent a game's own state (Lockstep::join_state), \
                                         but this peer has no JoinState: give every peer the same one"
            .into()),
        (Payload::World { .. }, Some(_)) => Err("the host sent the engine's world, but this peer has a \
                                                 JoinState (Lockstep::join_state): give every peer the same one"
            .into()),
        (Payload::World { save, arrangement }, None) => {
            let save = SaveFormat::decode(save).map_err(|e| format!("the host's world save doesn't load: {e}"))?;
            ctx.replace_world_now(&save).map_err(|e| e.to_string())?;
            let arranged = ctx
                .world
                .restore_arrangement(arrangement)
                .map_err(|e| format!("the loaded world can't take the host's arrangement: {e}"));
            // Commands recorded before the arrangement can't spawn after it.
            ctx.commands = ctx.world.commands();
            arranged
        }
    }
}
