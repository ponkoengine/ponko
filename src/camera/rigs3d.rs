//! 3D camera rigs, public as [`d3::OrbitCamera`](crate::d3::OrbitCamera),
//! [`d3::FirstPersonCamera`](crate::d3::FirstPersonCamera) and
//! [`d3::ThirdPersonCamera`](crate::d3::ThirdPersonCamera).

use glam::{EulerRot, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use super::damp::damp_moving;
use crate::input::Input;
use crate::input::look::Looked;
use crate::reflect::parts::Part;
use crate::three::Camera3D;

// Saved with the world, but where a player looks is each player's own.
::inventory::submit! { Part::Unhashed(std::any::type_name::<OrbitCamera>) }
::inventory::submit! { Part::Unhashed(std::any::type_name::<FirstPersonCamera>) }
::inventory::submit! { Part::Unhashed(std::any::type_name::<ThirdPersonCamera>) }

/// The rigs as a save names them.
const RIGS: [&str; 3] = ["OrbitCamera", "FirstPersonCamera", "ThirdPersonCamera"];

/// Whether the reflected resource `name` is a rig.
pub(crate) fn is_rig(name: &str) -> bool {
    RIGS.contains(&name)
}

/// Takes the rigs out of a save: where it was made, somebody else looked
/// around with them.
pub(crate) fn leave_out(save: &mut serde_json::Value) {
    if let Some(resources) = save.get_mut("resources").and_then(serde_json::Value::as_object_mut) {
        resources.retain(|name, _| !is_rig(name));
    }
}

/// After `save` was loaded into `world`: the rigs in it are all there are. A
/// save without any leaves them alone.
pub(crate) fn after_load(world: &mut ponko_ecs::World, save: &serde_json::Value) {
    let has = |name| save["resources"].get(name).is_some();
    let [orbit, first, third] = RIGS.map(has);
    if !(orbit || first || third) {
        return;
    }
    if !orbit {
        world.remove_resource::<OrbitCamera>();
    }
    if !first {
        world.remove_resource::<FirstPersonCamera>();
    }
    if !third {
        world.remove_resource::<ThirdPersonCamera>();
    }
}

/// The default lowest and highest pitch: a little short of straight down
/// and up, where yaw would lose its meaning.
const PITCH_LIMIT: f32 = 1.5;

/// How far the third-person camera's sideways move stops short of a wall:
/// touching it, the way back would be blocked from the start.
const SIDE_GAP: f32 = 0.01;

/// The camera's rotation for `yaw` (about +Y; 0 looks along -Z, positive
/// turns left) and `pitch` (positive looks up).
fn look_rotation(yaw: f32, pitch: f32) -> Quat {
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0)
}

/// Level forward and right for `yaw`, for moving relative to the view.
fn flat_axes(yaw: f32) -> (Vec3, Vec3) {
    let r = Quat::from_rotation_y(yaw);
    (r * Vec3::NEG_Z, r * Vec3::X)
}

/// [`FirstPersonCamera::walk_direction`] and the other rigs'.
fn walk_direction(yaw: f32, axis: Vec2) -> Vec3 {
    if !axis.is_finite() {
        return Vec3::ZERO;
    }
    let (forward, right) = flat_axes(yaw);
    (right * axis.x - forward * axis.y).clamp_length_max(1.0)
}

/// `lo..=hi`, tolerating them swapped or NaN.
fn clamp_range(v: f32, lo: f32, hi: f32) -> f32 {
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    if v.is_nan() {
        lo.max(0.0).min(hi)
    } else {
        v.clamp(lo, hi)
    }
}

/// How fast a stick held at its edge turns a view, in radians per second:
/// across, and up and down.
const STICK_SPEED: Vec2 = Vec2::new(3.5, 2.5);
/// A stick held at its edge for this long turns faster, to look behind.
const BOOST_AFTER: f32 = 0.3;
/// How long the speed takes to rise.
const BOOST_RISE: f32 = 0.2;
/// How much it rises.
const BOOST: f32 = 0.5;

/// What a rig remembers of the player's looking around: its state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LookState {
    /// How long the stick has been held at its edge, in seconds.
    pub at_edge: f32,
    /// What is left of a kick to give back: yaw and pitch, in radians.
    pub kicked: Vec2,
    /// How fast it gives that back, in radians per second.
    pub recover: Vec2,
    /// How long ago the player last turned the view, in seconds.
    pub still: f32,
}

impl LookState {
    /// How much faster the stick turns over the next `dt` seconds.
    fn boost(&mut self, edge: bool, dt: f32) -> f32 {
        if !edge {
            self.at_edge = 0.0;
            return 1.0;
        }
        let middle = self.at_edge + dt / 2.0;
        self.at_edge += dt;
        1.0 + BOOST * ((middle - BOOST_AFTER) / BOOST_RISE).clamp(0.0, 1.0)
    }

    /// The player turned by `by`: against a kick, that is part of its way back.
    fn turned(&mut self, by: Vec2) {
        for i in 0..2 {
            if by[i] * self.kicked[i] < 0.0 {
                self.kicked[i] -= self.kicked[i].signum() * by[i].abs().min(self.kicked[i].abs());
            }
        }
    }

    /// What a kick gives back in `dt` seconds.
    fn give_back(&mut self, dt: f32) -> Vec2 {
        let most = self.recover.abs() * dt.max(0.0);
        let back = self.kicked.clamp(-most, most);
        self.kicked -= back;
        -back
    }
}

/// The looking around of a rig with a yaw and a pitch.
macro_rules! looks {
    ($rig:ident) => {
        impl $rig {
            /// Turns the view with whatever the player uses: the mouse, the
            /// action `"look"` (or the right stick, without one), a finger
            /// dragged over the screen, and the controller's gyro if the
            /// player turned it on. Call it once a frame. This is all a game
            /// needs:
            ///
            /// ```
            /// # use ponko::prelude::*;
            #[doc = concat!("use ponko::d3::", stringify!($rig), ";")]
            /// # fn setup(ctx: &mut Ctx) {
            /// ctx.input.capture_mouse(true); // once, in setup
            /// # }
            /// fn look(ctx: &mut Ctx) {
            #[doc = concat!("    ctx.world.resource_mut::<", stringify!($rig), ">().look_input(&ctx.input);")]
            /// }
            /// ```
            ///
            /// The player's own speeds and inversion are in
            /// [`Input::look`](crate::input::LookSettings), the rig's in
            /// [`sensitivity`](Self::sensitivity) and
            /// [`stick_speed`](Self::stick_speed). While a menu is open it
            /// does nothing.
            pub fn look_input(&mut self, input: &Input) {
                self.look_by(input.looked(None));
            }

            /// [`look_input`](Self::look_input) with only the devices of
            /// `player` (from 0), for a split screen.
            ///
            /// ```
            /// # use ponko::prelude::*;
            #[doc = concat!("# fn f(ctx: &mut Ctx, second: &mut ponko::d3::", stringify!($rig), ") {")]
            /// second.look_input_for(&ctx.input, 1);
            /// # }
            /// ```
            pub fn look_input_for(&mut self, input: &Input, player: usize) {
                self.look_by(input.looked(Some(player)));
            }

            fn look_by(&mut self, l: Looked) {
                let boost = self.look_state.boost(l.edge, l.dt);
                self.turn(l.mouse * self.sensitivity + l.stick * self.stick_speed * boost * l.dt + l.gyro);
            }

            /// Turns by mouse motion `delta` (as
            /// [`Input::mouse_motion`](crate::input::Input::mouse_motion):
            /// right and down positive) times the
            /// [`sensitivity`](Self::sensitivity). For games that read the
            /// mouse their own way; a stick goes to
            /// [`look_rate`](Self::look_rate), and
            /// [`look_input`](Self::look_input) does both.
            ///
            /// ```
            /// # use ponko::prelude::*;
            #[doc = concat!("# fn f(ctx: &mut Ctx, rig: &mut ponko::d3::", stringify!($rig), ") {")]
            /// rig.look(ctx.input.mouse_motion());
            /// # }
            /// ```
            pub fn look(&mut self, delta: Vec2) {
                self.turn(delta * self.sensitivity);
            }

            /// Turns for `dt` seconds at `rate` radians per second (right
            /// and down positive): a stick, or keys.
            ///
            /// ```
            #[doc = concat!("let mut rig = ponko::d3::", stringify!($rig), "::default();")]
            /// rig.look_rate(ponko::prelude::vec2(2.0, 0.0), 0.5);
            /// assert_eq!(rig.yaw, -1.0);
            /// ```
            pub fn look_rate(&mut self, rate: Vec2, dt: f32) {
                self.turn(rate * dt);
            }

            /// Kicks the view up by `up` radians, as a shot does: half of it
            /// comes back within `back_seconds`, the player brings back the
            /// rest. What the player turns down meanwhile counts, so the
            /// view doesn't end below where it began.
            ///
            /// ```
            #[doc = concat!("let mut rig = ponko::d3::", stringify!($rig), "::default();")]
            /// rig.kick(1.5f32.to_radians(), 0.2);
            /// ```
            pub fn kick(&mut self, up: f32, back_seconds: f32) {
                self.kick_xy(Vec2::new(0.0, -up), back_seconds);
            }

            /// [`kick`](Self::kick) to any side: `by` is in radians, right
            /// and down positive, as in [`look`](Self::look).
            pub fn kick_xy(&mut self, by: Vec2, back_seconds: f32) {
                let (before, still) = (Vec2::new(self.yaw, self.pitch), self.look_state.still);
                self.turn(by);
                let state = &mut self.look_state;
                state.still = still; // that wasn't the player
                state.kicked += (Vec2::new(self.yaw, self.pitch) - before) / 2.0;
                state.recover = state.kicked / back_seconds.max(1e-3);
            }

            /// Turns by `by` radians, right and down positive.
            fn turn(&mut self, by: Vec2) {
                if by.is_finite() && by != Vec2::ZERO {
                    self.look_state.still = 0.0;
                    self.look_state.turned(-by);
                    self.yaw -= by.x;
                    self.pitch = clamp_range(self.pitch - by.y, self.min_pitch, self.max_pitch);
                }
            }

            /// Gives back what a kick owes for `dt` seconds.
            fn settle(&mut self, dt: f32) {
                self.look_state.still += dt.max(0.0);
                let back = self.look_state.give_back(dt);
                self.yaw += back.x;
                self.pitch = clamp_range(self.pitch + back.y, self.min_pitch, self.max_pitch);
            }
        }
    };
}
looks!(FirstPersonCamera);
looks!(ThirdPersonCamera);

