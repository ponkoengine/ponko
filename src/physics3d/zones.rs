//! Hit zones: the head, torso, arms and legs of an animated character, which
//! only queries see ([`HitZones`]).
//!
//! No bodies, nothing for the step to move. The step keeps what each
//! character plays ([`KeptPose`]), and a query works out the joints its zones
//! need, only of the characters it comes near.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use glam::{Mat4, Quat, Vec3};
use ponko_ecs::{Component, Entity, With, World};
use ponko_render::three::kept_pose::KeptPose;
use ponko_render::three::pose::Joints;
use rapier3d::parry::query::{self as pq, ShapeCastOptions};
use rapier3d::prelude as rp;
use serde::{Deserialize, Serialize};

use super::query::{Hit3D, QueryFilter3D};
use super::{Physics3D, Transform3D, from_rp, groups_to_rp, pose_to_rp, rot_from_rp, to_rp};
use crate::anim::{HumanBone, HumanoidMap, Skeleton};
use crate::attach::{Attached3D, place3d};
use crate::ctx::Ctx;
use crate::hierarchy::{Disabled, Hidden, WorldHierarchy as _};

/// Where a character can be hit: its head, its torso, its arms and legs, as
/// they move with its animation.
///
/// Queries with [`QueryFilter::shots`](crate::d3::QueryFilter::shots) hit the
/// zones in place of the character's own collider, and
/// [`Hit::zone`](crate::d3::Hit::zone) tells which. All other queries and all
/// movement go on with the collider, the capsule it walks with. Zones are no
/// bodies: they cost nothing to speak of while nobody shoots.
///
/// It goes on the entity with the [`Skeleton`](crate::anim::Skeleton), or on
/// the one its model is attached to.
///
/// ```
/// use ponko::prelude::*;
/// fn shoot(ctx: &mut Ctx, player: Entity, eye: Vec3, ahead: Vec3) -> f32 {
///     let filter = d3::QueryFilter::shots().exclude_tree(player);
///     let Some(hit) = ctx.physics3d.cast_ray(eye, ahead, 100.0, filter) else {
///         return 0.0;
///     };
///     if hit.zone(ctx) == Some("head") { 100.0 } else { 34.0 }
/// }
/// # let mut world = World::new();
/// // A human, by the names of its bones: head, torso, arms, legs.
/// world.spawn((d3::HitZones::humanoid(),));
/// // Anything else, joint by joint.
/// world.spawn((d3::HitZones::new()
///     .capsule("body", "Spine", 0.4)
///     .sphere("eye", "Head", 0.12)
///     .offset(vec3(0.0, 0.1, 0.2))
///     .cuboid("shield", "LeftHand", vec3(0.1, 1.2, 0.8)),));
/// # let _ = shoot;
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Component)]
#[serde(default, deny_unknown_fields)]
pub struct HitZones {
    /// `head`, `torso`, `arms` and `legs` by themselves, for the skeleton of a
    /// human whose bones have common names. They are as thick as its bones are
    /// long.
    pub humanoid: bool,
    /// Zones of your own: more of them, or all for other creatures.
    pub zones: Vec<HitZone>,
}

/// One zone of [`HitZones`], hanging from a joint.
#[derive(ponko_macros::Describe, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HitZone {
    /// What a hit calls it. Several zones may share a name.
    pub name: String,
    /// The joint of the skeleton it moves with.
    pub joint: String,
    /// Its shape and size.
    pub shape: ZoneShape,
    /// Where it is from the joint, in the directions of the character standing
    /// at rest (Y is up). It turns with the joint.
    #[field(unit = "m")]
    pub offset: Vec3,
}

impl Default for HitZone {
    fn default() -> Self {
        Self {
            name: String::new(),
            joint: String::new(),
            shape: ZoneShape::Sphere { radius: 0.15 },
            offset: Vec3::ZERO,
        }
    }
}

/// The shape of a [`HitZone`], in the character's units (meters, before the
/// scale of its transform).
#[derive(ponko_macros::Describe, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ZoneShape {
    /// Along the bone: from its joint to the next one, `radius` thick. A joint
    /// at the end of a chain gets a ball.
    Capsule {
        /// How thick.
        radius: f32,
    },
    /// A ball around the joint.
    Sphere {
        /// From its center.
        radius: f32,
    },
    /// A box around the joint, its sides along the character's own directions
    /// as it stands at rest.
    Cuboid {
        /// Its whole width, height and depth.
        size: Vec3,
    },
    /// A cylinder around the joint, upright as the character stands at rest: a
    /// round shield, a barrel on its back.
    Cylinder {
        /// From one flat end to the other.
        height: f32,
        /// From its middle to the round side.
        radius: f32,
    },
}

