//! The tiles of a map: the picture they are cut from, and what is said of
//! each: whether it is solid, how often it comes, what it is called.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{IVec2, Vec2, ivec2, vec2};
use serde_json::{Map as Object, Value, json};

use super::{Change, bare, beside, can_paint, property, set_property};

/// A tileset of a map.
#[derive(Debug, Clone)]
pub struct Set {
    /// Its place in the map's list.
    pub index: usize,
    /// The number its first tile has in the map.
    pub first: u32,
    /// Its own file; without one it is in the map's.
    pub file: Option<PathBuf>,
    map: PathBuf,
    pub json: Arc<Value>,
    /// Why its file can't be read.
    pub broken: Option<String>,
}

/// What a tile does to what comes against it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Holds {
    #[default]
    Nothing,
    Solid,
    /// Things jump up through it and stand on it.
    OneWay,
}

/// How much of a tile does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Cut {
    #[default]
    Whole,
    Bottom,
    Top,
    Left,
    Right,
    /// A slope that rises to the right, and one that falls.
    Rises,
    Falls,
    /// The same under a ceiling.
    HangsLeft,
    HangsRight,
    /// Something that was drawn.
    Drawn,
}

impl Cut {
    /// Those to choose from, with what they are called.
    pub const ALL: [(Self, &'static str); 9] = [
        (Self::Whole, "The whole tile"),
        (Self::Bottom, "The lower half"),
        (Self::Top, "The upper half"),
        (Self::Left, "The left half"),
        (Self::Right, "The right half"),
        (Self::Rises, "A slope up to the right"),
        (Self::Falls, "A slope down to the right"),
        (Self::HangsLeft, "A slope under the ceiling, on the left"),
        (Self::HangsRight, "A slope under the ceiling, on the right"),
    ];

    /// Its corners in a tile of one by one.
    pub fn corners(self) -> Vec<Vec2> {
        let at = vec2;
        const H: f32 = 0.5;
        match self {
            Self::Whole | Self::Drawn => vec![at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)],
            Self::Bottom => vec![at(0.0, H), at(1.0, H), at(1.0, 1.0), at(0.0, 1.0)],
            Self::Top => vec![at(0.0, 0.0), at(1.0, 0.0), at(1.0, H), at(0.0, H)],
            Self::Left => vec![at(0.0, 0.0), at(H, 0.0), at(H, 1.0), at(0.0, 1.0)],
            Self::Right => vec![at(H, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(H, 1.0)],
            Self::Rises => vec![at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)],
            Self::Falls => vec![at(0.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)],
            Self::HangsLeft => vec![at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0)],
            Self::HangsRight => vec![at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0)],
        }
    }
}

impl Set {
    pub(super) fn new(
        index: usize,
        first: u32,
        file: Option<PathBuf>,
        map: &Path,
        json: Arc<Value>,
        broken: Option<String>,
    ) -> Self {
        let map = map.to_path_buf();
        Self {
            index,
            first,
            file,
            map,
            json,
            broken,
        }
    }

    /// The tileset in `file`, without a map.
    pub fn alone(file: &Path) -> Option<Self> {
        let json = super::set(file).ok()?;
        Some(Self::new(0, 1, Some(file.to_path_buf()), file, json, None))
    }

    /// As it is after a change just made.
    pub fn now(&self) -> Self {
        let sets = super::get(&self.map).map(|map| super::sets(&map, &self.map));
        let own = sets
            .ok()
            .and_then(|sets| sets.into_iter().find(|set| set.index == self.index));
        own.unwrap_or_else(|| self.clone())
    }

    fn num(&self, key: &str) -> i32 {
        self.json[key].as_f64().unwrap_or(0.0).clamp(0.0, 1e6) as i32
    }

    pub fn name(&self) -> String {
        let own = self.json["name"].as_str().filter(|name| !name.is_empty());
        own.map_or_else(
            || {
                let stem = self.file.as_ref().and_then(|f| f.file_stem());
                stem.map_or_else(|| "Tiles".into(), |s| s.to_string_lossy().into_owned())
            },
            str::to_string,
        )
    }

    /// Its picture. One of single pictures has none.
    pub fn image(&self) -> Option<PathBuf> {
        let image = self.json["image"].as_str().filter(|image| !image.is_empty())?;
        Some(beside(self.file.as_ref().unwrap_or(&self.map), image))
    }

    pub fn tile(&self) -> IVec2 {
        ivec2(self.num("tilewidth"), self.num("tileheight")).max(IVec2::ONE)
    }

