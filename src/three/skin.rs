//! Skinned meshes: a [`Skeleton`] of joints, posed every frame, bends the
//! meshes bound to it (characters, animals, hands).

use std::sync::Arc;

use glam::{Mat4, Vec3};

use super::AnimatedProperty;
use super::collect::Instance3D;
use super::pose::{SkeletonPose, Viewers};
use super::{Assets3D, LodGroup, LodShadow, MeshData, Model, ModelMaterial, ModelMaterials, Transform3D, linear};
use crate::attach::Attached3D;
use crate::hierarchy::{Disabled, Hidden};
use ponko_ecs::{Component, Entity, Or, With, Without, World};

/// One joint of a [`Skeleton`]: its name, the joint it hangs from, and
/// where it sits relative to that joint when nothing moves it (its rest
/// pose).
///
/// ```
/// # use ponko::prelude::*;
/// let shoulder = ponko::anim::SkeletonJoint::new("shoulder", None);
/// let elbow = ponko::anim::SkeletonJoint::new("elbow", 0).with_rest(ponko::d3::Transform::at(vec3(0.0, -0.3, 0.0)));
/// let arm = ponko::anim::Skeleton::new(vec![shoulder, elbow]);
/// assert_eq!(arm.find("elbow"), Some(1));
/// ```
///
/// New fields may be added in any release: build one with
/// [`new`](Self::new) and [`with_rest`](Self::with_rest).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SkeletonJoint {
    /// Its name, for finding it and for binding meshes made for another
    /// skeleton with the same names.
    pub name: String,
    /// The joint it hangs from (an index into the same list, before this
    /// one); `None` for a root, which sits in the entity's own space.
    pub parent: Option<usize>,
    /// Where it sits relative to its parent at rest.
    pub rest: Transform3D,
    /// Whether it shows at rest (glTF's `KHR_node_visibility`). Default
    /// true. A hidden joint hides everything under it; clips can show it
    /// ([`AnimatedProperty::JointVisible`](crate::anim::AnimatedProperty::JointVisible)).
    pub visible: bool,
}

impl SkeletonJoint {
    /// A joint called `name` hanging from `parent` (an earlier joint's
    /// index, or `None` for a root), at rest where its parent is; place it
    /// with [`with_rest`](Self::with_rest).
    /// ```
    /// use ponko::anim::SkeletonJoint;
    /// let hip = SkeletonJoint::new("hip", None);
    /// let knee = SkeletonJoint::new("knee", 0);
    /// assert_eq!((hip.parent, knee.parent), (None, Some(0)));
    /// ```
    #[must_use]
    pub fn new(name: impl Into<String>, parent: impl Into<Option<usize>>) -> Self {
        Self {
            name: name.into(),
            parent: parent.into(),
            rest: Transform3D::default(),
            visible: true,
        }
    }

    with_fields! {
        /// Sets [`rest`](Self::rest), where it sits relative to its parent
        /// at rest.
        rest: Transform3D => with_rest;
        /// Sets [`visible`](Self::visible), whether it shows at rest.
        visible: bool => with_visible;
    }
}

/// A component that poses the skinned [`Model`] on the same entity (and the
/// models whose [`SkinOf`] points at it): each joint's `pose` is where it
/// sits relative to its parent this frame, and the mesh's corners follow
/// the joints they're weighted to. Loaded from a glTF file with
/// [`Graphics::load_skeleton`](crate::gfx::Graphics::load_skeleton), or made in code with
/// [`Skeleton::new`]. Cloning one is cheap: the joints are shared.
///
/// A skinned model without a skeleton draws in the pose it was modelled in.
///
/// **WebGL2:** meshes are posed on the CPU there (the same picture) instead
/// of by a compute pass, at the price of CPU time.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let body = ctx.gfx.load_mesh("models/fox.glb");
/// let skeleton = ctx.gfx.load_skeleton("models/fox.glb");
/// let head = skeleton.find("head").unwrap();
/// let fox = ctx.world.spawn((ponko::d3::Transform::default(), ponko::render::Model::new(body), skeleton));
/// // Later, in a system: turn the head.
/// let s = ctx.world.get_mut::<ponko::anim::Skeleton>(fox).unwrap();
/// s.pose[head].rotation = Quat::from_rotation_y(0.5);
/// # }
/// ```
#[derive(Debug, Clone, Component)]
pub struct Skeleton {
    joints: Arc<[SkeletonJoint]>,
    /// Where each joint sits relative to its parent, as the next frame
    /// draws it; starts at the rest pose. Joints past its end stay at rest.
    /// An animated pose is worked out when it is read, or drawn.
    pub pose: SkeletonPose,
    /// Each joint's matrix in the entity's space, worked out from `pose`
    /// just before drawing (zero for a hidden joint and what hangs from it).
    matrices: Vec<Mat4>,
    /// Whether a joint is hidden at rest.
    rest_hidden: bool,
}

impl Skeleton {
    /// A skeleton of `joints`, at rest.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let root = ponko::anim::SkeletonJoint::new("root", None).with_rest(ponko::d3::Transform::at(vec3(0.0, 1.0, 0.0)));
    /// let s = ponko::anim::Skeleton::new(vec![root]);
    /// assert_eq!(s.joint_matrix(0), Mat4::from_translation(vec3(0.0, 1.0, 0.0)));
    /// ```
    ///
    /// # Panics
    ///
    /// If a joint's parent isn't an earlier joint, or there are more than
    /// 65536 joints; [`try_new`](Self::try_new) returns those as errors.
    #[must_use]
    pub fn new(joints: Vec<SkeletonJoint>) -> Self {
        Self::try_new(joints).unwrap_or_else(|e| panic!("Skeleton::new: {}", e.message()))
    }

