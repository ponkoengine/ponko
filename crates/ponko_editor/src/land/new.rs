//! New ground: its files, and an entity that shows it. Alone, in a shape or
//! as a picture says, or beside ground that is there, going on with it.

use std::path::PathBuf;

use eframe::egui::{Color32, ColorImage};
use glam::{DVec2, Vec3, dvec2};
use ponko::terrain::TerrainMap;

use super::form::{Form, Heights};
use super::{looks, store};
use crate::document::Id;
use crate::editor::Editor;
use crate::transform;
use crate::{level_view, placing, settings};

/// The most heights along a side.
pub const MOST: usize = 8193;

/// Where new ground goes, with the pictures of its layers.
const FOLDER: &str = "terrain";

/// What a new terrain is like.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub form: Form,
    /// How long a side is, in metres.
    pub size: f32,
    /// How far apart the heights are.
    pub every: f32,
    /// How deep and how high it can go.
    pub low: f32,
    pub high: f32,
    /// Which of all hills and islands.
    pub seed: u32,
    /// The picture's file and what is in it.
    pub picture: Option<(PathBuf, Heights)>,
    /// With grass, rock, sand and snow.
    pub layers: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            form: Form::Flat,
            size: 256.0,
            every: 1.0,
            low: -20.0,
            high: 80.0,
            seed: 1,
            picture: None,
            layers: true,
        }
    }
}

impl Plan {
    /// How many heights there are along a side.
    pub fn points(&self) -> usize {
        match (&self.picture, self.form) {
            // As it is in the picture, without a loss.
            (Some((_, picture)), Form::Picture) => picture.side.min(MOST),
            _ => ((self.size / self.every).round() as usize + 1).clamp(3, MOST),
        }
    }

    pub fn height(&self, at: DVec2) -> f32 {
        match (&self.picture, self.form) {
            (Some((_, picture)), Form::Picture) => self.low + picture.at(at) * (self.high - self.low),
            _ => self.form.height(at, self.size, self.low, self.high, self.seed),
        }
    }

    /// How deep the sea is where the ground of an island ends.
    fn floor(&self) -> f32 {
        let side = [dvec2(0.0, 0.5), dvec2(1.0, 0.5), dvec2(0.5, 0.0), dvec2(0.5, 1.0)];
        let least = side.map(|at| -self.height(at)).into_iter().fold(f32::MAX, f32::min);
        least.max(1.0)
    }

    /// It from above, with light from the side, `side` pixels wide.
    pub fn look(&self, side: usize) -> ColorImage {
        let place = |x: usize, y: usize| dvec2(x as f64, y as f64) / (side - 1) as f64;
        let heights: Vec<f32> = (0..side * side)
            .map(|i| self.height(place(i % side, i / side)))
            .collect();
        let step = self.size / (side - 1) as f32;
        let sea = self.form == Form::Island;
        let pixels = (0..side * side).map(|i| {
            let (x, y) = (i % side, i / side);
            let at = |x: usize, y: usize| heights[y.min(side - 1) * side + x.min(side - 1)];
            let height = at(x, y);
            let slope = glam::vec2(at(x + 1, y) - height, at(x, y + 1) - height) / step;
            let light = (0.72 - 0.55 * (slope.x + slope.y)).clamp(0.25, 1.15);
            let color = if sea && height < 0.0 {
                let deep = (height / self.low.min(-1.0) * 1.4).clamp(0.0, 1.0);
                return mix([92.0, 158.0, 178.0], [42.0, 92.0, 128.0], deep, 1.0);
            } else if slope.length() > 0.73 {
                [150.0, 144.0, 138.0]
            } else if sea && height < 1.4 {
                [226.0, 204.0, 156.0]
            } else {
                [134.0, 168.0, 88.0]
            };
            let up = ((height - self.low) / (self.high - self.low)).clamp(0.0, 1.0);
            mix(color, [246.0; 3], (up - 0.55).max(0.0) * 1.2, light)
        });
        ColorImage::new([side, side], pixels.collect())
    }
}

fn mix(a: [f32; 3], b: [f32; 3], part: f32, light: f32) -> Color32 {
    let [r, g, b] = std::array::from_fn(|c| ((a[c] + (b[c] - a[c]) * part) * light).clamp(0.0, 255.0) as u8);
    Color32::from_rgb(r, g, b)
}

/// Gives all of `map` the heights that `height` says of a place, 0 to 1
/// from edge to edge.
pub fn shape(map: &mut TerrainMap, height: impl Fn(DVec2) -> f32 + Sync) {
    let n = map.points();
    let last = (n - 1) as f64;
    // A row a time: large ground has millions.
    let rows = std::thread::available_parallelism().map_or(4, usize::from).min(n);
    let part = n.div_ceil(rows);
    let heights: Vec<Vec<f32>> = std::thread::scope(|scope| {
        let parts = (0..n).step_by(part).map(|from| {
            let height = &height;
            scope.spawn(move || {
                let all = (from..(from + part).min(n)).flat_map(|z| (0..n).map(move |x| (x, z)));
                all.map(|(x, z)| height(dvec2(x as f64, z as f64) / last)).collect()
            })
        });
        let parts: Vec<_> = parts.collect();
        parts.into_iter().map(|part| part.join().unwrap_or_default()).collect()
    });
    for ((x, z), height) in map.all().points().zip(heights.into_iter().flatten()) {
        map.set_height(x, z, height);
    }
}