impl HitZones {
    /// None yet: add them with [`capsule`](Self::capsule),
    /// [`sphere`](Self::sphere), [`cuboid`](Self::cuboid) and
    /// [`cylinder`](Self::cylinder).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `head`, `torso`, `arms` and `legs` of a human. The bones are found by
    /// their names, as for [retargeting](crate::anim::HumanoidMap); the
    /// log names the ones that are missing, once.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// // A knight's shield is a zone of its own.
    /// let knight = d3::HitZones::humanoid().cuboid("shield", "LeftHand", vec3(0.8, 1.2, 0.1));
    /// assert!(knight.humanoid && knight.zones.len() == 1);
    /// ```
    #[must_use]
    pub fn humanoid() -> Self {
        Self {
            humanoid: true,
            zones: Vec::new(),
        }
    }

    /// With a zone `name` along the bone that starts at `joint`, `radius`
    /// thick.
    #[must_use]
    pub fn capsule(self, name: &str, joint: &str, radius: f32) -> Self {
        self.with(name, joint, ZoneShape::Capsule { radius })
    }

    /// With a ball `name` around `joint`.
    #[must_use]
    pub fn sphere(self, name: &str, joint: &str, radius: f32) -> Self {
        self.with(name, joint, ZoneShape::Sphere { radius })
    }

    /// With a box `name` around `joint`, its sides along the character's own
    /// directions as it stands at rest.
    #[must_use]
    pub fn cuboid(self, name: &str, joint: &str, size: Vec3) -> Self {
        self.with(name, joint, ZoneShape::Cuboid { size })
    }

    /// With a cylinder `name` around `joint`, `height` tall and upright as
    /// the character stands at rest.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let hermit = d3::HitZones::humanoid().cylinder("barrel", "Spine", 0.9, 0.4);
    /// assert_eq!(hermit.zones[0].shape, d3::ZoneShape::Cylinder { height: 0.9, radius: 0.4 });
    /// ```
    #[must_use]
    pub fn cylinder(self, name: &str, joint: &str, height: f32, radius: f32) -> Self {
        self.with(name, joint, ZoneShape::Cylinder { height, radius })
    }

    /// Moves the zone added last by `offset` from its joint, in the character's
    /// own directions as it stands at rest.
    #[must_use]
    pub fn offset(mut self, offset: Vec3) -> Self {
        if let Some(zone) = self.zones.last_mut() {
            zone.offset = offset;
        }
        self
    }

    fn with(mut self, name: &str, joint: &str, shape: ZoneShape) -> Self {
        self.zones.push(HitZone {
            name: name.into(),
            joint: joint.into(),
            shape,
            offset: Vec3::ZERO,
        });
        self
    }
}

const HUMAN: [&str; 4] = ["head", "torso", "arms", "legs"];
/// Their places in [`HUMAN`].
const HEAD: u32 = 0;
const TORSO: u32 = 1;
const ARMS: u32 = 2;
const LEGS: u32 = 3;

/// The zones of a skeleton, its joints found: shared by all characters with
/// the same skeleton and the same [`HitZones`].
#[derive(Debug)]
struct Bound {
    zones: HitZones,
    joints: Joints,
    names: Vec<String>,
    /// The joints the parts need and all they hang from, in rising order.
    chain: Vec<usize>,
    parts: Vec<Part>,
}

/// A shape on a joint.
#[derive(Clone, Copy, Debug)]
struct Part {
    /// Into [`Bound::names`].
    name: u32,
    /// A joint, once bound a place in [`Bound::chain`].
    joint: usize,
    /// Its middle, or the two ends of a capsule, in the joint's space.
    from: Vec3,
    to: Vec3,
    /// From the character's directions at rest into the joint's.
    turn: Quat,
    /// In the character's units.
    solid: Solid,
}

#[derive(Clone, Copy, Debug)]
enum Solid {
    /// As thick around the line from one end to the other.
    Round(f32),
    /// Half its size.
    Box(Vec3),
    /// Half its height, and its radius.
    Cylinder(f32, f32),
}

