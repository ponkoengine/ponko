//! A drag in progress: what was taken hold of and where, the axis it is
//! held to, and the number typed meanwhile. What comes of it is worked out
//! anew from the start each time, so nothing adds up to an error and any
//! of it can change on the way.

use ponko::prelude::*;

use super::gizmo::{Frame, Grip, Mode, Ray};
use super::motion::{self, Motion, Pose, Steps, WORLD, only};
use super::typed;
use crate::document::Id;
use crate::sizes;

/// The axis X, Y or Z was pressed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock {
    pub axis: usize,
    /// Every way but this one.
    pub out: bool,
    /// The thing's own axis where the handles have the world's, or the
    /// other way round.
    pub other: bool,
}

/// What is dragged, and how.
#[derive(Clone, Debug)]
pub struct Grab {
    pub mode: Mode,
    pub grip: Grip,
    /// Where everything was, what was selected last first.
    pub starts: Vec<(Id, Pose)>,
    pub pivot: Vec3,
    /// Each turns and grows about its own point.
    pub each: bool,
    pub axes: [Vec3; 3],
    pub solid: bool,
    /// How large it is along them, to say so while it is scaled.
    pub size: Option<Vec3>,
    /// The way the view looks.
    pub view: Vec3,
    /// How long an axis of the handles is in the world.
    pub length: f32,
    pub frame: Option<Frame>,
    /// Through where the button went down.
    pub from: Ray,
}

#[derive(Clone, Debug)]
pub struct Drag {
    pub grab: Grab,
    own: [Vec3; 3],
    pub lock: Option<Lock>,
    pub typed: String,
    /// Enter was pressed: the pointer changes nothing any more.
    pub done: bool,
    /// How far it turned, more than once around if need be.
    angle: f32,
    /// How far it was moved, before steps.
    pub raw: Vec3,
    pub motion: Motion,
    /// What comes before it: the turn that has it lean on a slope.
    pub lean: Option<Motion>,
}

impl Drag {
    /// `None` with nothing to drag.
    pub fn new(grab: Grab) -> Option<Self> {
        let own = grab.starts.first()?.1.axes();
        Some(Self {
            grab,
            own,
            lock: None,
            typed: String::new(),
            done: false,
            angle: 0.0,
            raw: Vec3::ZERO,
            motion: Motion::Move(Vec3::ZERO),
            lean: None,
        })
    }

    /// The axes it goes along now.
    pub fn axes(&self) -> [Vec3; 3] {
        match self.lock {
            Some(Lock { other: true, .. }) if self.grab.axes == WORLD => self.own,
            Some(Lock { other: true, .. }) => WORLD,
            _ => self.grab.axes,
        }
    }

    /// Which of the axes it can go along.
    pub fn free(&self) -> [bool; 3] {
        let mut free = std::array::from_fn(|i| match (self.lock, self.grab.grip) {
            (Some(lock), _) => (i == lock.axis) != lock.out,
            (_, Grip::Axis(axis)) => i == axis,
            (_, Grip::Plane(axis)) => i != axis,
            (_, Grip::Frame(side)) => i < 2 && side[i] != 0,
            _ => true,
        });
        free[2] &= self.grab.solid;
        free
    }

    /// Holds it to an axis, or with `out` to the other two; again for the
    /// other kind of axes, and once more to let it go.
    pub fn press_axis(&mut self, axis: usize, out: bool) {
        if !self.grab.solid && (axis == 2 || self.grab.mode == Mode::Turn) {
            return;
        }
        self.lock = match self.lock {
            Some(lock) if (lock.axis, lock.out) == (axis, out) => (!lock.other).then_some(Lock { other: true, ..lock }),
            _ => Some(Lock {
                axis,
                out,
                other: false,
            }),
        };
    }

    /// The axis it turns about.
    pub fn turn_axis(&self) -> Vec3 {
        match (self.lock, self.grab.grip) {
            _ if !self.grab.solid => Vec3::Z,
            (Some(lock), _) => self.axes()[lock.axis],
            (_, Grip::Axis(axis)) => self.axes()[axis],
            _ => -self.grab.view,
        }
    }

    /// The point that stays where it is, if there is one.
    fn about(&self) -> Option<Vec3> {
        if self.grab.each {
            return None;
        }
        match (self.grab.grip, &self.grab.frame) {
            (Grip::Frame([x, y]), Some(frame)) => Some(frame.at([-x, -y]).extend(0.0)),
            _ => Some(self.grab.pivot),
        }
    }

