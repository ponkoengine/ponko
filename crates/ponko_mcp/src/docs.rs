//! `search_docs` and `read_docs`: the guide and the public API of the engine
//! that a project uses, read from that engine's own folder. So they are
//! those of its version, and no network is needed.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};

mod api;
mod guide;

/// The most characters `read_docs` answers with.
const LONGEST: usize = 14_000;
/// The most characters of the text of one search result.
const EXCERPT: usize = 420;

/// The engine's crates that are tools, or for other languages.
const NOT_FOR_GAMES: [&str; 7] = [
    "ponko_bench",
    "ponko_cli",
    "ponko_editor",
    "ponko_ffi",
    "ponko_image_diff",
    "ponko_mcp",
    "ponko_unity",
];

/// Where a passage is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Guide,
    Rust,
    Cpp,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Part::Guide => "guide",
            Part::Rust => "rust",
            Part::Cpp => "cpp",
        }
    }
}

/// A section of the guide, or an item of the API with its documentation.
#[derive(Debug)]
struct Passage {
    part: Part,
    /// What `read_docs` takes: `guide/rewind#in-a-game`, `Rewind::back`.
    at: String,
    /// The chapter and its headings down to this one, or the item's names.
    title: String,
    /// The item's declaration.
    signature: String,
    /// Markdown.
    text: String,
    file: PathBuf,
    line: usize,
    /// The type a method, field or variant is of.
    owner: Option<String>,
}

/// The passages of one engine and what is needed to search them.
struct Docs {
    passages: Vec<Passage>,
    /// For each word, the passages with it and how much it says about each.
    words: HashMap<String, Vec<(u32, f32)>>,
    fingerprint: u64,
}

/// The engine a project uses.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Engine {
    /// The folder of the `ponko` package.
    dir: PathBuf,
    version: String,
    /// The sources of the packages whose items a game sees.
    sources: Vec<PathBuf>,
    /// Said when it may be another version than the project's.
    note: Option<&'static str>,
}

/// The engines read so far.
#[derive(Default)]
pub(crate) struct Library {
    engines: Mutex<HashMap<PathBuf, Engine>>,
    docs: Mutex<HashMap<PathBuf, Arc<Docs>>>,
}

impl Library {
    /// `search_docs`.
    pub fn search(&self, args: &Value) -> Result<Value, String> {
        let query = args["query"].as_str().unwrap_or_default();
        let within = match args["within"].as_str() {
            None => vec![Part::Guide, Part::Rust],
            Some("guide") => vec![Part::Guide],
            Some("rust") => vec![Part::Rust],
            Some("cpp") => vec![Part::Cpp],
            Some(other) => return Err(format!("`within` is guide, rust or cpp, not `{other}`")),
        };
        let limit = args["limit"].as_u64().unwrap_or(8).clamp(1, 30) as usize;
        let (engine, docs) = self.docs(args)?;
        let found = docs.search(query, &within);
        let results: Vec<Value> = found
            .iter()
            .take(limit)
            .map(|&i| docs.passages[i].short(&words(query)))
            .collect();
        let mut answer = json!({ "engine": engine.version, "found": found.len(), "results": results });
        if let Some(note) = engine.note {
            answer["note"] = json!(note);
        }
        if results_are_empty(&answer) {
            answer["hint"] = json!("other or fewer words may find it; `read_docs` with `guide` lists the chapters");
        }
        Ok(answer)
    }

    /// `read_docs`.
    pub fn read(&self, args: &Value) -> Result<Value, String> {
        let at = args["at"].as_str().unwrap_or_default();
        let (engine, docs) = self.docs(args)?;
        let mut answer = docs.read(at)?;
        answer["engine"] = json!(engine.version);
        if let Some(note) = engine.note {
            answer["note"] = json!(note);
        }
        Ok(answer)
    }