    /// A skeleton of `joints`, at rest, like [`new`](Self::new), or why the
    /// joints can't form one. For joint lists from files or tools.
    ///
    /// # Errors
    ///
    /// An [`ErrorKind::Limit`](crate::error::ErrorKind::Limit)
    /// error for more than 65536 joints, an
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) error naming the
    /// first joint whose parent doesn't come before it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::anim::{SkeletonJoint, Skeleton};
    /// let orphan = SkeletonJoint::new("hand", 3);
    /// let err = Skeleton::try_new(vec![orphan]).unwrap_err();
    /// assert_eq!(err.kind(), ErrorKind::Invalid);
    /// ```
    pub fn try_new(joints: Vec<SkeletonJoint>) -> Result<Self, crate::error::Error> {
        use crate::error::{Error, ErrorKind};
        if joints.len() > 1 << 16 {
            return Err(Error::new(
                ErrorKind::Limit,
                format!("more than 65536 joints ({})", joints.len()),
            ));
        }
        for (i, j) in joints.iter().enumerate() {
            if let Some(p) = j.parent
                && p >= i
            {
                return Err(Error::new(
                    ErrorKind::Invalid,
                    format!(
                        "joint {i} ({}) hangs from joint {p}, which doesn't come before it",
                        j.name
                    ),
                ));
            }
        }
        Ok(Self::from_shared(joints.into()))
    }

    pub(crate) fn from_shared(joints: Arc<[SkeletonJoint]>) -> Self {
        let pose = SkeletonPose::rest(joints.clone());
        let rest_hidden = joints.iter().any(|j| !j.visible);
        let mut s = Self {
            joints,
            pose,
            matrices: Vec::new(),
            rest_hidden,
        };
        s.update();
        s
    }

    /// Follows its file, exported again with skeleton `new`: with the same
    /// joints (names and parents) it keeps its pose, but joints at rest go
    /// to their new rest; with others it becomes `new`, at rest. Whether the
    /// joints were the same.
    pub(super) fn follow(&mut self, new: &Skeleton) -> bool {
        let same = self.joints.len() == new.joints.len()
            && self
                .joints
                .iter()
                .zip(new.joints.iter())
                .all(|(a, b)| a.name == b.name && a.parent == b.parent);
        if !same {
            *self = new.clone();
            return false;
        }
        for (pose, (old, new)) in self.pose.iter_mut().zip(self.joints.iter().zip(new.joints.iter())) {
            if *pose == old.rest {
                *pose = new.rest;
            }
        }
        let (pose, morphs) = (self.pose.clone(), self.pose.morphs().clone());
        self.joints = Arc::clone(&new.joints);
        self.reset_pose();
        self.pose.clone_from_slice(&pose);
        *self.pose.morphs_mut() = morphs;
        self.rest_hidden = new.rest_hidden;
        self.update();
        true
    }

    /// The joints, in order (parents before children).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let s = ponko::anim::Skeleton::new(vec![ponko::anim::SkeletonJoint::new("hip", None)]);
    /// assert_eq!(s.joints()[0].name, "hip");
    /// ```
    #[must_use]
    pub fn joints(&self) -> &[SkeletonJoint] {
        &self.joints
    }

    /// The first joint called `name`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let s = ponko::anim::Skeleton::new(vec![ponko::anim::SkeletonJoint::new("hip", None)]);
    /// assert_eq!(s.find("hip"), Some(0));
    /// assert_eq!(s.find("tail"), None);
    /// ```
    #[must_use]
    pub fn find(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    /// Puts every joint back in its rest pose.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut s = ponko::anim::Skeleton::new(vec![ponko::anim::SkeletonJoint::new("hip", None)]);
    /// s.pose[0].position.y = 3.0;
    /// s.reset_pose();
    /// assert_eq!(s.pose[0], ponko::d3::Transform::default());
    /// ```
    pub fn reset_pose(&mut self) {
        // Nothing plays: at rest.
        self.pose.start(&self.joints);
    }

    /// Forgets the pose for another: `ops` say how to work it out.
    pub(super) fn start_pose(&mut self) -> (&Arc<[SkeletonJoint]>, &mut Vec<super::pose::Op>) {
        (&self.joints, self.pose.start(&self.joints))
    }

    /// Writes sampled morph channels by name, preserving all unrelated weights.
    /// Call after manual clip sampling or Animator::update. Automatic animators
    /// write the model's component themselves, including SkinOf attachments.
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::anim::Skeleton::new(vec![]);
    /// let mut weights = ponko::anim::MorphWeights(vec![0.5]);
    /// s.write_morph_weights(&["smile".into()], &mut weights);
    /// assert_eq!(weights.get(0), 0.5);
    /// ```
    pub fn write_morph_weights(&self, names: &[String], weights: &mut MorphWeights) {
        self.pose.morphs().write(names, weights);
    }

    /// Joint `joint`'s matrix in the entity's own space, from `pose` as it
    /// is now: where a hand is, to put a cup in it. Multiply by the entity's
    /// [`Transform3D::matrix`] for the world.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let root = ponko::anim::SkeletonJoint::new("root", None).with_rest(ponko::d3::Transform::at(vec3(0.0, 1.0, 0.0)));
    /// let tip = ponko::anim::SkeletonJoint::new("tip", 0).with_rest(ponko::d3::Transform::at(vec3(0.0, 2.0, 0.0)));
    /// let mut s = ponko::anim::Skeleton::new(vec![root, tip]);
    /// s.pose[0].rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    /// let at = s.joint_matrix(1).transform_point3(Vec3::ZERO);
    /// assert!((at - vec3(-2.0, 1.0, 0.0)).length() < 1e-5);
    /// ```
    ///
    /// # Panics
    ///
    /// If there's no joint `joint`.
    #[must_use]
    pub fn joint_matrix(&self, joint: usize) -> Mat4 {
        let mut m = self.local(joint);
        let mut at = self.joints[joint].parent;
        while let Some(p) = at {
            m = self.local(p) * m;
            at = self.joints[p].parent;
        }
        m
    }

    /// How large joint `joint` is at rest, in the entity's own space: 100 in
    /// many models made in centimetres.
    fn rest_scale(&self, joint: usize) -> Vec3 {
        let mut m = Mat4::IDENTITY;
        let mut at = Some(joint);
        while let Some(j) = at {
            m = self.joints[j].rest.matrix() * m;
            at = self.joints[j].parent;
        }
        m.to_scale_rotation_translation().0
    }

    fn local(&self, joint: usize) -> Mat4 {
        self.pose.get(joint).unwrap_or(&self.joints[joint].rest).matrix()
    }

    /// The value the clips sampled this frame for `target` (a joint's
    /// visibility, a material's value), in the components it reads; `None`
    /// when no clip keys it. With weights below 1 (a crossfade, a layer)
    /// this is the clips' weighted mean: the engine mixes it with the
    /// target's own value by the weight they leave over.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::anim::{AnimatedProperty, AnimationClip, AnimationTrack, Interpolation, SkeletonJoint, PropertyAnimation, Skeleton};
    /// let mut s = Skeleton::new(vec![SkeletonJoint::new("lamp", None)]);
    /// let off = AnimationTrack::new(vec![0.0, 1.0], vec![Vec4::X, Vec4::ZERO], Interpolation::Step);
    /// let blink = AnimationClip::new("blink", &s, vec![])
    ///     .with_property_tracks(vec![PropertyAnimation::new(AnimatedProperty::JointVisible(0), off)]);
    /// blink.sample(1.0, &mut s);
    /// assert_eq!(s.property(AnimatedProperty::JointVisible(0)), Some(Vec4::ZERO));
    /// assert!(!s.joint_visible(0));
    /// ```
    #[must_use]
    pub fn property(&self, target: AnimatedProperty) -> Option<glam::Vec4> {
        self.pose.morphs().property(target).map(|(v, c)| v / c)
    }

    /// Sets `target` to `value` for this frame, as a clip sampled at full
    /// weight would: hide a joint by hand with
    /// `set_property(AnimatedProperty::JointVisible(j), Vec4::ZERO)`.
    /// Cleared by [`reset_pose`](Self::reset_pose) (an
    /// [`Animator`](crate::anim::Animator) resets every frame).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::anim::{AnimatedProperty, SkeletonJoint, Skeleton};
    /// let mut s = Skeleton::new(vec![SkeletonJoint::new("lamp", None)]);
    /// s.set_property(AnimatedProperty::JointVisible(0), Vec4::ZERO);
    /// assert!(!s.joint_visible(0));
    /// ```
    pub fn set_property(&mut self, target: AnimatedProperty, value: glam::Vec4) {
        self.pose.morphs_mut().set_property(target, value, 1.0);
    }

    /// Whether joint `joint` itself shows this frame: its rest visibility
    /// ([`SkeletonJoint::visible`]) unless a clip keys it. A shown joint under a
    /// hidden one still isn't drawn. Joints past the end show.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let s = ponko::anim::Skeleton::new(vec![ponko::anim::SkeletonJoint::new("lid", None).with_visible(false)]);
    /// assert!(!s.joint_visible(0));
    /// assert!(s.joint_visible(7));
    /// ```
    #[must_use]
    pub fn joint_visible(&self, joint: usize) -> bool {
        joint >= self.joints.len() || !super::pose::hides(&self.joints, self.pose.morphs(), joint)
    }

    /// Works out every joint's matrix from the pose, for drawing. A hidden
    /// joint's matrix is zero, and so are those of the joints under it.
    pub(crate) fn update(&mut self) {
        self.matrices.clear();
        let hides = self.rest_hidden || self.pose.morphs().keys_visibility();
        for (i, j) in self.joints.iter().enumerate() {
            let local = self.pose.get(i).unwrap_or(&j.rest).matrix();
            let m = match j.parent {
                Some(p) => self.matrices[p] * local,
                None => local,
            };
            self.matrices.push(m);
            if hides && !self.joint_visible(i) {
                self.matrices[i] = Mat4::ZERO;
            }
        }
    }

    /// Joint `joint`'s matrix as [`update`](Self::update) would work it out,
    /// without posing the rest of a skeleton that isn't posed yet.
    fn drawn_matrix(&self, joint: usize) -> Option<Mat4> {
        if !self.pose.is_pending() {
            return self.matrices.get(joint).copied();
        }
        let morphs = self.pose.morphs();
        let hides = self.rest_hidden || morphs.keys_visibility();
        self.pose
            .chain_matrix(joint, |j| hides && super::pose::hides(&self.joints, morphs, j))
    }

    /// The joint matrices as of the last [`update`](Self::update).
    pub(crate) fn matrices(&self) -> &[Mat4] {
        &self.matrices
    }

    pub(crate) fn shares_joints(&self, joints: &Arc<[SkeletonJoint]>) -> bool {
        Arc::ptr_eq(&self.joints, joints)
    }

    pub(crate) fn shared_joints(&self) -> &Arc<[SkeletonJoint]> {
        &self.joints
    }
}

/// Poses this entity's skinned [`Model`] with another entity's [`Skeleton`],
/// and draws it where that entity is: clothes, hair and swappable parts made
/// for the same skeleton.
///
/// Joints are matched by name, so a part works on any skeleton that has its
/// joints. The entity needs no [`d3::Transform`](crate::d3::Transform) of its
/// own.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let body = ctx.gfx.load_mesh("people/body.glb");
/// let hat = ctx.gfx.load_mesh("people/hat.glb");
/// let skeleton = ctx.gfx.load_skeleton("people/body.glb");
/// let person = ctx.world.spawn((ponko::d3::Transform::default(), ponko::render::Model::new(body), skeleton));
/// ctx.world.spawn((ponko::render::Model::new(hat), ponko::anim::SkinOf(person)));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Component, serde::Serialize, serde::Deserialize)]
pub struct SkinOf(pub Entity);

/// Keeps this entity's [`d3::Transform`](crate::d3::Transform) on a joint of
/// another entity's [`Skeleton`], moved by `offset` along the joint's axes: a
/// gun in a hand, a hat on a head.
///
/// The offset and its scale are in the units of the skeleton's entity,
/// whatever units the model's file was made in: many skeletons are in
/// centimetres, with joints scaled by 100, and a cup keeps its size on those
/// too. Scaling the entity scales what it holds. For something that stretches
/// when an animation stretches the joint, see
/// [`with_joint_stretch`](Self::with_joint_stretch).
///
/// The engine sets it just before drawing, so systems see last frame's place;
/// [`Skeleton::joint_matrix`] gives this frame's. Attachments can hang from
/// attached models (a lance in the hand of a rider on a horse): each is placed
/// after what it hangs from, in the same frame. Entities attached to each
/// other in a loop stay where they are, with a warning.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, person: Entity, cup: ponko::render::Mesh) {
/// let hand = ctx.world.get::<ponko::anim::Skeleton>(person).unwrap().find("hand_r").unwrap();
/// ctx.world.spawn((
///     ponko::d3::Transform::default(),
///     ponko::render::Model::new(cup),
///     ponko::anim::AttachToJoint::new(person, hand).with_offset(ponko::d3::Transform::at(vec3(0.0, 0.05, 0.0))),
/// ));
/// # }
/// ```
///
/// New fields may be added in any release: build one with
/// [`new`](Self::new) and [`with_offset`](Self::with_offset).
#[derive(Debug, Clone, Copy, PartialEq, Component, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct AttachToJoint {
    /// The entity with the [`Skeleton`].
    pub skeleton: Entity,
    /// Which of its joints.
    pub joint: usize,
    /// Where this entity sits, along the joint's axes, in the units of the
    /// skeleton's entity.
    pub offset: Transform3D,
    /// Whether this entity stretches with the joint. Off by default.
    #[serde(default)]
    pub joint_stretch: bool,
}

impl AttachToJoint {
    /// Follow joint `joint` of the skeleton on entity `skeleton`, sitting
    /// exactly on the joint; move it with [`with_offset`](Self::with_offset).
    /// ```
    /// # use ponko::prelude::*;
    /// # let person = ponko::prelude::World::new().spawn((ponko::d3::Transform::default(),));
    /// let held = ponko::anim::AttachToJoint::new(person, 3).with_offset(ponko::d3::Transform::at(vec3(0.0, 0.05, 0.0)));
    /// assert_eq!(held.joint, 3);
    /// ```
    #[must_use]
    pub fn new(skeleton: Entity, joint: usize) -> Self {
        Self {
            skeleton,
            joint,
            offset: Transform3D::default(),
            joint_stretch: false,
        }
    }

    with_fields! {
        /// Sets [`offset`](Self::offset), where this entity sits on the joint.
        offset: Transform3D => with_offset;
        /// Sets [`joint_stretch`](Self::joint_stretch): with `true`, an
        /// animation that makes the joint twice as large as at rest makes
        /// this entity and its offset twice as large too.
        joint_stretch: bool => with_joint_stretch;
    }

    /// The place of the joint this hangs from, in the space of the skeleton's
    /// entity and without the scale of the file's units.
    fn holder(&self, skeleton: &Skeleton, joint: Mat4) -> Mat4 {
        let (now, rotation, position) = joint.to_scale_rotation_translation();
        let stretch = if self.joint_stretch {
            let rest = skeleton.rest_scale(self.joint);
            Vec3::select(rest.cmpeq(Vec3::ZERO), Vec3::ONE, now / rest)
        } else {
            Vec3::ONE
        };
        Mat4::from_scale_rotation_translation(stretch, rotation, position)
    }
}

