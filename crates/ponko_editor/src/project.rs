//! The open project: a Cargo package that uses the engine, and the files in
//! its `assets` folder, watched from a thread of its own.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui;
use ponko::assets::{BUILT_IN_MESHES, BUILT_IN_TEXTURES};
use ponko::project::ProjectFile;
use ponko_cli::new::{Engine, Options, generate};
use ponko_cli::templates::Kind;

use crate::index::{self, Index};
use crate::{icons, manifest, pieces};

/// What a file is, from its name, and of JSON files from their format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AssetKind {
    Level,
    Prefab,
    /// A prefab of nothing but particles.
    Effect,
    Material,
    /// The light and sky that levels share.
    Look,
    /// The project file: the settings of the whole game.
    Project,
    /// The actions of the game and their keys.
    Controls,
    Terrain,
    /// Where the trees, rocks or grass of a level are, and by which rules.
    Scatter,
    Tilemap,
    /// A menu or a HUD.
    Menu,
    /// The colours and styles of menus.
    Theme,
    /// Which clip of a character plays when.
    Graph,
    /// An animation or a cutscene.
    Timeline,
    /// A 2D character of bones, with its clips and its graph.
    Skeleton,
    Image,
    Model,
    Sound,
    Shader,
    Font,
    /// Rows of data from a spreadsheet.
    Table,
    Text,
    Code,
    Other,
}

impl AssetKind {
    pub const ALL: [Self; 24] = [
        Self::Level,
        Self::Prefab,
        Self::Effect,
        Self::Material,
        Self::Look,
        Self::Project,
        Self::Controls,
        Self::Terrain,
        Self::Scatter,
        Self::Tilemap,
        Self::Menu,
        Self::Theme,
        Self::Graph,
        Self::Timeline,
        Self::Skeleton,
        Self::Image,
        Self::Model,
        Self::Sound,
        Self::Shader,
        Self::Font,
        Self::Table,
        Self::Text,
        Self::Code,
        Self::Other,
    ];

    pub fn icon(self) -> &'static str {
        match self {
            Self::Level => icons::MAP_TRIFOLD,
            Self::Prefab => icons::PACKAGE,
            Self::Effect => icons::FIRE,
            Self::Material => icons::PALETTE,
            Self::Look => icons::SUN,
            Self::Project => icons::GEAR,
            Self::Controls => icons::KEYBOARD,
            Self::Terrain => icons::MOUNTAINS,
            Self::Scatter => icons::TREE,
            Self::Tilemap => icons::GRID_NINE,
            Self::Menu => icons::LAYOUT,
            Self::Theme => icons::PAINT_BRUSH,
            Self::Graph => icons::GRAPH,
            Self::Timeline => icons::FILM_STRIP,
            Self::Skeleton => icons::PERSON,
            Self::Image => icons::IMAGE,
            Self::Model => icons::CUBE,
            Self::Sound => icons::MUSIC_NOTES,
            Self::Shader => icons::SPARKLE,
            Self::Font => icons::TEXT_AA,
            Self::Table => icons::TABLE,
            Self::Text => icons::FILE_TEXT,
            Self::Code => icons::FILE_CODE,
            Self::Other => icons::FILE,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Level => "Level",
            Self::Prefab => "Prefab",
            Self::Effect => "Effect",
            Self::Material => "Material",
            Self::Look => "Look",
            Self::Project => "Project Settings",
            Self::Controls => "Controls",
            Self::Terrain => "Terrain",
            Self::Scatter => "Scatter",
            Self::Tilemap => "Tilemap",
            Self::Menu => "Menu",
            Self::Theme => "Menu Theme",
            Self::Graph => "Animation Graph",
            Self::Timeline => "Animation",
            Self::Skeleton => "Skeleton",
            Self::Image => "Image",
            Self::Model => "Model",
            Self::Sound => "Sound",
            Self::Shader => "Shader",
            Self::Font => "Font",
            Self::Table => "Table",
            Self::Text => "Text",
            Self::Code => "Code",
            Self::Other => "File",
        }
    }

    /// Whether it can be spawned into a level.
    pub fn is_prefab(self) -> bool {
        matches!(self, Self::Prefab | Self::Effect)
    }

    /// Whether there are entities in it.
    pub fn has_entities(self) -> bool {
        self == Self::Level || self.is_prefab()
    }

    /// The one a JSON file with this `format` is.
    fn of_format(format: &str) -> Option<Self> {
        Some(match format {
            "ponko-world" => Self::Level,
            "ponko-prefab" => Self::Prefab,
            "ponko-material" => Self::Material,
            "ponko-look" => Self::Look,
            "ponko-project" => Self::Project,
            "ponko-terrain" => Self::Terrain,
            "ponko-scatter" => Self::Scatter,
            ACTIONS => Self::Controls,
            "ponko-ui" => Self::Menu,
            "ponko-ui-theme" => Self::Theme,
            crate::graphs::FORMAT => Self::Graph,
            crate::timelines::file::FORMAT => Self::Timeline,
            "ponko-skeleton2d" => Self::Skeleton,
            _ => return None,
        })
    }
}

