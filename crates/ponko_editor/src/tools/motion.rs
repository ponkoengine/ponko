//! What a drag, a typed number or an arrow key does to entities: the maths
//! of moving, turning and scaling, for 2D and 3D alike. A 2D level lies in
//! the plane of X and Y, and turns about Z.

use ponko::prelude::*;
use ponko::{d2, d3};

use super::gizmo::Mode;
use crate::document::{Document, Id, Tx};
use crate::transform;

/// Where an entity is in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pose {
    Flat(d2::Transform),
    Solid(d3::Transform),
}

impl Pose {
    pub fn of(doc: &Document, id: Id, solid: bool) -> Option<Self> {
        if solid {
            transform::world_3d(doc, id).map(Self::Solid)
        } else {
            transform::world_2d(doc, id).map(Self::Flat)
        }
    }

    pub fn put(&self, tx: &mut Tx, id: Id) {
        match self {
            Self::Flat(at) => transform::place_2d(tx, id, at),
            Self::Solid(at) => transform::place_3d(tx, id, at),
        }
    }

    pub fn position(&self) -> Vec3 {
        match self {
            Self::Flat(at) => at.position.extend(0.0),
            Self::Solid(at) => at.position,
        }
    }

    /// Its own axes, as unit vectors.
    pub fn axes(&self) -> [Vec3; 3] {
        let turn = match self {
            Self::Flat(at) => Quat::from_rotation_z(at.rotation),
            Self::Solid(at) => at.rotation,
        };
        [turn * Vec3::X, turn * Vec3::Y, turn * Vec3::Z]
    }
}

pub const WORLD: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

/// A change of several entities together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Move(Vec3),
    /// About an axis through a point; through each one's own with `None`.
    Turn {
        axis: Vec3,
        angle: f32,
        about: Option<Vec3>,
    },
    /// By a factor along each axis. Those not at `from` move away from it;
    /// with `None` they stay where they are.
    Scale {
        by: Vec3,
        axes: [Vec3; 3],
        from: Option<Vec3>,
    },
}

/// Nothing is scaled to nothing: it could never be made larger again.
fn never_zero(factor: f32) -> f32 {
    if factor.abs() < 1e-3 {
        1e-3f32.copysign(factor)
    } else {
        factor
    }
}

impl Motion {
    /// Whether nothing happens.
    pub fn is_nothing(&self) -> bool {
        match self {
            Self::Move(by) => *by == Vec3::ZERO,
            Self::Turn { angle, .. } => *angle == 0.0,
            Self::Scale { by, .. } => *by == Vec3::ONE,
        }
    }

    /// Where a point that goes along with it ends up.
    pub fn point(&self, at: Vec3) -> Vec3 {
        match self {
            Self::Move(by) => at + *by,
            Self::Turn {
                axis,
                angle,
                about: Some(about),
            } => *about + Quat::from_axis_angle(*axis, *angle) * (at - *about),
            Self::Scale {
                by,
                axes,
                from: Some(from),
            } => {
                let off = at - *from;
                *from + (0..3).map(|i| axes[i] * off.dot(axes[i]) * by[i]).sum::<Vec3>()
            }
            _ => at,
        }
    }

    /// Where something at `pose` is after it.
    pub fn apply(&self, pose: &Pose) -> Pose {
        let position = self.point(pose.position());
        match *pose {
            Pose::Flat(mut at) => {
                at.position = position.truncate();
                match self {
                    Self::Move(_) => {}
                    Self::Turn { axis, angle, .. } => at.rotation += angle * axis.z.signum(),
                    Self::Scale { by, axes, .. } => at.scale *= along_own(*by, axes, &pose.axes()).truncate(),
                }
                Pose::Flat(at)
            }
            Pose::Solid(mut at) => {
                at.position = position;
                match self {
                    Self::Move(_) => {}
                    Self::Turn { axis, angle, .. } => {
                        at.rotation = (Quat::from_axis_angle(*axis, *angle) * at.rotation).normalize();
                    }
                    Self::Scale { by, axes, .. } => at.scale *= along_own(*by, axes, &pose.axes()),
                }
                Pose::Solid(at)
            }
        }
    }

