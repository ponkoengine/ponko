//! The control endpoint for programs that aren't games: the way in that
//! `ponko-mcp` and scripts use, with methods of the program's own. The editor
//! has one.
//!
//! **Maturity: experimental**, from the guide chapter `control.md`. Game: none.
//! Tests: `tests/endpoint.rs`. Platforms: Linux, Windows, macOS. Known limits:
//! no web, no binding for C and C++.
//!
//! A game doesn't need this: its endpoint is
//! [`Game::control_endpoint`](crate::game::Game::control_endpoint), and its
//! own methods are added with
//! [`Game::control_method`](crate::game::Game::control_method). The protocol,
//! the token and the registry file are the same here; only the requests go to
//! the program, which answers them when it has time.
//!
//! ```no_run
//! use ponko::endpoint::{About, Endpoint};
//! use serde_json::json;
//!
//! let about = About { name: "Map maker".into(), kind: "tool".into(), ..About::default() };
//! let endpoint = Endpoint::open(&about, "the map maker", || {})?;
//! loop {
//!     while let Some(asked) = endpoint.next() {
//!         let answer = match asked.method() {
//!             "info" => Ok(json!({ "maps": 3 })),
//!             other => Err(format!("unknown method `{other}`")),
//!         };
//!         asked.answer(answer);
//!     }
//!     std::thread::sleep(std::time::Duration::from_millis(10));
//! }
//! # #[allow(unreachable_code)]
//! # Ok::<(), std::io::Error>(())
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use serde_json::{Value, json};

use super::query::{self, Condition, FieldPath, FieldStats};
use super::{
    AUTH_TIMEOUT, Control, Host, Request, check_below, check_tool_path, claim_new_file, make_folders, put_all,
    random_token, register,
};

pub use super::page::Page;

/// What the registry file says of the program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    /// What it is called.
    pub name: String,
    /// What it is: `editor`. A game's is `game`.
    pub kind: String,
    /// Whether it has no window.
    pub headless: bool,
    /// The folder it works on; the one it was started in, without one.
    pub folder: Option<PathBuf>,
}

impl About {
    fn json(&self) -> Value {
        json!({
            "name": self.name,
            "kind": self.kind,
            "headless": self.headless,
            "cwd": self.folder.clone().or_else(|| std::env::current_dir().ok()),
        })
    }
}

/// An open endpoint. Dropping it closes it, and removes its registry file.
pub struct Endpoint {
    control: Control,
    about: About,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = (&self.about, self.port(), self.connections());
        write!(f, "Endpoint{shown:?}")
    }
}

impl Endpoint {
    /// Opens an endpoint on a free port of this computer. `who` is what
    /// messages call the program: "the editor". `wake` is called, on another
    /// thread, whenever there may be something to do.
    ///
    /// # Errors
    /// When no port can be opened, as on the web.
    pub fn open(about: &About, who: &'static str, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Self> {
        let host = Host {
            who,
            logs: false,
            wake: Some(Box::new(wake)),
            trusted: AtomicUsize::new(0),
        };
        Ok(Self {
            control: Control::serve(about.json(), Arc::new(host), AUTH_TIMEOUT)?,
            about: about.clone(),
        })
    }

    /// The next request that waits, if one does. One that nobody waits for
    /// any more is passed over.
    pub fn next(&self) -> Option<Asked> {
        self.first(None)
    }

    /// The next request, waiting for one up to `timeout`.
    pub fn wait(&self, timeout: Duration) -> Option<Asked> {
        let first = self.control.requests.recv_timeout(timeout).ok()?;
        self.first(Some(first))
    }

    fn first(&self, first: Option<Request>) -> Option<Asked> {
        let waiting = std::iter::from_fn(|| self.control.requests.try_recv().ok());
        let Request {
            method, params, reply, ..
        } = first.into_iter().chain(waiting).find(|request| request.turn.take())?;
        Some(Asked { method, params, reply })
    }

    /// How many programs are connected and have shown the token.
    pub fn connections(&self) -> usize {
        self.control.host.trusted.load(Ordering::Acquire)
    }

    /// The port it listens on.
    pub fn port(&self) -> u16 {
        self.control.addr.port()
    }

    /// The file that says how it is reached; `None` if it couldn't be
    /// written.
    pub fn file(&self) -> Option<&Path> {
        self.control.registry_file.as_deref()
    }

    /// Says something else of the program from now on.
    pub fn say(&mut self, about: &About) {
        if self.about == *about {
            return;
        }
        self.about = about.clone();
        put_all(&mut self.control.info, about.json());
        self.control.registry_file = register(self.control.addr.port(), &self.control.info);
    }
}

/// A request that waits for its answer. Dropped without one, its sender
/// hears that the program is shutting down.
#[derive(Debug)]
pub struct Asked {
    method: String,
    params: Value,
    reply: Sender<Result<Value, String>>,
}