/// The kind of asset `name`: by its ending, and built-in ones by their list.
pub fn kind_of(name: &str) -> AssetKind {
    let name = pieces::file(name);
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
        "tmx" | "tmj" | "tsx" | "tsj" | "ldtk" => AssetKind::Tilemap,
        "json" | "txt" | "md" | "toml" | "ron" | "yaml" | "yml" | "xml" => AssetKind::Text,
        "csv" | "tsv" => AssetKind::Table,
        "rs" => AssetKind::Code,
        _ => AssetKind::Other,
    }
}

/// The project file, in the assets folder.
pub const PROJECT: &str = "project.json";

/// A file or folder of the assets folder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Asset {
    /// Its path in the assets folder, with `/`: what a level names it by.
    pub name: String,
    pub kind: AssetKind,
    pub folder: bool,
    pub size: u64,
    pub changed: Option<SystemTime>,
}

impl Asset {
    pub fn new(name: String, kind: AssetKind, about: &std::fs::Metadata) -> Self {
        let folder = about.is_dir();
        Self {
            name,
            kind,
            folder,
            size: if folder { 0 } else { about.len() },
            changed: about.modified().ok().filter(|_| !folder),
        }
    }

    /// Its name without the folders.
    pub fn title(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }
}

/// What changed in the assets folder.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Changes {
    /// Files that are new or have new contents.
    pub written: Vec<String>,
    /// Files that are gone.
    pub gone: Vec<String>,
}

/// What the watching thread found.
enum News {
    Assets(Vec<Asset>),
    Index(Arc<Index>),
}

