//! How a map begins: with a picture whose tiles are found in it. The files
//! are Tiled's: a tileset beside the picture, and a map in `maps`.

use std::path::{Path, PathBuf};

use ponko::prelude::*;
use ponko::tilemap::TerrainKind;
use serde_json::json;

use super::{TILES, Target, file_of};
use crate::asset_settings::{self, In};
use crate::document::{Document, Id};
use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::maps::guess::{self, Cuts};
use crate::maps::sets::{self, Set};
use crate::maps::{self, Change, Map, block, look, shape, terrain};
use crate::project::{AssetKind, Project};
use crate::{live, manifest, settings, thumbnails};

/// The folder of new maps.
const MAPS: &str = "maps";

/// The pictures of the project that a map can begin with, the likely ones
/// first.
pub fn pictures(project: &Project) -> Vec<String> {
    let mut list = project.of_kind(AssetKind::Image);
    list.retain(|name| !name.starts_with("shape:") && !name.to_ascii_lowercase().ends_with(".svg"));
    let likely = |name: &String| {
        let name = name.to_ascii_lowercase();
        !["tile", "terrain", "sheet", "ground", "world", "dungeon"]
            .iter()
            .any(|word| name.contains(word))
    };
    list.sort_by_key(likely);
    list
}

/// The tileset of picture `name`: the one beside it, or a new one with the
/// tiles that are seen in it. Its file, and how many tiles it has.
///
/// # Errors
/// Says why the picture can't be read, or the file not be written.
pub fn tileset(project: &Project, name: &str) -> Result<(PathBuf, u32), String> {
    let lower = name.to_ascii_lowercase();
    let file = project.file(name);
    if [".tsj", ".tsx"].iter().any(|ending| lower.ends_with(ending)) {
        let set = Set::alone(&file).ok_or("it can't be read")?;
        return Ok((file, set.count()));
    }
    let picture = thumbnails::open_image(&file)?;
    let size = ivec2(picture.width() as i32, picture.height() as i32);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let own = file
        .file_name()
        .map(|own| own.to_string_lossy().into_owned())
        .unwrap_or_default();
    for ending in [".tsj", ".tsx"] {
        let there = project.file(&format!("{stem}{ending}"));
        if let Some(set) = Set::alone(&there).filter(|set| set.image().as_deref() == Some(&file)) {
            return Ok((there, set.count()));
        }
    }
    let by = guess::cuts(&picture, name);
    let title = stem.rsplit('/').next().unwrap_or(stem);
    let set = sets::cut(title, &own, size, by);
    let parent = name.rsplit_once('/').map_or("", |(parent, _)| parent);
    let to = project.file(&project.free_name(parent, title, ".tsj"));
    settings::write_file(&to, &crate::json::write(&set)).map_err(|e| e.to_string())?;
    let count = Set::alone(&to).map_or(0, |set| set.count());
    Ok((to, count))
}

/// Makes a map with the tiles of picture `name` for entity `id`, or for a
/// new one, and starts to paint it.
pub fn begin(editor: &mut Editor, id: Option<Id>, name: &str) {
    if let Err(why) = make(editor, id, name) {
        editor.toast(Weight::Warn, format!("No map was made with {name}: {why}"));
    }
}