/// How a skinned mesh binds to joints: per joint it uses (a "slot", which
/// the corners' `joints` index), the joint's name and index in the joints
/// it was made with, the inverse of where that joint was when the mesh was
/// modelled, and a sphere around the corners it moves.
#[derive(Debug, Clone)]
pub(crate) struct MeshSkin {
    pub joints: Arc<[SkeletonJoint]>,
    /// Per slot: index into `joints`.
    pub slots: Vec<u16>,
    pub inverse_binds: Vec<Mat4>,
    /// Per slot, in the mesh's own (bind) space: center and radius of the
    /// corners it moves; a negative radius when it moves none.
    pub bounds: Vec<(Vec3, f32)>,
}

impl MeshSkin {
    pub fn new(joints: Arc<[SkeletonJoint]>, slots: Vec<u16>, inverse_binds: Vec<Mat4>, data: &MeshData) -> Self {
        let n = slots.len();
        let mut boxes = vec![(Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)); n];
        for_each_influence(data, |corner, slot| {
            let (lo, hi) = &mut boxes[slot];
            *lo = lo.min(data.positions[corner]);
            *hi = hi.max(data.positions[corner]);
        });
        let centers: Vec<Vec3> = boxes.iter().map(|(lo, hi)| (*lo + *hi) / 2.0).collect();
        let mut radii = vec![-1.0f32; n];
        for_each_influence(data, |corner, slot| {
            radii[slot] = radii[slot].max(data.positions[corner].distance(centers[slot]));
        });
        Self {
            joints,
            slots,
            inverse_binds,
            bounds: centers.into_iter().zip(radii).collect(),
        }
    }
}

/// Where the joints of one list are in another, by name, for the meshes that
/// were made with another skeleton than the one they hang on. Found once for
/// each pair and kept while both lists are in use.
#[derive(Default)]
struct JointLinks(std::collections::HashMap<(usize, usize), JointLink>);

/// A pair of joint lists. The weak references keep the addresses it is found by
/// from being given to other lists.
struct JointLink {
    lists: [std::sync::Weak<[SkeletonJoint]>; 2],
    /// Per joint of the first list: its index in the second.
    joints: Vec<Option<usize>>,
}

impl JointLinks {
    /// Per joint of `from`: the joint of `to` with its name.
    fn between(&mut self, from: &Arc<[SkeletonJoint]>, to: &Arc<[SkeletonJoint]>) -> &[Option<usize>] {
        let address = |joints: &Arc<[SkeletonJoint]>| Arc::as_ptr(joints).cast::<()>() as usize;
        let link = self.0.entry((address(from), address(to))).or_insert_with(|| JointLink {
            lists: [Arc::downgrade(from), Arc::downgrade(to)],
            joints: from
                .iter()
                .map(|j| to.iter().position(|other| other.name == j.name))
                .collect(),
        });
        &link.joints
    }

    /// Forgets the pairs with a list that nothing uses any more.
    fn forget_unused(&mut self) {
        self.0
            .retain(|_, link| link.lists.iter().all(|list| list.strong_count() > 0));
    }
}

/// How much of each of its mesh's [morph targets](crate::render::MeshData::morph_targets)
/// a [`Model`] shows: 0 none, 1 all of it (more or less than that
/// exaggerates or inverts). By target index; missing ones are 0. A model
/// without this component shows its mesh's own weights (from its glTF
/// file, else none). Animation clips with weight tracks set it.
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let mut quad = ponko::render::MeshData::plane(1.0);
///     let mut up = vec![Vec3::ZERO; quad.positions.len()];
///     up[0] = vec3(0.0, 0.5, 0.0);
///     quad.morph_targets.push(ponko::anim::MorphTarget::new("raise", up));
///     let material = ctx.gfx.default_material();
///     let mesh = ctx.gfx.create_mesh(&quad, material);
///     let raise = ctx.gfx.morph_target(mesh, "raise").unwrap();
///     let mut weights = ponko::anim::MorphWeights::default();
///     weights.set(raise, 0.5); // halfway there
///     ctx.world.spawn((ponko::d3::Transform::default(), ponko::render::Model::new(mesh), weights));
/// });
/// ```
#[derive(Debug, Clone, Default, PartialEq, Component)]
pub struct MorphWeights(pub Vec<f32>);

impl MorphWeights {
    /// Target `target`'s weight (0 when not set).
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::anim::MorphWeights(vec![0.25]).get(0), 0.25);
    /// assert_eq!(ponko::anim::MorphWeights::default().get(3), 0.0);
    /// ```
    #[must_use]
    pub fn get(&self, target: usize) -> f32 {
        self.0.get(target).copied().unwrap_or(0.0)
    }

    /// Sets target `target`'s weight, growing the list as needed.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut w = ponko::anim::MorphWeights::default();
    /// w.set(2, 1.0);
    /// assert_eq!(w.0, [0.0, 0.0, 1.0]);
    /// ```
    pub fn set(&mut self, target: usize, weight: f32) {
        if self.0.len() <= target {
            self.0.resize(target + 1, 0.0);
        }
        self.0[target] = weight;
    }
}

/// What the CPU keeps about a mesh's morph targets: their names, the
/// weights it shows by default, and the farthest all of them together
/// move a corner (for culling).
#[derive(Debug)]
pub(crate) struct MeshMorph {
    pub names: Vec<String>,
    pub defaults: Vec<f32>,
    pub reach: f32,
    pub frames: Vec<super::MorphFrame>,
}

impl MeshMorph {
    pub fn new(data: &MeshData, defaults: Vec<f32>) -> Option<Self> {
        if data.morph_targets.is_empty() {
            return None;
        }
        let reach = (0..data.positions.len())
            .map(|i| data.morph_targets.iter().map(|t| t.positions[i].length()).sum::<f32>())
            .fold(0.0, f32::max);
        Some(Self {
            names: data.morph_targets.iter().map(|t| t.name.clone()).collect(),
            defaults,
            reach,
            frames: data.morph_frames.clone(),
        })
    }
}

/// Calls `f(corner, slot)` for every joint a corner is weighted to.
fn for_each_influence(data: &MeshData, mut f: impl FnMut(usize, usize)) {
    for (corner, (joints, weights)) in data.joints.iter().zip(&data.weights).enumerate() {
        for k in 0..4 {
            if weights[k] > 0.0 {
                f(corner, usize::from(joints[k]));
            }
        }
    }
}

/// Weights that add up to 1 (all on the first joint when they're all 0).
pub(crate) fn normalized(w: [f32; 4]) -> [f32; 4] {
    let w = w.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
    let sum: f32 = w.iter().sum();
    if sum <= 0.0 {
        [1.0, 0.0, 0.0, 0.0]
    } else {
        w.map(|v| v / sum)
    }
}

/// The matrix that moves a corner weighted `weights` to `joints`, given
/// each slot's skin matrix.
pub(crate) fn blend(skin: &[Mat4], joints: [u16; 4], weights: [f32; 4]) -> Mat4 {
    let mut m = Mat4::ZERO;
    for k in 0..4 {
        if weights[k] > 0.0 {
            m += skin.get(usize::from(joints[k])).copied().unwrap_or(Mat4::IDENTITY) * weights[k];
        }
    }
    m
}

/// One skinned model to draw this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SkinDraw {
    /// The skinned mesh.
    pub mesh: u32,
    pub instance: Instance3D,
    /// The model's entity (bits), to find its motion from last frame.
    pub entity: u64,
    /// The model matrix, and its largest scale.
    pub matrix: Mat4,
    pub scale: f32,
    /// A sphere around the posed mesh, in model space; negative radius:
    /// nothing to draw.
    pub bounds: (Vec3, f32),
    /// Its first skin matrix in `SkinFrame::matrices` (one per slot).
    pub first: u32,
    /// Its first morph weight in `SkinFrame::weights`, and how many (its
    /// mesh's morph targets; 0 for none).
    pub morph_first: u32,
    pub morph_count: u32,
    /// The material every part is drawn with (a `ModelMaterial`), or
    /// `u32::MAX`: each part's own.
    pub material: u32,
    /// Its per-part materials (a `ModelMaterials`), which win over
    /// `material`: where they start in `SkinFrame::part_materials`, and
    /// how many.
    pub parts: (u32, u32),
    /// For a renderer of a [`LodGroup`]: its place in the group's
    /// renderers (see `LodGroup::first_renderer`). [`NOT_LOD`] for a model.
    pub lod: u32,
    /// Whether its pose (skin matrices or morph weights) changed since the
    /// last frame, which posed it too: its motion vectors then follow the
    /// pose, from `SkinFrame::previous` and `previous_weights`.
    pub posed_motion: bool,
}

/// [`SkinDraw::lod`] of a skinned model that is not in a [`LodGroup`].
pub(crate) const NOT_LOD: u32 = u32::MAX;

/// This frame's skinned models and their skin matrices: the joints' matrices
/// times each slot's inverse bind matrix. Target cameras draw the same.
#[derive(Default)]
pub(crate) struct SkinFrame {
    pub draws: Vec<SkinDraw>,
    pub matrices: Vec<Mat4>,
    /// This frame's morph weights, `morph_count` per draw.
    pub weights: Vec<f32>,
    /// `(part, material)` lists of the draws with per-part materials, each
    /// sorted by part.
    pub part_materials: Vec<(u32, u32)>,
    /// The [`LodGroup`]s with a [`Skeleton`] and skinned renderers: the
    /// entity, its first draw and how many, sorted by entity. Every level's
    /// skinned renderers get a draw (each camera picks its own level), but
    /// only those a view draws are skinned on the GPU.
    pub lod_groups: Vec<(Entity, u32, u32)>,
    /// Whether the last frame's poses are kept, for motion vectors (TAA or
    /// temporal AO on): set before [`collect`](Self::collect).
    pub motion: bool,
    /// With `motion`: each draw's skin matrices and morph weights in the
    /// last frame, laid out as `matrices` and `weights` (this frame's where
    /// the draw has no past: new, another mesh, or not posed last frame).
    pub previous: Vec<Mat4>,
    pub previous_weights: Vec<f32>,
    /// The last frame's poses, by draw key (see [`PoseKey`]).
    history: PoseHistory,
    /// What hangs from joints, and how many attachments up its skeleton's own
    /// place is settled.
    attached: Vec<(usize, Entity, AttachToJoint)>,
    /// Space for the children of what hangs from joints.
    carried: Vec<Entity>,
    /// Whether attachments that hang from each other were reported.
    warned_loop: bool,
    links: JointLinks,
    shared: Vec<(Model, Entity, Entity)>,
    /// Who sees what: set before [`collect`](Self::collect), and everything
    /// is posed when it isn't.
    pub viewers: Viewers,
    /// The meshes worn with a [`SkinOf`]: the skeleton's entity (sorted by
    /// it), the mesh and its [`morph_reach`].
    worn: Vec<(Entity, u32, f32)>,
    /// The material overrides of the models, for every frame collected with
    /// these skins.
    overrides: std::sync::Mutex<super::collect::OverrideKeeper>,
    /// How many animated skeletons nobody saw, so that they weren't posed.
    pub unposed: usize,
}

