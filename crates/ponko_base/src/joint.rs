//! What hangs from the joint of a skeleton ([`AttachToJoint`]). The skeletons
//! are the renderer's, and the hierarchy switches what their joints hold.

use crate::transform::Transform3D;
use ponko_ecs::{Component, Entity};

/// Keeps this entity's `d3::Transform` on a joint of
/// another entity's `Skeleton`, moved by `offset` along the joint's axes: a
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
/// `Skeleton::joint_matrix` gives this frame's. Attachments can hang from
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
    /// The entity with the `Skeleton`.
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

    /// Sets [`offset`](Self::offset), where this entity sits on the joint.
    #[must_use]
    pub fn with_offset(mut self, offset: Transform3D) -> Self {
        self.offset = offset;
        self
    }

    /// Sets [`joint_stretch`](Self::joint_stretch): with `true`, an
    /// animation that makes the joint twice as large as at rest makes
    /// this entity and its offset twice as large too.
    #[must_use]
    pub fn with_joint_stretch(mut self, joint_stretch: bool) -> Self {
        self.joint_stretch = joint_stretch;
        self
    }
}
