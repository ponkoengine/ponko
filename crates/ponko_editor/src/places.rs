//! Where every entity of a level is, and the shape it shows there: kept up
//! to date with the document by the stage, so that finding what is under
//! the pointer among ten thousand entities reads no JSON.

use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Instant;

use ponko::prelude::*;
use ponko::{d2, d3};
use serde_json::Value;

use crate::document::{Document, Id};
use crate::shapes::{Hit, Loops, Picture, Shape};
use crate::transform;

/// A sprite as it lies in the level.
#[derive(Clone, Debug)]
pub struct Quad {
    /// Around it, from the top left of the image.
    pub corners: [Vec2; 4],
    /// The same before it is turned and scaled, seen from where it is.
    pub covers: Rect,
    /// What is higher is drawn over what is lower.
    pub z: f32,
    /// The part of the image it shows, in pixels.
    pub region: [Vec2; 2],
    pub image: String,
    pub picture: Option<Arc<Picture>>,
}

impl Quad {
    pub fn bounds(&self) -> [Vec2; 2] {
        bounds(&self.corners)
    }

    /// Has the same lie at `at`.
    pub fn shift(&mut self, at: &d2::Transform) {
        self.corners = corners(at, self.covers);
    }

    /// Lines around what can be seen of it, in the world.
    pub fn outline(&self) -> Loops {
        let [min, max] = self.region;
        let loops = self.picture.as_ref().map(|picture| picture.outline(min, max));
        let Some(loops) = loops.filter(|loops| !loops.is_empty()) else {
            return vec![self.corners.to_vec()];
        };
        let placed = |line: &Vec<Vec2>| line.iter().map(|p| self.at_pixel(*p)).collect();
        loops.iter().map(placed).collect()
    }

    /// Whether something can be seen of it at `point` of the world.
    pub fn hit(&self, point: Vec2) -> bool {
        let [origin, right, _, down] = self.corners;
        let (x, y, off) = (right - origin, down - origin, point - origin);
        let area = x.perp_dot(y);
        if area.abs() < 1e-12 {
            return false;
        }
        let part = vec2(off.perp_dot(y), x.perp_dot(off)) / area;
        if part.min_element() < 0.0 || part.max_element() > 1.0 {
            return false;
        }
        let [min, max] = self.region;
        let pixel = min + part * (max - min);
        self.picture.as_ref().is_none_or(|picture| picture.is_seen(pixel))
    }

    /// The point of the world of a pixel of the region.
    pub fn at_pixel(&self, pixel: Vec2) -> Vec2 {
        let [origin, right, _, down] = self.corners;
        let part = pixel / (self.region[1] - self.region[0]).max(Vec2::splat(1e-6));
        origin + (right - origin) * part.x + (down - origin) * part.y
    }
}

/// The lowest and the highest corner of the box around `points`.
pub fn bounds(points: &[Vec2]) -> [Vec2; 2] {
    let min = points.iter().copied().fold(Vec2::INFINITY, Vec2::min);
    let max = points.iter().copied().fold(Vec2::NEG_INFINITY, Vec2::max);
    [min, max]
}

/// A model as it stands in the level.
#[derive(Clone, Debug)]
pub struct Body {
    pub at: d3::Transform,
    pub shape: Arc<Shape>,
    /// The sphere around it.
    pub center: Vec3,
    pub radius: f32,
    /// A figure as it is drawn now; `shape` is it at rest.
    pub posed: Option<Arc<Posed>>,
}

/// A figure in a pose.
#[derive(Debug)]
pub struct Posed {
    pub pose: Vec<d3::Transform>,
    pub shape: Shape,
    pub since: Instant,
}

impl Body {
    pub fn new(at: d3::Transform, shape: Arc<Shape>) -> Self {
        let radius = (shape.max - shape.min).length() / 2.0 * at.scale.abs().max_element();
        Self {
            center: at.matrix().transform_point3(shape.middle()),
            at,
            shape,
            radius,
            posed: None,
        }
    }

    /// The same one at `at`.
    pub fn moved(&self, at: d3::Transform) -> Self {
        let body = Self::new(at, self.shape.clone());
        match &self.posed {
            Some(posed) => body.in_pose(posed.clone()),
            None => body,
        }
    }

    /// The same one in a pose.
    pub fn in_pose(self, posed: Arc<Posed>) -> Self {
        let (min, max) = (posed.shape.min, posed.shape.max);
        Self {
            radius: (max - min).length() / 2.0 * self.at.scale.abs().max_element(),
            center: self.at.matrix().transform_point3(posed.shape.middle()),
            posed: Some(posed),
            ..self
        }
    }

    /// The first place where the ray meets it as it is drawn.
    pub fn hit(&self, from: Vec3, dir: Vec3) -> Option<Hit> {
        let shape = self.posed.as_ref().map_or(&*self.shape, |posed| &posed.shape);
        shape.hit(&self.at, from, dir)
    }
}

/// One entity: its place in 2D and 3D, and what it shows there.
#[derive(Clone, Debug, Default)]
pub struct Spot {
    pub flat: Option<d2::Transform>,
    pub solid: Option<d3::Transform>,
    pub quad: Option<Quad>,
    pub body: Option<Body>,
    /// It is drawn beside its place, by where the camera is.
    pub backdrop: Option<d2::Backdrop>,
}

impl Spot {
    pub fn new(doc: &Document, id: Id) -> Self {
        Self {
            flat: transform::world_2d(doc, id),
            solid: transform::world_3d(doc, id),
            quad: None,
            body: None,
            backdrop: None,
        }
    }

