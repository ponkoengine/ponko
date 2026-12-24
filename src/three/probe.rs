//! What `src/three/probe.rs` in `crates/ponko_render` leaves to the engine.

use crate::d3::Transform as Transform3D;
use crate::error::OrPanic as _;
use crate::gfx::Graphics;
use glam::Vec3;
use ponko_ecs::{Entity, World};
#[allow(unused_imports)]
pub use ponko_render::three::probe::*;

/// # Making reflection probes
impl Graphics {
    /// Queue six 128² HDR scene views and GGX filtering on the next rendered
    /// frame, for the probe on `entity` of `world` (the game's is `ctx.world`). Calling again refreshes the same content. At most four captures
    /// can be allocated in a context. Headless simulation queues no GPU work.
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
    /// probe's volume or intensity is zero or its content is unknown,
    /// [`Limit`](crate::error::ErrorKind::Limit) if four captures are already
    /// allocated.
    pub fn bake_reflection_probe(&mut self, world: &mut World, entity: Entity) -> Result<(), crate::error::Error> {
        let (slot, center) = self.probe_slot(world, entity, true)?;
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
    /// finishes first. Headless simulation queues no GPU work.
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
        if probe.content != 0 {
            if probe.content as usize > self.assets3d.probes.captures.len() {
                return Err(Error::new(ErrorKind::Invalid, "invalid reflection content"));
            }
            return Ok((probe.content, center));
        }
        if self.assets3d.probes.captures.len() == 4 {
            return Err(Error::new(
                ErrorKind::Limit,
                "four reflection environments are already allocated",
            ));
        }
        let faces = std::array::from_fn(|_| self.make_render_target(128, 128).or_panic().texture);
        self.assets3d.probes.captures.push(faces);
        let slot = self.assets3d.probes.captures.len() as u32;
        world.get_mut::<ReflectionProbe3D>(entity).unwrap().content = slot;
        self.assets3d.probes.refresh.slots[slot as usize - 1] = Refreshing {
            filled,
            ..Default::default()
        };
        Ok((slot, center))
    }

    /// Engine side, before collecting the frame's views: gives new
    /// refreshing probes a slot, then runs the refresh scheduler for one
    /// frame of `dt` seconds into `steps`.
    pub(crate) fn schedule_probe_refresh(
        &mut self,
        world: &mut World,
        dt: f32,
        lighting: &LightingKey,
        steps: &mut Vec<RefreshStep>,
    ) {
        let mut fresh = std::mem::take(&mut self.assets3d.probes.fresh);
        fresh.clear();
        // A probe that can't have a slot (four are in use, or its box is
        // empty) stays on the sky, as an unbaked probe does, and isn't
        // tried again every frame.
        if self.assets3d.probes.captures.len() < 4 {
            world
                .query::<(Entity, &Transform3D, &ReflectionProbe3D, &ReflectionRefresh3D)>()
                .for_each(|(e, t, p, r)| {
                    if p.content == 0 && r.when != ProbeRefresh::Never && p.weight(t.position, t.position) > 0.0 {
                        fresh.push(e);
                    }
                });
        }
        for &e in &fresh {
            let _ = self.probe_slot(world, e, false);
        }
        self.assets3d.probes.fresh = fresh;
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
        self.assets3d.probes.refresh.replaced(slot);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refreshing_probe_gets_a_slot_by_itself_unless_none_is_free() {
        let mut ctx = crate::prelude::Ctx::new(1.0 / 60.0, glam::Vec2::ONE);
        ctx.set_headless(true);
        let refreshing = || {
            (
                Transform3D::default(),
                ReflectionProbe3D::default(),
                ReflectionRefresh3D::default(),
            )
        };
        let first = ctx.world.spawn(refreshing());
        let mut steps = Vec::new();
        ctx.gfx
            .schedule_probe_refresh(&mut ctx.world, 0.1, &[0.0; 43], &mut steps);
        let slot = ctx.world.get::<ReflectionProbe3D>(first).unwrap().content;
        assert_eq!(slot, 1);
        assert_eq!(steps[0], RefreshStep::Seed(1), "it starts from the sky: {steps:?}");
        assert!(matches!(steps[1], RefreshStep::Capture { slot: 1, face: 0, .. }));
        for _ in 0..3 {
            let e = ctx.world.spawn((Transform3D::default(), ReflectionProbe3D::default()));
            ctx.gfx.bake_reflection_probe(&mut ctx.world, e).unwrap();
        }
        let fifth = ctx.world.spawn(refreshing());
        for _ in 0..3 {
            steps.clear();
            ctx.gfx
                .schedule_probe_refresh(&mut ctx.world, 0.1, &[0.0; 43], &mut steps);
        }
        assert_eq!(ctx.world.get::<ReflectionProbe3D>(fifth).unwrap().content, 0);
        assert!(steps.iter().all(|s| !matches!(s, RefreshStep::Seed(5))));
    }
}
