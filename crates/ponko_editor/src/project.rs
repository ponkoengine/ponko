//! The open project: a Cargo package that uses the engine, and the files in
//! its `assets` folder, watched from a thread of its own.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use eframe::egui;
use ponko::assets::{BUILT_IN_MESHES, BUILT_IN_TEXTURES};
use ponko_cli::new::{Engine, Options, generate};
use ponko_cli::templates::Kind;

use crate::icons;

/// What a file is, from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AssetKind {
    Level,
    Image,
    Model,
    Sound,
    Shader,
    Font,
    Text,
    Other,
}

impl AssetKind {
    pub fn icon(self) -> &'static str {
        match self {
            Self::Level => icons::MAP_TRIFOLD,
            Self::Image => icons::IMAGE,
            Self::Model => icons::CUBE,
            Self::Sound => icons::MUSIC_NOTES,
            Self::Shader => icons::SPARKLE,
            Self::Font => icons::TEXT_AA,
            Self::Text => icons::FILE_CODE,
            Self::Other => icons::FILE,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Level => "Level",
            Self::Image => "Image",
            Self::Model => "Model",
            Self::Sound => "Sound",
            Self::Shader => "Shader",
            Self::Font => "Font",
            Self::Text => "Text",
            Self::Other => "File",
        }
    }
}

/// The kind of asset `name`: by its ending, and built-in ones by their list.
pub fn kind_of(name: &str) -> AssetKind {
    if BUILT_IN_TEXTURES.contains(&name) {
        return AssetKind::Image;
    }
    if BUILT_IN_MESHES.contains(&name) {
        return AssetKind::Model;
    }
    let ending = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ending.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "ktx2" => AssetKind::Image,
        "glb" | "gltf" => AssetKind::Model,
        "wav" | "ogg" | "mp3" | "flac" => AssetKind::Sound,
        "wgsl" => AssetKind::Shader,
        "ttf" | "otf" => AssetKind::Font,
        "json" | "txt" | "md" | "toml" | "ron" | "csv" | "tmx" | "tsx" => AssetKind::Text,
        _ => AssetKind::Other,
    }
}

/// A file or folder of the assets folder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Asset {
    /// Its path in the assets folder, with `/`: what a level names it by.
    pub name: String,
    pub kind: AssetKind,
    pub folder: bool,
    size: u64,
    changed: Option<SystemTime>,
}

impl Asset {
    /// The last part of its name.
    pub fn file(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }

    /// The folder it is in; empty at the top.
    pub fn parent(&self) -> &str {
        self.name.rsplit_once('/').map_or("", |(parent, _)| parent)
    }
}

/// What changed in the assets folder.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Changes {
    /// Files that are new or have new contents.
    pub written: Vec<String>,
}

pub struct Project {
    pub root: PathBuf,
    /// The package's name.
    pub name: String,
    pub assets: Vec<Asset>,
    /// The size of the game's window, for the frame drawn in 2D levels.
    pub window: Option<[f32; 2]>,
    news: Receiver<Vec<Asset>>,
    /// The watcher stops when this is gone.
    _open: Arc<()>,
}

impl Project {
    /// Opens the Cargo package in folder `root`.
    ///
    /// # Errors
    /// Says why the folder is not a project.
    pub fn open(root: &Path, ctx: &egui::Context) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
        let manifest = std::fs::read_to_string(root.join("Cargo.toml")).map_err(|_| {
            format!(
                "{} is not a project: it has no Cargo.toml",
                root.file_name().unwrap_or(root.as_os_str()).display()
            )
        })?;
        let name = package_name(&manifest)
            .or_else(|| Some(root.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Project".into());
        let folder = root.join("assets");
        let assets = scan(&folder);
        let window = ["src/main.rs", "src/lib.rs"]
            .iter()
            .filter_map(|file| std::fs::read_to_string(root.join(file)).ok())
            .find_map(|source| window_size(&source));
        let open = Arc::new(());
        let news = watch(folder, assets.clone(), Arc::downgrade(&open), ctx.clone());
        Ok(Self {
            root,
            name,
            assets,
            window,
            news,
            _open: open,
        })
    }

    pub fn assets_folder(&self) -> PathBuf {
        self.root.join("assets")
    }

    /// The file of asset `name`.
    pub fn file(&self, name: &str) -> PathBuf {
        self.assets_folder().join(name)
    }

    /// Looks at the folder now, instead of when the watcher gets to it.
    pub fn rescan(&mut self) -> Changes {
        let assets = scan(&self.assets_folder());
        self.take(assets)
    }

    /// The watcher's news, if there are any.
    pub fn poll(&mut self) -> Option<Changes> {
        let latest = self.news.try_iter().last()?;
        Some(self.take(latest))
    }

    fn take(&mut self, assets: Vec<Asset>) -> Changes {
        let known: BTreeSet<&Asset> = self.assets.iter().collect();
        let new = assets.iter().filter(|a| !a.folder && !known.contains(a));
        let changes = Changes {
            written: new.map(|a| a.name.clone()).collect(),
        };
        self.assets = assets;
        changes
    }

    /// The names of all assets of `kind`, built-in ones first.
    pub fn of_kind(&self, kind: AssetKind) -> Vec<String> {
        let built_in: &[&str] = match kind {
            AssetKind::Image => &BUILT_IN_TEXTURES,
            AssetKind::Model => &BUILT_IN_MESHES,
            _ => &[],
        };
        let files = self.assets.iter().filter(|a| a.kind == kind && !a.folder);
        let built_in = built_in.iter().map(|name| (*name).to_string());
        built_in.chain(files.map(|a| a.name.clone())).collect()
    }

    /// `name` in folder `parent`, with a number if that is taken:
    /// `level.json`, `level-2.json`.
    pub fn free_name(&self, parent: &str, stem: &str, ending: &str) -> String {
        let base = if parent.is_empty() {
            stem.to_string()
        } else {
            format!("{parent}/{stem}")
        };
        (1..)
            .map(|n| match n {
                1 => format!("{base}{ending}"),
                n => format!("{base}-{n}{ending}"),
            })
            .find(|name| !self.file(name).exists())
            .unwrap_or(base)
    }
}

/// Everything in the assets folder, by name. Hidden files are left out.
fn scan(folder: &Path) -> Vec<Asset> {
    let mut out = Vec::new();
    let mut open = vec![(folder.to_path_buf(), String::new())];
    while let Some((path, prefix)) = open.pop() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            // Links are not followed: they could go in circles.
            let Ok(about) = entry.metadata() else { continue };
            if file.starts_with('.') || out.len() >= 50_000 {
                continue;
            }
            let name = format!("{prefix}{file}");
            if about.is_dir() {
                open.push((entry.path(), format!("{name}/")));
            }
            let mut kind = kind_of(&name);
            if kind == AssetKind::Text && name.ends_with(".json") && is_level(&entry.path()) {
                kind = AssetKind::Level;
            }
            out.push(Asset {
                name,
                kind,
                folder: about.is_dir(),
                size: if about.is_dir() { 0 } else { about.len() },
                changed: about.modified().ok().filter(|_| !about.is_dir()),
            });
        }
    }
    out.sort();
    out
}