impl SkinFrame {
    /// The material overrides, brought up to date (see
    /// [`OverrideKeeper`](super::collect::OverrideKeeper)).
    pub fn follow_overrides(
        &self,
        world: &mut World,
        assets: &Assets3D,
        ids: u32,
        track: bool,
    ) -> Arc<super::collect::Overrides> {
        let mut keeper = self.overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        keeper.follow(world, assets, ids, track)
    }

    /// The change tick up to which the overrides have read `world`'s removals.
    pub fn overrides_seen(&self, world: &World) -> Option<ponko_ecs::Tick> {
        let keeper = self.overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        keeper.changes_seen(world)
    }

    /// Poses every skeleton, moves what's attached to joints, and lists the
    /// skinned models.
    pub fn collect(&mut self, world: &mut World, assets: &Assets3D) {
        self.draws.clear();
        self.matrices.clear();
        self.weights.clear();
        self.part_materials.clear();
        self.lod_groups.clear();
        self.links.forget_unused();
        {
            crate::profile_scope!("render/collect/skins/pose");
            self.worn.clear();
            let worn = &mut self.worn;
            let mut parts = world
                .query::<(&Model, &SkinOf, Option<&MorphWeights>)>()
                .filter::<Without<Hidden>>();
            parts.for_each(|(m, of, w)| worn.push((of.0, m.mesh.id, morph_reach(assets, m.mesh.id, w))));
            worn.sort_unstable_by_key(|w| w.0.to_bits());
            // What hangs from something has its place only after `attach`;
            // that works out the joints it needs by itself.
            type Free = (Without<AttachToJoint>, Without<Attached3D>);
            type Hanging = Or<(With<AttachToJoint>, With<Attached3D>)>;
            let free = self.pose_seen::<Free>(world, assets);
            self.attach(world);
            self.unposed = free + self.pose_seen::<Hanging>(world, assets);
        }

        let out = &mut Out {
            draws: &mut self.draws,
            matrices: &mut self.matrices,
            weights: &mut self.weights,
            part_materials: &mut self.part_materials,
            links: &mut self.links,
        };
        world
            .query::<(
                Entity,
                &Transform3D,
                &Model,
                &Skeleton,
                Option<&MorphWeights>,
                Option<&super::ReceivesDecals>,
                (Option<&super::ModelEmissive>, Option<&super::ModelFade>),
                Option<&ModelMaterial>,
                Option<&ModelMaterials>,
            )>()
            .filter::<Without<Hidden>>()
            .for_each(|(e, t, m, s, w, r, emissive, material, parts)| {
                // Unskinned meshes go with the next query, skeleton or not.
                if assets.skin(m.mesh.id).is_some() {
                    add(
                        out,
                        assets,
                        e,
                        placed(t),
                        m,
                        Some(s),
                        w,
                        (r, emissive),
                        (material, parts),
                    );
                }
            });
        // Meshes that change shape but don't bend: one identity matrix.
        // Most scenes have none, and then the models aren't looked through.
        let unskinned_morphs = (assets.morphs.iter().enumerate())
            .any(|(i, m)| m.is_some() && assets.skins.get(i).is_none_or(Option::is_none));
        crate::profile_scope!("render/collect/skins/morphs");
        if unskinned_morphs {
            world
                .query::<(
                    Entity,
                    &Transform3D,
                    &Model,
                    Option<&MorphWeights>,
                    Option<&super::ReceivesDecals>,
                    (Option<&super::ModelEmissive>, Option<&super::ModelFade>),
                    Option<&ModelMaterial>,
                    Option<&ModelMaterials>,
                )>()
                .filter::<(Without<SkinOf>, Without<Hidden>)>()
                .for_each(|(e, t, m, w, r, emissive, material, parts)| {
                    if assets.skin(m.mesh.id).is_none() && assets.morph(m.mesh.id).is_some() {
                        add(out, assets, e, placed(t), m, None, w, (r, emissive), (material, parts));
                    }
                });
        }
        // Level-of-detail groups posed by their own skeleton: a draw for
        // every skinned renderer of every level. Which level a view shows
        // is picked with the rest of the group, per camera, in `Frame3D`.
        let lod_groups = &mut self.lod_groups;
        world
            .query::<(
                Entity,
                &Transform3D,
                &LodGroup,
                &Skeleton,
                Option<&MorphWeights>,
                Option<&super::ReceivesDecals>,
                (Option<&super::ModelEmissive>, Option<&super::ModelFade>),
                Option<&ModelMaterial>,
                Option<&ModelMaterials>,
            )>()
            .filter::<Without<Hidden>>()
            .for_each(|(e, t, g, s, w, r, emissive, material, parts)| {
                let first = out.draws.len() as u32;
                let mut ordinal = 0;
                for level in &g.levels {
                    let casters = match &level.shadow {
                        LodShadow::Casters(casters) => &casters[..],
                        LodShadow::Same => &[],
                    };
                    // The group's override applies to what it draws, not
                    // to separate shadow casters (as for unskinned levels).
                    let drawn = level.renderers.iter().map(|r| (r, (material, parts)));
                    for (renderer, overrides) in drawn.chain(casters.iter().map(|r| (r, (None, None)))) {
                        if assets.skin(renderer.mesh.id).is_some() {
                            let model = Model {
                                mesh: renderer.mesh,
                                color: renderer.color,
                            };
                            let matrix = t.matrix() * renderer.offset.matrix();
                            let scale = t.scale.abs().max_element() * renderer.offset.scale.abs().max_element();
                            let before = out.draws.len();
                            add(
                                out,
                                assets,
                                e,
                                (matrix, scale),
                                &model,
                                Some(s),
                                w,
                                (r, emissive),
                                overrides,
                            );
                            if let Some(d) = out.draws.get_mut(before) {
                                d.lod = ordinal;
                            }
                        }
                        ordinal += 1;
                    }
                }
                let count = out.draws.len() as u32 - first;
                if count > 0 {
                    lod_groups.push((e, first, count));
                }
            });
        lod_groups.sort_unstable_by_key(|&(e, _, _)| e.to_bits());
        self.shared.clear();
        world
            .query::<(Entity, &Model, &SkinOf)>()
            .filter::<Without<Hidden>>()
            .for_each(|(e, m, of)| self.shared.push((*m, of.0, e)));
        for (m, of, e) in &self.shared {
            // Drawn where the skeleton's entity is, and only while it is.
            if world.has::<Hidden>(*of) || world.has::<Disabled>(*of) {
                continue;
            }
            if let (Some(t), Some(s)) = (world.get::<Transform3D>(*of), world.get::<Skeleton>(*of)) {
                add(
                    out,
                    assets,
                    *e,
                    placed(t),
                    m,
                    Some(s),
                    world.get::<MorphWeights>(*e),
                    (
                        world.get::<super::ReceivesDecals>(*e),
                        (world.get::<super::ModelEmissive>(*e), world.get::<super::ModelFade>(*e)),
                    ),
                    (world.get::<ModelMaterial>(*e), world.get::<ModelMaterials>(*e)),
                );
            }
        }
        self.remember();
    }

