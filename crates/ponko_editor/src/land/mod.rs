//! Shaping the ground of 3D levels: the terrain tool in the view, the
//! Terrain panel beside it, and what the two share. The ground is the
//! engine's [`TerrainMap`], in the files the game reads.

mod brush;
pub mod field;
mod form;
mod fresh;
mod looks;
mod new;
pub mod panel;
mod stand;
pub mod store;
pub mod tool;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ponko::terrain::TerrainMap;

use self::form::{Heights, Press};
use crate::commands::Command;
use crate::document::{Document, Id};
use crate::editor::{Editor, Request};
use crate::icons;
use crate::log::Level as Weight;
use crate::maps::Change;

/// The tool and the panel have the same name.
pub const TERRAIN: &str = "terrain";

/// What the left button does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Raise,
    Flatten,
    Ramp,
    Smooth,
    Rough,
    Stamp,
    Paint,
    Holes,
}

impl Mode {
    pub const ALL: [(Self, &'static str, &'static str); 8] = [
        (Self::Raise, icons::ARROW_LINE_UP, "Raise, with Shift lower"),
        (Self::Flatten, icons::ALIGN_BOTTOM, "Flatten to one height"),
        (
            Self::Ramp,
            icons::TRIANGLE,
            "Ramp, from one point up or down to another",
        ),
        (Self::Smooth, icons::WAVES, "Smooth"),
        (Self::Rough, icons::SCRIBBLE, "Roughen, with Shift smooth"),
        (
            Self::Stamp,
            icons::STAMP,
            "Stamp a mountain, a crater or a picture, with Shift into the ground",
        ),
        (
            Self::Paint,
            icons::PAINT_BRUSH,
            "Paint a layer, with Shift take paint away",
        ),
        (
            Self::Holes,
            icons::CIRCLE_DASHED,
            "Holes, for caves and cellars, with Shift close them",
        ),
    ];
}

/// How the brush works.
#[derive(Debug, Clone, PartialEq)]
pub struct Brush {
    /// In metres.
    pub radius: f32,
    /// How fast it works, 0 to 1.
    pub strength: f32,
    /// How much of the radius fades out, 0 to 1.
    pub edge: f32,
    /// How uneven it works, as the weather does, 0 to 1.
    pub natural: f32,
    /// The layer in hand.
    pub layer: usize,
}

/// Where the ground wanted to go on and the terrain's limits ended it.
#[derive(Debug, Clone, PartialEq)]
pub struct Stopped {
    pub file: PathBuf,
    /// At the top, not at the bottom.
    pub top: bool,
}

/// What the tool and the panel know.
pub struct Land {
    pub mode: Mode,
    pub brush: Brush,
    /// Where flat ground goes to; `None` for where the stroke begins.
    pub level: Option<f32>,
    /// How wide a ramp is, in metres.
    pub width: f32,
    /// What a stamp presses in, how far it is turned in degrees, and how
    /// high it is in metres.
    pub press: Press,
    pub picture: Option<(String, Arc<Heights>)>,
    pub turn: f32,
    pub height: f32,
    /// What stands on the ground goes with it.
    pub carries: bool,
    /// Ground wanted beside that of an entity, and on which side.
    pub wanted: Option<(Id, glam::Vec3)>,
    /// How high the ground under the pointer is.
    pub over: Option<f32>,
    pub stopped: Option<Stopped>,
    /// The terrain shaped last.
    pub last: Option<Id>,
    /// Whether the tool was in use a frame ago.
    on: bool,
}

impl Default for Land {
    fn default() -> Self {
        Self {
            mode: Mode::Raise,
            brush: Brush {
                radius: 8.0,
                strength: 0.5,
                edge: 0.7,
                natural: 0.5,
                layer: 0,
            },
            level: None,
            width: 6.0,
            press: Press::Mountain,
            picture: None,
            turn: 0.0,
            height: 12.0,
            carries: true,
            wanted: None,
            over: None,
            stopped: None,
            last: None,
            on: false,
        }
    }
}

thread_local! {
    /// Only the window's thread draws.
    static LAND: RefCell<Land> = RefCell::default();
}

/// Lets `with` have what the tool and the panel share.
pub fn with<R>(with: impl FnOnce(&mut Land) -> R) -> R {
    LAND.with_borrow_mut(with)
}

/// Whether entity `id` shows a terrain.
pub fn is_land(doc: &Document, id: Id) -> bool {
    doc.component(id, "TerrainFile").is_some()
}

inventory::submit! {
    Command::new(THEIRS, "Take the Ground of the Other Program", icons::MOUNTAINS, |editor| {
        let Some(file) = store::theirs() else { return };
        let Some(level) = editor.level_mut() else { return };
        let label = "Take the Changed Terrain";
        let taken = store::take_theirs(&file).and_then(|theirs| {
            change(&mut level.doc, &file, label, None, |map| {
                *map = theirs;
                Ok(())
            })
        });
        if let Err(why) = taken {
            editor.toast(Weight::Error, why);
        }
    })
    .when(|editor| editor.level().is_some() && store::theirs().is_some())
}

/// The command that takes what another program wrote.
pub const THEIRS: &str = "terrain.theirs";

/// Has `with` change all of the terrain in `file`, as one step to undo;
/// those with the same `merge` join.
///
/// # Errors
/// Says why it can't be so.
pub fn change(
    doc: &mut Document,
    file: &Path,
    label: &str,
    merge: Option<u64>,
    with: impl FnOnce(&mut TerrainMap) -> Result<(), String>,
) -> Result<(), String> {
    let change = store::whole(file, with)?;
    let file = file.to_path_buf();
    let edit = |tx: &mut crate::document::Tx| tx.map(Change::Ground { file, change });
    match merge {
        Some(key) => doc.edit_merged(label, key, edit),
        None => doc.edit(label, edit),
    }
    Ok(())
}

/// Lets the terrain in `file` go half as high again, or as deep. The ground
/// stays as it is.
///
/// # Errors
/// Says why it can't be read.
pub fn more_room(doc: &mut Document, file: &Path, top: bool) -> Result<(), String> {
    change(doc, file, "Raise the Limit", None, |map| {
        let limits = map.limits();
        let more = ((limits.end() - limits.start()) / 2.0).max(1.0).round();
        map.set_limits(if top {
            *limits.start()..=limits.end() + more
        } else {
            limits.start() - more..=*limits.end()
        });
        Ok(())
    })
}

/// Brings the panel up when shaping starts and the inspector when it ends.
pub fn watch(editor: &mut Editor) {
    let on = editor.tool == TERRAIN;
    let was = with(|land| std::mem::replace(&mut land.on, on));
    if on != was {
        // The next tool may bring up a panel of its own.
        if on || editor.tool != crate::scatter::SCATTER {
            editor.request(Request::Panel(if on { TERRAIN } else { "inspector" }));
        }
    }
    if was && !on {
        with(|land| (land.over, land.stopped) = (None, None));
    }
    if let Some((id, side)) = with(|land| land.wanted.take())
        && let Err(why) = new::beside(editor, id, side)
    {
        editor.toast(Weight::Error, why);
    }
}