/// A camera circling a point: drag to turn around it, scroll to come
/// closer, pan to move the point. For model viewers, strategy and
/// building games, editors and title screens.
///
/// [`yaw`](Self::yaw), [`pitch`](Self::pitch), [`distance`](Self::distance)
/// and [`target`](Self::target) are where it should be; the camera eases
/// there with [`smoothing`](Self::smoothing). Change them directly, or with
/// [`rotate`](Self::rotate), [`zoom`](Self::zoom), [`pan`](Self::pan) or
/// [`mouse_controls`](Self::mouse_controls), then call
/// [`update`](Self::update) once a frame.
///
/// Kept as a resource while an entity has a
/// [`CameraTarget`](crate::camera::CameraTarget), it is updated by the
/// engine every frame, after everything moved: it circles the entity. Otherwise call
/// [`update`](Self::update) yourself.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d3::OrbitCamera;
///
/// Game::new("Viewer", 800, 600).run_headless_with(1, |ctx| {
///     let mut orbit = OrbitCamera::new(Vec3::ZERO, 10.0);
///     orbit.update(&mut ctx.scene3d.camera, ctx.time.frame_dt());
///     let cam = ctx.scene3d.camera;
///     assert!((cam.position.length() - 10.0).abs() < 1e-4);
///     assert!(cam.forward().dot(-cam.position.normalize()) > 0.9999); // looks at the target
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrbitCamera {
    /// The point it circles and looks at.
    pub target: Vec3,
    /// Turn about +Y, in radians: 0 looks along -Z (from the target's +Z
    /// side); positive circles toward +X. Default 0.
    pub yaw: f32,
    /// Up and down, in radians: negative looks down on the target.
    /// Default -0.5 (about 29° down).
    pub pitch: f32,
    /// How far from the target, in world units. Default 10.
    pub distance: f32,
    /// The lowest pitch. Default -1.5 (about straight down).
    pub min_pitch: f32,
    /// The highest pitch. Default 1.5.
    pub max_pitch: f32,
    /// The closest it comes. Default 1.
    pub min_distance: f32,
    /// The farthest it goes. Default 500.
    pub max_distance: f32,
    /// Radians per pixel dragged, for [`mouse_controls`](Self::mouse_controls).
    /// Default 0.005.
    pub sensitivity: f32,
    /// Half-life of the easing, in seconds (see
    /// [`damp`](crate::camera::damp)). 0 moves at once. Default 0.05.
    pub smoothing: f32,
    /// State: the target the camera is at now.
    #[serde(skip)]
    pub current_target: Vec3,
    /// State: the yaw, pitch and distance the camera is at now.
    #[serde(skip)]
    pub current: Vec3,
    /// State: the target at the last update.
    #[serde(skip)]
    pub last_target: Vec3,
    /// State: the yaw, pitch and distance wanted at the last update.
    #[serde(skip)]
    pub last_goal: Vec3,
    /// State: whether the camera has been placed yet.
    #[serde(skip)]
    pub started: bool,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            yaw: 0.0,
            pitch: -0.5,
            distance: 10.0,
            min_pitch: -PITCH_LIMIT,
            max_pitch: PITCH_LIMIT,
            min_distance: 1.0,
            max_distance: 500.0,
            sensitivity: 0.005,
            smoothing: 0.05,
            current_target: Vec3::ZERO,
            current: Vec3::ZERO,
            last_target: Vec3::ZERO,
            last_goal: Vec3::ZERO,
            started: false,
        }
    }
}

