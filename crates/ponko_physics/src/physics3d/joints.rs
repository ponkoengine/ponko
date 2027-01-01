//! Joints in 3D: components that hold two bodies together. The words are
//! those of the 2D ones (`physics/joints.rs`).
use super::*;
use crate::collision::{HARD, JointDrive, JointMotion, MOTOR_DAMPING, distance_limits};
use ponko_ecs::Component;

/// The six axes in the joint's local frames, translations followed by rotations.
/// ```
/// use ponko::prelude::*;
/// assert_eq!(ponko::d3::JointAxis::AngularX as usize, 3);
/// ```
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: it is a
/// closed set (a body in 3D has three linear and three angular axes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum JointAxis3D {
    /// Translation along X.
    LinearX,
    /// Translation along Y.
    LinearY,
    /// Translation along Z.
    LinearZ,
    /// Twist around X.
    AngularX,
    /// Rotation around Y.
    AngularY,
    /// Rotation around Z.
    AngularZ,
}

/// Holds two bodies together: a door on its hinge, a wheel on its axle, a
/// lamp on a rope, a lift in its shaft. Put it on an entity of its own.
///
/// Say nothing about places and the joint takes them from where things are
/// when it starts to hold, at the next step: with a
/// [`d3::Transform`](crate::d3::Transform) on its entity the bodies are held
/// at that point, without one in the middle of the second body.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d3::{Collider, Joint, RigidBody, Transform};
/// # let mut world = World::new();
/// let post = world.spawn((Transform::default(), Collider::cuboid(vec3(0.1, 2.0, 0.1))));
/// let door = world.spawn((
///     Transform::at(vec3(0.55, 0.0, 0.0)),
///     RigidBody::dynamic(),
///     Collider::cuboid(vec3(1.0, 2.0, 0.05)),
/// ));
/// // Hinged at the door's edge, a quarter turn each way.
/// let hinge = Joint::hinge(post, door).axis(Vec3::Y).limits(-1.57, 1.57);
/// world.spawn((hinge, Transform::at(vec3(0.05, 0.0, 0.0))));
/// ```
///
/// Despawning that entity, taking the component off, or despawning either
/// body ends the joint at the next step. A body can have many joints. Change
/// the component to change the joint (a motor's speed); it wakes both bodies.
#[derive(Clone, Copy, Debug, PartialEq, Component, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Joint3D {
    /// The first body.
    pub body_a: Entity,
    /// The second body, another one than the first.
    pub body_b: Entity,
    /// Where the joint sits on the first body, in its own space (its scale
    /// left out). `None`: worked out when it starts to hold, and written here.
    pub frame_a: Option<Transform3D>,
    /// Where the joint sits on the second body. The joint holds the two
    /// frames together.
    pub frame_b: Option<Transform3D>,
    /// The way of the X axis in the frames: what a hinge turns around, where
    /// a slider slides, what a ball joint twists around.
    pub axis: Vec3,
    /// What it lets the bodies do: movement along X, Y and Z, then turning
    /// around X, Y and Z.
    pub axes: [JointMotion; 6],
    /// Motors and springs, in the same order. A locked axis has none.
    pub drives: [Option<JointDrive>; 6],
    /// How far apart the two frames may be, in any direction: a rod or a
    /// rope. `Free`: the axes above say. `Locked`: as far as when it starts
    /// to hold. The first drive then pulls to that distance.
    pub distance: JointMotion,
    /// Whether the two bodies still collide with each other.
    pub contacts_enabled: bool,
    /// How far a ball joint swings away from its axis, to any side. It takes
    /// the place of the limits and drives of turning around Y and Z.
    #[field(angle, range = 0.0..=std::f32::consts::PI)]
    pub swing_cone: Option<f32>,
}

impl Default for Joint3D {
    /// A hinge between nobody yet.
    fn default() -> Self {
        Self::hinge(Entity::NOBODY, Entity::NOBODY)
    }
}