pub struct Project {
    pub root: PathBuf,
    /// The package's name.
    pub name: String,
    /// Sorted by name.
    pub assets: Vec<Asset>,
    /// What is in the files; a moment behind [`assets`](Self::assets).
    pub index: Arc<Index>,
    /// Counts the changes of the two above, for who keeps a list of them.
    pub revision: u64,
    /// Whether the game uses the engine's 3D, for the view of new levels.
    pub solid: bool,
    /// The sizes of the game's window, and what its code says of them.
    pub sizes: Sizes,
    pub in_code: Sizes,
    /// The features of the engine it is built with, if its manifest says.
    pub engine_features: Option<BTreeSet<String>>,
    news: Receiver<News>,
    /// Wakes the watching thread.
    wake: Sender<()>,
    /// Changes found by [`rescan`](Self::rescan), for the next poll.
    found: Option<Changes>,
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
        let assets = scan(&folder, &[]);
        let sources: Vec<String> = ["src/main.rs", "src/lib.rs"]
            .iter()
            .filter_map(|file| std::fs::read_to_string(root.join(file)).ok())
            .collect();
        let in_code = Sizes {
            window: sources.iter().find_map(|source| size_in(source, "Game::new(")),
            art: sources.iter().find_map(|source| size_in(source, ".pixel_art(")),
        };
        let sizes = project_file(&folder).map_or(in_code, |(file, _)| in_code.with(&file));
        let open = Arc::new(());
        let (wake, woken) = channel();
        let news = watch(root.clone(), assets.clone(), Arc::downgrade(&open), woken, ctx.clone());
        Ok(Self {
            root,
            name,
            assets,
            index: Arc::default(),
            revision: 0,
            solid: manifest
                .lines()
                .any(|l| l.trim_start().starts_with("ponko") && l.contains("\"3d\"")),
            sizes,
            in_code,
            engine_features: manifest::engine_features(&manifest),
            news,
            wake,
            found: None,
            _open: open,
        })
    }

    /// Reads `Cargo.toml` again, after a change to it.
    pub fn read_manifest(&mut self) {
        if let Ok(manifest) = std::fs::read_to_string(self.root.join("Cargo.toml")) {
            self.engine_features = manifest::engine_features(&manifest);
        }
    }

    pub fn assets_folder(&self) -> PathBuf {
        self.root.join("assets")
    }

    /// The file of asset `name`.
    pub fn file(&self, name: &str) -> PathBuf {
        self.assets_folder().join(name)
    }

    /// The asset called `name`.
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        let name = pieces::file(name);
        let at = self.assets.binary_search_by(|a| a.name.as_str().cmp(name)).ok()?;
        Some(&self.assets[at])
    }

    /// The kind of asset `name`, by its contents if it is there.
    pub fn kind(&self, name: &str) -> AssetKind {
        self.asset(name).map_or_else(|| kind_of(name), |a| a.kind)
    }

    /// Whether level or prefab `name` is one in 3D.
    pub fn is_solid(&self, name: &str) -> bool {
        self.index.facts(name).is_some_and(|facts| facts.solid)
    }

    /// Looks at the folder now, instead of when the watcher gets to it.
    pub fn rescan(&mut self) {
        let assets = scan(&self.assets_folder(), &self.assets);
        let changes = self.take(assets);
        let found = self.found.get_or_insert_default();
        found.written.extend(changes.written);
        found.gone.extend(changes.gone);
        let _ = self.wake.send(());
    }

    /// What changed since the last call, if anything.
    pub fn poll(&mut self) -> Option<Changes> {
        let mut all = self.found.take();
        while let Ok(news) = self.news.try_recv() {
            match news {
                News::Assets(assets) => {
                    let changes = self.take(assets);
                    let all = all.get_or_insert_default();
                    all.written.extend(changes.written);
                    all.gone.extend(changes.gone);
                }
                News::Index(index) => {
                    self.index = index;
                    self.revision += 1;
                    all.get_or_insert_default();
                }
            }
        }
        all
    }

    fn take(&mut self, assets: Vec<Asset>) -> Changes {
        let known: HashMap<&str, &Asset> = self.assets.iter().map(|a| (a.name.as_str(), a)).collect();
        let files = || assets.iter().filter(|a| !a.folder);
        let new = files().filter(|a| known.get(a.name.as_str()) != Some(a));
        let written = new.map(|a| a.name.clone()).collect();
        let now: BTreeSet<&str> = files().map(|a| a.name.as_str()).collect();
        let gone = self
            .assets
            .iter()
            .filter(|a| !a.folder && !now.contains(a.name.as_str()));
        let gone = gone.map(|a| a.name.clone()).collect();
        self.assets = assets;
        self.revision += 1;
        Changes { written, gone }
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

    /// The level to show when the project is opened for the first time.
    pub fn first_level(&self) -> Option<String> {
        let file = project_file(&self.assets_folder()).map(|(file, _)| file);
        first_of(&self.of_kind(AssetKind::Level), file.unwrap_or_default())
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
/// Files that are as in `known` aren't read again.
pub fn scan(folder: &Path, known: &[Asset]) -> Vec<Asset> {
    let known: HashMap<&str, &Asset> = known.iter().map(|a| (a.name.as_str(), a)).collect();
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
            let mut asset = Asset::new(name, AssetKind::Other, &about);
            asset.kind = kind_of(&asset.name);
            if asset.kind == AssetKind::Text && !asset.folder && asset.name.ends_with(".json") {
                let same = known.get(asset.name.as_str());
                let same = same.filter(|k| k.size == asset.size && k.changed == asset.changed);
                asset.kind = same.map_or_else(|| kind_of_json(&entry.path()), |k| k.kind);
            }
            out.push(asset);
        }
    }
    out.sort();
    out
}

