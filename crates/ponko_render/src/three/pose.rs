//! A skeleton's pose, worked out when something reads it.
//!
//! An animator doesn't sample its clips: it writes down what plays
//! ([`Op`]s) and goes on. The renderer works the poses out just before it
//! draws, on all cores, and only for characters somebody can see
//! ([`Viewers`]). Whoever else asks (a system that wants to know where a
//! hand is) gets the same pose at that moment, so nothing in the game can
//! tell whether a character is on screen.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use glam::{Mat4, Quat, Vec3, Vec4};

use super::animator::{AnimationGraph, JointMask, LayerBlend, turn};
use super::collect::{frustum_planes, sphere_touches_box, sphere_visible};
use super::skin::{MeshSkin, MorphPose, max_scale};
use super::{AnimatedProperty, Camera3D, PointLight3D, SkeletonJoint, SpotLight3D, Transform3D};
use crate::anim::AnimationParameter;
use ponko_ecs::World;

#[doc(hidden)]
pub type Joints = Arc<[SkeletonJoint]>;

/// Where each joint of a `Skeleton` sits relative
/// to its parent: a list of [`Transform`](crate::d3::Transform)s, by joint
/// index, to read and change like any `Vec`.
///
/// An `Animator` or
/// `CharacterAnimator` only notes what
/// plays; the joints are worked out when they are first read, or just before
/// drawing if a camera can see the character or its shadow. A pose nobody
/// reads and nobody sees costs nearly nothing.
///
/// ```
/// # use ponko::prelude::*;
/// let mut s = ponko::anim::Skeleton::new(vec![ponko::anim::SkeletonJoint::new("hip", None)]);
/// s.pose[0].position.y = 1.0;
/// assert_eq!(s.pose.iter().map(|joint| joint.position.y).sum::<f32>(), 1.0);
/// ```
pub struct SkeletonPose {
    joints: Joints,
    now: OnceLock<Vec<Transform3D>>,
    /// What clips key besides joints, on its own: it is asked for more often.
    morphs: OnceLock<MorphPose>,
    /// How to work out whichever of the two isn't there yet.
    ops: Vec<Op>,
    /// Somebody changed the joints since: `ops` don't tell the pose any more.
    by_hand: bool,
    /// The buffers of the last pose, for the next.
    spare: Mutex<(Vec<Transform3D>, MorphPose)>,
    /// How far from the entity its meshes can reach, whatever the clips do.
    reaches: Vec<Reach>,
}

static NOTHING_KEYED: MorphPose = MorphPose::new();

impl SkeletonPose {
    #[doc(hidden)]
    pub fn rest(joints: Joints) -> Self {
        Self {
            now: OnceLock::from(joints.iter().map(|j| j.rest).collect::<Vec<_>>()),
            joints,
            morphs: OnceLock::from(MorphPose::default()),
            ops: Vec::new(),
            by_hand: false,
            spare: Mutex::default(),
            reaches: Vec::new(),
        }
    }

    /// Forgets the pose, for the one that `ops` (empty now) will describe.
    #[doc(hidden)]
    pub fn start(&mut self, joints: &Joints) -> &mut Vec<Op> {
        if !Arc::ptr_eq(&self.joints, joints) {
            self.joints = joints.clone();
            self.reaches.clear();
        }
        self.ops.clear();
        self.by_hand = false;
        let spare = self.spare.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Some(now) = self.now.take() {
            spare.0 = now;
        }
        if let Some(morphs) = self.morphs.take() {
            spare.1 = morphs;
        }
        &mut self.ops
    }

    pub(super) fn shared_joints(&self) -> &Joints {
        &self.joints
    }

    pub(super) fn ops(&self) -> &[Op] {
        &self.ops
    }

    /// The joints, if somebody wrote to them.
    pub(super) fn by_hand(&self) -> Option<&[Transform3D]> {
        self.by_hand.then(|| self.joints().as_slice())
    }

    /// Whether the joints still have to be worked out.
    #[doc(hidden)]
    pub fn is_pending(&self) -> bool {
        self.now.get().is_none()
    }