    /// Works out the joints of every skeleton that somebody can see (all
    /// cores), and returns how many are left as they are: their draws are
    /// empty this frame.
    fn pose_seen<F: ponko_ecs::QueryFilter>(&self, world: &mut World, assets: &Assets3D) -> usize {
        let (viewers, worn) = (&self.viewers, &self.worn);
        let left = std::sync::atomic::AtomicUsize::new(0);
        world
            .query::<(
                Entity,
                &mut Skeleton,
                Option<&Transform3D>,
                Option<&Model>,
                Option<&LodGroup>,
                Option<&MorphWeights>,
            )>()
            .filter::<F>()
            .par_for_each(|(e, s, t, model, group, weights)| {
                if s.pose.is_pending() && viewers.on {
                    let parts = &worn[worn.partition_point(|w| w.0.to_bits() < e.to_bits())..];
                    let parts = parts.iter().take_while(|w| w.0 == e).map(|w| (w.1, w.2));
                    let own = model.map(|m| (m.mesh.id, morph_reach(assets, m.mesh.id, weights)));
                    let levels = group.into_iter().flat_map(|g| &g.levels).flat_map(|l| {
                        let casters = match &l.shadow {
                            LodShadow::Casters(casters) => &casters[..],
                            LodShadow::Same => &[],
                        };
                        l.renderers.iter().chain(casters)
                    });
                    let seen = |at: Mat4, scale: f32, (mesh, morphed): (u32, f32), s: &mut Skeleton| {
                        let slot = (mesh & super::SLOT_MASK) as usize;
                        let Some(skin) = assets.skins.get(slot).and_then(Option::as_ref) else {
                            return false; // not posed by it
                        };
                        let Some((far, stretch)) = s.pose.reach(skin) else {
                            return true;
                        };
                        viewers.see(at.w_axis.truncate(), (far + stretch * morphed) * scale)
                    };
                    let shown = t.is_some_and(|t| {
                        let (at, scale) = placed(t);
                        own.into_iter().chain(parts).any(|mesh| seen(at, scale, mesh, s))
                            || levels.into_iter().any(|r| {
                                let scale = scale * r.offset.scale.abs().max_element();
                                let mesh = (r.mesh.id, morph_reach(assets, r.mesh.id, weights));
                                seen(at * r.offset.matrix(), scale, mesh, s)
                            })
                    });
                    if !shown {
                        left.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                }
                s.update();
            });
        left.into_inner()
    }

    /// Moves what is attached to joints: first what hangs from a skeleton that
    /// is attached to nothing, then what hangs from those, and so on, so a
    /// whole chain is in this frame's place. Children of what moved
    /// ([`Attached3D`]) go with it, also where a chain goes on from one.
    fn attach(&mut self, world: &mut World) {
        self.attached.clear();
        world
            .query::<(Entity, &AttachToJoint)>()
            .for_each(|(e, a)| self.attached.push((0, e, *a)));
        // No chain without a loop has more links than this.
        let most = self.attached.len() + world.len();
        let mut looped = None;
        self.attached.retain_mut(|(depth, e, a)| {
            let (mut up, mut links) = (a.skeleton, 0);
            loop {
                up = if let Some(next) = world.get::<AttachToJoint>(up) {
                    *depth += 1;
                    next.skeleton
                } else if let Some(next) = world.get::<Attached3D>(up) {
                    next.to
                } else {
                    return true;
                };
                links += 1;
                if links > most {
                    looped = Some(*e);
                    return false;
                }
            }
        });
        if let Some(e) = looped
            && !std::mem::replace(&mut self.warned_loop, true)
        {
            eprintln!(
                "ponko: entity {e:?} is attached to a joint of something that is attached to it in turn \
                 (AttachToJoint): what hangs in such a loop stays where it is"
            );
        }
        if self.attached.iter().any(|(depth, ..)| *depth > 0) {
            self.attached.sort_unstable_by_key(|(depth, ..)| *depth);
        }
        for (_, e, a) in &self.attached {
            let (Some(s), Some(t)) = (world.get::<Skeleton>(a.skeleton), world.get::<Transform3D>(a.skeleton)) else {
                continue;
            };
            let Some(joint) = s.drawn_matrix(a.joint) else {
                continue;
            };
            // On a hidden joint, or a model hidden so itself: no size (and a
            // light no light) until it shows again.
            let hidden = joint == Mat4::ZERO || t.scale == Vec3::ZERO;
            let at = t.matrix() * a.holder(s, joint) * a.offset.matrix();
            let Some(mine) = world.get_mut::<Transform3D>(*e) else {
                continue;
            };
            if hidden {
                mine.scale = Vec3::ZERO;
            } else {
                let (scale, rotation, position) = at.to_scale_rotation_translation();
                *mine = Transform3D {
                    rotation,
                    position,
                    scale,
                };
            }
            crate::hierarchy::carry_children(world, *e, &mut self.carried);
        }
    }

    /// Matches this frame's draws with the last frame's poses (with
    /// `motion` on), and keeps this frame's for the next.
    fn remember(&mut self) {
        let history = &mut self.history;
        self.previous.clear();
        self.previous_weights.clear();
        if !self.motion {
            history.clear();
            return;
        }
        self.previous.extend_from_slice(&self.matrices);
        self.previous_weights.extend_from_slice(&self.weights);
        let n = self.draws.len();
        for i in 0..n {
            let end = self.draws.get(i + 1).map_or(self.matrices.len(), |d| d.first as usize);
            let d = &mut self.draws[i];
            let (first, wf, wc) = (d.first as usize, d.morph_first as usize, d.morph_count as usize);
            let Some(&last) = history.by_key.get(&(d.entity, d.lod)) else {
                continue;
            };
            if last.mesh != d.mesh || last.count as usize != end - first || last.morph_count as usize != wc {
                continue;
            }
            let matrices = &history.matrices[last.first as usize..][..end - first];
            let weights = &history.weights[last.morph_first as usize..][..wc];
            d.posed_motion = matrices != &self.matrices[first..end] || weights != &self.weights[wf..wf + wc];
            self.previous[first..end].copy_from_slice(matrices);
            self.previous_weights[wf..wf + wc].copy_from_slice(weights);
        }
        history.clear();
        history.matrices.extend_from_slice(&self.matrices);
        history.weights.extend_from_slice(&self.weights);
        for (i, d) in self.draws.iter().enumerate() {
            let end = self.draws.get(i + 1).map_or(self.matrices.len(), |d| d.first as usize);
            history.by_key.insert(
                (d.entity, d.lod),
                LastPose {
                    mesh: d.mesh,
                    first: d.first,
                    count: end as u32 - d.first,
                    morph_first: d.morph_first,
                    morph_count: d.morph_count,
                },
            );
        }
    }

    /// Whether any level-of-detail group has posed draws this frame.
    pub(crate) fn any_lod_draws(&self) -> bool {
        !self.lod_groups.is_empty()
    }

    /// The draws of `entity`'s [`LodGroup`] (empty when it has no skeleton
    /// or no skinned renderer), and the first one's index in `draws`.
    pub(crate) fn lod_draws(&self, entity: Entity) -> (u32, &[SkinDraw]) {
        match self
            .lod_groups
            .binary_search_by_key(&entity.to_bits(), |&(e, _, _)| e.to_bits())
        {
            Ok(i) => {
                let (_, first, count) = self.lod_groups[i];
                (first, &self.draws[first as usize..(first + count) as usize])
            }
            Err(_) => (0, &[]),
        }
    }
}

/// What tells a posed draw apart from frame to frame: its entity (bits)
/// and its place among a level-of-detail group's renderers ([`NOT_LOD`]
/// for a model). Every level of a group is posed every frame, so a level
/// that comes into view has the last frame's pose of the same skeleton.
type PoseKey = (u64, u32);

/// Where a draw's pose was in the last frame's lists.
#[derive(Clone, Copy)]
struct LastPose {
    mesh: u32,
    first: u32,
    count: u32,
    morph_first: u32,
    morph_count: u32,
}

/// The last frame's skin matrices and morph weights, and where each draw's
/// are (kept between frames: no allocation once warm).
#[derive(Default)]
struct PoseHistory {
    by_key: std::collections::HashMap<PoseKey, LastPose, std::hash::BuildHasherDefault<super::motion::IdHasher>>,
    matrices: Vec<Mat4>,
    weights: Vec<f32>,
}

impl PoseHistory {
    fn clear(&mut self) {
        self.by_key.clear();
        self.matrices.clear();
        self.weights.clear();
    }
}

/// How far `mesh`'s morph targets can move its corners with these weights;
/// infinite for in-between shapes, which say so only once expanded.
fn morph_reach(assets: &Assets3D, mesh: u32, weights: Option<&MorphWeights>) -> f32 {
    assets.morph(mesh).map_or(0.0, |m| {
        if !m.frames.is_empty() {
            return f32::INFINITY;
        }
        let weights = weights.map_or(&m.defaults[..], |w| &w.0[..]);
        m.reach * weights.iter().fold(0.0f32, |a, v| a.max(v.abs()))
    })
}

/// A model's matrix and largest scale, from its transform.
fn placed(t: &Transform3D) -> (Mat4, f32) {
    (t.matrix(), t.scale.abs().max_element())
}

/// Where [`add`] puts a model.
struct Out<'a> {
    draws: &'a mut Vec<SkinDraw>,
    matrices: &'a mut Vec<Mat4>,
    weights: &'a mut Vec<f32>,
    part_materials: &'a mut Vec<(u32, u32)>,
    links: &'a mut JointLinks,
}

/// Adds model `m`, posed by `s` if its mesh is skinned, shaped by `w` if
/// it has morph targets, when its mesh is live.
#[allow(clippy::too_many_arguments)]
fn add(
    out: &mut Out,
    assets: &Assets3D,
    entity: Entity,
    (matrix, scale): (Mat4, f32),
    m: &Model,
    s: Option<&Skeleton>,
    w: Option<&MorphWeights>,
    (receives, (emissive, fade)): (
        Option<&super::ReceivesDecals>,
        (Option<&super::ModelEmissive>, Option<&super::ModelFade>),
    ),
    (material, parts): (Option<&ModelMaterial>, Option<&ModelMaterials>),
) {
    let Some(mesh_bounds) = assets.live_bounds(m.mesh.id) else {
        return;
    };
    let first = out.matrices.len() as u32;
    // Nobody sees it: it keeps its number among the draws, and no more.
    let unseen = s.is_some_and(|s| s.pose.is_pending());
    let morph = assets.morph(m.mesh.id).filter(|_| !unseen);
    // How far the shape can move corners this frame.
    let (morph_first, morph_count, reach) = match morph {
        Some(morph) => {
            let at = out.weights.len();
            let own = w.map_or(&morph.defaults[..], |w| &w.0[..]);
            let n = morph.names.len();
            out.weights
                .extend((0..n).map(|k| own.get(k).copied().filter(|v| v.is_finite()).unwrap_or(0.0)));
            expand_frames(&morph.frames, &mut out.weights[at..]);
            let most = out.weights[at..].iter().fold(0.0f32, |a, v| a.max(v.abs()));
            (at as u32, n as u32, morph.reach * most)
        }
        None => (0, 0, 0.0),
    };
    let mut matrix = matrix;
    let bounds = match (assets.skin(m.mesh.id), s) {
        (Some(_), Some(_)) if unseen => (Vec3::ZERO, -1.0),
        (Some(skin), Some(s)) => {
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            let mut spheres = 0;
            // Slots whose skin matrix mirrors, less those whose doesn't.
            let mut mirrors = 0;
            let joints = s.matrices();
            // By index on the skeleton it was made with, else by name.
            let links = (!s.shares_joints(&skin.joints)).then(|| out.links.between(&skin.joints, s.shared_joints()));
            for slot in 0..skin.slots.len() {
                let own = usize::from(skin.slots[slot]);
                let joint = links.map_or(Some(own), |links| links[own]);
                let skin_matrix = match joint.and_then(|j| joints.get(j)) {
                    Some(joint) => *joint * skin.inverse_binds[slot],
                    None => Mat4::IDENTITY, // no such joint: as modelled
                };
                out.matrices.push(skin_matrix);
                mirrors += match skin_matrix.determinant() {
                    d if d < 0.0 => 1,
                    d if d > 0.0 => -1,
                    _ => 0, // a hidden joint
                };
                let (center, radius) = skin.bounds[slot];
                if radius >= 0.0 {
                    let c = skin_matrix.transform_point3(center);
                    let r = (radius + reach) * max_scale(skin_matrix);
                    lo = lo.min(c - r);
                    hi = hi.max(c + r);
                    spheres += 1;
                }
            }
            // A skeleton that mirrors the mesh (a mirrored armature) turns its
            // triangles around, which only the model matrix tells the
            // renderer (`Instance3D::mirrored`): the mirroring moves there.
            // The two still multiply to the same.
            if mirrors > 0 {
                let flip = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
                matrix *= flip;
                for m in &mut out.matrices[first as usize..] {
                    *m = flip * *m;
                }
                (lo.x, hi.x) = (-hi.x, -lo.x);
            }
            if spheres == 0 {
                (Vec3::ZERO, -1.0)
            } else {
                ((lo + hi) / 2.0, (hi - lo).length() / 2.0)
            }
        }
        (None, _) if morph.is_some() => {
            out.matrices.push(Mat4::IDENTITY);
            (mesh_bounds.0, mesh_bounds.1 + reach)
        }
        _ => return,
    };
    let mut model = matrix.to_cols_array_2d();
    model[0][3] = super::projected::receiver_mask(receives);
    model[3][3] = emissive.map_or(1.0, super::ModelEmissive::strength);
    model[1][3] = fade.map_or(0.0, super::ModelFade::dither);
    out.draws.push(SkinDraw {
        mesh: m.mesh.slot(),
        instance: Instance3D {
            model,
            color: linear(m.color),
        },
        entity: entity.to_bits(),
        matrix,
        scale,
        bounds,
        first,
        morph_first,
        morph_count,
        material: material.map_or(u32::MAX, |m| m.0.id),
        parts: parts.map_or((0, 0), |p| {
            p.numbered(assets.part_keys(m.mesh.slot()), out.part_materials)
        }),
        lod: NOT_LOD,
        posed_motion: false,
    });
}

