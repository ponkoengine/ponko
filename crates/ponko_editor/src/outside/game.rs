//! The games that Play started keep to themselves how they are reached, in
//! the project's `target`. While scripts may use the editor, that is told to
//! them as well, so that they can look into the game that is being made.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::editor::Editor;
use crate::elsewhere;

/// Writes them down where others look, and takes that back when they are
/// over; at most twice a second.
pub fn tell(editor: &mut Editor) {
    let playing = editor.outside.is_open() && editor.runner.is_playing();
    let now = Instant::now();
    let soon = editor
        .outside
        .looked
        .is_some_and(|at| now - at < Duration::from_millis(500));
    if (soon && playing) || (!playing && editor.outside.told.is_empty()) {
        return;
    }
    editor.outside.looked = Some(now);
    let there = match (&editor.project, elsewhere::folder()) {
        (Some(project), Some(folder)) if playing => written(&project.root)
            .into_iter()
            .filter_map(|file| Some((folder.join(file.file_name()?), file)))
            .collect(),
        _ => Vec::new(),
    };
    let told = &mut editor.outside.told;
    told.retain(|told| {
        let goes_on = there.contains(told);
        if !goes_on {
            let _ = std::fs::remove_file(&told.0);
        }
        goes_on
    });
    for one in there {
        // With who may read it: it has the token.
        if !told.contains(&one) && std::fs::copy(&one.1, &one.0).is_ok() {
            told.push(one);
        }
    }
}

/// What the games of the project in `root` wrote.
fn written(root: &Path) -> Vec<PathBuf> {
    let players = std::fs::read_dir(root.join("target/ponko-editor"));
    let players = players.into_iter().flatten().flatten().map(|entry| entry.path());
    let players = players.filter(|p| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("player-"))
    });
    let files = players
        .filter_map(|player| std::fs::read_dir(player.join("run")).ok())
        .flatten()
        .flatten();
    files
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect()
}
