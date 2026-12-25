//! What can be done with the project's files: renaming, copying, deleting,
//! opening in another program. The Files panel and others call these.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value, json};

use crate::editor::{Editor, Request};
use crate::index::COOK;
use crate::log::Level as Weight;
use crate::panels::files::parent;
use crate::problems::Place;
use crate::project::{AssetKind, Project, kind_of};
use crate::rearrange;
use crate::settings::{write_bytes, write_file};
use crate::{asset_settings, code};

/// Files that run when they are opened. One that came with a project of
/// somebody else must not do that because of a double click.
const PROGRAMS: [&str; 27] = [
    "app", "appimage", "bat", "bash", "cmd", "com", "command", "cpl", "desktop", "exe", "hta", "jar", "js", "jse",
    "lnk", "msi", "pif", "ps1", "py", "reg", "scr", "sh", "terminal", "vbe", "vbs", "workflow", "zsh",
];

/// Opens file `path`, given from the project's folder on, in the system's
/// program for it. A program is only shown in its folder.
pub fn open_outside(editor: &mut Editor, path: &str) {
    let Some(file) = editor.project.as_ref().map(|p| p.root.join(path)) else {
        return;
    };
    let title = path.rsplit('/').next().unwrap_or(path);
    let ending = title.rsplit_once('.').map_or("", |(_, ending)| ending);
    if PROGRAMS.iter().any(|p| ending.eq_ignore_ascii_case(p)) || is_program(&file) {
        editor.toast(Weight::Info, format!("{title} is a program: here is its folder"));
        editor.request(Request::Reveal(file));
        return;
    }
    if !editor.opens_programs {
        return;
    }
    if kind_of(path) == AssetKind::Code {
        return editor.open_code(&Place {
            file,
            line: 1,
            column: 1,
        });
    }
    if let Err(error) = code::open_with_system(&file) {
        editor.toast(Weight::Error, error);
    }
}

#[cfg(unix)]
fn is_program(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    // Other systems' disks mark every file: those with a known kind are
    // what they say they are.
    let runs = file
        .metadata()
        .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0);
    runs && kind_of(&file.to_string_lossy()) == AssetKind::Other
}

#[cfg(not(unix))]
fn is_program(_: &Path) -> bool {
    false
}

/// `names` with what is in the folders of them.
pub fn with_contents(project: &Project, names: &[String]) -> Vec<String> {
    let mut all: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    for name in names {
        if project.asset(name).is_some_and(|a| a.folder) {
            let begin = format!("{name}/");
            let from = project.assets.partition_point(|a| a.name < begin);
            let inside = project.assets[from..].iter().take_while(|a| a.name.starts_with(&begin));
            all.extend(inside.map(|a| a.name.as_str()));
        }
    }
    all.into_iter().map(str::to_string).collect()
}

/// Where `names` are used, themselves left out: "used in 3 levels, 1
/// prefab". `None` if nowhere.
pub fn used_in_words(project: &Project, names: &[String]) -> Option<String> {
    let all: BTreeSet<String> = with_contents(project, names).into_iter().collect();
    let mut places: BTreeSet<&str> = BTreeSet::new();
    for name in &all {
        places.extend(project.index.uses(name).iter().map(|u| u.file.as_str()));
    }
    let mut kinds: BTreeMap<AssetKind, usize> = BTreeMap::new();
    for place in places {
        let kind = match place.strip_prefix("assets/") {
            Some(COOK) => continue,
            Some(asset) if all.contains(asset) => continue,
            Some(asset) => project.kind(asset),
            None => AssetKind::Code,
        };
        *kinds.entry(kind).or_default() += 1;
    }
    if kinds.is_empty() {
        return None;
    }
    let parts = kinds.iter().map(|(kind, count)| {
        let one = match kind {
            AssetKind::Code => "code file".to_string(),
            AssetKind::Other => "other file".to_string(),
            kind => kind.name().to_lowercase(),
        };
        format!("{count} {one}{}", if *count == 1 { "" } else { "s" })
    });
    Some(format!("used in {}", parts.collect::<Vec<_>>().join(", ")))
}

