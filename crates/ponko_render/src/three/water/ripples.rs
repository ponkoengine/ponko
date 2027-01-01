//! Contact ripples: a step's values, for the compute pass (`ripples.wgsl`)
//! and for the same simulation on the CPU, on GPUs without compute shaders
//! (WebGL2). The damped wave equation on a grid, a fixed number of steps a
//! second, uploaded into the ripple target as the compute pass would leave
//! it: red the height, green how far it rose in the last step.

use crate::render::MaterialDesc;
use glam::{IVec2, Vec2, Vec4};

/// How many ripple contacts one step of the simulation takes; more wait
/// for the next steps.
pub const CONTACTS_PER_STEP: usize = 3;
/// How many steps the ripples take a second, on the simulation's clock.
pub const STEPS_PER_SECOND: f32 = 60.0;
/// The most steps one frame takes: after a longer frame (under 15 a
/// second) the ripples fall behind instead of slowing the next one down.
pub const MAX_STEPS: usize = 4;
/// How fast rings spread, in m/s, whatever the field's size and texels.
const SPEED: f32 = 3.0;
/// The most of a texel a wave crosses in a step, squared: at half a texel
/// the simulation starts to blow up. Rings on a field with texels finer
/// than some 7 cm are slower for it.
const MAX_REACH: f32 = 0.45;
/// How much of its speed the water keeps each step.
const DAMPING: f32 = 0.985;

/// One step's values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    /// The field's -x, -z corner, its side in metres, and how much of a
    /// texel a wave crosses in the step, squared.
    region: Vec4,
    /// How many texels the field's square moved since the last step.
    shift: IVec2,
    /// Contacts (x, z, radius, strength), radius 0 for none.
    contacts: [Vec4; CONTACTS_PER_STEP],
}

impl Step {
    /// A step of the field of `texels` a side over `region` (its -x, -z
    /// corner and side), moved by `shift` texels, with `contacts`.
    pub fn new(region: Vec4, texels: u32, shift: IVec2, mut contacts: [Vec4; CONTACTS_PER_STEP]) -> Self {
        let texel = region.z / texels.max(1) as f32;
        for c in contacts.iter_mut().filter(|c| c.z > 0.0) {
            // Wide enough for the field to hold.
            c.z = c.z.max(1.5 * texel);
        }
        let reach = SPEED / (STEPS_PER_SECOND * texel);
        Self {
            region: region.truncate().extend((reach * reach).min(MAX_REACH)),
            shift,
            contacts,
        }
    }

    /// The compute pass's values.
    pub fn material(&self) -> MaterialDesc {
        let [a, b, c] = self.contacts;
        MaterialDesc {
            custom: [self.region, a, b, c],
            texture_transform: crate::render::TextureTransform::IDENTITY.with_offset(self.shift.as_vec2()),
            ..Default::default()
        }
    }
}

/// The ripple field, stepped on the CPU.
#[derive(Debug, Clone, PartialEq)]
pub struct CpuRipples {
    side: usize,
    /// The heights now.
    now: Vec<f32>,
    /// How far they rose in the last step.
    rise: Vec<f32>,
    next: Vec<f32>,
    /// The upload, kept between frames (RGBA half floats).
    upload: Vec<u8>,
    /// Whether the field is all still (nothing to step or upload).
    still: bool,
}

impl CpuRipples {
    pub fn new(side: u32) -> Self {
        let n = side.max(1) as usize;
        Self {
            side: n,
            now: vec![0.0; n * n],
            rise: vec![0.0; n * n],
            next: vec![0.0; n * n],
            upload: vec![0; n * n * 8],
            still: true,
        }
    }

    /// The height now at texel (x, z).
    #[cfg(test)]
    pub fn height(&self, x: usize, z: usize) -> f32 {
        self.now[z * self.side + x]
    }

