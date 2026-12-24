//! Joints in 2D: components that hold two bodies together. The words are
//! those of the 3D ones (`physics3d/joints.rs`).
use super::*;
use crate::collision::{HARD, JointDrive, JointMotion, MOTOR_DAMPING, distance_limits};

/// The ways two joined bodies can move against each other.
/// ```
/// assert_eq!(ponko::d2::JointAxis::Angular as usize, 2);
/// ```
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: a body in 2D
/// has two linear and one angular axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JointAxis2D {
    /// Along the joint's axis (a slider's way).
    LinearX,
    /// Across it.
    LinearY,
    /// Turning (a hinge).
    Angular,
}

/// Holds two bodies together: a door on its hinge, a wheel on its axle, a
/// swing on a rope, a lift in its shaft. Put it on an entity of its own.
///
/// Say nothing about places and the joint takes them from where things are
/// when it starts to hold, at the next step: with a
/// [`d2::Transform`](crate::d2::Transform) on its entity the bodies are held
/// at that point, without one in the middle of the second body.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d2::{Collider, Joint, RigidBody, Transform};
/// # let mut world = World::new();
/// let post = world.spawn((Transform::at(vec2(0.0, 0.0)), Collider::rect(vec2(8.0, 60.0))));
/// let door = world.spawn((
///     Transform::at(vec2(34.0, 0.0)),
///     RigidBody::dynamic(),
///     Collider::rect(vec2(60.0, 6.0)),
/// ));
/// // Hinged at the door's left end, a quarter turn each way.
/// world.spawn((Joint::hinge(post, door).limits(-1.57, 1.57), Transform::at(vec2(4.0, 0.0))));
/// ```
///
/// Despawning that entity, taking the component off, or despawning either
/// body ends the joint at the next step. A body can have many joints. Change
/// the component to change the joint (a motor's speed); it wakes both bodies.
#[derive(Clone, Copy, Debug, PartialEq, Component, Serialize, Deserialize)]
#[serde(default)]
pub struct Joint2D {
    /// The first body.
    pub body_a: Entity,
    /// The second body, another one than the first.
    pub body_b: Entity,
    /// Where the joint sits on the first body, in its own space (its scale
    /// left out). `None`: worked out when it starts to hold, and written here.
    pub frame_a: Option<Transform2D>,
    /// Where the joint sits on the second body. The joint holds the two
    /// frames together.
    pub frame_b: Option<Transform2D>,
    /// The way of the X axis in the frames: where a slider slides.
    pub axis: Vec2,
    /// What it lets the bodies do: along the axis, across it, turning.
    pub axes: [JointMotion; 3],
    /// Motors and springs, in the same order. A locked axis has none.
    pub drives: [Option<JointDrive>; 3],
    /// How far apart the two frames may be, in any direction: a rod or a
    /// rope. `Free`: the axes above say. `Locked`: as far as when it starts
    /// to hold. The first drive then pulls to that distance.
    pub distance: JointMotion,
    /// Whether the two bodies still collide with each other.
    pub contacts_enabled: bool,
}

impl Default for Joint2D {
    /// A hinge between nobody yet.
    fn default() -> Self {
        Self::hinge(Entity::NOBODY, Entity::NOBODY)
    }
}

