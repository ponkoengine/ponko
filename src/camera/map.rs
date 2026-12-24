//! Cameras the player steers over a map, public as
//! [`d2::MapCamera`](crate::d2::MapCamera) and
//! [`d3::MapCamera`](crate::d3::MapCamera): with the keys, the edges of the
//! screen, by dragging, and with a zoom that stays at the pointer.

use glam::Vec2;

use super::Rect;
use super::damp::{damp, damp_moving};
use crate::camera2d::Camera2D;
use crate::input::{Input, Key, MouseButton};
use crate::ui::Ui;

/// The names of the actions that steer a map camera, if the game has them.
const MOVE: &str = "map_move";
const TURN: &str = "map_turn";
const ZOOM: &str = "map_zoom";

/// How many steps of the wheel a held zoom key makes in a second.
const ZOOM_KEY_STEPS: f32 = 8.0;

/// What the player asks of a map camera this frame.
#[derive(Debug, Clone, Copy, Default)]
struct Steer {
    /// Right and down as the player sees it, at most 1 long.
    go: Vec2,
    /// To the left positive, -1 to 1.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    turn: f32,
    /// Steps closer.
    steps: f32,
    /// Two fingers: how much farther apart, and how far they turned.
    spread: f32,
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    twist: f32,
    /// Where the pointer is, for the zoom.
    pointer: Vec2,
    /// What holds the map, and where.
    hold: Option<(Hold, Vec2)>,
}

/// What the map is held with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    Mouse,
    /// So many fingers: with one more or less the map is held anew.
    Fingers(usize),
}

/// A point of the map that stays under a point of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Anchor<P> {
    map: P,
    screen: Vec2,
    /// Held by the player; else it is there for a zoom, until that is done.
    hold: Option<Hold>,
}

/// Reads the player's devices. `view` is where on the screen the camera
/// draws, `held` what the map was held with a frame ago.
fn steer(input: &Input, ui: &Ui, view: Rect, edge: f32, held: Option<Hold>) -> Steer {
    let pointer = input.mouse_pos();
    let mut s = Steer {
        spread: 1.0,
        pointer,
        ..Steer::default()
    };
    // A panel under the pointer doesn't end a drag, a menu over the game does.
    let held = held.filter(|_| !ui.is_modal());
    let has = |name: &str| input.actions().get(name).is_some();
    if !ui.wants_keyboard() {
        let axis = |minus: &[Key], plus: &[Key]| {
            let down = |keys: &[Key]| f32::from(u8::from(keys.iter().any(|&k| input.key_down(k))));
            down(plus) - down(minus)
        };
        s.go = if has(MOVE) {
            input.action_axis2(MOVE)
        } else {
            Vec2::new(
                axis(&[Key::A, Key::Left], &[Key::D, Key::Right]),
                axis(&[Key::W, Key::Up], &[Key::S, Key::Down]),
            )
        };
        s.turn = if has(TURN) {
            input.action_axis(TURN)
        } else {
            axis(&[Key::E], &[Key::Q])
        };
    }
    let on_ui = ui.wants_pointer();
    if input.pointer_in_window() && !on_ui && edge > 0.0 && held.is_none() && view.contains(pointer) {
        let push = |at: f32, lo: f32, hi: f32| {
            if at < lo + edge {
                -1.0
            } else if at >= hi - edge {
                1.0
            } else {
                0.0
            }
        };
        s.go += Vec2::new(
            push(pointer.x, view.min.x, view.max.x),
            push(pointer.y, view.min.y, view.max.y),
        );
    }
    s.go = s.go.clamp_length_max(1.0);
    if !ui.wheel_consumed() {
        s.steps += input.wheel_steps();
    }
    let fingers = input.touches();
    let on_map = view.contains(pointer) && !on_ui;
    if !fingers.is_empty() {
        let free = !fingers.iter().any(crate::input::Touch::claimed);
        // A finger that rests is a tap or a long press, not yet a drag.
        let drags = fingers.len() > 1 || input.drag_delta() != Vec2::ZERO || matches!(held, Some(Hold::Fingers(_)));
        if free && drags && fingers.len() <= 2 && (on_map || held.is_some()) {
            let middle = fingers.iter().map(crate::input::Touch::position).sum::<Vec2>() / fingers.len() as f32;
            s.hold = Some((Hold::Fingers(fingers.len()), middle));
            if fingers.len() == 2 {
                (s.spread, s.twist) = (input.pinch_scale(), input.rotation_delta());
            }
        }
    } else {
        if input.mouse_down(MouseButton::Middle)
            && (held == Some(Hold::Mouse) || (on_map && input.mouse_pressed(MouseButton::Middle)))
        {
            s.hold = Some((Hold::Mouse, pointer));
        }
        // A trackpad's pinch and turn.
        if on_map {
            (s.spread, s.twist) = (input.pinch_scale(), input.rotation_delta());
        }
    }
    s
}

