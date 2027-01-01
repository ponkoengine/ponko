//! What `src/three/probe.rs` in `crates/ponko_render` leaves to the engine.

use crate::d3::Transform as Transform3D;
use crate::error::OrPanic as _;
use crate::gfx::Graphics;
use glam::Vec3;
use ponko_ecs::{Entity, World};
#[allow(unused_imports)]
pub use ponko_render::three::probe::*;

/// Whether a probe with this `refresh` is captured without being asked.
fn captures_by_itself(refresh: Option<&ReflectionRefresh3D>) -> bool {
    refresh.is_some_and(|r| r.when != ProbeRefresh::Never)
}

/// # Making reflection probes
impl Graphics {
    /// Queue six 128² HDR scene views and GGX filtering on the next rendered
    /// frame, for the probe on `entity` of `world` (the game's is
    /// `ctx.world`). Calling again refreshes the same content. Four probes can
    /// have content at a time; one that is despawned gives its place back, and
    /// one that [captures by itself](ReflectionRefresh3D) makes room for this
    /// one. Headless simulation queues no GPU work.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("probe", 1, 1).run_headless_with(0, |ctx| {
    ///     let e = ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::ReflectionProbe::default()));
    ///     ctx.gfx.bake_reflection_probe(&mut ctx.world, e).unwrap();
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if `entity` has no
    /// probe or no transform, [`Invalid`](crate::error::ErrorKind::Invalid) if the
    /// probe's volume or intensity is zero,
    /// [`Limit`](crate::error::ErrorKind::Limit) if four other probes were
    /// baked or loaded.
    pub fn bake_reflection_probe(&mut self, world: &mut World, entity: Entity) -> Result<(), crate::error::Error> {
        let (slot, center) = self.probe_slot(world, entity, true)?;
        self.assets3d.probes.slots[slot as usize - 1].loaded = false;
        self.assets3d.probes.pending.retain(|&(s, _)| s != slot);
        self.assets3d.probes.pending.push((slot, center));
        self.assets3d.probes.refresh.replaced(slot);
        Ok(())
    }

    /// Capture the probe on `entity` of `world` again over the next frames
    /// and blend it in, as its [`ReflectionRefresh3D`] does (a probe without
    /// one blends over a second). Use it for
    /// [`ProbeRefresh::OnDemand`]; [`bake_reflection_probe`](Self::bake_reflection_probe)
    /// replaces the content at once instead. A refresh already in progress
    /// finishes first. One that waits for a slot, because nearer probes have
    /// them all, is captured when it gets one. Headless simulation queues no
    /// GPU work.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("probe", 1, 1).run_headless_with(0, |ctx| {
    ///     let e = ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::ReflectionProbe::default()));
    ///     ctx.gfx.refresh_reflection_probe(&mut ctx.world, e).unwrap();
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// The same as [`bake_reflection_probe`](Self::bake_reflection_probe).
    pub fn refresh_reflection_probe(&mut self, world: &mut World, entity: Entity) -> Result<(), crate::error::Error> {
        self.free_unused_probe_slots(world);
        if self.assets3d.probes.slot_of(entity).is_none()
            && self.assets3d.probes.slots.iter().all(|s| s.owner.is_some())
            && captures_by_itself(world.get(entity))
        {
            return Ok(());
        }
        let (slot, _) = self.probe_slot(world, entity, false)?;
        self.assets3d.probes.refresh.request(slot);
        Ok(())
    }