    /// One step of the simulation. Returns whether anything changed (and
    /// the field needs uploading).
    pub fn step(&mut self, step: &Step) -> bool {
        let touched = step.contacts.iter().any(|c| c.z > 0.0);
        if self.still && !touched {
            return false;
        }
        self.shift(step.shift);
        let (n, region) = (self.side, step.region);
        let mut moving = false;
        self.next.fill(0.0);
        // The outermost texels hold still.
        for z in 1..n.saturating_sub(1) {
            for x in 1..n - 1 {
                let i = z * n + x;
                let here = self.now[i];
                let around = self.now[i + 1] + self.now[i - 1] + self.now[i + n] + self.now[i - n];
                let rise = self.rise[i] * DAMPING + (around - 4.0 * here) * region.w;
                let mut next = here + rise;
                if touched {
                    // A contact pushes the water down, at rest.
                    let uv = Vec2::new((x as f32 + 0.5) / n as f32, (z as f32 + 0.5) / n as f32);
                    let world = Vec2::new(region.x, region.y) + uv * region.z;
                    let mut pushed = 0.0;
                    for c in step.contacts.iter().filter(|c| c.z > 0.0) {
                        let d = world.distance(Vec2::new(c.x, c.y)) / c.z;
                        pushed += c.w * (1.0 - d * d).max(0.0);
                    }
                    next -= pushed;
                }
                moving |= next.abs() >= STILL || here.abs() >= STILL;
                self.next[i] = next;
                self.rise[i] = rise;
            }
        }
        std::mem::swap(&mut self.now, &mut self.next);
        self.still = !moving;
        if self.still {
            self.now.fill(0.0);
            self.rise.fill(0.0);
        }
        // A field that just went still is uploaded once more, all zero.
        true
    }

    /// Moves the field by `by` texels the other way: its square moved by
    /// as many. Still water comes in at the edges.
    fn shift(&mut self, by: IVec2) {
        if by == IVec2::ZERO {
            return;
        }
        let n = self.side as i32;
        for field in [&mut self.now, &mut self.rise] {
            self.next.fill(0.0);
            for z in (-by.y).max(0)..(n - by.y).min(n) {
                let (from, to) = ((-by.x).clamp(0, n), (n - by.x).clamp(0, n));
                if from < to {
                    let row = (z * n) as usize;
                    let old = ((z + by.y) * n + by.x + from) as usize;
                    let len = (to - from) as usize;
                    self.next[row + from as usize..][..len].copy_from_slice(&field[old..][..len]);
                }
            }
            std::mem::swap(field, &mut self.next);
        }
    }

    /// The field as the ripple target holds it.
    pub fn upload(&mut self) -> &[u8] {
        for (texel, (now, rise)) in self
            .upload
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(self.now.iter().zip(&self.rise))
        {
            let [r, g, b, a] = [*now, *rise, 0.0, 1.0].map(super::spectrum::f16_bits);
            texel[0..2].copy_from_slice(&r.to_le_bytes());
            texel[2..4].copy_from_slice(&g.to_le_bytes());
            texel[4..6].copy_from_slice(&b.to_le_bytes());
            texel[6..8].copy_from_slice(&a.to_le_bytes());
        }
        &self.upload
    }
}

