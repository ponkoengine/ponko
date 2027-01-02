//! Forests, rocks and plants of 3D levels: the scatter tool in the view, the
//! Scatter panel beside it, and what the two share. A scatter is the engine's
//! [`ScatterMap`], in the files the game reads: how dense its pieces are
//! where, and the rules by which each finds its place.

mod panel;
pub mod store;
mod stroke;
mod tool;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::Vec3;
use ponko::terrain::{ScatterItem, ScatterMap, ScatterRules};

use crate::document::{Document, Id};
use crate::editor::{Editor, Request};
use crate::maps::Change;
use crate::stage::{Place, Stage};
use crate::{icons, settings, transform};

/// The tool and the panel have the same name.
pub const SCATTER: &str = "scatter";

/// What the left button does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Paint,
    /// Single pieces, by hand.
    Pieces,
}

impl Mode {
    pub const ALL: [(Self, &'static str, &'static str); 2] = [
        (Self::Paint, icons::PAINT_BRUSH, "Paint, with Shift erase"),
        (
            Self::Pieces,
            icons::HAND,
            "Put, move and turn single pieces, with Shift take them away",
        ),
    ];
}

/// What the tool and the panel know.
pub struct Wood {
    pub mode: Mode,
    /// How far the brush reaches, in metres.
    pub radius: f32,
    /// How dense it paints, 0 to 1.
    pub density: f32,
    /// How much of the radius fades out, 0 to 1.
    pub edge: f32,
    /// The item in hand, for single pieces.
    pub item: usize,
    /// The scatter painted last.
    pub last: Option<Id>,
    /// Whether the tool was in use a frame ago.
    on: bool,
}

impl Default for Wood {
    fn default() -> Self {
        Self {
            mode: Mode::Paint,
            radius: 8.0,
            density: 1.0,
            edge: 0.4,
            item: 0,
            last: None,
            on: false,
        }
    }
}

thread_local! {
    /// Only the window's thread draws.
    static WOOD: RefCell<Wood> = RefCell::default();
}

/// Lets `with` have what the tool and the panel share.
pub fn with<R>(with: impl FnOnce(&mut Wood) -> R) -> R {
    WOOD.with_borrow_mut(with)
}

/// Whether entity `id` shows a scatter.
pub fn is_scatter(doc: &Document, id: Id) -> bool {
    doc.component(id, "ScatterFile").is_some()
}

/// A scatter that an entity shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub id: Id,
    pub name: String,
    pub file: PathBuf,
    /// Where the entity is: places in the file count from there.
    pub at: Vec3,
}

impl Target {
    /// The scatter that entity `id` shows, if its file reads.
    pub fn of(doc: &Document, stage: &Stage, id: Id) -> Option<Self> {
        let entity = doc.entity(id)?;
        let name = entity.get("ScatterFile")?.get("path")?.as_str()?;
        let file = stage.file_of(name)?;
        store::with(&file, |_| ()).ok()?;
        let at = entity.get("Transform3D").map(transform::read_3d)?.position;
        let name = name.to_string();
        Some(Self { id, name, file, at })
    }
}

/// All scatters of a level.
pub fn targets(doc: &Document, stage: &Stage) -> Vec<Target> {
    let ids = doc.ids().iter().filter(|&&id| is_scatter(doc, id));
    ids.filter_map(|&id| Target::of(doc, stage, id)).collect()
}

/// The scatter that is painted: the `selected` one, the one painted last, or
/// the level's first.
pub fn target(doc: &Document, stage: &Stage, selected: Option<Id>, last: Option<Id>) -> Option<Target> {
    let known = selected.into_iter().chain(last);
    let all = known.chain(doc.ids().iter().copied());
    all.filter(|&id| is_scatter(doc, id))
        .find_map(|id| Target::of(doc, stage, id))
}

/// Has `with` change the scatter in `file`, as one step to undo; those with
/// the same `merge` join.
///
/// # Errors
/// Says why it can't be read.
pub fn change(
    doc: &mut Document,
    file: &Path,
    label: &str,
    merge: Option<u64>,
    with: impl FnOnce(&mut ScatterMap),
) -> Result<(), String> {
    let before = store::with(file, ScatterMap::clone)?;
    let mut after = before.clone();
    with(&mut after);
    if after != before {
        keep(doc, file, label, merge, before, after);
    }
    Ok(())
}