impl OrbitCamera {
    /// Where a stick or the keys want to walk, as the player sees it: along
    /// the ground, relative to the view. `axis` is what
    /// [`Action::move2d`](crate::actions::Action::move2d) gives, with y down
    /// (W is -1). At most 1 long, so a diagonal isn't faster; multiply by
    /// the speed.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let rig = ponko::d3::OrbitCamera::default(); // looks along -Z
    /// let wish = rig.walk_direction(vec2(0.0, -1.0)); // W
    /// assert!(wish.abs_diff_eq(Vec3::NEG_Z, 1e-6));
    /// assert!((rig.walk_direction(vec2(1.0, 1.0)).length() - 1.0).abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn walk_direction(&self, axis: Vec2) -> Vec3 {
        walk_direction(self.yaw, axis)
    }

    /// Moves the points it holds by `-delta` (see `origin::shift`, which
    /// calls it for the rig resource). `current` and `last_goal` are turns
    /// and a distance, not points.
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        for p in [&mut self.target, &mut self.current_target, &mut self.last_target] {
            *p -= delta;
        }
    }

    /// Circling `target` at `distance`, looking down a little.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let orbit = ponko::d3::OrbitCamera::new(vec3(0.0, 1.0, 0.0), 6.0);
    /// # let _ = orbit;
    /// ```
    #[must_use]
    pub fn new(target: Vec3, distance: f32) -> Self {
        Self {
            target,
            distance,
            ..Self::default()
        }
    }

    /// Turns around the target by `yaw` and `pitch` radians (pitch stays
    /// within its limits).
    ///
    /// ```
    /// let mut orbit = ponko::d3::OrbitCamera::default();
    /// orbit.rotate(0.1, 10.0);
    /// assert_eq!(orbit.pitch, orbit.max_pitch);
    /// ```
    pub fn rotate(&mut self, yaw: f32, pitch: f32) {
        self.yaw += yaw;
        self.pitch = clamp_range(self.pitch + pitch, self.min_pitch, self.max_pitch);
    }

    /// Multiplies the distance by `factor` (below 1 comes closer), within
    /// its limits.
    ///
    /// ```
    /// let mut orbit = ponko::d3::OrbitCamera::new(ponko::prelude::Vec3::ZERO, 10.0);
    /// orbit.zoom(0.5);
    /// assert_eq!(orbit.distance, 5.0);
    /// ```
    pub fn zoom(&mut self, factor: f32) {
        if factor > 0.0 && factor.is_finite() {
            self.distance = clamp_range(self.distance * factor, self.min_distance, self.max_distance);
        }
    }

    /// Moves the target by `right` and `up` world units along the view's
    /// right and up axes.
    ///
    /// ```
    /// let mut orbit = ponko::d3::OrbitCamera::default();
    /// orbit.pan(1.0, 0.0);
    /// assert!((orbit.target.x - 1.0).abs() < 1e-6); // yaw 0: right is +X
    /// ```
    pub fn pan(&mut self, right: f32, up: f32) {
        let r = look_rotation(self.yaw, self.pitch);
        self.target += r * Vec3::X * right + r * Vec3::Y * up;
    }

    /// The usual mouse controls: drag with the left button to turn, with
    /// the right or middle button to pan, scroll to zoom. Call it before
    /// [`update`](Self::update).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, orbit: &mut ponko::d3::OrbitCamera) {
    /// if !ctx.ui.wants_pointer() {
    ///     orbit.mouse_controls(&ctx.input);
    /// }
    /// orbit.update(&mut ctx.scene3d.camera, ctx.time.frame_dt());
    /// # }
    /// ```
    pub fn mouse_controls(&mut self, input: &crate::input::Input) {
        use crate::input::MouseButton;
        let delta = input.mouse_delta();
        if input.mouse_down(MouseButton::Left) {
            self.rotate(-delta.x * self.sensitivity, -delta.y * self.sensitivity);
        }
        if input.mouse_down(MouseButton::Right) || input.mouse_down(MouseButton::Middle) {
            // One pixel moves the target about one pixel's width at its distance.
            let per_pixel = self.distance * 0.0015;
            self.pan(-delta.x * per_pixel, delta.y * per_pixel);
        }
        let wheel = input.mouse_wheel().y;
        if wheel != 0.0 {
            self.zoom(0.9f32.powf(wheel));
        }
    }

    /// Eases toward the goal by `dt` seconds and places `camera`. The first
    /// call (or one after [`snap`](Self::snap)) places it at once.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, orbit: &mut ponko::d3::OrbitCamera) {
    /// orbit.update(&mut ctx.scene3d.camera, ctx.time.frame_dt());
    /// # }
    /// ```
    pub fn update(&mut self, camera: &mut Camera3D, dt: f32) {
        self.pitch = clamp_range(self.pitch, self.min_pitch, self.max_pitch);
        self.distance = clamp_range(self.distance, self.min_distance, self.max_distance);
        let goal = Vec3::new(self.yaw, self.pitch, self.distance);
        if !self.started || !self.current.is_finite() || !self.current_target.is_finite() {
            self.started = true;
            self.current = goal;
            self.current_target = self.target;
        } else {
            // The goals moved in a straight line during the step (input
            // comes in over the frame): smooth toward that, exactly.
            self.current = damp_moving(self.current, self.last_goal, goal, self.smoothing, dt);
            self.current_target = damp_moving(self.current_target, self.last_target, self.target, self.smoothing, dt);
        }
        self.last_goal = goal;
        self.last_target = self.target;
        let rotation = look_rotation(self.current.x, self.current.y);
        camera.rotation = rotation;
        camera.position = self.current_target + rotation * Vec3::new(0.0, 0.0, self.current.z);
    }

    /// Jumps to the goal on the next [`update`](Self::update), without
    /// easing.
    ///
    /// ```
    /// let mut orbit = ponko::d3::OrbitCamera::default();
    /// orbit.snap();
    /// # let _ = orbit;
    /// ```
    pub fn snap(&mut self) {
        self.started = false;
    }
}

/// A first-person camera: mouse look with limits on looking up and down,
/// at an eye position you give it every frame (the player's head).
///
/// Turn it with [`look_input`](Self::look_input), place it with
/// [`update`](Self::update), and move the player along
/// [`flat_forward`](Self::flat_forward) and
/// [`flat_right`](Self::flat_right).
///
/// Kept as a resource while an entity has a
/// [`CameraTarget`](crate::camera::CameraTarget), it is updated by the
/// engine every frame, after everything moved: the eye is [`height`](Self::height) above the entity. Otherwise call
/// [`update`](Self::update) yourself.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d3::FirstPersonCamera;
///
/// Game::new("Walk", 800, 600).run_headless_with(1, |ctx| {
///     let mut eyes = FirstPersonCamera::default();
///     eyes.look(vec2(0.0, -100.0)); // the mouse moved up: look up
///     eyes.update(&mut ctx.scene3d.camera, vec3(0.0, 1.7, 0.0), ctx.time.frame_dt());
///     assert!(ctx.scene3d.camera.forward().y > 0.0);
///     assert_eq!(ctx.scene3d.camera.position, vec3(0.0, 1.7, 0.0));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FirstPersonCamera {
    /// Turn about +Y, in radians: 0 looks along -Z, positive turns left.
    pub yaw: f32,
    /// Up and down, in radians: positive looks up. Default 0.
    pub pitch: f32,
    /// The lowest pitch. Default -1.5 (about straight down).
    pub min_pitch: f32,
    /// The highest pitch. Default 1.5.
    pub max_pitch: f32,
    /// Radians per unit of mouse motion. Default 0.0025. The player's own
    /// setting multiplies it ([`LookSettings`](crate::input::LookSettings)).
    pub sensitivity: f32,
    /// How fast a stick pushed to its edge turns the view, in radians per
    /// second: across, and up and down. Default (3.5, 2.5).
    pub stick_speed: Vec2,
    /// Half-life of the turning, in seconds (see
    /// [`damp`](crate::camera::damp)). Default 0: the view turns exactly
    /// with the mouse, as most players expect.
    pub smoothing: f32,
    /// How high above the followed entity's position the eye is, when the
    /// engine feeds the rig (a resource following a
    /// [`CameraTarget`](crate::camera::CameraTarget)). Default 1.6.
    /// [`update`](Self::update) takes the eye itself.
    pub height: f32,
    /// State: the stick's and a kick's.
    #[serde(skip)]
    pub look_state: LookState,
    /// State: the yaw and pitch the camera is at now.
    #[serde(skip)]
    pub current: Vec2,
    /// State: the yaw and pitch wanted at the last update.
    #[serde(skip)]
    pub last_goal: Vec2,
    /// State: whether the camera has been placed yet.
    #[serde(skip)]
    pub started: bool,
}

impl Default for FirstPersonCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            min_pitch: -PITCH_LIMIT,
            max_pitch: PITCH_LIMIT,
            sensitivity: 0.0025,
            stick_speed: STICK_SPEED,
            look_state: LookState::default(),
            smoothing: 0.0,
            height: 1.6,
            current: Vec2::ZERO,
            last_goal: Vec2::ZERO,
            started: false,
        }
    }
}

impl FirstPersonCamera {
    /// Turns straight to the view on the next update, without
    /// [`smoothing`](Self::smoothing).
    ///
    /// ```
    /// let mut eyes = ponko::d3::FirstPersonCamera::default();
    /// eyes.snap();
    /// # let _ = eyes;
    /// ```
    pub fn snap(&mut self) {
        self.started = false;
    }