/// Whether a JSON file is a level, from its first or last bytes.
fn is_level(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    let mut some = [0; 256];
    let start = file.read(&mut some).unwrap_or(0);
    bytes.extend_from_slice(&some[..start]);
    // The engine writes the format after the entities.
    if file.seek(SeekFrom::End(-256)).is_ok() {
        let end = file.read(&mut some).unwrap_or(0);
        bytes.push(b' ');
        bytes.extend_from_slice(&some[..end]);
    }
    let text: String = String::from_utf8_lossy(&bytes).split_whitespace().collect();
    text.contains(r#""format":"ponko-world""#)
}

/// Looks at `folder` every second or so and sends what is there whenever
/// that changed, until `open` is gone.
fn watch(folder: PathBuf, mut known: Vec<Asset>, open: Weak<()>, ctx: egui::Context) -> Receiver<Vec<Asset>> {
    let (send, news) = channel();
    let look = move || {
        while open.strong_count() > 0 {
            std::thread::sleep(Duration::from_millis(1200));
            let now = scan(&folder);
            if now != known {
                known.clone_from(&now);
                if send.send(now).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        }
    };
    // Without the thread the folder is still read when the project opens.
    let _ = std::thread::Builder::new().name("assets".into()).spawn(look);
    news
}

/// The `name` of a manifest's `[package]`.
fn package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "name"
        {
            let value = value.split('#').next().unwrap_or(value).trim();
            return Some(value.trim_matches('"').to_string());
        }
    }
    None
}

/// The size in `Game::new("...", 800, 600)`, also from the constants the
/// templates have it in.
fn window_size(source: &str) -> Option<[f32; 2]> {
    let call = &source[source.find("Game::new(")? + "Game::new(".len()..];
    let call = &call[..call.find(')')?];
    let mut parts = call.rsplit(',').map(str::trim).filter(|p| !p.is_empty());
    let (height, width) = (parts.next()?, parts.next()?);
    let number = |text: &str| text.replace('_', "").parse::<f32>().ok();
    if let (Some(w), Some(h)) = (number(width), number(height)) {
        return Some([w, h]);
    }
    let constant = width.split('.').next()?;
    let line = source.lines().find(|l| l.contains(&format!("const {constant}:")))?;
    let inside = &line[line.rfind('(')? + 1..line.rfind(')')?];
    let (w, h) = inside.split_once(',')?;
    Some([number(w.trim())?, number(h.trim())?])
}

/// The engine new projects use: the checkout this editor was built from,
/// if it is still there, else the released one.
pub fn engine() -> Engine {
    let checkout = std::env::var_os("PONKO_ENGINE").map_or_else(
        || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")),
        PathBuf::from,
    );
    match checkout.canonicalize() {
        Ok(path) if path.join("src/embed.rs").is_file() => Engine::Path(path),
        _ => Engine::Released,
    }
}

/// Makes a new project called `name` in `parent` and returns its folder.
///
/// # Errors
/// If the name is no good or the folder is taken.
pub fn create(parent: &Path, name: &str, kind: Kind) -> Result<PathBuf, String> {
    let options = Options {
        target: PathBuf::from(name),
        kind,
        engine: engine(),
    };
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    generate(&options, parent)?;
    Ok(parent.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_size_is_read_from_the_source() {
        assert_eq!(window_size(r#"Game::new("A, b", 1280, 720)"#), Some([1280.0, 720.0]));
        let template = "pub const ARENA: Vec2 = Vec2::new(800.0, 600.0);\nGame::new(TITLE, ARENA.x as u32, ARENA.y as u32)";
        assert_eq!(window_size(template), Some([800.0, 600.0]));
        assert_eq!(window_size("fn main() {}"), None);
    }

    #[test]
    fn the_package_is_named_by_its_own_section() {
        let manifest = "[workspace]\nname = \"no\"\n[package]\nname = \"reef\" # yes\n[lib]\nname = \"other\"\n";
        assert_eq!(package_name(manifest).as_deref(), Some("reef"));
    }

    #[test]
    fn kinds_come_from_the_ending() {
        assert_eq!(kind_of("a/b.PNG"), AssetKind::Image);
        assert_eq!(kind_of("shape:cube"), AssetKind::Model);
        assert_eq!(kind_of("notes"), AssetKind::Other);
    }
}