/// Makes a step to undo of a change to the scatter in `file`.
fn keep(doc: &mut Document, file: &Path, label: &str, merge: Option<u64>, before: ScatterMap, after: ScatterMap) {
    let change = store::Change {
        before: Arc::new(before),
        after: Arc::new(after),
    };
    let file = file.to_path_buf();
    let edit = |tx: &mut crate::document::Tx| tx.map(Change::Scatter { file, change });
    match merge {
        Some(key) => doc.edit_merged(label, key, edit),
        None => doc.edit(label, edit),
    }
}

/// What usually stands around in a level, with the rules for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Trees,
    Rocks,
    Plants,
}

impl Sort {
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Trees, "Trees", "Upright, some metres apart, not on steep ground"),
        (Self::Rocks, "Rocks", "Few, of all sizes, lying as the ground does"),
        (
            Self::Plants,
            "Plants",
            "Flowers, ferns, reeds: close together, only drawn near the camera",
        ),
    ];

    /// What `name`, a file, sounds like.
    pub fn of(name: &str) -> Option<Self> {
        let title = panel::title(name).to_lowercase();
        let has = |list: &[&str]| {
            title.split_whitespace().any(|word| {
                let many = |one: &&str| {
                    word.strip_prefix(*one)
                        .is_some_and(|rest| matches!(rest, "" | "s" | "es"))
                };
                list.iter().any(many)
            })
        };
        if has(&["rock", "stone", "boulder", "pebble"]) {
            Some(Self::Rocks)
        } else if has(&["plant", "grass", "flower", "fern", "reed", "mushroom", "clover", "weed"]) {
            Some(Self::Plants)
        } else {
            let trees = [
                "tree", "pine", "birch", "oak", "palm", "bush", "fir", "spruce", "cactus", "pinetree", "palmtree",
            ];
            has(&trees).then_some(Self::Trees)
        }
    }

    pub fn rules(self) -> ScatterRules {
        let mut rules = ScatterRules::default();
        match self {
            Self::Trees => {
                (rules.per_100_m2, rules.min_distance) = (6.0, 2.2);
                rules.slope = [0.0, 35.0];
            }
            Self::Rocks => {
                (rules.per_100_m2, rules.min_distance) = (2.0, 2.5);
                rules.scale = [0.6, 1.6];
                rules.slope = [0.0, 60.0];
                (rules.lean_with_ground, rules.sink) = (0.7, 0.1);
            }
            Self::Plants => {
                (rules.per_100_m2, rules.min_distance) = (300.0, 0.3);
                rules.scale = [0.7, 1.3];
                (rules.lean_with_ground, rules.beside_paths) = (0.6, 0.8);
                (rules.distance, rules.shadows) = (Some(70.0), false);
            }
        }
        rules
    }

    /// How much larger pieces have to be that are models `tall` high, so that
    /// they are as high as such things are: many kits have trees of a metre,
    /// some have them in centimetres. 1 for those that could be meant so.
    fn grown(self, tall: f32) -> f32 {
        let (usual, [least, most]) = match self {
            Self::Trees => (6.0, [2.0, 40.0]),
            Self::Rocks => (1.0, [0.3, 10.0]),
            Self::Plants => (0.5, [0.1, 3.0]),
        };
        if !(tall > 0.0 && tall.is_finite()) || (least..=most).contains(&tall) {
            return 1.0;
        }
        let times = usual / tall;
        // A number somebody could have typed.
        let digit = 10.0f32.powf(times.log10().floor());
        (times / digit).round() * digit
    }

    /// What bodies touch of a model of it, as its settings say it.
    fn solid(self) -> Option<&'static str> {
        match self {
            Self::Trees => Some("trunk"),
            Self::Rocks => Some("hull"),
            Self::Plants => None,
        }
    }

    /// How far the wind moves a model of it, as its settings say it.
    fn sway(self) -> Option<f32> {
        match self {
            Self::Trees => Some(1.0),
            Self::Rocks => None,
            // They are low, and the wind bends what is high.
            Self::Plants => Some(2.0),
        }
    }

    fn stem(self) -> &'static str {
        match self {
            Self::Trees => "forest",
            Self::Rocks => "rocks",
            Self::Plants => "plants",
        }
    }
}