impl Joint3D {
    /// Holds nothing yet: every axis is free. Say what it holds with
    /// [`motion`](Self::motion).
    #[must_use]
    pub fn generic(body_a: Entity, body_b: Entity) -> Self {
        Self {
            body_a,
            body_b,
            frame_a: None,
            frame_b: None,
            axis: Vec3::X,
            axes: [JointMotion::Free; 6],
            drives: [None; 6],
            distance: JointMotion::Free,
            contacts_enabled: false,
            swing_cone: None,
        }
    }
    /// Glues two bodies together, as they are when it starts to hold.
    #[must_use]
    pub fn fixed(a: Entity, b: Entity) -> Self {
        Self {
            axes: [JointMotion::Locked; 6],
            ..Self::generic(a, b)
        }
    }
    /// Turns around [`axis`](Self::axis): doors, wheels, levers.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d3::Joint;
    /// # let (cart, wheel) = (Entity::from_bits(1), Entity::from_bits(2));
    /// let axle = Joint::hinge(cart, wheel).motor(12.0); // 12 radians a second
    /// # assert!(axle.drives[3].is_some());
    /// ```
    #[must_use]
    pub fn hinge(a: Entity, b: Entity) -> Self {
        Self::fixed(a, b).motion(JointAxis3D::AngularX, JointMotion::Free)
    }
    /// Turns every way around one point: shoulders, chain links.
    /// [`swing_cone`](Self::swing_cone) limits how far it swings,
    /// [`limits`](Self::limits) how far it twists.
    #[must_use]
    pub fn ball(a: Entity, b: Entity) -> Self {
        let mut j = Self::generic(a, b);
        j.axes[..3].fill(JointMotion::Locked);
        j
    }
    /// Slides along [`axis`](Self::axis) without turning: lifts, pistons,
    /// drawers.
    #[must_use]
    pub fn slider(a: Entity, b: Entity) -> Self {
        Self::fixed(a, b).motion(JointAxis3D::LinearX, JointMotion::Free)
    }
    /// Keeps the middles of two bodies as far apart as they are when it
    /// starts to hold, like a rod between them; both turn freely.
    /// [`limits`](Self::limits) sets the distance, and
    /// [`spring`](Self::spring) makes it springy.
    #[must_use]
    pub fn distance(a: Entity, b: Entity) -> Self {
        Self {
            distance: JointMotion::Locked,
            ..Self::generic(a, b)
        }
    }
    /// Keeps the middles of two bodies at most `length` apart, like a rope
    /// between them.
    #[must_use]
    pub fn rope(a: Entity, b: Entity, length: f32) -> Self {
        Self::distance(a, b).limits(0.0, length)
    }
    /// Holds the bodies at these points, each in its own body's space.
    #[must_use]
    pub fn anchors(mut self, on_a: Vec3, on_b: Vec3) -> Self {
        self.frame_a = Some(Transform3D::at(on_a));
        self.frame_b = Some(Transform3D::at(on_b));
        self
    }
    /// What a hinge turns around, where a slider slides, what a ball joint
    /// twists around. X if you don't say.
    #[must_use]
    pub fn axis(mut self, axis: Vec3) -> Self {
        self.axis = axis;
        self
    }
    /// How far it goes, from the pose it starts to hold in: a hinge's angles,
    /// a slider's way, a ball joint's twist, or the least and most distance
    /// of a [`distance`](Self::distance) joint.
    #[must_use]
    pub fn limits(mut self, min: f32, max: f32) -> Self {
        let limits = JointMotion::Limited(min, max);
        if self.distance == JointMotion::Free {
            self.axes[self.main_axis()] = limits;
        } else {
            self.distance = limits;
        }
        self
    }
    /// Turns a hinge (radians a second) or moves a slider (meters a second)
    /// at `speed`, with all the force it takes. 0 is a brake. For a weaker
    /// one, [`drive`](Self::drive) with a [`JointDrive::max_force`].
    #[must_use]
    pub fn motor(mut self, speed: f32) -> Self {
        self.drives[self.main_axis()] = Some(JointDrive::velocity(speed, MOTOR_DAMPING));
        self
    }
    /// Pulls it back to the pose it starts to hold in, or to its distance.
    /// `stiffness` is how hard (100 swings back in about half a second),
    /// `damping` how soon it is quiet (twice the root of the stiffness: at
    /// once, without swinging over).
    #[must_use]
    pub fn spring(mut self, stiffness: f32, damping: f32) -> Self {
        self.drives[self.main_axis()] = Some(JointDrive::spring(0.0, stiffness, damping));
        self
    }
    /// What one axis lets the bodies do.
    #[must_use]
    pub fn motion(mut self, axis: JointAxis3D, motion: JointMotion) -> Self {
        self.axes[axis as usize] = motion;
        self
    }
    /// A motor or spring on one axis.
    #[must_use]
    pub fn drive(mut self, axis: JointAxis3D, drive: JointDrive) -> Self {
        self.drives[axis as usize] = Some(drive);
        self
    }
    /// Limits how far a ball joint swings, to any side; its twist stays as
    /// it is.
    #[must_use]
    pub fn swing_cone(mut self, radians: f32) -> Self {
        self.swing_cone = Some(radians);
        self
    }

    /// Where it holds the two bodies now, in the world: the ends of a rope to
    /// draw. `None` until it holds, and when a body is gone.
    #[must_use]
    pub fn ends(&self, world: &World) -> Option<[Vec3; 2]> {
        let end = |body: Entity, frame: Option<Transform3D>| {
            let (at, frame) = (world.get::<Transform3D>(body)?, frame?);
            Some(at.position + at.rotation * frame.position)
        };
        Some([end(self.body_a, self.frame_a)?, end(self.body_b, self.frame_b)?])
    }