    pub fn image_size(&self) -> IVec2 {
        ivec2(self.num("imagewidth"), self.num("imageheight"))
    }

    pub fn margin(&self) -> i32 {
        self.num("margin")
    }

    pub fn spacing(&self) -> i32 {
        self.num("spacing")
    }

    pub fn columns(&self) -> i32 {
        match self.num("columns") {
            0 => self.fits().x.max(1),
            columns => columns,
        }
    }

    pub fn count(&self) -> u32 {
        match self.num("tilecount") {
            0 => (self.fits().x * self.fits().y).max(0) as u32,
            count => count as u32,
        }
    }

    pub fn rows(&self) -> i32 {
        let columns = self.columns();
        (self.count() as i32 + columns - 1) / columns
    }

    fn fits(&self) -> IVec2 {
        fits(self.image_size(), self.tile(), self.margin(), self.spacing())
    }

    /// Where tile `id` is in its picture, in tiles.
    pub fn at(&self, id: u32) -> IVec2 {
        ivec2(id as i32 % self.columns(), id as i32 / self.columns())
    }

    /// The tile there.
    pub fn id_at(&self, at: IVec2) -> Option<u32> {
        let inside = at.cmpge(IVec2::ZERO).all() && at.x < self.columns();
        let id = at.y * self.columns() + at.x;
        (inside && id < self.count() as i32).then_some(id as u32)
    }

    /// The corner of tile `id` in the picture, in pixels.
    pub fn pixel(&self, id: u32) -> IVec2 {
        self.at(id) * (self.tile() + self.spacing()) + self.margin()
    }

    /// Whether it can be changed: it is in JSON.
    pub fn is_ours(&self) -> bool {
        let file = self.file.as_ref().unwrap_or(&self.map);
        self.broken.is_none() && can_paint(&file.to_string_lossy())
    }

    pub fn has(&self, gid: u32) -> bool {
        let gid = super::cells::tile(gid);
        gid >= self.first && gid - self.first < self.count()
    }

    /// What is said of tile `id`.
    pub fn about(&self, id: u32) -> &Value {
        let list = self.json["tiles"].as_array();
        let found = list.into_iter().flatten().find(|tile| tile["id"] == id);
        found.unwrap_or(&Value::Null)
    }

    /// The step that has `with` change its JSON.
    pub fn change(&self, with: impl FnOnce(&mut Value)) -> Option<Change> {
        if !self.is_ours() {
            return None;
        }
        let Some(file) = &self.file else {
            return Change::map(&self.map, |map| {
                let head = Arc::make_mut(&mut map.head);
                with(&mut head["tilesets"][self.index]);
            });
        };
        let mut after = Value::clone(&self.json);
        with(&mut after);
        (after != *self.json).then(|| Change::Set {
            file: file.clone(),
            before: self.json.clone(),
            after: Arc::new(after),
        })
    }

    /// The step that has `with` change what is said of each of `ids`.
    pub fn change_tiles(&self, ids: &[u32], with: impl Fn(&mut Value)) -> Option<Change> {
        self.change(|set| {
            for id in ids {
                change_tile(set, *id, &with);
            }
        })
    }
}

fn change_tile(set: &mut Value, id: u32, with: impl Fn(&mut Value)) {
    if !set["tiles"].is_array() {
        set["tiles"] = json!([]);
    }
    let Some(list) = set["tiles"].as_array_mut() else {
        return;
    };
    let order = |tile: &Value| tile["id"].as_u64().unwrap_or(0);
    let at = match list.binary_search_by_key(&u64::from(id), order) {
        Ok(at) => at,
        // One of Tiled's old versions wrote them in another order.
        Err(at) => list.iter().position(|tile| tile["id"] == id).unwrap_or_else(|| {
            list.insert(at, json!({ "id": id }));
            at
        }),
    };
    with(&mut list[at]);
    if list[at].as_object().is_none_or(|tile| tile.len() < 2) {
        list.remove(at);
    }
    if list.is_empty()
        && let Some(set) = set.as_object_mut()
    {
        set.remove("tiles");
    }
}

/// How many tiles fit into a picture, across and down.
pub fn fits(image: IVec2, tile: IVec2, margin: i32, spacing: i32) -> IVec2 {
    let step = (tile + spacing).max(IVec2::ONE);
    ((image - 2 * margin + spacing) / step).max(IVec2::ZERO)
}