    fn docs(&self, args: &Value) -> Result<(Engine, Arc<Docs>), String> {
        let cwd = match args["cwd"].as_str() {
            Some(cwd) => PathBuf::from(cwd),
            None => std::env::current_dir().map_err(|e| format!("no working folder: {e}"))?,
        };
        if !cwd.is_dir() {
            return Err(format!("`cwd`: there is no folder {}", cwd.display()));
        }
        let known = lock(&self.engines).get(&cwd).filter(|e| e.dir.is_dir()).cloned();
        let engine = match known {
            Some(engine) => engine,
            None => {
                let engine = Engine::of(&cwd)?;
                lock(&self.engines).insert(cwd, engine.clone());
                engine
            }
        };
        let files = engine.files();
        let fingerprint = fingerprint(&files);
        let kept = lock(&self.docs).get(&engine.dir).cloned();
        if let Some(docs) = kept.filter(|docs| docs.fingerprint == fingerprint) {
            return Ok((engine, docs));
        }
        let docs = Arc::new(Docs::read_from(&files, fingerprint));
        if docs.passages.is_empty() {
            return Err(format!(
                "there is nothing to read in the engine at {}",
                engine.dir.display()
            ));
        }
        lock(&self.docs).insert(engine.dir.clone(), docs.clone());
        Ok((engine, docs))
    }
}

fn results_are_empty(answer: &Value) -> bool {
    answer["results"].as_array().is_some_and(Vec::is_empty)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Engine {
    /// That of the Cargo project `cwd` is in; else of an engine folder it is
    /// in or that this server was built from.
    fn of(cwd: &Path) -> Result<Self, String> {
        // `--offline` first: a project that was built needs no network.
        let metadata = crate::cargo_metadata(cwd, &["--offline"]).or_else(|| crate::cargo_metadata(cwd, &[]));
        if let Some(engine) = metadata.as_ref().and_then(Self::in_metadata) {
            return Ok(engine);
        }
        if let Some(dir) = cwd.ancestors().find(|dir| dir.join("include/ponko.hpp").is_file()) {
            return Ok(Self::at(dir, None));
        }
        let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if own.join("src/ctx.rs").is_file() {
            let own = own.canonicalize().unwrap_or(own);
            return Ok(Self::at(
                &own,
                Some(
                    "no Cargo project that uses ponko was found in `cwd`, so this is the engine that ponko-mcp was built with",
                ),
            ));
        }
        Err(format!(
            "no Cargo project that uses ponko was found in {}: pass the game's folder as `cwd` (and build the game once, so that the engine is there)",
            cwd.display()
        ))
    }

    fn in_metadata(metadata: &Value) -> Option<Self> {
        let packages = metadata["packages"].as_array()?;
        let dir = |p: &Value| Some(Path::new(p["manifest_path"].as_str()?).parent()?.to_path_buf());
        let engine = packages.iter().find(|p| p["name"] == "ponko")?;
        // Tools aren't dependencies of a game, but members of the engine's
        // own workspace.
        let sources = packages
            .iter()
            .filter(|p| {
                let name = p["name"].as_str().unwrap_or_default();
                (name == "ponko" || name.starts_with("ponko_")) && !NOT_FOR_GAMES.contains(&name)
            })
            .filter_map(|p| Some(dir(p)?.join("src")))
            .collect();
        Some(Self {
            dir: dir(engine)?,
            version: engine["version"].as_str().unwrap_or_default().to_string(),
            sources,
            note: None,
        })
    }

    /// A folder with the whole engine.
    fn at(dir: &Path, note: Option<&'static str>) -> Self {
        let mut sources = vec![dir.join("src")];
        for entry in std::fs::read_dir(dir.join("crates")).into_iter().flatten().flatten() {
            if !NOT_FOR_GAMES.contains(&entry.file_name().to_string_lossy().as_ref()) {
                sources.push(entry.path().join("src"));
            }
        }
        sources.sort_unstable();
        let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
        let version = manifest.lines().find_map(|l| l.strip_prefix("version = "));
        Self {
            dir: dir.to_path_buf(),
            version: version.unwrap_or_default().trim_matches('"').to_string(),
            sources,
            note,
        }
    }

    fn files(&self) -> Vec<(Part, PathBuf)> {
        let mut files = Vec::new();
        collect(&self.dir.join("book/src"), "md", &mut |f| files.push((Part::Guide, f)));
        for source in &self.sources {
            collect(source, "rs", &mut |f| files.push((Part::Rust, f)));
        }
        let header = self.dir.join("include/ponko.hpp");
        if header.is_file() {
            files.push((Part::Cpp, header));
        }
        files
    }
}

/// The files with an extension below a folder, in the order of their names.
fn collect(dir: &Path, extension: &str, found: &mut dyn FnMut(PathBuf)) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let test = name == "tests" || name.ends_with("_test") || name.ends_with("_tests");
        if path.is_dir() {
            if !test && name != "check-results" {
                collect(&path, extension, found);
            }
        } else if path.extension().is_some_and(|e| e == extension) && !test && name != "SUMMARY" {
            found(path);
        }
    }
}

