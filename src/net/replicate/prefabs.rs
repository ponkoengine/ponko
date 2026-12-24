//! Replicated prefabs: the server spawns a file, and every player gets the
//! same thing with its look, its sound and its parts.

use std::sync::Arc;

use ponko_ecs::{Component, Entity, World};

use super::{Replicated, Replication, ReplicationRole};
use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use crate::scene::{Placement, PrefabParts};

/// What a game does with an entity that appeared.
type Dress = Arc<dyn Fn(&mut Ctx, Entity) + Send + Sync>;

/// What [`Replication::on_spawn`] runs.
#[derive(Clone)]
pub(super) struct Hook {
    has: fn(&World, Entity) -> bool,
    run: Dress,
}

#[cfg(feature = "3d")]
type Missing = (Option<crate::texture::Texture>, Option<crate::three::Mesh>);
#[cfg(not(feature = "3d"))]
type Missing = (Option<crate::texture::Texture>,);

/// The declared prefabs and what is done with an entity that appears.
#[derive(Default)]
pub(super) struct Looks {
    /// The files, in the order they were declared: they travel by number.
    pub(super) prefabs: Vec<String>,
    /// Takes a component off that only the server needs.
    server_only: Vec<fn(&mut World, Entity)>,
    hooks: Vec<Hook>,
    /// Entities that appeared and wait for the hooks.
    pub(super) arrived: Vec<Entity>,
    /// Prefabs whose replicated entity is gone.
    pub(super) gone: Vec<Entity>,
    /// The files were read.
    loaded: bool,
    /// Said once that nothing places prefabs on the clients.
    told: bool,
    /// What stands in for a prefab whose file is missing, in 2D and 3D.
    missing: Missing,
}

impl Looks {
    /// Takes off `e` and its parts what only the server needs.
    pub(super) fn take_server_only(&self, world: &mut World, e: Entity) {
        for m in members(world, e) {
            self.server_only.iter().for_each(|take| take(world, m));
        }
    }
}

impl Replication {
    /// Declares a prefab the server spawns with
    /// [`Ctx::spawn_replicated`]: on every machine it appears with all that
    /// is in the file (sprite, model, collider, sound, parts), and the
    /// replicated components on top. Only the file's place in this list
    /// travels.
    ///
    /// ```
    /// use ponko::net::Replication;
    /// let replication = Replication::new()
    ///     .interpolated::<ponko::d2::Transform>() // where it is
    ///     .prefab("prefabs/crab.json");
    /// # let _ = replication;
    /// ```
    ///
    /// # Panics
    /// If the prefab is declared twice.
    #[must_use]
    pub fn prefab(mut self, path: impl Into<String>) -> Self {
        self.add_prefab(path);
        self
    }

    /// [`prefab`](Self::prefab) on the replication a game already has.
    ///
    /// # Panics
    /// If the prefab is declared twice.
    pub fn add_prefab(&mut self, path: impl Into<String>) {
        let path = path.into();
        let looks = &mut self.declare().looks;
        assert!(
            !looks.prefabs.contains(&path),
            "Replication: the prefab {path} is declared twice; declare each file once"
        );
        looks.prefabs.push(path);
        looks.loaded = false;
    }

    /// `T` stays on the server: it is taken off replicated prefabs, and off
    /// their parts, on a client (the brain of a monster, a spawner).
    ///
    /// ```
    /// use ponko::net::Replication;
    /// use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Mood;
    /// let replication = Replication::new().prefab("prefabs/crab.json").server_only::<Mood>();
    /// # let _ = replication;
    /// ```
    #[must_use]
    pub fn server_only<T: Component>(mut self) -> Self {
        self.declare().looks.server_only.push(|world, e| {
            world.remove::<T>(e);
        });
        self
    }

