//! Collision layers: names for what a collider is, and which of them touch
//! ([`CollisionLayers`]).

use std::collections::HashMap;
use std::fmt;
use std::sync::{LazyLock, PoisonError, RwLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::reflect::parts::{Layer, Part};

/// Which colliders touch which, in bits: a collider is a member of the
/// groups in `memberships` (one bit each, 32 groups) and touches colliders
/// whose memberships share a bit with its `filter`. Both sides must agree.
///
/// Named [layers](CollisionLayers) are the easier way to say it, and become
/// these bits; use them directly where one collider needs a rule of its own.
///
/// ```
/// use ponko::collision::CollisionGroups;
/// const PLAYER: u32 = 1 << 0;
/// const DEBRIS: u32 = 1 << 1;
/// // Debris hits everything except other debris.
/// let debris = CollisionGroups::new(DEBRIS, !DEBRIS);
/// assert!(!debris.touches(debris));
/// assert!(debris.touches(CollisionGroups::new(PLAYER, u32::MAX)));
/// assert_eq!(CollisionGroups::default(), CollisionGroups::ALL);
/// ```
#[derive(ponko_macros::Describe, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[repr(C)]
pub struct CollisionGroups {
    /// The groups this collider is in.
    #[field(layers)]
    pub memberships: u32,
    /// The groups it touches.
    #[field(layers)]
    pub filter: u32,
}

impl Default for CollisionGroups {
    fn default() -> Self {
        Self::ALL
    }
}

impl CollisionGroups {
    /// In every group, touching every group.
    pub const ALL: Self = Self::new(u32::MAX, u32::MAX);
    /// In no group, touching none.
    pub const NONE: Self = Self::new(0, 0);

    /// Member of `memberships`, touching `filter`.
    ///
    /// ```
    /// use ponko::collision::CollisionGroups;
    /// let player = CollisionGroups::new(1, u32::MAX);
    /// assert_eq!((player.memberships, player.filter), (1, u32::MAX));
    /// ```
    #[must_use]
    pub const fn new(memberships: u32, filter: u32) -> Self {
        Self { memberships, filter }
    }

    /// Whether colliders with these groups and `other` touch.
    ///
    /// ```
    /// use ponko::collision::CollisionGroups;
    /// let a = CollisionGroups::new(0b01, 0b10);
    /// let b = CollisionGroups::new(0b10, 0b01);
    /// assert!(a.touches(b) && b.touches(a));
    /// assert!(!a.touches(a));
    /// ```
    #[must_use]
    pub const fn touches(self, other: Self) -> bool {
        self.memberships & other.filter != 0 && other.memberships & self.filter != 0
    }
}

/// The name of the layer every collider is on unless it says otherwise.
pub(crate) const DEFAULT_LAYER: &str = "default";
/// The longest name of a layer, in bytes.
const LONGEST: usize = 64;
/// How many different names, and lists of names, one run keeps: far more than
/// any game has. It bounds what files with made-up names can cost.
const MOST_NAMES: usize = 1 << 16; // `NAMED` leaves 16 bits

/// Every layer name this process met, and every list of names a query was
/// given, so a collider and a filter hold a number and stay `Copy`. Number 0
/// is no name at all.
struct Names {
    list: Vec<&'static [&'static str]>,
    index: HashMap<&'static [&'static str], u32>,
    /// Those an error was printed about.
    reported: Vec<u32>,
}

/// The number of [`DEFAULT_LAYER`].
const DEFAULT_ID: u32 = 1;

static NAMES: LazyLock<RwLock<Names>> = LazyLock::new(|| {
    RwLock::new(Names {
        list: vec![&[], &[DEFAULT_LAYER]],
        index: HashMap::from([(&[DEFAULT_LAYER][..], DEFAULT_ID)]),
        reported: Vec::new(),
    })
});

