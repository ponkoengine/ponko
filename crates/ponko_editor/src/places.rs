//! Where every entity of a level is, and the shape it shows there: kept up
//! to date with the document by the stage, so that finding what is under
//! the pointer among ten thousand entities reads no JSON.

use std::collections::HashMap;
use std::sync::Arc;

use ponko::prelude::*;
use ponko::{d2, d3};
use serde_json::Value;

use crate::document::{Document, Id};
use crate::shapes::{Loops, Picture, Shape};
use crate::transform;

/// A sprite as it lies in the level.
#[derive(Clone, Debug)]
pub struct Quad {
    /// Around it, from the top left of the image.
    pub corners: [Vec2; 4],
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
}

impl Body {
    pub fn new(at: d3::Transform, shape: Arc<Shape>) -> Self {
        let radius = (shape.max - shape.min).length() / 2.0 * at.scale.abs().max_element();
        Self {
            center: at.matrix().transform_point3(shape.middle()),
            at,
            shape,
            radius,
        }
    }
}

/// One entity: its place in 2D and 3D, and what it shows there.
#[derive(Clone, Debug, Default)]
pub struct Spot {
    pub flat: Option<d2::Transform>,
    pub solid: Option<d3::Transform>,
    pub quad: Option<Quad>,
    pub body: Option<Body>,
}

impl Spot {
    pub fn new(doc: &Document, id: Id) -> Self {
        Self {
            flat: transform::world_2d(doc, id),
            solid: transform::world_3d(doc, id),
            quad: None,
            body: None,
        }
    }
}

/// The part of an image a sprite shows, if the component names one.
pub fn region(sprite: &Value) -> Option<[Vec2; 2]> {
    let region = sprite.get("region").filter(|r| r.is_object())?;
    let corner = |name: &str| {
        let list = region.get(name)?.as_array()?;
        Some(vec2(list.first()?.as_f64()? as f32, list.get(1)?.as_f64()? as f32))
    };
    Some([corner("min")?, corner("max")?])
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

/// The corners of a sprite at `at` showing `region` of its image, `size` big
/// if a slice says so.
pub fn corners(sprite: &Value, at: &d2::Transform, region: [Vec2; 2], size: Option<Vec2>) -> [Vec2; 4] {
    let pivot = pair(sprite, "pivot").unwrap_or(Vec2::splat(0.5));
    let (turn, size) = (Vec2::from_angle(at.rotation), size.unwrap_or(region[1] - region[0]));
    let corners = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y];
    corners.map(|c| at.position + turn.rotate((c - pivot) * size * at.scale))
}

/// The sprite of an entity with these [`corners`].
pub fn quad(sprite: &Value, at: &d2::Transform, region: [Vec2; 2], size: Option<Vec2>) -> Quad {
    Quad {
        corners: corners(sprite, at, region, size),
        z: sprite.get("z").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        region,
        image: sprite
            .get("texture")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        picture: None,
    }
}

/// The outlines of the parts of images shown so far.
#[derive(Default)]
pub struct Outlines(HashMap<(String, [i32; 4]), Arc<Loops>>);

impl Outlines {
    /// Lines around what `quad` shows, in the world.
    pub fn of(&mut self, quad: &Quad) -> Loops {
        let Some(picture) = &quad.picture else {
            return vec![quad.corners.to_vec()];
        };
        let [min, max] = quad.region;
        let key = [min.x, min.y, max.x, max.y].map(|v| v.round() as i32);
        let loops = self
            .0
            .entry((quad.image.clone(), key))
            .or_insert_with(|| Arc::new(picture.outline(min, max)));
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
    use serde_json::json;

    #[test]
    fn a_turned_and_mirrored_sprite_is_hit_where_its_pixels_are() {
        // Only the left half of the image can be seen.
        let image = image::RgbaImage::from_fn(10, 10, |x, _| image::Rgba([255, 255, 255, if x < 5 { 255 } else { 0 }]));
        let at = d2::Transform {
            position: vec2(100.0, 50.0),
            rotation: std::f32::consts::FRAC_PI_2,
            scale: vec2(-2.0, 2.0),
        };
        let mut quad = quad(
            &json!({ "texture": "a.png" }),
            &at,
            [Vec2::ZERO, Vec2::splat(10.0)],
            None,
        );
        // Mirrored the seen half is right, and turned that is down.
        assert!(quad.hit(vec2(100.0, 43.0)), "all of it before the image is read");
        quad.picture = Some(Arc::new(Picture::new(&image)));
        assert!(quad.hit(vec2(100.0, 57.0)));
        assert!(!quad.hit(vec2(100.0, 43.0)));
        assert!(!quad.hit(vec2(100.0, 61.0)), "past its edge");
        let lines = Outlines::default().of(&quad);
        let [min, max] = bounds(&lines[0]);
        assert!((min - vec2(90.0, 50.0)).length() < 1e-3 && (max - vec2(110.0, 60.0)).length() < 1e-3);
    }
}
