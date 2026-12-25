//! Tiled maps: `.tmj` (JSON) read directly, `.tmx` (XML) turned into the
//! same JSON shape first, so one reader handles both. Tilesets (`.tsx`,
//! `.tsj`) and templates (`.tx`, `.tj`) the same way.

use std::collections::BTreeMap;
use std::io::Read as _;

use glam::{IVec2, UVec2, Vec2};
use serde_json::{Map, Value, json};

use super::level::{
    Layer, LayerKind, Level, LevelObject, MAX_LAYER_CELLS, MAX_TILESETS, ObjectShape, PlacedTile, Properties, Reader,
    TileInfo, TileLayer, Tileset, decode_error, flag, num, num_or, parse_color, resolve, text,
};
use super::xml::{self, Element};
use super::{Decoration, TerrainSet, TileMap, TileOrder, TileShape};
use crate::color::Color;
use crate::error::{Error, ErrorKind};

const FLIP_H: u32 = 0x8000_0000;
const FLIP_V: u32 = 0x4000_0000;
const FLIP_D: u32 = 0x2000_0000;
/// Hexagonal maps: turned by 120°. [`FLIP_D`] is 60° there.
const TURN_120: u32 = 0x1000_0000;
const GID_MASK: u32 = 0x0fff_ffff;

// ---- XML to Tiled's JSON shape ---------------------------------------------

fn attrs(el: &Element) -> Map<String, Value> {
    el.attrs
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect()
}

/// `<properties>` as Tiled's JSON writes them: `[{name, type, value}]`.
fn props_json(el: &Element) -> Value {
    let Some(props) = el.child("properties") else {
        return Value::Array(Vec::new());
    };
    Value::Array(
        props
            .all("property")
            .map(|p| {
                let ty = p.attr("type").unwrap_or("string");
                let value = if ty == "class" {
                    // Members are properties themselves: an object of them.
                    let members = props_json(p);
                    Value::Object(read_props(&members).0.into_iter().collect())
                } else {
                    let raw = p.attr("value").map_or_else(|| p.text.clone(), str::to_string);
                    typed(ty, &raw)
                };
                json!({ "name": p.attr("name").unwrap_or(""), "type": ty, "value": value })
            })
            .collect(),
    )
}

/// An XML property value as the type its `type` says.
fn typed(ty: &str, raw: &str) -> Value {
    match ty {
        "int" | "object" => raw.trim().parse::<i64>().map_or(Value::Null, Value::from),
        "float" => raw.trim().parse::<f64>().map_or(Value::Null, Value::from),
        "bool" => Value::Bool(raw.trim() == "true"),
        _ => Value::String(raw.to_string()),
    }
}

fn points_json(s: &str) -> Value {
    Value::Array(
        s.split_whitespace()
            .filter_map(|p| {
                let (x, y) = p.split_once(',')?;
                Some(json!({ "x": x.trim().parse::<f64>().ok()?, "y": y.trim().parse::<f64>().ok()? }))
            })
            .collect(),
    )
}

fn object_json(el: &Element) -> Value {
    let mut o = attrs(el);
    o.insert("properties".into(), props_json(el));
    for c in &el.children {
        match c.name.as_str() {
            "ellipse" => {
                o.insert("ellipse".into(), Value::Bool(true));
            }
            "point" => {
                o.insert("point".into(), Value::Bool(true));
            }
            "polygon" | "polyline" => {
                o.insert(c.name.clone(), points_json(c.attr("points").unwrap_or("")));
            }
            "text" => {
                o.insert("text".into(), json!({ "text": c.text }));
            }
            _ => {}
        }
    }
    Value::Object(o)
}

fn objects_json(el: &Element) -> Value {
    Value::Array(el.all("object").map(object_json).collect())
}

/// The `<image>` of a tileset or of one tile.
fn image_json(img: &Element, of: &mut Map<String, Value>) {
    of.insert("image".into(), img.attr("source").unwrap_or("").into());
    of.insert("imagewidth".into(), img.attr("width").unwrap_or("0").into());
    of.insert("imageheight".into(), img.attr("height").unwrap_or("0").into());
}

fn tileset_json(el: &Element) -> Value {
    let mut t = attrs(el);
    t.insert("properties".into(), props_json(el));
    if let Some(img) = el.child("image") {
        image_json(img, &mut t);
    }
    if let Some(offset) = el.child("tileoffset") {
        t.insert("tileoffset".into(), Value::Object(attrs(offset)));
    }
    let tiles: Vec<Value> = el
        .all("tile")
        .map(|tile| {
            let mut o = attrs(tile);
            o.insert("properties".into(), props_json(tile));
            if let Some(a) = tile.child("animation") {
                let frames: Vec<Value> = a.all("frame").map(|f| Value::Object(attrs(f))).collect();
                o.insert("animation".into(), Value::Array(frames));
            }
            if let Some(g) = tile.child("objectgroup") {
                o.insert("objectgroup".into(), json!({ "objects": objects_json(g) }));
            }
            if let Some(img) = tile.child("image") {
                image_json(img, &mut o);
            }
            Value::Object(o)
        })
        .collect();
    t.insert("tiles".into(), Value::Array(tiles));
    if let Some(sets) = el.child("wangsets") {
        t.insert("wangsets".into(), wangsets_json(sets));
    }
    Value::Object(t)
}

/// `<wangsets>` as Tiled's JSON writes them.
fn wangsets_json(el: &Element) -> Value {
    let set = |set: &Element| {
        let mut out = attrs(set);
        out.insert("properties".into(), props_json(set));
        let colors = set.all("wangcolor").map(|c| Value::Object(attrs(c))).collect();
        out.insert("colors".into(), Value::Array(colors));
        let tile = |tile: &Element| {
            let id = tile.attr("wangid").unwrap_or("").split(',');
            let id: Vec<Value> = id
                .filter_map(|n| n.trim().parse::<u8>().ok())
                .map(Value::from)
                .collect();
            json!({ "tileid": tile.attr("tileid").unwrap_or("0"), "wangid": id })
        };
        out.insert(
            "wangtiles".into(),
            Value::Array(set.all("wangtile").map(tile).collect()),
        );
        Value::Object(out)
    };
    Value::Array(el.all("wangset").map(set).collect())
}