/// The number of these names together, the same for the same ones.
fn id_of(names: &[&str]) -> Result<u32, String> {
    fn find(all: &Names, names: &[&str]) -> Option<u32> {
        let index: &HashMap<&[&str], u32> = &all.index;
        index.get(names).copied()
    }
    if let Some(id) = find(&NAMES.read().unwrap_or_else(PoisonError::into_inner), names) {
        return Ok(id);
    }
    if names.len() > CollisionLayers::MAX + 1 {
        return Err(format!(
            "{} names, but a game has at most {} collision layers",
            names.len(),
            CollisionLayers::MAX
        ));
    }
    for name in names {
        if name.is_empty() || name.len() > LONGEST {
            return Err(format!(
                "a collision layer's name has 1 to {LONGEST} bytes, this one has {}",
                name.len()
            ));
        }
    }
    let mut all = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(id) = find(&all, names) {
        return Ok(id);
    }
    if all.list.len() >= MOST_NAMES {
        return Err(format!("over {MOST_NAMES} different names of collision layers"));
    }
    let kept: Vec<&'static str> = names.iter().map(|&n| &*Box::leak(Box::<str>::from(n))).collect();
    let kept: &'static [&'static str] = Vec::leak(kept);
    let id = all.list.len() as u32;
    all.list.push(kept);
    all.index.insert(kept, id);
    Ok(id)
}

/// The names of `id`; none for a number that isn't one (only C can make it).
fn names_of(id: u32) -> &'static [&'static str] {
    let all = NAMES.read().unwrap_or_else(PoisonError::into_inner);
    all.list.get(id as usize).copied().unwrap_or_default()
}

/// Prints what is wrong with the names of `id`, once for each.
fn report(id: u32, message: &str) {
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    if !names.reported.contains(&id) {
        names.reported.push(id);
        ponko_base::say!(Warn, "{message}");
    }
}

/// What a collider is, by the name of its layer: `"player"`, `"bullet"`,
/// `"wall"`. The game declares the names, and which of them touch, with
/// [`Game::collision_layers`](crate::game::Game::collision_layers).
///
/// A collider's `layer("bullet")` makes one from the name. In a file it is
/// the name too: `"layer": "bullet"`. Without one a collider is on
/// `"default"`, which touches everything until the game says otherwise.
/// [`CollisionGroups`] are accepted in the same place.
///
/// ```
/// use ponko::collision::{CollisionGroups, CollisionLayer};
/// assert_eq!(CollisionLayer::from("bullet").name(), Some("bullet"));
/// assert_eq!(CollisionLayer::default().name(), Some("default"));
/// assert_eq!(CollisionLayer::from(CollisionGroups::new(1, 2)).name(), None);
/// ```
///
/// A name that isn't declared is an error on stderr with the closest one
/// that is, when the collider enters the physics world; the collider is on
/// `"default"` then.
///
/// [`CollisionGroups::ALL`] by hand and `"default"` are the same.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)] // C sees it as PonkoCollisionGroups.
pub struct CollisionLayer(CollisionGroups);

/// A name in the place of groups: this in the high half of `memberships`,
/// its number in the low one, and an empty `filter`. By hand such groups
/// would touch nothing, whatever `memberships` is.
const NAMED: u32 = 0x9A3E_0000;

fn named(id: u32) -> CollisionGroups {
    CollisionGroups::new(NAMED | id, 0)
}

/// The number of the name that [`named`] put there.
fn id_in(groups: CollisionGroups) -> Option<u32> {
    (groups.filter == 0 && groups.memberships & 0xFFFF_0000 == NAMED).then_some(groups.memberships & 0xFFFF)
}

impl CollisionLayer {
    fn numbered(id: u32) -> Self {
        Self(if id == DEFAULT_ID {
            CollisionGroups::ALL
        } else {
            named(id)
        })
    }

    fn id(self) -> Option<u32> {
        if self.0 == CollisionGroups::ALL {
            return Some(DEFAULT_ID);
        }
        id_in(self.0)
    }