    fn joints(&self) -> &Vec<Transform3D> {
        self.now.get_or_init(|| {
            let mut out = std::mem::take(&mut self.spare.lock().unwrap_or_else(PoisonError::into_inner).0);
            evaluate(&self.ops, &self.joints, Want::Joints, |s| out.clone_from(&s.joints));
            out
        })
    }

    /// The morph weights and other values the clips key.
    #[doc(hidden)]
    pub fn morphs(&self) -> &MorphPose {
        if let Some(morphs) = self.morphs.get() {
            return morphs;
        }
        let keyed = |op: &Op| matches!(op, Op::Play(p) if p.graph.keys_more_than_joints());
        if !self.ops.iter().any(keyed) {
            return &NOTHING_KEYED;
        }
        self.morphs.get_or_init(|| {
            let mut out = std::mem::take(&mut self.spare.lock().unwrap_or_else(PoisonError::into_inner).1);
            evaluate(&self.ops, &self.joints, Want::Morphs, |s| out.clone_from(&s.morphs));
            out
        })
    }

    pub(super) fn morphs_mut(&mut self) -> &mut MorphPose {
        if self.morphs.get().is_none() {
            let morphs = self.morphs().clone();
            let _ = self.morphs.set(morphs);
        }
        self.morphs.get_mut().expect("set just above")
    }

    /// The matrix of one joint of a pending pose, as
    /// [`Skeleton::update`](super::Skeleton::update) works it out, from the
    /// joints it hangs from alone. `hidden`: joints that don't show.
    #[doc(hidden)]
    pub fn chain_matrix(&self, joint: usize, hidden: impl Fn(usize) -> bool) -> Option<Mat4> {
        thread_local!(static CHAIN: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) });
        self.joints.get(joint)?;
        let mut chain = CHAIN.take();
        chain.clear();
        chain.extend(std::iter::successors(Some(joint), |&j| self.joints[j].parent));
        chain.reverse(); // parents come first in the list, too
        let mut matrix = Mat4::IDENTITY;
        evaluate(&self.ops, &self.joints, Want::Only(&chain), |s| {
            for (i, &j) in chain.iter().enumerate() {
                let local = s.joints[j].matrix();
                matrix = if i == 0 { local } else { matrix * local };
                if hidden(j) {
                    matrix = Mat4::ZERO;
                }
            }
        });
        CHAIN.set(chain);
        Some(matrix)
    }

    /// How far from the entity's origin `skin`'s mesh can reach in this
    /// pending pose, and how much a joint can stretch it. `None`: can't be
    /// told.
    #[doc(hidden)]
    pub fn reach(&mut self, skin: &Arc<MeshSkin>) -> Option<(f32, f32)> {
        let what = plays(&self.ops)?;
        let known = |r: &&Reach| r.what == what && std::ptr::eq(r.skin.as_ptr(), Arc::as_ptr(skin));
        if let Some(r) = self.reaches.iter().find(known) {
            return Some(r.far);
        }
        let far = furthest(&self.ops, &self.joints, skin);
        if self.reaches.len() >= 16 {
            self.reaches.clear();
        }
        self.reaches.push(Reach {
            what,
            skin: Arc::downgrade(skin),
            far,
        });
        Some(far)
    }
}