/// Turns the numbers and switches of what was read from XML, all text there,
/// into those of JSON.
fn with_numbers(value: &mut Value, key: &str) {
    const TEXTS: [&str; 20] = [
        "name",
        "class",
        "type",
        "source",
        "image",
        "value",
        "encoding",
        "compression",
        "orientation",
        "renderorder",
        "version",
        "tiledversion",
        "draworder",
        "template",
        "text",
        "objectalignment",
        "tilerendersize",
        "fillmode",
        "data",
        "color",
    ];
    match value {
        Value::Object(map) => map.iter_mut().for_each(|(key, value)| with_numbers(value, key)),
        // The values of properties have their types.
        Value::Array(_) if key == "properties" => {}
        Value::Array(list) => list.iter_mut().for_each(|value| with_numbers(value, key)),
        Value::String(text) if !TEXTS.contains(&key) && !key.ends_with("color") => {
            if matches!(key, "infinite" | "visible" | "locked" | "repeatx" | "repeaty") {
                *value = Value::Bool(matches!(text.as_str(), "1" | "true"));
            } else if let Ok(n) = text.parse::<i64>() {
                *value = Value::from(n);
            } else if let Some(n) = text.parse::<f64>().ok().filter(|n| n.is_finite()) {
                *value = Value::from(n);
            }
        }
        _ => {}
    }
}

/// The text of a Tiled map or tileset, `name` with its ending, as the JSON
/// that Tiled saves: `.tmx` and `.tsx` files too, so a tool has to know one
/// format only. Tilesets with a file of their own stay named by it.
///
/// # Errors
/// If the text is neither, or is damaged.
///
/// ```
/// let tsx = r#"<tileset name="grass" tilewidth="16" tileheight="16" tilecount="4" columns="2"/>"#;
/// let set = ponko::tilemap::tiled_json("grass.tsx", tsx)?;
/// assert_eq!(set["tilewidth"], 16);
/// # Ok::<(), ponko::error::Error>(())
/// ```
pub fn tiled_json(name: &str, text: &str) -> Result<Value, Error> {
    let lower = name.to_ascii_lowercase();
    let (mut value, kind) = if lower.ends_with(".tmx") {
        (map_json(&parse_xml(text, name, "map")?), "map")
    } else if lower.ends_with(".tsx") {
        (tileset_json(&parse_xml(text, name, "tileset")?), "tileset")
    } else {
        return serde_json::from_str(text).map_err(|e| Error::from(e).context(name));
    };
    with_numbers(&mut value, "");
    value["type"] = kind.into();
    Ok(value)
}

/// `<data>`'s tiles: a CSV or XML list as numbers, base64 as its string.
fn data_json(data: &Element) -> Value {
    match data.attr("encoding") {
        Some("csv") => Value::Array(
            data.text
                .split(',')
                .filter_map(|n| n.trim().parse::<u32>().ok())
                .map(Value::from)
                .collect(),
        ),
        Some(_) => Value::String(data.text.trim().to_string()),
        None => Value::Array(
            data.all("tile")
                .map(|t| Value::from(t.attr("gid").unwrap_or("0").parse::<u32>().unwrap_or(0)))
                .collect(),
        ),
    }
}

fn layers_json(el: &Element) -> Value {
    let mut out = Vec::new();
    for c in &el.children {
        let mut o = attrs(c);
        o.insert("properties".into(), props_json(c));
        match c.name.as_str() {
            "layer" => {
                o.insert("type".into(), "tilelayer".into());
                if let Some(d) = c.child("data") {
                    for key in ["encoding", "compression"] {
                        if let Some(v) = d.attr(key) {
                            o.insert(key.into(), v.into());
                        }
                    }
                    let chunks: Vec<Value> = d
                        .all("chunk")
                        .map(|ch| {
                            let mut co = attrs(ch);
                            let mut as_data = ch.clone();
                            as_data.attrs = d.attrs.clone();
                            co.insert("data".into(), data_json(&as_data));
                            Value::Object(co)
                        })
                        .collect();
                    if chunks.is_empty() {
                        o.insert("data".into(), data_json(d));
                    } else {
                        o.insert("chunks".into(), Value::Array(chunks));
                    }
                }
            }
            "objectgroup" => {
                o.insert("type".into(), "objectgroup".into());
                o.insert("objects".into(), objects_json(c));
            }
            "imagelayer" => {
                o.insert("type".into(), "imagelayer".into());
                if let Some(img) = c.child("image") {
                    o.insert("image".into(), img.attr("source").unwrap_or("").into());
                }
            }
            "group" => {
                o.insert("type".into(), "group".into());
                o.insert("layers".into(), layers_json(c));
            }
            _ => continue,
        }
        out.push(Value::Object(o));
    }
    Value::Array(out)
}

fn map_json(el: &Element) -> Value {
    let mut m = attrs(el);
    m.insert("properties".into(), props_json(el));
    m.insert(
        "tilesets".into(),
        Value::Array(el.all("tileset").map(tileset_json).collect()),
    );
    m.insert("layers".into(), layers_json(el));
    Value::Object(m)
}

fn parse_xml(text: &str, path: &str, root: &str) -> Result<Element, Error> {
    let el = xml::parse(text).map_err(|e| decode_error(format!("{path}: {e}")))?;
    if el.name != root {
        return Err(decode_error(format!(
            "{path}: expected a <{root}>, found <{}>",
            el.name
        )));
    }
    Ok(el)
}

// ---- reading -----------------------------------------------------------------

