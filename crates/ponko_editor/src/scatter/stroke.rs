//! A stroke that makes a scatter denser or thinner. How much it does at a
//! point is how near the brush came to it, whatever the frame rate, and going
//! over a place twice changes nothing more.

use std::collections::HashMap;
use std::path::PathBuf;

use glam::{IVec2, Vec2, Vec3, ivec2, vec2};
use ponko::terrain::ScatterMap;

use super::{Target, store};
use crate::document::Document;

/// What it paints with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brush {
    pub radius: f32,
    /// How dense it is under it afterwards, 0 to 1.
    pub density: f32,
    pub edge: f32,
}

pub struct Stroke {
    file: PathBuf,
    /// Where the scatter's entity is.
    origin: Vec3,
    before: ScatterMap,
    /// Whether it wasn't as on the disk then.
    dirty: bool,
    map: ScatterMap,
    /// How much the brush did at each point, 0 to 1.
    done: HashMap<IVec2, f32>,
    last: Option<Vec2>,
    erases: bool,
}

/// How much a brush does at a part of its radius.
fn fades(part: f32, edge: f32) -> f32 {
    let along = ((1.0 - part) / edge.max(1e-3)).clamp(0.0, 1.0);
    along * along * (3.0 - 2.0 * along)
}

impl Stroke {
    /// # Errors
    /// Says why the scatter can't be read.
    pub fn new(target: &Target) -> Result<Self, String> {
        let before = store::with(&target.file, ScatterMap::clone)?;
        Ok(Self {
            file: target.file.clone(),
            origin: target.at,
            dirty: store::is_dirty(&target.file),
            map: before.clone(),
            before,
            done: HashMap::new(),
            last: None,
            erases: false,
        })
    }

    /// Goes on to `at` in the world. `on_model` says how high the model is
    /// that is painted there, if it is none of the terrain.
    pub fn go(&mut self, brush: Brush, at: Vec3, on_model: &mut dyn FnMut(Vec2) -> Option<f32>) {
        self.erases = brush.density == 0.0;
        let to = vec2(at.x - self.origin.x, at.z - self.origin.z);
        let from = self.last.replace(to).unwrap_or(to);
        let every = self.map.every();
        // A thin one still paints the point it is on.
        let radius = brush.radius.max(every * 0.75);
        let low = ((from.min(to) - radius) / every).floor().as_ivec2();
        let high = ((from.max(to) + radius) / every).ceil().as_ivec2();
        let mut other = false;
        for (x, z) in (low.y..high.y).flat_map(|z| (low.x..high.x).map(move |x| (x, z))) {
            let point = ivec2(x, z);
            let middle = (point.as_vec2() + 0.5) * every;
            let along = to - from;
            let part = (middle - from).dot(along) / along.length_squared().max(1e-9);
            let far = middle.distance(from + along * part.clamp(0.0, 1.0));
            if far >= radius {
                continue;
            }
            let part = fades(far / radius, brush.edge);
            let known = self.done.get(&point).copied();
            if known.is_some_and(|known| known >= part) {
                continue;
            }
            self.done.insert(point, part);
            let was = f32::from(self.before.density(point));
            let now = was + (brush.density * 255.0 - was) * part;
            self.map.set_density(point, now.round() as u8);
            if known.is_none() && brush.density > 0.0 {
                let height = on_model(middle + vec2(self.origin.x, self.origin.z));
                self.map.set_model_height(point, height.map(|h| h - self.origin.y));
            }
            other = true;
        }
        if other {
            store::put(&self.file, self.map.clone());
        }
    }

    /// About how many pieces what it painted has room for.
    pub fn hopes_for(&self) -> f32 {
        let every = self.map.every();
        let dense = self.done.keys().map(|&at| f32::from(self.map.density(at)) / 255.0);
        dense.sum::<f32>() * every * every * self.map.rules.per_100_m2 / 100.0
    }

    /// The pointer left the ground: it goes on where it comes back.
    pub fn lift(&mut self) {
        self.last = None;
    }

    pub fn erases(&self) -> bool {
        self.erases
    }

    /// Ends it, as one step to undo.
    pub fn end(self, doc: &mut Document, label: &str) {
        if self.map == self.before {
            store::put_back(&self.file, self.before, self.dirty);
            return;
        }
        super::keep(doc, &self.file, label, None, self.before, self.map);
    }

    pub fn cancel(self) {
        store::put_back(&self.file, self.before, self.dirty);
    }
}

#[cfg(test)]
mod tests {
    use ponko::terrain::ScatterItem;

    use super::*;

    fn stroke(before: ScatterMap) -> Stroke {
        Stroke {
            file: PathBuf::from("/nowhere/forest.json"),
            origin: Vec3::ZERO,
            map: before.clone(),
            before,
            dirty: false,
            done: HashMap::new(),
            last: None,
            erases: false,
        }
    }

    #[test]
    fn a_stroke_does_the_same_in_few_steps_as_in_many() {
        let brush = Brush {
            radius: 5.0,
            density: 0.8,
            edge: 0.5,
        };
        let go = |steps: usize| {
            let mut stroke = stroke(ScatterMap::new([ScatterItem::new("a.glb")]));
            for i in 0..=steps {
                stroke.go(brush, Vec3::new(i as f32 / steps as f32 * 40.0, 0.0, 3.0), &mut |_| {
                    None
                });
            }
            stroke
        };
        let (few, many) = (go(2), go(64));
        assert_eq!(few.map.density(ivec2(20, 3)), 204);
        assert_eq!(few.map.density(ivec2(20, 9)), 0);
        for (x, z) in (-6..46).flat_map(|z| (-6..46).map(move |x| (x, z))) {
            let [a, b] = [&few, &many].map(|s| i32::from(s.map.density(ivec2(x, z))));
            assert!((a - b).abs() <= 2, "{x} {z}: {a} and {b}");
        }
    }

    #[test]
    fn erasing_leaves_what_is_beside_it_and_a_model_height_goes_with_what_was_painted_there() {
        let mut map = ScatterMap::new([ScatterItem::new("a.glb")]);
        for (x, z) in (0..20).flat_map(|z| (0..20).map(move |x| (x, z))) {
            map.set_density(ivec2(x, z), 255);
        }
        let mut brush = Brush {
            radius: 4.0,
            density: 0.0,
            edge: 0.2,
        };
        let mut stroke = stroke(map);
        stroke.go(brush, Vec3::new(10.0, 0.0, 10.0), &mut |_| None);
        assert_eq!(stroke.map.density(ivec2(10, 10)), 0);
        assert_eq!(stroke.map.density(ivec2(2, 2)), 255);
        (brush.density, stroke.done) = (1.0, HashMap::new());
        stroke.go(brush, Vec3::new(10.0, 0.0, 10.0), &mut |at| {
            (at.x > 10.0).then_some(6.0)
        });
        assert_eq!(stroke.map.model_height(ivec2(11, 10)), Some(6.0));
        assert_eq!(stroke.map.model_height(ivec2(8, 10)), None);
    }
}
