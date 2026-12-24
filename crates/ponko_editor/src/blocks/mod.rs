//! Building 3D levels from blocks: the tool in the view, the Blocks panel
//! beside it, and what the two share. The map is the engine's
//! [`BlockMap`], a component like any other.

mod look;
mod panel;
pub mod plan;
mod tool;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use ponko::blocks::{Block, BlockMap};
use ponko::d3;
use ponko::prelude::*;
use ponko::render::MeshData;
use serde::Deserialize as _;
use serde_json::{Value, json};

use crate::document::{Document, Entity as Thing, Id, Tx};
use crate::editor::{Editor, Request};
use crate::icons;
use crate::level::Selection;
use crate::shapes::Shape;
use crate::stage::Stage;
use crate::transform;

/// The tool and the panel have the same name.
pub const BLOCKS: &str = "blocks";
/// The component.
pub const NAME: &str = "BlockMap";

/// What the left button does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Brush,
    Rectangle,
    Room,
    Fill,
    Eraser,
}

impl Mode {
    pub const ALL: [(Self, &'static str, &'static str, &'static str); 5] = [
        (Self::Brush, icons::PENCIL_SIMPLE, "Brush", "1"),
        (Self::Rectangle, icons::SQUARE, "Rectangle", "2"),
        (Self::Room, icons::HOUSE, "Room: a floor and the walls around it", "3"),
        (Self::Fill, icons::PAINT_BUCKET, "Fill, up to the walls", "4"),
        (Self::Eraser, icons::ERASER, "Eraser", "5"),
    ];
}

/// How a block looks, for pictures of it.
pub struct Piece {
    pub mesh: MeshData,
    pub shape: Option<Shape>,
}

/// What the tool and the panel know.
pub struct Builder {
    pub mode: Mode,
    /// The block in hand.
    pub block: Block,
    /// Builds on the floor this many cells up, or on what is higher there.
    pub level: i32,
    /// What is over that level isn't shown.
    pub cut: bool,
    /// The cell under the pointer.
    pub over: Option<IVec3>,
    /// The map built last.
    map: Option<Id>,
    read: Option<(Id, u64, Arc<BlockMap>)>,
    /// By set, name and size of a cell.
    pieces: HashMap<(String, String, [u32; 3]), Arc<Piece>>,
    /// Whether the tool was in use a frame ago.
    on: bool,
}

impl Default for Builder {
    fn default() -> Self {
        Self {
            mode: Mode::Brush,
            block: Block::new("cube"),
            level: 0,
            cut: false,
            over: None,
            map: None,
            read: None,
            pieces: HashMap::new(),
            on: false,
        }
    }
}

thread_local! {
    /// Only the window's thread draws.
    static BUILDER: RefCell<Builder> = RefCell::default();
}

/// Lets `with` have what the tool and the panel share.
pub fn with<R>(with: impl FnOnce(&mut Builder) -> R) -> R {
    BUILDER.with_borrow_mut(with)
}

/// A map that is built.
#[derive(Clone)]
pub struct Target {
    /// None as long as there is no map: the first block makes one.
    pub id: Option<Id>,
    pub map: Arc<BlockMap>,
    pub at: d3::Transform,
}

/// Whether entity `id` is a map of blocks.
pub fn is_map(doc: &Document, id: Id) -> bool {
    doc.component(id, NAME).is_some()
}

/// How a level keeps `map`: by way of its text, since a size of 1.95 is
/// 1.9500000476837158 as a value of its own.
pub fn value(map: &BlockMap) -> Value {
    let text = serde_json::to_string(map).ok();
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}))
}

/// The map a component says; an error for one the engine wouldn't take
/// either.
pub fn read(value: &Value) -> Result<BlockMap, String> {
    BlockMap::deserialize(value).map_err(|e| e.to_string())
}

/// A new map, without a block.
pub fn empty() -> Thing {
    let at = transform::write_3d(&d3::Transform::default());
    Thing::new(json!({ "EntityName": "Blocks", "Transform3D": at, NAME: value(&BlockMap::default()) }))
}

impl Builder {
    /// The map to build: the selected one, else the one built last, else the
    /// level's first; an empty one that isn't there yet if it has none.
    ///
    /// # Errors
    /// Says why it can't be read.
    pub fn target(&mut self, doc: &Document, selection: &Selection) -> Result<Target, String> {
        let known = selection.primary().into_iter().chain(self.map);
        let id = known.chain(doc.ids().iter().copied()).find(|id| is_map(doc, *id));
        let Some(id) = id else {
            return Ok(Target {
                id: None,
                map: Arc::default(),
                at: d3::Transform::default(),
            });
        };
        self.map = Some(id);
        let now = (id, doc.revision());
        let map = match &self.read {
            Some((of, when, map)) if (*of, *when) == now => map.clone(),
            _ => {
                let map = Arc::new(read(doc.component(id, NAME).unwrap_or(&Value::Null))?);
                self.read = Some((now.0, now.1, map.clone()));
                map
            }
        };
        let at = transform::world_3d(doc, id).unwrap_or_default();
        Ok(Target { id: Some(id), map, at })
    }

    /// How `name` looks in `map`.
    pub fn piece(&mut self, stage: &mut Stage, map: &BlockMap, name: &str) -> Arc<Piece> {
        let size = map.cell_size();
        let key = (
            map.set_file().to_string(),
            name.to_string(),
            size.to_array().map(f32::to_bits),
        );
        let new = || {
            let mesh = stage.engine().block_shape(map.set_file(), name, size);
            let shape = Shape::new(&mesh);
            Arc::new(Piece { mesh, shape })
        };
        self.pieces.entry(key).or_insert_with(new).clone()
    }

    /// Takes block `name`, to build with.
    pub fn take(&mut self, name: &str) {
        self.block = Block::new(name).turned(i32::from(self.block.turns()));
        if matches!(self.mode, Mode::Eraser | Mode::Room) {
            self.mode = Mode::Brush;
        }
    }

    pub fn turn(&mut self, quarters: i32) {
        self.block = self.block.clone().turned(quarters);
    }
}

/// Changes `target` in `tx`; makes it if it isn't there yet.
pub fn change(tx: &mut Tx, target: &Target, map: &BlockMap) -> Id {
    if let Some(id) = target.id {
        tx.set(id, NAME, value(map));
        return id;
    }
    let mut new = empty();
    new.components.insert(NAME.into(), value(map));
    tx.spawn(new)
}

/// Brings the panel up when building starts and the inspector when it ends,
/// and shows all of the map again.
pub fn watch(editor: &mut Editor) {
    let on = editor.tool == BLOCKS;
    let was = with(|b| {
        if on && !b.on {
            // The files may have changed.
            b.pieces.clear();
        }
        std::mem::replace(&mut b.on, on)
    });
    if on != was {
        editor.request(Request::Panel(if on { BLOCKS } else { "inspector" }));
    }
    if was && !on {
        with(|b| b.over = None);
        if let Some(stage) = editor.level_mut().and_then(|level| level.at_hand().stage) {
            stage.cut_blocks(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_kept_with_the_digits_that_were_typed() {
        let map = BlockMap::new([2.0, 1.95, 2.0].into());
        assert_eq!(value(&map)["size"], json!([2.0, 1.95, 2.0]));
    }
}