    /// How far beside its place it is drawn for a camera centered at `center`.
    pub fn moved(&self, center: Vec2) -> Vec2 {
        match (&self.backdrop, &self.flat) {
            (Some(b), Some(at)) => (center - at.position) * (Vec2::ONE - b.parallax),
            _ => Vec2::ZERO,
        }
    }

    /// The point of its picture, where its place is, that `point` of the
    /// world shows for a camera centered at `center`: of a backdrop, the
    /// same one of each repeat.
    pub fn unmoved(&self, point: Vec2, center: Vec2) -> Vec2 {
        let mut point = point - self.moved(center);
        if let (Some(b), Some(quad), Some(at)) = (&self.backdrop, &self.quad, &self.flat)
            && at.rotation == 0.0
        {
            let [min, max] = quad.bounds();
            let size = max - min;
            if b.repeat_x && size.x > 0.0 {
                point.x = min.x + (point.x - min.x).rem_euclid(size.x);
            }
            if b.repeat_y && size.y > 0.0 {
                point.y = min.y + (point.y - min.y).rem_euclid(size.y);
            }
        }
        point
    }
}

/// The two numbers of a field, as it is in a level.
fn pair(component: &Value, field: &str) -> Option<Vec2> {
    let list = component.get(field)?.as_array()?;
    Some(vec2(list.first()?.as_f64()? as f32, list.get(1)?.as_f64()? as f32))
}

/// How big a `SpriteSlice` makes its sprite.
pub fn slice_size(slice: &Value) -> Vec2 {
    pair(slice, "size").unwrap_or(d2::SpriteSlice::default().size)
}

/// Where the corners of `covers`, seen from `at`, are in the world.
fn corners(at: &d2::Transform, covers: Rect) -> [Vec2; 4] {
    let (turn, [min, max]) = (Vec2::from_angle(at.rotation), [covers.min, covers.max]);
    let corners = [min, vec2(max.x, min.y), max, vec2(min.x, max.y)];
    corners.map(|c| at.position + turn.rotate(c * at.scale))
}

/// The sprite of an entity at `at` that shows `region` of `image`, over
/// `covers` around where it is.
pub fn quad(at: &d2::Transform, covers: Rect, z: f32, region: Rect, image: String) -> Quad {
    Quad {
        corners: corners(at, covers),
        covers,
        z,
        region: [region.min, region.max],
        image,
        picture: None,
    }
}

/// The lines around a picture, as long as somebody has that.
type Drawn = (Weak<Picture>, Arc<Loops>);

/// The outlines of the parts of pictures shown so far, by where a picture is
/// in memory: one that was read or painted anew is another.
#[derive(Default)]
pub struct Outlines(HashMap<(usize, [i32; 4]), Drawn>);

impl Outlines {
    /// Lines around what `quad` shows, in the world.
    pub fn of(&mut self, quad: &Quad) -> Loops {
        let Some(picture) = &quad.picture else {
            return vec![quad.corners.to_vec()];
        };
        let [min, max] = quad.region;
        let key = [min.x, min.y, max.x, max.y].map(|v| v.round() as i32);
        let key = (Arc::as_ptr(picture) as usize, key);
        if !self.0.contains_key(&key) {
            self.0.retain(|_, (of, _)| of.strong_count() > 0);
            let loops = Arc::new(picture.outline(min, max));
            self.0.insert(key, (Arc::downgrade(picture), loops));
        }
        let loops = &self.0[&key].1;
        if loops.is_empty() {
            return vec![quad.corners.to_vec()];
        }
        let placed = |line: &Vec<Vec2>| line.iter().map(|p| quad.at_pixel(*p)).collect();
        loops.iter().map(placed).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_and_mirrored_sprite_is_hit_where_its_pixels_are() {
        // Only the left half of the image can be seen.
        let image = image::RgbaImage::from_fn(10, 10, |x, _| image::Rgba([255, 255, 255, if x < 5 { 255 } else { 0 }]));
        let at = d2::Transform {
            position: vec2(100.0, 50.0),
            rotation: std::f32::consts::FRAC_PI_2,
            scale: vec2(-2.0, 2.0),
        };
        let (covers, region) = (Vec2::splat(5.0), Vec2::splat(10.0));
        let [covers, region] = [(-covers, covers), (Vec2::ZERO, region)].map(|(min, max)| Rect { min, max });
        let mut quad = quad(&at, covers, 0.0, region, "a.png".into());
        // Mirrored the seen half is right, and turned that is down.
        assert!(quad.hit(vec2(100.0, 43.0)), "all of it before the image is read");
        quad.picture = Some(Arc::new(Picture::new(&image)));
        assert!(quad.hit(vec2(100.0, 57.0)));
        assert!(!quad.hit(vec2(100.0, 43.0)));
        assert!(!quad.hit(vec2(100.0, 61.0)), "past its edge");
        let mut outlines = Outlines::default();
        let lines = outlines.of(&quad);
        let [min, max] = bounds(&lines[0]);
        assert!((min - vec2(90.0, 50.0)).length() < 1e-3 && (max - vec2(110.0, 60.0)).length() < 1e-3);
        // Painted anew it has other lines.
        let full = image::RgbaImage::from_pixel(10, 10, image::Rgba([255; 4]));
        quad.picture = Some(Arc::new(Picture::new(&full)));
        let [min, max] = bounds(&outlines.of(&quad)[0]);
        assert!((min - vec2(90.0, 40.0)).length() < 1e-3 && (max - vec2(110.0, 60.0)).length() < 1e-3);
    }
}