fn title(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// The stem and the ending of a file's name: `crab` and `.png`.
pub fn split(title: &str) -> (&str, &str) {
    match title.rfind('.') {
        Some(at) if at > 0 => title.split_at(at),
        _ => (title, ""),
    }
}

/// Whether a file can be called `title` on every system.
///
/// # Errors
/// Says why not.
pub fn check_title(title: &str) -> Result<(), String> {
    const TAKEN: [&str; 4] = ["con", "prn", "aux", "nul"];
    let stem = split(title).0.to_lowercase();
    let port = |stem: &str| {
        let number = stem.strip_prefix("com").or_else(|| stem.strip_prefix("lpt"));
        number.is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
    };
    if title.is_empty() {
        Err("A file needs a name.".into())
    } else if title.starts_with('.') {
        Err("A name that begins with a dot hides the file.".into())
    } else if let Some(c) = title.chars().find(|c| c.is_control() || "/\\:*?\"<>|".contains(*c)) {
        Err(format!("A name can't have {c:?} in it."))
    } else if title.ends_with(['.', ' ']) {
        Err("A name can't end with a dot or a space.".into())
    } else if let Err(why) = check_web(title) {
        Err(why)
    } else if TAKEN.contains(&stem.as_str()) || port(&stem) {
        Err(format!("Windows keeps the name {stem} for itself."))
    } else {
        Ok(())
    }
}

/// Whether the web can load a file called `title`: an address ends at `#`,
/// and `%` begins a number there.
///
/// # Errors
/// Says why not.
pub fn check_web(title: &str) -> Result<(), String> {
    match title.chars().find(|c| "#%".contains(*c)) {
        Some(c) => Err(format!(
            "A name can't have {c:?} in it: the web doesn't find such a file."
        )),
        None => Ok(()),
    }
}

/// Gives the file or folder `from` the name `to` in its folder, asking
/// first if something names it.
///
/// # Errors
/// Says why it keeps its name.
pub fn rename(editor: &mut Editor, from: &str, to: &str) -> Result<(), String> {
    let Some(project) = &editor.project else {
        return Ok(());
    };
    let to = to.trim();
    let folder = project.asset(from).is_some_and(|a| a.folder);
    // The ending says what a file is: leaving it out isn't meant.
    let (_, ending) = split(title(from));
    let to = if !folder && !to.is_empty() && split(to).1.is_empty() {
        format!("{to}{ending}")
    } else {
        to.to_string()
    };
    if to == title(from) {
        return Ok(());
    }
    check_title(&to)?;
    let target = match parent(from) {
        "" => to,
        parent => format!("{parent}/{to}"),
    };
    rearrange::rename(editor, from, &target);
    Ok(())
}

/// Copies files and folders, each beside itself; the names of the copies.
/// The copy of a level has its own tilemaps, so that painting in one leaves
/// the other as it is.
pub fn duplicate(editor: &mut Editor, names: &[String]) -> Vec<String> {
    let Some(project) = &mut editor.project else {
        return Vec::new();
    };
    let (mut copies, mut pairs) = (Vec::new(), Vec::new());
    let mut failed = None;
    for name in names {
        let folder = project.asset(name).is_some_and(|a| a.folder);
        let (stem, ending) = if folder { (title(name), "") } else { split(title(name)) };
        let copy = project.free_name(parent(name), without_number(stem), ending);
        let level = project.asset(name).is_some_and(|a| a.kind == AssetKind::Level);
        let done = copy_all(&project.file(name), &project.file(&copy))
            .and_then(|()| if level { own_maps(project, &copy) } else { Ok(()) });
        match done {
            Ok(()) => {
                if !folder {
                    pairs.push((name.clone(), copy.clone()));
                }
                copies.push(copy);
            }
            Err(error) => failed = Some(format!("Can't copy {}: {error}", title(name))),
        }
    }
    project.rescan();
    asset_settings::copy(editor, &pairs);
    if let Some(text) = failed {
        editor.toast(Weight::Error, text);
    }
    copies
}

/// `crab-2` is called as `crab` is: its copy becomes `crab-3`, not `crab-2-2`.
fn without_number(stem: &str) -> &str {
    stem.rsplit_once('-')
        .filter(|(base, n)| !base.is_empty() && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .map_or(stem, |(base, _)| base)
}

/// Gives the level `copy` copies of the tilemaps it names, called as it is.
fn own_maps(project: &Project, copy: &str) -> std::io::Result<()> {
    let file = project.file(copy);
    let mut text = std::fs::read_to_string(&file)?;
    let level: Value = serde_json::from_str(&text).unwrap_or_default();
    let entities = level["entities"].as_array().into_iter().flatten();
    let mut maps: Vec<&str> = entities
        .filter_map(|e| e["components"]["TileMapFile"]["path"].as_str())
        .filter(|map| project.asset(map).is_some_and(|a| a.kind == AssetKind::Tilemap))
        .collect();
    maps.sort_unstable();
    maps.dedup();
    for map in &maps {
        let own = project.free_name(parent(map), without_number(split(title(copy)).0), split(map).1);
        copy_file(&project.file(map), &project.file(&own))?;
        text = text.replace(&json!(map).to_string(), &json!(own).to_string());
    }
    if maps.is_empty() {
        return Ok(());
    }
    write_file(&file, &text)
}

pub fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return copy_file(from, to);
    }
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        copy_all(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

/// Copies a file through a hidden one, so that nobody sees half of it.
pub fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut hidden = std::ffi::OsString::from(".");
    hidden.push(to.file_name().unwrap_or_default());
    hidden.push(".copy.tmp");
    let hidden = to.with_file_name(hidden);
    let done = std::fs::copy(from, &hidden).and_then(|_| std::fs::rename(&hidden, to));
    done.inspect_err(|_| {
        let _ = std::fs::remove_file(&hidden);
    })
}

/// The line of code that uses asset `name`.
pub fn as_code(name: &str, kind: AssetKind, solid: bool) -> String {
    let at = if solid { "Vec3::ZERO" } else { "Vec2::ZERO" };
    match kind {
        AssetKind::Image => format!("ctx.gfx.load_texture({name:?})"),
        AssetKind::Model => format!("ctx.gfx.load_mesh({name:?})"),
        AssetKind::Sound => format!("ctx.audio.load_sound({name:?})"),
        AssetKind::Font => format!("ctx.gfx.load_font({name:?})"),
        AssetKind::Table => format!("ctx.assets.load_table::<Item>(&mut ctx.world, {name:?})"),
        AssetKind::Prefab => format!("ctx.spawn_prefab({name:?}, {at})?"),
        AssetKind::Effect => format!("ctx.play_effect({name:?}, {at})"),
        AssetKind::Level => format!("ctx.load_scene({name:?})?"),
        AssetKind::Graph => format!("character.with_graph({name:?})"),
        AssetKind::Tilemap => format!("ctx.spawn_level({name:?}, Vec2::ZERO)?"),
        AssetKind::Timeline => format!("ctx.world.play_timeline(entity, {name:?})"),
        _ => format!("{name:?}"),
    }
}

/// A few things to begin with, all free to use, change and sell.
const STARTER: [(&str, &[u8]); 8] = [
    ("player.png", include_bytes!("../../../assets/coin_dash/player.png")),
    ("coin.png", include_bytes!("../../../assets/coin_dash/coin.png")),
    ("house.glb", include_bytes!("../../../assets/models/house.glb")),
    (
        "pickup.ogg",
        include_bytes!("../../../assets/coin_dash/sounds/pickup.ogg"),
    ),
    ("win.ogg", include_bytes!("../../../assets/coin_dash/sounds/win.ogg")),
    ("lose.ogg", include_bytes!("../../../assets/coin_dash/sounds/lose.ogg")),
    ("CC0-1.0.txt", include_bytes!("../../../assets/CC0-1.0.txt")),
    ("CREDITS.txt", CREDITS.as_bytes()),
];

const CREDITS: &str = "\
player.png and coin.png are from Tiny Dungeon and Tiny Town, the sounds from
RPG Audio and Music Jingles, all by Kenney (https://kenney.nl), under Creative
Commons CC0 1.0 (CC0-1.0.txt): free to use, change and share, without having to
name anybody.

house.glb comes with the Ponko engine, under its license (MIT or Apache-2.0).
";

/// Puts a small set of things into folder `starter` and shows it.
pub fn add_starter(editor: &mut Editor) {
    let Some(project) = &mut editor.project else { return };
    let folder = project.free_name("", "starter", "");
    let written = STARTER
        .iter()
        .try_for_each(|(name, bytes)| write_bytes(&project.file(&folder).join(name), bytes));
    project.rescan();
    match written {
        Ok(()) => editor.show_in_files = Some(format!("{folder}/{}", STARTER[0].0)),
        Err(error) => editor.toast(Weight::Error, format!("Can't write the files: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    fn editor(name: &str) -> Editor {
        let root = crate::settings::folder().unwrap().join(name);
        let _ = std::fs::remove_dir_all(&root);
        write_bytes(&root.join("Cargo.toml"), b"[package]\nname = \"reef\"\n").unwrap();
        for file in ["crab.png", "crab-2.png", "sea/fish.png"] {
            write_bytes(&root.join("assets").join(file), file.as_bytes()).unwrap();
        }
        let mut editor = Editor::new(&eframe::egui::Context::default(), None, Settings::default());
        editor.builds_ahead = false;
        editor.open_project(&root);
        editor
    }

    #[test]
    fn a_new_name_keeps_the_ending_and_takes_no_other_file() {
        let mut editor = editor("file_names");
        for (from, to) in [
            ("sea/fish.png", "shark"),
            ("sea", "ocean"),
            ("crab.png", "Crab"),
            ("Crab.png", "Crab.png"),
        ] {
            assert_eq!(rename(&mut editor, from, to), Ok(()));
        }
        for bad in ["a/b", "", ".crab", "con.png", "what?", "crab.", "50%.png"] {
            assert!(rename(&mut editor, "Crab.png", bad).is_err(), "{bad}");
        }
        assert!(editor.files.asking.is_none());
        rename(&mut editor, "Crab.png", "crab-2.png").unwrap();
        assert!(editor.files.asking.is_some(), "that one is taken");
        let project = editor.project.as_ref().unwrap();
        assert!(project.asset("ocean/shark.png").is_some() && project.asset("Crab.png").is_some());
    }

    #[test]
    fn a_copy_gets_the_next_number_and_a_folder_all_that_is_in_it() {
        let mut editor = editor("file_copies");
        let names = ["crab-2.png".to_string(), "sea".to_string()];
        assert_eq!(duplicate(&mut editor, &names), ["crab-3.png", "sea-2"]);
        let project = editor.project.as_ref().unwrap();
        assert_eq!(std::fs::read(project.file("sea-2/fish.png")).unwrap(), b"sea/fish.png");
    }

    #[test]
    fn the_copy_of_a_level_is_painted_on_its_own() {
        let mut editor = editor("level_copies");
        let project = editor.project.as_mut().unwrap();
        let level = r#"{ "format": "ponko-world", "version": 1, "entities": [
  { "entity": 0, "components": { "TileMapFile": { "path": "maps/pond.tmj" } } } ] }"#;
        write_bytes(&project.file("levels/pond.json"), level.as_bytes()).unwrap();
        write_bytes(&project.file("maps/pond.tmj"), b"{ \"layers\": [] }").unwrap();
        project.rescan();
        assert_eq!(
            duplicate(&mut editor, &["levels/pond.json".into()]),
            ["levels/pond-2.json"]
        );
        let project = editor.project.as_ref().unwrap();
        let copy = std::fs::read_to_string(project.file("levels/pond-2.json")).unwrap();
        assert_eq!(copy, level.replace("maps/pond.tmj", "maps/pond-2.tmj"));
        assert_eq!(
            std::fs::read(project.file("maps/pond-2.tmj")).unwrap(),
            b"{ \"layers\": [] }"
        );
        assert_eq!(
            std::fs::read_to_string(project.file("levels/pond.json")).unwrap(),
            level
        );
    }
}
