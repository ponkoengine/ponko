//! What the physics worlds tell sound of their walls
//! ([`Space`](crate::audio::walls::Space)): the same for 2D and 3D, written
//! once for both rapiers. `physics/walls.rs` and `physics3d/walls.rs` say
//! where the two differ.

/// How long something must be to stand in the way of a sound, in metres: a
/// door is, a book isn't.
pub(crate) const LEAST: f32 = 0.7;
/// And how wide, in 3D: the wall over a doorway and a plank are, the leg of a
/// table isn't. What can be pushed around must be [`LEAST`] wide too.
#[cfg(feature = "physics3d")]
pub(crate) const BEAM: f32 = 0.15;
/// How far out of a wall a point is moved, in metres.
pub(crate) const OUT: f32 = 0.05;

/// [`Space`](crate::audio::walls::Space) for `$world`. `$large` says whether
/// something of a size in metres is large enough, `$walks` whether an entity
/// walks on its own.
macro_rules! walls {
    ($world:ty, $rp:ident, $metre:expr, $flat:expr, $to:expr, $from:expr, $large:expr, $walks:expr, $pose:expr) => {
        impl $world {
            /// Whether a sound has to get past `collider`.
            fn stops_sound(&self, collider: &$rp::Collider, seen: Seen) -> bool {
                let entity = Entity::from_bits(collider.user_data as u64);
                if collider.is_sensor() || seen.through.contains(&Some(entity)) {
                    return false;
                }
                let body = collider.parent().and_then(|body| self.world.bodies.get(body));
                let fixed = body.is_none_or(|body| body.is_fixed());
                if seen.fixed_only && !fixed {
                    return false;
                }
                let shape = collider.shape().compute_local_aabb();
                let jointed = || {
                    let body = collider.parent().unwrap_or($rp::RigidBodyHandle::invalid());
                    self.world.impulse_joints.attached_joints(body).next().is_some()
                };
                let pushed = body.is_some_and(|body| body.is_dynamic());
                $large($from(shape.half_extents()) * 2.0 / $metre, pushed && !jointed())
                    && (fixed || !$walks(self, entity))
            }

            fn sound_line(&self, from: Vec3, to: Vec3, solid: bool, seen: Seen) -> Option<(f32, Entity)> {
                let (way, length) = (to - from, from.distance(to));
                if !(length > 1e-6) || !from.is_finite() || !to.is_finite() {
                    return None;
                }
                let ray = $rp::Ray::new($to(from), $to(way / length));
                let stops = |_: $rp::ColliderHandle, collider: &$rp::Collider| self.stops_sound(collider, seen);
                let filter = $rp::QueryFilter::default().predicate(&stops);
                let (collider, far) = self.world.cast_ray(&ray, length, solid, filter)?;
                Some((far, self.entity_of(collider)?))
            }

            fn sound_box(min: Vec3, max: Vec3) -> $rp::Aabb {
                $rp::Aabb::new($to(min), $to(max))
            }
        }

        impl Space for $world {
            const METRE: f32 = $metre;
            const FLAT: bool = $flat;

            fn fixed_changes(&self) -> u64 {
                self.fixed_changes
            }

            fn settle(&self, point: Vec3) -> (Vec3, Option<Entity>) {
                if !point.is_finite() {
                    return (Vec3::ZERO, None);
                }
                let (mut at, mut inside) = (point, None);
                let stops =
                    |_: $rp::ColliderHandle, collider: &$rp::Collider| self.stops_sound(collider, Seen::default());
                let filter = $rp::QueryFilter::default().predicate(&stops);
                let pipeline = self.world.query_pipeline_with_filter(filter);
                for (_, collider) in pipeline.intersect_point($to(point)) {
                    let body = collider.parent().and_then(|body| self.world.bodies.get(body));
                    if body.is_some_and(|body| !body.is_fixed()) {
                        inside = Some(Entity::from_bits(collider.user_data as u64));
                        continue;
                    }
                    let near = collider
                        .shape()
                        .project_point(collider.position(), $to(point), false);
                    let out = $from(near.point) - point;
                    at = point + out + out.normalize_or(Vec3::Y) * crate::physics_walls::OUT * $metre;
                }
                (at, inside)
            }

            fn clear(&self, from: Vec3, to: Vec3, seen: Seen) -> bool {
                self.sound_line(from, to, true, seen).is_none()
            }

            fn surface(&self, from: Vec3, to: Vec3, seen: Seen) -> Option<(f32, Entity)> {
                self.sound_line(from, to, false, seen)
            }

            fn empty(&self, min: Vec3, max: Vec3) -> bool {
                let seen = Seen {
                    fixed_only: true,
                    ..Seen::default()
                };
                let stops = |_: $rp::ColliderHandle, collider: &$rp::Collider| self.stops_sound(collider, seen);
                let filter = $rp::QueryFilter::default().predicate(&stops);
                let pipeline = self.world.query_pipeline_with_filter(filter);
                pipeline
                    .intersect_aabb_conservative(Self::sound_box(min, max))
                    .next()
                    .is_none()
            }

            fn movers(&self, min: Vec3, max: Vec3, out: &mut Vec<Mover>) {
                let stops = |_: $rp::ColliderHandle, collider: &$rp::Collider| {
                    let body = collider.parent().and_then(|body| self.world.bodies.get(body));
                    body.is_some_and(|body| !body.is_fixed()) && self.stops_sound(collider, Seen::default())
                };
                let filter = $rp::QueryFilter::default().predicate(&stops);
                let pipeline = self.world.query_pipeline_with_filter(filter);
                for (_, collider) in pipeline.intersect_aabb_conservative(Self::sound_box(min, max)) {
                    let around = collider.compute_aabb();
                    out.push(Mover {
                        entity: Entity::from_bits(collider.user_data as u64),
                        min: $from(around.mins),
                        max: $from(around.maxs),
                        pose: $pose(collider),
                    });
                }
            }
        }
    };
}
pub(crate) use walls;