    /// The probe's slot (allocated when it has none: `filled` says whether
    /// its maps will hold something this frame) and its center.
    #[track_caller]
    fn probe_slot(
        &mut self,
        world: &mut World,
        entity: Entity,
        filled: bool,
    ) -> Result<(u32, Vec3), crate::error::Error> {
        use crate::error::{Error, ErrorKind};
        let probe = *world
            .get::<ReflectionProbe3D>(entity)
            .ok_or_else(|| Error::new(ErrorKind::NotFound, "entity has no reflection probe"))?;
        let center = world
            .get::<Transform3D>(entity)
            .ok_or_else(|| Error::new(ErrorKind::NotFound, "probe has no transform"))?
            .position;
        if probe.weight(center, center) == 0.0 {
            return Err(Error::new(ErrorKind::Invalid, "probe has invalid volume or intensity"));
        }
        self.free_unused_probe_slots(world);
        let probes = &mut self.assets3d.probes;
        let mut slot = probes.slot_of(entity);
        let has_one = slot.is_some();
        if slot.is_none() {
            let free = probes.slots.iter().position(|s| s.owner.is_none());
            slot = free.map(|i| i as u32 + 1);
        }
        if slot.is_none() {
            // One that captures by itself can do that again later.
            let away = |i: usize| probes.slots[i].away;
            let furthest = (0..4)
                .filter(|&i| away(i).is_some())
                .max_by(|&a, &b| away(a).unwrap_or(0.0).total_cmp(&away(b).unwrap_or(0.0)));
            if let Some(i) = furthest {
                self.take_probe_slot(world, i as u32 + 1);
                slot = Some(i as u32 + 1);
            }
        }
        let Some(slot) = slot else {
            return Err(Error::new(
                ErrorKind::Limit,
                "four other reflection probes have been baked or loaded",
            ));
        };
        let i = slot as usize - 1;
        if !has_one {
            while self.assets3d.probes.captures.len() <= i {
                let faces = std::array::from_fn(|_| self.make_render_target(128, 128).or_panic().texture);
                self.assets3d.probes.captures.push(faces);
            }
            let probes = &mut self.assets3d.probes;
            probes.slots[i].owner = Some(entity);
            probes.slots[i].at = center;
            probes.refresh.slots[i] = Refreshing {
                filled,
                ..Default::default()
            };
        }
        if probe.content != slot {
            world.get_mut::<ReflectionProbe3D>(entity).unwrap().content = slot;
        }
        Ok((slot, center))
    }

    /// Takes `slot` from the probe that has it, which shows the sky then.
    fn take_probe_slot(&mut self, world: &mut World, slot: u32) {
        let owner = self.assets3d.probes.slots[slot as usize - 1].owner;
        if let Some(probe) = owner.and_then(|e| world.get_mut::<ReflectionProbe3D>(e)) {
            probe.content = 0;
        }
        self.assets3d.probes.free(slot);
    }

    /// Gives back the slots of probes that are gone: despawned, or of a world
    /// that was replaced by a saved one.
    fn free_unused_probe_slots(&mut self, world: &World) {
        let probes = &mut self.assets3d.probes;
        let now = (world.id(), world.clears());
        let replaced = std::mem::replace(&mut probes.world, now) != now;
        for slot in 1..=4 {
            let ProbeSlot { owner, at, .. } = probes.slots[slot as usize - 1];
            let Some(e) = owner else { continue };
            let stays = world.get::<ReflectionProbe3D>(e).is_some_and(|probe| {
                // The same place in the same level, as after a rollback: what
                // was captured there still holds.
                let is_there = || world.get::<Transform3D>(e).is_some_and(|t| t.position == at);
                !replaced || (probe.content == slot && is_there())
            });
            if !stays {
                probes.free(slot);
            }
        }
    }

