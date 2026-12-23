//! What can be done with the project's files: renaming, copying, deleting,
//! opening in another program. The Files panel and others call these.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::code;
use crate::editor::{Editor, Request};
use crate::index::COOK;
use crate::log::Level as Weight;
use crate::panels::files::parent;
use crate::problems::Place;
use crate::project::{AssetKind, Project, kind_of};
use crate::settings::write_bytes;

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
fn with_contents(project: &Project, names: &[String]) -> Vec<String> {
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

/// Moves assets to the trash, and closes the levels among them that have
/// nothing unsaved.
pub fn delete(editor: &mut Editor, names: &[String]) {
    let Some(project) = &mut editor.project else { return };
    // What is in a folder goes with it.
    let inside = |name: &str| {
        names
            .iter()
            .any(|n| name.strip_prefix(n.as_str()).is_some_and(|r| r.starts_with('/')))
    };
    let top: Vec<&String> = names.iter().filter(|n| !inside(n)).collect();
    let files: Vec<_> = top.iter().map(|n| project.file(n)).collect();
    let all = with_contents(project, names);
    let done = crate::trash::put(&files);
    project.rescan();
    let gone = |name: &String| !project.file(name).exists();
    let closed: Vec<String> = all.into_iter().filter(gone).collect();
    for name in &closed {
        if editor.level_named(name).is_some_and(|l| !l.doc.is_dirty()) {
            editor.close_level(name);
        }
    }
    let files = &mut editor.workspace.files;
    files.recent.retain(|n| !closed.contains(n));
    files.favourites.retain(|n| !closed.contains(n));
    match done {
        Ok(()) => {
            let what = match top.as_slice() {
                [one] => title(one).to_string(),
                many => format!("{} files", many.len()),
            };
            editor.toast(Weight::Info, format!("{what} moved to the trash"));
        }
        Err(error) => editor.toast(Weight::Error, format!("Not deleted: {error}")),
    }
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
    } else if TAKEN.contains(&stem.as_str()) || port(&stem) {
        Err(format!("Windows keeps the name {stem} for itself."))
    } else {
        Ok(())
    }
}

/// Gives the file or folder `from` the name `to` in its folder; what it is
/// called then, or `None` if that is what it was called before.
///
/// # Errors
/// Says why it keeps its name.
pub fn rename(editor: &mut Editor, from: &str, to: &str) -> Result<Option<String>, String> {
    let Some(project) = &mut editor.project else {
        return Ok(None);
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
        return Ok(None);
    }
    check_title(&to)?;
    let target = match parent(from) {
        "" => to.clone(),
        parent => format!("{parent}/{to}"),
    };
    // On some systems `Crab.png` and `crab.png` are the same file.
    let same = target.to_lowercase() == from.to_lowercase();
    if !same && project.file(&target).exists() {
        return Err(format!("There is a {to} already."));
    }
    std::fs::rename(project.file(from), project.file(&target)).map_err(|e| format!("Not renamed: {e}"))?;
    project.rescan();
    // What is open goes on under its new name.
    editor.workspace.files.renamed(from, &target);
    editor.renamed(from, &target);
    Ok(Some(target))
}

/// Copies files and folders, each beside itself; the names of the copies.
pub fn duplicate(editor: &mut Editor, names: &[String]) -> Vec<String> {
    let Some(project) = &mut editor.project else {
        return Vec::new();
    };
    let mut copies = Vec::new();
    let mut failed = None;
    for name in names {
        let folder = project.asset(name).is_some_and(|a| a.folder);
        let (stem, ending) = if folder { (title(name), "") } else { split(title(name)) };
        // `crab-2` becomes `crab-3`, not `crab-2-2`.
        let base = stem
            .rsplit_once('-')
            .filter(|(base, n)| !base.is_empty() && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        let copy = project.free_name(parent(name), base.map_or(stem, |(base, _)| base), ending);
        match copy_all(&project.file(name), &project.file(&copy)) {
            Ok(()) => copies.push(copy),
            Err(error) => failed = Some(format!("Can't copy {}: {error}", title(name))),
        }
    }
    project.rescan();
    if let Some(text) = failed {
        editor.toast(Weight::Error, text);
    }
    copies
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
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
        AssetKind::Prefab => format!("ctx.spawn_prefab({name:?}, {at})?"),
        AssetKind::Level => format!("ctx.load_scene({name:?})?"),
        AssetKind::Tilemap => format!("ctx.spawn_level({name:?}, Vec2::ZERO)?"),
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
        assert_eq!(
            rename(&mut editor, "sea/fish.png", "shark"),
            Ok(Some("sea/shark.png".into()))
        );
        assert_eq!(rename(&mut editor, "sea", "ocean"), Ok(Some("ocean".into())));
        assert_eq!(rename(&mut editor, "crab.png", "Crab"), Ok(Some("Crab.png".into())));
        assert_eq!(rename(&mut editor, "Crab.png", "Crab.png"), Ok(None));
        for bad in ["crab-2.png", "a/b", "", ".crab", "con.png", "what?", "crab."] {
            assert!(rename(&mut editor, "Crab.png", bad).is_err(), "{bad}");
        }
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
}