impl Asked {
    /// What is asked for: `entity.get`.
    pub fn method(&self) -> &str {
        &self.method
    }

    /// Its `params`, `null` without any.
    pub fn params(&self) -> &Value {
        &self.params
    }

    /// Answers it, with a result or why there is none.
    pub fn answer(self, answer: Result<Value, String>) {
        // Its sender may have hung up.
        let _ = self.reply.send(answer);
    }
}

/// Which entities a request asks for, with the `with` and `where` of
/// `entities.list`: `["Health"]` and `["Health.current < 5"]`.
///
/// ```
/// use ponko::endpoint::Search;
/// use serde_json::json;
///
/// let search = Search::of(&json!({ "with": ["Door"], "where": ["Health.current < 5"] }))?;
/// assert!(search.components().eq(["Door", "Health"]));
/// let crab = json!({ "Health": { "current": 3 }, "Door": {} });
/// assert!(search.finds(|component| crab.get(component).cloned()));
/// # Ok::<(), String>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct Search {
    with: Vec<String>,
    conditions: Vec<Condition>,
}

impl Search {
    /// From a request's `with` and `where`.
    ///
    /// # Errors
    /// Says which of them can't be read.
    pub fn of(params: &Value) -> Result<Self, String> {
        Ok(Self {
            with: query::list(params, "with", |name| Ok(name.to_string()))?,
            conditions: query::list(params, "where", Condition::parse)?,
        })
    }

    /// The components it names, to check that there are such.
    pub fn components(&self) -> impl Iterator<Item = &str> {
        let asked = self.conditions.iter().map(|c| c.path.component.as_str());
        self.with.iter().map(String::as_str).chain(asked)
    }

    /// Whether an entity is one of them. `component` gives the JSON of one
    /// of its components.
    pub fn finds(&self, component: impl Fn(&str) -> Option<Value>) -> bool {
        self.with.iter().all(|name| component(name).is_some())
            && (self.conditions.iter()).all(|c| component(&c.path.component).is_some_and(|value| c.holds(&value)))
    }
}

/// What `entities.stats` answers: how many there are, and for each of the
/// `fields` the smallest, largest and mean number, or how often each word.
#[derive(Default)]
pub struct Stats {
    count: u64,
    fields: Vec<(FieldPath, FieldStats)>,
}

impl std::fmt::Debug for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Stats({})", self.answer())
    }
}

impl Stats {
    /// Of a request's `fields`.
    ///
    /// # Errors
    /// Says which of them can't be read.
    pub fn of(params: &Value) -> Result<Self, String> {
        let fields = query::list(params, "fields", FieldPath::parse)?;
        Ok(Self {
            count: 0,
            fields: fields.into_iter().map(|path| (path, FieldStats::default())).collect(),
        })
    }

    /// The components it reads.
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.fields.iter().map(|(path, _)| path.component.as_str())
    }

    /// Counts one more entity that has all of them.
    pub fn add(&mut self, component: impl Fn(&str) -> Option<Value>) {
        if self.components().any(|name| component(name).is_none()) {
            return;
        }
        self.count += 1;
        for (path, stats) in &mut self.fields {
            let whole = component(&path.component);
            if let Some(value) = whole.as_ref().and_then(|whole| path.get(whole)) {
                stats.add(value);
            }
        }
    }

    /// The answer.
    pub fn answer(&self) -> Value {
        let of = |(path, stats): &(FieldPath, FieldStats)| (path.text().to_string(), stats.to_json());
        let fields: serde_json::Map<String, Value> = self.fields.iter().map(of).collect();
        json!({ "count": self.count, "fields": fields })
    }
}

/// The file that a request means with `path`, in `folder`: only plain names
/// that end in `.{extension}` and stay in it, links included.
///
/// # Errors
/// Says what is wrong with the path.
pub fn file_in(folder: &Path, path: &str, extension: &str) -> Result<PathBuf, String> {
    check_tool_path(path, extension)?;
    let file = folder.join(path);
    check_below(folder, &file)?;
    Ok(file)
}

/// A new, empty file for a request that wants a picture or the like: `path`
/// in `folder`, or one in the system's folder for temporary files.
///
/// # Errors
/// If the path isn't in the folder, or there is such a file.
pub fn new_file(folder: &Path, path: Option<&str>, extension: &str) -> Result<PathBuf, String> {
    let Some(path) = path else {
        let random = random_token().map_err(|e| e.to_string())?;
        let name = format!("ponko-{}-{}.{extension}", std::process::id(), &random[..16]);
        let file = std::env::temp_dir().join(name);
        claim_new_file(&file, "try again")?;
        return Ok(file);
    };
    let file = file_in(folder, path, extension)?;
    make_folders(folder, &file, |dir| std::fs::create_dir_all(dir))?;
    claim_new_file(&file, "leave out `path` for a temp file")?;
    Ok(file)
}