    /// What is written beside the pointer: `+2.50 m`, `45°`, `1.2x`.
    pub fn text(&self, solid: bool) -> String {
        match self {
            Self::Move(by) if solid => match one_axis(*by) {
                Some((name, by)) => format!("{name} {by:+.2} m"),
                None => format!("{:+.2}, {:+.2}, {:+.2} m", by.x, by.y, by.z),
            },
            Self::Move(by) => format!("{:+.1}, {:+.1}", by.x, by.y),
            Self::Turn { angle, .. } => format!("{:.1}°", angle.to_degrees()),
            Self::Scale { by, .. } => {
                let even = (by.x - by.y).abs() < 1e-4 && (!solid || (by.x - by.z).abs() < 1e-4);
                if even {
                    format!("{:.2}x", by.x)
                } else if solid {
                    format!("{:.2}, {:.2}, {:.2}x", by.x, by.y, by.z)
                } else {
                    format!("{:.2}, {:.2}x", by.x, by.y)
                }
            }
        }
    }
}

fn one_axis(by: Vec3) -> Option<(&'static str, f32)> {
    let mut there = (0..3).filter(|&i| by[i].abs() > 1e-5);
    let first = there.next()?;
    there.next().is_none().then(|| (["X", "Y", "Z"][first], by[first]))
}

/// The factors `by` along `axes` as factors along an entity's own axes: of
/// each the one that points the most its way. A thing can't be stretched
/// askew.
fn along_own(by: Vec3, axes: &[Vec3; 3], own: &[Vec3; 3]) -> Vec3 {
    let mut out = Vec3::ONE;
    for i in 0..3 {
        let nearest = (0..3).max_by(|&a, &b| {
            let near = |k: usize| own[i].dot(axes[k]).abs();
            near(a).total_cmp(&near(b))
        });
        out[i] = never_zero(by[nearest.unwrap_or(i)]);
    }
    out
}

/// The steps a motion goes by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steps {
    pub length: f32,
    /// In radians.
    pub angle: f32,
    pub factor: f32,
    /// Moves end on the grid; else they are so many steps long.
    pub on_grid: bool,
}

/// `v` to the nearest multiple of `step`.
pub fn round_to(v: f32, step: f32) -> f32 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

impl Steps {
    /// `by` in steps along those of `axes` that are `free`. `start` is what
    /// lands on the grid.
    pub fn length(&self, by: Vec3, axes: &[Vec3; 3], free: [bool; 3], start: Vec3) -> Vec3 {
        let mut out = Vec3::ZERO;
        for i in (0..3).filter(|&i| free[i]) {
            let along = by.dot(axes[i]);
            // The grid lies along the world's axes only.
            let rest = if self.on_grid && *axes == WORLD { start[i] } else { 0.0 };
            out += axes[i] * (round_to(rest + along, self.length) - rest);
        }
        out
    }

    pub fn factor(&self, by: f32) -> f32 {
        1.0 + round_to(by - 1.0, self.factor)
    }
}

/// `by` without what isn't along the free ones of `axes`.
pub fn only(by: Vec3, axes: &[Vec3; 3], free: [bool; 3]) -> Vec3 {
    (0..3).filter(|&i| free[i]).map(|i| axes[i] * by.dot(axes[i])).sum()
}