impl Deref for SkeletonPose {
    type Target = Vec<Transform3D>;
    fn deref(&self) -> &Vec<Transform3D> {
        self.joints()
    }
}
impl DerefMut for SkeletonPose {
    fn deref_mut(&mut self) -> &mut Vec<Transform3D> {
        self.joints();
        self.by_hand = true;
        self.now.get_mut().expect("worked out just above")
    }
}
impl Clone for SkeletonPose {
    fn clone(&self) -> Self {
        Self {
            joints: self.joints.clone(),
            now: self.now.clone(),
            morphs: self.morphs.clone(),
            ops: self.ops.clone(),
            by_hand: self.by_hand,
            spare: Mutex::default(),
            reaches: self.reaches.clone(),
        }
    }
}
impl PartialEq for SkeletonPose {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}
impl std::fmt::Debug for SkeletonPose {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}
impl<'a> IntoIterator for &'a SkeletonPose {
    type Item = &'a Transform3D;
    type IntoIter = std::slice::Iter<'a, Transform3D>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<'a> IntoIterator for &'a mut SkeletonPose {
    type Item = &'a mut Transform3D;
    type IntoIter = std::slice::IterMut<'a, Transform3D>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

/// A pose while it is worked out.
#[derive(Debug, Clone, Default)]
#[doc(hidden)]
pub struct Sampled {
    pub joints: Vec<Transform3D>,
    pub morphs: MorphPose,
}

/// What of a pose is wanted.
#[derive(Clone, Copy)]
#[doc(hidden)]
pub enum Want<'a> {
    All,
    Joints,
    Morphs,
    /// These joints alone, in rising order.
    Only(&'a [usize]),
}

impl Want<'_> {
    pub fn morphs(self) -> bool {
        matches!(self, Self::All | Self::Morphs)
    }
    pub fn joints(self) -> bool {
        !matches!(self, Self::Morphs)
    }
    pub fn joint(self, j: usize) -> bool {
        match self {
            Self::Only(some) => some.binary_search(&j).is_ok(),
            Self::Morphs => false,
            Self::All | Self::Joints => true,
        }
    }
}

impl Sampled {
    pub fn reset(&mut self, joints: &Joints, want: Want) {
        self.morphs.clear();
        match want {
            Want::All | Want::Joints => {
                self.joints.clear();
                self.joints.extend(joints.iter().map(|j| j.rest));
            }
            Want::Only(some) => {
                self.joints.resize(joints.len(), Transform3D::default());
                for &j in some {
                    self.joints[j] = joints[j].rest;
                }
            }
            Want::Morphs => {}
        }
    }

    pub fn mix(&mut self, source: &Self, weight: f32, want: Want) {
        let one = |a: &mut Transform3D, b: &Transform3D| {
            a.position = a.position.lerp(b.position, weight);
            a.scale = a.scale.lerp(b.scale, weight);
            a.rotation = a.rotation.slerp(b.rotation, weight);
        };
        match want {
            Want::Only(some) => {
                for &j in some {
                    if let (Some(a), Some(b)) = (self.joints.get_mut(j), source.joints.get(j)) {
                        one(a, b);
                    }
                }
            }
            Want::All | Want::Joints => {
                for (a, b) in self.joints.iter_mut().zip(&source.joints) {
                    one(a, b);
                }
            }
            Want::Morphs => {}
        }
        if want.morphs() {
            self.morphs.mix(&source.morphs, weight);
        }
    }
}

/// A step of working out a pose. They run on a stack of poses: `Play` puts
/// one on it, `Layer` lays the topmost over the one below.
#[derive(Debug, Clone)]
#[doc(hidden)]
pub enum Op {
    Play(Arc<Playing>),
    Layer {
        weight: f32,
        mode: LayerBlend,
        mask: Option<JointMask>,
        reference: Reference,
    },
    /// Takes out what this joint walks and turns: the entity has it.
    Root(usize),
}

/// What an additive layer's pose is measured from.
#[derive(Debug, Clone)]
#[doc(hidden)]
pub enum Reference {
    Rest,
    /// The start of the state that plays.
    Start(Arc<Playing>),
    Given(Arc<[Transform3D]>),
}

/// What one animator plays, without its layers.
#[derive(Debug, Clone)]
#[doc(hidden)]
pub struct Playing {
    pub graph: Arc<AnimationGraph>,
    pub state: usize,
    pub time: f64,
    pub parameters: Vec<AnimationParameter>,
    /// What it fades out of, and how much of that still shows.
    pub fade: Option<(Outgoing, f32)>,
}

#[derive(Debug, Clone)]
#[doc(hidden)]
pub enum Outgoing {
    State(usize, f64),
    /// The pose a fade was in when another took over.
    Frozen(Arc<Sampled>),
}