/// Tiled's `[{name, type, value}]` properties (an object of values is
/// accepted too).
pub(super) fn read_props(v: &Value) -> Properties {
    let mut out = BTreeMap::new();
    match v {
        Value::Array(list) => {
            for p in list {
                let name = text(p, "name").to_string();
                let value = p.get("value").cloned().unwrap_or(Value::Null);
                out.insert(name, value);
            }
        }
        Value::Object(map) => out.extend(map.iter().map(|(k, v)| (k.clone(), v.clone()))),
        _ => {}
    }
    Properties(out)
}

fn props_of(v: &Value) -> Properties {
    v.get("properties").map(read_props).unwrap_or_default()
}

/// The map's tilesets in gid order.
struct Sets {
    files: Vec<SetFile>,
    tilesets: Vec<Tileset>,
    /// The part of a tile's picture that is at an object's place, where its
    /// tileset doesn't say.
    loose: Vec2,
}

/// A tileset as Tiled has it.
struct SetFile {
    /// The gid of its first tile.
    first: u32,
    source: Option<String>,
    /// Where it is in [`Sets::tilesets`].
    index: u16,
    /// Of a collection of images, whose tiles are a tileset each: which one.
    images: Option<BTreeMap<u32, u16>>,
}

impl SetFile {
    /// The tileset and the tile there of its tile `id`.
    fn tile(&self, id: u32) -> Option<(u16, u32)> {
        match &self.images {
            Some(images) => Some((*images.get(&id)?, 0)),
            None => Some((self.index, id)),
        }
    }
}

impl Sets {
    /// Adds the tileset `t` that the file `base` is, or else has in it.
    fn add(&mut self, t: &Value, base: &str, is_file: bool, first: u32, reader: &mut Reader) -> Result<(), Error> {
        let index = self.tilesets.len();
        let set = read_tileset(t, base, self.loose, reader)?;
        let images = collection(t, base, &set);
        let count = index + images.as_ref().map_or(1, Vec::len);
        check_tilesets(count, base)?;
        let images = images.map(|images| {
            images
                .into_iter()
                .map(|(id, image)| {
                    self.tilesets.push(image);
                    (id, self.tilesets.len() as u16 - 1)
                })
                .collect()
        });
        if images.is_none() {
            self.tilesets.push(set);
        }
        self.files.push(SetFile {
            first,
            source: is_file.then(|| base.to_string()),
            index: index as u16,
            images,
        });
        Ok(())
    }

    /// The tile `id` of the tileset file `name`, read now if only templates
    /// use it. Its tiles have no gid in the map then.
    fn of_template(&mut self, name: String, id: u32, reader: &mut Reader) -> Result<Option<(u16, u32)>, Error> {
        let known = self.files.iter().position(|s| s.source.as_ref() == Some(&name));
        let i = match known {
            Some(i) => i,
            None => {
                let json = tileset_file(reader, &name)?;
                self.add(&json, &name, true, u32::MAX, reader)?;
                self.files.len() - 1
            }
        };
        Ok(self.files[i].tile(id))
    }

    /// `(tileset index, tile id, flips)` of a gid; `None` for an empty one.
    fn lookup(&self, raw: u32) -> Option<(u16, u32, u8)> {
        let gid = raw & GID_MASK;
        if gid == 0 {
            return None;
        }
        let set = self.files.iter().rfind(|s| s.first <= gid)?;
        let (index, id) = set.tile(gid - set.first)?;
        Some((index, id, Self::flips(raw)))
    }

    /// The flips of a gid.
    fn flips(raw: u32) -> u8 {
        let mut flip = 0;
        if raw & FLIP_H != 0 {
            flip |= TileMap::FLIP_X;
        }
        if raw & FLIP_V != 0 {
            flip |= TileMap::FLIP_Y;
        }
        if raw & FLIP_D != 0 {
            flip |= TileMap::FLIP_DIAGONAL;
        }
        if raw & TURN_120 != 0 {
            flip |= TileMap::TURN_120;
        }
        flip
    }
}

/// Fails if a map has `count` tilesets, `path` the last of them, and that is
/// too many.
fn check_tilesets(count: usize, path: &str) -> Result<(), Error> {
    if count <= MAX_TILESETS {
        return Ok(());
    }
    Err(Error::new(
        ErrorKind::Limit,
        format!("{path}: more than {MAX_TILESETS} tilesets"),
    ))
}

pub(super) fn read_tmx(text: &str, path: &str, reader: &mut Reader) -> Result<Level, Error> {
    let map = map_json(&parse_xml(text, path, "map")?);
    read_map(&map, path, reader)
}

pub(super) fn read_tmj(text: &str, path: &str, reader: &mut Reader) -> Result<Level, Error> {
    let map: Value = serde_json::from_str(text)?;
    if map.get("type").and_then(Value::as_str).is_some_and(|t| t != "map") {
        return Err(decode_error(format!("{path} is not a Tiled map")));
    }
    read_map(&map, path, reader)
}

/// A tileset file (`.tsx` or `.tsj`) as JSON.
fn tileset_file(reader: &mut Reader, name: &str) -> Result<Value, Error> {
    let text = reader.text(name)?;
    if name.to_ascii_lowercase().ends_with(".tsx") {
        Ok(tileset_json(&parse_xml(&text, name, "tileset")?))
    } else {
        Ok(serde_json::from_str(&text).map_err(|e| Error::from(e).context(name))?)
    }
}

