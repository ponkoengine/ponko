//! What is in the project's files: which of them name which others, how
//! large an image is, what is wrong with a broken one. Made on the thread
//! that watches the folder, and read by the browser, the search and
//! whatever renames files.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use serde::de::IgnoredAny;
use serde_json::Value;

use crate::literals::{Lang, literals};
use crate::pieces;
use crate::project::{Asset, AssetKind, kind_of};

/// The settings of `ponko cook`, in the assets folder.
pub const COOK: &str = "cook.json";

/// A place that names a file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Use {
    /// From the project's folder on: `assets/levels/main.json`,
    /// `src/main.rs`.
    pub file: String,
    /// The first line it is on.
    pub line: u32,
    pub times: u32,
}

/// What was read from one file.
#[derive(Debug, Default)]
pub struct Facts {
    size: u64,
    changed: Option<SystemTime>,
    /// Texts that could be names of files, with the line of the first and
    /// how often.
    names: Vec<(String, u32, u32)>,
    /// The size of an image.
    pub pixels: Option<[u32; 2]>,
    /// Of a level or a prefab: whether something in it is placed in 3D.
    pub solid: bool,
    /// Of a level or a prefab.
    pub entities: usize,
    /// It has the texts of a language.
    pub language: bool,
    /// Why it can't be used.
    pub broken: Option<String>,
    /// Tells files apart by what is in them; 0 for one that can't be read.
    print: u64,
}

#[derive(Debug, Default)]
pub struct Index {
    /// By the path from the project's folder on.
    facts: HashMap<String, Arc<Facts>>,
    uses: HashMap<String, Vec<Use>>,
    /// The other way round: the assets that an asset names.
    parts: HashMap<String, Vec<String>>,
    /// Files that are named somewhere and aren't there.
    pub missing: BTreeMap<String, Vec<Use>>,
    /// Names that differ from a file's only in capital letters: the name,
    /// the file, and where. They load on some systems only.
    pub capitals: Vec<(String, String, Use)>,
    /// By what is in a file, the assets that have that.
    prints: HashMap<u64, Vec<String>>,
    /// Assets that differ from the last commit.
    changed: HashSet<String>,
    /// Assets `cook.json` leaves out of the shipped game.
    skipped: HashSet<String>,
    /// The game's source files and its manifest.
    pub code: Vec<String>,
    /// Whether the files were looked into yet.
    pub ready: bool,
}

impl Index {
    pub fn facts(&self, asset: &str) -> Option<&Facts> {
        self.facts.get(&format!("assets/{asset}")).map(Arc::as_ref)
    }

    /// Where `asset` is named.
    pub fn uses(&self, asset: &str) -> &[Use] {
        self.uses.get(asset).map_or(&[], Vec::as_slice)
    }

    /// The texts of `asset` that could name files, if the file is still as
    /// it was when it was read.
    pub fn texts(&self, asset: &Asset) -> Option<impl Iterator<Item = &str>> {
        let facts = self.facts(&asset.name)?;
        let same = facts.size == asset.size && facts.changed == asset.changed && facts.broken.is_none();
        same.then(|| facts.names.iter().map(|(name, ..)| name.as_str()))
    }

    /// Tells `asset` apart from files with other contents.
    pub fn print(&self, asset: &str) -> Option<u64> {
        self.facts(asset).map(|f| f.print).filter(|print| *print != 0)
    }

    /// The assets with these contents.
    pub fn with_print(&self, print: u64) -> &[String] {
        self.prints.get(&print).map_or(&[], Vec::as_slice)
    }

    /// Whether nothing names it. A level is opened by its name at run
    /// time, code and notes are read by people.
    pub fn is_unused(&self, asset: &str, kind: AssetKind) -> bool {
        let read_by_people = matches!(kind, AssetKind::Level | AssetKind::Code | AssetKind::Other) || asset == COOK;
        !read_by_people && self.uses(asset).iter().all(|u| u.file == format!("assets/{COOK}"))
    }

    pub fn is_changed(&self, asset: &str) -> bool {
        self.changed.contains(asset)
    }

    pub fn is_skipped(&self, asset: &str) -> bool {
        self.skipped.contains(asset)
    }