/// The held zoom action, in steps for `dt` seconds.
fn zoom_keys(input: &Input, ui: &Ui, dt: f32) -> f32 {
    if ui.wants_keyboard() || input.actions().get(ZOOM).is_none() {
        0.0
    } else {
        input.action_axis(ZOOM) * ZOOM_KEY_STEPS * dt
    }
}

/// How far from the middle of a map `half` as large as this the point the
/// camera looks at may go, when it sees `view` to each side: everywhere, and
/// less and less as the view gets as large as the map.
fn reach(half: Vec2, view: Vec2) -> Vec2 {
    ((half - view) * 2.0).clamp(Vec2::ZERO, half.max(Vec2::ZERO))
}

/// `at`, held over the map.
fn hold_over(at: Vec2, bounds: Option<Rect>, view: Vec2) -> Vec2 {
    let Some(b) = bounds else { return at };
    let (middle, reach) = (b.center(), reach(b.size() * 0.5, view));
    at.clamp(middle - reach, middle + reach)
}

/// A flight to a place: see `go_to`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Flight {
    from: Vec2,
    to: Vec2,
    seconds: f32,
    at: f32,
}

impl Flight {
    /// Where it is `dt` seconds later, and whether it has arrived.
    fn step(&mut self, dt: f32) -> (Vec2, bool) {
        self.at += dt.max(0.0);
        let t = (self.at / self.seconds.max(1e-3)).clamp(0.0, 1.0);
        (self.from.lerp(self.to, t * t * (3.0 - 2.0 * t)), t >= 1.0)
    }
}

/// A 2D camera the player steers over a map larger than the window: for
/// strategy, tower defence, city builders and tactics.
///
/// WASD or the arrow keys, the edges of the screen, dragging with the middle
/// button or a finger move it; the wheel and two fingers zoom, and what is
/// under the pointer stays there. In a game with the actions `map_move` (a
/// vector) and `map_zoom` (an axis), those are used instead of the keys.
///
/// The fields are its settings; the camera eases with
/// [`smoothing`](Self::smoothing), the same at every frame rate. It runs on
/// the time of the frame, so also while the game is paused.
/// [`d3::MapCamera`](crate::d3::MapCamera) has the same calls.
///
/// Kept as a resource, the engine runs it every frame. Kept anywhere else,
/// call [`controls`](Self::controls) and [`update`](Self::update).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d2::MapCamera;
///
/// Game::new("Towers", 800, 600).headless_frames(true).run_headless_with(2, |ctx| {
///     let level = Rect::new(0.0, 0.0, 4000.0, 3000.0);
///     ctx.world.insert_resource(MapCamera::new(vec2(500.0, 400.0)).with_bounds(level));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct MapCamera2D {
    /// The point it looks at, or is on its way to.
    pub target: Vec2,
    /// The zoom, or what it is on its way to. Default 1.
    pub zoom: f32,
    /// The zoom from farthest away. Default 0.5.
    pub min_zoom: f32,
    /// The closest zoom. Default 4.
    pub max_zoom: f32,
    /// How fast it moves, in pixels of the screen per second: as fast to
    /// the eye close in and far out. Default 900.
    pub speed: f32,
    /// How close to the edge of the screen the pointer moves it, in window
    /// pixels. Default 12; 0 turns it off.
    pub edge: f32,
    /// How much closer one step of the wheel comes. Default 1.15.
    pub zoom_step: f32,
    /// Half-life of the easing, in seconds. Default 0.06; 0 moves at once.
    pub smoothing: f32,
    /// The map: the point it looks at stays on it. On an axis where all of
    /// the map is in view, it stays in the middle. Default none; as a
    /// resource it then keeps to the edges of the loaded level.
    pub bounds: Option<Rect>,
    now: Vec2,
    zoom_now: f32,
    last_target: Vec2,
    anchor: Option<Anchor<Vec2>>,
    flight: Option<Flight>,
    placed: Option<Camera2D>,
}