/// `loose` is the place of objects with its tiles, if it says nothing about it.
fn read_tileset(t: &Value, base: &str, loose: Vec2, reader: &mut Reader) -> Result<Tileset, Error> {
    let tw = num_or(t, "tilewidth", 0.0) as u32;
    let th = num_or(t, "tileheight", 0.0) as u32;
    let margin = num_or(t, "margin", 0.0) as u32;
    let spacing = num_or(t, "spacing", 0.0) as u32;
    let image = text(t, "image");
    let iw = num_or(t, "imagewidth", 0.0) as u32;
    let ih = num_or(t, "imageheight", 0.0) as u32;
    let mut columns = num_or(t, "columns", 0.0) as u32;
    if columns == 0 && tw > 0 {
        columns = iw.saturating_add(spacing).saturating_sub(margin.saturating_mul(2)) / tw.saturating_add(spacing);
    }
    let mut count = num_or(t, "tilecount", 0.0) as u32;
    if count == 0 && th > 0 && columns > 0 {
        let rows = ih.saturating_add(spacing).saturating_sub(margin.saturating_mul(2)) / th.saturating_add(spacing);
        count = columns.saturating_mul(rows);
    }
    let mut tiles = BTreeMap::new();
    if let Some(Value::Array(list)) = t.get("tiles") {
        for tile in list {
            let Some(id) = num(tile, "id") else { continue };
            let class = match text(tile, "class") {
                "" => text(tile, "type"),
                c => c,
            };
            let animation = match tile.get("animation") {
                Some(Value::Array(frames)) => frames
                    .iter()
                    .map(|f| {
                        (
                            num_or(f, "tileid", 0.0) as u32,
                            num_or(f, "duration", 100.0) as f32 / 1000.0,
                        )
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let shapes = match tile.get("objectgroup").and_then(|g| g.get("objects")) {
                Some(Value::Array(objects)) => objects
                    .iter()
                    .map(|o| read_object(o, "", base, None, reader))
                    .collect::<Result<_, _>>()?,
                _ => Vec::new(),
            };
            let info = TileInfo {
                class: class.to_string(),
                properties: props_of(tile),
                animation,
                shapes,
                ..TileInfo::default()
            };
            tiles.insert(id as u32, info);
        }
    }
    Ok(Tileset {
        terrains: TerrainSet::from_tiled(t),
        decorations: Decoration::from_tiled(t),
        name: text(t, "name").to_string(),
        image: if image.is_empty() {
            String::new()
        } else {
            resolve(base, image)
        },
        tile_size: UVec2::new(tw, th),
        columns,
        count,
        margin,
        spacing,
        offset: t.get("tileoffset").map_or(Vec2::ZERO, |o| {
            Vec2::new(num_or(o, "x", 0.0) as f32, num_or(o, "y", 0.0) as f32)
        }),
        fits_cell: text(t, "tilerendersize") == "grid",
        keeps_aspect: text(t, "fillmode") == "preserve-aspect-fit",
        object_pivot: match text(t, "objectalignment") {
            "topleft" => Vec2::new(0.0, 0.0),
            "top" => Vec2::new(0.5, 0.0),
            "topright" => Vec2::new(1.0, 0.0),
            "left" => Vec2::new(0.0, 0.5),
            "center" => Vec2::new(0.5, 0.5),
            "right" => Vec2::new(1.0, 0.5),
            "bottom" => Vec2::new(0.5, 1.0),
            "bottomright" => Vec2::new(1.0, 1.0),
            "bottomleft" => Vec2::new(0.0, 1.0),
            _ => loose,
        },
        tiles,
    })
}

/// The tilesets of a collection of images `t`, which `set` was read from: one
/// for each tile, of that tile alone. `None` for one image cut into tiles.
fn collection(t: &Value, base: &str, set: &Tileset) -> Option<Vec<(u32, Tileset)>> {
    let tiles = t.get("tiles")?.as_array()?;
    if !set.image.is_empty() || !tiles.iter().any(|tile| !text(tile, "image").is_empty()) {
        return None;
    }
    let with_image = tiles.iter().filter_map(|tile| {
        let (id, image) = (num(tile, "id")? as u32, text(tile, "image"));
        if image.is_empty() {
            return None;
        }
        let file = image.rsplit(['/', '\\']).next().unwrap_or(image);
        let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
        // Its frames are other images: it shows its own.
        let info = set.tiles.get(&id).map(|info| TileInfo {
            animation: Vec::new(),
            ..info.clone()
        });
        let one = Tileset {
            name: format!("{}/{name}", set.name),
            image: resolve(base, image),
            tile_size: UVec2::new(
                num_or(tile, "imagewidth", 0.0) as u32,
                num_or(tile, "imageheight", 0.0) as u32,
            ),
            columns: 1,
            count: 1,
            margin: 0,
            spacing: 0,
            tiles: info.map(|info| (0, info)).into_iter().collect(),
            terrains: Vec::new(),
            decorations: Vec::new(),
            ..*set
        };
        Some((id, one))
    });
    Some(with_image.collect())
}

/// Base64 to bytes (whitespace skipped).
fn base64(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return Err(format!("not base64: {:?}", c as char)),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

/// A layer's or chunk's gids from `data` (numbers, or base64 with the
/// layer's compression).
pub(crate) fn gids(layer: &Value, data: &Value, path: &str) -> Result<Vec<u32>, Error> {
    match data {
        Value::Array(list) => Ok(list.iter().map(|v| v.as_u64().unwrap_or(0) as u32).collect()),
        Value::String(s) => {
            let raw = base64(s).map_err(|e| decode_error(format!("{path}: layer data: {e}")))?;
            let mut bytes = Vec::new();
            // A layer's cells at most, 4 bytes each: a few kilobytes of
            // zlib can unpack to gigabytes.
            let most = super::level::MAX_LAYER_CELLS * 4;
            let too_long = || {
                Error::new(
                    ErrorKind::Limit,
                    format!(
                        "{path}: layer data unpacks to more than {} cells",
                        super::level::MAX_LAYER_CELLS
                    ),
                )
            };
            match text(layer, "compression") {
                "" => bytes = raw,
                "zlib" => {
                    flate2::read::ZlibDecoder::new(&raw[..])
                        .take(most + 1)
                        .read_to_end(&mut bytes)
                        .map_err(|e| decode_error(format!("{path}: zlib layer data: {e}")))?;
                }
                "gzip" => {
                    flate2::read::GzDecoder::new(&raw[..])
                        .take(most + 1)
                        .read_to_end(&mut bytes)
                        .map_err(|e| decode_error(format!("{path}: gzip layer data: {e}")))?;
                }
                other => {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        format!("{path}: {other} compressed layers aren't read; save the map with zlib, gzip or CSV"),
                    ));
                }
            }
            if bytes.len() as u64 > most {
                return Err(too_long());
            }
            Ok(bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| u32::from_le_bytes(*b))
                .collect())
        }
        _ => Ok(Vec::new()),
    }
}

/// Inherited from groups: offset, parallax, opacity, tint, visibility and
/// what says how it collides, is sorted and blocks light.
#[derive(Clone)]
struct Inherited {
    offset: Vec2,
    parallax: Vec2,
    opacity: f32,
    tint: Color,
    visible: bool,
    passed_on: Properties,
}

/// The properties of a layer that its group may set for it.
const PASSED_ON: [&str; 6] = ["solid", "collides", "one_way", "collision_layer", "y_sort", "shadows"];

struct MapReader<'r, 'a> {
    path: String,
    tile: Vec2,
    shape: TileShape,
    first: Vec2,
    sets: Sets,
    reader: &'r mut Reader<'a>,
    layers: Vec<Layer>,
}

impl MapReader<'_, '_> {
    fn layers(&mut self, list: &[Value], parent: &Inherited) -> Result<(), Error> {
        for l in list {
            let mut properties = props_of(l);
            for (name, value) in &parent.passed_on.0 {
                properties.0.entry(name.clone()).or_insert_with(|| value.clone());
            }
            let tint = l
                .get("tintcolor")
                .and_then(Value::as_str)
                .and_then(parse_color)
                .unwrap_or(Color::WHITE);
            let here = Inherited {
                offset: parent.offset + Vec2::new(num_or(l, "offsetx", 0.0) as f32, num_or(l, "offsety", 0.0) as f32),
                parallax: parent.parallax
                    * Vec2::new(num_or(l, "parallaxx", 1.0) as f32, num_or(l, "parallaxy", 1.0) as f32),
                opacity: parent.opacity * num_or(l, "opacity", 1.0) as f32,
                tint: Color::rgba(
                    parent.tint.r * tint.r,
                    parent.tint.g * tint.g,
                    parent.tint.b * tint.b,
                    parent.tint.a * tint.a,
                ),
                visible: parent.visible && flag(l, "visible", true),
                passed_on: Properties(
                    PASSED_ON
                        .into_iter()
                        .filter_map(|name| Some((name.to_string(), properties.0.get(name)?.clone())))
                        .collect(),
                ),
            };
            let name = text(l, "name").to_string();
            let mut offset = here.offset;
            let kind = match text(l, "type") {
                "group" => {
                    let sub = l.get("layers").and_then(Value::as_array).cloned().unwrap_or_default();
                    self.layers(&sub, &here)?;
                    continue;
                }
                "tilelayer" => {
                    let (tiles, origin) = self.tile_layer(l)?;
                    offset += self.first + origin;
                    LayerKind::Tiles(tiles)
                }
                "objectgroup" => {
                    let mut objects = Vec::new();
                    let lying = (self.shape == TileShape::Isometric).then(|| Lying {
                        top: self.first + Vec2::new(self.tile.x * 0.5, 0.0),
                        wide: self.tile.x / self.tile.y,
                    });
                    for o in l.get("objects").and_then(Value::as_array).into_iter().flatten() {
                        if o.get("text").is_some() {
                            continue;
                        }
                        let path = self.path.clone();
                        objects.push(read_object(
                            o,
                            &name,
                            &path,
                            Some((&mut self.sets, lying)),
                            self.reader,
                        )?);
                    }
                    LayerKind::Objects(objects)
                }
                "imagelayer" => match text(l, "image") {
                    "" => continue,
                    image => LayerKind::Image(resolve(&self.path, image)),
                },
                _ => continue,
            };
            self.layers.push(Layer {
                id: num(l, "id").map_or(0, |id| id as u32),
                name,
                class: text(l, "class").to_string(),
                offset,
                parallax: here.parallax,
                repeat_x: flag(l, "repeatx", false),
                repeat_y: flag(l, "repeaty", false),
                opacity: here.opacity,
                tint: here.tint,
                visible: here.visible,
                properties,
                kind,
            });
        }
        Ok(())
    }

    /// A tile layer, and where its first cell is (infinite maps' chunks
    /// may start left of or above the origin).
    fn tile_layer(&mut self, l: &Value) -> Result<(TileLayer, Vec2), Error> {
        let name = text(l, "name");
        let block = |b: &Value, gids: Vec<u32>| -> Result<(i64, i64, u32, Vec<u32>), Error> {
            let w = num_or(b, "width", 0.0) as u32;
            let whole = w > 0 && gids.len().is_multiple_of(w as usize);
            let rows = num(b, "height").is_none_or(|h| u64::from(w) * h as u64 == gids.len() as u64);
            if !gids.is_empty() && !(whole && rows) {
                return Err(decode_error(format!(
                    "{}: layer {name:?} has {} tiles, but its size is {} x {}",
                    self.path,
                    gids.len(),
                    text_or_number(b, "width"),
                    text_or_number(b, "height"),
                )));
            }
            Ok((num_or(b, "x", 0.0) as i64, num_or(b, "y", 0.0) as i64, w, gids))
        };
        // (cell x, cell y, width, gids) per block of tiles.
        let mut blocks: Vec<(i64, i64, u32, Vec<u32>)> = Vec::new();
        if let Some(Value::Array(chunks)) = l.get("chunks") {
            for c in chunks {
                let data = c.get("data").cloned().unwrap_or(Value::Null);
                let g = gids(l, &data, &self.path)?;
                blocks.push(block(c, g)?);
            }
        } else {
            let data = l.get("data").cloned().unwrap_or(Value::Null);
            let g = gids(l, &data, &self.path)?;
            blocks.push(block(l, g)?);
        }
        let (mut min, mut max) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
        for (x, y, w, g) in &blocks {
            let h = if *w == 0 { 0 } else { g.len() as i64 / i64::from(*w) };
            min = (min.0.min(*x), min.1.min(*y));
            max = (max.0.max(x + i64::from(*w)), max.1.max(y + h));
        }
        if blocks.is_empty() || max.0 <= min.0 || max.1 <= min.1 {
            return Ok((
                TileLayer {
                    cell_size: self.tile,
                    tile_pivot: Vec2::Y,
                    ..TileLayer::default()
                },
                Vec2::ZERO,
            ));
        }
        if !self.shape.is_square() {
            // From an even cell, so that the same rows are moved.
            min = (min.0 - min.0.rem_euclid(2), min.1 - min.1.rem_euclid(2));
        }
        // Chunks far apart: checked before the size is one that wraps around.
        let (w, h) = ((max.0 - min.0) as u64, (max.1 - min.1) as u64);
        if w.saturating_mul(h) > MAX_LAYER_CELLS {
            return Err(Error::new(
                ErrorKind::Limit,
                format!(
                    "{}: layer {name:?} is {w} x {h} cells, more than the {MAX_LAYER_CELLS} a layer may have",
                    self.path
                ),
            ));
        }
        let size = UVec2::new(w as u32, h as u32);
        let mut tiles = Vec::new();
        for (bx, by, w, g) in &blocks {
            for (i, &raw) in g.iter().enumerate() {
                let Some((tileset, id, flip)) = self.sets.lookup(raw) else {
                    continue;
                };
                let (x, y) = (bx + (i as u32 % w) as i64 - min.0, by + (i as u32 / w) as i64 - min.1);
                tiles.push(PlacedTile {
                    cell: UVec2::new(x as u32, y as u32),
                    tileset,
                    id,
                    flip,
                    offset: IVec2::ZERO,
                });
            }
        }
        let from = IVec2::new(i32::try_from(min.0).unwrap_or(0), i32::try_from(min.1).unwrap_or(0));
        let origin = self.shape.corner(from, self.tile);
        Ok((
            TileLayer {
                size,
                origin: from,
                cell_size: self.tile,
                tile_pivot: Vec2::Y,
                tiles,
                ..TileLayer::default()
            },
            origin,
        ))
    }
}

/// The shape of a map's cells, and their size: what [`TileShape`] makes the
/// same places of as Tiled does, which rounds to whole pixels.
fn shape_of(map: &Value, tile: Vec2, path: &str) -> Result<(TileShape, Vec2), Error> {
    let hexagons = match text(map, "orientation") {
        "" | "orthogonal" => return Ok((TileShape::Square, tile)),
        "isometric" => return Ok((TileShape::Isometric, tile)),
        "staggered" => false,
        "hexagonal" => true,
        other => {
            return Err(Error::new(
                ErrorKind::Unsupported,
                format!("{path}: {other} maps aren't read"),
            ));
        }
    };
    let columns = text(map, "staggeraxis") == "x";
    let even = text(map, "staggerindex") == "even";
    let size = ((tile * 0.5).floor() * 2.0).max(Vec2::splat(2.0));
    if !hexagons {
        return Ok((TileShape::Staggered { columns, even }, size));
    }
    let along = if columns { size.x } else { size.y };
    let length = (num_or(map, "hexsidelength", 0.0) as f32).clamp(0.0, along);
    let from_row_to_row = ((along - length) * 0.5).floor() + length;
    let shape = TileShape::Hexagon {
        pointy: !columns,
        even,
        side: from_row_to_row * 2.0 / along - 1.0,
    };
    Ok((shape, size))
}

/// Where the box of the map's first cell is: Tiled puts the left corner of the
/// map at 0.
fn first_box(map: &Value, shape: TileShape, cell: Vec2) -> Vec2 {
    match shape {
        TileShape::Isometric => Vec2::new((num_or(map, "height", 0.0) as f32 - 1.0) * 0.5 * cell.x, 0.0),
        TileShape::Staggered { columns, even: true } if columns => Vec2::new(0.0, cell.y * 0.5),
        TileShape::Staggered { even: true, .. }
        | TileShape::Hexagon {
            pointy: true,
            even: true,
            ..
        } => Vec2::new(cell.x * 0.5, 0.0),
        TileShape::Hexagon { even: true, .. } => Vec2::new(0.0, cell.y * 0.5),
        _ => Vec2::ZERO,
    }
}

impl TileShape {
    /// How the cells of a Tiled map lie, from its JSON: their shape, their
    /// size, and where the top-left corner of cell (0, 0)'s box is. `None`
    /// for orientations that aren't read. For tools that change such maps.
    #[must_use]
    pub fn of_tiled(map: &Value) -> Option<(Self, Vec2, Vec2)> {
        let side = |key: &str| (num_or(map, key, 1.0) as f32).max(1.0);
        let tile = Vec2::new(side("tilewidth"), side("tileheight"));
        let (shape, cell) = shape_of(map, tile, "").ok()?;
        Some((shape, cell, first_box(map, shape, cell)))
    }
}

/// How objects lie on an isometric map. Tiled counts their places along the
/// axes of the cells, in tile heights: a rectangle is a parallelogram there.
/// Pictures of tiles stay upright.
#[derive(Clone, Copy)]
struct Lying {
    /// The top corner of the map's first cell.
    top: Vec2,
    /// How wide a cell is for its height.
    wide: f32,
}

impl Lying {
    /// A way in the file, on the screen.
    fn way(self, v: Vec2) -> Vec2 {
        Vec2::new((v.x - v.y) * self.wide, v.x + v.y) * 0.5
    }

    /// What a `size` large rectangle or `round` ellipse looks like, around its
    /// middle.
    fn shape(self, size: Vec2, round: bool) -> Vec<Vec2> {
        const SIDES: u16 = 24;
        let half = size * 0.5;
        if round {
            let angles = (0..SIDES).map(|i| f32::from(i) / f32::from(SIDES) * std::f32::consts::TAU);
            return angles.map(|a| self.way(Vec2::from_angle(a) * half)).collect();
        }
        let corners = [Vec2::NEG_ONE, Vec2::new(1.0, -1.0), Vec2::ONE, Vec2::new(-1.0, 1.0)];
        corners.map(|corner| self.way(corner * half)).into()
    }
}

/// What a file has for `key`, to tell about it.
fn text_or_number(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
        None => "?".to_string(),
    }
}