    /// The layer's name, or `None` for [`CollisionGroups`] given by hand.
    #[must_use]
    pub fn name(self) -> Option<&'static str> {
        self.id().and_then(|id| names_of(id).first().copied())
    }

    /// The groups given by hand, or `None` for a name.
    #[must_use]
    pub fn groups(self) -> Option<CollisionGroups> {
        self.id().is_none().then_some(self.0)
    }

    /// [`From<&str>`](Self::from) without the panic, for C.
    #[doc(hidden)]
    pub fn try_named(name: &str) -> Result<Self, String> {
        id_of(&[name]).map(Self::numbered)
    }

    /// What C holds: `From<CollisionGroups>` takes it back.
    #[doc(hidden)]
    #[must_use]
    pub fn to_raw(self) -> CollisionGroups {
        self.0
    }
}

impl Default for CollisionLayer {
    fn default() -> Self {
        Self::numbered(DEFAULT_ID)
    }
}

/// # Panics
///
/// With an empty name or one longer than 64 bytes.
impl From<&str> for CollisionLayer {
    #[track_caller]
    fn from(name: &str) -> Self {
        Self::try_named(name).unwrap_or_else(|why| panic!("{why}"))
    }
}

impl From<CollisionGroups> for CollisionLayer {
    fn from(groups: CollisionGroups) -> Self {
        Self(groups)
    }
}

impl fmt::Debug for CollisionLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(name) => write!(f, "{name:?}"),
            None => self.0.fmt(f),
        }
    }
}

impl Serialize for CollisionLayer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.name() {
            Some(name) => serializer.serialize_str(name),
            None => self.0.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for CollisionLayer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, expecting = "the name of a collision layer, or { memberships, filter }")]
        enum Form {
            Name(String),
            Groups(CollisionGroups),
        }
        // By this name the schema knows what it is.
        #[derive(Deserialize)]
        #[serde(rename = "CollisionLayer")]
        struct Layer(Form);
        match Layer::deserialize(deserializer)?.0 {
            Form::Name(name) => Self::try_named(&name).map_err(serde::de::Error::custom),
            Form::Groups(groups) => Ok(groups.into()),
        }
    }
}

/// The layers a query sees: [`QueryFilter::layers`](crate::d2::QueryFilter::layers).
/// Made from their names, or from [`CollisionGroups`]. All of them by
/// default.
///
/// ```
/// use ponko::collision::SeenLayers;
/// let solid = SeenLayers::from(["wall", "door"]);
/// assert_eq!(SeenLayers::from("wall"), SeenLayers::from(["wall"]));
/// assert_ne!(solid, SeenLayers::default());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)] // C sees it as PonkoCollisionGroups.
pub struct SeenLayers(CollisionGroups);

impl SeenLayers {
    /// Every layer: the default.
    pub const ALL: Self = Self(CollisionGroups::ALL);

    /// [`From<&[&str]>`](Self::from) without the panic, for C.
    #[doc(hidden)]
    pub fn try_named(names: &[&str]) -> Result<Self, String> {
        if names.is_empty() {
            return Ok(CollisionGroups::NONE.into());
        }
        id_of(names).map(|id| Self(named(id)))
    }

    /// What C holds: `From<CollisionGroups>` takes it back.
    #[doc(hidden)]
    #[must_use]
    pub fn to_raw(self) -> CollisionGroups {
        self.0
    }
}

impl Default for SeenLayers {
    fn default() -> Self {
        Self::ALL
    }
}

/// # Panics
///
/// With more names than a game has layers, an empty one or one longer than
/// 64 bytes.
impl From<&[&str]> for SeenLayers {
    #[track_caller]
    fn from(names: &[&str]) -> Self {
        Self::try_named(names).unwrap_or_else(|why| panic!("{why}"))
    }
}

impl<const N: usize> From<[&str; N]> for SeenLayers {
    #[track_caller]
    fn from(names: [&str; N]) -> Self {
        Self::from(&names[..])
    }
}

/// One layer: `.layers("wall")`.
///
/// # Panics
///
/// With an empty name or one longer than 64 bytes.
impl From<&str> for SeenLayers {
    #[track_caller]
    fn from(name: &str) -> Self {
        Self::from(&[name][..])
    }
}

