//! Rooms for the 2D follow camera, public as
//! [`d2::CameraArea`](crate::d2::CameraArea).

use glam::Vec2;
use ponko_ecs::{Component, Entity, World};
use serde::{Deserialize, Serialize};

use super::follow2d::FollowCamera2D;
use crate::camera2d::Camera2D;
use crate::ecs::Transform2D;
use ponko_base::rect::Rect;

/// A room for the camera: as long as what a
/// [`FollowCamera`](crate::d2::FollowCamera) resource follows is in this
/// area, the camera shows nothing outside of it.
///
/// For houses to walk into, dungeons, and one-screen rooms joined by doors.
/// Give it a [`Transform`](crate::d2::Transform) in the middle of the room,
/// in a level file or in the editor (*Add > Camera Area*); the game writes
/// nothing. When the target comes into another area, through a door, after a
/// load or because the game put it there, the camera cuts to it, or glides
/// over in [`glide`](Self::glide) seconds.
///
/// Of areas inside each other the smallest counts. Outside of all, the
/// camera has its own [`bounds`](crate::d2::FollowCamera::bounds), or the
/// level's. An area smaller than the view is shown in its middle.
///
/// In a level file:
///
/// ```json
/// "Transform2D": { "position": [2624, 0] },
/// "CameraArea2D": { "size": [320, 180] }
/// ```
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d2::{CameraArea, FollowCamera};
///
/// let game = Game::new("Rooms", 320, 180).headless_frames(true);
/// let mut world = game.run_headless_with(3, |ctx| {
///     ctx.world.insert_resource(FollowCamera::default());
///     ctx.world.spawn((d2::Transform::at(vec2(160.0, 90.0)), CameraArea::new(vec2(320.0, 180.0))));
///     ctx.world.spawn((d2::Transform::at(vec2(300.0, 20.0)), CameraTarget));
/// });
/// // The hero is at the edge of the room, the camera in its middle.
/// assert_eq!(world.resource::<FollowCamera>().center, vec2(160.0, 90.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Component, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraArea2D {
    /// How large it is, in world units. The entity's scale makes it larger or
    /// smaller; a turned one stays upright.
    pub size: Vec2,
    /// Where its middle is, seen from the entity. Default (0, 0).
    pub offset: Vec2,
    /// How long the camera takes to come over when the target walks in. 0,
    /// the default, cuts. A target that is put farther away than the view is
    /// wide, by a door or a load, is always cut to.
    #[field(range = 0.0..=5.0, unit = "s")]
    pub glide: f32,
}

impl Default for CameraArea2D {
    fn default() -> Self {
        Self::new(Vec2::new(640.0, 360.0))
    }
}

impl CameraArea2D {
    /// An area of `size` around its entity, that the camera cuts to.
    #[must_use]
    pub const fn new(size: Vec2) -> Self {
        Self {
            size,
            offset: Vec2::ZERO,
            glide: 0.0,
        }
    }

    /// The same, with the camera taking `seconds` to come over.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let room = ponko::d2::CameraArea::new(vec2(320.0, 180.0)).with_glide(0.4);
    /// assert_eq!(room.glide, 0.4);
    /// ```
    #[must_use]
    pub const fn with_glide(mut self, seconds: f32) -> Self {
        self.glide = seconds;
        self
    }

    /// The part of the world it covers for an entity at `at`.
    #[must_use]
    pub fn rect(&self, at: &Transform2D) -> Rect {
        let middle = at.position + self.offset * at.scale;
        let half = (self.size * at.scale).abs() / 2.0;
        Rect {
            min: middle - half,
            max: middle + half,
        }
    }
}

/// The area the camera is in, and the way it still has to go to it.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct InArea {
    now: Option<Entity>,
    /// Where the camera came from, how long it takes and has taken.
    way: Option<(Vec2, f32, f32)>,
}

/// The smallest area `point` is in.
fn area_at(world: &World, point: Vec2) -> Option<(Entity, Rect, f32)> {
    let areas = world.query_ref::<(Entity, &Transform2D, &CameraArea2D)>();
    let there = areas
        .iter()
        .map(|(e, at, area)| (e, area.rect(at), area.glide))
        .filter(|(_, rect, _)| point.cmpge(rect.min).all() && point.cmplt(rect.max).all());
    let size = |rect: &Rect| rect.size().element_product();
    there.min_by(|a, b| size(&a.1).total_cmp(&size(&b.1)).then(a.0.cmp(&b.0)))
}

impl InArea {
    /// Moves the camera with `rig` to what it follows at `at`, in the area
    /// that is there. `cut` if it is another target than before.
    pub(crate) fn follow(
        &mut self,
        world: &World,
        rig: &mut FollowCamera2D,
        camera: &mut Camera2D,
        [at, before]: [Vec2; 2],
        cut: bool,
        dt: f32,
    ) {
        let area = area_at(world, at);
        let own = rig.bounds;
        rig.bounds = area.map(|(_, rect, _)| rect).or(own);
        let now = area.map(|(e, ..)| e);
        let left = std::mem::replace(&mut self.now, now);
        if left != now && !cut {
            // Out of all areas it goes as it came in.
            let glide = area.map(|(.., glide)| glide);
            let glide = glide
                .or_else(|| Some(world.get::<CameraArea2D>(left?)?.glide))
                .unwrap_or(0.0);
            let far = camera.viewport().max_element() / camera.zoom.max(f32::MIN_POSITIVE);
            let from = camera.center();
            self.way = (glide > 0.0 && at.distance(before) <= far).then_some((from, glide, 0.0));
        }
        if cut {
            self.way = None;
        }
        if cut || left != now {
            rig.snap(camera, at);
        } else {
            rig.update(camera, at, dt);
        }
        rig.bounds = own;
        let Some((from, glide, gone)) = &mut self.way else {
            return;
        };
        *gone += dt;
        let part = (*gone / *glide).min(1.0);
        let eased = part * part * (3.0 - 2.0 * part);
        camera.look_at(from.lerp(rig.center, eased));
        if let Some(pixels) = rig.pixel_perfect {
            pixels.apply(camera);
        }
        if part >= 1.0 {
            self.way = None;
        }
    }
}