impl Playing {
    fn state(&self, i: usize, time: f64, joints: &Joints, want: Want, out: &mut Sampled, scratch: &mut Sampled) {
        let state = &self.graph.states[i];
        out.reset(joints, want);
        let source = (joints, want);
        state
            .motion
            .sample(state.clock(time), 1., &self.parameters, source, out, scratch, &mut 0.);
    }

    pub fn sample(&self, joints: &Joints, want: Want, [out, scratch, from]: &mut [Sampled; 3]) {
        self.state(self.state, self.time, joints, want, out, scratch);
        match &self.fade {
            Some((Outgoing::State(i, time), left)) => {
                self.state(*i, *time, joints, want, from, scratch);
                out.mix(from, *left, want);
            }
            Some((Outgoing::Frozen(pose), left)) => out.mix(pose, *left, want),
            None => {}
        }
    }

    /// The whole pose, to fade out of.
    pub fn frozen(&self, joints: &Joints) -> Arc<Sampled> {
        let mut buffers = <[Sampled; 3]>::default();
        self.sample(joints, Want::All, &mut buffers);
        let [out, ..] = buffers;
        Arc::new(out)
    }
}

pub(super) fn evaluate(ops: &[Op], joints: &Joints, want: Want, read: impl FnOnce(&Sampled)) {
    thread_local!(static STACK: RefCell<Vec<Sampled>> = const { RefCell::new(Vec::new()) });
    let mut stack = STACK.take();
    let mut top = 0; // the first free place
    if !matches!(ops.first(), Some(Op::Play(_))) {
        stack.resize_with(stack.len().max(1), Sampled::default);
        stack[0].reset(joints, want);
        top = 1;
    }
    for op in ops {
        // Three buffers past what is on it.
        if stack.len() < top + 3 {
            stack.resize_with(top + 3, Sampled::default);
        }
        let (done, free) = stack.split_at_mut(top);
        let free: &mut [Sampled; 3] = (&mut free[..3]).try_into().expect("resized just above");
        match op {
            Op::Play(playing) => {
                playing.sample(joints, want, free);
                top += 1;
            }
            Op::Layer {
                weight,
                mode,
                mask,
                reference,
            } => {
                let [.., below, over] = done else {
                    continue; // never: a layer comes after what it lies on
                };
                let [start, scratch, _] = free;
                if let (LayerBlend::Additive, Reference::Start(p)) = (mode, reference) {
                    let state = &p.graph.states[p.state];
                    start.reset(joints, want);
                    let source = (joints, want);
                    state
                        .motion
                        .sample(state.clock(0.), 1., &p.parameters, source, start, scratch, &mut 0.);
                }
                if want.morphs() {
                    below.morphs.layer(&over.morphs, *weight, *mode == LayerBlend::Additive);
                }
                if want.joints() {
                    let from = |i: usize| match reference {
                        Reference::Rest => None,
                        Reference::Start(_) => start.joints.get(i),
                        Reference::Given(pose) => pose.get(i),
                    };
                    for (i, (a, b)) in below.joints.iter_mut().zip(&over.joints).enumerate() {
                        if !want.joint(i) || mask.as_ref().is_some_and(|m| !m.contains(i)) {
                            continue;
                        }
                        lay(a, b, from(i).unwrap_or(&joints[i].rest), *weight, *mode);
                    }
                }
                top -= 1;
            }
            Op::Root(root) => {
                if let (Some(rest), Some(pose), true) = (
                    joints.get(*root).map(|j| j.rest),
                    done.last_mut().and_then(|s| s.joints.get_mut(*root)),
                    want.joint(*root),
                ) {
                    pose.position.x = rest.position.x;
                    pose.position.z = rest.position.z;
                    pose.rotation = Quat::from_rotation_y(-turn(pose.rotation, rest.rotation)) * pose.rotation;
                }
            }
        }
    }
    read(&stack[0]);
    STACK.set(stack);
}