/// Ripples lower than this everywhere (in metres) are still water.
const STILL: f32 = 1e-5;

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [Vec4; CONTACTS_PER_STEP] = [Vec4::ZERO; CONTACTS_PER_STEP];

    fn touch(at: Vec2) -> [Vec4; CONTACTS_PER_STEP] {
        [Vec4::new(at.x, at.y, 0.6, 0.3), Vec4::ZERO, Vec4::ZERO]
    }

    /// A field of `texels` over 16 m around `center`.
    fn over(center: Vec2, texels: u32, shift: IVec2, contacts: [Vec4; CONTACTS_PER_STEP]) -> Step {
        Step::new(
            Vec4::new(center.x - 8.0, center.y - 8.0, 16.0, 1.0),
            texels,
            shift,
            contacts,
        )
    }

    /// How far out the front of the ring is along +x, in metres: the
    /// farthest slope a third of the steepest.
    fn front(field: &CpuRipples) -> f32 {
        let n = field.side;
        let slope = |x: usize| (field.height(x + 1, n / 2) - field.height(x - 1, n / 2)).abs();
        let steepest = (n / 2..n - 1).map(slope).fold(0.0, f32::max);
        let x = (n / 2..n - 1).rev().find(|&x| slope(x) > steepest / 3.0).unwrap();
        (x as f32 + 0.5 - n as f32 / 2.0) * 16.0 / n as f32
    }

    #[test]
    fn a_contact_spreads_into_a_ring_that_fades() {
        let mut field = CpuRipples::new(64);
        let still = over(Vec2::ZERO, 64, IVec2::ZERO, NONE);
        assert!(!field.step(&still), "a still field has nothing to do");
        assert!(field.step(&over(Vec2::ZERO, 64, IVec2::ZERO, touch(Vec2::ZERO))));
        let centre = field.height(32, 32);
        assert!(centre < -0.1, "the touch pushes the water down: {centre}");
        for _ in 0..60 {
            field.step(&still);
        }
        let highest = (0..64 * 64)
            .map(|i| field.height(i % 64, i / 64).abs())
            .fold(0.0, f32::max);
        assert!((0.005..0.1).contains(&highest), "it spread its height: {highest}");
        let mut steps = 60;
        while field.step(&still) {
            steps += 1;
            assert!(steps < 4000, "damped, it settles");
        }
        assert!((0..64 * 64).all(|i| field.height(i % 64, i / 64) == 0.0));
    }

    #[test]
    fn rings_spread_as_fast_on_a_field_of_any_quality() {
        let fronts = [64, 128, 256].map(|texels| {
            let mut field = CpuRipples::new(texels);
            field.step(&over(Vec2::ZERO, texels, IVec2::ZERO, touch(Vec2::ZERO)));
            for _ in 0..90 {
                field.step(&over(Vec2::ZERO, texels, IVec2::ZERO, NONE));
            }
            front(&field)
        });
        // A second and a half at 3 m/s, and the touch's own 0.6 m.
        for f in fronts {
            assert!((4.0..5.6).contains(&f), "the ring's front, in metres: {fronts:?}");
        }
    }

    #[test]
    fn rings_stay_where_they_are_while_the_field_moves() {
        let mut fixed = CpuRipples::new(64);
        let mut moving = CpuRipples::new(64);
        fixed.step(&over(Vec2::ZERO, 64, IVec2::ZERO, touch(Vec2::new(1.0, -0.5))));
        moving.step(&over(Vec2::ZERO, 64, IVec2::ZERO, touch(Vec2::new(1.0, -0.5))));
        let mut at = IVec2::ZERO;
        for i in 0..30 {
            // Texels are 25 cm wide.
            let shift = [IVec2::new(1, 0), IVec2::new(0, -1), IVec2::ZERO][i % 3];
            at += shift;
            fixed.step(&over(Vec2::ZERO, 64, IVec2::ZERO, NONE));
            moving.step(&over(at.as_vec2() * 0.25, 64, shift, NONE));
        }
        assert_eq!(at, IVec2::new(10, -10));
        for (x, z) in [(36, 30), (30, 24), (42, 28), (36, 20)] {
            let (a, b) = (fixed.height(x, z), moving.height(x - 10, z + 10));
            assert!((a - b).abs() < 1e-5, "texel {x}, {z}: {a} and {b}");
        }
        // Far off, nothing of it is left.
        moving.step(&over(Vec2::new(500.0, 0.0), 64, IVec2::new(64, 0), NONE));
        assert!((0..64 * 64).all(|i| moving.height(i % 64, i / 64) == 0.0));
    }
}