    /// The pointer is on `ray` now. Where that says nothing, as for an axis
    /// seen from its end, everything stays as it is.
    pub fn update(&mut self, ray: &Ray, steps: Option<&Steps>) {
        if self.done {
            return;
        }
        if self.typed.is_empty() {
            let motion = match self.grab.mode {
                Mode::Move => self.pull(ray, steps),
                Mode::Turn => self.turn(ray, steps),
                Mode::Scale => self.stretch(ray, steps),
            };
            self.motion = motion.unwrap_or(self.motion);
            return;
        }
        let free = self.free();
        let count = match self.grab.mode {
            Mode::Turn => 1,
            _ => free.iter().filter(|f| **f).count(),
        };
        if let Some(numbers) = typed::numbers(&self.typed, count) {
            let (axes, turn) = (self.axes(), self.turn_axis());
            let motion = motion::typed(&numbers, self.grab.mode, &axes, free, turn, self.about());
            self.motion = motion.unwrap_or(self.motion);
        }
    }

    /// From where the plane through the pivot was taken hold of to where
    /// the pointer is on it.
    fn across(&self, ray: &Ray, normal: Vec3) -> Option<Vec3> {
        let pivot = self.grab.pivot;
        Some(ray.plane(pivot, normal)? - self.grab.from.plane(pivot, normal)?)
    }

    fn along(&self, ray: &Ray, axis: Vec3) -> Option<f32> {
        let pivot = self.grab.pivot;
        Some(ray.along(pivot, axis)? - self.grab.from.along(pivot, axis)?)
    }

    fn pull(&mut self, ray: &Ray, steps: Option<&Steps>) -> Option<Motion> {
        let (axes, free) = (self.axes(), self.free());
        let held = |to: bool| (0..3).filter(|&i| free[i] == to).collect::<Vec<_>>();
        let by = match (held(true).as_slice(), held(false).as_slice()) {
            ([only], _) => axes[*only] * self.along(ray, axes[*only])?,
            (_, [out]) if self.grab.solid => self
                .across(ray, axes[*out])
                .or_else(|| self.across(ray, self.grab.view))?,
            _ => self.across(ray, self.grab.view)?,
        };
        self.raw = only(by, &axes, free);
        let first = self.grab.starts[0].1.position();
        Some(Motion::Move(
            steps.map_or(self.raw, |steps| steps.length(self.raw, &axes, free, first)),
        ))
    }

    fn turn(&mut self, ray: &Ray, steps: Option<&Steps>) -> Option<Motion> {
        use std::f32::consts::TAU;
        let (axis, pivot) = (self.turn_axis(), self.grab.pivot);
        let from = self.grab.from.plane(pivot, axis)? - pivot;
        let to = ray.plane(pivot, axis)? - pivot;
        if from.length_squared() < 1e-12 || to.length_squared() < 1e-12 {
            return None;
        }
        let angle = axis.dot(from.cross(to)).atan2(from.dot(to));
        // The way round that is nearest to the last one.
        self.angle = angle + ((self.angle - angle) / TAU).round() * TAU;
        Some(Motion::Turn {
            axis,
            angle: steps.map_or(self.angle, |s| motion::round_to(self.angle, s.angle)),
            about: self.about(),
        })
    }

    fn stretch(&mut self, ray: &Ray, steps: Option<&Steps>) -> Option<Motion> {
        let (axes, free) = (self.axes(), self.free());
        if let (Grip::Frame(side), Some(frame)) = (self.grab.grip, self.grab.frame) {
            let by = self.across(ray, Vec3::Z)?.truncate();
            let by = resized(&frame, side, by, steps);
            return Some(Motion::Scale {
                by: by.extend(1.0),
                axes,
                from: self.about(),
            });
        }
        let length = self.grab.length.max(1e-6);
        let by = if let [only] = (0..3).filter(|&i| free[i]).collect::<Vec<_>>()[..] {
            self.along(ray, axes[only])?
        } else {
            // To the right and up is larger.
            let view = self.grab.view;
            let right = if self.grab.solid {
                view.cross(Vec3::Y).normalize_or(Vec3::X)
            } else {
                Vec3::X
            };
            let up = if self.grab.solid {
                right.cross(view)
            } else {
                Vec3::NEG_Y
            };
            self.across(ray, view)?.dot(right + up) * std::f32::consts::FRAC_1_SQRT_2
        };
        let factor = 1.0 + by / length;
        let factor = steps.map_or(factor, |s| s.factor(factor));
        let mut each = Vec3::ONE;
        for i in (0..3).filter(|&i| free[i]) {
            each[i] = factor;
        }
        Some(Motion::Scale {
            by: each,
            axes,
            from: self.about(),
        })
    }