impl Part {
    /// How far any of it is from its joint, in the character's units but for
    /// the joint's own scale.
    fn reach(&self) -> (f32, f32) {
        let far = self.from.length().max(self.to.length());
        match self.solid {
            Solid::Round(radius) => (far, radius),
            Solid::Box(half) => (far, half.length()),
            Solid::Cylinder(half, radius) => (far, half.hypot(radius)),
        }
    }
}

/// Collects the parts of a skeleton's zones.
struct Fitting<'a> {
    joints: &'a Joints,
    /// Each joint's matrix at rest.
    rest: Vec<Mat4>,
    names: Vec<String>,
    parts: Vec<Part>,
    missing: Vec<String>,
}

impl Fitting<'_> {
    fn at(&self, joint: usize) -> Vec3 {
        self.rest[joint].w_axis.truncate()
    }

    /// Adds a shape on `joint` whose ends are at `from` and `to` in the
    /// character's space, at rest.
    fn part(&mut self, name: u32, joint: usize, from: Vec3, to: Vec3, solid: Solid) {
        let rest = self.rest[joint];
        let thick = match solid {
            Solid::Round(radius) => radius,
            Solid::Box(half) => half.min_element(),
            // A NaN of either is no size.
            Solid::Cylinder(half, radius) if half.is_finite() => half.min(radius),
            Solid::Cylinder(..) => 0.0,
        };
        let size_ok = thick > 0.0 && thick.is_finite();
        if rest.determinant() == 0.0 || !size_ok || !from.is_finite() || !to.is_finite() {
            return;
        }
        let inverse = rest.inverse();
        self.parts.push(Part {
            name,
            joint,
            from: inverse.transform_point3(from),
            to: inverse.transform_point3(to),
            turn: rest.to_scale_rotation_translation().1.normalize().inverse(),
            solid,
        });
    }

    fn name(&mut self, name: &str) -> u32 {
        let at = self.names.iter().position(|n| n == name).unwrap_or_else(|| {
            self.names.push(name.to_string());
            self.names.len() - 1
        });
        at as u32
    }

    fn own(&mut self, zone: &HitZone) {
        let name = self.name(&zone.name);
        let Some(joint) = self.joints.iter().position(|j| j.name == zone.joint) else {
            self.missing
                .push(format!("{:?} (no joint {:?})", zone.name, zone.joint));
            return;
        };
        let from = self.at(joint) + zone.offset;
        match zone.shape {
            ZoneShape::Capsule { radius } => {
                let child = self.joints.iter().position(|j| j.parent == Some(joint));
                let to = child.map_or(from, |child| self.at(child) + zone.offset);
                self.part(name, joint, from, to, Solid::Round(radius));
            }
            ZoneShape::Sphere { radius } => self.part(name, joint, from, from, Solid::Round(radius)),
            ZoneShape::Cuboid { size } => self.part(name, joint, from, from, Solid::Box(size * 0.5)),
            ZoneShape::Cylinder { height, radius } => {
                self.part(name, joint, from, from, Solid::Cylinder(height * 0.5, radius));
            }
        }
    }

    /// The zones of a human, as thick as is usual for bones of their length.
    fn human(&mut self, skeleton: &Skeleton) {
        use HumanBone as B;
        self.names.extend(HUMAN.map(String::from));
        let map = HumanoidMap::detect_loose(skeleton);
        let mut missing: Vec<&str> = Vec::new();
        let mut need = |bone: B| {
            let joint = map.get(bone);
            if joint.is_none() {
                missing.push(bone.name());
            }
            joint
        };
        let (hips, head) = (need(B::Hips), need(B::Head));
        let limbs = [
            [B::LeftUpperArm, B::LeftLowerArm, B::LeftHand],
            [B::RightUpperArm, B::RightLowerArm, B::RightHand],
            [B::LeftUpperLeg, B::LeftLowerLeg, B::LeftFoot],
            [B::RightUpperLeg, B::RightLowerLeg, B::RightFoot],
        ]
        .map(|limb| limb.map(&mut need));
        // How long the limbs are, for the parts that have no bone to measure.
        let mut length = 0.0_f32;
        for (i, &[upper, lower, end]) in limbs.iter().enumerate() {
            let (name, upper_thick, lower_thick) = if i < 2 { (ARMS, 0.2, 0.17) } else { (LEGS, 0.21, 0.16) };
            if let (Some(upper), Some(lower)) = (upper, lower) {
                let (from, to) = (self.at(upper), self.at(lower));
                let long = from.distance(to);
                self.part(name, upper, from, to, Solid::Round(long * upper_thick));
            }
            if let (Some(lower), Some(end)) = (lower, end) {
                let (from, to) = (self.at(lower), self.at(end));
                let long = from.distance(to);
                self.part(name, lower, from, to, Solid::Round(long * lower_thick));
                length = length.max(long);
                let ahead = match (i, map.get(if i == 2 { B::LeftToes } else { B::RightToes })) {
                    // A hand goes on where the arm points.
                    (0 | 1, _) => (to - from) * 0.35,
                    (_, Some(toes)) => (self.at(toes) - to) * 1.3,
                    _ => Vec3::ZERO,
                };
                self.part(name, end, to, to + ahead, Solid::Round(long * 0.15));
            }
        }
        let neck = map.get(B::Neck);
        if let (Some(hips), Some(head)) = (hips, head) {
            let (low, high) = (self.at(hips), self.at(head));
            // From the hips to the head is about 1.4 times a shin or a forearm
            // and a half; without limbs it is all there is to go by.
            let body = low.distance(high) * 2.4;
            let up = (high - neck.map_or(low, |neck| self.at(neck))).try_normalize();
            let up = up.unwrap_or(Vec3::Y);
            // Some skeletons end the head with a joint at its top.
            let top = (self.joints.iter().enumerate())
                .filter(|(_, j)| j.parent == Some(head))
                .map(|(i, _)| self.at(i) - high)
                .filter(|to| to.dot(up) > to.length() * 0.9)
                .map(Vec3::length)
                .fold(0.0, f32::max);
            let tall = if top > body * 0.09 { top } else { body * 0.15 };
            self.part(
                HEAD,
                head,
                high + up * tall * 0.5,
                high + up * tall * 0.5,
                Solid::Round(tall * 0.55),
            );
            let shoulders = match (limbs[0][0], limbs[1][0]) {
                (Some(left), Some(right)) => self.at(left).distance(self.at(right)),
                _ => body * 0.25,
            };
            let thick = shoulders * 0.45;
            let chest = [B::UpperChest, B::Chest, B::Spine].into_iter().find_map(|b| map.get(b));
            let chest = chest.unwrap_or(hips);
            // Its round end stays under the chin: a shot at the face is a
            // headshot.
            let throat = neck.map_or(high, |neck| self.at(neck));
            let end = throat - (throat - self.at(chest)).clamp_length_max(thick * 0.9);
            if chest != hips {
                self.part(TORSO, hips, low, self.at(chest), Solid::Round(thick * 0.95));
            }
            self.part(TORSO, chest, self.at(chest), end, Solid::Round(thick));
            self.part(TORSO, neck.unwrap_or(chest), throat, high, Solid::Round(tall * 0.27));
        }
        self.missing
            .extend(missing.into_iter().map(|bone| format!("the {bone}")));
    }
}