/// The longest of a matrix's three axes.
pub(super) fn max_scale(m: Mat4) -> f32 {
    m.x_axis
        .truncate()
        .length()
        .max(m.y_axis.truncate().length())
        .max(m.z_axis.truncate().length())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, vec3};

    fn arm() -> Skeleton {
        Skeleton::new(vec![
            SkeletonJoint::new("root", None),
            SkeletonJoint::new("tip", 0).with_rest(Transform3D::at(vec3(0.0, 1.0, 0.0))),
        ])
    }

    /// A frame of one posed model (`entity`, `mesh`) with these skin
    /// matrices and morph weights, matched with the last frame's poses.
    fn posed(frame: &mut SkinFrame, entity: u64, mesh: u32, matrices: &[Mat4], weights: &[f32]) -> SkinDraw {
        frame.draws.clear();
        frame.draws.push(SkinDraw {
            mesh,
            instance: Instance3D {
                model: Mat4::IDENTITY.to_cols_array_2d(),
                color: [1.0; 4],
            },
            entity,
            matrix: Mat4::IDENTITY,
            scale: 1.0,
            bounds: (Vec3::ZERO, 1.0),
            first: 0,
            morph_first: 0,
            morph_count: weights.len() as u32,
            material: u32::MAX,
            parts: (0, 0),
            lod: NOT_LOD,
            posed_motion: false,
        });
        frame.matrices = matrices.to_vec();
        frame.weights = weights.to_vec();
        frame.remember();
        frame.draws[0]
    }

    #[test]
    fn the_last_frames_pose_is_kept_per_model_while_motion_is_on() {
        let (a, b, c) = (
            Mat4::IDENTITY,
            Mat4::from_rotation_z(0.3),
            Mat4::from_translation(vec3(0.0, 1.0, 0.0)),
        );
        let mut frame = SkinFrame {
            motion: true,
            ..Default::default()
        };
        // The first frame has no past: its own pose, no motion.
        assert!(!posed(&mut frame, 7, 0, &[a, b], &[0.5]).posed_motion);
        assert_eq!(
            (&frame.previous[..], &frame.previous_weights[..]),
            (&[a, b][..], &[0.5][..])
        );
        // A joint turned: the last pose is the one before.
        assert!(posed(&mut frame, 7, 0, &[a, c], &[0.5]).posed_motion);
        assert_eq!(frame.previous, [a, b]);
        // Only a morph weight changed: motion too.
        assert!(posed(&mut frame, 7, 0, &[a, c], &[0.75]).posed_motion);
        assert_eq!(frame.previous_weights, [0.5]);
        // Held: no motion.
        assert!(!posed(&mut frame, 7, 0, &[a, c], &[0.75]).posed_motion);
        // Another mesh, or another entity: no past.
        assert!(!posed(&mut frame, 7, 1, &[a, b], &[0.75]).posed_motion);
        assert_eq!(frame.previous, [a, b]);
        assert!(!posed(&mut frame, 8, 1, &[c, c], &[0.75]).posed_motion);
        // Another number of joints: no past.
        assert!(!posed(&mut frame, 8, 1, &[c, c, c], &[0.75]).posed_motion);
        // Motion off: nothing kept, and the frame it comes back has no past.
        frame.motion = false;
        posed(&mut frame, 8, 1, &[a, a, a], &[0.75]);
        assert!(frame.previous.is_empty() && frame.previous_weights.is_empty());
        frame.motion = true;
        assert!(!posed(&mut frame, 8, 1, &[c, c, c], &[0.75]).posed_motion);
        assert_eq!(frame.previous, [c, c, c]);
    }

    #[test]
    fn a_chain_of_attachments_moves_in_one_frame_whatever_the_spawn_order() {
        let assets = Assets3D::default();
        for backwards in [false, true] {
            let mut world = World::new();
            let mut frame = SkinFrame::default();
            let spawn = |world: &mut World| world.spawn((Transform3D::default(), arm()));
            let (horse, rider, lance) = if backwards {
                let lance = spawn(&mut world);
                let rider = spawn(&mut world);
                (spawn(&mut world), rider, lance)
            } else {
                (spawn(&mut world), spawn(&mut world), spawn(&mut world))
            };
            // Inserted in either order too, so the query meets the lance first.
            let mut links = [(rider, horse), (lance, rider)];
            if backwards {
                links.reverse();
            }
            for (e, on) in links {
                world.insert(e, AttachToJoint::new(on, 1));
            }
            for x in [0.0, 5.0] {
                world.get_mut::<Transform3D>(horse).unwrap().position.x = x;
                frame.collect(&mut world, &assets);
                assert_eq!(world.get::<Transform3D>(lance).unwrap().position, vec3(x, 2.0, 0.0));
            }
            // In a loop: no hang, and nothing moves.
            world.insert(horse, AttachToJoint::new(lance, 1));
            let before = *world.get::<Transform3D>(lance).unwrap();
            frame.collect(&mut world, &assets);
            frame.collect(&mut world, &assets);
            assert_eq!(*world.get::<Transform3D>(lance).unwrap(), before);
            assert!(frame.warned_loop);
        }
    }

    #[test]
    fn what_hangs_from_a_thing_on_a_joint_moves_in_the_same_frame() {
        let assets = Assets3D::default();
        let mut world = World::new();
        let mut frame = SkinFrame::default();
        let body = world.spawn((Transform3D::default(), arm()));
        let helmet = world.spawn((Transform3D::default(), AttachToJoint::new(body, 1)));
        // Hair on the helmet, a bow in the hair, and a bird on the bow's tip.
        let up = Transform3D::at(vec3(0.0, 1.0, 0.0));
        let hair = world.spawn((Transform3D::default(), Attached3D { to: helmet, offset: up }));
        let bow = world.spawn((Transform3D::default(), arm(), Attached3D { to: hair, offset: up }));
        let bird = world.spawn((Transform3D::default(), AttachToJoint::new(bow, 1)));
        crate::hierarchy::update(&mut world, crate::hierarchy::Mode::Tick);
        for x in [0.0, 5.0, 7.0] {
            world.get_mut::<Transform3D>(body).unwrap().position.x = x;
            frame.collect(&mut world, &assets);
            for (e, y) in [(helmet, 1.0), (hair, 2.0), (bow, 3.0), (bird, 4.0)] {
                assert_eq!(world.get::<Transform3D>(e).unwrap().position, vec3(x, y, 0.0));
            }
        }
    }

    #[test]
    fn joints_of_another_skeleton_are_looked_up_once_and_forgotten_with_it() {
        let body: Arc<[SkeletonJoint]> = arm().shared_joints().clone();
        let coat: Arc<[SkeletonJoint]> = [SkeletonJoint::new("tip", None), SkeletonJoint::new("hood", 0)].into();
        let mut links = JointLinks::default();
        assert_eq!(links.between(&coat, &body), [Some(1), None]);
        assert_eq!(links.between(&coat, &body).len(), 2);
        assert_eq!(links.0.len(), 1);
        links.forget_unused();
        assert_eq!(links.0.len(), 1);
        for _ in 0..100 {
            let spawned: Arc<[SkeletonJoint]> = arm().shared_joints().clone();
            links.between(&coat, &spawned);
            drop(spawned);
            links.forget_unused();
        }
        assert_eq!(links.0.len(), 1);
        drop(coat);
        links.forget_unused();
        assert!(links.0.is_empty());
    }

    #[test]
    fn a_hidden_joint_zeroes_its_matrix_and_those_under_it() {
        let mut s = Skeleton::new(vec![
            SkeletonJoint::new("root", None),
            SkeletonJoint::new("arm", 0).with_rest(Transform3D::at(vec3(0.0, 1.0, 0.0))),
            SkeletonJoint::new("hand", 1),
            SkeletonJoint::new("other", 0),
        ]);
        s.update();
        assert!(s.matrices().iter().all(|m| *m != Mat4::ZERO));
        s.set_property(AnimatedProperty::JointVisible(1), glam::Vec4::ZERO);
        assert!(!s.joint_visible(1) && s.joint_visible(2), "the hand itself is shown");
        s.update();
        assert_eq!(s.matrices()[1], Mat4::ZERO);
        assert_eq!(s.matrices()[2], Mat4::ZERO, "under a hidden joint");
        assert_ne!(s.matrices()[0], Mat4::ZERO);
        assert_ne!(s.matrices()[3], Mat4::ZERO);
        // Next frame nothing keys it: shown again.
        s.reset_pose();
        s.update();
        assert!(s.matrices().iter().all(|m| *m != Mat4::ZERO));
    }

    #[test]
    fn a_joint_hidden_at_rest_stays_hidden_until_a_clip_shows_it() {
        let mut s = Skeleton::new(vec![
            SkeletonJoint::new("root", None),
            SkeletonJoint::new("lid", 0).with_visible(false),
        ]);
        s.update();
        assert_eq!(s.matrices()[1], Mat4::ZERO);
        s.set_property(AnimatedProperty::JointVisible(1), glam::Vec4::X);
        assert!(s.joint_visible(1));
        s.update();
        assert_eq!(s.matrices()[1], s.joint_matrix(1));
    }

    #[test]
    fn what_hangs_from_a_hidden_joint_is_scaled_to_nothing_in_place() {
        let mut world = World::new();
        let owner = world.spawn((Transform3D::at(vec3(2.0, 0.0, 0.0)), arm()));
        let lamp = world.spawn((Transform3D::default(), AttachToJoint::new(owner, 1)));
        let shown = world.spawn((Transform3D::default(), AttachToJoint::new(owner, 0)));
        let mut frame = SkinFrame::default();
        frame.collect(&mut world, &Assets3D::default());
        assert_eq!(world.get::<Transform3D>(lamp).unwrap().scale, Vec3::ONE);
        world
            .get_mut::<Skeleton>(owner)
            .unwrap()
            .set_property(AnimatedProperty::JointVisible(1), glam::Vec4::ZERO);
        frame.collect(&mut world, &Assets3D::default());
        let t = *world.get::<Transform3D>(lamp).unwrap();
        assert_eq!(t.scale, Vec3::ZERO);
        assert_eq!(t.position, vec3(2.0, 1.0, 0.0), "it stays where it hangs");
        assert_eq!(world.get::<Transform3D>(shown).unwrap().scale, Vec3::ONE);
    }

    #[test]
    fn update_matches_joint_matrix() {
        let mut s = arm();
        s.pose[0].rotation = Quat::from_rotation_x(0.7);
        s.pose[1].scale = Vec3::splat(2.0);
        s.update();
        for j in 0..2 {
            assert!(s.matrices()[j].abs_diff_eq(s.joint_matrix(j), 1e-6));
        }
    }

    #[test]
    fn weights_are_normalized_and_blended() {
        assert_eq!(normalized([2.0, 2.0, 0.0, 0.0]), [0.5, 0.5, 0.0, 0.0]);
        assert_eq!(normalized([0.0; 4]), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(normalized([f32::NAN, -1.0, 1.0, 0.0]), [0.0, 0.0, 1.0, 0.0]);
        let skin = [Mat4::from_translation(Vec3::X), Mat4::from_translation(Vec3::Y)];
        let m = blend(&skin, [0, 1, 0, 0], [0.5, 0.5, 0.0, 0.0]);
        assert!(m.transform_point3(Vec3::ZERO).abs_diff_eq(vec3(0.5, 0.5, 0.0), 1e-6));
    }

    #[test]
    fn slot_bounds_hold_the_corners_each_joint_moves() {
        let data = MeshData {
            positions: vec![Vec3::ZERO, vec3(0.0, 2.0, 0.0), vec3(0.0, 4.0, 0.0)],
            indices: vec![0, 1, 2],
            joints: vec![[0, 0, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0]],
            weights: vec![[1.0, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]],
            ..Default::default()
        };
        let s = arm();
        let skin = MeshSkin::new(s.shared_joints().clone(), vec![0, 1, 1], vec![Mat4::IDENTITY; 3], &data);
        assert_eq!(skin.bounds[0], (vec3(0.0, 1.0, 0.0), 1.0));
        assert_eq!(skin.bounds[1], (vec3(0.0, 3.0, 0.0), 1.0));
        assert!(skin.bounds[2].1 < 0.0, "a slot nothing is weighted to");
    }

    /// An assets table with mesh 0: a two-corner "stick" skinned to `arm`
    /// (one corner on each joint).
    fn stick(s: &Skeleton) -> Assets3D {
        let data = MeshData {
            positions: vec![Vec3::ZERO, vec3(0.0, 1.0, 0.0), Vec3::ZERO],
            indices: vec![0, 1, 2],
            joints: vec![[0, 0, 0, 0], [1, 0, 0, 0], [0, 0, 0, 0]],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            ..Default::default()
        };
        let inverse = (0..2).map(|j| s.joint_matrix(j).inverse()).collect();
        let skin = MeshSkin::new(s.shared_joints().clone(), vec![0, 1], inverse, &data);
        Assets3D {
            bounds: vec![data.bounds()],
            skins: vec![Some(Arc::new(skin))],
            ..Default::default()
        }
    }

    #[test]
    fn skinned_models_are_posed_bound_by_name_and_carry_attachments() {
        let mut world = World::new();
        let mut s = arm();
        let assets = stick(&s);
        s.pose[0].rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let mesh = super::super::Mesh { id: 0 };
        let at = Transform3D::at(vec3(10.0, 0.0, 0.0));
        let body = world.spawn((at, Model::new(mesh), s));
        // The same joint names, made separately: bound by name.
        let mut other = arm();
        other.pose[1].position.y = 3.0;
        let other = world.spawn((Transform3D::default(), other));
        world.spawn((Model::new(mesh), SkinOf(other)));
        let cup = world.spawn((
            Transform3D::default(),
            AttachToJoint::new(body, 1).with_offset(Transform3D::at(vec3(0.0, 0.5, 0.0))),
        ));
        let mut frame = SkinFrame::default();
        frame.collect(&mut world, &assets);
        assert_eq!(frame.draws.len(), 2);
        assert_eq!(frame.matrices.len(), 4, "two slots each");
        // The tip corner, bent 90 degrees: from (0, 1) to (-1, 0).
        let tip = frame.matrices[1].transform_point3(vec3(0.0, 1.0, 0.0));
        assert!(tip.abs_diff_eq(vec3(-1.0, 0.0, 0.0), 1e-5), "{tip}");
        let (center, radius) = frame.draws[0].bounds;
        assert!(center.distance(tip) <= radius + 1e-5 && center.length() <= radius + 1e-5);
        assert_eq!(frame.draws[0].matrix, at.matrix());
        // The other skeleton stretched its tip to y = 3.
        let far = frame.matrices[3].transform_point3(vec3(0.0, 1.0, 0.0));
        assert!(far.abs_diff_eq(vec3(0.0, 3.0, 0.0), 1e-5));
        // The cup: on the bent tip, then half a unit along the tip's up (now -x).
        let cup_at = world.get::<Transform3D>(cup).unwrap().position;
        assert!(cup_at.abs_diff_eq(vec3(8.5, 0.0, 0.0), 1e-5), "{cup_at}");
    }

    #[test]
    fn what_a_hand_holds_keeps_its_size_on_a_skeleton_in_centimetres() {
        let scaled = |by: f32| Transform3D {
            scale: Vec3::splat(by),
            ..Default::default()
        };
        let mut world = World::new();
        // A model in centimetres: a hand 100 units up, a root that scales by
        // 0.01, and one that also has a joint scaled back up by 100 below it.
        for (root, hand, up) in [
            (0.01, 1.0, 100.0),
            (100.0, 1.0, 0.01),
            (1.0, 1.0, 1.0),
            (1.0, 100.0, 1.0),
        ] {
            let mut s = Skeleton::new(vec![
                SkeletonJoint::new("root", None).with_rest(scaled(root)),
                SkeletonJoint::new("hand", 0).with_rest(Transform3D {
                    position: vec3(0.0, up, 0.0),
                    ..scaled(hand)
                }),
            ]);
            s.pose[1].scale *= 2.0;
            let person = world.spawn((scaled(3.0), s));
            let cup = AttachToJoint::new(person, 1).with_offset(Transform3D {
                position: vec3(0.0, 0.05, 0.0),
                ..scaled(0.1)
            });
            let held = world.spawn((Transform3D::default(), cup));
            let stretched = world.spawn((Transform3D::default(), cup.with_joint_stretch(true)));
            SkinFrame::default().collect(&mut world, &Assets3D::default());
            let held = *world.get::<Transform3D>(held).unwrap();
            assert!(held.position.abs_diff_eq(vec3(0.0, 3.15, 0.0), 1e-4), "{held:?}");
            assert!(held.scale.abs_diff_eq(Vec3::splat(0.3), 1e-4), "{held:?}");
            let stretched = *world.get::<Transform3D>(stretched).unwrap();
            assert!(
                stretched.position.abs_diff_eq(vec3(0.0, 3.3, 0.0), 1e-4),
                "{stretched:?}"
            );
            assert!(stretched.scale.abs_diff_eq(Vec3::splat(0.6), 1e-4), "{stretched:?}");
        }
    }

    #[test]
    fn skinning_scratch_follows_a_same_id_world_load() {
        use crate::reflect::WorldReflect;
        let mut world = World::new();
        world.reflect::<Transform3D>();
        let mut bent = arm();
        let assets = stick(&bent);
        bent.pose[0].rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let mesh = super::super::Mesh { id: 0 };
        let body = world.spawn((Transform3D::default(), Model::new(mesh), bent));
        let cup = world.spawn((Transform3D::default(), AttachToJoint::new(body, 1)));
        let mut frame = SkinFrame::default();
        frame.collect(&mut world, &assets);
        assert_eq!(frame.draws.len(), 1);
        // The next scene: the same ids, the body moved, skeletons and joint
        // attachments not saved (they aren't reflected).
        world.get_mut::<Transform3D>(body).unwrap().position = vec3(5.0, 0.0, 0.0);
        let next = world.save().unwrap();
        world.load(&next).unwrap();
        frame.collect(&mut world, &assets);
        assert!(
            frame.draws.is_empty() && frame.matrices.is_empty(),
            "nothing of the old pose is drawn"
        );
        // The game adds an unbent skeleton to the same id.
        world.insert(body, Model::new(mesh));
        world.insert(body, arm());
        world.insert(cup, AttachToJoint::new(body, 1));
        frame.collect(&mut world, &assets);
        assert_eq!(frame.draws.len(), 1);
        assert_eq!(frame.draws[0].matrix, Transform3D::at(vec3(5.0, 0.0, 0.0)).matrix());
        let tip = frame.matrices[1].transform_point3(vec3(0.0, 1.0, 0.0));
        assert!(
            tip.abs_diff_eq(vec3(0.0, 1.0, 0.0), 1e-5),
            "the new pose, not the old one: {tip}"
        );
        let cup_at = world.get::<Transform3D>(cup).unwrap().position;
        assert!(
            cup_at.abs_diff_eq(vec3(5.0, 1.0, 0.0), 1e-5),
            "on the new skeleton's tip: {cup_at}"
        );
    }

    #[test]
    fn posed_models_are_not_also_drawn_as_they_were_modelled() {
        let mut world = World::new();
        let s = arm();
        let assets = stick(&s);
        let mesh = super::super::Mesh { id: 0 };
        world.spawn((Transform3D::default(), Model::new(mesh), s));
        // A skinned mesh without a skeleton draws as modelled.
        world.spawn((Transform3D::default(), Model::new(mesh)));
        let mut skins = SkinFrame::default();
        skins.collect(&mut world, &assets);
        let mut frame = super::super::Frame3D::default();
        let mut camera = super::super::Camera3D::new(glam::Vec2::new(100.0, 100.0));
        camera.position = vec3(0.0, 0.5, 5.0);
        camera.look_at(vec3(0.0, 0.5, 0.0));
        let lighting = super::super::Lighting {
            shadows: false,
            ..Default::default()
        };
        frame.collect(&mut world, &assets, &skins, &camera, &lighting);
        assert_eq!(
            frame.runs,
            [(0, 0, 1), (1, 1, 1)],
            "mesh 0 once, skinned model 0 as mesh 1"
        );
    }

    /// An assets table with mesh 0: an unskinned triangle with one morph
    /// target that lifts its first corner by 2, shown at 0.25 by default.
    fn lifting_triangle() -> Assets3D {
        let mut data = MeshData {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            indices: vec![0, 1, 2],
            ..Default::default()
        };
        data.morph_targets.push(crate::anim::MorphTarget::new(
            "lift",
            vec![vec3(0.0, 0.0, 2.0), Vec3::ZERO, Vec3::ZERO],
        ));
        Assets3D {
            bounds: vec![data.bounds()],
            morphs: vec![MeshMorph::new(&data, vec![0.25]).map(Arc::new)],
            ..Default::default()
        }
    }

    #[test]
    fn morph_reach_is_the_farthest_a_corner_moves() {
        assert_eq!(lifting_triangle().morph(0).unwrap().reach, 2.0);
        assert!(MeshMorph::new(&MeshData::cube(1.0), Vec::new()).is_none());
    }

    #[test]
    fn morphing_models_take_their_weights_or_their_meshes_defaults() {
        let mut world = World::new();
        let assets = lifting_triangle();
        let mesh = super::super::Mesh { id: 0 };
        world.spawn((Transform3D::default(), Model::new(mesh)));
        world.spawn((Transform3D::default(), Model::new(mesh), MorphWeights(vec![1.0, 7.0])));
        world.spawn((Transform3D::default(), Model::new(mesh), MorphWeights(vec![f32::NAN])));
        let mut frame = SkinFrame::default();
        frame.collect(&mut world, &assets);
        assert_eq!(frame.draws.len(), 3);
        assert_eq!(frame.matrices, [Mat4::IDENTITY; 3], "one still matrix each");
        // One weight per target: extra weights are dropped, bad ones are 0.
        assert_eq!(frame.weights, [0.25, 1.0, 0.0]);
        for (k, d) in frame.draws.iter().enumerate() {
            assert_eq!((d.first, d.morph_first, d.morph_count), (k as u32, k as u32, 1));
        }
        // Bounds grow by how far this model's weights can move a corner.
        let (rest_center, rest_radius) = assets.live_bounds(0).unwrap();
        let radius = |k: usize| {
            let (c, r) = frame.draws[k].bounds;
            assert!(c.abs_diff_eq(rest_center, 1e-6));
            r
        };
        let lifted = Vec3::Z * 2.0;
        assert!(
            rest_center.distance(lifted) <= radius(1) + 1e-5,
            "fully lifted corner inside"
        );
        assert!((radius(0) - (rest_radius + 0.5)).abs() < 1e-6);
        assert!((radius(1) - (rest_radius + 2.0)).abs() < 1e-6);
        assert!((radius(2) - rest_radius).abs() < 1e-6, "no weight, no growth");
    }

    #[test]
    fn a_freed_morphing_mesh_draws_nothing() {
        let mut world = World::new();
        let mut assets = lifting_triangle();
        assets.bounds[0] = (Vec3::ZERO, -1.0);
        world.spawn((Transform3D::default(), Model::new(super::super::Mesh { id: 0 })));
        let mut frame = SkinFrame::default();
        frame.collect(&mut world, &assets);
        assert!(frame.draws.is_empty() && frame.weights.is_empty());
    }

    #[test]
    #[should_panic(expected = "doesn't come before it")]
    fn parents_come_first() {
        let _ = Skeleton::new(vec![SkeletonJoint::new("loop", 0)]);
    }
}