fn write(editor: &mut Editor, map: &TerrainMap, name: &str) -> Result<(), String> {
    let project = editor.project.as_mut().ok_or("There is no project open")?;
    for (file, bytes) in map.files(name) {
        settings::write_bytes(&project.file(&file), &bytes).map_err(|e| format!("{file}: {e}"))?;
    }
    project.rescan();
    Ok(())
}

/// Writes a new terrain and puts it into the level in front, in the middle
/// of what is seen.
///
/// # Errors
/// Says what went wrong.
pub fn put(editor: &mut Editor, plan: &Plan) -> Result<(), String> {
    if plan.form == Form::Picture && plan.picture.is_none() {
        return Err("Choose the picture first".into());
    }
    let mut map = TerrainMap::flat(plan.points(), plan.size, plan.low..=plan.high, 0.0);
    if plan.form != Form::Flat {
        shape(&mut map, |at| plan.height(at));
    }
    let project = editor.project.as_ref().ok_or("There is no project open")?;
    if plan.layers {
        let mut layers = looks::layers(&project.file(FOLDER), plan.high)?;
        if plan.form != Form::Island {
            // Only a coast has a beach by itself.
            let sand = layers.iter_mut().find(|layer| layer.texture.ends_with("sand.png"));
            sand.into_iter().for_each(|layer| layer.rule = None);
        }
        map.set_layers(layers).map_err(|e| e.to_string())?;
    }
    let name = project.free_name(FOLDER, "terrain", ".json");
    let front = editor.level().ok_or("There is no level open")?;
    let (front, place) = (front.name.clone(), level_view::middle(front));
    write(editor, &map, &name)?;
    let mut level = editor.take_level(&front).ok_or("There is no level open")?;
    let made = editor.project.as_ref().map(|project| {
        let entity = level.entity_for(project, &name, place)?;
        let seas = |id: &Id| level.doc.component(*id, "Water").is_some();
        let sea = plan.form == Form::Island && !level.doc.ids().iter().any(seas);
        let zero = entity
            .get("Transform3D")
            .map_or(0.0, |at| transform::read_3d(at).position.y);
        let id = level.doc.edit("New Terrain", |tx| {
            let id = tx.spawn(entity);
            if sea {
                let sea = tx.spawn(crate::document::Entity::new(
                    serde_json::json!({ "EntityName": "Sea", "Water": crate::entities::sea(plan.floor()) }),
                ));
                let at = Vec3::Y * zero;
                transform::place_3d(tx, sea, &ponko::d3::Transform::at(at));
            }
            id
        });
        level.selection.set([id]);
        super::with(|land| land.last = Some(id));
        Ok(())
    });
    editor.put_level(level);
    editor.tool = super::TERRAIN;
    made.unwrap_or(Ok(()))
}

/// The sides of ground, with the way to what lies there.
pub const SIDES: [Vec3; 4] = [Vec3::NEG_X, Vec3::X, Vec3::NEG_Z, Vec3::Z];