/// What a JSON file is, by its format.
fn kind_of_json(path: &Path) -> AssetKind {
    let file = std::fs::File::open(path).ok();
    let format = file.and_then(|file| format_of(std::io::BufReader::new(file)));
    let kind = format.and_then(|format| AssetKind::of_format(&format));
    // Told apart by all that is in it; a prefab is never large.
    let is_effect = || std::fs::read_to_string(path).is_ok_and(|text| crate::effects::is_effect_file(&text));
    match kind {
        Some(AssetKind::Prefab) if is_effect() => AssetKind::Effect,
        kind => kind.unwrap_or(AssetKind::Text),
    }
}

/// The heights in a terrain file.
pub fn read_ground(file: &Path) -> Option<ponko::terrain::Heightfield> {
    let about: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    let number = |key: &str| about[key].as_f64().map(|v| v as f32);
    let (size, low, high) = (number("size")?, number("low").unwrap_or(0.0), number("high")?);
    let image = image::ImageReader::open(file.parent()?.join(about["heights"].as_str()?)).ok()?;
    let image = image.with_guessed_format().ok()?.decode().ok()?.into_luma16();
    if image.width() != image.height() || image.width() < 2 || !(size.is_finite() && size > 0.0) {
        return None;
    }
    let heights = image.pixels().map(|p| low + (high - low) * f32::from(p.0[0]) / 65535.0);
    Some(ponko::terrain::Heightfield::new(&heights.collect::<Vec<_>>(), size))
}

/// What a file of actions counts as: it has no format, but `bindings`.
const ACTIONS: &str = "bindings";

/// The text called `format` at the top of a JSON file, wherever it stands
/// there, or [`ACTIONS`]. Reads no further than that, and keeps nothing else of the file.
fn format_of(file: impl std::io::BufRead) -> Option<String> {
    let mut depth = 0;
    // The text being read, and whether a backslash was before this byte.
    let mut text: Option<(Vec<u8>, bool)> = None;
    let mut last = Vec::new();
    let mut is_format = false;
    let mut binds = false;
    for byte in file.bytes() {
        let byte = byte.ok()?;
        if let Some((read, escaped)) = &mut text {
            match byte {
                b'"' if !*escaped => {
                    let (read, _) = text.take()?;
                    if depth == 1 && is_format {
                        return String::from_utf8(read).ok();
                    }
                    last = read;
                }
                _ => {
                    *escaped = byte == b'\\' && !*escaped;
                    // Enough to tell the names that count apart.
                    if depth == 1 && read.len() < 64 {
                        read.push(byte);
                    }
                }
            }
            continue;
        }
        match byte {
            b'"' => text = Some((Vec::new(), false)),
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            b':' if depth == 1 => {
                is_format = last == b"format";
                binds |= last == ACTIONS.as_bytes();
            }
            b',' if depth == 1 => is_format = false,
            _ => {}
        }
    }
    binds.then(|| ACTIONS.to_string())
}