    /// The axis `limits`, `motor` and `spring` mean: the first that isn't
    /// locked.
    fn main_axis(&self) -> usize {
        if self.distance != JointMotion::Free {
            return 0;
        }
        self.axes.iter().position(|m| *m != JointMotion::Locked).unwrap_or(0)
    }

    fn is_settled(&self) -> bool {
        self.frame_a.is_some() && self.frame_b.is_some() && self.distance != JointMotion::Locked
    }

    /// Fills in what it leaves open from where the bodies are, and `at`, the
    /// place of the joint's own entity.
    fn settle(&mut self, a: rp::Pose, b: rp::Pose, at: Option<rp::Pose>) {
        let rope = self.distance != JointMotion::Free;
        let pose = |t: Transform3D| pose_to_rp(t.position, t.rotation);
        let frame = |p: rp::Pose| Transform3D {
            position: from_rp(p.translation),
            rotation: rot_from_rp(p.rotation),
            ..Default::default()
        };
        if rope {
            // From middle to middle.
            self.frame_a.get_or_insert_default();
            self.frame_b.get_or_insert_default();
        }
        let (frame_a, frame_b) = match (self.frame_a, self.frame_b) {
            (Some(on_a), Some(on_b)) => (on_a, on_b),
            (Some(on_a), None) => (on_a, frame(b.inverse() * (a * pose(on_a)))),
            (None, Some(on_b)) => (frame(a.inverse() * (b * pose(on_b))), on_b),
            (None, None) => {
                let at = at.unwrap_or(b);
                (frame(a.inverse() * at), frame(b.inverse() * at))
            }
        };
        self.frame_a = Some(frame_a);
        self.frame_b = Some(frame_b);
        if self.distance == JointMotion::Locked {
            let far = (a * pose(frame_a)).translation - (b * pose(frame_b)).translation;
            self.distance = JointMotion::Limited(far.length(), far.length());
        }
    }

    /// `push`: the bodies of a distance joint are about to be nearer than it
    /// allows.
    fn rapier(&self, push: bool) -> rp::GenericJoint {
        let mut j = rp::GenericJoint::new(rp::JointAxesMask::empty());
        let turn = Quat::from_rotation_arc(Vec3::X, self.axis.normalize_or(Vec3::X));
        let pose = |t: Option<Transform3D>| {
            let t = t.unwrap_or_default();
            pose_to_rp(t.position, t.rotation * turn)
        };
        j.set_local_frame1(pose(self.frame_a));
        j.set_local_frame2(pose(self.frame_b));
        j.set_contacts_enabled(self.contacts_enabled);
        let rope = distance_limits(self.distance);
        let axes = [
            rp::JointAxis::LinX,
            rp::JointAxis::LinY,
            rp::JointAxis::LinZ,
            rp::JointAxis::AngX,
            rp::JointAxis::AngY,
            rp::JointAxis::AngZ,
        ];
        for (i, axis) in axes.into_iter().enumerate() {
            if (i < 3 && rope.is_some()) || (i >= 4 && self.swing_cone.is_some()) {
                continue;
            }
            match self.axes[i] {
                JointMotion::Locked => {
                    j.locked_axes |= axis.into();
                    continue;
                }
                JointMotion::Limited(min, max) => {
                    j.set_limits(axis, [min, max]);
                }
                JointMotion::Free => {}
            }
            if let Some(d) = self.drives[i] {
                j.set_motor(axis, d.target_position, d.target_velocity, d.stiffness, d.damping);
                j.set_motor_max_force(axis, d.max_force);
            }
        }
        if let Some(angle) = self.swing_cone {
            j.coupled_axes |= rp::JointAxesMask::ANG_Y | rp::JointAxesMask::ANG_Z;
            j.set_limits(rp::JointAxis::AngY, [0.0, angle]);
        }
        if let Some([min, max]) = rope {
            j.coupled_axes |= rp::JointAxesMask::LIN_AXES;
            let x = rp::JointAxis::LinX;
            // rapier has no least distance: a drive takes its place.
            if push || (min == max && self.drives[0].is_none()) {
                j.set_motor(x, min, 0.0, HARD, 0.0);
            } else if let Some(d) = self.drives[0] {
                j.set_motor(x, min + d.target_position, d.target_velocity, d.stiffness, d.damping);
                j.set_motor_max_force(x, d.max_force);
            }
            if min < max {
                j.set_limits(x, [0.0, max]);
            }
        }
        j
    }