/// Makes ground beside that of entity `id`, towards `side`: it goes on with
/// the heights and the paint of all it touches, and gets even further in.
///
/// # Errors
/// Says what went wrong.
pub fn beside(editor: &mut Editor, id: Id, side: Vec3) -> Result<(), String> {
    let level = editor.level().ok_or("There is no level open")?;
    let stage = level.stage_now().ok_or("The level isn't there yet")?;
    let tiles = super::field::tiles(&level.doc, stage, &crate::ids::Ids::default());
    let main = tiles
        .iter()
        .find(|tile| tile.id == id)
        .ok_or("There is no ground there")?;
    let corner = main.corner + side * main.size;
    let mut map = store::with(&main.file, TerrainMap::clone)?;
    let (layers, limits) = (map.layers().to_vec(), map.limits());
    // What it touches, with the way there.
    let near = |place: Vec3| (place - corner).abs().max_element() < main.spacing * 0.01;
    let mut touches = Vec::new();
    for side in SIDES {
        let there = tiles.iter().find(|tile| near(tile.corner - side * main.size));
        if let Some(tile) = there.filter(|tile| tile.points == main.points && tile.size == main.size) {
            touches.push((side, store::with(&tile.file, TerrainMap::clone)?));
        }
    }
    let last = map.points() - 1;
    // The point on the edge of a neighbour next to a place of the new one,
    // and how far away it is, 0 to 1.
    let across = |side: Vec3, at: DVec2, last: usize| {
        let along = |v: f64| ((v * last as f64).round() as usize).min(last);
        if side.x < 0.0 {
            (last, along(at.y), at.x)
        } else if side.x > 0.0 {
            (0, along(at.y), 1.0 - at.x)
        } else if side.z < 0.0 {
            (along(at.x), last, at.y)
        } else {
            (along(at.x), 0, 1.0 - at.y)
        }
    };
    // It comes down to the mean height of the edges, but not to a peak.
    let edge = |(side, map): &(Vec3, TerrainMap), i: usize| {
        let at = i as f64 / last as f64;
        let place = if side.x == 0.0 {
            dvec2(at, f64::from(side.z > 0.0))
        } else {
            dvec2(f64::from(side.x > 0.0), at)
        };
        let (x, z, _) = across(*side, place, last);
        map.height(x, z)
    };
    let mut all: Vec<f32> = touches
        .iter()
        .flat_map(|t| (0..=last).map(move |i| edge(t, i)))
        .collect();
    all.sort_by(f32::total_cmp);
    let base = all.get(all.len() / 4).copied().unwrap_or(0.0);
    let height = |at: DVec2| {
        let (mut sum, mut whole) = (f64::from(base), 1.0);
        for (side, map) in &touches {
            let (x, z, far) = across(*side, at, last);
            if far <= 1e-9 {
                return map.height(x, z);
            }
            // Soft enough that a cliff on the edge ends in a slope.
            let part = (0.16 / far).powi(3);
            sum += f64::from(map.height(x, z)) * part;
            whole += part;
        }
        (sum / whole) as f32
    };
    map = TerrainMap::flat(map.points(), map.size(), limits, base);
    shape(&mut map, height);
    map.set_layers(layers).map_err(|e| e.to_string())?;
    let points = map.weight_side();
    if points > 1 {
        let reach = f64::from((12.0 / main.size).min(0.2));
        for (side, map_there) in touches.iter().filter(|(_, map)| map.weight_side() == points) {
            for (x, z) in map.all_weights().points() {
                let at = dvec2(x as f64, z as f64) / (points - 1) as f64;
                let (i, j, far) = across(*side, at, points - 1);
                if far >= reach {
                    continue;
                }
                let there = map_there.weights_at(i, j);
                let part = super::brush::soft(1.0 - (far / reach) as f32);
                let painted = f32::from(map_there.painted_at(i, j)) * part;
                let now = map.weights_at(x, z);
                let own = |l: usize| f32::from(now[l]) + (f32::from(there[l]) - f32::from(now[l])) * part;
                if painted > f32::from(map.painted_at(x, z)) || far <= 1e-9 {
                    map.set_weights_at(x, z, std::array::from_fn(|l| own(l).round() as u8));
                    map.set_painted_at(x, z, painted.round() as u8);
                }
            }
        }
    }
    let entity = level.doc.entity(id).cloned().ok_or("There is no ground there")?;
    let (folder, title) = main.name.rsplit_once('/').unwrap_or(("", &main.name));
    let stem = title.strip_suffix(".json").unwrap_or(title);
    let stem = stem
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .trim_end_matches('-');
    let project = editor.project.as_ref().ok_or("There is no project open")?;
    let name = project.free_name(folder, stem, ".json");
    let front = level.name.clone();
    write(editor, &map, &name)?;
    let mut level = editor.take_level(&front).ok_or("There is no level open")?;
    let mut entity = (*entity).clone();
    entity
        .components
        .insert("TerrainFile".into(), serde_json::json!({ "path": name }));
    let entity = placing::named(entity, &name);
    level.doc.edit("New Terrain Beside", |tx| {
        let id = tx.spawn(entity);
        let at = ponko::d3::Transform::at(corner);
        transform::place_3d(tx, id, &at);
        super::with(|land| land.last = Some(id));
    });
    editor.put_level(level);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_go_out_to_a_picture_of_ground_and_come_in_again_without_a_loss() {
        let hill = Plan {
            form: Form::Hills,
            size: 64.0,
            ..Plan::default()
        };
        let mut there = TerrainMap::flat(hill.points(), hill.size, hill.low..=hill.high, 0.0);
        shape(&mut there, |at| hill.height(at));
        let folder = std::env::temp_dir().join(format!("ponko-heights-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("ground-heights.png");
        let (_, bytes) = there
            .files("ground.json")
            .into_iter()
            .find(|(n, _)| n.ends_with("heights.png"))
            .unwrap();
        std::fs::write(&file, bytes).unwrap();
        let picture = Heights::read(&file).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let back = Plan {
            form: Form::Picture,
            picture: Some((file, picture)),
            ..hill
        };
        let mut here = TerrainMap::flat(back.points(), back.size, back.low..=back.high, 0.0);
        shape(&mut here, |at| back.height(at));
        assert_eq!(here.points(), there.points());
        let same = here
            .all()
            .points()
            .all(|(x, z)| here.height(x, z) == there.height(x, z));
        assert!(same, "every height as it was");
    }
}