    /// The assets that name something of `names`, and those that name
    /// them, and so on: all that look different when `names` change.
    pub fn affected(&self, names: &[String]) -> HashSet<String> {
        let mut all: HashSet<String> = names.iter().cloned().collect();
        let mut open: Vec<String> = names.to_vec();
        while let Some(name) = open.pop() {
            let missed = self.missing.get(&name).map_or(&[][..], Vec::as_slice);
            for by in self.uses(&name).iter().chain(missed) {
                if let Some(asset) = by.file.strip_prefix("assets/")
                    && all.insert(asset.to_string())
                {
                    open.push(asset.to_string());
                }
            }
        }
        all
    }

    /// The assets that `name` shows, those in its prefabs included.
    pub fn made_of(&self, name: &str) -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        let mut open = vec![name];
        while let Some(name) = open.pop() {
            for part in self.parts.get(name).into_iter().flatten() {
                if all.insert(part.clone()) {
                    open.push(part);
                }
            }
        }
        all
    }
}

/// The files of the project outside its assets that name some.
pub fn code_files(root: &Path) -> Vec<Asset> {
    let mut found = Vec::new();
    let mut open: Vec<(PathBuf, String)> = ["src", "examples", "tests", "benches", "crates"]
        .map(|folder| (root.join(folder), format!("{folder}/")))
        .to_vec();
    for name in ["Cargo.toml", "build.rs", "README.md"] {
        if let Ok(about) = root.join(name).metadata() {
            found.push(Asset::new(name.into(), AssetKind::Code, &about));
        }
    }
    while let Some((path, prefix)) = open.pop() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let Ok(about) = entry.metadata() else { continue };
            if file.starts_with('.') || file == "target" || found.len() >= 5000 {
                continue;
            }
            let name = format!("{prefix}{file}");
            if about.is_dir() {
                open.push((entry.path(), format!("{name}/")));
            } else if ["rs", "toml", "wgsl"].contains(&file.rsplit('.').next().unwrap_or("")) {
                found.push(Asset::new(name, AssetKind::Code, &about));
            }
        }
    }
    found.sort();
    found
}

/// Reads what is new since `before` and puts it all together.
pub fn build(root: &Path, assets: &[Asset], code: &[Asset], before: &Index) -> Index {
    let mut facts = HashMap::with_capacity(assets.len() + code.len());
    let assets_of = assets
        .iter()
        .filter(|a| !a.folder)
        .map(|a| (format!("assets/{}", a.name), a));
    let all = assets_of.chain(code.iter().map(|a| (a.name.clone(), a)));
    for (path, file) in all {
        let same = |f: &&Arc<Facts>| f.size == file.size && f.changed == file.changed;
        let known = before.facts.get(&path).filter(same).cloned();
        let read = known.unwrap_or_else(|| Arc::new(read(&root.join(&path), file)));
        facts.insert(path, read);
    }
    let names: HashSet<&str> = assets.iter().filter(|a| !a.folder).map(|a| a.name.as_str()).collect();
    let kinds: HashMap<String, AssetKind> = assets.iter().map(|a| (format!("assets/{}", a.name), a.kind)).collect();
    let mut index = Index {
        code: code.iter().map(|c| c.name.clone()).collect(),
        changed: changed(root).unwrap_or_default(),
        skipped: skipped(root, &names),
        ready: true,
        ..Index::default()
    };
    let small: HashMap<String, &str> = names.iter().map(|n| (n.to_lowercase(), *n)).collect();
    for (path, read) in &facts {
        if let Some(asset) = path.strip_prefix("assets/")
            && read.print != 0
        {
            index.prints.entry(read.print).or_default().push(asset.to_string());
        }
        for (name, line, times) in &read.names {
            let place = Use {
                file: path.clone(),
                line: *line,
                times: *times,
            };
            let means = resolve(name, path, from_itself(path, kinds.get(path)), &names);
            let wanted = match &means {
                Named::Files(_) => None,
                Named::Missing(file) => Some(file.as_str()),
                Named::Nothing => Some(in_code(name)),
            };
            if let Some(other) = wanted.and_then(|name| small.get(&name.to_lowercase())) {
                index.capitals.push((name.clone(), (*other).to_string(), place.clone()));
            }
            match means {
                Named::Files(files) => {
                    for file in files.into_iter().filter(|f| path.strip_prefix("assets/") != Some(f)) {
                        if let Some(asset) = path.strip_prefix("assets/") {
                            index.parts.entry(asset.to_string()).or_default().push(file.clone());
                        }
                        index.uses.entry(file).or_default().push(place.clone());
                    }
                }
                Named::Missing(file) => index.missing.entry(file).or_default().push(place),
                Named::Nothing => {}
            }
        }
    }
    for list in index.uses.values_mut().chain(index.missing.values_mut()) {
        list.sort();
    }
    index.prints.values_mut().for_each(|list| list.sort());
    index.capitals.sort();
    index.facts = facts;
    index
}

