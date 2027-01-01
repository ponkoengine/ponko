//! Walking to a place.

use glam::{Vec2, Vec3};
use ponko_ecs::Entity;

use crate::ctx::Ctx;
use crate::d2;
use crate::tween::{TweenValue, Tweened};

/// Coming no nearer for this long is not getting there.
const GIVE_UP: f64 = 1.0;

/// Somebody on the way.
#[derive(Clone)]
pub(super) struct Walk {
    who: Entity,
    to: TweenValue,
    speed: f32,
    /// The nearest it came, and for how long it hasn't come nearer.
    nearest: f32,
    since: f64,
    begun: bool,
    /// The speed the agent had.
    #[cfg(feature = "navmesh")]
    agent_speed: Option<f32>,
}

impl Walk {
    pub(super) fn new(who: Entity, to: TweenValue, speed: f32) -> Self {
        Self {
            who,
            to,
            speed: if speed.is_finite() { speed.max(0.0) } else { 0.0 },
            nearest: f32::INFINITY,
            since: 0.0,
            begun: false,
            #[cfg(feature = "navmesh")]
            agent_speed: None,
        }
    }

    /// Goes on for a tick. Whether it is there.
    pub(super) fn step(&mut self, ctx: &mut Ctx, dt: f64) -> bool {
        if !ctx.world.is_alive(self.who) {
            return true;
        }
        let begun = std::mem::replace(&mut self.begun, true);
        #[cfg(feature = "navmesh")]
        if let Some(there) = self.lead_agent(ctx, begun) {
            return there;
        }
        let _ = begun;
        let Some(left) = self.left(ctx) else {
            return true; // it is nowhere
        };
        let (far, reach) = (left.length(), self.speed * dt as f32);
        if far <= (reach * 0.01).max(1e-4) {
            self.stand(ctx);
            return true;
        }
        if far < self.nearest - reach * 0.1 {
            (self.nearest, self.since) = (far, 0.0);
        } else {
            self.since += dt;
            if self.since >= GIVE_UP {
                self.arrive(ctx);
                return true;
            }
        }
        let way = left * (reach / far).min(1.0);
        self.go(ctx, way, dt as f32);
        false
    }

    /// Puts it there.
    pub(super) fn arrive(&mut self, ctx: &mut Ctx) {
        self.stand(ctx);
        let world = &mut ctx.world;
        #[cfg(feature = "3d")]
        if let Some(t) = world.get_mut::<crate::d3::Transform>(self.who) {
            t.position = Vec3::from_value(self.to);
            return;
        }
        if let Some(t) = world.get_mut::<d2::Transform>(self.who) {
            t.position = Vec2::from_value(self.to);
        }
    }

    /// After a pause.
    pub(super) fn go_again(&mut self) {
        self.begun = false;
        self.since = 0.0;
    }

    /// Stops where it is.
    pub(super) fn stand(&mut self, ctx: &mut Ctx) {
        #[cfg(feature = "navmesh")]
        if let Some(speed) = self.agent_speed.take()
            && let Some(agent) = ctx.world.get_mut::<crate::d3::NavAgent>(self.who)
        {
            agent.speed = speed;
            agent.destination = None;
        }
        #[cfg(feature = "physics3d")]
        if let Some(c) = ctx.world.get_mut::<crate::d3::Character>(self.who) {
            c.velocity = Vec3::Y * c.velocity.y;
        }
        #[cfg(feature = "physics")]
        {
            let falls = falls(ctx, self.who);
            if let Some(c) = ctx.world.get_mut::<d2::Character>(self.who) {
                c.velocity = if falls { Vec2::Y * c.velocity.y } else { Vec2::ZERO };
            }
        }
        let _ = ctx;
    }

    /// What is left of the way, as far as it goes by itself.
    fn left(&self, ctx: &Ctx) -> Option<Vec3> {
        let world = &ctx.world;
        #[cfg(feature = "3d")]
        if let Some(t) = world.get::<crate::d3::Transform>(self.who) {
            let left = Vec3::from_value(self.to) - t.position;
            #[cfg(feature = "physics3d")]
            if world.has::<crate::d3::Character>(self.who) {
                return Some(left * Vec3::new(1.0, 0.0, 1.0));
            }
            return Some(left);
        }
        let t = world.get::<d2::Transform>(self.who)?;
        let left = Vec2::from_value(self.to) - t.position;
        #[cfg(feature = "physics")]
        if falls(ctx, self.who) {
            return Some(Vec3::X * left.x);
        }
        Some(left.extend(0.0))
    }

    fn go(&self, ctx: &mut Ctx, way: Vec3, dt: f32) {
        #[cfg(feature = "physics3d")]
        if let Some(c) = ctx.world.get_mut::<crate::d3::Character>(self.who) {
            c.velocity = Vec3::new(way.x / dt, c.velocity.y, way.z / dt);
            return;
        }
        #[cfg(feature = "3d")]
        if let Some(t) = ctx.world.get_mut::<crate::d3::Transform>(self.who) {
            t.position += way;
            crate::tween::draw_smoothly(&mut ctx.world, self.who);
            return;
        }
        #[cfg(feature = "physics")]
        if ctx.world.has::<d2::Character>(self.who) {
            let falls = falls(ctx, self.who);
            if let Some(c) = ctx.world.get_mut::<d2::Character>(self.who) {
                let velocity = way.truncate() / dt;
                c.velocity = if falls {
                    Vec2::new(velocity.x, c.velocity.y)
                } else {
                    velocity
                };
            }
            return;
        }
        if let Some(t) = ctx.world.get_mut::<d2::Transform>(self.who) {
            t.position += way.truncate();
            crate::tween::draw_smoothly(&mut ctx.world, self.who);
        }
        let _ = dt;
    }

    /// Lets the navigation do it, if it has an agent. Whether it is there.
    #[cfg(feature = "navmesh")]
    fn lead_agent(&mut self, ctx: &mut Ctx, begun: bool) -> Option<bool> {
        use crate::d3::{NavAgent, NavAgentStatus, NavMesh};
        ctx.world.get_resource::<NavMesh>()?;
        let agent = ctx.world.get_mut::<NavAgent>(self.who)?;
        if !begun {
            self.agent_speed = Some(agent.speed);
            agent.speed = self.speed;
            agent.destination = Some(Vec3::from_value(self.to));
            return Some(false);
        }
        match agent.status() {
            NavAgentStatus::Arrived => self.stand(ctx),
            NavAgentStatus::AsNearAsPossible | NavAgentStatus::NoRoute | NavAgentStatus::InvalidSettings => {
                self.arrive(ctx);
            }
            NavAgentStatus::Moving | NavAgentStatus::Crossing | NavAgentStatus::Idle | NavAgentStatus::NoNavMesh => {
                return Some(false);
            }
        }
        Some(true)
    }
}

/// Whether it is a character that falls: then up and down is the physics'.
#[cfg(feature = "physics")]
fn falls(ctx: &Ctx, who: Entity) -> bool {
    let gravity = ctx.physics.gravity();
    ctx.world
        .get::<d2::Character>(who)
        .is_some_and(|c| c.gravity_scale * gravity.y != 0.0)
}