fn make(editor: &mut Editor, id: Option<Id>, name: &str) -> Result<(), String> {
    let (Some(level), Some(project)) = editor.level_and_project() else {
        return Err("no level is open".into());
    };
    let (tiles, count) = tileset(project, name)?;
    let set = Set::alone(&tiles).ok_or("its tiles can't be read")?;
    let title = level
        .title()
        .rsplit_once('.')
        .map_or(level.title(), |(title, _)| title)
        .to_string();
    let called = project.free_name(MAPS, &title, ".tmj");
    let file = project.file(&called);
    let mut map = Map::new(set.tile());
    if let Some(picture) = set.image().and_then(|image| thumbnails::open_image(&image).ok()) {
        let by = Cuts {
            tile: set.tile(),
            margin: set.margin(),
            spacing: set.spacing(),
        };
        let shape = guess::shape(&picture, by, name);
        if !shape.is_square() {
            map.set_shape(shape, shape::cell_for(shape, set.tile()));
        }
    }
    let first = map.add_set(&file, &tiles, count);
    settings::write_file(&file, &map.text(false)).map_err(|e| e.to_string())?;
    let id = id.filter(|&id| file_of(&level.doc, id).is_some());
    let id = id.unwrap_or_else(|| {
        let map = crate::document::Entity::new(json!({ "EntityName": "Tilemap", "TileMapFile": { "path": "" } }));
        let at = crate::stage::Place::Flat(Vec2::ZERO);
        crate::entities::add(level, map, at)
    });
    level.doc.edit("Start a Tilemap", |tx| {
        tx.set(id, "TileMapFile", json!({ "path": called }));
    });
    level.selection.set([id]);
    if let Some(project) = &mut editor.project {
        project.rescan();
    }
    keep_sharp(editor, name, set.tile());
    editor.tool = TILES;
    super::with(|p| p.take(crate::maps::cells::Stamp::one(first)));
    Ok(())
}

/// Has small tiles be drawn with sharp pixels, unless it is said how they
/// are, for them or in the whole game.
fn keep_sharp(editor: &mut Editor, name: &str, tile: IVec2) {
    let Some(project) = &editor.project else { return };
    if tile.min_element() > 32 || project.kind(name) != AssetKind::Image || manifest::sharp_pixels(&project.root) {
        return;
    }
    let said = asset_settings::said(project, &editor.asset_settings, In::Use, name);
    if said.is_ok_and(|said| !said.all.contains_key("filter")) {
        let sharp: asset_settings::Set = (&["filter"], Some(json!("nearest")));
        let label = "Keep Pixels Sharp".into();
        asset_settings::change(editor, In::Use, &[name.to_string()], label, &|_| vec![sharp.clone()]);
    }
}

/// Adds the tiles of picture or tileset `name` to a map.
pub fn add_tiles(editor: &mut Editor, target: &Target, name: &str) {
    let done = (|| {
        let project = editor.project.as_ref().ok_or("no project is open")?;
        let (tiles, count) = tileset(project, name)?;
        let map = maps::get(&target.file)?;
        if maps::sets(&map, &target.file)
            .iter()
            .any(|set| set.file.as_deref() == Some(&tiles))
        {
            return Err("its tiles are in the map already".to_string());
        }
        drop(map);
        let change = Change::map(&target.file, |map| {
            map.add_set(&target.file, &tiles, count);
        });
        if let (Some(change), Some(level)) = (change, editor.level_mut()) {
            level.doc.edit("Add Tiles", |tx| tx.map(change));
        }
        if let Some(set) = maps::sets(&maps::get(&target.file)?, &target.file).last() {
            super::with(|p| p.take(crate::maps::cells::Stamp::one(set.first)));
            keep_sharp(editor, name, set.tile());
        }
        Ok(())
    })();
    if let Err(why) = done {
        editor.toast(Weight::Warn, format!("{name}: {why}"));
    }
    if let Some(project) = &mut editor.project {
        project.rescan();
    }
}