/// Reads one object of `map`, whose tilesets have its `gid` (none for a
/// tile's collision shapes). A `template` is read and the object's own values put over it.
fn read_object(
    o: &Value,
    layer: &str,
    base: &str,
    map: Option<(&mut Sets, Option<Lying>)>,
    reader: &mut Reader,
) -> Result<LevelObject, Error> {
    let (sets, lying) = map.map_or((None, None), |(sets, lying)| (Some(sets), lying));
    let way = |v: Vec2| lying.map_or(v, |lying| lying.way(v));
    let mut merged;
    let mut o = o;
    let mut own_set: Option<(u32, String)> = None;
    if let Some(template) = o.get("template").and_then(Value::as_str) {
        let name = resolve(base, template);
        let body = reader.text(&name)?;
        let t: Value = if name.to_ascii_lowercase().ends_with(".tx") {
            let el = parse_xml(&body, &name, "template")?;
            let mut t = Map::new();
            if let Some(ts) = el.child("tileset") {
                t.insert("tileset".into(), Value::Object(attrs(ts)));
            }
            if let Some(obj) = el.child("object") {
                t.insert("object".into(), object_json(obj));
            }
            Value::Object(t)
        } else {
            serde_json::from_str(&body).map_err(|e| Error::from(e).context(&name))?
        };
        merged = t.get("object").cloned().unwrap_or_else(|| json!({}));
        if let Some(ts) = t.get("tileset") {
            let first = num_or(ts, "firstgid", 1.0) as u32;
            own_set = Some((first, resolve(&name, text(ts, "source"))));
        }
        // The instance's own values win; properties merge by name.
        let mut props = props_of(&merged).0;
        props.extend(props_of(o).0);
        if let (Value::Object(m), Value::Object(own)) = (&mut merged, o) {
            for (k, v) in own {
                if k != "template" && k != "properties" {
                    m.insert(k.clone(), v.clone());
                }
            }
            m.insert("properties".into(), Value::Object(props.into_iter().collect()));
        }
        o = &merged;
    }
    let pos = Vec2::new(num_or(o, "x", 0.0) as f32, num_or(o, "y", 0.0) as f32);
    let pos = lying.map_or(Vec2::ZERO, |lying| lying.top) + way(pos);
    let size = Vec2::new(num_or(o, "width", 0.0) as f32, num_or(o, "height", 0.0) as f32).max(Vec2::ZERO);
    let rotation = (num_or(o, "rotation", 0.0) as f32).to_radians();
    let turn = |v: Vec2| {
        let (s, c) = ponko_base::same_maths::sin_cos(rotation);
        Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
    };
    let points = |key: &str| -> Option<Vec<Vec2>> {
        let list = o.get(key)?.as_array()?;
        Some(
            list.iter()
                .map(|p| way(Vec2::new(num_or(p, "x", 0.0) as f32, num_or(p, "y", 0.0) as f32)))
                .collect(),
        )
    };
    let raw_gid = num(o, "gid").map(|g| g as u32);
    let mut tile = None;
    // What the tile says about every object that shows it.
    let mut info = None;
    let mut center = Vec2::ZERO;
    if let (Some(raw), Some(sets)) = (raw_gid, sets) {
        tile = match own_set {
            // A template's gid counts in the template's own tileset.
            Some((first, name)) if raw & GID_MASK >= first && raw & GID_MASK != 0 => {
                let tile = sets.of_template(name, (raw & GID_MASK) - first, reader)?;
                tile.map(|(set, id)| (set, id, Sets::flips(raw)))
            }
            Some(_) => None,
            None => sets.lookup(raw),
        };
        if let Some((set, id, _)) = tile {
            let set = &sets.tilesets[usize::from(set)];
            info = set.tiles.get(&id);
            let scale = size / set.tile_size.as_vec2().max(Vec2::ONE);
            center = (Vec2::splat(0.5) - set.object_pivot) * size + set.offset * scale;
        }
    }
    let (shape, position) = if tile.is_some() {
        (ObjectShape::Rect, pos + turn(center))
    } else if flag(o, "point", false) {
        (ObjectShape::Point, pos)
    } else if let Some(p) = points("polygon") {
        (ObjectShape::Polygon(p), pos)
    } else if let Some(p) = points("polyline") {
        (ObjectShape::Polyline(p), pos)
    } else if let Some(lying) = lying.filter(|_| size != Vec2::ZERO) {
        let corners = lying.shape(size, flag(o, "ellipse", false));
        (ObjectShape::Polygon(corners), pos + turn(way(size * 0.5)))
    } else if flag(o, "ellipse", false) {
        (ObjectShape::Ellipse, pos + turn(size * 0.5))
    } else {
        (ObjectShape::Rect, pos + turn(size * 0.5))
    };
    let mut class = match text(o, "class") {
        "" => text(o, "type"),
        c => c,
    };
    let mut properties = props_of(o);
    if let Some(info) = info {
        if class.is_empty() {
            class = &info.class;
        }
        for (name, value) in &info.properties.0 {
            properties.0.entry(name.clone()).or_insert_with(|| value.clone());
        }
    }
    let size = match &shape {
        // The box around it.
        ObjectShape::Polygon(corners) if lying.is_some() && size != Vec2::ZERO => {
            corners.iter().fold(Vec2::ZERO, |most, corner| most.max(corner.abs())) * 2.0
        }
        _ => size,
    };
    Ok(LevelObject {
        id: num_or(o, "id", 0.0) as u64,
        name: text(o, "name").to_string(),
        class: class.to_string(),
        layer: layer.to_string(),
        position,
        size,
        rotation,
        shape,
        tile,
        picture: None,
        visible: flag(o, "visible", true),
        properties,
    })
}

