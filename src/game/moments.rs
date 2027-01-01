//! Saves and loads the whole game between two ticks: for rollback sessions
//! and for [`ctx.rewind`](crate::rewind::Rewind).

use super::{ChangesSeen, Ctx, Game, System};
use crate::rewind::GameState;
use ponko_ecs::SnapshotError;

/// Saves everything but the physics.
pub(super) fn save_world(ctx: &mut Ctx, systems: &[System], into: &mut GameState) -> Result<(), SnapshotError> {
    into.tick = ctx.time.sim_tick();
    ctx.world.save_snapshot(&mut into.world)?;
    let (world, now) = (ctx.world.id(), ctx.world.change_tick().to_bits());
    into.seen.clear();
    into.seen.extend(
        systems
            .iter()
            .map(|s| (s.changes_seen.world == world).then(|| now - s.changes_seen.tick.to_bits())),
    );
    into.links = crate::hierarchy::Links::age(&ctx.world);
    ctx.events.save_state(&mut into.events);
    ctx.sequences.save_state(&mut into.sequences);
    Ok(())
}

/// Loads everything but the physics. `runs_again`: the same ticks follow
/// once more, so frame systems aren't shown their events again.
pub(super) fn load_world(
    ctx: &mut Ctx,
    systems: &mut [System],
    from: &GameState,
    runs_again: bool,
) -> Result<(), SnapshotError> {
    ctx.world.restore_snapshot(&from.world)?;
    // The world's change stamps keep their age through the restore;
    // so does what each simulation system has seen of them.
    let (world, now) = (ctx.world.id(), ctx.world.change_tick().to_bits());
    for (s, age) in systems.iter_mut().zip(&from.seen) {
        s.changes_seen = match *age {
            Some(age) => ChangesSeen {
                world,
                tick: ponko_ecs::Tick::from_bits(now.saturating_sub(age)),
            },
            None => ChangesSeen::default(),
        };
    }
    if let Some(age) = from.links {
        crate::hierarchy::Links::set_age(&mut ctx.world, age);
    }
    ctx.events.restore_state(&from.events, runs_again, |reader| {
        let id = reader & !crate::events::BATCH_READER;
        systems.iter().any(|s| s.id == id)
    });
    crate::sequence::go_back(ctx, &from.sequences, runs_again);
    ctx.set_sim_tick(from.tick);
    Ok(())
}

pub(super) fn save_physics(_ctx: &Ctx, _into: &mut GameState) {
    #[cfg(feature = "physics")]
    _ctx.physics.save_state(&mut _into.physics);
    #[cfg(feature = "physics3d")]
    _ctx.physics3d.save_state(&mut _into.physics3d);
}

pub(super) fn load_physics(_ctx: &mut Ctx, _from: &GameState) {
    #[cfg(feature = "physics")]
    _ctx.physics.restore_state(&_from.physics);
    #[cfg(feature = "physics3d")]
    _ctx.physics3d.restore_state(&_from.physics3d);
}

impl Game {
    /// Before the systems of a tick: keeps the game as it is, if it is to be
    /// able to go back to here.
    pub(super) fn keep_moment(&mut self, ctx: &mut Ctx) {
        let runs_back = ctx.rewind.runs_back();
        ctx.rewind.still = false;
        if ctx.rewind.seconds() > 0.0 {
            crate::profile_scope!("rewind/keep");
            self.keep_moment_now(ctx);
        }
        // What systems say while time runs back was said the first time.
        ctx.audio.replaying = runs_back;
        ctx.ui.mute_toasts(runs_back);
    }

    #[inline(never)]
    fn keep_moment_now(&mut self, ctx: &mut Ctx) {
        let alone = !super::in_lockstep(ctx) && !ctx.net.replication.is_active() && ctx.net.rollback.is_none();
        let (tick, world) = (ctx.time.sim_tick(), ctx.world.id());
        let Some(mut state) = ctx.rewind.begin(tick, world, alone) else {
            return;
        };
        if save_world(ctx, &self.sim_systems, &mut state).is_err() {
            ctx.rewind.cannot(&ctx.world.components_without_snapshots(), state);
            return;
        }
        save_physics(ctx, &mut state);
        let window = (f64::from(ctx.rewind.seconds()) * f64::from(self.fixed_hz)).round() as u64;
        ctx.rewind.keep(state, window);
    }

    /// Between two ticks: goes back if a system asked for it, which `ran` in
    /// a tick that just ended, or in a frame. Whether it did.
    pub(super) fn go_back(&mut self, ctx: &mut Ctx, ran: bool) -> bool {
        if ran {
            ctx.audio.replaying = false;
            ctx.ui.mute_toasts(false);
        }
        let now = ctx.time.sim_tick();
        let Some(to) = ctx.rewind.asked(now, ran) else {
            return false;
        };
        // What the last frame drew between two ticks isn't where things are.
        crate::smooth::take_back(&mut ctx.world);
        // A tool may want to come back to here.
        if !ran && to < now && !ctx.rewind.has(now) {
            self.keep_moment_now(ctx);
        }
        // Taken out, because a load needs all of `ctx`.
        let mut rewind = std::mem::take(&mut ctx.rewind);
        let went = rewind.at(to).is_some_and(|state| {
            crate::profile_scope!("rewind/load");
            let went = load_world(ctx, &mut self.sim_systems, state, false).is_ok();
            if went {
                load_physics(ctx, state);
            }
            went
        });
        if went {
            let landed = ctx.time.sim_tick();
            rewind.went_to(landed);
            rewind.note_left_out(ctx.world.resources_without_snapshots());
            rewind.tell_left_out();
            // A scenario or a recording goes on.
            ctx.input.clock_moved(now, landed);
            crate::smooth::rest(&mut ctx.world);
            crate::audio::spatial2d::went_back(ctx);
            #[cfg(feature = "3d")]
            crate::audio::spatial::went_back(ctx);
            // Any value may be another than the systems of the frame saw.
            let frame = self.systems.iter_mut().chain(&mut self.late_systems);
            for system in frame.chain(&mut self.draw_systems) {
                system.changes_seen.tick = system.changes_seen.tick.all_changed();
            }
        }
        ctx.rewind = rewind;
        went
    }
}