/// Writes a new scatter of `pieces` and puts it into the level in front,
/// ready to paint.
///
/// # Errors
/// Says what went wrong.
pub fn begin(editor: &mut Editor, sort: Sort, rules: ScatterRules, pieces: &[String]) -> Result<(), String> {
    let mut map = ScatterMap::new(pieces.iter().map(ScatterItem::new));
    map.rules = rules;
    // A prefab is as large as somebody wanted it.
    let models = pieces.iter().filter(|name| !name.ends_with(".json"));
    let stage = editor.level_mut().and_then(crate::level::Level::stage_mut);
    if let Some(stage) = stage {
        let tall = models.filter_map(|name| stage.height_of(name)).fold(0.0, f32::max);
        let grown = sort.grown(tall);
        map.rules.scale = map.rules.scale.map(|scale| scale * grown);
    }
    settle(editor, pieces, sort);
    let project = editor.project.as_mut().ok_or("There is no project open")?;
    let name = project.free_name("scatter", sort.stem(), ".json");
    for (file, bytes) in map.files(&name) {
        settings::write_bytes(&project.file(&file), &bytes).map_err(|e| format!("{file}: {e}"))?;
    }
    project.rescan();
    let front = editor.level().ok_or("There is no level open")?.name.clone();
    let mut level = editor.take_level(&front).ok_or("There is no level open")?;
    let made = editor.project.as_ref().map(|project| {
        let entity = level.entity_for(project, &name, Place::Solid(Vec3::ZERO))?;
        let id = level.doc.edit("New Scatter", |tx| tx.spawn(entity));
        level.selection.set([id]);
        with(|wood| (wood.last, wood.item, wood.mode) = (Some(id), 0, Mode::Paint));
        Ok(())
    });
    editor.put_level(level);
    editor.tool = SCATTER;
    made.unwrap_or(Ok(()))
}

/// Has the models among `pieces` be solid and move in the wind as what `sort`
/// says they are, but for those of which that is said already.
fn settle(editor: &mut Editor, pieces: &[String], sort: Sort) {
    use crate::asset_settings::{self, In};
    let solid = sort.solid().map(|solid| (["collider"], solid.into()));
    let sway = sort.sway().map(|sway| (["sway"], sway.into()));
    let wanted: Vec<([&str; 1], serde_json::Value)> = solid.into_iter().chain(sway).collect();
    let Some(project) = &editor.project else { return };
    let open = |name: &str| -> Vec<usize> {
        let said = match asset_settings::said(project, &editor.asset_settings, In::Use, name) {
            Ok(said) if !name.ends_with(".json") => said,
            _ => return Vec::new(),
        };
        let unsaid = |i: &usize| asset_settings::at(&said.all, &wanted[*i].0).is_none();
        (0..wanted.len()).filter(unsaid).collect()
    };
    let open: std::collections::BTreeMap<String, Vec<usize>> = pieces
        .iter()
        .map(|name| (name.clone(), open(name)))
        .filter(|(_, open)| !open.is_empty())
        .collect();
    if !open.is_empty() {
        let models: Vec<String> = open.keys().cloned().collect();
        let sets = |name: &str| {
            let open = open.get(name).into_iter().flatten();
            open.map(|i| (&wanted[*i].0[..], Some(wanted[*i].1.clone()))).collect()
        };
        asset_settings::change(editor, In::Use, &models, "Set up the Models".to_string(), &sets);
    }
}

/// Brings the panel up when painting starts and the inspector when it ends.
pub fn watch(editor: &mut Editor) {
    let on = editor.tool == SCATTER;
    let was = with(|wood| std::mem::replace(&mut wood.on, on));
    if on != was && (on || editor.tool != crate::land::TERRAIN) {
        editor.request(Request::Panel(if on { SCATTER } else { "inspector" }));
    }
}