    /// Where everything is now.
    pub fn poses(&self) -> impl Iterator<Item = (Id, Pose)> + '_ {
        self.grab.starts.iter().map(|(id, start)| {
            let start = self.lean.map_or(*start, |lean| lean.apply(start));
            (*id, self.motion.apply(&start))
        })
    }

    /// Whether everything is where it was.
    pub fn is_nothing(&self) -> bool {
        self.motion.is_nothing() && self.lean.is_none()
    }

    /// The amount, beside the pointer.
    pub fn text(&self) -> String {
        let factor = self.motion.text(self.grab.solid);
        let amount = match (&self.motion, self.grab.size) {
            (Motion::Scale { by, .. }, Some(size)) => {
                let size = sizes::text(size * by.abs(), self.grab.solid);
                format!("{size}   {factor}")
            }
            _ => factor,
        };
        if self.typed.is_empty() || self.done {
            amount
        } else {
            format!("{}▏ {amount}", self.typed)
        }
    }
}

/// By how much a frame grows when `side` is moved by `by`: a side alone,
/// a corner in proportion.
fn resized(frame: &Frame, side: [i8; 2], by: Vec2, steps: Option<&Steps>) -> Vec2 {
    let size = frame.max - frame.min;
    let moved = vec2(by.dot(frame.axes[0]), by.dot(frame.axes[1]));
    let grown = |i: usize| moved[i] * f32::from(side[i]);
    // The factor that brings side `i` to `length`, on a step.
    let stepped = |i: usize, length: f32| {
        let Some(steps) = steps.filter(|s| s.length > 0.0) else {
            return length / size[i];
        };
        let upright = frame.axes == [Vec2::X, Vec2::Y];
        let still = if side[i] > 0 { frame.min[i] } else { frame.max[i] };
        let sign = f32::from(side[i]);
        let length = if upright && steps.on_grid {
            (motion::round_to(still + length * sign, steps.length) - still) * sign
        } else {
            motion::round_to(length, steps.length)
        };
        // Never flat.
        let length = if length.abs() < 1e-3 { steps.length } else { length };
        length / size[i]
    };
    let mut out = Vec2::ONE;
    if side[0] != 0 && side[1] != 0 {
        let share = (grown(0) * size.x + grown(1) * size.y) / size.length_squared();
        let longer = usize::from(size.y > size.x);
        out = Vec2::splat(stepped(longer, size[longer] * (1.0 + share)));
    } else {
        let i = usize::from(side[1] != 0);
        out[i] = stepped(i, size[i] + grown(i));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko::{d2, d3};

    const STEPS: Steps = Steps {
        length: 8.0,
        angle: 15.0 * std::f32::consts::PI / 180.0,
        factor: 0.1,
        on_grid: true,
    };

    fn flat(mode: Mode, grip: Grip, from: Vec2) -> Drag {
        let start = Pose::Flat(d2::Transform::at(vec2(3.0, 5.0)));
        let mut drag = Drag::new(Grab {
            mode,
            grip,
            starts: vec![(1, start)],
            pivot: vec3(3.0, 5.0, 0.0),
            each: false,
            axes: WORLD,
            size: None,
            solid: false,
            view: Vec3::NEG_Z,
            length: 50.0,
            frame: Frame::around([vec2(0.0, 0.0), vec2(20.0, 10.0)], [Vec2::X, Vec2::Y], 1.0),
            from: Ray::flat(from),
        })
        .unwrap();
        drag.update(&Ray::flat(from), None);
        drag
    }

    #[test]
    fn a_number_typed_while_held_to_an_axis_is_exactly_that() {
        let mut drag = flat(Mode::Move, Grip::Middle, Vec2::ZERO);
        drag.update(&Ray::flat(vec2(40.0, 30.0)), Some(&STEPS));
        assert_eq!(drag.motion, Motion::Move(vec3(37.0, 27.0, 0.0)), "onto the grid");
        drag.press_axis(0, false);
        drag.typed.push_str("2.5");
        drag.update(&Ray::flat(vec2(40.0, 30.0)), Some(&STEPS));
        assert_eq!(drag.motion, Motion::Move(vec3(2.5, 0.0, 0.0)));
        drag.done = true;
        drag.update(&Ray::flat(vec2(400.0, 0.0)), None);
        let Pose::Flat(at) = drag.poses().next().unwrap().1 else {
            panic!()
        };
        assert_eq!(at.position, vec2(5.5, 5.0));
    }

    #[test]
    fn axes_are_held_to_left_out_and_let_go() {
        let mut drag = flat(Mode::Move, Grip::Middle, Vec2::ZERO);
        let mut pulled = |axis: usize, out: bool| {
            drag.press_axis(axis, out);
            drag.update(&Ray::flat(vec2(4.0, 6.0)), None);
            drag.raw
        };
        assert_eq!(pulled(0, false), vec3(4.0, 0.0, 0.0));
        assert_eq!(pulled(0, true), vec3(0.0, 6.0, 0.0));
        assert_eq!(pulled(0, true), vec3(0.0, 6.0, 0.0), "its own axes are the same");
        assert_eq!(pulled(0, true), vec3(4.0, 6.0, 0.0), "free again");
    }

    #[test]
    fn it_turns_more_than_once_around() {
        let mut drag = flat(Mode::Turn, Grip::Axis(2), vec2(13.0, 5.0));
        for quarter in 0..=6 {
            let angle = quarter as f32 * std::f32::consts::FRAC_PI_2;
            let at = vec2(3.0, 5.0) + Vec2::from_angle(angle) * 10.0;
            drag.update(&Ray::flat(at), Some(&STEPS));
        }
        assert_eq!(drag.motion.text(false), "540.0°");
    }

    #[test]
    fn a_side_goes_to_the_grid_and_a_corner_keeps_the_proportions() {
        let mut side = flat(Mode::Scale, Grip::Frame([1, 0]), vec2(20.0, 5.0));
        side.update(&Ray::flat(vec2(31.0, 5.0)), Some(&STEPS));
        let Motion::Scale { by, from, .. } = side.motion else {
            panic!()
        };
        assert_eq!((by.x * 20.0, by.y), (32.0, 1.0), "its edge is on the grid");
        assert_eq!(from, Some(vec3(0.0, 5.0, 0.0)), "the other side stays");
        let mut corner = flat(Mode::Scale, Grip::Frame([-1, -1]), Vec2::ZERO);
        corner.update(&Ray::flat(vec2(-20.0, -10.0)), None);
        let Motion::Scale { by, from, .. } = corner.motion else {
            panic!()
        };
        assert!((by.truncate() - Vec2::splat(2.0)).length() < 1e-5, "{by}");
        assert_eq!(from, Some(vec3(20.0, 10.0, 0.0)));
        side.update(&Ray::flat(vec2(0.0, 5.0)), Some(&STEPS));
        let Motion::Scale { by, .. } = side.motion else {
            panic!()
        };
        assert!(by.x > 0.0, "never flat");
    }

    #[test]
    fn in_3d_an_arrow_follows_the_pointer_and_a_ring_turns_about_its_axis() {
        let camera = vec3(0.0, 0.0, 10.0);
        let grab = |mode, grip, from: Vec3| Grab {
            mode,
            grip,
            starts: vec![(1, Pose::Solid(d3::Transform::default()))],
            pivot: Vec3::ZERO,
            each: false,
            axes: WORLD,
            size: None,
            solid: true,
            view: Vec3::NEG_Z,
            length: 1.0,
            frame: None,
            from: Ray::new(camera, from - camera),
        };
        let to = |p: Vec3| Ray::new(camera, p - camera);
        let mut drag = Drag::new(grab(Mode::Move, Grip::Axis(0), vec3(1.0, 0.0, 0.0))).unwrap();
        drag.update(&to(vec3(3.0, 0.7, 0.0)), None);
        let Motion::Move(by) = drag.motion else { panic!() };
        assert!((by - vec3(2.0, 0.0, 0.0)).length() < 0.05, "{by}");
        let mut drag = Drag::new(grab(Mode::Turn, Grip::Axis(2), vec3(1.0, 0.0, 0.0))).unwrap();
        drag.update(&to(vec3(0.0, 1.0, 0.0)), None);
        let Pose::Solid(at) = drag.poses().next().unwrap().1 else {
            panic!()
        };
        assert!((at.rotation * Vec3::X - Vec3::Y).length() < 1e-4);
    }
}