/// Whether `path` is an `import.json`, which says how files are used.
pub fn is_settings(path: &str) -> bool {
    path.rsplit('/').next() == Some(ponko::import::FILE)
}

/// What a text in a file means.
#[derive(Debug, PartialEq)]
pub enum Named {
    /// These assets; more than one for `format!("levels/{n}.json")`.
    Files(Vec<String>),
    /// An asset that isn't there.
    Missing(String),
    Nothing,
}

/// Whether file `path` names others from the folder it is in, not from the
/// assets folder: the formats of other programs do, materials and terrains.
pub fn from_itself(path: &str, kind: Option<&AssetKind>) -> bool {
    let ending = path.rsplit('.').next().unwrap_or("");
    matches!(
        ending,
        "gltf" | "glb" | "tmx" | "tsx" | "tmj" | "tsj" | "ldtk" | "atlas"
    ) || matches!(
        kind,
        Some(AssetKind::Material | AssetKind::Look | AssetKind::Terrain | AssetKind::Scatter)
    )
}

/// `text` from the assets folder on: code may say `assets/crab.png`, and
/// `../assets/crab.png` to build a file in.
pub fn in_code(text: &str) -> &str {
    let mut inside = text;
    while let Some(up) = inside.strip_prefix("../") {
        inside = up;
    }
    let inside = inside.strip_prefix("./").unwrap_or(inside);
    match inside.strip_prefix("assets/") {
        Some(name) => name,
        None => text.strip_prefix("./").unwrap_or(text),
    }
}

/// Whether `path` is a glTF model: those write names as addresses of the
/// web, a space as `%20`.
pub fn is_gltf(path: &str) -> bool {
    let ending = path.rsplit('.').next().unwrap_or("");
    ending.eq_ignore_ascii_case("gltf") || ending.eq_ignore_ascii_case("glb")
}