    /// Engine side, before a frame's requests are taken: says who has the four
    /// slots. Those of probes that are gone are free again, and the probes that
    /// capture by themselves get them, the nearest first. `away` is how far a
    /// box (its center and half its size) is from the nearest camera.
    pub(crate) fn keep_probe_slots(&mut self, world: &mut World, dt: f32, away: impl Fn(Vec3, Vec3) -> f32) {
        self.free_unused_probe_slots(world);
        let probes = &mut self.assets3d.probes;
        let (mut wanting, mut lost) = (std::mem::take(&mut probes.wanting), std::mem::take(&mut probes.lost));
        wanting.clear();
        lost.clear();
        for slot in &mut probes.slots {
            // One that is disabled is the last to need it.
            let gives = slot
                .owner
                .is_some_and(|e| !slot.loaded && captures_by_itself(world.get(e)));
            slot.away = gives.then_some(f32::INFINITY);
        }
        world
            .query::<(Entity, &Transform3D, &ReflectionProbe3D, Option<&ReflectionRefresh3D>)>()
            .for_each(|(e, t, p, refresh)| {
                let own = probes.slot_of(e);
                if p.content != own.unwrap_or(0) {
                    lost.push(e);
                }
                if let Some(slot) = own {
                    probes.slots[slot as usize - 1].at = t.position;
                }
                if !captures_by_itself(refresh) || p.weight(t.position, t.position) <= 0.0 {
                    return;
                }
                let far = away(t.position, p.size * 0.5);
                match own.map(|slot| &mut probes.slots[slot as usize - 1]) {
                    Some(slot) => slot.away = slot.away.map(|_| far),
                    None => wanting.push((far, e)),
                }
            });
        for e in lost.drain(..) {
            let own = self.assets3d.probes.slot_of(e).unwrap_or(0);
            if let Some(probe) = world.get_mut::<ReflectionProbe3D>(e) {
                probe.content = own;
            }
            // Baked before it was saved or copied, and nothing else will.
            if own == 0
                && !captures_by_itself(world.get(e))
                && let Err(why) = self.bake_reflection_probe(world, e)
            {
                ponko_base::say!(Warn, "A reflection probe that was baked shows the sky: {why}");
            }
        }
        wanting.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.to_bits().cmp(&b.1.to_bits())));
        let mut next = wanting.iter().copied().peekable();
        while self.assets3d.probes.slots.iter().any(|s| s.owner.is_none())
            && let Some((_, e)) = next.next()
        {
            let _ = self.probe_slot(world, e, false);
        }
        let first = next.peek().copied();
        if let Some(slot) = self.assets3d.probes.pass_on(dt, first.map(|(far, _)| far))
            && let Some((_, e)) = first
        {
            self.take_probe_slot(world, slot);
            let _ = self.probe_slot(world, e, false);
        }
        self.assets3d.probes.wanting = wanting;
        self.assets3d.probes.lost = lost;
    }

    /// Engine side, before collecting the frame's views: runs the refresh
    /// scheduler for one frame of `dt` seconds into `steps`.
    pub(crate) fn schedule_probe_refresh(
        &mut self,
        world: &mut World,
        dt: f32,
        lighting: &LightingKey,
        steps: &mut Vec<RefreshStep>,
    ) {
        let probes = &mut self.assets3d.probes;
        probes.seen.clear();
        let seen = &mut probes.seen;
        let count = probes.captures.len();
        world
            .query::<(&Transform3D, &ReflectionProbe3D, Option<&ReflectionRefresh3D>)>()
            .for_each(|(t, p, r)| {
                if (1..=count).contains(&(p.content as usize)) && p.weight(t.position, t.position) > 0.0 {
                    seen.push(ProbeSeen {
                        slot: p.content,
                        center: t.position,
                        refresh: r.copied(),
                    });
                }
            });
        probes.refresh_before = Some(probes.refresh);
        let captures = &probes.captures;
        probes.refresh.frame(
            dt,
            lighting,
            &probes.seen,
            |slot| captures[slot as usize - 1].map(|t| t.id),
            steps,
        );
    }
}