/// What typed `numbers` mean for `mode`: one for every free axis, or a
/// single one for the first (when scaling, for all).
pub fn typed(
    numbers: &[f32],
    mode: Mode,
    axes: &[Vec3; 3],
    free: [bool; 3],
    turn: Vec3,
    about: Option<Vec3>,
) -> Option<Motion> {
    let first = *numbers.first()?;
    let mut each = Vec3::splat(if mode == Mode::Scale { 1.0 } else { 0.0 });
    for (n, i) in (0..3).filter(|&i| free[i]).enumerate() {
        match numbers.get(n) {
            Some(&number) => each[i] = number,
            None if mode == Mode::Scale && numbers.len() == 1 => each[i] = first,
            None => {}
        }
    }
    Some(match mode {
        Mode::Move => Motion::Move((0..3).map(|i| axes[i] * each[i]).sum()),
        Mode::Turn => Motion::Turn {
            axis: turn,
            angle: first.to_radians(),
            about,
        },
        Mode::Scale => Motion::Scale {
            by: each,
            axes: *axes,
            from: about,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn flat(x: f32, y: f32) -> Pose {
        Pose::Flat(d2::Transform::at(vec2(x, y)))
    }

    #[test]
    fn several_things_turn_about_their_middle_or_each_about_itself() {
        let turn = |about| Motion::Turn {
            axis: Vec3::Z,
            angle: FRAC_PI_2,
            about,
        };
        let Pose::Flat(around) = turn(Some(Vec3::ZERO)).apply(&flat(10.0, 0.0)) else {
            panic!()
        };
        assert!((around.position - vec2(0.0, 10.0)).length() < 1e-4);
        assert!((around.rotation - FRAC_PI_2).abs() < 1e-6);
        let Pose::Flat(alone) = turn(None).apply(&flat(10.0, 0.0)) else {
            panic!()
        };
        assert_eq!(alone.position, vec2(10.0, 0.0));
    }

    #[test]
    fn a_turned_thing_is_stretched_along_its_own_side() {
        let mut at = d2::Transform::at(vec2(4.0, 2.0));
        at.rotation = FRAC_PI_2;
        let wider = Motion::Scale {
            by: vec3(3.0, 1.0, 1.0),
            axes: WORLD,
            from: Some(vec3(1.0, 0.0, 0.0)),
        };
        let Pose::Flat(at) = wider.apply(&Pose::Flat(at)) else {
            panic!()
        };
        assert_eq!(at.position, vec2(10.0, 2.0), "away from the side that stays");
        assert!((at.scale - vec2(1.0, 3.0)).length() < 1e-5, "its Y lies along X");
        let nothing = Motion::Scale {
            by: Vec3::ZERO,
            axes: WORLD,
            from: None,
        };
        let Pose::Flat(at) = nothing.apply(&flat(0.0, 0.0)) else {
            panic!()
        };
        assert!(at.scale.min_element() > 0.0, "never to nothing");
    }

    #[test]
    fn steps_end_on_the_grid_or_count_from_the_start() {
        let mut steps = Steps {
            length: 0.5,
            angle: 0.1,
            factor: 0.1,
            on_grid: true,
        };
        let start = vec3(0.2, 0.7, 0.0);
        let by = steps.length(vec3(1.0, 9.0, 0.0), &WORLD, [true, false, true], start);
        assert!((start + by - vec3(1.0, 0.7, 0.0)).length() < 1e-5, "{by}");
        steps.on_grid = false;
        let by = steps.length(vec3(1.1, 9.0, 0.0), &WORLD, [true, false, false], start);
        assert!((by - vec3(1.0, 0.0, 0.0)).length() < 1e-5, "{by}");
    }

    #[test]
    fn typed_numbers_go_to_the_free_axes() {
        let to = |numbers: &[f32], mode, free| typed(numbers, mode, &WORLD, free, Vec3::Z, None).unwrap();
        assert_eq!(
            to(&[2.5], Mode::Move, [true, false, false]),
            Motion::Move(vec3(2.5, 0.0, 0.0))
        );
        assert_eq!(
            to(&[1.0, 2.0], Mode::Move, [true, false, true]),
            Motion::Move(vec3(1.0, 0.0, 2.0))
        );
        let Motion::Scale { by, .. } = to(&[2.0], Mode::Scale, [true; 3]) else {
            panic!()
        };
        assert_eq!(by, Vec3::splat(2.0));
    }
}