impl From<CollisionGroups> for SeenLayers {
    fn from(groups: CollisionGroups) -> Self {
        Self(groups)
    }
}

impl Serialize for SeenLayers {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match id_in(self.0) {
            Some(id) => names_of(id).serialize(serializer),
            None => self.0.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SeenLayers {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            untagged,
            expecting = "a list of names of collision layers, or { memberships, filter }"
        )]
        enum Form {
            Names(Vec<String>),
            Groups(CollisionGroups),
        }
        match Form::deserialize(deserializer)? {
            Form::Names(names) => {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                Self::try_named(&names).map_err(serde::de::Error::custom)
            }
            Form::Groups(groups) => Ok(groups.into()),
        }
    }
}

/// The game's collision layers: their names, and which of them touch. One
/// table for 2D and 3D, given to
/// [`Game::collision_layers`](crate::game::Game::collision_layers).
///
/// ```
/// use ponko::collision::CollisionLayers;
/// use ponko::prelude::*;
///
/// let layers = CollisionLayers::new(["player", "enemy", "bullet", "wall", "pickup"])
///     .ignore("bullet", "bullet")
///     .ignore("enemy", "pickup");
/// assert!(layers.touch("bullet", "enemy") && !layers.touch("pickup", "enemy"));
/// let game = Game::new("Crab Quest", 1280, 720).collision_layers(layers);
/// # let _ = game;
/// ```
///
/// Then colliders say what they are, and queries what they look for, in code
/// and in files:
///
/// ```
/// # #[cfg(feature = "physics")] {
/// let shot = ponko::d2::Collider::circle(4.0).layer("bullet");
/// let walls = ponko::d2::QueryFilter::default().layers(["wall"]);
/// # let _ = (shot, walls);
/// # }
/// ```
///
/// Layers touch until [`ignore`](Self::ignore) says otherwise. A collider
/// without a layer is on `"default"`, which is always there and can be
/// ignored like the others. In a running game the table is a resource:
///
/// ```
/// # use ponko::collision::CollisionLayers;
/// # use ponko::prelude::*;
/// fn ghost_mode(ctx: &mut Ctx) {
///     let layers = ctx.world.resource_mut::<CollisionLayers>();
///     layers.set_touch("player", "enemy", false).unwrap();
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollisionLayers {
    /// The game's names; layer `i` is bit `i`. `"default"` has the bits left
    /// below [`QUERIES`].
    names: Vec<String>,
    /// What each touches: one per name, then `"default"`'s.
    filters: Vec<u32>,
}

::inventory::submit! {
    Part::Layers(|world| {
        let layers = world.get_resource::<CollisionLayers>()?;
        let of = |name: &str| Layer {
            name: name.to_string(),
            touches: layers.names().filter(|other| layers.touch(name, other)).map(str::to_string).collect(),
        };
        Some(layers.names().map(of).collect())
    })
}

/// The bit every layer's filter has and no layer is in: queries are, so they
/// see a layer that touches nothing.
const QUERIES: u32 = 1 << 31;

impl Default for CollisionLayers {
    fn default() -> Self {
        Self::new([])
    }
}

impl CollisionLayers {
    /// The most layers a game can declare.
    pub const MAX: usize = 30;

    /// Layers with these names, all touching each other.
    ///
    /// # Panics
    ///
    /// With more than [`MAX`](Self::MAX) names, two that are equal, or one
    /// that is empty, longer than 64 bytes or `"default"`.
    #[must_use]
    #[track_caller]
    pub fn new<const N: usize>(names: [&str; N]) -> Self {
        match Self::from_names(names) {
            Ok(layers) => layers,
            Err(why) => panic!("CollisionLayers::new: {why}"),
        }
    }

