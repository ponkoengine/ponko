//! What a thing is made of, as a shot or a step finds it ([`Surface`]), and
//! what the physics worlds know of it and of who hangs off whom ([`Kin`]).

use std::collections::HashMap;
use std::fmt;
use std::sync::{LazyLock, PoisonError, RwLock};

use ponko_ecs::{Changed, Component, Entity, Or, Tick, World};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::attach::Attached;
#[cfg(feature = "3d")]
use crate::attach::Attached3D;
use crate::ctx::Ctx;
use crate::hierarchy::WorldHierarchy as _;

/// What an entity is made of: `"wood"`, `"metal"`, `"grass"`, whatever words
/// the game uses for its sounds, dust and bullet holes.
///
/// [`Ctx::surface`](crate::ctx::Ctx::surface) tells it of what a ray hit, and
/// a character's [`ground`](crate::d3::Character::ground) of what it stands
/// on. It counts for everything attached to the entity as well, so one on a
/// house is enough for its door. Without one, the material's name in the
/// model's file, the layer painted on a terrain and the class of a level's
/// tile say it.
///
/// ```
/// use ponko::prelude::*;
/// # let mut world = World::new();
/// world.spawn((d3::Transform::default(), d3::Collider::cuboid(Vec3::ONE), Surface::new("wood")));
/// // Ice says how slippery it is too, whatever its collider says.
/// let ice = Surface::new("ice").friction(0.02);
/// assert_eq!(ice.name, "ice");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Component)]
#[serde(default, deny_unknown_fields)]
pub struct Surface {
    /// What it is made of, in the game's own words.
    pub name: SurfaceId,
    /// In place of its collider's friction: 0 ice, 1 rubber.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[field(range = 0.0..=1.0)]
    pub friction: Option<f32>,
    /// In place of its collider's bounciness: 0 none, 1 keeps all its speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[field(range = 0.0..=1.0)]
    pub restitution: Option<f32>,
}

impl Surface {
    /// Made of `name`, with its collider's friction and bounciness.
    #[must_use]
    pub fn new(name: impl Into<SurfaceId>) -> Self {
        Self {
            name: name.into(),
            friction: None,
            restitution: None,
        }
    }

    /// With this friction in place of the collider's.
    #[must_use]
    pub fn friction(self, friction: f32) -> Self {
        Self {
            friction: Some(friction),
            ..self
        }
    }

    /// With this bounciness in place of the collider's.
    #[must_use]
    pub fn restitution(self, restitution: f32) -> Self {
        Self {
            restitution: Some(restitution),
            ..self
        }
    }
}

/// The name of a [`Surface`], as small as a number: quick to copy and to
/// compare. Empty if nobody said what something is made of.
///
/// ```
/// use ponko::prelude::*;
/// let hit = SurfaceId::from("wood");
/// assert!(hit == "wood" && hit != SurfaceId::from("stone"));
/// let sound = match hit.as_str() {
///     "wood" => "sounds/knock.ogg",
///     "stone" => "sounds/clack.ogg",
///     _ => "sounds/thud.ogg",
/// };
/// assert_eq!(sound, "sounds/knock.ogg");
/// assert!(SurfaceId::default().is_empty());
/// ```
///
/// The first 64 bytes of a name count. Its number is only the same while the
/// program runs: files hold the name.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct SurfaceId(u32);

const LONGEST: usize = 64;
/// Names are never forgotten, and files bring theirs: so many are enough.
const MOST_NAMES: usize = 1 << 16;

struct Names {
    list: Vec<&'static str>,
    index: HashMap<&'static str, u32>,
}

static NAMES: LazyLock<RwLock<Names>> = LazyLock::new(|| {
    RwLock::new(Names {
        list: vec![""],
        index: HashMap::from([("", 0)]),
    })
});

impl SurfaceId {
    /// The name, `""` if nobody said.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        let names = NAMES.read().unwrap_or_else(PoisonError::into_inner);
        names.list.get(self.0 as usize).copied().unwrap_or_default()
    }

    /// Whether nobody said what it is.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Its number, for the C interface: 0 for nobody said.
    #[doc(hidden)]
    #[must_use]
    pub const fn to_raw(self) -> u32 {
        self.0
    }

    /// The name with this number; one nobody has has no name either.
    #[doc(hidden)]
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// This one, or `other` if it is empty.
    #[must_use]
    pub(crate) fn or(self, other: impl FnOnce() -> Self) -> Self {
        if self.is_empty() { other() } else { self }
    }
}