    /// Where a stick or the keys want to walk, as the player sees it: along
    /// the ground, relative to the view. `axis` is what
    /// [`Action::move2d`](crate::actions::Action::move2d) gives, with y down
    /// (W is -1). At most 1 long, so a diagonal isn't faster; multiply by
    /// the speed.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let rig = ponko::d3::FirstPersonCamera::default(); // looks along -Z
    /// let wish = rig.walk_direction(vec2(0.0, -1.0)); // W
    /// assert!(wish.abs_diff_eq(Vec3::NEG_Z, 1e-6));
    /// assert!((rig.walk_direction(vec2(1.0, 1.0)).length() - 1.0).abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn walk_direction(&self, axis: Vec2) -> Vec3 {
        walk_direction(self.yaw, axis)
    }

    /// Level forward (the way the view faces, along the ground), for
    /// walking.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let eyes = ponko::d3::FirstPersonCamera::default();
    /// assert!(eyes.flat_forward().abs_diff_eq(Vec3::NEG_Z, 1e-6));
    /// ```
    #[must_use]
    pub fn flat_forward(&self) -> Vec3 {
        flat_axes(self.yaw).0
    }

    /// Level right, for strafing.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let eyes = ponko::d3::FirstPersonCamera::default();
    /// assert!(eyes.flat_right().abs_diff_eq(Vec3::X, 1e-6));
    /// ```
    #[must_use]
    pub fn flat_right(&self) -> Vec3 {
        flat_axes(self.yaw).1
    }

    /// Places `camera` at `eye`, turned toward the current view, easing
    /// the turn by `dt` seconds of [`smoothing`](Self::smoothing).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, eyes: &mut ponko::d3::FirstPersonCamera, head: Vec3) {
    /// eyes.update(&mut ctx.scene3d.camera, head, ctx.time.frame_dt());
    /// # }
    /// ```
    pub fn update(&mut self, camera: &mut Camera3D, eye: Vec3, dt: f32) {
        self.settle(dt);
        self.pitch = clamp_range(self.pitch, self.min_pitch, self.max_pitch);
        let goal = Vec2::new(self.yaw, self.pitch);
        if !self.started || !self.current.is_finite() {
            self.started = true;
            self.current = goal;
        } else {
            self.current = damp_moving(self.current, self.last_goal, goal, self.smoothing, dt);
        }
        self.last_goal = goal;
        camera.position = eye;
        camera.rotation = look_rotation(self.current.x, self.current.y);
    }
}

/// How a [`ThirdPersonCamera`] comes round behind its target by itself:
/// its [`behind`](ThirdPersonCamera::behind). For a controller, a phone, a
/// kart or a horse.
///
/// The default is for a character: gently, some time after the player last
/// looked around, towards where it runs. A character that runs towards the
/// camera keeps running towards it.
///
/// ```
/// use ponko::d3::{Behind, ThirdPersonCamera};
/// let mut rig = ThirdPersonCamera::default();
/// rig.behind = Some(Behind::default());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Behind {
    /// Half-life of the turn, in seconds. Default 0.6; a vehicle's 0.25.
    pub half_life: f32,
    /// How long after the player looked around it waits, in seconds.
    /// Default 1.5; a vehicle's 1.
    pub delay: f32,
    /// How fast the target has to be, in world units per second along the
    /// ground. Default 1; a vehicle's 2.
    pub min_speed: f32,
    /// It turns to where the target's front is (a vehicle) instead of to
    /// where it moves. Backing up for a second at more than 3 units per
    /// second it looks back. Default false.
    pub front: bool,
    /// The pitch it returns to, in radians. Default `None`: as the player
    /// left it. A vehicle's -0.25.
    pub pitch: Option<f32>,
    /// How far ahead of the target it looks at [`top_speed`](Self::top_speed),
    /// in world units, and less when slower. Default 0; a vehicle's 1.5.
    pub lead: f32,
    /// How much wider it sees at [`top_speed`](Self::top_speed), in radians,
    /// and less when slower. Default 0; a vehicle's is 8 degrees.
    pub fov_kick: f32,
    /// The speed for [`lead`](Self::lead) and [`fov_kick`](Self::fov_kick),
    /// in world units per second. Default 8; a vehicle's 30.
    pub top_speed: f32,
}

impl Default for Behind {
    fn default() -> Self {
        Self {
            half_life: 0.6,
            delay: 1.5,
            min_speed: 1.0,
            front: false,
            pitch: None,
            lead: 0.0,
            fov_kick: 0.0,
            top_speed: 8.0,
        }
    }
}

impl Behind {
    /// For cars, karts, boats and horses: sooner and faster, to where the
    /// target's front is, a little ahead of it and wider at speed.
    ///
    /// ```
    /// use ponko::d3::{Behind, ThirdPersonCamera};
    /// let mut rig = ThirdPersonCamera::default();
    /// (rig.behind, rig.distance) = (Some(Behind::vehicle()), 7.0);
    /// ```
    #[must_use]
    pub fn vehicle() -> Self {
        Self {
            half_life: 0.25,
            delay: 1.0,
            min_speed: 2.0,
            front: true,
            pitch: Some(-0.25),
            lead: 1.5,
            fov_kick: 8f32.to_radians(),
            top_speed: 30.0,
        }
    }
}

/// What a [`ThirdPersonCamera`] remembers of coming round: its state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BehindState {
    /// How long a vehicle has been backing up, in seconds.
    pub backing: f32,
    /// The yaw it turned to at the last update; NaN: it didn't.
    pub last_yaw: f32,
    /// How far ahead of the target it looks now.
    pub lead: Vec3,
    /// How much wider the view is for the speed, in radians.
    pub wider: f32,
    /// The camera's field of view it left at the last update.
    pub fov: f32,
    /// Where the target was then.
    pub last_target: Vec3,
}

/// The target is somewhere else when it is this much farther on at once.
const JUMP: f32 = 20.0;
/// A character that runs this close to the direction of the camera doesn't
/// turn it: 40 degrees.
const TOWARDS: f32 = 0.698;
/// Up to here it turns with all its strength; from here to there with less
/// and less.
const AHEAD: f32 = std::f32::consts::FRAC_PI_4;
/// Backing up faster than this for this long, a vehicle looks back.
const BACKING_SPEED: f32 = 3.0;
const BACKING_TIME: f32 = 1.0;
/// Half-life of the lead and the wider view, in seconds.
const SPEED_SMOOTHING: f32 = 0.25;

/// `angle` as one from -pi to pi.
fn wrap(angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (angle + PI).rem_euclid(TAU) - PI
}

/// The yaw that looks along `v` on the ground.
fn yaw_of(v: Vec3) -> f32 {
    (-v.x).atan2(-v.z)
}