/// Changes when one of the files does.
fn fingerprint(files: &[(Part, PathBuf)]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for (_, file) in files {
        file.hash(&mut hasher);
        if let Ok(meta) = file.metadata() {
            (meta.len(), meta.modified().ok()).hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// The words of a text as they are compared: in lower case, names split
/// (`keep_seconds`, `UiPanel3D`), without common endings.
fn words(text: &str) -> Vec<String> {
    const SAY_NOTHING: [&str; 35] = [
        "a", "an", "and", "are", "around", "as", "at", "be", "by", "can", "do", "does", "for", "from", "how", "i",
        "in", "is", "it", "its", "make", "my", "of", "on", "or", "so", "that", "the", "this", "to", "use", "what",
        "when", "with", "you",
    ];
    let mut all = Vec::new();
    let mut word = String::new();
    let mut end = |word: &mut String| {
        if !word.is_empty() && !SAY_NOTHING.contains(&word.as_str()) {
            all.push(stem(word));
        }
        word.clear();
    };
    let mut before = ' ';
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() {
            let starts = c.is_uppercase()
                && (before.is_lowercase()
                    || before.is_uppercase() && chars.peek().is_some_and(|next| next.is_lowercase()));
            if starts {
                end(&mut word);
            }
            word.extend(c.to_lowercase());
        } else if c != '\'' {
            end(&mut word);
        }
        before = c;
    }
    end(&mut word);
    all
}

/// Without the endings that tell `rewinding`, `rewinds` and `rewind` apart.
fn stem(word: &str) -> String {
    let mut word = word;
    for ending in ["ing", "ed", "es", "s"] {
        if let Some(short) = word.strip_suffix(ending)
            && short.len() >= 3
            && !(ending == "s" && short.ends_with(['s', 'u', 'i']))
        {
            word = short;
            break;
        }
    }
    // "moving" and "move", "stopped" and "stop".
    let mut chars: Vec<char> = word.chars().collect();
    if chars.len() > 3 && chars.last() == Some(&'e') {
        chars.pop();
    }
    if let [.., a, b] = chars[..]
        && chars.len() > 3
        && a == b
        && !"aeiouls".contains(a)
    {
        chars.pop();
    }
    chars.into_iter().collect()
}

impl Docs {
    fn read_from(files: &[(Part, PathBuf)], fingerprint: u64) -> Self {
        let mut passages = Vec::new();
        let mut aliases = HashMap::new();
        for (part, file) in files {
            let Ok(text) = std::fs::read_to_string(file) else {
                continue;
            };
            match part {
                Part::Guide => guide::read(file, &text, &mut passages),
                Part::Rust => api::read_rust(file, &text, &mut passages, &mut aliases),
                Part::Cpp => api::read_cpp(file, &text, &mut passages),
            }
        }
        for passage in passages.iter_mut().filter(|p| p.part == Part::Rust) {
            let name = passage.owner.as_ref().unwrap_or(&passage.at);
            if let Some(alias) = aliases.get(name) {
                let rest = passage.at.strip_prefix(name.as_str()).unwrap_or_default();
                passage.title = format!("{alias}{rest} ({})", passage.at);
            }
        }
        let mut words_of = HashMap::<String, Vec<(u32, f32)>>::new();
        for (i, passage) in passages.iter().enumerate() {
            for (word, weight) in passage.weights() {
                words_of.entry(word).or_default().push((i as u32, weight));
            }
        }
        Self {
            passages,
            words: words_of,
            fingerprint,
        }
    }

    /// The passages that fit best, the best first.
    fn search(&self, query: &str, within: &[Part]) -> Vec<usize> {
        let mut asked = words(query);
        asked.sort();
        asked.dedup();
        if asked.is_empty() {
            return Vec::new();
        }
        let all = self.passages.len() as f32;
        // The score, and how much of the question is there.
        let mut scores = HashMap::<u32, (f32, f32)>::new();
        let rare = |word: &String| {
            let there = self.words.get(word).map_or(0, Vec::len) as f32;
            (1.0 + all / (1.0 + there)).ln()
        };
        let whole: f32 = asked.iter().map(rare).sum();
        for word in &asked {
            let rare = rare(word);
            // The best of the word itself and the longer ones it begins
            // (`path` in `pathfinding`), which say less.
            let mut there = HashMap::<u32, f32>::new();
            let longer = self
                .words
                .iter()
                .filter(|(w, _)| word.len() >= 4 && w.starts_with(word));
            let longer = longer.filter(|(w, _)| *w != word).map(|(_, there)| (there, 0.5));
            for (passages, part) in self.words.get(word).map(|there| (there, 1.0)).into_iter().chain(longer) {
                for &(i, weight) in passages {
                    let best = there.entry(i).or_default();
                    *best = best.max(weight * part);
                }
            }
            for (i, weight) in there {
                let score = scores.entry(i).or_default();
                score.0 += rare * weight;
                score.1 += rare / whole;
            }
        }
        let name = query.trim().trim_end_matches("()").to_lowercase();
        let mut found: Vec<(usize, f32)> = scores
            .into_iter()
            .map(|(i, (score, share))| (i as usize, score * share * share))
            .filter(|&(i, _)| within.contains(&self.passages[i].part))
            .map(|(i, score)| {
                let passage = &self.passages[i];
                // The very name that was asked for.
                let is_name = |of: &str| of == name || of.rsplit("::").next() == Some(name.as_str());
                let title = passage.title.to_lowercase();
                let named =
                    is_name(&passage.at.to_lowercase()) || is_name(title.split(" (").next().unwrap_or_default());
                let score = score * passage.kind_weight();
                (i, if named { score * 4.0 + 10.0 } else { score })
            })
            .collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        // Without what fits far worse than the best.
        let least = found.first().map_or(0.0, |best| best.1 * 0.12);
        // One build of an item for each platform is one item.
        let mut seen = HashSet::new();
        found
            .into_iter()
            .take_while(|f| f.1 >= least)
            .map(|f| f.0)
            .filter(|&i| seen.insert((self.passages[i].part, &self.passages[i].at)))
            .collect()
    }

    fn read(&self, at: &str) -> Result<Value, String> {
        let at = at.trim().trim_end_matches("()");
        let at = at.strip_prefix("https://ponko.dev/").unwrap_or(at).replace(".html", "");
        if at == "guide" || at == "guide/" {
            let chapters = self
                .passages
                .iter()
                .filter(|p| p.part == Part::Guide && !p.at.contains('#'));
            let chapters: Vec<Value> = chapters.map(|p| json!({ "at": p.at, "title": p.title })).collect();
            return Ok(json!({ "chapters": chapters }));
        }
        if at.starts_with("guide/") {
            return self.read_guide(&at);
        }
        // `d3::UiPanel` is found by its own name too.
        let same = |p: &&Passage| {
            p.part != Part::Guide
                && (p.at == at
                    || p.title.split(" (").next() == Some(at.as_str())
                    || p.at.ends_with(&at) && p.at[..p.at.len() - at.len()].ends_with("::"))
        };
        let mut there: Vec<&Passage> = self.passages.iter().filter(same).collect();
        if there.iter().any(|p| p.at == at) {
            there.retain(|p| p.at == at);
        }
        if there.is_empty() {
            let mut similar = self.search(&at, &[Part::Rust, Part::Cpp]);
            if similar.is_empty() {
                similar = self.search(&at, &[Part::Guide]);
            }
            let similar: Vec<&str> = similar.iter().take(5).map(|&i| self.passages[i].at.as_str()).collect();
            return Err(match similar[..] {
                [] => format!("nothing is called `{at}`: `search_docs` finds what there is"),
                _ => format!("nothing is called `{at}`; there is {}", similar.join(", ")),
            });
        }
        let mut left = LONGEST;
        let mut items = Vec::new();
        for item in there.iter().take(4) {
            let mut value = json!({
                "at": item.at,
                "title": item.title,
                "in": item.part.name(),
                "signature": item.signature,
                "text": cut(&item.text, left),
                "source": item.source(),
            });
            left = left.saturating_sub(item.text.len()).max(1_000);
            let members = self
                .passages
                .iter()
                .filter(|p| p.part == item.part && p.owner.as_deref() == Some(item.at.as_str()));
            let members: Vec<String> = members
                .map(|p| match first_sentence(&p.text) {
                    about if about.is_empty() => p.signature.clone(),
                    about => format!("{} // {about}", p.signature),
                })
                .collect();
            if !members.is_empty() {
                let mut room = LONGEST;
                let all = members.len();
                let kept: Vec<String> = members
                    .into_iter()
                    .take_while(|m| {
                        room = room.saturating_sub(m.len());
                        room > 0
                    })
                    .collect();
                if kept.len() < all {
                    value["more_members"] = json!(all - kept.len());
                }
                value["members"] = json!(kept);
            }
            items.push(value);
        }
        Ok(json!({ "items": items }))
    }

    /// A section with the ones below it.
    fn read_guide(&self, at: &str) -> Result<Value, String> {
        let guide = || self.passages.iter().filter(|p| p.part == Part::Guide);
        let Some(first) = guide().position(|p| p.at == at) else {
            let chapter = at.split('#').next().unwrap_or(at);
            let there: Vec<&str> = guide()
                .filter(|p| p.at.split('#').next() == Some(chapter))
                .map(|p| p.at.as_str())
                .collect();
            return Err(match there[..] {
                [] => format!("the guide has no chapter `{at}`; `read_docs` with `guide` lists them"),
                _ => format!("no section `{at}`; there is {}", there.join(", ")),
            });
        };
        let mut sections = guide().skip(first);
        let top = sections.next().expect("found just above");
        let mut text = top.text.clone();
        let mut left_out = Vec::new();
        for below in sections.take_while(|p| p.title.starts_with(&format!("{} > ", top.title))) {
            if left_out.is_empty() && text.len() + below.text.len() < LONGEST {
                let heading = below.title.rsplit(" > ").next().unwrap_or_default();
                text += &format!("\n\n## {heading}\n\n{}", below.text);
            } else {
                left_out.push(below.at.as_str());
            }
        }
        let mut answer = json!({
            "at": top.at,
            "title": top.title,
            "text": cut(&text, LONGEST),
            "url": top.url(),
        });
        if !left_out.is_empty() {
            answer["more"] = json!(left_out);
        }
        Ok(answer)
    }
}

impl Passage {
    /// How often this kind of passage is what somebody looks for.
    fn kind_weight(&self) -> f32 {
        let function = || self.signature.contains('(') && !self.signature.starts_with(char::is_uppercase);
        match self.part {
            // Reports about the engine rather than how to use it.
            Part::Guide
                if [
                    "maturity",
                    "test-coverage",
                    "comparison",
                    "performance",
                    "contributing",
                    "render-tests",
                ]
                .iter()
                .any(|chapter| self.at["guide/".len()..].split('#').next() == Some(*chapter)) =>
            {
                0.5
            }
            Part::Guide => 1.2,
            // A field or a variant.
            _ if self.owner.is_some() && !function() => 0.6,
            _ => 1.0,
        }
    }

    /// Each word of it, with how much it says about the passage.
    fn weights(&self) -> HashMap<String, f32> {
        let mut weights = HashMap::<String, f32>::new();
        let text = words(&self.text);
        // Often is better than once, up to a point; long texts have more of
        // everything.
        let long = 0.5 + text.len() as f32 / 150.0;
        for word in text {
            *weights.entry(word).or_default() += 1.0;
        }
        for times in weights.values_mut() {
            *times /= *times + long;
        }
        for word in words(&self.signature).into_iter().collect::<HashSet<_>>() {
            *weights.entry(word).or_default() += 0.4;
        }
        // Of a guide's title the last heading counts most.
        let last = self.title.rsplit(" > ").next().unwrap_or_default();
        let last: HashSet<String> = words(last).into_iter().collect();
        let share = 3.0 / (1.0 + last.len() as f32);
        for word in words(&self.title).into_iter().collect::<HashSet<_>>() {
            let weight = if last.contains(&word) { 0.5 + share } else { 0.5 };
            *weights.entry(word).or_default() += weight;
        }
        weights
    }

    fn url(&self) -> String {
        match self.at.split_once('#') {
            Some((chapter, heading)) => format!("https://ponko.dev/{chapter}.html#{heading}"),
            None => format!("https://ponko.dev/{}.html", self.at),
        }
    }

    fn source(&self) -> String {
        format!("{}:{}", self.file.display(), self.line)
    }

    /// As a result of a search for `asked`.
    fn short(&self, asked: &[String]) -> Value {
        let mut short = json!({ "at": self.at, "in": self.part.name(), "text": self.excerpt(asked) });
        if self.title != self.at {
            short["title"] = json!(self.title);
        }
        if self.part == Part::Guide {
            short["url"] = json!(self.url());
        } else {
            short["signature"] = json!(self.signature);
            short["source"] = json!(self.source());
        }
        short
    }

    /// The paragraph that has the most of what was asked for.
    fn excerpt(&self, asked: &[String]) -> String {
        let mut code = false;
        let paragraphs = self.text.split("\n\n").filter(|paragraph| {
            let inside = code;
            code ^= paragraph.lines().filter(|l| l.trim_start().starts_with("```")).count() % 2 == 1;
            !inside && !paragraph.trim_start().starts_with(['`', '<', '>', '!', '|']) && !paragraph.trim().is_empty()
        });
        let mut best = (0, "");
        for paragraph in paragraphs {
            let paragraph = paragraph.split("```").next().unwrap_or_default();
            let there: HashSet<String> = words(paragraph).into_iter().collect();
            let hits = 1 + asked.iter().filter(|word| there.contains(*word)).count();
            if hits > best.0 {
                best = (hits, paragraph);
            }
        }
        // A section that is a table or an example alone.
        let best = if best.1.is_empty() { &self.text } else { best.1 };
        cut(&best.split_whitespace().collect::<Vec<_>>().join(" "), EXCERPT)
    }
}

/// The start of a text, with "…" if that isn't all.
fn cut(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_string();
    }
    let end = (0..=most).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    let end = text[..end].rfind(char::is_whitespace).unwrap_or(end);
    format!("{}…", &text[..end])
}

fn first_sentence(text: &str) -> String {
    let paragraph = text.split("\n\n").next().unwrap_or_default();
    let line = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.find(". ") {
        Some(end) => cut(&line[..=end], 160),
        None => cut(&line, 160),
    }
}

#[cfg(test)]
mod tests;