/// # Loading reflection probes
impl Graphics {
    /// Load a latitude-longitude image (`.hdr`, or `.exr` with the `image-exr` feature), from the [added asset
    /// sources](crate::assets::Assets::add_source) or `assets/`, as the baked content
    /// of the probe on `entity` of `world` (the game's is `ctx.world`).
    /// Pixels are linear radiance, with +Y at the top and +X at the center.
    /// The file must have a 2:1 aspect ratio. Filtering runs next rendered frame.
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn load(ctx: &mut Ctx, probe: Entity) {
    /// ctx.gfx.load_reflection_probe(&mut ctx.world, probe, "interior.hdr");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the file is missing or not a 2:1 image, or the probe can't be
    /// baked; use [`try_load_reflection_probe`](Self::try_load_reflection_probe)
    /// to handle that.
    #[track_caller]
    pub fn load_reflection_probe(&mut self, world: &mut World, entity: Entity, name: &str) {
        self.try_load_reflection_probe(world, entity, name).or_panic();
    }

    /// [`load_reflection_probe`](Self::load_reflection_probe) with errors as
    /// values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file
    /// is missing, [`Io`](crate::error::ErrorKind::Io) if it can't be read,
    /// [`Decode`](crate::error::ErrorKind::Decode) if it isn't an image or
    /// holds non-finite radiance, [`Invalid`](crate::error::ErrorKind::Invalid)
    /// if it isn't 2:1, and the errors of
    /// [`bake_reflection_probe`](Self::bake_reflection_probe).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("probe", 1, 1).run_headless_with(0, |ctx| {
    ///     let e = ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::ReflectionProbe::default()));
    ///     let err = ctx.gfx.try_load_reflection_probe(&mut ctx.world, e, "no/such.hdr").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_reflection_probe(
        &mut self,
        world: &mut World,
        entity: Entity,
        name: &str,
    ) -> Result<(), crate::error::Error> {
        let pixels = self.try_load_environment(name)?.0;
        self.bake_reflection_probe(world, entity)?;
        let slot = world.get::<ReflectionProbe3D>(entity).unwrap().content;
        self.assets3d.probes.pending.retain(|&(s, _)| s != slot);
        self.assets3d.probes.uploads.retain(|(s, _)| *s != slot);
        self.assets3d.probes.uploads.push((slot, pixels));
        self.assets3d.probes.slots[slot as usize - 1].loaded = true;
        self.assets3d.probes.refresh.replaced(slot);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::Ctx;
    use crate::reflect::WorldReflect;
    use glam::{Vec2, vec3};

    fn game() -> Ctx {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ONE);
        ctx.set_headless(true);
        ctx
    }

    fn baked(x: f32) -> (Transform3D, ReflectionProbe3D) {
        (Transform3D::at(vec3(x, 0.0, 0.0)), ReflectionProbe3D::default())
    }

    fn refreshing(x: f32) -> (Transform3D, ReflectionProbe3D, ReflectionRefresh3D) {
        let (at, probe) = baked(x);
        (at, probe, ReflectionRefresh3D::default())
    }

    /// A frame of 0.1 s with the camera at `x`.
    fn frame(ctx: &mut Ctx, x: f32) -> Vec<RefreshStep> {
        let eye = vec3(x, 0.0, 0.0);
        let away = |center: Vec3, half: Vec3| ((eye - center).abs() - half).max(Vec3::ZERO).length();
        ctx.gfx.keep_probe_slots(&mut ctx.world, 0.1, away);
        ctx.gfx.assets3d.probes.take_requests();
        let mut steps = Vec::new();
        ctx.gfx
            .schedule_probe_refresh(&mut ctx.world, 0.1, &[0.0; 43], &mut steps);
        steps
    }

    fn content(ctx: &Ctx, e: Entity) -> u32 {
        ctx.world.get::<ReflectionProbe3D>(e).unwrap().content
    }

    #[test]
    fn a_refreshing_probe_gets_a_slot_by_itself_unless_none_is_free() {
        let mut ctx = game();
        let first = ctx.world.spawn(refreshing(0.0));
        let steps = frame(&mut ctx, 0.0);
        assert_eq!(content(&ctx, first), 1);
        assert_eq!(steps[0], RefreshStep::Seed(1), "it starts from the sky: {steps:?}");
        assert!(matches!(steps[1], RefreshStep::Capture { slot: 1, face: 0, .. }));
        for _ in 0..3 {
            let e = ctx.world.spawn(baked(0.0));
            ctx.gfx.bake_reflection_probe(&mut ctx.world, e).unwrap();
        }
        let fifth = ctx.world.spawn(refreshing(0.0));
        for _ in 0..3 {
            frame(&mut ctx, 0.0);
        }
        assert_eq!(content(&ctx, fifth), 0);
        // One that is baked makes room for itself; a fifth such one can't.
        let asked = ctx.world.spawn(baked(0.0));
        ctx.gfx.bake_reflection_probe(&mut ctx.world, asked).unwrap();
        assert_eq!((content(&ctx, asked), content(&ctx, first)), (1, 0));
        let much = ctx.world.spawn(baked(0.0));
        let e = ctx.gfx.bake_reflection_probe(&mut ctx.world, much).unwrap_err();
        assert_eq!(e.kind(), crate::error::ErrorKind::Limit);
    }