fn read_map(map: &Value, path: &str, reader: &mut Reader) -> Result<Level, Error> {
    let tile = Vec2::new(
        num_or(map, "tilewidth", 0.0) as f32,
        num_or(map, "tileheight", 0.0) as f32,
    );
    if tile.min_element() < 1.0 {
        return Err(decode_error(format!(
            "{path}: the map's tile size is {} x {}, not at least a pixel each way",
            text_or_number(map, "tilewidth"),
            text_or_number(map, "tileheight"),
        )));
    }
    let (shape, tile) = shape_of(map, tile, path)?;
    let first = first_box(map, shape, tile);
    let loose = Vec2::new(if shape == TileShape::Isometric { 0.5 } else { 0.0 }, 1.0);
    let mut sets = Sets {
        files: Vec::new(),
        tilesets: Vec::new(),
        loose,
    };
    for t in map.get("tilesets").and_then(Value::as_array).into_iter().flatten() {
        let first = num_or(t, "firstgid", 1.0) as u32;
        match t.get("source").and_then(Value::as_str) {
            Some(source) => {
                let name = resolve(path, source);
                let json = tileset_file(reader, &name)?;
                sets.add(&json, &name, true, first, reader)?;
            }
            None => sets.add(t, path, false, first, reader)?,
        }
    }
    let mut r = MapReader {
        path: path.to_string(),
        tile,
        shape,
        first,
        sets,
        reader,
        layers: Vec::new(),
    };
    let list = map.get("layers").and_then(Value::as_array).cloned().unwrap_or_default();
    r.layers(
        &list,
        &Inherited {
            offset: Vec2::ZERO,
            parallax: Vec2::ONE,
            opacity: 1.0,
            tint: Color::WHITE,
            visible: true,
            passed_on: Properties::default(),
        },
    )?;
    let (layers, tilesets) = (r.layers, r.sets.tilesets);
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    Ok(Level {
        ldtk: None,
        name: name.rsplit_once('.').map_or(name, |(n, _)| n).to_string(),
        size: UVec2::new(num_or(map, "width", 0.0) as u32, num_or(map, "height", 0.0) as u32),
        infinite: flag(map, "infinite", false),
        cell_size: tile,
        shape,
        background: map.get("backgroundcolor").and_then(Value::as_str).and_then(parse_color),
        parallax_origin: Vec2::new(
            num_or(map, "parallaxoriginx", 0.0) as f32,
            num_or(map, "parallaxoriginy", 0.0) as f32,
        ),
        tile_order: match text(map, "renderorder") {
            "right-up" => TileOrder::RightUp,
            "left-down" => TileOrder::LeftDown,
            "left-up" => TileOrder::LeftUp,
            _ => TileOrder::RightDown,
        },
        properties: props_of(map),
        tilesets,
        layers,
        files: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base64_encode(bytes: &[u8]) -> String {
        const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
            for i in 0..4 {
                let c = if i <= chunk.len() {
                    ABC[(n >> (18 - 6 * i) & 63) as usize]
                } else {
                    b'='
                };
                out.push(char::from(c));
            }
        }
        out
    }

    #[test]
    fn compressed_layer_data_unpacking_past_the_cell_limit_is_refused() {
        use std::io::Write as _;
        // 64 MiB + 4 bytes of zeros: one cell more than a layer may have,
        // from about 64 KiB of zlib.
        let cells = usize::try_from(super::super::level::MAX_LAYER_CELLS).unwrap() + 1;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(&vec![0u8; cells * 4]).unwrap();
        let data = Value::String(base64_encode(&z.finish().unwrap()));
        let err = gids(&json!({ "compression": "zlib" }), &data, "bomb.tmj").unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Limit, "{}", err.message());
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&[1, 0, 0, 0, 2, 0, 0, 0]).unwrap();
        let data = Value::String(base64_encode(&z.finish().unwrap()));
        assert_eq!(
            gids(&json!({ "compression": "zlib" }), &data, "ok.tmj").unwrap(),
            [1, 2]
        );
    }

    #[test]
    fn base64_decodes_with_padding_and_line_breaks() {
        assert_eq!(base64("AQAAAAIAAAA=").unwrap(), [1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(base64("aGVs\n  bG8=").unwrap(), b"hello");
        assert!(base64("a*b").is_err());
    }

    #[test]
    fn gids_carry_their_flips_and_find_their_tileset() {
        let file = |first, index, images| SetFile {
            first,
            source: None,
            index,
            images,
        };
        let sets = Sets {
            files: vec![
                file(1, 0, None),
                file(11, 1, None),
                file(21, 2, Some([(0, 2), (4, 3)].into())),
            ],
            tilesets: Vec::new(),
            loose: Vec2::Y,
        };
        assert_eq!(sets.lookup(0), None);
        assert_eq!(sets.lookup(3), Some((0, 2, 0)));
        assert_eq!(
            sets.lookup(12 | FLIP_H | FLIP_D),
            Some((1, 1, TileMap::FLIP_X | TileMap::FLIP_DIAGONAL))
        );
        assert_eq!(sets.lookup(25), Some((3, 0, 0)), "each image is a tileset");
        assert_eq!(sets.lookup(23), None, "one that was taken out of the collection");
    }
}