impl Bound {
    fn new(zones: &HitZones, skeleton: &Skeleton, joints: &Joints) -> Self {
        let mut rest: Vec<Mat4> = Vec::with_capacity(joints.len());
        for joint in joints.iter() {
            let above = joint.parent.map_or(Mat4::IDENTITY, |p| rest[p]);
            rest.push(above * joint.rest.matrix());
        }
        let mut fit = Fitting {
            joints,
            rest,
            names: Vec::new(),
            parts: Vec::new(),
            missing: Vec::new(),
        };
        if zones.humanoid {
            fit.human(skeleton);
        }
        for zone in &zones.zones {
            fit.own(zone);
        }
        if !fit.missing.is_empty() {
            let missing = fit.missing.join(", ");
            let known: Vec<&str> = joints.iter().map(|j| j.name.as_str()).take(24).collect();
            ponko_base::say!(
                Warn,
                "warning: hit zones left out: {missing}. Joints of the skeleton: {} ...",
                known.join(", ")
            );
        }
        let Fitting { names, mut parts, .. } = fit;
        let mut chain: Vec<usize> = Vec::new();
        for part in &parts {
            chain.extend(std::iter::successors(Some(part.joint), |&j| joints[j].parent));
        }
        chain.sort_unstable();
        chain.dedup();
        for part in &mut parts {
            part.joint = chain.binary_search(&part.joint).expect("added just above");
        }
        Self {
            zones: zones.clone(),
            joints: joints.clone(),
            names,
            chain,
            parts,
        }
    }
}