impl Default for MapCamera2D {
    fn default() -> Self {
        Self {
            target: Vec2::ZERO,
            zoom: 1.0,
            min_zoom: 0.5,
            max_zoom: 4.0,
            speed: 900.0,
            edge: 12.0,
            zoom_step: 1.15,
            smoothing: 0.06,
            bounds: None,
            now: Vec2::ZERO,
            zoom_now: 1.0,
            last_target: Vec2::ZERO,
            anchor: None,
            flight: None,
            placed: None,
        }
    }
}

impl MapCamera2D {
    /// Looking at `target`.
    #[must_use]
    pub fn new(target: Vec2) -> Self {
        Self {
            target,
            ..Self::default()
        }
    }

    /// The same, staying over the map `bounds`.
    #[must_use]
    pub fn with_bounds(self, bounds: Rect) -> Self {
        Self {
            bounds: Some(bounds),
            ..self
        }
    }

    /// Reads the keys, the edges of the screen, the mouse, a trackpad and
    /// fingers. Call it once a frame, before [`update`](Self::update). What
    /// the UI uses is left to it.
    pub fn controls(&mut self, input: &Input, ui: &Ui, dt: f32) {
        let Some(camera) = self.placed else { return };
        let held = self.anchor.and_then(|a| a.hold);
        let s = steer(input, ui, camera.screen_rect(), self.edge, held);
        self.hold(s.hold);
        if s.go != Vec2::ZERO {
            self.pan(s.go * self.speed / self.zoom_now.max(1e-6) * dt);
        }
        let factor = self.zoom_step.max(1.0).powf(s.steps + zoom_keys(input, ui, dt)) * s.spread;
        if factor != 1.0 {
            self.zoom_at(s.hold.map_or(s.pointer, |(_, at)| at), factor);
        }
    }

    fn hold(&mut self, hold: Option<(Hold, Vec2)>) {
        let held = self.anchor.and_then(|a| a.hold);
        match (hold, self.placed) {
            (Some((with, at)), Some(camera)) => {
                if held != Some(with) {
                    self.anchor = Some(Anchor {
                        map: camera.screen_to_world(at),
                        screen: at,
                        hold: Some(with),
                    });
                    self.flight = None;
                } else if let Some(a) = &mut self.anchor {
                    a.screen = at;
                }
            }
            _ if held.is_some() => self.anchor = None,
            _ => {}
        }
    }

    /// Moves it by `delta`: right and down, in world units.
    pub fn pan(&mut self, delta: Vec2) {
        if !delta.is_finite() {
            return;
        }
        self.flight = None;
        match &mut self.anchor {
            Some(a) if a.hold.is_some() => {}
            Some(a) => a.map += delta,
            None => self.target += delta,
        }
    }