/// The name of a file that an address of the web says.
pub fn from_address(text: &str) -> String {
    let digit = |b: Option<&u8>| b.and_then(|b| char::from(*b).to_digit(16)).map(|d| d as u8);
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let two = (digit(bytes.get(i + 1)), digit(bytes.get(i + 2)));
        if let (b'%', (Some(high), Some(low))) = (bytes[i], two) {
            out.push(high * 16 + low);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// The other way round.
pub fn to_address(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            ' ' | '%' | '?' | '#' | '"' | '<' | '>' | '[' | ']' | '^' | '`' | '{' | '|' | '}' => {
                out.push_str(&format!("%{:02X}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out
}

/// What `text` means in file `from` (its path in the project), given the
/// names of all assets. `outside`: it names them [`from_itself`].
pub fn resolve(text: &str, from: &str, outside: bool, names: &HashSet<&str>) -> Named {
    // An object of a model is in its file.
    let text = pieces::file(text);
    let in_assets = from.strip_prefix("assets/");
    let direct = in_code(text);
    let ending = from.rsplit('.').next().unwrap_or("");
    let beside = in_assets.and_then(|from| beside(from, text));
    let mut tries = [Some(direct.to_string()), beside];
    if outside {
        tries.swap(0, 1);
    }
    if let Some(name) = tries.iter().flatten().find(|name| names.contains(name.as_str())) {
        return Named::Files(vec![name.clone()]);
    }
    if in_assets.is_none() && direct.contains('{') && direct.contains('.') {
        let pattern = wildcard(direct);
        if pattern.bytes().filter(|b| *b != b'*').count() > 5 {
            let fits = names.iter().filter(|n| glob(pattern.as_bytes(), n.as_bytes()));
            let mut fits: Vec<String> = fits.map(|n| (*n).to_string()).collect();
            fits.sort();
            if !fits.is_empty() {
                return Named::Files(fits);
            }
        }
        return Named::Nothing;
    }
    // Only where a name surely means a file of the game.
    let sure = in_assets.is_some_and(|from| ending != "glb" && kind_of(from) != AssetKind::Shader && from != COOK);
    let asset = matches!(
        kind_of(direct),
        AssetKind::Image | AssetKind::Model | AssetKind::Sound | AssetKind::Font | AssetKind::Shader
    ) || (direct.ends_with(".json") && direct.contains('/'));
    let plain = !direct.contains([':', '*', '{', '\\', ' ']) || (outside && !direct.contains(':'));
    match tries.into_iter().flatten().next() {
        Some(name) if sure && asset && plain => Named::Missing(name),
        _ => Named::Nothing,
    }
}

/// `text` as a path from the folder of asset `from`, if it stays in the
/// assets folder. Some programs write `\\` between the folders.
pub fn beside(from: &str, text: &str) -> Option<String> {
    let text = text.replace('\\', "/");
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// The path from the folder of asset `from` to asset `to`.
pub fn path_beside(from: &str, to: &str) -> String {
    let from: Vec<&str> = from.split('/').collect();
    let to: Vec<&str> = to.split('/').collect();
    let folders = from.len() - 1;
    let shared = from[..folders]
        .iter()
        .zip(&to[..to.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    let up = std::iter::repeat_n("..", folders - shared);
    up.chain(to[shared..].iter().copied()).collect::<Vec<_>>().join("/")
}

/// `levels/{n:02}.json` as `levels/*.json`.
fn wildcard(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '{' => {
                inside = true;
                out.push('*');
            }
            '}' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

/// Whether `path` matches `pattern` as `ponko cook` reads them: `*` within
/// a folder's name, `**` across folders.
pub fn glob(pattern: &[u8], path: &[u8]) -> bool {
    let Some((first, rest)) = pattern.split_first() else {
        return path.is_empty();
    };
    if *first != b'*' {
        return path.first() == Some(first) && glob(rest, &path[1..]);
    }
    let (across, rest) = rest.strip_prefix(b"*").map_or((false, rest), |rest| (true, rest));
    if across && rest.strip_prefix(b"/").is_some_and(|after| glob(after, path)) {
        return true;
    }
    (0..=path.len())
        .take_while(|&i| across || i == 0 || path[i - 1] != b'/')
        .any(|i| glob(rest, &path[i..]))
}

/// The assets that a rule of `cook.json` skips.
fn skipped(root: &Path, names: &HashSet<&str>) -> HashSet<String> {
    let rules = std::fs::read(root.join("assets").join(COOK)).ok();
    let rules = rules.and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let Some(rules) = rules.as_ref().and_then(|r| r["assets"].as_object()) else {
        return HashSet::new();
    };
    if rules.values().all(|rule| rule != "skip") {
        return HashSet::new();
    }
    let rule_for = |name: &str| {
        rules.get(name).or_else(|| {
            let fits = |pattern: &&String| pattern.contains('*') && glob(pattern.as_bytes(), name.as_bytes());
            let best = rules.keys().filter(fits).max_by_key(|p| p.len())?;
            rules.get(best)
        })
    };
    let skips = |name: &&&str| rule_for(name).is_some_and(|rule| rule == "skip");
    names.iter().filter(skips).map(|n| (*n).to_string()).collect()
}

/// The assets that git says are new or changed.
fn changed(root: &Path) -> Option<HashSet<String>> {
    let git = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        let done = git.arg("--no-optional-locks").arg("-C").arg(root).args(args).output();
        done.ok().filter(|o| o.status.success()).map(|o| o.stdout)
    };
    let prefix = String::from_utf8(git(&["rev-parse", "--show-prefix"])?).ok()?;
    let prefix = format!("{}assets/", prefix.trim_end());
    let list = git(&["status", "--porcelain", "-z", "--untracked-files=all", "--", "assets"])?;
    let list = String::from_utf8_lossy(&list);
    let mut parts = list.split('\0');
    let mut found = HashSet::new();
    while let Some(part) = parts.next() {
        let Some((state, path)) = part.split_at_checked(3) else {
            continue;
        };
        if state.starts_with(['R', 'C']) {
            // Its name before follows.
            parts.next();
        }
        found.extend(path.strip_prefix(&prefix).map(str::to_string));
    }
    Some(found)
}

/// The largest text file that is searched for names.
const LARGEST: u64 = 64 << 20;

fn read(path: &Path, file: &Asset) -> Facts {
    let mut facts = Facts {
        size: file.size,
        changed: file.changed,
        ..Facts::default()
    };
    let head = match both_ends(path, file.size) {
        Ok((head, print)) => {
            facts.print = print;
            head
        }
        Err(error) => {
            facts.broken = Some(format!("It can't be read: {error}"));
            return facts;
        }
    };
    let head = &head[..head.len().min(64)];
    facts.broken = wrong(file, head);
    if facts.broken.is_some() {
        return facts;
    }
    if file.kind == AssetKind::Image {
        match size_of_image(path, head) {
            Ok(size) => facts.pixels = Some(size),
            Err(error) => facts.broken = Some(error),
        }
    }
    let glb = file.name.to_ascii_lowercase().ends_with(".glb");
    let Some(lang) = Lang::of(&file.name).or(glb.then_some(Lang::Json)) else {
        return facts;
    };
    let text = if glb {
        glb_json(path)
    } else if file.size <= LARGEST {
        std::fs::read(path).ok()
    } else {
        None
    };
    let Some(text) = text else { return facts };
    if lang == Lang::Json
        && !file.name.ends_with(".toml")
        && let Err(error) = serde_json::from_slice::<IgnoredAny>(&text)
    {
        facts.broken = Some(format!("Its JSON is wrong: {error}"));
    }
    if file.kind == AssetKind::Text && file.name.ends_with(".json") {
        facts.language = is_language(&text);
    }
    // What is said of a file is no use of it.
    if is_settings(&file.name) {
        return facts;
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    let gltf = is_gltf(&file.name);
    let holds_entities = file.kind.has_entities();
    for mut literal in literals(&text, lang) {
        if gltf && literal.text.contains('%') {
            literal.text = from_address(&literal.text);
        }
        if holds_entities {
            facts.solid |= literal.text == "Transform3D";
            facts.entities += usize::from(literal.text == "components");
        }
        if !could_name(&literal.text) {
            continue;
        }
        match seen.get(&literal.text) {
            Some(&at) => facts.names[at].2 += 1,
            None => {
                seen.insert(literal.text.clone(), facts.names.len());
                facts.names.push((literal.text, literal.line, 1));
            }
        }
    }
    facts
}

/// Whether a JSON file is a table of texts: it names its language. A damaged
/// one still is, or it would be gone from the translations without a word,
/// and another be written over it.
fn is_language(text: &[u8]) -> bool {
    #[derive(serde::Deserialize)]
    struct Table {
        #[serde(rename = "language")]
        _language: String,
        #[serde(rename = "strings")]
        _strings: HashMap<String, IgnoredAny>,
    }
    match serde_json::from_slice::<Table>(text) {
        Ok(_) => true,
        Err(error) if error.is_data() => false,
        Err(_) => {
            let has = |key: &[u8]| text.windows(key.len()).any(|part| part == key);
            has(b"\"language\"") && has(b"\"strings\"")
        }
    }
}

/// How a file begins, and a number for its size, its beginning and its end.
fn both_ends(path: &Path, size: u64) -> std::io::Result<(Vec<u8>, u64)> {
    const PART: u64 = 4096;
    let mut file = std::fs::File::open(path)?;
    let mut bytes = Vec::with_capacity(PART as usize * 2 + 8);
    file.by_ref().take(PART).read_to_end(&mut bytes)?;
    let head = bytes.len();
    if size > PART {
        file.seek(SeekFrom::Start(size.saturating_sub(PART).max(PART)))?;
        file.take(PART).read_to_end(&mut bytes)?;
    }
    bytes.extend(size.to_le_bytes());
    let print = if size == 0 { 0 } else { crate::settings::hash(&bytes) };
    bytes.truncate(head);
    Ok((bytes, print))
}

/// Whether a text looks like a file's name: it has an ending.
pub fn could_name(text: &str) -> bool {
    let text = pieces::file(text);
    let file = text.rsplit('/').next().unwrap_or(text);
    let Some((stem, ending)) = file.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && (1..=8).contains(&ending.len())
        && ending.bytes().all(|b| b.is_ascii_alphanumeric())
        && ending.bytes().any(|b| b.is_ascii_alphabetic())
        && !text.contains('\n')
}

/// The JSON in a binary glTF file.
pub fn glb_json(path: &Path) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut head = [0; 20];
    file.read_exact(&mut head).ok()?;
    let long = u32::from_le_bytes(head[12..16].try_into().ok()?);
    let mut json = vec![0; long.min(LARGEST as u32) as usize];
    file.read_exact(&mut json).ok()?;
    Some(json)
}

fn size_of_image(path: &Path, head: &[u8]) -> Result<[u32; 2], String> {
    if head.starts_with(KTX2) {
        let number = |at: usize| {
            head.get(at..at + 4)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes)
        };
        return Ok([number(20).unwrap_or(0), number(24).unwrap_or(0)]);
    }
    let reader = image::ImageReader::open(path).and_then(image::ImageReader::with_guessed_format);
    let size = reader.map_err(|e| e.to_string())?.into_dimensions();
    size.map(|(w, h)| [w, h]).map_err(|e| format!("It can't be read: {e}"))
}

const KTX2: &[u8] = b"\xabKTX 20\xbb";

/// What is wrong with a file that begins with `head`: "Not a PNG: it
/// starts with `<html>`".
fn wrong(file: &Asset, head: &[u8]) -> Option<String> {
    let ending = file.name.rsplit('.').next()?.to_ascii_lowercase();
    let what = match ending.as_str() {
        "png" => "a PNG",
        "jpg" | "jpeg" => "a JPEG",
        "webp" => "a WebP",
        "ktx2" => "a KTX2",
        "glb" => "a binary glTF",
        "gltf" => "a glTF",
        "wav" => "a WAV",
        "ogg" => "an Ogg",
        "mp3" => "an MP3",
        "flac" => "a FLAC",
        "ttf" | "otf" => "a font",
        _ => return None,
    };
    if head.is_empty() {
        return Some(format!("Not {what}: the file is empty"));
    }
    if head.starts_with(b"version https://git-lfs") {
        return Some("Only a pointer of Git LFS is here: `git lfs pull` gets the file".into());
    }
    let begins = |marks: &[&[u8]]| marks.iter().any(|m| head.starts_with(m));
    let image: [&[u8]; 4] = [b"\x89PNG", b"\xff\xd8\xff", b"RIFF", KTX2];
    let right = match file.kind {
        // One saved with another's ending can still be read.
        AssetKind::Image if ending == "ktx2" => begins(&[KTX2]),
        AssetKind::Image => begins(&image[..3]),
        AssetKind::Sound => {
            // An MP3 may have anything in front of its first frame.
            ending == "mp3" && head[0] != b'<' || begins(&[b"RIFF", b"OggS", b"fLaC", b"ID3", b"FORM"])
        }
        AssetKind::Font => begins(&[&[0, 1, 0, 0], b"OTTO", b"true", b"ttcf"]),
        AssetKind::Model if ending == "glb" => begins(&[b"glTF"]),
        _ => head.iter().find(|b| !b.is_ascii_whitespace() && **b < 0x80) == Some(&b'{'),
    };
    if right {
        return None;
    }
    let start = String::from_utf8_lossy(head);
    let start: String = start.trim_start().chars().take_while(|c| !c.is_control()).collect();
    let start = match start.split_once('>') {
        Some((tag, _)) if start.starts_with('<') => format!("{tag}>"),
        _ => start.chars().take(16).collect(),
    };
    Some(if start.chars().filter(char::is_ascii_graphic).count() < 3 {
        format!("Not {what}: something else is in the file")
    } else {
        format!("Not {what}: it starts with {start}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_means_the_file_it_would_load() {
        let names = HashSet::from([
            "crab.png",
            "maps/sand.png",
            "maps/a.tmx",
            "levels/1.json",
            "levels/2.json",
        ]);
        let of = |text, from| resolve(text, from, from_itself(from, None), &names);
        let one = |name: &str| Named::Files(vec![name.to_string()]);
        assert_eq!(of("crab.png", "assets/levels/1.json"), one("crab.png"));
        assert_eq!(of("assets/crab.png", "src/main.rs"), one("crab.png"));
        assert_eq!(of("sand.png", "assets/maps/a.tmx"), one("maps/sand.png"));
        assert_eq!(of("../crab.png", "assets/maps/a.tmx"), one("crab.png"));
        let both = Named::Files(vec!["levels/1.json".into(), "levels/2.json".into()]);
        assert_eq!(of("levels/{n}.json", "src/main.rs"), both);
        assert_eq!(
            of("claw.png", "assets/levels/1.json"),
            Named::Missing("claw.png".into())
        );
        assert_eq!(
            of("claw.png", "assets/maps/a.tmx"),
            Named::Missing("maps/claw.png".into())
        );
        assert_eq!(
            of("claw.png", "src/main.rs"),
            Named::Nothing,
            "code may write files, too"
        );
        assert_eq!(path_beside("maps/a.tmx", "maps/sand.png"), "sand.png");
        assert_eq!(path_beside("maps/in/a.tmx", "crab.png"), "../../crab.png");
    }

    #[test]
    fn a_damaged_table_of_texts_is_still_one() {
        let whole = br#"{ "language": "de", "strings": { "play": "Spielen" } }"#;
        assert!(is_language(whole));
        assert!(is_language(&whole[..whole.len() - 12]));
        assert!(!is_language(br#"{ "language": 3, "strings": {} }"#));
        assert!(!is_language(br#"{ "language": "de" "#));
    }

    #[test]
    fn a_broken_file_says_what_it_is_instead() {
        let file = |name: &str| Asset {
            name: name.into(),
            kind: kind_of(name),
            folder: false,
            size: 1,
            changed: None,
        };
        let page = b"<html><body>404";
        assert_eq!(
            wrong(&file("crab.png"), page).as_deref(),
            Some("Not a PNG: it starts with `<html>`")
        );
        assert_eq!(
            wrong(&file("crab.png"), b"\xff\xd8\xff\xe0"),
            None,
            "a JPEG can be read"
        );
        assert!(wrong(&file("a.ogg"), b"").unwrap().ends_with("empty"));
        assert_eq!(wrong(&file("a.gltf"), b"\n {}"), None);
    }

    #[test]
    fn a_project_knows_who_uses_what() {
        let root = crate::settings::folder().unwrap().join("indexed");
        let _ = std::fs::remove_dir_all(&root);
        let write = |file: &str, text: &str| crate::settings::write_file(&root.join(file), text).unwrap();
        write("src/main.rs", "fn main() {\n load(\"snap.ogg\") }");
        write(
            "assets/crab.json",
            r#"{ "format": "ponko-prefab", "entities": [{ "components": { "Sprite": { "texture": "crab.png" } } }] }"#,
        );
        write(
            "assets/main.json",
            r#"{ "format": "ponko-world", "entities": [{ "prefab": "crab.json" }, { "prefab": "crab.json" }, { "a": "gone.png" }] }"#,
        );
        for name in ["crab.png", "snap.ogg", "old.png"] {
            write(&format!("assets/{name}"), "?");
        }
        write(
            "assets/cook.json",
            r#"{ "assets": { "old*": "skip", "old.png": "skip" } }"#,
        );
        let assets = crate::project::scan(&root.join("assets"), &[]);
        let index = build(&root, &assets, &code_files(&root), &Index::default());
        let place = |file: &str, line, times| Use {
            file: file.into(),
            line,
            times,
        };
        assert_eq!(index.uses("crab.json"), [place("assets/main.json", 1, 2)]);
        assert_eq!(index.uses("snap.ogg"), [place("src/main.rs", 2, 1)]);
        assert_eq!(index.missing.keys().collect::<Vec<_>>(), ["gone.png"]);
        assert!(index.is_unused("old.png", AssetKind::Image) && index.is_skipped("old.png"));
        assert!(!index.is_unused("crab.png", AssetKind::Image));
        let all = index.affected(&["crab.png".into()]);
        assert!(all.contains("main.json"), "through the prefab");
    }
}