/// What a tile holds, and how much of it.
pub fn holds(about: &Value) -> (Holds, Cut) {
    let yes = |name: &str| property(about, name) == Some(&Value::Bool(true));
    let objects = about["objectgroup"]["objects"]
        .as_array()
        .filter(|list| !list.is_empty());
    let cut = objects.map_or(Cut::Whole, |list| cut_of(about, list));
    let holds = if yes("one_way") {
        Holds::OneWay
    } else if yes("solid") || yes("collides") || objects.is_some() {
        Holds::Solid
    } else {
        Holds::Nothing
    };
    (holds, cut)
}

/// The corners of an object that is a polygon or a box.
pub fn outline(object: &Value) -> Vec<Vec2> {
    let num = |of: &Value, key: &str| of[key].as_f64().unwrap_or(0.0) as f32;
    let at = vec2(num(object, "x"), num(object, "y"));
    if let Some(points) = object["polygon"].as_array() {
        return points.iter().map(|p| at + vec2(num(p, "x"), num(p, "y"))).collect();
    }
    let size = vec2(num(object, "width"), num(object, "height"));
    Cut::Whole.corners().iter().map(|c| at + *c * size).collect()
}

fn cut_of(about: &Value, objects: &[Value]) -> Cut {
    let Some(marked) = about["objectgroup"]["class"]
        .as_str()
        .or(about["objectgroup"]["name"].as_str())
    else {
        return Cut::Drawn;
    };
    let known = Cut::ALL.iter().find(|(cut, _)| format!("{cut:?}") == marked);
    known.filter(|_| objects.len() == 1).map_or(Cut::Drawn, |(cut, _)| *cut)
}

/// Has a tile of size `tile` hold things.
pub fn set_holds(about: &mut Value, holds: Holds, cut: Cut, tile: IVec2) {
    set_property(about, "collides", None);
    let whole = cut == Cut::Whole;
    set_property(
        about,
        "solid",
        (holds == Holds::Solid && whole).then_some(Value::Bool(true)),
    );
    set_property(about, "one_way", (holds == Holds::OneWay).then_some(Value::Bool(true)));
    let Some(about) = about.as_object_mut() else { return };
    if holds == Holds::Nothing || whole {
        about.remove("objectgroup");
    } else if cut != Cut::Drawn {
        let size = tile.as_vec2();
        let points = cut.corners().into_iter().map(|c| c * size).collect();
        set_shape(about, &format!("{cut:?}"), points);
    }
}

/// Has a tile hold only within the polygon with these corners, in pixels.
pub fn set_drawn(about: &mut Value, corners: Vec<Vec2>) {
    if let Some(about) = about.as_object_mut() {
        set_shape(about, "Drawn", corners);
    }
}

fn set_shape(about: &mut Object<String, Value>, name: &str, corners: Vec<Vec2>) {
    let point = |p: &Vec2| json!({ "x": crate::json::num(p.x), "y": crate::json::num(p.y) });
    let polygon: Vec<Value> = corners.iter().map(point).collect();
    about.insert(
        "objectgroup".into(),
        json!({
            "type": "objectgroup", "name": name, "draworder": "index", "opacity": 1, "visible": true, "x": 0, "y": 0,
            "objects": [{
                "id": 1, "name": "", "type": "", "x": 0, "y": 0, "width": 0, "height": 0, "rotation": 0,
                "visible": true, "polygon": polygon,
            }],
        }),
    );
}

/// How often a tile comes among others, 1 for as often as most.
pub fn weight(about: &Value) -> f32 {
    about["probability"].as_f64().map_or(1.0, |v| v as f32)
}

/// A new tileset cut from the picture `image`.
pub fn cut(name: &str, image: &str, size: IVec2, by: super::guess::Cuts) -> Value {
    let mut set = bare(&json!({
        "version": "1.10", "tiledversion": "1.11.0", "name": name,
        "image": image, "imagewidth": size.x, "imageheight": size.y,
    }));
    cut_again(&mut set, size, by);
    set
}

/// Has the picture of a tileset, `size` large, be cut in another way.
pub fn cut_again(set: &mut Value, size: IVec2, by: super::guess::Cuts) {
    let fits = fits(size, by.tile, by.margin, by.spacing);
    for (key, value) in [
        ("tilewidth", by.tile.x),
        ("tileheight", by.tile.y),
        ("margin", by.margin),
        ("spacing", by.spacing),
        ("columns", fits.x),
        ("tilecount", fits.x * fits.y),
        ("imagewidth", size.x),
        ("imageheight", size.y),
    ] {
        set[key] = json!(value);
    }
}
