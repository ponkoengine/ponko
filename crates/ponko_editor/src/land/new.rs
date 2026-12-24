//! New ground: its files, and an entity that shows it.

use ponko::terrain::TerrainMap;

use crate::editor::Editor;
use crate::level_view;
use crate::settings;

/// What a new terrain is like.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// How long a side is, in metres.
    pub size: f32,
    /// How many heights there are along it.
    pub points: usize,
    /// How deep and how high it can go.
    pub low: f32,
    pub high: f32,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            size: 256.0,
            points: 257,
            low: -20.0,
            high: 80.0,
        }
    }
}

/// Writes a new terrain and puts it into the level in front, in the middle
/// of what is seen.
///
/// # Errors
/// Says what went wrong.
pub fn put(editor: &mut Editor, plan: &Plan) -> Result<(), String> {
    let map = TerrainMap::flat(plan.points, plan.size, plan.low..=plan.high, 0.0);
    let project = editor.project.as_mut().ok_or("There is no project open")?;
    let name = project.free_name("", "terrain", ".json");
    for (file, bytes) in map.files(&name) {
        settings::write_bytes(&project.file(&file), &bytes).map_err(|e| format!("{file}: {e}"))?;
    }
    project.rescan();
    let mut place = None;
    if let Some(level) = editor.level() {
        place = Some(level_view::middle(level));
    }
    let front = editor
        .level()
        .map(|level| level.name.clone())
        .ok_or("There is no level open")?;
    let mut level = editor.take_level(&front).ok_or("There is no level open")?;
    let made = editor.project.as_ref().zip(place).map(|(project, at)| {
        let entity = level.entity_for(project, &name, at)?;
        let id = level.doc.edit("New Terrain", |tx| tx.spawn(entity));
        level.selection.set([id]);
        Ok(())
    });
    editor.put_level(level);
    editor.tool = super::TERRAIN;
    made.unwrap_or(Ok(()))
}