impl From<&str> for SurfaceId {
    fn from(name: &str) -> Self {
        let name = &name[..name.floor_char_boundary(LONGEST)];
        if let Some(&id) = (NAMES.read().unwrap_or_else(PoisonError::into_inner)).index.get(name) {
            return Self(id);
        }
        let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(&id) = names.index.get(name) {
            return Self(id);
        }
        if names.list.len() >= MOST_NAMES {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                ponko_base::say!(
                    Warn,
                    "warning: over {MOST_NAMES} different names of surfaces: more are left out"
                );
            });
            return Self::default();
        }
        let id = names.list.len() as u32;
        let kept: &'static str = Box::leak(Box::<str>::from(name));
        names.list.push(kept);
        names.index.insert(kept, id);
        Self(id)
    }
}

impl From<&String> for SurfaceId {
    fn from(name: &String) -> Self {
        Self::from(name.as_str())
    }
}

impl From<String> for SurfaceId {
    fn from(name: String) -> Self {
        Self::from(name.as_str())
    }
}

impl PartialEq<str> for SurfaceId {
    fn eq(&self, name: &str) -> bool {
        self.as_str() == name
    }
}

impl PartialEq<&str> for SurfaceId {
    fn eq(&self, name: &&str) -> bool {
        self.as_str() == *name
    }
}

impl fmt::Display for SurfaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

impl fmt::Debug for SurfaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl Serialize for SurfaceId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SurfaceId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from(String::deserialize(deserializer)?))
    }
}

/// What [`Ctx::surface`] tells the surface of: the hits of the 2D and 3D
/// queries.
pub trait SurfaceAt {
    #[doc(hidden)]
    fn surface_in(&self, ctx: &Ctx) -> SurfaceId;
}

/// # What things are made of
impl Ctx {
    /// What the thing that was `hit` is made of there: `"wood"`, `"metal"`,
    /// for the sound, the dust and the hole. Empty if nobody said.
    ///
    /// The first of these that says it:
    /// 1. the [`Surface`] of the entity;
    /// 2. the name of the material of the triangle that was hit, if the
    ///    collider is the mesh of a model (its triangles, not a hull);
    /// 3. on a terrain, the layer painted strongest there: its `"surface"`,
    ///    or else the name of its texture;
    /// 4. the `Surface` of the nearest entity it is attached to that has one.
    ///
    /// The solid tiles of a level have their class as their `Surface`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// /// What a shot sounds like where it lands.
    /// fn impact(ctx: &Ctx, eye: Vec3, ahead: Vec3) -> Option<&'static str> {
    ///     let hit = ctx.physics3d.cast_ray(eye, ahead, 100.0, d3::QueryFilter::default())?;
    ///     Some(match ctx.surface(&hit).as_str() {
    ///         "wood" => "sounds/knock.ogg",
    ///         "metal" => "sounds/clang.ogg",
    ///         _ => "sounds/thud.ogg",
    ///     })
    /// }
    /// # let _ = impact;
    /// ```
    #[must_use]
    pub fn surface(&self, hit: &impl SurfaceAt) -> SurfaceId {
        hit.surface_in(self)
    }
}

/// The entities a query looks through, up to eight:
/// [`QueryFilter::exclude`](crate::d3::QueryFilter::exclude).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Excluded {
    entities: [Entity; Self::MAX],
    count: u8,
    /// A bit for each that is meant with all that is attached to it.
    trees: u8,
}

impl Default for Excluded {
    fn default() -> Self {
        Self::NONE
    }
}

impl Excluded {
    /// None: a query sees everything.
    pub const NONE: Self = Self {
        entities: [Entity::NOBODY; Self::MAX],
        count: 0,
        trees: 0,
    };
    /// So many entities fit.
    pub const MAX: usize = 8;

    /// The entities, in the order they were added.
    #[must_use]
    pub fn entities(&self) -> &[Entity] {
        &self.entities[..usize::from(self.count)]
    }