    #[test]
    fn levels_after_each_other_all_get_their_probes() {
        let mut ctx = game();
        for level in 0..10 {
            let list = [ctx.world.spawn(baked(0.0)), ctx.world.spawn(baked(20.0))];
            for e in list {
                ctx.gfx.bake_reflection_probe(&mut ctx.world, e).unwrap();
            }
            let own = ctx.world.spawn(refreshing(40.0));
            frame(&mut ctx, 0.0);
            let slots = [list[0], list[1], own].map(|e| content(&ctx, e));
            assert!(slots.iter().all(|&slot| slot != 0), "level {level}: {slots:?}");
            for e in list.into_iter().chain([own]) {
                ctx.world.despawn(e);
            }
        }
        assert!(ctx.gfx.assets3d.probes.captures.len() <= 4);
    }

    #[test]
    fn a_saved_probe_is_captured_again() {
        let mut ctx = game();
        for x in [0.0, 20.0] {
            let e = ctx.world.spawn(baked(x));
            ctx.gfx.bake_reflection_probe(&mut ctx.world, e).unwrap();
        }
        let save = ctx.world.save().unwrap();
        // In a new run, and over a level of the same one.
        let mut later = game();
        later.world.load(&save).unwrap();
        frame(&mut later, 0.0);
        let mut asked: Vec<f32> = later.gfx.assets3d.probes.in_flight.iter().map(|(_, at)| at.x).collect();
        asked.sort_by(f32::total_cmp);
        assert_eq!(asked, [0.0, 20.0]);
        let mut slots: Vec<u32> = later
            .world
            .query::<&ReflectionProbe3D>()
            .iter()
            .map(|p| p.content)
            .collect();
        slots.sort_unstable();
        assert_eq!(slots, [1, 2]);
        // Loading it once more, as a rollback does, keeps what is there.
        frame(&mut later, 0.0);
        later.world.load(&save).unwrap();
        frame(&mut later, 0.0);
        assert!(later.gfx.assets3d.probes.in_flight.is_empty());
    }

    #[test]
    fn with_more_probes_than_slots_the_nearest_have_them_without_a_jump() {
        let mut ctx = game();
        let list: Vec<Entity> = (0..6).map(|i| ctx.world.spawn(refreshing(i as f32 * 20.0))).collect();
        let shown = |ctx: &Ctx| -> Vec<bool> { list.iter().map(|&e| content(ctx, e) != 0).collect() };
        frame(&mut ctx, 0.0);
        assert_eq!(shown(&ctx), [true, true, true, true, false, false]);
        // Walks to the other end, and stays.
        let mut hidden = [0.0; 4];
        let mut owners = ctx.gfx.assets3d.probes.slots.map(|s| s.owner);
        for i in 0..120 {
            frame(&mut ctx, (i as f32 * 2.0).min(100.0));
            for (i, slot) in ctx.gfx.assets3d.probes.slots.iter().enumerate() {
                let jump = (slot.hidden - hidden[i]).abs();
                assert!(jump < 0.21, "{jump} in one frame");
                if slot.owner != owners[i] {
                    assert!(slot.hidden > 0.99, "nothing of it shows as it changes hands");
                }
                (hidden[i], owners[i]) = (slot.hidden, slot.owner);
            }
        }
        assert_eq!(shown(&ctx), [false, false, true, true, true, true]);
        assert_eq!(hidden, [0.0; 4]);
    }
}