    /// [`new`](Self::new) with names known only at run time, and what is
    /// wrong with them instead of a panic.
    pub fn from_names<N: Into<String>>(names: impl IntoIterator<Item = N>) -> Result<Self, String> {
        let names: Vec<String> = names.into_iter().map(Into::into).collect();
        if names.len() > Self::MAX {
            return Err(format!(
                "{} collision layers, but a game has at most {}",
                names.len(),
                Self::MAX
            ));
        }
        for (i, name) in names.iter().enumerate() {
            id_of(&[name])?;
            if name == DEFAULT_LAYER {
                return Err("\"default\" is always there: leave it out".into());
            }
            if names[..i].contains(name) {
                return Err(format!("the collision layer {name:?} is there twice"));
            }
        }
        Ok(Self {
            filters: vec![u32::MAX; names.len() + 1],
            names,
        })
    }

    /// Colliders on `a` and `b` pass through each other. The two may be the
    /// same layer.
    ///
    /// # Panics
    ///
    /// With a name that isn't declared.
    #[must_use]
    #[track_caller]
    pub fn ignore(mut self, a: &str, b: &str) -> Self {
        if let Err(why) = self.set_touch(a, b, false) {
            panic!("CollisionLayers::ignore: {why}");
        }
        self
    }

    /// Whether colliders on `a` and `b` touch; `false` for a name that isn't
    /// declared.
    #[must_use]
    pub fn touch(&self, a: &str, b: &str) -> bool {
        match (self.index(a), self.index(b)) {
            (Ok(a), Ok(b)) => self.filters[a] & self.bits(b) != 0,
            _ => false,
        }
    }

    /// Lets `a` and `b` touch or pass through each other. An error for a name
    /// that isn't declared.
    pub fn set_touch(&mut self, a: &str, b: &str, touch: bool) -> Result<(), String> {
        let (a, b) = (self.index(a)?, self.index(b)?);
        for (a, b) in [(a, b), (b, a)] {
            let bits = self.bits(b);
            if touch {
                self.filters[a] |= bits;
            } else {
                self.filters[a] &= !bits;
            }
        }
        Ok(())
    }

    /// Every layer's name: `"default"`, then the game's in their order.
    pub fn names(&self) -> impl Iterator<Item = &str> + Clone {
        (0..=self.names.len()).map(|i| match i {
            0 => DEFAULT_LAYER,
            i => self.names[i - 1].as_str(),
        })
    }

    /// What to say about `name` if it isn't one of the layers.
    pub(crate) fn declared(&self, name: &str) -> Result<(), String> {
        self.index(name).map(|_| ())
    }

    fn index(&self, name: &str) -> Result<usize, String> {
        if name == DEFAULT_LAYER {
            return Ok(self.names.len());
        }
        self.names
            .iter()
            .position(|n| n == name)
            .ok_or_else(|| self.unknown(name))
    }

    fn bits(&self, index: usize) -> u32 {
        if index < self.names.len() {
            1 << index
        } else {
            u32::MAX << index & !QUERIES
        }
    }

    /// What to say about a name that isn't declared.
    fn unknown(&self, name: &str) -> String {
        if self.names.is_empty() {
            return format!(
                "there is no collision layer {name:?}: the game declares none (Game::collision_layers(CollisionLayers::new([{name:?}])))"
            );
        }
        let known: Vec<&str> = self.names().collect();
        match crate::suggest::suggestions(name, &known).first() {
            Some(near) => format!("there is no collision layer {name:?}: did you mean {near:?}?"),
            None => format!(
                "there is no collision layer {name:?}: the game has {}",
                known.join(", ")
            ),
        }
    }

    /// The bits of a collider on `layer`; those of `"default"`, and an error
    /// on stderr, when its name isn't declared.
    pub(crate) fn groups(&self, layer: CollisionLayer) -> CollisionGroups {
        let Some(id) = layer.id() else { return layer.0 };
        let names = names_of(id);
        let index = match names {
            [name] => self.index(name),
            _ => Err(format!("a collider is on one collision layer, not on {names:?}")),
        };
        let index = index.unwrap_or_else(|why| {
            report(id, &why);
            self.names.len()
        });
        if self.filters.len() == 1 && self.filters[0] == u32::MAX {
            // The game has no layers: as groups by hand expect.
            return CollisionGroups::ALL;
        }
        CollisionGroups::new(self.bits(index), self.filters[index])
    }