/// A zone where it is now, in the world.
#[derive(Clone, Copy, Debug)]
struct Posed {
    name: u32,
    pose: rp::Pose,
    shape: PosedShape,
}

#[derive(Clone, Copy, Debug)]
enum PosedShape {
    Ball(rp::Ball),
    Capsule(rp::Capsule),
    Cuboid(rp::Cuboid),
    Cylinder(rp::Cylinder),
}

impl PosedShape {
    fn shape(&self) -> &dyn rp::Shape {
        match self {
            Self::Ball(s) => s,
            Self::Capsule(s) => s,
            Self::Cuboid(s) => s,
            Self::Cylinder(s) => s,
        }
    }
}

/// A character with zones, as the last step left it.
#[derive(Debug)]
struct Character {
    entity: Entity,
    place: Transform3D,
    pose: KeptPose,
    bound: Arc<Bound>,
    /// Nothing of it is further from its place than this, in the world.
    reach: f32,
    /// What `reach` was worked out for, without the scale.
    reaches: Option<(u64, f32)>,
    posed: OnceLock<Vec<Posed>>,
    spare: Mutex<Vec<Posed>>,
    /// The sync that saw it last.
    seen: u64,
}

impl Character {
    /// Its zones in the pose it has. Worked out once a step at most.
    fn posed(&self) -> &[Posed] {
        self.posed.get_or_init(|| {
            let mut out = std::mem::take(&mut *self.spare.lock().unwrap_or_else(PoisonError::into_inner));
            out.clear();
            let mut matrices = Vec::new();
            self.pose.matrices(&self.bound.chain, &mut matrices);
            let (place, scale) = (self.place.matrix(), self.place.scale.abs().max_element());
            out.extend(self.bound.parts.iter().filter_map(|part| {
                let joint = place * matrices[part.joint];
                let (from, to) = (joint.transform_point3(part.from), joint.transform_point3(part.to));
                // A joint scaled to nothing is hidden.
                if !(from.is_finite() && to.is_finite()) || joint.determinant() == 0.0 {
                    return None;
                }
                let turn = || {
                    let turn = joint.to_scale_rotation_translation().1.normalize() * part.turn;
                    if turn.is_finite() { turn } else { Quat::IDENTITY }
                };
                let (pose, shape) = match part.solid {
                    Solid::Round(radius) => {
                        let middle = (from + to) * 0.5;
                        let half = (to - from) * 0.5;
                        let pose = pose_to_rp(middle, Quat::IDENTITY);
                        let radius = radius * scale;
                        if half.length() < radius * 0.01 {
                            (pose, PosedShape::Ball(rp::Ball::new(radius)))
                        } else {
                            let capsule = rp::Capsule::new(to_rp(-half), to_rp(half), radius);
                            (pose, PosedShape::Capsule(capsule))
                        }
                    }
                    Solid::Box(half) => (
                        pose_to_rp(from, turn()),
                        PosedShape::Cuboid(rp::Cuboid::new(to_rp(half * scale))),
                    ),
                    Solid::Cylinder(half, radius) => (
                        pose_to_rp(from, turn()),
                        PosedShape::Cylinder(rp::Cylinder::new(half * scale, radius * scale)),
                    ),
                };
                Some(Posed {
                    name: part.name,
                    pose,
                    shape,
                })
            }));
            out
        })
    }

    fn measure(&mut self) {
        let plays = self.pose.plays();
        let reach = match self.reaches {
            Some((of, reach)) if Some(of) == plays => reach,
            _ => {
                let far = self.pose.far();
                let of = |part: &Part| {
                    let (away, scale) = far.get(self.bound.chain[part.joint]).copied().unwrap_or_default();
                    let (from_joint, thick) = part.reach();
                    away + from_joint * scale + thick
                };
                let reach = self.bound.parts.iter().map(of).fold(0.0, f32::max) * 1.01;
                self.reaches = plays.map(|plays| (plays, reach));
                reach
            }
        };
        self.reach = reach * self.place.scale.abs().max_element();
    }
}

/// How far above a model its character is looked for, so that a loop ends.
const MOST_ABOVE: usize = 32;