/// A third-person camera behind a character: it orbits a pivot above the
/// character's position (turned by [`look_input`](Self::look_input)), follows it
/// smoothly, and comes in closer when a wall is between the camera and the
/// character, so the character stays in view.
///
/// With [`behind`](Self::behind) it comes round behind the character by
/// itself.
///
/// Every frame, after the character moved, call
/// [`update`](Self::update) (no collision),
/// [`update_with`](Self::update_with) (your own obstacle test), or
/// `update_with_physics` (feature `physics3d`: a sphere cast against
/// the 3D physics colliders).
///
/// Kept as a resource while an entity has a
/// [`CameraTarget`](crate::camera::CameraTarget), it is updated by the
/// engine every frame, after everything moved: it follows the entity, kept
/// out of the 3D physics' walls (feature `physics3d`): whatever is fixed or
/// moved by the game, such as floors and doors. Characters, dynamic bodies
/// and what hangs on the entity itself or on one of those pass behind it
/// without moving it; `walls` and `stopped_by_bodies` change that.
/// Otherwise call [`update`](Self::update) yourself.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d3::ThirdPersonCamera;
///
/// Game::new("Adventure", 800, 600).run_headless_with(1, |ctx| {
///     let mut rig = ThirdPersonCamera::default();
///     let hero = vec3(0.0, 0.0, 0.0);
///     // A wall 2 units behind the pivot: the camera comes in to it.
///     rig.update_with(&mut ctx.scene3d.camera, hero, ctx.time.frame_dt(), |_from, _dir, max| (max > 2.0).then_some(2.0));
///     assert!((ctx.scene3d.camera.position.distance(rig.pivot()) - 2.0).abs() < 1e-4);
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThirdPersonCamera {
    /// Turn about +Y, in radians: 0 looks along -Z (the camera behind a
    /// character facing -Z), positive turns left.
    pub yaw: f32,
    /// Up and down, in radians: negative looks down on the character.
    /// Default -0.3.
    pub pitch: f32,
    /// How far behind the pivot the camera wants to be. Default 5.
    pub distance: f32,
    /// How high above the target's position the pivot is (the head, or
    /// the shoulders). Default 1.5.
    pub height: f32,
    /// How far right of the pivot the camera sits (over the shoulder;
    /// negative is the left shoulder). Beside a wall, and where that leaves
    /// more room behind, it is closer to the head. Default 0.
    pub shoulder: f32,
    /// The lowest pitch. Default -1.2.
    pub min_pitch: f32,
    /// The highest pitch. Default 0.8.
    pub max_pitch: f32,
    /// Radians per unit of mouse motion. Default 0.0025. The player's own
    /// setting multiplies it ([`LookSettings`](crate::input::LookSettings)).
    pub sensitivity: f32,
    /// How fast a stick pushed to its edge turns the view, in radians per
    /// second: across, and up and down. Default (3.5, 2.5).
    pub stick_speed: Vec2,
    /// Comes round behind the target by itself while it moves, for
    /// [`follow`](Self::follow) and a rig the engine updates. Default
    /// `None`: only the player turns it.
    pub behind: Option<Behind>,
    /// Half-life of following the target, in seconds (see
    /// [`damp`](crate::camera::damp)). 0 sticks to it. Default 0.05.
    pub follow_smoothing: f32,
    /// The camera's size against walls, in world units: it stays this far
    /// from them. Default 0.2. Keep it below the target's own radius, or a
    /// target that touches a wall leaves it no room.
    pub collision_radius: f32,
    /// Half-life of moving back out once a wall is gone, in seconds (it
    /// comes in at once). Default 0.2.
    pub recover_smoothing: f32,
    /// With the target's back to a wall there is no room behind it: the
    /// camera rises this far instead, in world units, and looks down over
    /// the target's head. It starts when a wall is a quarter more than this
    /// away. Default 1.2; 0 stays at the pivot, inside the head. Not with a
    /// [`shoulder`](Self::shoulder), whose crosshair has to hold still.
    pub over_head: f32,
    /// The collision layers that stop the camera while the engine updates
    /// it (see [`CameraTarget`](crate::camera::CameraTarget)): all of them
    /// by default. Name them to let it through the others, such as leaves
    /// and glass: `rig.walls = ["wall", "ground"].into()`.
    #[cfg(feature = "physics3d")]
    pub walls: crate::collision::SeenLayers,
    /// Whether characters and dynamic bodies on those layers stop it as
    /// well, while the engine updates it. Default false: an enemy running
    /// past behind the hero doesn't move the picture.
    #[cfg(feature = "physics3d")]
    pub stopped_by_bodies: bool,
    /// Nearer than this to the target, from its position up to the pivot,
    /// the camera would look out from inside its head: the target and what
    /// hangs on it aren't drawn then, only their shadows. For a rig the
    /// engine updates (see [`CameraTarget`](crate::camera::CameraTarget)),
    /// in world units, at most half of [`distance`](Self::distance).
    /// Default 0.9, for a person's head; a big helmet needs more. 0 always
    /// draws it.
    pub hide_within: f32,
    /// The trees of a [`ScatterFile`](crate::terrain::ScatterFile) stop the
    /// camera with their trunks only. A crown between it and the target is
    /// faded to this share of its pixels, while the engine updates the rig.
    /// Default 0.2; 0 takes it away, 1 leaves it whole.
    pub fade_between: f32,
    /// State: whether the target is too near to be drawn now.
    #[serde(skip)]
    pub target_hidden: bool,
    /// State: the stick's and a kick's.
    #[serde(skip)]
    pub look_state: LookState,
    /// State: of coming round.
    #[serde(skip)]
    pub behind_state: BehindState,
    /// State: the pivot the camera turns around now.
    #[serde(skip)]
    pub current_pivot: Vec3,
    /// State: how far from the pivot the camera is now (less than
    /// `distance` near walls).
    #[serde(skip)]
    pub current_distance: f32,
    /// State: the pivot wanted at the last update.
    #[serde(skip)]
    pub last_pivot: Vec3,
    /// State: how much closer to the head than
    /// [`shoulder`](Self::shoulder) the camera is now, for a wall.
    #[serde(skip)]
    pub shoulder_in: f32,
    /// State: how far the camera has risen now ([`over_head`](Self::over_head)).
    #[serde(skip)]
    pub raised: f32,
    /// State: whether the camera has been placed yet.
    #[serde(skip)]
    pub started: bool,
}

impl Default for ThirdPersonCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: -0.3,
            distance: 5.0,
            height: 1.5,
            shoulder: 0.0,
            min_pitch: -1.2,
            max_pitch: 0.8,
            sensitivity: 0.0025,
            stick_speed: STICK_SPEED,
            look_state: LookState::default(),
            behind: None,
            behind_state: BehindState::default(),
            follow_smoothing: 0.05,
            collision_radius: 0.2,
            recover_smoothing: 0.2,
            over_head: 1.2,
            hide_within: 0.9,
            fade_between: 0.2,
            target_hidden: false,
            #[cfg(feature = "physics3d")]
            walls: crate::collision::SeenLayers::ALL,
            #[cfg(feature = "physics3d")]
            stopped_by_bodies: false,
            current_pivot: Vec3::ZERO,
            current_distance: 0.0,
            last_pivot: Vec3::ZERO,
            shoulder_in: 0.0,
            raised: 0.0,
            started: false,
        }
    }
}

/// How steeply it looks down over the head of its target, with a wall behind.
const OVER_HEAD_PITCH: f32 = -0.75;
/// Half-life of rising there and coming down.
const RAISE_SMOOTHING: f32 = 0.06;