/// Puts together all 47 tiles of the block of RPG Maker's at tile `from` of
/// `set`, in a picture beside its own, and adds them to the map with their
/// terrain. Says what became of it.
pub fn add_block(editor: &mut Editor, target: &Target, set: &Set, from: u32) -> Result<(), String> {
    let project = editor.project.as_ref().ok_or("no project is open")?;
    let file = set.image().ok_or("it has no picture")?;
    let bytes = live::read(&file).map_err(|e| e.to_string())?;
    let picture = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgba8();
    let (all, marks) = block::tiles(&picture, set.pixel(from), set.tile());
    let name = look::color_word(&all, set.tile());
    let own = file
        .strip_prefix(project.assets_folder())
        .map_err(|_| "its picture is outside the project")?
        .to_string_lossy()
        .replace('\\', "/");
    let (parent, stem) = own.rsplit_once('/').unwrap_or(("", &own));
    let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
    let title = format!("{stem}-{}", name.to_ascii_lowercase());
    let called = project.free_name(parent, &title, ".png");
    let mut png = std::io::Cursor::new(Vec::new());
    all.write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    let to = project.file(&called);
    settings::write_bytes(&to, png.get_ref()).map_err(|e| e.to_string())?;
    let stem = called.rsplit_once('.').map_or(called.as_str(), |(stem, _)| stem);
    let title = stem.rsplit('/').next().unwrap_or(stem);
    let size = ivec2(all.width() as i32, all.height() as i32);
    let by = Cuts {
        tile: set.tile(),
        margin: 0,
        spacing: 0,
    };
    let mut json = sets::cut(title, &format!("{title}.png"), size, by);
    let at = terrain::add(&mut json, name, TerrainKind::Both);
    terrain::set_marks(&mut json, at, &marks);
    let tiles = format!("{stem}.tsj");
    settings::write_file(&project.file(&tiles), &crate::json::write(&json)).map_err(|e| e.to_string())?;
    if let Some(project) = &mut editor.project {
        project.rescan();
    }
    add_tiles(editor, target, &tiles);
    keep_sharp(editor, &called, set.tile());
    Ok(())
}

/// Cuts the tiles of a set anew. A map with no other ones gets cells of
/// their size.
pub fn cut_again(doc: &mut Document, target: &Target, set: &Set, by: Cuts) {
    let size = set.image_size();
    let anew = set.change(|json| sets::cut_again(json, size, by));
    let only = maps::get(&target.file).is_ok_and(|map| maps::sets(&map, &target.file).len() == 1);
    doc.edit_merged("Cut Tiles", super::panel::CUT, |tx| {
        if let Some(change) = anew {
            tx.map(change);
        }
        let cells = Change::map(&target.file, |map| map.set_tile(by.tile));
        if let Some(change) = cells.filter(|_| only) {
            tx.map(change);
        }
    });
}

/// What is seen in the picture of a set now.
pub fn seen(set: &Set) -> Option<Cuts> {
    let file = set.image()?;
    let picture = image::load_from_memory(&live::read(&file).ok()?).ok()?.to_rgba8();
    Some(guess::cuts(&picture, &file.to_string_lossy()))
}

/// Has map `name`, which can only be shown, go on as one that can be
/// painted, with its tilesets, for entity `id`.
pub fn copy_of(editor: &mut Editor, id: Id, name: &str) {
    let copied = (|| {
        let project = editor.project.as_ref().ok_or("no project is open")?;
        let from = project.file(name);
        let mut map = maps::get(&from)?;
        let (parent, own) = name.rsplit_once('/').unwrap_or(("", name));
        let stem = own.rsplit_once('.').map_or(own, |(stem, _)| stem);
        let called = project.free_name(parent, stem, ".tmj");
        for set in maps::sets(&map, &from) {
            let Some(file) = set.file.filter(|file| !maps::can_paint(&file.to_string_lossy())) else {
                continue;
            };
            let to = file.with_extension("tsj");
            if !to.exists() {
                settings::write_file(&to, &crate::json::write(&set.json)).map_err(|e| e.to_string())?;
            }
            map.rename_set(set.index, &maps::called_from(&from, &to));
        }
        settings::write_file(&project.file(&called), &map.text(false)).map_err(|e| e.to_string())?;
        Ok::<String, String>(called)
    })();
    match copied {
        Ok(called) => {
            if let Some(level) = editor.level_mut() {
                let mut file = level
                    .doc
                    .component(id, "TileMapFile")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                file["path"] = json!(called);
                level
                    .doc
                    .edit("Make the Map Paintable", |tx| tx.set(id, "TileMapFile", file));
            }
            if let Some(project) = &mut editor.project {
                project.rescan();
            }
        }
        Err(why) => editor.toast(Weight::Warn, format!("{name}: {why}")),
    }
}

/// Whether `file` is one of LDtk's, which that program changes.
pub fn is_ldtk(file: &Path) -> bool {
    file.extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("ldtk"))
}