/// The characters with [`HitZones`], as the last step left them.
#[derive(Default)]
pub(crate) struct Zones {
    characters: Vec<Character>,
    at: HashMap<Entity, usize>,
    /// Zones found for a skeleton, to share.
    bound: Vec<Arc<Bound>>,
    syncs: u64,
    /// How far the animations are ahead of the simulation, in seconds: frames
    /// play them to where the frame is, between two ticks. The next step is
    /// `dt` later.
    pub ahead: f32,
    scratch: Vec<(Entity, Entity)>,
    /// Models and what they hang from, while some character's isn't found.
    models: Vec<(Entity, Entity)>,
}

impl Zones {
    pub fn is_empty(&self) -> bool {
        self.characters.is_empty()
    }

    /// Whether shots hit `entity` by its zones.
    pub fn has(&self, entity: Entity) -> bool {
        self.at.contains_key(&entity)
    }

    /// Notes where every character with zones is and what it plays, `dt` after
    /// the last time.
    pub fn sync(&mut self, world: &mut World, dt: f32) {
        self.syncs += 1;
        self.ahead -= dt;
        let mut found = std::mem::take(&mut self.scratch);
        found.clear();
        found.extend(world.query::<(Entity, &HitZones)>().iter().map(|(e, _)| (e, e)));
        if found.is_empty() && self.characters.is_empty() {
            self.scratch = found;
            return;
        }
        let later = (-self.ahead).max(0.0);
        let mut lost = false;
        for (entity, model) in &mut found {
            if !world.has::<Skeleton>(*entity) {
                // The model of a character often hangs from it.
                let mut below = world.descendants(*entity);
                let Some(on) = below.find(|&e| world.has::<Skeleton>(e)) else {
                    lost = true;
                    continue;
                };
                *model = on;
            }
            self.keep(world, *entity, *model, later);
        }
        if lost {
            let syncs = self.syncs;
            let new = |own: &Self, e| own.at.get(&e).is_none_or(|&i| own.characters[i].seen != syncs);
            // What was attached since the last tick isn't among anybody's
            // children yet: look from the models up.
            let mut models = std::mem::take(&mut self.models);
            models.clear();
            models.extend(
                (world.query::<(Entity, &Attached3D)>().filter::<With<Skeleton>>().iter()).map(|(e, on)| (e, on.to)),
            );
            for &(model, to) in &models {
                let above = std::iter::successors(Some(to), |&e| world.get::<Attached3D>(e).map(|a| a.to));
                let entity = above.take(MOST_ABOVE).find(|&e| world.has::<HitZones>(e));
                if let Some(entity) = entity.filter(|&e| new(self, e)) {
                    self.keep(world, entity, model, later);
                }
            }
            self.models = models;
        }
        self.scratch = found;
        let syncs = self.syncs;
        if self.characters.iter().any(|c| c.seen != syncs) {
            self.characters.retain(|c| c.seen == syncs);
            self.at.clear();
            self.at
                .extend(self.characters.iter().enumerate().map(|(i, c)| (c.entity, i)));
            self.bound.retain(|b| Arc::strong_count(b) > 1);
        }
    }
}

impl Zones {
    fn keep(&mut self, world: &World, entity: Entity, model: Entity, later: f32) {
        let (Some(zones), Some(skeleton)) = (world.get::<HitZones>(entity), world.get::<Skeleton>(model)) else {
            return;
        };
        let off = |e| world.has::<Disabled>(e) || world.has::<Hidden>(e);
        if off(entity) || off(model) {
            return;
        }
        // What hangs from a body is placed after the step: ask where it goes.
        let hung = world.get::<Attached3D>(model).and_then(|&on| place3d(world, on));
        let Some(place) = hung.or_else(|| world.get::<Transform3D>(model).copied()) else {
            return;
        };
        let i = match self.at.get(&entity) {
            Some(&i) => i,
            None => {
                let mut pose = KeptPose::default();
                pose.keep(skeleton, 0.0);
                let Some(bound) = self.bind(zones, skeleton, &pose) else {
                    return;
                };
                self.characters.push(Character {
                    entity,
                    place,
                    pose,
                    bound,
                    reach: 0.0,
                    reaches: None,
                    posed: OnceLock::new(),
                    spare: Mutex::default(),
                    seen: 0,
                });
                self.at.insert(entity, self.characters.len() - 1);
                self.characters.len() - 1
            }
        };
        let c = &mut self.characters[i];
        c.pose.keep(skeleton, later);
        let same = |b: &Bound| c.pose.joints().is_some_and(|j| Arc::ptr_eq(j, &b.joints)) && b.zones == *zones;
        if !same(&c.bound) {
            let pose = std::mem::take(&mut self.characters[i].pose);
            let bound = self.bind(zones, skeleton, &pose);
            let c = &mut self.characters[i];
            (c.pose, c.reaches) = (pose, None);
            c.bound = bound.unwrap_or_else(|| Arc::clone(&c.bound));
        }
        let c = &mut self.characters[i];
        (c.place, c.seen) = (place, self.syncs);
        if let Some(posed) = c.posed.take() {
            *c.spare.get_mut().unwrap_or_else(PoisonError::into_inner) = posed;
        }
        c.measure();
    }