/// Sparse affine pose: value + (1 - coverage) * current entity weight.
/// Morph weights by name, and the clips' other values
/// ([`AnimatedProperty`]), blended the same way.
#[derive(Debug, Clone, Default)]
pub(crate) struct MorphPose(Vec<(Arc<str>, f32, f32)>, Vec<(AnimatedProperty, glam::Vec4, f32)>);
impl MorphPose {
    pub const fn new() -> Self {
        Self(Vec::new(), Vec::new())
    }
    pub fn clear(&mut self) {
        self.0.clear();
        self.1.clear();
    }
    /// Blends `target` towards `value`, a clip's sample or a game's own.
    pub fn set_property(&mut self, target: AnimatedProperty, value: glam::Vec4, weight: f32) {
        if let Some((_, v, c)) = self.1.iter_mut().find(|(t, ..)| *t == target) {
            *v += (value - *v) * weight;
            *c += (1. - *c) * weight;
        } else {
            self.1.push((target, value * weight, weight));
        }
    }
    /// `target`'s weighted sum and coverage, when a clip keyed it.
    pub fn property(&self, target: AnimatedProperty) -> Option<(glam::Vec4, f32)> {
        self.properties().find(|(t, ..)| *t == target).map(|(_, v, c)| (v, c))
    }
    /// Every property keyed this frame, with its weighted sum and coverage.
    pub fn properties(&self) -> impl Iterator<Item = (AnimatedProperty, glam::Vec4, f32)> + '_ {
        self.1.iter().filter(|(_, _, c)| *c > 0.).copied()
    }
    /// Whether a joint's visibility is keyed.
    pub fn keys_visibility(&self) -> bool {
        (self.1.iter()).any(|(t, ..)| matches!(t, AnimatedProperty::JointVisible(_)))
    }
    /// Whether a material's value is keyed.
    pub fn keys_materials(&self) -> bool {
        (self.1.iter()).any(|(t, ..)| matches!(t, AnimatedProperty::Material(..)))
    }
    pub fn set(&mut self, name: &Arc<str>, value: f32, weight: f32) {
        if let Some((_, v, c)) = self.0.iter_mut().find(|(n, ..)| n == name) {
            *v += (value - *v) * weight;
            *c += (1. - *c) * weight;
        } else {
            self.0.push((name.clone(), value * weight, weight));
        }
    }
    pub fn mix(&mut self, source: &Self, weight: f32) {
        for (_, v, c) in &mut self.1 {
            *v *= 1. - weight;
            *c *= 1. - weight;
        }
        for &(target, value, coverage) in &source.1 {
            if let Some((_, v, c)) = self.1.iter_mut().find(|(t, ..)| *t == target) {
                *v += value * weight;
                *c += coverage * weight;
            } else {
                self.1.push((target, value * weight, coverage * weight));
            }
        }
        for (_, v, c) in &mut self.0 {
            *v *= 1. - weight;
            *c *= 1. - weight;
        }
        for (name, value, coverage) in &source.0 {
            if let Some((_, v, c)) = self.0.iter_mut().find(|(n, ..)| n == name) {
                *v += value * weight;
                *c += coverage * weight;
            } else {
                self.0.push((name.clone(), value * weight, coverage * weight));
            }
        }
    }
    pub fn layer(&mut self, source: &Self, weight: f32, additive: bool) {
        for &(target, value, coverage) in &source.1 {
            if let Some((_, v, c)) = self.1.iter_mut().find(|(t, ..)| *t == target) {
                if additive {
                    *v += value * weight;
                } else {
                    *v = *v * (1. - coverage * weight) + value * weight;
                    *c += (1. - *c) * coverage * weight;
                }
            } else {
                let coverage = if additive { 0. } else { coverage * weight };
                self.1.push((target, value * weight, coverage));
            }
        }
        for (name, value, coverage) in &source.0 {
            if let Some((_, v, c)) = self.0.iter_mut().find(|(n, ..)| n == name) {
                if additive {
                    *v += value * weight;
                } else {
                    *v = *v * (1. - coverage * weight) + value * weight;
                    *c += (1. - *c) * coverage * weight;
                }
            } else {
                let coverage = if additive { 0. } else { coverage * weight };
                self.0.push((name.clone(), value * weight, coverage));
            }
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn write_base(&self, names: &[String], base: &MorphWeights, weights: &mut MorphWeights) {
        for (name, value, coverage) in &self.0 {
            if let Some(i) = names.iter().position(|n| n == &**name) {
                weights.set(i, value + base.get(i) * (1. - coverage));
            }
        }
    }
    pub fn write(&self, names: &[String], weights: &mut MorphWeights) {
        for (name, value, coverage) in &self.0 {
            if let Some(i) = names.iter().position(|n| n == &**name) {
                weights.set(i, value + weights.get(i) * (1. - coverage));
            }
        }
    }
}

/// Expand a channel to at most two active frame targets; extrapolate outside
/// the authored range, including negative weights, using the end segment.
fn expand_frames(frames: &[super::MorphFrame], weights: &mut [f32]) {
    for (i, frame) in frames.iter().enumerate() {
        if frames[..i].iter().any(|f| f.channel == frame.channel) {
            continue;
        }
        let value = weights[frame.channel];
        let first = frames
            .iter()
            .filter(|f| f.channel == frame.channel)
            .min_by(|a, b| a.weight.total_cmp(&b.weight))
            .unwrap();
        let last = frames
            .iter()
            .filter(|f| f.channel == frame.channel)
            .max_by(|a, b| a.weight.total_cmp(&b.weight))
            .unwrap();
        let hi = frames
            .iter()
            .filter(|f| f.channel == frame.channel && f.weight >= value)
            .min_by(|a, b| a.weight.total_cmp(&b.weight))
            .unwrap_or(last);
        let lo = frames
            .iter()
            .filter(|f| f.channel == frame.channel && f.weight < hi.weight)
            .max_by(|a, b| a.weight.total_cmp(&b.weight));
        weights[frame.channel] = 0.;
        for f in frames.iter().filter(|f| f.channel == frame.channel) {
            weights[f.target] = 0.;
        }
        if let Some(lo) = lo.filter(|_| value > first.weight) {
            let t = (value - lo.weight) / (hi.weight - lo.weight);
            weights[lo.target] = 1. - t;
            weights[hi.target] = t;
        } else {
            weights[first.target] = value / first.weight;
        }
    }
}

#[cfg(test)]
mod morph_frame_tests {
    use super::*;
    use crate::anim::MorphFrame;
    #[test]
    fn frames_interpolate_from_zero_and_between_authored_shapes() {
        let frames = [
            MorphFrame {
                channel: 0,
                target: 1,
                weight: 0.5,
            },
            MorphFrame {
                channel: 0,
                target: 0,
                weight: 1.,
            },
        ];
        for (weight, expected) in [
            (0., [0., 0.]),
            (0.25, [0., 0.5]),
            (0.5, [0., 1.]),
            (0.75, [0.5, 0.5]),
            (1., [1., 0.]),
            (1.5, [2., -1.]),
            (-0.5, [0., -1.]),
        ] {
            let mut weights = [weight, 99., 0.3];
            expand_frames(&frames, &mut weights);
            assert_eq!(weights, [expected[0], expected[1], 0.3]);
        }
    }
}
