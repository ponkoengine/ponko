//! What a system asks the whole game for while it is busy with one part of
//! it: [`Later`], the `later` field of [`Ctx`].
//!
//! See [Systems](https://ponko.dev/guide/systems.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

use std::borrow::Borrow;
use std::collections::VecDeque;

use ponko_ecs::Entity;

use crate::ctx::Ctx;
use crate::particles::EffectSettings;
use crate::scene::Placement;

/// The most that is done after one system: what asks for itself again and
/// again waits for the next one.
const MOST: usize = 10_000;

type Job = Box<dyn FnOnce(&mut Ctx)>;

/// Work for the whole game, asked for now and done right after the system:
/// `ctx.later`. So a loop over entities or events can play an effect, shake
/// the camera or spawn a prefab, which need all of [`Ctx`] while the loop
/// has a part of it.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d2::{ParticleSettings, Transform};
///
/// #[derive(Component)]
/// struct Foe { health: f32 }
///
/// fn burn(ctx: &mut Ctx) {
///     let smoke = ParticleSettings::default().with_burst(8);
///     for (e, t, foe) in ctx.world.query::<(Entity, &Transform, &mut Foe)>().iter() {
///         foe.health -= 1.0;
///         if foe.health <= 0.0 {
///             ctx.commands.despawn(e);
///             ctx.later.shake_camera(0.3);
///             ctx.later.play_effect(&smoke, t.position);
///         }
///     }
/// }
/// # Game::new("t", 1, 1).sim_system(burn).run_headless_with(1, |ctx| {
/// #     ctx.world.spawn((Transform::default(), Foe { health: 1.0 }));
/// # });
/// ```
///
/// When it is done:
///
/// - After the system that asked, before the next one, once the system's
///   [`commands`](Ctx::commands) are applied. In the order asked for.
/// - What a piece of work asks for itself comes after everything that waits
///   already, before the next system too.
/// - A load ([`Ctx::load_scene`]) drops what still waits, as it drops
///   commands: it was meant for the old entities.
///
/// A system that gets a part of the game instead of [`Ctx`]
/// ([`SystemView`](crate::system_view::SystemView)) has no `later`. It
/// sends an event.
#[derive(Default)]
pub struct Later {
    jobs: VecDeque<Job>,
}

impl Later {
    /// Runs `work` with the whole game once the system returns.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// struct Won { level: u32 }
    ///
    /// fn celebrate(ctx: &mut Ctx) {
    ///     for won in ctx.events.read::<Won>() {
    ///         let next = won.level + 1;
    ///         ctx.later.run(move |ctx| begin(ctx, next));
    ///     }
    /// }
    ///
    /// fn begin(ctx: &mut Ctx, level: u32) {
    ///     ctx.ui.toast(format!("Level {level}"));
    /// }
    /// # Game::new("t", 1, 1).sim_system(celebrate).run_headless_with(1, |ctx| {
    /// #     ctx.events.send(Won { level: 1 });
    /// # });
    /// ```
    ///
    /// The closure is `move` and takes copies of what it needs: what it
    /// borrowed from the query is gone by then.
    pub fn run(&mut self, work: impl FnOnce(&mut Ctx) + 'static) {
        self.jobs.push_back(Box::new(work));
    }

    /// [`Ctx::play_effect`], once the system returns. To turn the effect or
    /// let it follow somebody, play it in [`run`](Self::run):
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::d2::{ParticleSettings, Transform};
    /// # fn hit(ctx: &mut Ctx, sparks: &ParticleSettings) {
    /// for (e, t) in ctx.world.query::<(Entity, &Transform)>().iter() {
    ///     let (sparks, at) = (sparks.clone(), t.position);
    ///     ctx.later.run(move |ctx| {
    ///         ctx.play_effect(&sparks, at).facing(Vec2::X).attached_to(e);
    ///     });
    /// }
    /// # }
    /// # Game::new("t", 1, 1).run_headless_with(0, |ctx| hit(ctx, &ParticleSettings::default()));
    /// ```
    pub fn play_effect<S>(&mut self, settings: &S, at: impl Into<S::At>)
    where
        S: EffectSettings + ToOwned + ?Sized + 'static,
        S::Owned: 'static,
        S::At: 'static,
    {
        let (settings, at) = (settings.to_owned(), at.into());
        self.run(move |ctx| {
            ctx.play_effect::<S>(settings.borrow(), at);
        });
    }

    /// [`Ctx::shake_camera`], once the system returns.
    pub fn shake_camera(&mut self, trauma: f32) {
        self.run(move |ctx| ctx.shake_camera(trauma));
    }

    /// [`Ctx::spawn_prefab`], once the system returns. A prefab that can't
    /// be spawned is told as an error. To change what it spawned, spawn it
    /// in [`run`](Self::run).
    pub fn spawn_prefab(&mut self, path: &str, at: impl Into<Placement>) {
        let (path, at) = (path.to_string(), at.into());
        self.run(move |ctx| {
            if let Err(e) = ctx.spawn_prefab(&path, at) {
                ponko_base::say!(Error, "{e}");
            }
        });
    }

    /// [`Ctx::despawn_prefab`], once the system returns.
    pub fn despawn_prefab(&mut self, root: Entity) {
        self.run(move |ctx| {
            ctx.despawn_prefab(root);
        });
    }

    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Drops what waits: it is about a world that is gone.
    pub(crate) fn clear(&mut self) {
        self.jobs.clear();
    }
}

/// Does what waits in `ctx.later`.
pub(crate) fn work_off(ctx: &mut Ctx) {
    for _ in 0..MOST {
        let Some(job) = ctx.later.jobs.pop_front() else { return };
        job(ctx);
        ctx.apply_world_commands();
        ctx.get_levels_ready();
    }
    if !ctx.later.is_empty() {
        ponko_base::say!(
            Warn,
            "ctx.later: {MOST} pieces of work after one system, and more were asked for: the rest waits for the \
             next system. Does one ask for itself again? For something every tick, write a system"
        );
    }
}