    /// The bits of a query that sees `layers`. A name that isn't declared
    /// sees nothing, with an error on stderr.
    pub(crate) fn seen(&self, layers: SeenLayers) -> CollisionGroups {
        let Some(id) = id_in(layers.0) else { return layers.0 };
        let names = names_of(id);
        let filter = names.iter().fold(0, |filter, name| match self.index(name) {
            Ok(index) => filter | self.bits(index),
            Err(why) => {
                report(id, &why);
                filter
            }
        });
        CollisionGroups::new(u32::MAX, filter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_has_the_bits_no_name_took() {
        let layers = CollisionLayers::new(["a", "b"]).ignore("default", "b").ignore("a", "a");
        let of = |name: &str| layers.groups(name.into());
        assert_eq!(of("a"), CollisionGroups::new(1, !1));
        assert_eq!(of("default"), CollisionGroups::new(!3 & !QUERIES, !2));
        assert!(of("a").touches(of("b")) && of("a").touches(of("default")));
        assert!(!of("a").touches(of("a")) && !of("b").touches(of("default")));
        // Without names, a collider is in every group, as bits by hand expect.
        assert_eq!(
            CollisionLayers::default().groups(CollisionLayer::default()),
            CollisionGroups::ALL
        );
        let full: Vec<String> = (0..CollisionLayers::MAX).map(|i| format!("l{i}")).collect();
        let full = CollisionLayers::from_names(full).unwrap();
        assert_eq!(full.groups(CollisionLayer::default()).memberships, 1 << 30);
        // One that touches nothing, itself included, is still seen.
        let alone = CollisionLayers::default().ignore("default", "default");
        let ghost = alone.groups(CollisionLayer::default());
        assert!(!ghost.touches(ghost) && alone.seen(SeenLayers::default()).touches(ghost));
        assert!(alone.seen(["default"].into()).touches(ghost));
    }

    #[test]
    fn a_wrong_name_is_answered_with_the_closest() {
        let mut layers = CollisionLayers::new(["player", "bullet"]);
        let why = layers.set_touch("bulet", "player", false).unwrap_err();
        assert!(why.contains("did you mean \"bullet\"?"), "{why}");
        assert_eq!(layers.groups("bulet".into()), layers.groups(CollisionLayer::default()));
        assert_eq!(layers.seen(["bulet"].into()).filter, 0);
        assert!(CollisionLayers::from_names(["a", "a"]).is_err());
        assert!(CollisionLayers::from_names(["default"]).is_err());
        assert!(CollisionLayers::from_names((0..31).map(|i| i.to_string())).is_err());
    }

    #[test]
    fn a_layer_is_its_name_in_a_file() {
        let layer = CollisionLayer::from("bullet");
        assert_eq!(serde_json::to_string(&layer).unwrap(), "\"bullet\"");
        assert_eq!(serde_json::from_str::<CollisionLayer>("\"bullet\"").unwrap(), layer);
        let groups = CollisionLayer::from(CollisionGroups::new(4, 1));
        let json = serde_json::to_string(&groups).unwrap();
        assert_eq!(serde_json::from_str::<CollisionLayer>(&json).unwrap(), groups);
        let why = serde_json::from_str::<CollisionLayer>("3").unwrap_err().to_string();
        assert!(why.contains("name of a collision layer"), "{why}");
        assert!(serde_json::from_str::<CollisionLayer>("\"\"").is_err());
        // Through C, which holds the two numbers.
        assert_eq!(CollisionLayer::from(layer.to_raw()), layer);
        assert_eq!(CollisionLayer::from(CollisionGroups::ALL).name(), Some("default"));
        assert_eq!(CollisionLayer::from(CollisionGroups::NONE).name(), None);
    }
}