    /// Whether the bodies come nearer than a distance joint allows by the
    /// end of this step.
    fn pushes(&self, a: &rp::RigidBody, b: &rp::RigidBody, dt: f32) -> bool {
        let Some([min, max]) = distance_limits(self.distance).filter(|[min, max]| *min > 0.0 && min < max) else {
            return false;
        };
        let on = |body: &rp::RigidBody, frame: Option<Transform3D>| {
            let at = frame.unwrap_or_default().position;
            let at = body.position().transform_point(to_rp(at));
            (at, body.velocity_at_point(at))
        };
        let ((from, from_speed), (to, to_speed)) = (on(a, self.frame_a), on(b, self.frame_b));
        let apart = to - from;
        let far = apart.length();
        let speed = (to_speed - from_speed).dot(apart) / far.max(1.0e-6);
        far <= max && far + speed * dt < min
    }
}

#[derive(Clone)]
pub(super) struct Link {
    entity: Entity,
    config: Joint3D,
    a: rp::RigidBodyHandle,
    b: rp::RigidBodyHandle,
    handle: rp::ImpulseJointHandle,
    push: bool,
    seen: u64,
}

/// Removes every joint (their bodies are going too); the next sync makes
/// them again from the components.
pub(super) fn forget(physics: &mut Physics3D) {
    for joint in physics.joints.drain(..) {
        physics.world.remove_impulse_joint(joint.handle);
    }
}

pub(super) fn sync(physics: &mut Physics3D, world: &mut World) {
    settle_new(physics, world);
    let step = physics.step;
    let dt = physics.world.integration_parameters.dt;
    // The joints are mostly known, in the order the world lists them: the
    // next one is where the last left off. From the first that isn't there
    // on (joints were added, removed or moved), a map finds them.
    let known = physics.joints.len();
    let mut next = 0;
    let mut mapped = false;
    let mut slots = std::mem::take(&mut physics.joint_slots);
    world.query::<(Entity, &Joint3D)>().for_each(|(entity, config)| {
        let Some((a, b)) = physics.joined(config) else { return };
        let push = config.pushes(&physics.world.bodies[a], &physics.world.bodies[b], dt);
        let in_order = next < known && physics.joints[next].entity == entity;
        let slot = if in_order {
            Some(next)
        } else {
            if !mapped {
                mapped = true;
                slots.clear();
                slots.extend((physics.joints[..known].iter().enumerate()).map(|(i, j)| (j.entity.index(), i as u32)));
            }
            // A reused index is another entity: its joint is new.
            (slots.get(&entity.index()).map(|&i| i as usize)).filter(|&i| physics.joints[i].entity == entity)
        };
        if let Some(i) = slot {
            next = i + 1;
            let link = &mut physics.joints[i];
            if link.a == a && link.b == b {
                link.seen = step;
                if link.config == *config && link.push == push {
                    return;
                }
                if let Some(joint) = physics.world.impulse_joints.get_mut(link.handle, true) {
                    joint.data = config.rapier(push);
                    link.config = *config;
                    link.push = push;
                    return;
                }
            }
            // Between other bodies now, or its body was made anew.
            physics.world.remove_impulse_joint(link.handle);
            link.seen = 0;
        }
        let handle = physics.world.insert_impulse_joint(a, b, config.rapier(push));
        physics.joints.push(Link {
            entity,
            config: *config,
            a,
            b,
            handle,
            push,
            seen: step,
        });
    });
    physics.joint_slots = slots;
    let set = &mut physics.world;
    physics.joints.retain(|j| {
        if j.seen != step {
            set.remove_impulse_joint(j.handle);
        }
        j.seen == step
    });
}

/// Writes into joints that begin to hold what they left open.
fn settle_new(physics: &Physics3D, world: &mut World) {
    let mut settled: Vec<(Entity, Joint3D)> = Vec::new(); // Allocates only when there are some.
    world
        .query::<(Entity, &Joint3D, Option<&Transform3D>)>()
        .for_each(|(entity, joint, at)| {
            if joint.is_settled() {
                return;
            }
            let Some((a, b)) = physics.joined(joint) else { return };
            let pose = |body: rp::RigidBodyHandle| *physics.world.bodies[body].position();
            let mut joint = *joint;
            joint.settle(pose(a), pose(b), at.map(|t| pose_to_rp(t.position, t.rotation)));
            settled.push((entity, joint));
        });
    for (entity, joint) in settled {
        if let Some(it) = world.get_mut::<Joint3D>(entity) {
            *it = joint;
        }
    }
}

impl Physics3D {
    /// The bodies `joint` holds, if both are simulated: the solver takes a
    /// joint to hold bodies that are in the step.
    fn joined(&self, joint: &Joint3D) -> Option<(rp::RigidBodyHandle, rp::RigidBodyHandle)> {
        let (a, b) = (self.link(joint.body_a)?, self.link(joint.body_b)?);
        (!a.off && !b.off && a.body != b.body).then_some((a.body, b.body))
    }

    /// How many joints held after the last step.
    pub fn joint_count(&self) -> usize {
        self.world.impulse_joints.len()
    }
}