    /// Runs `dress` once for each replicated entity with a `T` that appears,
    /// on every machine, the server's own included: where something spawned
    /// in code gets its look. Its replicated components are there already.
    /// What comes from a [`prefab`](Self::prefab) file needs none.
    ///
    /// ```
    /// use ponko::net::{Replicate, Replication};
    /// use ponko::prelude::*;
    /// #[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
    /// struct Orb(u8);
    /// let replication = Replication::new().component::<Orb>().on_spawn::<Orb>(|ctx, e| {
    ///     let texture = ctx.gfx.load_texture("orb.png");
    ///     ctx.world.insert(e, Sprite::new(texture));
    /// });
    /// # let _ = replication;
    /// ```
    #[must_use]
    pub fn on_spawn<T: Component>(mut self, dress: impl Fn(&mut Ctx, Entity) + Send + Sync + 'static) -> Self {
        self.declare().looks.hooks.push(Hook {
            has: |world, e| world.get::<T>(e).is_some(),
            run: Arc::new(dress),
        });
        self
    }
}

/// # Playing over the network
impl Ctx {
    /// Server: spawns a declared [`prefab`](Replication::prefab) for every
    /// player, those who join later included, and returns its root here. A
    /// game played alone and a host that plays call the same thing. Take it
    /// away with [`despawn_prefab`](Self::despawn_prefab).
    ///
    /// Where it is travels as every other component does: declare its
    /// `Transform` (`.interpolated::<Transform>()`).
    ///
    /// ```no_run
    /// use ponko::net::{Replicated, SpawnPlayer};
    /// use ponko::prelude::*;
    /// fn spawn_players(ctx: &mut Ctx) {
    ///     for new in ctx.events.read::<SpawnPlayer>().to_vec() {
    ///         ctx.spawn_replicated("prefabs/player.json", Vec2::ZERO, Replicated::owned_by(new.player))
    ///             .expect("the player's prefab");
    ///     }
    /// }
    /// # let _ = spawn_players;
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`spawn_prefab`](Self::spawn_prefab), and
    /// [`ErrorKind::Invalid`] if the prefab isn't declared or this machine
    /// isn't the server.
    pub fn spawn_replicated(&mut self, path: &str, at: impl Into<Placement>, how: Replicated) -> Result<Entity, Error> {
        let invalid = |why: String| Err(Error::new(ErrorKind::Invalid, why).with_path(path));
        if !self.net.is_server() {
            return invalid(format!(
                "only the server spawns {path} for everyone: return early unless ctx.net.is_server()"
            ));
        }
        let number = self
            .net
            .replication
            .inner
            .as_ref()
            .and_then(|i| i.looks.prefabs.iter().position(|p| p == path));
        let Some(number) = number else {
            return invalid(format!(
                "{path} isn't declared: add .prefab(\"{path}\") to the Replication"
            ));
        };
        let e = self.spawn_prefab(path, at)?;
        let mark = Replicated {
            prefab: number as u16 + 1,
            ..how
        };
        self.world.insert(e, mark);
        if let Some(inner) = &mut self.net.replication.inner
            && !inner.looks.told
            && !inner.placed
            && !inner.kinds.iter().any(|k| k.places())
        {
            inner.looks.told = true;
            ponko_base::say!(
                Warn,
                "{path} will be where its file says on the other machines, because nothing declared says \
                 where it is: add .interpolated::<Transform>() to the Replication"
            );
        }
        Ok(e)
    }

    /// After a step of replication: takes away the prefabs that left, spawns
    /// those that came, and runs [`Replication::on_spawn`].
    pub(crate) fn dress_replicas(&mut self) {
        let Some(inner) = &mut self.net.replication.inner else {
            return;
        };
        for e in std::mem::take(&mut inner.looks.gone) {
            self.despawn_prefab(e);
        }
        self.load_replicated_prefabs();
        while let Some((id, number)) = self
            .net
            .replication
            .inner
            .as_mut()
            .and_then(|i| i.client.next_awaiting())
        {
            let path = self.net.replication.inner.as_ref();
            let path = path.and_then(|i| i.looks.prefabs.get(usize::from(number) - 1)).cloned();
            let (e, found) = match path.as_deref().map(|p| (p, self.spawn_prefab_as_saved(p))) {
                Some((_, Ok(e))) => (e, true),
                Some((path, Err(e))) => {
                    self.say_once(path, &e);
                    (self.world.spawn((PrefabParts(Vec::new()),)), false)
                }
                None => (self.world.spawn((PrefabParts(Vec::new()),)), false),
            };
            if let Some(inner) = &mut self.net.replication.inner {
                inner.looks.take_server_only(&mut self.world, e);
                let inputs = inner.inputs.as_deref_mut();
                inner
                    .client
                    .put(id, e, &inner.kinds, inner.stride, &mut self.world, inputs);
                inner.looks.arrived.push(e);
            }
            if !found {
                self.show_missing(e);
            }
        }
        let Some(inner) = self
            .net
            .replication
            .inner
            .as_mut()
            .filter(|i| !i.looks.arrived.is_empty())
        else {
            return;
        };
        let arrived = std::mem::take(&mut inner.looks.arrived);
        let hooks = inner.looks.hooks.clone();
        let is_client = inner.role == ReplicationRole::Client;
        for e in arrived {
            for hook in &hooks {
                if (hook.has)(&self.world, e) {
                    (hook.run)(self, e);
                }
            }
            if is_client {
                members(&self.world, e).iter().for_each(|&m| follow(&mut self.world, m));
            }
        }
    }

    /// Reads the declared files before the first one is needed, so that
    /// nothing stutters when it appears.
    fn load_replicated_prefabs(&mut self) {
        let Some(inner) = &mut self.net.replication.inner else {
            return;
        };
        if inner.looks.loaded || inner.role == ReplicationRole::Off {
            return;
        }
        inner.looks.loaded = true;
        for path in inner.looks.prefabs.clone() {
            if let Err(e) = self.load_prefab(&path) {
                self.say_once(&path, &e);
            }
        }
    }

    /// Names a prefab file that can't be used, the first time.
    fn say_once(&mut self, path: &str, e: &Error) {
        let Some(inner) = &mut self.net.replication.inner else {
            return;
        };
        if inner.broken.insert(path.to_string()) {
            ponko_base::say!(Error, "the replicated prefab {path} can't be shown: {}", e.message());
        }
    }

    /// A placeholder nobody overlooks, for a prefab whose file is missing.
    fn show_missing(&mut self, e: Entity) {
        const PINK: crate::color::Color = crate::color::Color::rgb(1.0, 0.0, 1.0);
        let Some(inner) = &mut self.net.replication.inner else {
            return;
        };
        let missing = &mut inner.looks.missing;
        #[cfg(feature = "3d")]
        if self.world.get::<crate::d3::Transform>(e).is_some() {
            let cube = *missing
                .1
                .get_or_insert_with(|| self.gfx.create_plain_mesh(&crate::three::MeshData::cube(1.0)));
            self.world.insert(e, crate::three::Model::new(cube).with_color(PINK));
            return;
        }
        if self.world.get::<crate::d2::Transform>(e).is_some() {
            let texture = *missing
                .0
                .get_or_insert_with(|| self.gfx.create_texture(32, 32, &[255; 32 * 32 * 4]));
            self.world.insert(e, crate::d2::Sprite::new(texture).with_color(PINK));
        }
    }
}

/// `root` and the parts its prefab has.
fn members(world: &World, root: Entity) -> Vec<Entity> {
    let mut all = vec![root];
    if let Some(parts) = world.get::<PrefabParts>(root) {
        all.extend(parts.0.iter().copied());
    }
    all
}

/// On a client a body goes where the server says: it pushes others and isn't
/// moved by gravity or a push.
fn follow(world: &mut World, e: Entity) {
    #[cfg(feature = "physics")]
    if let Some(body) = world.get_mut::<crate::physics::RigidBody>(e)
        && body.kind == crate::collision::BodyKind::Dynamic
    {
        body.kind = crate::collision::BodyKind::Kinematic;
    }
    #[cfg(feature = "physics3d")]
    if let Some(body) = world.get_mut::<crate::d3::RigidBody>(e)
        && body.kind == crate::collision::BodyKind::Dynamic
    {
        body.kind = crate::collision::BodyKind::Kinematic;
    }
    let _ = (world, e);
}