/// Lays `b` over `a`; an additive layer adds how `b` differs from `r`.
fn lay(a: &mut Transform3D, b: &Transform3D, r: &Transform3D, w: f32, mode: LayerBlend) {
    match mode {
        LayerBlend::Override => {
            a.position = a.position.lerp(b.position, w);
            a.rotation = a.rotation.slerp(b.rotation, w);
            a.scale = a.scale.lerp(b.scale, w);
        }
        LayerBlend::Additive => {
            a.position += (b.position - r.position) * w;
            a.scale += (b.scale - r.scale) * w;
            a.rotation = (a.rotation * Quat::IDENTITY.slerp(r.rotation.inverse() * b.rotation, w)).normalize();
        }
    }
}

/// How far a mesh can reach while `what` plays, whatever its clips do.
#[derive(Clone)]
struct Reach {
    what: u64,
    skin: Weak<MeshSkin>,
    far: (f32, f32),
}

/// A number for the clips that play and how they lie on each other; `None`
/// when a pose from outside takes part.
pub(super) fn plays(ops: &[Op]) -> Option<u64> {
    let mut hash = super::clip::reloads() ^ 0xcbf2_9ce4_8422_2325;
    let mut add = |v: u64| hash = (hash ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
    for op in ops {
        match op {
            Op::Play(p) => add(p.graph.id),
            Op::Layer {
                mode: LayerBlend::Additive,
                reference: Reference::Given(_),
                ..
            } => return None,
            Op::Layer { mode, .. } => add(u64::from(*mode == LayerBlend::Additive)),
            Op::Root(_) => {} // takes away from the pose only
        }
    }
    Some(hash)
}

/// How far each joint can get from the entity while `ops` play, and how much
/// it can be scaled: straight limbs, in whatever direction. Empty if nothing
/// plays.
pub(super) fn far(ops: &[Op], joints: &Joints) -> Vec<(f32, f32)> {
    let mut stack: Vec<Vec<(f32, f32)>> = Vec::new();
    for op in ops {
        match op {
            Op::Play(p) => stack.push(p.graph.reach(joints).to_vec()),
            Op::Layer { mode, .. } => {
                if let (Some(over), Some(below)) = (stack.pop(), stack.last_mut()) {
                    for (a, b) in below.iter_mut().zip(over) {
                        *a = match mode {
                            LayerBlend::Override => (a.0.max(b.0), a.1.max(b.1)),
                            // The difference of two poses within `b`.
                            LayerBlend::Additive => (a.0 + 2.0 * b.0, a.1 + 2.0 * b.1),
                        };
                    }
                }
            }
            Op::Root(_) => {}
        }
    }
    let mut far = stack.pop().unwrap_or_default();
    for j in 0..far.len() {
        if let Some(p) = joints[j].parent {
            let (away, scale) = far[p];
            far[j] = (away + scale * far[j].0, scale * far[j].1);
        }
    }
    far
}

/// How far the corners of `skin`'s mesh can get from the entity while `ops`
/// play, and how much they can be stretched.
fn furthest(ops: &[Op], joints: &Joints, skin: &MeshSkin) -> (f32, f32) {
    let far = far(ops, joints);
    let same = Arc::ptr_eq(&skin.joints, joints);
    let (mut most, mut stretch) = (0.0f32, 1.0f32);
    for (slot, &own) in skin.slots.iter().enumerate() {
        let (center, radius) = skin.bounds[slot];
        if radius < 0.0 {
            continue;
        }
        let own = usize::from(own);
        let joint = if same {
            Some(own)
        } else {
            joints.iter().position(|j| j.name == skin.joints[own].name)
        };
        let Some(&(away, scale)) = joint.and_then(|j| far.get(j)) else {
            most = most.max(center.length() + radius); // as modelled
            continue;
        };
        let bind = skin.inverse_binds[slot];
        let grown = scale * max_scale(bind);
        most = most.max(away + scale * bind.transform_point3(center).length() + grown * radius);
        stretch = stretch.max(grown);
    }
    // A little more than the sums, which round.
    (most * 1.001, stretch * 1.001)
}

/// Everything that can see a character or its shadow this frame.
#[derive(Default)]
#[doc(hidden)]
pub struct Viewers {
    /// Off: as if all of the world were on screen.
    pub on: bool,
    cameras: Vec<[Vec4; 6]>,
    boxes: Vec<(Vec3, Vec3)>,
    /// What the sun's shadows can fall on, and from where it is seen.
    lit: Vec<([Vec4; 6], Vec3)>,
    sunlight: Vec3,
    sweep: f32,
    /// How far the shadows' direction can be from the sun's, in radians.
    held: f32,
    /// Lights with shadows: where, and how far they shine (`w`).
    lamps: Vec<Vec4>,
}

impl Viewers {
    pub fn clear(&mut self) {
        self.on = true;
        self.cameras.clear();
        self.boxes.clear();
        self.lit.clear();
        self.lamps.clear();
    }

    pub fn add_camera(&mut self, camera: &Camera3D) {
        self.cameras.push(frustum_planes(camera.view_proj()));
    }

    /// The box global illumination looks at.
    pub fn add_box(&mut self, (min, max): (Vec3, Vec3)) {
        self.boxes.push((min, max));
    }

    /// A camera that sees shadows, as `Frame3D::collect` culls their casters.
    pub fn add_shadows(&mut self, camera: &Camera3D, lighting: &super::Lighting) {
        let distance = lighting.shadow_distance;
        let near = camera.near * 2.0;
        let lit = Camera3D {
            far: distance.clamp(near, camera.far.max(near)),
            ..*camera
        };
        self.lit.push((frustum_planes(lit.view_proj()), camera.position));
        self.held = lighting.shadow_sun_step.max(0.0);
        self.sunlight = lighting.sun_direction.try_normalize().unwrap_or(Vec3::NEG_Y);
        self.sweep = distance * 2.0;
    }

    /// The lights with shadows, where somebody sees what they light. After
    /// the cameras and boxes.
    pub fn add_lamps(&mut self, world: &World) {
        let mut add = |t: &Transform3D, range: f32| {
            if self.sees_sphere(t.position, range) {
                self.lamps.push(t.position.extend(range));
            }
        };
        for (t, l) in world.query_ref::<(&Transform3D, &PointLight3D)>().iter() {
            if l.shadows {
                add(t, l.range);
            }
        }
        for (t, l) in world.query_ref::<(&Transform3D, &SpotLight3D)>().iter() {
            if l.shadows {
                add(t, l.range);
            }
        }
    }

    fn sees_sphere(&self, center: Vec3, radius: f32) -> bool {
        self.cameras.iter().any(|planes| sphere_visible(planes, center, radius))
            || (self.boxes.iter()).any(|&(min, max)| sphere_touches_box(center, radius, min, max))
    }

    /// Whether something within `radius` of `center`, or a shadow it casts,
    /// can be seen.
    pub fn see(&self, center: Vec3, radius: f32) -> bool {
        // Written so that a radius or place that isn't a number is seen.
        if !self.on || !(center.is_finite() && radius.is_finite()) || self.sees_sphere(center, radius) {
            return true;
        }
        let shadow = |(planes, eye): &([Vec4; 6], Vec3)| {
            let length = center.distance(*eye) + self.sweep + radius;
            let end = center + self.sunlight * length;
            super::collect::capsule_crosses(planes, center, end, radius + length * self.held)
        };
        self.lit.iter().any(shadow)
            || self.lamps.iter().any(|l| {
                let reach = l.w + radius;
                l.truncate().distance_squared(center) <= reach * reach
            })
    }
}

/// Whether the pose hides joint `j`: at rest, or by a clip.
#[doc(hidden)]
pub fn hides(joints: &Joints, morphs: &MorphPose, j: usize) -> bool {
    let rest = joints[j].visible;
    !match morphs.property(AnimatedProperty::JointVisible(j)) {
        Some((v, c)) => v.x + (1.0 - c) * if rest { 1.0 } else { 0.0 } >= 0.5,
        None => rest,
    }
}