#[cfg(test)]
mod tests {
    use glam::{Quat, ivec2};

    use super::stroke::{Brush, Stroke};
    use super::*;

    #[test]
    fn small_and_huge_models_get_the_size_of_what_they_are() {
        assert_eq!(Sort::Trees.grown(1.2), 5.0);
        assert_eq!(Sort::Trees.grown(600.0), 0.01);
        assert_eq!(Sort::Trees.grown(7.5), 1.0);
        assert_eq!(Sort::Rocks.grown(0.15), 7.0);
        assert_eq!(Sort::Plants.grown(0.0), 1.0);
    }

    #[test]
    fn strokes_go_back_one_by_one_and_pieces_put_by_hand_outlive_a_rule() {
        let folder = std::env::temp_dir().join(format!("ponko_scatter_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("forest.json");
        let map = ScatterMap::new([ScatterItem::new("tree.glb")]);
        for (name, bytes) in map.files("forest.json") {
            std::fs::write(folder.join(name), bytes).unwrap();
        }
        let target = Target {
            id: 0,
            name: "forest.json".into(),
            file: file.clone(),
            at: Vec3::new(100.0, 0.0, 0.0),
        };
        let mut doc = Document::new_3d();
        let brush = Brush {
            radius: 6.0,
            density: 1.0,
            edge: 0.3,
        };
        let paint = |doc: &mut Document, x: f32| {
            let mut stroke = Stroke::new(&target).unwrap();
            stroke.go(brush, Vec3::new(x, 0.0, 0.0), &mut |_| None);
            stroke.go(brush, Vec3::new(x + 5.0, 0.0, 0.0), &mut |_| None);
            stroke.end(doc, "Paint");
        };
        let at = |x: i32| store::with(&file, |map| map.density(ivec2(x, 0))).unwrap();
        paint(&mut doc, 100.0);
        paint(&mut doc, 150.0);
        assert_eq!((at(0), at(50)), (255, 255));
        doc.undo();
        assert_eq!((at(0), at(50)), (255, 0));
        doc.redo();
        assert_eq!((at(0), at(50)), (255, 255));

        change(&mut doc, &file, "Move a Piece", None, |map| {
            map.take_away(ponko::terrain::ScatterId([0, 0, 0]));
            map.place(0, Vec3::new(3.0, 0.0, 4.0), Quat::IDENTITY, 1.5);
        })
        .unwrap();
        change(&mut doc, &file, "Change the Rules", None, |map| {
            map.rules.per_100_m2 = 50.0
        })
        .unwrap();
        // What is kept for after a crash says the same.
        let now = store::with(&file, ScatterMap::clone).unwrap();
        let text = crate::land::store::packed("kept-scatter", "forest.json", now.files("forest.json"));
        let recovered = store::recovered(&file, &text).unwrap();
        assert_eq!(*recovered.after, now);
        // As the level's save writes them, and the game reads them.
        let files = store::unsaved(&file);
        for (path, bytes) in &files {
            std::fs::write(path, bytes).unwrap();
        }
        store::saved(&file, &files);
        assert!(!store::is_dirty(&file));
        store::close(&folder);
        let kept = |map: &ScatterMap| {
            (
                map.placed.len(),
                map.placed[0].scale,
                map.removed.len(),
                map.rules.per_100_m2,
            )
        };
        assert_eq!(store::with(&file, kept).unwrap(), (1, 1.5, 1, 50.0));
        assert_eq!((at(0), at(50)), (255, 255));
        store::close(&folder);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_piece_that_leaves_the_scatter_takes_only_its_own_along() {
        let mut map = ScatterMap::new(["a.glb", "b.glb", "c.glb"].map(ScatterItem::new));
        for item in 0..3 {
            map.place(item, Vec3::ZERO, Quat::IDENTITY, 1.0);
        }
        map.remove_item(1);
        let left: Vec<_> = map.placed.iter().map(|p| map.items[p.item].piece.as_str()).collect();
        assert_eq!(left, ["a.glb", "c.glb"]);
    }
}