    /// The zones of this skeleton, found before or now.
    fn bind(&mut self, zones: &HitZones, skeleton: &Skeleton, pose: &KeptPose) -> Option<Arc<Bound>> {
        let joints = pose.joints()?;
        let same = |b: &&Arc<Bound>| Arc::ptr_eq(&b.joints, joints) && b.zones == *zones;
        if let Some(bound) = self.bound.iter().find(same) {
            return Some(Arc::clone(bound));
        }
        let bound = Arc::new(Bound::new(zones, skeleton, joints));
        self.bound.push(Arc::clone(&bound));
        Some(bound)
    }

    /// The name of zone `index` of `entity`.
    pub fn name(&self, entity: Entity, index: u32) -> Option<&str> {
        let c = &self.characters[*self.at.get(&entity)?];
        c.bound.names.get(index as usize).map(String::as_str)
    }

    /// Every zone of the characters within `distance` of `near`, for the
    /// debug view.
    pub fn each_near(&self, near: Vec3, distance: f32, mut draw: impl FnMut(&str, Outline)) {
        for c in &self.characters {
            if c.place.position.distance(near) > distance + c.reach {
                continue;
            }
            for zone in c.posed() {
                let at = from_rp(zone.pose.translation);
                let outline = match &zone.shape {
                    PosedShape::Ball(ball) => Outline::Ball(at, ball.radius),
                    PosedShape::Capsule(s) => {
                        Outline::Capsule(at + from_rp(s.segment.a), at + from_rp(s.segment.b), s.radius)
                    }
                    PosedShape::Cuboid(s) => {
                        Outline::Box(at, from_rp(s.half_extents) * 2.0, rot_from_rp(zone.pose.rotation))
                    }
                    PosedShape::Cylinder(s) => {
                        let up = rot_from_rp(zone.pose.rotation) * Vec3::Y * s.half_height;
                        Outline::Cylinder(at - up, at + up, s.radius)
                    }
                };
                draw(&c.bound.names[zone.name as usize], outline);
            }
        }
    }
}

/// A zone to draw, in the world.
pub(crate) enum Outline {
    Ball(Vec3, f32),
    /// Its ends and its radius.
    Capsule(Vec3, Vec3, f32),
    Box(Vec3, Vec3, Quat),
    /// The middles of its ends and its radius.
    Cylinder(Vec3, Vec3, f32),
}

impl Ctx {
    /// Where nothing plays the animations, because no frames are drawn, a
    /// shot still has to find characters as they move: plays them for one
    /// tick, if anybody has zones.
    pub(crate) fn play_for_hit_zones(&mut self) {
        if self.world.query::<&HitZones>().iter().next().is_none() {
            return;
        }
        self.advance_animators(crate::time::Passed::all(self.time.fixed_dt()));
        self.physics3d.zones.ahead = 0.0;
    }
}