impl ThirdPersonCamera {
    /// Moves the points it holds by `-delta` (see `origin::shift`, which
    /// calls it for the rig resource).
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        self.current_pivot -= delta;
        self.last_pivot -= delta;
        self.behind_state.last_target -= delta;
    }

    /// Goes to the target on the next update at once, instead of following
    /// smoothly (a respawn, a cut). It looks the same way as before;
    /// [`face`](Self::face) turns it as well.
    ///
    /// ```
    /// let mut rig = ponko::d3::ThirdPersonCamera::default();
    /// rig.snap();
    /// # let _ = rig;
    /// ```
    pub fn snap(&mut self) {
        self.started = false;
    }

    /// Where a stick or the keys want to walk, as the player sees it: along
    /// the ground, relative to the view. `axis` is what
    /// [`Action::move2d`](crate::actions::Action::move2d) gives, with y down
    /// (W is -1). At most 1 long, so a diagonal isn't faster; multiply by
    /// the speed.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let rig = ponko::d3::ThirdPersonCamera::default(); // looks along -Z
    /// let wish = rig.walk_direction(vec2(0.0, -1.0)); // W
    /// assert!(wish.abs_diff_eq(Vec3::NEG_Z, 1e-6));
    /// assert!((rig.walk_direction(vec2(1.0, 1.0)).length() - 1.0).abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn walk_direction(&self, axis: Vec2) -> Vec3 {
        walk_direction(self.yaw, axis)
    }

    /// Level forward (the way the camera faces, along the ground): move
    /// the character this way for "forward".
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let rig = ponko::d3::ThirdPersonCamera::default();
    /// assert!(rig.flat_forward().abs_diff_eq(Vec3::NEG_Z, 1e-6));
    /// ```
    #[must_use]
    pub fn flat_forward(&self) -> Vec3 {
        flat_axes(self.yaw).0
    }

    /// Level right, for strafing.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let rig = ponko::d3::ThirdPersonCamera::default();
    /// assert!(rig.flat_right().abs_diff_eq(Vec3::X, 1e-6));
    /// ```
    #[must_use]
    pub fn flat_right(&self) -> Vec3 {
        flat_axes(self.yaw).1
    }

    /// The point the camera turns around and looks past now: the followed
    /// pivot, moved to the shoulder as far as walls let it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let rig = ponko::d3::ThirdPersonCamera::default();
    /// let _ = rig.pivot();
    /// ```
    #[must_use]
    pub fn pivot(&self) -> Vec3 {
        self.beside(self.shoulder.abs() - self.shoulder_in)
    }

    /// The point `far` from the head to the shoulder's side.
    fn beside(&self, far: f32) -> Vec3 {
        let side = look_rotation(self.yaw, self.pitch) * Vec3::X * self.shoulder.signum();
        self.current_pivot + side * far.max(0.0)
    }

    /// How far to the shoulder's side the camera can go: no farther than a
    /// wall there, and not where it would have less room behind than from
    /// closer to the head (up to `want`).
    fn shoulder_room(&self, want: f32, obstacle: &mut impl FnMut(Vec3, Vec3, f32) -> Option<f32>) -> f32 {
        let wide = self.shoulder.abs();
        let rotation = look_rotation(self.yaw, self.pitch);
        let side = rotation * Vec3::X * self.shoulder.signum();
        let side_room = obstacle(self.current_pivot, side, wide).map_or(wide, |d| (d - SIDE_GAP).clamp(0.0, wide));
        let mut behind = |far: f32| {
            let room = obstacle(self.beside(far), rotation * Vec3::Z, want);
            room.map_or(want, |d| d.clamp(0.0, want))
        };
        if side_room == 0.0 || behind(side_room) >= want {
            return side_room;
        }
        let enough = behind(0.0) - SIDE_GAP;
        if behind(side_room) >= enough {
            return side_room;
        }
        // The farthest that keeps the room there is at the head.
        let (mut good, mut bad) = (0.0, side_room);
        for _ in 0..4 {
            let middle = (good + bad) * 0.5;
            if behind(middle) >= enough {
                good = middle;
            } else {
                bad = middle;
            }
        }
        good
    }

    /// Follows `target` (the character's position) by `dt` seconds and
    /// places `camera`, without checking for walls.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, rig: &mut ponko::d3::ThirdPersonCamera, hero: Vec3) {
    /// rig.update(&mut ctx.scene3d.camera, hero, ctx.time.frame_dt());
    /// # }
    /// ```
    pub fn update(&mut self, camera: &mut Camera3D, target: Vec3, dt: f32) {
        self.update_with(camera, target, dt, |_, _, _| None);
    }

    /// [`update`](Self::update), asking `obstacle(from, direction,
    /// max_distance)` how far the camera can go from a point along
    /// `direction` (a unit vector) before it touches something: `None` if
    /// nothing is within `max_distance`. It is asked for the way back, and
    /// with a [`shoulder`](Self::shoulder) first for the way to the side; a
    /// few times each beside a wall. A sphere cast of
    /// [`collision_radius`](Self::collision_radius) answers it exactly; a
    /// ray cast's distance minus the radius is close.
    ///
    /// The camera comes in to a wall at once, and moves back out with
    /// [`recover_smoothing`](Self::recover_smoothing).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, rig: &mut ponko::d3::ThirdPersonCamera, hero: Vec3) {
    /// // A ceiling-free room 8 units deep: no farther than its back wall at z = 4.
    /// rig.update_with(&mut ctx.scene3d.camera, hero, ctx.time.frame_dt(), |from, dir, max| {
    ///     (dir.z > 0.0).then(|| (4.0 - from.z) / dir.z).filter(|&d| d < max)
    /// });
    /// # }
    /// ```
    pub fn update_with(
        &mut self,
        camera: &mut Camera3D,
        target: Vec3,
        dt: f32,
        mut obstacle: impl FnMut(Vec3, Vec3, f32) -> Option<f32>,
    ) {
        self.settle(dt);
        self.pitch = clamp_range(self.pitch, self.min_pitch, self.max_pitch);
        let want_pivot = target + Vec3::Y * self.height;
        let first = !self.started || !self.current_pivot.is_finite() || !self.current_distance.is_finite();
        if first {
            self.current_pivot = want_pivot;
        } else {
            self.current_pivot = damp_moving(
                self.current_pivot,
                self.last_pivot,
                want_pivot,
                self.follow_smoothing,
                dt,
            );
        }
        self.last_pivot = want_pivot;
        let rotation = look_rotation(self.yaw, self.pitch);
        let back = rotation * Vec3::Z;
        let want = self.distance.max(0.0);
        let short = if self.shoulder.abs() > 0.0 {
            self.shoulder.abs() - self.shoulder_room(want, &mut obstacle)
        } else {
            0.0
        };
        self.shoulder_in = if first || short > self.shoulder_in || !self.shoulder_in.is_finite() {
            short
        } else {
            super::damp::damp(self.shoulder_in, short, self.recover_smoothing, dt)
        };
        let pivot = self.pivot();
        let free = obstacle(pivot, back, want).map_or(want, |d| d.clamp(0.0, want));
        if first || free < self.current_distance {
            self.current_distance = free;
        } else {
            self.current_distance = super::damp::damp(self.current_distance, free, self.recover_smoothing, dt);
        }
        self.started = true;
        self.raise(pivot, back, first, dt, &mut obstacle);
        if self.raised < 1e-3 {
            camera.rotation = rotation;
            camera.position = pivot + back * self.current_distance;
            return;
        }
        let pivot = pivot + Vec3::Y * self.raised;
        let room = self.current_distance;
        let room = obstacle(pivot, back, room).map_or(room, |d| d.clamp(0.0, room));
        // Down over the head, unless it looks down more steeply anyway.
        let down = OVER_HEAD_PITCH.min(self.pitch) - self.pitch;
        camera.rotation = look_rotation(self.yaw, self.pitch + down * self.raised / self.over_head);
        camera.position = pivot + back * room;
    }

    /// Whether the camera at `camera` is too near the target standing at
    /// `feet` to draw it ([`hide_within`](Self::hide_within)).
    pub(crate) fn hides_target(&mut self, camera: Vec3, feet: Vec3) -> bool {
        let up = self.current_pivot - feet;
        let along = (camera - feet).dot(up) / up.length_squared().max(1e-6);
        let away = camera.distance(feet + up * along.clamp(0.0, 1.0));
        // A little farther to come back, or it would flicker at the edge.
        let edge = if self.target_hidden { 1.15 } else { 1.0 };
        self.target_hidden = away < self.hide_within.min(self.distance * 0.5) * edge;
        self.target_hidden
    }

    /// Goes up for a wall right behind the target, and down again.
    fn raise(
        &mut self,
        pivot: Vec3,
        back: Vec3,
        first: bool,
        dt: f32,
        obstacle: &mut impl FnMut(Vec3, Vec3, f32) -> Option<f32>,
    ) {
        let near = self.over_head * 1.25;
        let cramped = near > 0.0 && self.shoulder == 0.0 && self.current_distance < near.min(self.distance);
        // The floor doesn't count, under a camera that looks up.
        let flat = Vec3::new(back.x, 0.0, back.z).normalize_or_zero();
        let mut want = 0.0;
        if cramped && obstacle(pivot, flat, near).is_some() {
            // All the way at half of that: any lower the head fills the view.
            want = self.over_head * (2.0 - 2.0 * self.current_distance / near).min(1.0);
            // Below the ceiling.
            want = obstacle(pivot, Vec3::Y, want).map_or(want, |d| d.clamp(0.0, want));
        }
        self.raised = if first || !self.raised.is_finite() {
            want
        } else {
            super::damp::damp(self.raised, want, RAISE_SMOOTHING, dt)
        };
    }

    /// Looks along `yaw` now, from right behind the target: after a door, a
    /// respawn.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut rig = ponko::d3::ThirdPersonCamera::default();
    /// rig.face(std::f32::consts::PI);
    /// assert!(rig.flat_forward().abs_diff_eq(Vec3::Z, 1e-6));
    /// ```
    pub fn face(&mut self, yaw: f32) {
        self.yaw = yaw;
        self.behind_state.backing = 0.0;
        self.snap();
    }

    /// [`update`](Self::update) for a target that moves at `velocity`, and
    /// comes round [`behind`](Self::behind) it. A target that is suddenly
    /// more than 20 units away is cut to.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, rig: &mut ponko::d3::ThirdPersonCamera, car: &ponko::d3::Transform, velocity: Vec3) {
    /// rig.follow(&mut ctx.scene3d.camera, car, velocity, ctx.time.frame_dt());
    /// # }
    /// ```
    pub fn follow(&mut self, camera: &mut Camera3D, target: &crate::d3::Transform, velocity: Vec3, dt: f32) {
        self.follow_with(camera, target, velocity, dt, |_, _, _| None);
    }

    /// [`follow`](Self::follow), kept out of walls as
    /// [`update_with`](Self::update_with) does it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, rig: &mut ponko::d3::ThirdPersonCamera, car: &ponko::d3::Transform, velocity: Vec3) {
    /// let ceiling = |from: Vec3, dir: Vec3, max: f32| Some((4.0 - from.y) / dir.y).filter(|d| (0.0..max).contains(d));
    /// rig.follow_with(&mut ctx.scene3d.camera, car, velocity, ctx.time.frame_dt(), ceiling);
    /// # }
    /// ```
    pub fn follow_with(
        &mut self,
        camera: &mut Camera3D,
        target: &crate::d3::Transform,
        velocity: Vec3,
        dt: f32,
        obstacle: impl FnMut(Vec3, Vec3, f32) -> Option<f32>,
    ) {
        let at = target.position;
        let jumped = self.started && at.distance(self.behind_state.last_target) > JUMP;
        if jumped {
            self.snap();
        }
        self.behind_state.last_target = at;
        let flat = velocity.with_y(0.0);
        let flat = if jumped || !flat.is_finite() { Vec3::ZERO } else { flat };
        let behind = self.behind;
        if let Some(b) = behind {
            self.come_round(b, target.forward(), flat, dt);
        }
        let (ahead, wider) = behind.map_or((Vec3::ZERO, 0.0), |b| {
            let part = (flat.length() / b.top_speed.max(1e-3)).min(1.0);
            (flat.normalize_or_zero() * b.lead * part, b.fov_kick * part)
        });
        let first = !self.started;
        let state = &mut self.behind_state;
        let half_life = if first { 0.0 } else { SPEED_SMOOTHING };
        state.lead = super::damp::damp(state.lead, ahead, half_life, dt);
        // The game's own field of view, also when it changed it since.
        let own = if camera.fov_y == state.fov {
            state.fov - state.wider
        } else {
            camera.fov_y
        };
        state.wider = super::damp::damp(state.wider, wider, half_life, dt);
        camera.fov_y = own + state.wider;
        state.fov = camera.fov_y;
        let ahead = state.lead;
        self.update_with(camera, at + ahead, dt, obstacle);
    }

    /// Turns towards where `b` wants it by `dt` seconds, for a target that
    /// faces `front` and moves at `flat` along the ground.
    fn come_round(&mut self, b: Behind, front: Vec3, flat: Vec3, dt: f32) {
        let last = std::mem::replace(&mut self.behind_state.last_yaw, f32::NAN);
        let forward = flat.dot(front.with_y(0.0).normalize_or_zero());
        let backing = &mut self.behind_state.backing;
        if forward < -BACKING_SPEED {
            *backing += dt.max(0.0);
        } else if forward > -0.5 {
            *backing = 0.0;
        }
        let looks_back = *backing >= BACKING_TIME;
        if self.look_state.still < b.delay || flat.length() < b.min_speed || dt.is_nan() || dt <= 0.0 {
            return;
        }
        let (want, strength) = if b.front {
            (yaw_of(if looks_back { -front } else { front }), 1.0)
        } else {
            // "Back" is towards the camera, wherever that is: turning to it
            // would never end. So the more it runs that way, the less.
            let want = yaw_of(flat);
            let off = wrap(want - self.yaw).abs();
            let most = std::f32::consts::PI - TOWARDS;
            (want, ((most - off) / (most - AHEAD)).clamp(0.0, 1.0))
        };
        if strength <= 0.0 {
            return;
        }
        let goal = self.yaw + wrap(want - self.yaw);
        // It turned to `last` a frame ago: the way from there to here is
        // smoothed as the way it is, the same at every frame rate.
        let from = if last.is_finite() {
            goal - wrap(want - last)
        } else {
            goal
        };
        self.yaw = damp_moving(self.yaw, from, goal, b.half_life / strength, dt);
        self.behind_state.last_yaw = want;
        if let Some(pitch) = b.pitch {
            self.pitch = super::damp::damp(self.pitch, pitch, b.half_life, dt);
        }
    }

    /// [`update`](Self::update), keeping the camera out of the 3D physics
    /// colliders: a sphere of [`collision_radius`](Self::collision_radius)
    /// cast from the pivot. Give the character's entity in `filter` (with
    /// [`QueryFilter::exclude`](crate::d3::QueryFilter::exclude)) so its
    /// own collider doesn't count. The filter alone says what counts here;
    /// [`walls`](Self::walls) and
    /// [`stopped_by_bodies`](Self::stopped_by_bodies) are for a rig the
    /// engine updates.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d3::{Collider, QueryFilter, RigidBody, ThirdPersonCamera, Transform};
    ///
    /// fn camera(ctx: &mut Ctx) {
    ///     let mut rig = ThirdPersonCamera::default();
    ///     rig.pitch = 0.0;
    ///     let hero = Vec3::ZERO;
    ///     rig.update_with_physics(&mut ctx.scene3d.camera, hero, &ctx.physics3d, QueryFilter::default(), 0.0);
    ///     // Short of the wall, not 5 units back inside it.
    ///     assert!(ctx.scene3d.camera.position.z <= 3.0 - rig.collision_radius + 1e-3);
    /// }
    /// Game::new("Cave", 800, 600).physics3d(Vec3::ZERO).sim_system(camera).run_headless_with(2, |ctx| {
    ///     // A wall whose near face is 3 units behind the hero.
    ///     let at = Transform::at(vec3(0.0, 0.0, 3.5));
    ///     ctx.world.spawn((at, RigidBody::fixed(), Collider::cuboid(vec3(20.0, 20.0, 1.0))));
    /// });
    /// ```
    #[cfg(feature = "physics3d")]
    pub fn update_with_physics(
        &mut self,
        camera: &mut Camera3D,
        target: Vec3,
        physics: &crate::d3::Physics,
        filter: crate::d3::QueryFilter,
        dt: f32,
    ) {
        let radius = self.collision_radius.max(0.0);
        self.update_with(camera, target, dt, |from, dir, max| {
            if radius > 0.0 {
                physics.cast_sphere(from, radius, dir, max, filter).map(|h| h.distance)
            } else {
                physics.cast_ray(from, dir, max, filter).map(|h| h.distance)
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    fn cam() -> Camera3D {
        Camera3D::new(Vec2::new(800.0, 600.0))
    }

    fn steps(hz: f32, seconds: f32) -> usize {
        (seconds * hz).round() as usize
    }

    #[test]
    fn orbit_looks_at_its_target_from_its_distance() {
        let mut c = cam();
        let mut o = OrbitCamera::new(Vec3::new(1.0, 2.0, 3.0), 7.0);
        o.yaw = 0.8;
        o.update(&mut c, 1.0 / 60.0);
        assert!((c.position.distance(o.target) - 7.0).abs() < 1e-4);
        assert!(c.forward().dot((o.target - c.position).normalize()) > 0.99999);
        assert!(c.position.y > o.target.y, "pitch -0.5 is above the target");
    }

    #[test]
    fn an_origin_shift_leaves_the_orbit_picture_as_it_was() {
        let delta = Vec3::new(4096.0, 512.0, -4096.0);
        let (mut c, mut shifted_c) = (cam(), cam());
        let mut o = OrbitCamera::new(Vec3::new(5000.0, 0.0, 0.0), 10.0);
        o.smoothing = 0.2;
        o.update(&mut c, 0.016);
        // In the middle of an eased turn, zoom and move.
        o.rotate(1.0, 0.3);
        o.distance = 20.0;
        o.target.x += 8.0;
        o.update(&mut c, 0.05);
        let mut shifted = o;
        shifted.shift_origin(delta);
        for _ in 0..3 {
            o.update(&mut c, 0.05);
            shifted.update(&mut shifted_c, 0.05);
            assert!(
                shifted_c.position.abs_diff_eq(c.position - delta, 0.01),
                "{}",
                shifted_c.position
            );
            assert_eq!(shifted_c.rotation, c.rotation);
        }
    }

    #[test]
    fn orbit_keeps_its_limits() {
        let mut o = OrbitCamera::default();
        o.zoom(1e6);
        assert_eq!(o.distance, o.max_distance);
        o.zoom(1e-9);
        assert_eq!(o.distance, o.min_distance);
        o.rotate(0.0, -10.0);
        assert_eq!(o.pitch, o.min_pitch);
        // Limits apply to values set directly too, on update.
        o.pitch = 5.0;
        o.distance = -3.0;
        o.update(&mut cam(), 0.016);
        assert_eq!((o.pitch, o.distance), (o.max_pitch, o.min_distance));
    }

    #[test]
    fn orbit_easing_is_frame_rate_independent() {
        let mut ends = Vec::new();
        for hz in [30.0, 60.0, 144.0] {
            let mut c = cam();
            let mut o = OrbitCamera::new(Vec3::ZERO, 10.0);
            o.smoothing = 0.2;
            o.update(&mut c, 0.0);
            // The same turn, approach and move, spread over the frames of
            // 0.5 s; looked at mid-way.
            let n = steps(hz, 0.5);
            for _ in 0..steps(hz, 1.0 / 3.0) {
                o.rotate(1.0 / n as f32, 0.3 / n as f32);
                o.distance -= 5.0 / n as f32;
                o.target += Vec3::new(2.0, 0.0, -1.0) / n as f32;
                o.update(&mut c, 1.0 / hz);
            }
            ends.push((c.position, c.rotation));
        }
        for (p, r) in &ends[1..] {
            assert!(p.abs_diff_eq(ends[0].0, 1e-3), "{p} vs {}", ends[0].0);
            assert!(r.abs_diff_eq(ends[0].1, 1e-4));
        }
    }

    #[test]
    fn first_person_looks_where_the_mouse_turns_it_and_stops_at_the_limits() {
        let mut c = cam();
        let mut f = FirstPersonCamera::default();
        f.look(Vec2::new(100.0, 0.0)); // right
        f.update(&mut c, Vec3::new(0.0, 1.7, 0.0), 0.016);
        assert!(c.forward().x > 0.2, "{}", c.forward());
        assert!(f.flat_right().z > 0.2, "right turned with the view");
        f.look(Vec2::new(0.0, -1e6)); // far up
        assert_eq!(f.pitch, f.max_pitch);
        f.update(&mut c, Vec3::ZERO, 0.016);
        assert!(c.forward().y < 1.0 && c.forward().y > 0.99);
        assert_eq!(f.flat_forward().y, 0.0);
    }

    #[test]
    fn first_person_turning_is_frame_rate_independent() {
        let mut ends = Vec::new();
        for hz in [30.0, 60.0, 144.0] {
            let mut c = cam();
            let mut f = FirstPersonCamera {
                smoothing: 0.05,
                ..FirstPersonCamera::default()
            };
            f.update(&mut c, Vec3::ZERO, 0.0);
            // The same mouse motion, spread over the frames of 0.5 s;
            // looked at mid-turn.
            let n = steps(hz, 0.5);
            for _ in 0..steps(hz, 1.0 / 3.0) {
                f.look(Vec2::new(400.0, 100.0) / n as f32);
                f.update(&mut c, Vec3::ZERO, 1.0 / hz);
            }
            ends.push(c.rotation);
        }
        for r in &ends[1..] {
            assert!(r.abs_diff_eq(ends[0], 1e-5), "{r} vs {}", ends[0]);
        }
    }

    #[test]
    fn third_person_stays_behind_and_above_the_target() {
        let mut c = cam();
        let mut t = ThirdPersonCamera::default();
        t.update(&mut c, Vec3::new(5.0, 0.0, 0.0), 0.016);
        assert!((c.position.distance(Vec3::new(5.0, 1.5, 0.0)) - 5.0).abs() < 1e-4);
        assert!(
            c.position.z > 0.0 && c.position.y > 1.5,
            "behind (+Z) and above: {}",
            c.position
        );
        assert!(c.forward().dot((Vec3::new(5.0, 1.5, 0.0) - c.position).normalize()) > 0.99999);
    }

    #[test]
    fn third_person_comes_in_at_once_at_a_wall_and_eases_back_out() {
        let mut c = cam();
        let mut t = ThirdPersonCamera::default();
        t.update(&mut c, Vec3::ZERO, 0.016);
        let wall = |_: Vec3, _: Vec3, max: f32| (max > 1.5).then_some(1.5);
        t.update_with(&mut c, Vec3::ZERO, 0.016, wall);
        assert!((t.current_distance - 1.5).abs() < 1e-6, "pulled in at once");
        assert!((c.position.distance(t.pivot()) - 1.5).abs() < 1e-4);
        t.update(&mut c, Vec3::ZERO, t.recover_smoothing);
        assert!(
            (t.current_distance - 3.25).abs() < 1e-3,
            "half way back out after one half-life: {}",
            t.current_distance
        );
    }

    /// A wall whose face is the line through `at` facing `normal`, asked as
    /// a ball of radius 0.2 would.
    fn flat_wall(at: Vec3, normal: Vec3) -> impl Fn(Vec3, Vec3, f32) -> Option<f32> {
        move |from, dir, max| {
            let gap = (from - at).dot(normal) - 0.2;
            let speed = -dir.dot(normal);
            if gap <= 0.0 {
                return Some(0.0);
            }
            (speed > 1e-6).then(|| gap / speed).filter(|&d| d < max)
        }
    }

    #[test]
    fn a_wall_beside_the_shoulder_pushes_the_camera_to_the_head() {
        for side in [1.0, -1.0] {
            let mut c = cam();
            let mut t = ThirdPersonCamera {
                shoulder: 0.5 * side,
                pitch: 0.0,
                ..ThirdPersonCamera::default()
            };
            t.update(&mut c, Vec3::ZERO, 0.016);
            assert!((c.position.x - 0.5 * side).abs() < 1e-6);
            let wall = flat_wall(Vec3::X * 0.35 * side, Vec3::NEG_X * side);
            t.update_with(&mut c, Vec3::ZERO, 0.016, &wall);
            assert!((c.position.x * side - 0.14).abs() < 1e-4, "at once: {}", c.position);
            assert!((c.position.z - 5.0).abs() < 1e-3, "all the way back: {}", c.position);
            // Half of the way back out after one half-life.
            t.update(&mut c, Vec3::ZERO, t.recover_smoothing);
            assert!((c.position.x * side - 0.32).abs() < 1e-3, "{}", c.position);
        }
    }

    #[test]
    fn a_wall_at_an_angle_costs_the_shoulder_before_the_distance() {
        // Turned towards the wall by 5 degrees: from the shoulder there is
        // next to no room behind, from the head there is some.
        let normal = Quat::from_rotation_y(0.087) * Vec3::NEG_X;
        let wall = flat_wall(Vec3::X * 0.35, normal);
        let at = |shoulder: f32| {
            let mut c = cam();
            let mut t = ThirdPersonCamera {
                shoulder,
                pitch: 0.0,
                ..ThirdPersonCamera::default()
            };
            t.update_with(&mut c, Vec3::ZERO, 0.016, &wall);
            assert!((c.position - Vec3::X * 0.35).dot(normal) >= 0.2 - 1e-4, "in the wall");
            t.current_distance
        };
        let (left, middle, right) = (at(-0.5), at(0.0), at(0.5));
        assert!(middle > 1.0 && right > middle - 0.02, "{right} next to {middle}");
        assert!(left >= middle, "{left}");
    }

    #[test]
    fn third_person_follow_is_frame_rate_independent() {
        let mut ends = Vec::new();
        for hz in [30.0, 60.0, 144.0] {
            let mut c = cam();
            let mut t = ThirdPersonCamera {
                follow_smoothing: 0.15,
                shoulder: 0.5,
                ..ThirdPersonCamera::default()
            };
            t.update(&mut c, Vec3::ZERO, 0.0);
            // A character running at a steady 6 units/s, seen mid-run.
            let speed = Vec3::new(4.0, 0.0, -4.47);
            for i in 1..=steps(hz, 0.5) {
                t.update(&mut c, speed * (i as f32 / hz), 1.0 / hz);
            }
            ends.push(c.position);
        }
        for p in &ends[1..] {
            assert!(p.abs_diff_eq(ends[0], 1e-4), "{p} vs {}", ends[0]);
        }
    }
}