impl Joint2D {
    /// Holds nothing yet: every axis is free. Say what it holds with
    /// [`motion`](Self::motion).
    #[must_use]
    pub fn generic(body_a: Entity, body_b: Entity) -> Self {
        Self {
            body_a,
            body_b,
            frame_a: None,
            frame_b: None,
            axis: Vec2::X,
            axes: [JointMotion::Free; 3],
            drives: [None; 3],
            distance: JointMotion::Free,
            contacts_enabled: false,
        }
    }
    /// Glues two bodies together, as they are when it starts to hold.
    #[must_use]
    pub fn fixed(a: Entity, b: Entity) -> Self {
        Self {
            axes: [JointMotion::Locked; 3],
            ..Self::generic(a, b)
        }
    }
    /// Turns around one point: doors, wheels, seesaws, chain links.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d2::Joint;
    /// # let (cart, wheel) = (Entity::from_bits(1), Entity::from_bits(2));
    /// let axle = Joint::hinge(cart, wheel).motor(12.0); // 12 radians a second
    /// # assert!(axle.drives[2].is_some());
    /// ```
    #[must_use]
    pub fn hinge(a: Entity, b: Entity) -> Self {
        Self::fixed(a, b).motion(JointAxis2D::Angular, JointMotion::Free)
    }
    /// Slides along [`axis`](Self::axis) without turning: lifts, pistons,
    /// drawers.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d2::Joint;
    /// # let (shaft, lift) = (Entity::from_bits(1), Entity::from_bits(2));
    /// let joint = Joint::slider(shaft, lift).axis(Vec2::Y).limits(-200.0, 0.0);
    /// # assert_eq!(joint.axis, Vec2::Y);
    /// ```
    #[must_use]
    pub fn slider(a: Entity, b: Entity) -> Self {
        Self::fixed(a, b).motion(JointAxis2D::LinearX, JointMotion::Free)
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
    pub fn anchors(mut self, on_a: Vec2, on_b: Vec2) -> Self {
        self.frame_a = Some(Transform2D::at(on_a));
        self.frame_b = Some(Transform2D::at(on_b));
        self
    }
    /// Where a slider slides.
    #[must_use]
    pub fn axis(mut self, axis: Vec2) -> Self {
        self.axis = axis;
        self
    }
    /// How far it goes, from the pose it starts to hold in: a hinge's angles,
    /// a slider's way, or the least and most distance of a
    /// [`distance`](Self::distance) joint.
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
    /// Turns a hinge (radians a second) or moves a slider (pixels a second)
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
    pub fn motion(mut self, axis: JointAxis2D, motion: JointMotion) -> Self {
        self.axes[axis as usize] = motion;
        self
    }
    /// A motor or spring on one axis.
    #[must_use]
    pub fn drive(mut self, axis: JointAxis2D, drive: JointDrive) -> Self {
        self.drives[axis as usize] = Some(drive);
        self
    }

    /// Where it holds the two bodies now, in the world: the ends of a rope to
    /// draw. `None` until it holds, and when a body is gone.
    #[must_use]
    pub fn ends(&self, world: &World) -> Option<[Vec2; 2]> {
        let end = |body: Entity, frame: Option<Transform2D>| {
            let (at, frame) = (world.get::<Transform2D>(body)?, frame?);
            Some(at.position + Vec2::from_angle(at.rotation).rotate(frame.position))
        };
        Some([end(self.body_a, self.frame_a)?, end(self.body_b, self.frame_b)?])
    }

    /// The axis `limits`, `motor` and `spring` mean: the one that isn't locked.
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
        let pose = |t: Transform2D| rp::Pose::new(to_rp(t.position), t.rotation);
        let frame = |p: rp::Pose| Transform2D {
            position: from_rp(p.translation),
            rotation: p.rotation.angle(),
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
        let turn = self
            .axis
            .try_normalize()
            .map_or(0.0, |x| ponko_base::same_maths::atan2(x.y, x.x));
        let pose = |t: Option<Transform2D>| {
            let t = t.unwrap_or_default();
            rp::Pose::new(to_rp(t.position), t.rotation + turn)
        };
        j.set_local_frame1(pose(self.frame_a));
        j.set_local_frame2(pose(self.frame_b));
        j.set_contacts_enabled(self.contacts_enabled);
        let rope = distance_limits(self.distance);
        for (i, axis) in [rp::JointAxis::LinX, rp::JointAxis::LinY, rp::JointAxis::AngX]
            .into_iter()
            .enumerate()
        {
            if i < 2 && rope.is_some() {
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
        if let Some([min, max]) = rope {
            j.coupled_axes = rp::JointAxesMask::LIN_AXES;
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
        let on = |body: &rp::RigidBody, frame: Option<Transform2D>| {
            let at = body
                .position()
                .transform_point(to_rp(frame.unwrap_or_default().position));
            (at, body.velocity_at_point(at))
        };
        let ((from, from_speed), (to, to_speed)) = (on(a, self.frame_a), on(b, self.frame_b));
        let apart = to - from;
        let far = apart.length();
        let speed = (to_speed - from_speed).dot(apart) / far.max(1.0e-6);
        far <= max && far + speed * dt < min
    }
}

#[derive(Clone, Copy)]
pub(super) struct Link {
    entity: Entity,
    config: Joint2D,
    a: rp::RigidBodyHandle,
    b: rp::RigidBodyHandle,
    handle: rp::ImpulseJointHandle,
    push: bool,
    seen: u64,
}

/// New joints in, your changes applied, gone ones out. After the bodies.
pub(super) fn sync(physics: &mut Physics, world: &mut World) {
    settle_new(physics, world);
    let step = physics.step;
    let dt = physics.world.integration_parameters.dt;
    let mut next = 0;
    world.query::<(Entity, &Joint2D)>().for_each(|(entity, config)| {
        let Some((a, b)) = physics.joined(config) else { return };
        // Mostly in the order they were in at the last step.
        let known = (physics
            .joints
            .get(next)
            .is_some_and(|j| j.entity == entity)
            .then_some(next))
        .or_else(|| physics.joints.iter().position(|j| j.entity == entity));
        let push = config.pushes(&physics.world.bodies[a], &physics.world.bodies[b], dt);
        if let Some(i) = known {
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
    let set = &mut physics.world;
    physics.joints.retain(|j| {
        if j.seen != step {
            set.remove_impulse_joint(j.handle);
        }
        j.seen == step
    });
}

/// Writes into joints that begin to hold what they left open.
fn settle_new(physics: &Physics, world: &mut World) {
    let mut settled: Vec<(Entity, Joint2D)> = Vec::new(); // Allocates only when there are some.
    world
        .query::<(Entity, &Joint2D, Option<&Transform2D>)>()
        .for_each(|(entity, joint, at)| {
            if joint.is_settled() {
                return;
            }
            let Some((a, b)) = physics.joined(joint) else { return };
            let pose = |body: rp::RigidBodyHandle| *physics.world.bodies[body].position();
            let mut joint = *joint;
            let at = at.map(|t| rp::Pose::new(to_rp(t.position), t.rotation));
            joint.settle(pose(a), pose(b), at);
            settled.push((entity, joint));
        });
    for (entity, joint) in settled {
        if let Some(it) = world.get_mut::<Joint2D>(entity) {
            *it = joint;
        }
    }
}

impl Physics {
    /// The bodies `joint` holds, if both are simulated: the solver takes a
    /// joint to hold bodies that are in the step.
    fn joined(&self, joint: &Joint2D) -> Option<(rp::RigidBodyHandle, rp::RigidBodyHandle)> {
        let (a, b) = (self.link(joint.body_a)?, self.link(joint.body_b)?);
        (!a.off && !b.off && a.body != b.body).then_some((a.body, b.body))
    }

    /// How many joints held after the last step.
    pub fn joint_count(&self) -> usize {
        self.world.impulse_joints.len()
    }
}