    /// Comes `factor` times closer (below 1: farther away), with what is
    /// under `screen`, in window pixels, staying there.
    pub fn zoom_at(&mut self, screen: Vec2, factor: f32) {
        if !(factor > 0.0 && factor.is_finite()) {
            return;
        }
        self.flight = None;
        self.zoom = (self.zoom * factor).clamp(self.min_zoom, self.max_zoom.max(self.min_zoom));
        if self.anchor.is_none_or(|a| a.hold.is_none() && a.screen != screen)
            && let Some(camera) = &self.placed
        {
            self.anchor = Some(Anchor {
                map: camera.screen_to_world(screen),
                screen,
                hold: None,
            });
        }
    }

    /// Flies to `point` within `seconds`: "to the base", "to the fight".
    /// Any input of the player ends it.
    pub fn go_to(&mut self, point: Vec2, seconds: f32) {
        self.anchor = None;
        self.flight = Some(Flight {
            from: self.now,
            to: point,
            seconds,
            at: 0.0,
        });
    }

    /// Goes to its target at the next update without easing.
    pub fn snap(&mut self) {
        (self.anchor, self.flight, self.placed) = (None, None, None);
    }

    /// Eases on by `dt` seconds and places `camera`.
    pub fn update(&mut self, camera: &mut Camera2D, dt: f32) {
        self.zoom = self.zoom.clamp(self.min_zoom, self.max_zoom.max(self.min_zoom));
        let view = |zoom: f32| camera.viewport() / (2.0 * zoom.max(1e-6));
        if self.placed.is_none() {
            self.zoom_now = self.zoom;
            self.now = hold_over(self.target, self.bounds, view(self.zoom));
            (self.target, self.last_target) = (self.now, self.now);
        }
        self.zoom_now = damp(self.zoom_now.ln(), self.zoom.ln(), self.smoothing, dt).exp();
        let settled = (self.zoom_now / self.zoom - 1.0).abs() < 1e-4;
        if settled {
            self.zoom_now = self.zoom;
        }
        let view = view(self.zoom_now);
        if let Some(flight) = &mut self.flight {
            let (at, done) = flight.step(dt);
            (self.now, self.target) = (at, at);
            if done {
                self.flight = None;
            }
        } else if let Some(a) = self.anchor {
            let middle = camera.screen_rect().center();
            self.now = a.map - (a.screen - middle) / self.zoom_now;
            self.target = self.now;
            if settled && a.hold.is_none() {
                self.anchor = None;
            }
        } else {
            self.target = hold_over(self.target, self.bounds, view);
            self.now = damp_moving(self.now, self.last_target, self.target, self.smoothing, dt);
        }
        self.now = hold_over(self.now, self.bounds, view);
        self.target = hold_over(self.target, self.bounds, view);
        self.last_target = self.target;
        camera.zoom = self.zoom_now;
        camera.look_at(self.now);
        self.placed = Some(*camera);
    }
}

#[cfg(feature = "3d")]
pub use three::MapCamera3D;

#[cfg(feature = "3d")]
mod three {
    use std::sync::Arc;

    use glam::{EulerRot, Quat, Vec3};

    use super::*;
    use crate::three::Camera3D;

    /// How far the camera stays above the ground under it, in world units.
    const CLEARANCE: f32 = 2.0;
    /// Half-life of following the ground, in seconds: hills don't shake it.
    const GROUND_SMOOTHING: f32 = 0.15;
    /// How fast the keys turn it, in radians per second.
    const TURN_SPEED: f32 = 1.8;

    /// The height of the ground at (x, z).
    #[derive(Clone)]
    struct Ground(Arc<dyn Fn(Vec2) -> f32 + Send + Sync>);