    /// Adds `entity`, with all that is attached to it if `tree`. More than
    /// [`MAX`](Self::MAX) are left out, which is said once.
    pub fn add(&mut self, entity: Entity, tree: bool) {
        let at = match self.entities().iter().position(|&e| e == entity) {
            Some(at) => at,
            None if usize::from(self.count) == Self::MAX => {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    ponko_base::say!(
                        Warn,
                        "warning: a query looks through {} entities at most, more are not left out: put what it \
                         shouldn't see on a collision layer of its own and name the others with \
                         `QueryFilter::layers`",
                        Self::MAX
                    );
                });
                return;
            }
            None => {
                self.count += 1;
                usize::from(self.count) - 1
            }
        };
        self.entities[at] = entity;
        self.trees |= u8::from(tree) << at;
    }

    /// The one entity it is, if it is no more than that.
    pub(crate) fn single(&self) -> Option<Entity> {
        (self.count == 1 && self.trees == 0).then_some(self.entities[0])
    }

    /// Whether a query looks through `entity`.
    pub(crate) fn has(&self, entity: Entity, kin: &Kin) -> bool {
        self.entities().contains(&entity)
            || self.trees != 0
                && kin.above(entity).any(|up| {
                    let at = self.entities().iter().position(|&e| e == up);
                    at.is_some_and(|at| self.trees & (1 << at) != 0)
                })
    }
}

/// Which entity hangs off which and what they are made of, as the last
/// physics step found them: queries have no world to ask.
#[derive(Default)]
pub(crate) struct Kin {
    parents: HashMap<Entity, Entity>,
    surfaces: HashMap<Entity, SurfaceId>,
    since: Option<Tick>,
    world_loads: u64,
}

impl Kin {
    /// Looks at every entity again at the next step: the world is another.
    pub(crate) fn forget(&mut self) {
        self.since = None;
    }

    /// Takes over what changed since the last step.
    pub(crate) fn sync(&mut self, world: &mut World) {
        world.track_changes::<Surface>();
        world.track_changes::<Attached>();
        #[cfg(feature = "3d")]
        world.track_changes::<Attached3D>();
        let loads = crate::reflect::world_loads(world);
        if self.world_loads != loads {
            self.world_loads = loads;
            self.since = None;
        }
        let since = self.since.filter(|&t| t >= world.history_start());
        self.since = Some(world.advance_change_tick());
        let mut changed = Vec::new();
        match since {
            Some(since) => {
                changed.extend_from_slice(world.removed_since::<Surface>(since));
                changed.extend_from_slice(world.removed_since::<Attached>(since));
                #[cfg(feature = "3d")]
                changed.extend_from_slice(world.removed_since::<Attached3D>(since));
                let query = world.query::<Entity>().include_disabled();
                #[cfg(feature = "3d")]
                let query = query.filter::<Or<(Changed<Surface>, Changed<Attached>, Changed<Attached3D>)>>();
                #[cfg(not(feature = "3d"))]
                let query = query.filter::<Or<(Changed<Surface>, Changed<Attached>)>>();
                query.since(since).for_each(|e| changed.push(e));
            }
            None => {
                self.parents.clear();
                self.surfaces.clear();
                (world.query::<(Entity, &Surface)>().include_disabled()).for_each(|(e, _)| changed.push(e));
                (world.query::<(Entity, &Attached)>().include_disabled()).for_each(|(e, _)| changed.push(e));
                #[cfg(feature = "3d")]
                (world.query::<(Entity, &Attached3D)>().include_disabled()).for_each(|(e, _)| changed.push(e));
            }
        }
        for e in changed {
            match world.parent(e) {
                Some(up) => drop(self.parents.insert(e, up)),
                None => drop(self.parents.remove(&e)),
            }
            match world.get::<Surface>(e) {
                Some(surface) => drop(self.surfaces.insert(e, surface.name)),
                None => drop(self.surfaces.remove(&e)),
            }
        }
    }

    /// The entities above `entity`, the nearest first.
    fn above(&self, entity: Entity) -> impl Iterator<Item = Entity> + '_ {
        // A loop of attachments, possible for a moment, comes to an end.
        std::iter::successors(self.parents.get(&entity), |up| self.parents.get(up))
            .take(64)
            .copied()
    }

    /// What `entity` itself is made of.
    pub(crate) fn surface(&self, entity: Entity) -> SurfaceId {
        self.surfaces.get(&entity).copied().unwrap_or_default()
    }

    /// What the nearest entity above `entity` that says it is made of.
    pub(crate) fn surface_above(&self, entity: Entity) -> SurfaceId {
        let mut up = self.above(entity).map(|e| self.surface(e));
        up.find(|s| !s.is_empty()).unwrap_or_default()
    }
}