/// How a query looks at zones: a line or a shape that moves along it, or a
/// shape or a point that stands still.
pub(super) enum Probe<'a> {
    Ray(rp::Ray),
    Cast(&'a dyn rp::Shape, rp::Pose, Vec3),
    Overlap(&'a dyn rp::Shape, rp::Pose),
    Point(Vec3),
}

impl Probe<'_> {
    /// Whether it can meet what is within `reach` of `center`.
    fn nears(&self, center: Vec3, reach: f32, max_distance: f32) -> bool {
        let (from, dir, thick) = match self {
            Self::Ray(ray) => (from_rp(ray.origin), from_rp(ray.dir), 0.0),
            Self::Cast(shape, pose, dir) => {
                let ball = shape.compute_bounding_sphere(pose);
                (from_rp(ball.center()), *dir, ball.radius())
            }
            Self::Overlap(shape, pose) => {
                let ball = shape.compute_bounding_sphere(pose);
                (from_rp(ball.center()), Vec3::ZERO, ball.radius())
            }
            Self::Point(point) => (*point, Vec3::ZERO, 0.0),
        };
        let along = (center - from).dot(dir).clamp(0.0, max_distance.min(f32::MAX));
        (from + dir * along).distance(center) <= reach + thick
    }

    /// How far it goes until it meets `zone`: the place, the way out there and
    /// the distance.
    fn meets(&self, zone: &Posed, max_distance: f32) -> Option<(Vec3, Vec3, f32)> {
        let shape = zone.shape.shape();
        match self {
            Self::Ray(ray) => {
                let hit = shape.cast_ray_and_get_normal(&zone.pose, ray, max_distance, true)?;
                let point = ray.origin + ray.dir * hit.time_of_impact;
                Some((from_rp(point), from_rp(hit.normal), hit.time_of_impact))
            }
            Self::Cast(moving, pose, dir) => {
                if let Ok(Some(c)) = pq::contact(pose, *moving, &zone.pose, shape, 0.0) {
                    return Some((from_rp(c.point2), from_rp(c.normal2), 0.0));
                }
                let options = ShapeCastOptions {
                    max_time_of_impact: max_distance,
                    ..ShapeCastOptions::default()
                };
                let still = to_rp(Vec3::ZERO);
                let hit = pq::cast_shapes(&zone.pose, still, shape, pose, to_rp(*dir), *moving, options).ok()??;
                let point = zone.pose.transform_point(hit.witness1);
                let normal = zone.pose.rotation * hit.normal1;
                Some((from_rp(point), from_rp(normal), hit.time_of_impact))
            }
            Self::Overlap(other, pose) => {
                let meets = pq::intersection_test(&zone.pose, shape, pose, *other).is_ok_and(|met| met.intersecting);
                meets.then_some((from_rp(zone.pose.translation), Vec3::ZERO, 0.0))
            }
            Self::Point(point) => {
                let inside = shape.contains_point(&zone.pose, to_rp(*point));
                inside.then_some((*point, Vec3::ZERO, 0.0))
            }
        }
    }
}

impl Physics3D {
    /// The nearest zone of each character `probe` meets, for a query that
    /// shoots.
    pub(super) fn zones_met(&self, probe: &Probe, max_distance: f32, f: QueryFilter3D, mut met: impl FnMut(Hit3D)) {
        if !f.shots || self.zones.is_empty() {
            return;
        }
        let seen = groups_to_rp(self.layers.seen(f.layers));
        for c in &self.zones.characters {
            if !probe.nears(c.place.position, c.reach, max_distance) || f.exclude.has(c.entity, &self.kin) {
                continue;
            }
            // It is on the layer of what it walks with.
            let groups = self
                .link(c.entity)
                .and_then(|link| self.world.colliders.get(link.collider));
            if groups.is_some_and(|own| !own.collision_groups().test(seen)) {
                continue;
            }
            let hits = (c.posed().iter()).filter_map(|zone| Some((zone.name, probe.meets(zone, max_distance)?)));
            // Of two as near, the one that comes first: the head.
            if let Some((zone, (point, normal, distance))) = hits.min_by(|a, b| a.1.2.total_cmp(&b.1.2)) {
                met(Hit3D {
                    entity: c.entity,
                    point,
                    normal,
                    distance,
                    triangle: None,
                    zone: Some(zone),
                });
            }
        }
    }

    /// The nearest of `hit` and the zones `probe` meets.
    pub(super) fn or_zone(
        &self,
        hit: Option<Hit3D>,
        probe: &Probe,
        max_distance: f32,
        f: QueryFilter3D,
    ) -> Option<Hit3D> {
        let mut best = hit;
        self.zones_met(probe, best.map_or(max_distance, |b| b.distance), f, |zone| {
            let nearer = best.is_none_or(|b| {
                zone.distance < b.distance
                    || zone.distance == b.distance && (b.zone.is_none() || zone.entity.to_bits() < b.entity.to_bits())
            });
            if nearer {
                best = Some(zone);
            }
        });
        best
    }
}