/// Looks at the project in `root` about every second and sends what is
/// there whenever that changed, until `open` is gone.
fn watch(
    root: PathBuf,
    mut known: Vec<Asset>,
    open: Weak<()>,
    woken: Receiver<()>,
    ctx: egui::Context,
) -> Receiver<News> {
    let (send, news) = channel();
    let look = move || {
        let folder = root.join("assets");
        let mut index = Arc::<Index>::default();
        let mut code = Vec::new();
        let mut commit = None;
        let mut begun = false;
        while open.strong_count() > 0 {
            let started = Instant::now();
            let now = scan(&folder, &known);
            let mut news = Vec::new();
            if now != known {
                known.clone_from(&now);
                news.push(News::Assets(now));
            }
            let sources = index::code_files(&root);
            let last_commit = last_commit(&root);
            if !news.is_empty() || !begun || sources != code || commit != last_commit {
                (begun, code, commit) = (true, sources, last_commit);
                // The files first: what is in them can take a while.
                if news.pop().is_some_and(|assets| send.send(assets).is_err()) {
                    return;
                }
                ctx.request_repaint();
                index = Arc::new(index::build(&root, &known, &code, &index));
                if send.send(News::Index(index.clone())).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            // Never more than a tenth of a processor.
            let rest = (started.elapsed() * 9).clamp(Duration::from_millis(700), Duration::from_secs(4));
            let _ = woken.recv_timeout(rest);
            while woken.try_recv().is_ok() {}
        }
    };
    // Without the thread the folder is still read when the project opens.
    let _ = std::thread::Builder::new().name("assets".into()).spawn(look);
    news
}

/// Changes with every commit: when git last wrote its list of files.
fn last_commit(root: &Path) -> Option<SystemTime> {
    let git = root
        .ancestors()
        .map(|folder| folder.join(".git"))
        .find(|f| f.exists())?;
    // In a worktree it is a file that says where the folder is.
    let folder = match std::fs::read_to_string(&git) {
        Ok(text) => PathBuf::from(text.trim().strip_prefix("gitdir: ")?),
        Err(_) => git,
    };
    folder.join("index").metadata().ok()?.modified().ok()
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

/// The one of `levels` to begin with: the one that the project's `file` names
/// for it, else the one the game begins with, else the main one.
fn first_of(levels: &[String], file: ProjectFile) -> Option<String> {
    let mut said = [file.edit_first, file.start].into_iter().flatten();
    let main = || levels.iter().find(|name| name.ends_with("main.json"));
    said.find(|name| levels.contains(name))
        .or_else(|| main().or(levels.first()).cloned())
}

/// The project file in the folder `assets`, and whether all of it is right.
pub fn project_file(assets: &Path) -> Option<(ProjectFile, bool)> {
    let text = std::fs::read_to_string(assets.join("project.json")).ok()?;
    let (project, problems) = ProjectFile::parse(&text).ok()?;
    Some((project, problems.is_empty()))
}

/// How large the game's window is, as far as somebody said it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sizes {
    /// In points: the room its menus have.
    pub window: Option<[f32; 2]>,
    /// The size its pixel art is made for.
    pub art: Option<[f32; 2]>,
}

impl Sizes {
    /// The same where `file` says nothing else.
    pub fn with(self, file: &ProjectFile) -> Self {
        Self {
            window: file.window.size.map(|size| size.as_vec2().to_array()).or(self.window),
            art: file.window.pixel_art.map(|size| size.as_vec2().to_array()).or(self.art),
        }
    }

    /// How much of the world the window shows: with pixel art that much of
    /// it, however large the window is.
    pub fn world(self) -> Option<[f32; 2]> {
        self.art.or(self.window)
    }
}

/// The last two arguments of the first `call` that isn't in a comment.
fn size_in(source: &str, call: &str) -> Option<[f32; 2]> {
    let is_code = |&(at, _): &(usize, &str)| {
        let line = source[..at].rfind('\n').map_or(0, |end| end + 1);
        !source[line..at].contains("//")
    };
    let (at, _) = source.match_indices(call).find(is_code)?;
    let call = &source[at + call.len()..];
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
    fn the_sizes_of_the_window_are_read_from_the_source() {
        let window = |source: &str| size_in(source, "Game::new(");
        assert_eq!(window(r#"Game::new("A, b", 1280, 720)"#), Some([1280.0, 720.0]));
        let template =
            "pub const ARENA: Vec2 = Vec2::new(800.0, 600.0);\nGame::new(TITLE, ARENA.x as u32, ARENA.y as u32)";
        assert_eq!(window(template), Some([800.0, 600.0]));
        assert_eq!(window("fn main() {}"), None);
        let art = "const VIEW: Vec2 = vec2(320.0, 180.0);\nGame::new(\"A\", 1280, 720)\n    .pixel_art(VIEW.x as u32, VIEW.y as u32)";
        assert_eq!(size_in(art, ".pixel_art("), Some([320.0, 180.0]));
        let comment = "// Pixel art? Add `.pixel_art(320, 180)`\nGame::new(\"A\", 800, 600)";
        assert_eq!(size_in(comment, ".pixel_art("), None);
    }

    /// The level's frame shows as much of the world as the game does, and a
    /// menu has the room of the window.
    #[test]
    fn pixel_art_changes_what_the_level_shows_and_not_the_room_for_menus() {
        let read = |window: &str| {
            let text = format!(r#"{{ "format": "ponko-project", "version": 1, "window": {window} }}"#);
            ProjectFile::parse(&text).unwrap().0
        };
        let code = Sizes {
            window: Some([800.0, 600.0]),
            art: None,
        };
        let sizes = code.with(&read(r#"{ "size": [960, 540], "pixel_art": [320, 180] }"#));
        assert_eq!(sizes.window, Some([960.0, 540.0]));
        assert_eq!(sizes.world(), Some([320.0, 180.0]));
        let sizes = code.with(&read(r#"{ "pixel_art": [320, 180] }"#));
        assert_eq!(sizes.window, Some([800.0, 600.0]));
        assert_eq!(code.with(&read("{}")).world(), Some([800.0, 600.0]));
    }

    #[test]
    fn a_project_opens_on_the_level_its_file_names() {
        let levels = ["levels/cave.json", "levels/meadow.json", "levels/title.json"].map(String::from);
        let first = |levels: &[String], edit_first: Option<&str>, start: Option<&str>| {
            let mut file = ProjectFile::default();
            (file.edit_first, file.start) = (edit_first.map(String::from), start.map(String::from));
            first_of(levels, file)
        };
        let (meadow, title) = (Some("levels/meadow.json"), Some("levels/title.json"));
        assert_eq!(first(&levels, meadow, title).as_deref(), meadow);
        assert_eq!(first(&levels, None, title).as_deref(), title);
        // One that is gone doesn't count.
        assert_eq!(first(&levels, Some("levels/old.json"), title).as_deref(), title);
        assert_eq!(first(&levels, None, None).as_deref(), Some("levels/cave.json"));
        let with_main = ["levels/cave.json", "levels/main.json"].map(String::from);
        assert_eq!(first(&with_main, None, None).as_deref(), Some("levels/main.json"));
        assert_eq!(first(&[], meadow, title), None);
    }

    #[test]
    fn the_package_is_named_by_its_own_section() {
        let manifest = "[workspace]\nname = \"no\"\n[package]\nname = \"reef\" # yes\n[lib]\nname = \"other\"\n";
        assert_eq!(package_name(manifest).as_deref(), Some("reef"));
    }

    #[test]
    fn a_level_is_known_by_its_format_wherever_that_stands() {
        let format = |text: String| format_of(text.as_bytes());
        let many = "7, ".repeat(400) + "7";
        let saved = format!(
            r#"{{ "entities": [{{ "format": "no", "say": "a \"format\": b" }}], "format": "ponko-world", "resources": [{many}] }}"#
        );
        assert_eq!(format(saved).as_deref(), Some("ponko-world"));
        let first = format!(r#"{{"format":"ponko-prefab","entities":[{many}]}}"#);
        assert_eq!(format(first).as_deref(), Some("ponko-prefab"));
        assert_eq!(format(r#"{ "name": "format", "a": "ponko-world" }"#.into()), None);
        assert_eq!(format(r#"{ "in": { "format": "ponko-world" } }"#.into()), None);
        let actions = format(r#"{ "groups": [], "bindings": { "jump": 1 } }"#.into());
        assert_eq!(
            actions.as_deref().and_then(AssetKind::of_format),
            Some(AssetKind::Controls)
        );
    }

    #[test]
    fn kinds_come_from_the_ending() {
        assert_eq!(kind_of("a/b.PNG"), AssetKind::Image);
        assert_eq!(kind_of("shape:cube"), AssetKind::Model);
        assert_eq!(kind_of("notes"), AssetKind::Other);
    }
}