    impl std::fmt::Debug for Ground {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Ground")
        }
    }

    /// A 3D camera the player steers over a map, from above: for strategy,
    /// tower defence, city builders and tactics.
    ///
    /// WASD or the arrow keys, the edges of the screen, dragging with the
    /// middle button or a finger move it; Q and E or two fingers turn it;
    /// the wheel and two fingers zoom. The ground under the pointer stays
    /// there while it zooms and drags, on a hill too. In a game with the
    /// actions `map_move` (a vector), `map_turn` and `map_zoom` (axes),
    /// those are used instead of the keys.
    ///
    /// The fields are its settings; the camera eases with
    /// [`smoothing`](Self::smoothing), the same at every frame rate. It runs
    /// on the time of the frame, so also while the game is paused.
    /// [`d2::MapCamera`](crate::d2::MapCamera) has the same calls.
    ///
    /// Kept as a resource, the engine runs it every frame. Kept anywhere
    /// else, call [`controls`](Self::controls) and [`update`](Self::update).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d3::MapCamera;
    ///
    /// Game::new("Empire", 800, 600).headless_frames(true).run_headless_with(2, |ctx| {
    ///     let map = Rect::new(-100.0, -100.0, 200.0, 200.0); // x and z
    ///     ctx.world.insert_resource(MapCamera::new(Vec3::ZERO).with_bounds(map));
    /// });
    /// ```
    #[derive(Debug, Clone)]
    #[non_exhaustive]
    pub struct MapCamera3D {
        /// The point it looks at, or is on its way to: x and z.
        pub target: Vec2,
        /// How high it is above the ground, or on its way to. Default 25.
        pub height: f32,
        /// The nearest it comes. Default 8.
        pub min_height: f32,
        /// The farthest it goes. Default 60.
        pub max_height: f32,
        /// Turn about +Y, in radians: 0 looks along -Z, positive turns left.
        /// Default 0.
        pub yaw: f32,
        /// How far down it looks at the nearest, in radians. Default 0.6.
        pub tilt_near: f32,
        /// How far down it looks at the farthest. Default 1.05.
        pub tilt_far: f32,
        /// How fast it moves, in its height per second: as fast to the eye
        /// close in and far out. Default 1.2.
        pub speed: f32,
        /// How close to the edge of the screen the pointer moves it, in
        /// window pixels. Default 12; 0 turns it off.
        pub edge: f32,
        /// How much closer one step of the wheel comes. Default 1.15.
        pub zoom_step: f32,
        /// Half-life of the easing, in seconds. Default 0.06; 0 moves at once.
        pub smoothing: f32,
        /// The map, x and z: the point it looks at stays on it. When all of
        /// the map is in view, it stays in the middle. Default none.
        pub bounds: Option<Rect>,
        ground: Option<Ground>,
        now: Vec2,
        height_now: f32,
        yaw_now: f32,
        last_target: Vec2,
        last_yaw: f32,
        /// The ground under the target, eased, and what it has to be above
        /// that for a hill under the camera.
        ground_now: f32,
        lift: f32,
        anchor: Option<Anchor<Vec3>>,
        flight: Option<Flight>,
        placed: Option<Camera3D>,
    }

    impl Default for MapCamera3D {
        fn default() -> Self {
            Self {
                target: Vec2::ZERO,
                height: 25.0,
                min_height: 8.0,
                max_height: 60.0,
                yaw: 0.0,
                tilt_near: 0.6,
                tilt_far: 1.05,
                speed: 1.2,
                edge: 12.0,
                zoom_step: 1.15,
                smoothing: 0.06,
                bounds: None,
                ground: None,
                now: Vec2::ZERO,
                height_now: 25.0,
                yaw_now: 0.0,
                last_target: Vec2::ZERO,
                last_yaw: 0.0,
                ground_now: 0.0,
                lift: 0.0,
                anchor: None,
                flight: None,
                placed: None,
            }
        }
    }

    impl MapCamera3D {
        /// Looking at the ground at `target`.
        #[must_use]
        pub fn new(target: Vec3) -> Self {
            Self {
                target: Vec2::new(target.x, target.z),
                ..Self::default()
            }
        }

        /// The same, staying over the map `bounds` (x and z).
        #[must_use]
        pub fn with_bounds(self, bounds: Rect) -> Self {
            Self {
                bounds: Some(bounds),
                ..self
            }
        }

        /// The same over hills: `height` says how high the ground is at an
        /// (x, z). Without it the ground is the plane y = 0.
        ///
        /// ```
        /// # use ponko::prelude::*;
        /// let hills = |at: Vec2| (at.x * 0.05).sin() * 4.0;
        /// let map = ponko::d3::MapCamera::new(Vec3::ZERO).with_ground(hills);
        /// ```
        #[must_use]
        pub fn with_ground(mut self, height: impl Fn(Vec2) -> f32 + Send + Sync + 'static) -> Self {
            self.ground = Some(Ground(Arc::new(height)));
            self
        }

        /// Moves the points it holds by `-delta` (see `origin::shift`).
        pub(crate) fn shift_origin(&mut self, delta: Vec3) {
            let flat = Vec2::new(delta.x, delta.z);
            for p in [&mut self.target, &mut self.now, &mut self.last_target] {
                *p -= flat;
            }
            self.ground_now -= delta.y;
            if let Some(a) = &mut self.anchor {
                a.map -= delta;
            }
            if let Some(f) = &mut self.flight {
                f.from -= flat;
                f.to -= flat;
            }
            if let Some(c) = &mut self.placed {
                c.position -= delta;
            }
        }

        fn ground_at(&self, at: Vec2) -> f32 {
            let height = self.ground.as_ref().map_or(0.0, |g| (g.0)(at));
            if height.is_finite() { height } else { 0.0 }
        }

        /// How far down it looks from `height`, in radians.
        fn tilt(&self, height: f32) -> f32 {
            let (lo, hi) = (self.min_height.max(1e-3), self.max_height.max(1e-3));
            let t = if hi > lo {
                (height / lo).ln() / (hi / lo).ln()
            } else {
                0.0
            };
            let tilt = self.tilt_near + (self.tilt_far - self.tilt_near) * t.clamp(0.0, 1.0);
            tilt.clamp(0.1, 1.55)
        }

        /// The ground under `screen`, in window pixels: where to send the
        /// units, where to build. `None` at the sky.
        ///
        /// ```
        /// # use ponko::prelude::*;
        /// # fn f(ctx: &mut Ctx) {
        /// if ctx.input.mouse_pressed(MouseButton::Right) {
        ///     let map = ctx.world.resource::<ponko::d3::MapCamera>();
        ///     if let Some(goal) = map.ground_under(ctx.input.mouse_pos()) {
        ///         println!("March to {goal}");
        ///     }
        /// }
        /// # }
        /// ```
        #[must_use]
        pub fn ground_under(&self, screen: Vec2) -> Option<Vec3> {
            let camera = self.placed?;
            let (from, dir) = camera.screen_ray(screen);
            self.hit(from, dir, camera.far)
        }

        /// The point of the ground to hold under `screen`. Up at the
        /// horizon it is very far away or not there at all: then the
        /// nearest one towards the middle that is not.
        fn held_ground(&self, camera: &Camera3D, screen: Vec2) -> Option<Vec3> {
            let middle = camera.screen_rect().center();
            let far = (camera.position.y - self.ground_now).max(1.0) * 6.0;
            (0..=8).find_map(|k| {
                let (from, dir) = camera.screen_ray(screen.lerp(middle, k as f32 / 8.0));
                self.hit(from, dir, far)
            })
        }

        /// Where a ray meets the ground, at most `far` away.
        fn hit(&self, from: Vec3, dir: Vec3, far: f32) -> Option<Vec3> {
            if self.ground.is_none() {
                let t = -from.y / dir.y;
                return (dir.y < 0.0 && t <= far).then(|| from + dir * t);
            }
            let above = |t: f32| {
                let p = from + dir * t;
                p.y - self.ground_at(Vec2::new(p.x, p.z))
            };
            let (mut a, mut b) = (0.0, 0.0);
            while above(b) > 0.0 {
                a = b;
                b += (above(b) * 0.5).max(far / 256.0);
                if a >= far {
                    return None;
                }
            }
            for _ in 0..16 {
                let middle = (a + b) * 0.5;
                if above(middle) > 0.0 {
                    a = middle;
                } else {
                    b = middle;
                }
            }
            Some(from + dir * b)
        }

        /// Reads the keys, the edges of the screen, the mouse, a trackpad
        /// and fingers. Call it once a frame, before
        /// [`update`](Self::update). What the UI uses is left to it.
        pub fn controls(&mut self, input: &Input, ui: &Ui, dt: f32) {
            let Some(camera) = self.placed else { return };
            let held = self.anchor.and_then(|a| a.hold);
            let s = steer(input, ui, camera.screen_rect(), self.edge, held);
            self.hold(&camera, s.hold);
            if s.go != Vec2::ZERO {
                self.pan(s.go * self.speed * self.height_now * dt);
            }
            let turn = s.turn * TURN_SPEED * dt + s.twist;
            if turn != 0.0 {
                self.turn(turn);
            }
            let factor = self.zoom_step.max(1.0).powf(s.steps + zoom_keys(input, ui, dt)) * s.spread;
            if factor != 1.0 {
                self.zoom_at(s.hold.map_or(s.pointer, |(_, at)| at), factor);
            }
        }

        fn hold(&mut self, camera: &Camera3D, hold: Option<(Hold, Vec2)>) {
            let held = self.anchor.and_then(|a| a.hold);
            match hold {
                Some((with, at)) if held == Some(with) => {
                    if let Some(a) = &mut self.anchor {
                        a.screen = at;
                    }
                }
                Some((with, at)) => {
                    self.flight = None;
                    self.anchor = self.held_ground(camera, at).map(|map| Anchor {
                        map,
                        screen: at,
                        hold: Some(with),
                    });
                }
                None if held.is_some() => self.anchor = None,
                None => {}
            }
        }

        /// Moves it by `delta` world units over the ground: right and down
        /// as the player sees it.
        pub fn pan(&mut self, delta: Vec2) {
            if !delta.is_finite() {
                return;
            }
            self.flight = None;
            let by = Quat::from_rotation_y(self.yaw_now) * Vec3::new(delta.x, 0.0, delta.y);
            match &mut self.anchor {
                Some(a) if a.hold.is_some() => {}
                Some(a) => a.map += by,
                None => self.target += Vec2::new(by.x, by.z),
            }
        }

        /// Turns it by `radians` around the point it looks at, to the left
        /// positive.
        pub fn turn(&mut self, radians: f32) {
            if radians.is_finite() {
                self.flight = None;
                self.yaw += radians;
            }
        }

        /// Comes `factor` times closer (below 1: farther away), with the
        /// ground under `screen`, in window pixels, staying there.
        pub fn zoom_at(&mut self, screen: Vec2, factor: f32) {
            if !(factor > 0.0 && factor.is_finite()) {
                return;
            }
            self.flight = None;
            self.height = (self.height / factor).clamp(self.min_height, self.max_height.max(self.min_height));
            if self.anchor.is_none_or(|a| a.hold.is_none() && a.screen != screen)
                && let Some(camera) = self.placed
            {
                self.anchor = self.held_ground(&camera, screen).map(|map| Anchor {
                    map,
                    // Where that point is now, if the pointer is at the sky.
                    screen: camera.world_to_screen(map).unwrap_or(screen),
                    hold: None,
                });
            }
        }

        /// Flies to the ground at `point` within `seconds`: "to the base",
        /// "to the fight". Any input of the player ends it.
        pub fn go_to(&mut self, point: Vec3, seconds: f32) {
            self.anchor = None;
            self.flight = Some(Flight {
                from: self.now,
                to: Vec2::new(point.x, point.z),
                seconds,
                at: 0.0,
            });
        }

        /// Goes to its target at the next update without easing.
        pub fn snap(&mut self) {
            (self.anchor, self.flight, self.placed) = (None, None, None);
        }

        /// How far it sees over the ground to each side, x and z.
        fn view(&self, camera: &Camera3D) -> Vec2 {
            let tilt = self.tilt(self.height_now);
            let size = camera.viewport().max(Vec2::ONE);
            let up = self.height_now / tilt.sin() * (camera.fov_y * 0.5).tan();
            let (across, along) = (up * size.x / size.y, up / tilt.sin());
            let (sin, cos) = self.yaw_now.sin_cos();
            Vec2::new(
                cos.abs() * across + sin.abs() * along,
                sin.abs() * across + cos.abs() * along,
            )
        }

        /// Eases on by `dt` seconds and places `camera`.
        pub fn update(&mut self, camera: &mut Camera3D, dt: f32) {
            let (lo, hi) = (
                self.min_height.max(1e-3),
                self.max_height.max(self.min_height).max(1e-3),
            );
            self.height = self.height.clamp(lo, hi);
            if self.placed.is_none() {
                (self.height_now, self.yaw_now, self.last_yaw) = (self.height, self.yaw, self.yaw);
                self.now = hold_over(self.target, self.bounds, self.view(camera));
                (self.target, self.last_target) = (self.now, self.now);
                self.ground_now = self.ground_at(self.now);
                self.lift = 0.0;
            }
            self.height_now = damp(self.height_now.ln(), self.height.ln(), self.smoothing, dt).exp();
            let settled = (self.height_now / self.height - 1.0).abs() < 1e-4;
            if settled {
                self.height_now = self.height;
            }
            self.yaw_now = damp_moving(self.yaw_now, self.last_yaw, self.yaw, self.smoothing, dt);
            self.last_yaw = self.yaw;
            let tilt = self.tilt(self.height_now);
            let rotation = Quat::from_euler(EulerRot::YXZ, self.yaw_now, -tilt, 0.0);
            let back = Quat::from_rotation_y(self.yaw_now) * Vec3::Z * (self.height_now / tilt.tan());
            let back = Vec2::new(back.x, back.z);
            let view = self.view(camera);
            let ground = damp(self.ground_now, self.ground_at(self.now), GROUND_SMOOTHING, dt);
            self.ground_now = ground;
            let y = ground + self.height_now + self.lift;
            camera.rotation = rotation;
            if let Some(flight) = &mut self.flight {
                let (at, done) = flight.step(dt);
                (self.now, self.target) = (at, at);
                if done {
                    self.flight = None;
                }
            } else if let Some(a) = self.anchor {
                // The camera is where the ray through that point of the
                // screen goes through that point of the ground.
                let (_, dir) = camera.screen_ray(a.screen);
                let t = (a.map.y - y) / dir.y;
                if dir.y < -1e-3 && t.is_finite() && t > 0.0 {
                    let eye = a.map - dir * t;
                    self.now = Vec2::new(eye.x, eye.z) - back;
                }
                self.target = self.now;
                if settled && a.hold.is_none() {
                    self.anchor = None;
                }
            } else {
                self.target = hold_over(self.target, self.bounds, view);
                self.now = damp_moving(self.now, self.last_target, self.target, self.smoothing, dt);
            }
            self.now = hold_over(self.now, self.bounds, view);
            self.target = hold_over(self.target, self.bounds, view);
            self.last_target = self.target;
            let eye = self.now + back;
            // Above the hill it flies over: gently, and never into it.
            let floor = self.ground_at(eye);
            let short = (floor + CLEARANCE - (ground + self.height_now)).max(0.0);
            self.lift = damp(self.lift, short, GROUND_SMOOTHING, dt);
            camera.position = Vec3::new(eye.x, y.max(floor + CLEARANCE * 0.25), eye.y);
            self.placed = Some(*camera);
        }
    }
}
