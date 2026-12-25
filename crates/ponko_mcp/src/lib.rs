//! `ponko-mcp`: a [Model Context Protocol](https://modelcontextprotocol.io)
//! server that lets AI agents inspect and drive running Ponko games.
//!
//! Agents launch it over stdio. It finds games through the instance registry
//! (`~/.ponko/instances`) that every game with the control endpoint on
//! writes to, and talks to each game's endpoint over localhost TCP. Every
//! tool takes an `instance`, so several agents, each with its own
//! `ponko-mcp`, can work with several games at once.
//!
//! The protocol logic is in [`Server::handle`], which maps one JSON-RPC
//! message to its reply, so it can be tested without stdio.
//!
//! ## Quickstart
//!
//! Install the binary and register it with an agent:
//!
//! ```sh
//! cargo install ponko_mcp
//! claude mcp add ponko -- ponko-mcp            # Claude Code
//! claude mcp add ponko-view -- ponko-mcp --read-only
//! ```
//!
//! The endpoint is off by default: a game turns it on with
//! `Game::control_endpoint(true)`, or a debug build with `PONKO_CONTROL=1`
//! (see the guide's
//! [control endpoint](https://ponko.dev/guide/control.html) chapter). The same
//! server as a library, answering a JSON-RPC message without stdio:
//!
//! ```
//! use ponko_mcp::{Config, JsonValue, Server, json};
//!
//! let mut server = Server::new(Config::from_env());
//! let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
//!                    "params": { "protocolVersion": "2025-06-18" } });
//! let reply: JsonValue = server.handle(&init).unwrap();
//! assert_eq!(reply["result"]["serverInfo"]["name"], "ponko-mcp");
//! ```
//!
//! [`serve_stdio`] runs that loop over stdin and stdout, as the binary does.
//! The guide's [AI agents chapter](https://ponko.dev/guide/agents.html) lists
//! every tool and how agents use them.

#![deny(missing_docs)]

mod arguments;
mod calls;
mod capabilities;
mod docs;
mod launches;

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use calls::Call;
use launches::{Launch, Launches};

/// Builds a [`JsonValue`] from JSON-like syntax: `serde_json`'s `json!`
/// macro, so a request can be written without depending on `serde_json`.
pub use serde_json::json;

/// A JSON value: a JSON-RPC message for [`Server::handle`], or its reply.
///
/// It is `serde_json::Value` itself under a name that comes with this crate,
/// so values pass to and from `serde_json` code unchanged. The `serde_json`
/// behind it follows the compatibility promise for re-exported crates
/// (STABILITY.md in the engine's repository).
pub type JsonValue = Value;

/// A JSON object (the members of a [`JsonValue::Object`]):
/// `serde_json::Map<String, serde_json::Value>` itself, see [`JsonValue`].
pub type JsonMap = Map<String, Value>;

/// MCP protocol versions this server speaks, newest first.
const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// The engine feature that lets a release build honor `PONKO_CONTROL`;
/// `launch` turns it on for the release builds it makes, through the game's
/// own name for the engine dependency (see [`control_env_feature`]).
const CONTROL_ENV: &str = "control-env";
/// The start of what a release build without that feature prints when
/// `PONKO_CONTROL` is set (the engine's `ENV_CONTROL_IGNORED`).
const CONTROL_ENV_IGNORED: &str = "ponko: PONKO_CONTROL is ignored";

/// How long to wait for a TCP connection to an instance.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// How long the game may leave a single call waiting, unless the tool has a
/// `timeout_secs`.
const CALL_WAIT: Duration = Duration::from_secs(30);
/// How long a call that cleans up after a timeout waits to hear that it did.
const LATE_WAIT: Duration = Duration::from_secs(2);

/// Where games register: `$PONKO_INSTANCES_DIR`, else `~/.ponko/instances`
/// (`%LOCALAPPDATA%\ponko\instances` on Windows). Matches the engine.
///
/// ```
/// let dir = ponko_mcp::default_instances_dir();
/// assert!(dir.is_none_or(|d| d.ends_with("instances") || std::env::var_os("PONKO_INSTANCES_DIR").is_some()));
/// ```
pub fn default_instances_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("PONKO_INSTANCES_DIR") {
        return Some(PathBuf::from(dir));
    }
    ponko_home().map(|h| h.join("instances"))
}

/// `~/.ponko` (`%LOCALAPPDATA%\ponko` on Windows).
fn ponko_home() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("ponko"))
    } else {
        std::env::var_os("HOME").map(|d| PathBuf::from(d).join(".ponko"))
    }
}

/// The feature to add to a release `cargo build` or `cargo run` in `cwd`
/// (of `package`, else the package `cwd` is in) so the game honors
/// `PONKO_CONTROL`: `<dependency>/control-env`, where `<dependency>` is the
/// package's name for its `ponko` dependency (`engine` for
/// `engine = { package = "ponko", ... }`). `None` when the package has no
/// direct, normal (not dev- or build-) `ponko` dependency, or `cargo
/// metadata` fails or takes longer than 30 seconds: the build then
/// gets no extra feature, and a release game started from it ignores
/// `PONKO_CONTROL` unless it turns the endpoint on itself.
///
/// ```no_run
/// let feature = ponko_mcp::control_env_feature(std::path::Path::new("."), None);
/// assert_eq!(feature.as_deref(), Some("ponko/control-env")); // in the engine's own folder
/// ```
pub fn control_env_feature(cwd: &Path, package: Option<&str>) -> Option<String> {
    let metadata = cargo_metadata(cwd, &["--no-deps"])?;
    control_env_feature_in(&metadata, &cwd.canonicalize().ok()?, package)
}

/// What `cargo metadata` says in `cwd`.
fn cargo_metadata(cwd: &Path, args: &[&str]) -> Option<Value> {
    let mut child = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["metadata", "--format-version", "1"])
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Read on a thread, so a large reply can't fill the pipe while we wait.
    // Its result comes over a channel, never by joining it: a process cargo
    // started could keep the pipe open, and the read with it.
    let mut stdout = child.stdout.take()?;
    let (sent, output) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = sent.send(std::io::Read::read_to_end(&mut stdout, &mut out).map(|_| out));
    });
    // cargo gets all but the last second; its output, the rest.
    let started = Instant::now();
    let deadline = started + METADATA_TIMEOUT - Duration::from_secs(1);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(Some(_)) => return None,
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    // cargo is done; what it wrote is in the pipe already.
    let left = (started + METADATA_TIMEOUT).saturating_duration_since(Instant::now());
    let out = output.recv_timeout(left).ok()?.ok()?;
    serde_json::from_slice(&out).ok()
}

/// How long [`cargo_metadata`] waits for cargo and its output, at most.
const METADATA_TIMEOUT: Duration = Duration::from_secs(30);

/// [`control_env_feature`] from `cargo metadata` output.
fn control_env_feature_in(metadata: &Value, cwd: &Path, package: Option<&str>) -> Option<String> {
    let packages = metadata["packages"].as_array()?;
    let dir = |p: &Value| {
        p["manifest_path"]
            .as_str()
            .and_then(|m| Path::new(m).parent())
            .map(Path::to_path_buf)
    };
    let chosen = match package {
        Some(name) => packages.iter().find(|p| p["name"] == name),
        // The package whose folder `cwd` is in, the innermost one: what
        // `cargo run` without `-p` builds.
        None => packages
            .iter()
            .filter_map(|p| Some((p, dir(p)?)))
            .filter(|(_, d)| cwd.starts_with(d.canonicalize().as_deref().unwrap_or(d)))
            .max_by_key(|(_, d)| d.components().count())
            .map(|(p, _)| p)
            .or_else(|| (packages.len() == 1).then(|| &packages[0])),
    }?;
    if chosen["name"] == "ponko" {
        return Some(format!("ponko/{CONTROL_ENV}"));
    }
    let dep = chosen["dependencies"]
        .as_array()?
        .iter()
        .find(|d| d["name"] == "ponko" && d["kind"].is_null())?;
    let name = dep["rename"].as_str().or_else(|| dep["name"].as_str())?;
    Some(format!("{name}/{CONTROL_ENV}"))
}

/// The `--features` of a `cargo run` that `launch` makes: the caller's, plus
/// `control_env` (from [`control_env_feature`]) for a release build unless
/// the caller already turns on some `control-env`.
fn launch_features<'a>(args: &'a Value, control_env: Option<&'a str>) -> Vec<&'a str> {
    let mut list: Vec<&str> = args["features"]
        .as_array()
        .map(|f| f.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let has_it = list
        .iter()
        .any(|f| *f == CONTROL_ENV || f.ends_with(&format!("/{CONTROL_ENV}")));
    if let Some(feature) = control_env
        && !has_it
    {
        list.push(feature);
    }
    list
}

/// Server settings.
///
/// ```
/// let mut config = ponko_mcp::Config::from_env();
/// config.read_only = true; // only tools that don't change games
/// ```
#[derive(Debug, Clone)]
pub struct Config {
    /// Where to look for running instances.
    pub instances_dir: PathBuf,
    /// Where `launch` writes game logs.
    pub logs_dir: PathBuf,
    /// Hide every tool that changes a game (spawn, set, step, launch, ...).
    pub read_only: bool,
}

impl Config {
    /// The default directories, writable tools on.
    pub fn from_env() -> Self {
        let home = ponko_home().unwrap_or_else(|| std::env::temp_dir().join("ponko"));
        Self {
            instances_dir: default_instances_dir().unwrap_or_else(|| home.join("instances")),
            logs_dir: home.join("logs"),
            read_only: false,
        }
    }
}

/// One running game, from its registry file.
#[derive(Debug, Clone)]
struct Instance {
    info: Value,
    file: PathBuf,
    /// Where its connection is kept between calls.
    connections: Connections,
    /// If this server started it, for a word about its end.
    launch: Option<Arc<Launch>>,
}

impl Instance {
    fn name(&self) -> &str {
        self.info["name"].as_str().unwrap_or("")
    }
    /// What it is: a `game`, or the `editor`.
    fn kind(&self) -> &str {
        self.info["kind"].as_str().unwrap_or("game")
    }
    /// Whether `tool` is for one like this. An editor is asked what it has;
    /// a game may have more of its engine turned off, and says so itself.
    fn has(&self, tool: &str) -> bool {
        let needs = tool_methods(tool).unwrap_or(&[]);
        if self.kind() != "editor" {
            return !EDITOR_TOOLS.contains(&tool);
        }
        if tool == "call_game_method" {
            return false;
        }
        let Ok(methods) = self.call_within("methods", json!({}), Duration::from_secs(5)) else {
            return true; // It says what is wrong when it is asked.
        };
        let methods = methods.as_array().cloned().unwrap_or_default();
        needs.iter().all(|need| methods.iter().any(|m| m["name"] == *need))
    }
    fn pid(&self) -> u64 {
        self.info["pid"].as_u64().unwrap_or(0)
    }
    /// `<pid>-<port>`: unique even when one process runs several games.
    fn id(&self) -> String {
        format!("{}-{}", self.pid(), self.port())
    }
    fn port(&self) -> u16 {
        self.info["port"].as_u64().unwrap_or(0) as u16
    }
    fn addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port()))
    }
    /// The registry entry without the token: what agents get to see.
    fn public(&self) -> Value {
        let mut v = self.info.clone();
        if let Some(o) = v.as_object_mut() {
            o.remove("token");
            o.insert("id".into(), json!(self.id()));
            o.insert("kind".into(), json!(self.kind()));
        }
        v
    }

    /// Which connection is this game's: a restarted game registers with
    /// another port and token, so it never gets its old one's.
    fn connection_key(&self) -> ConnectionKey {
        (self.port(), self.info["token"].as_str().unwrap_or("").to_string())
    }

    /// Sends one request and waits for its reply, on the connection kept
    /// from the last call when it is still open.
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.call_within(method, params, CALL_WAIT)
    }

    /// [`call`](Self::call), waiting until `deadline` through a long tick or
    /// frame of the game.
    fn call_until(&self, method: &str, params: Value, deadline: Instant) -> Result<Value, String> {
        // One that is carried out at once has the time for it.
        let left = deadline.saturating_duration_since(Instant::now());
        self.call_within(method, params, left.max(Duration::from_secs(1)))
    }

    fn call_within(&self, method: &str, params: Value, wait: Duration) -> Result<Value, String> {
        self.send(json!({ "method": method, "params": params }), wait)
    }

    /// Something that must happen, after the long tick that the game is in if
    /// it is in one: an error says that it is still to come.
    fn call_even_late(&self, method: &str, params: Value) -> Result<Value, String> {
        self.send(
            json!({ "method": method, "params": params, "even_late": true }),
            LATE_WAIT,
        )
    }

    fn send(&self, mut msg: Value, wait: Duration) -> Result<Value, String> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        msg["id"] = json!(id);
        msg["token"] = self.info["token"].clone();
        msg["wait_secs"] = json!(wait.as_secs_f64());
        let request = format!("{msg}\n");
        let unreachable = |e: String| {
            (self.launch.as_ref().and_then(|l| l.why_gone()))
                .unwrap_or_else(|| format!("instance `{}` is not reachable: {e}", self.name()))
        };
        let key = self.connection_key();
        let kept = self.connections.take(&key).filter(Connection::is_open);
        let reused = kept.is_some();
        let mut connection = match kept {
            Some(c) => c,
            None => Connection::open(self.addr()).map_err(|e| unreachable(e.to_string()))?,
        };
        // The game answers a call that it had begun by then a little later.
        let patience = wait.saturating_mul(2).saturating_add(Duration::from_secs(5));
        let reply = match connection.exchange(&request, id, patience) {
            // A kept connection the game closed before it read the request
            // (it served only one, say): the request never arrived, so it
            // is sent once more, on a new connection.
            Err(Failure::Closed(_)) if reused => {
                connection = Connection::open(self.addr()).map_err(|e| unreachable(e.to_string()))?;
                connection.exchange(&request, id, patience)
            }
            reply => reply,
        };
        // On any failure the connection is dropped, so a late reply can't
        // be taken for the next call's.
        let reply = reply.map_err(|f| match f {
            Failure::Closed(e) => unreachable(e.to_string()),
            Failure::Refused(e) | Failure::Bad(e) => e,
        })?;
        self.connections.put(key, connection);
        match reply.get("error") {
            Some(e) => Err(e.as_str().unwrap_or("unknown error").to_string()),
            None => Ok(reply["result"].clone()),
        }
    }
}

/// A game's connection key: its port and token.
type ConnectionKey = (u16, String);

/// Open connections to games, one per game, kept between calls: a call
/// costs a round trip, not a new connection and its token check.
#[derive(Debug, Clone, Default)]
struct Connections(Arc<Mutex<HashMap<ConnectionKey, Connection>>>);

impl Connections {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<ConnectionKey, Connection>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The kept connection, taken out while a call uses it.
    fn take(&self, key: &ConnectionKey) -> Option<Connection> {
        self.map().remove(key)
    }

    fn put(&self, key: ConnectionKey, connection: Connection) {
        self.map().insert(key, connection);
    }

    /// Whether the connection kept for `key` is still open.
    fn has_open(&self, key: &ConnectionKey) -> bool {
        self.map().get(key).is_some_and(Connection::is_open)
    }

    /// Closes the connections to games that are gone.
    fn keep_only(&self, running: &[Instance]) {
        self.map()
            .retain(|key, _| running.iter().any(|i| i.connection_key() == *key));
    }
}

/// How a request failed.
enum Failure {
    /// The connection was closed before any of the reply came back.
    Closed(std::io::Error),
    /// The game hung up with an error for the whole connection (too many
    /// connections, a wrong token).
    Refused(String),
    /// Anything else: a timeout, a cut-off or malformed reply.
    Bad(String),
}

/// One connection to a game's control endpoint.
#[derive(Debug)]
struct Connection {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl Connection {
    fn open(addr: SocketAddr) -> std::io::Result<Self> {
        let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
        // Requests are single writes that need an answer before the next:
        // nothing to gain from holding them back.
        stream.set_nodelay(true)?;
        Ok(Self {
            writer: stream.try_clone()?,
            reader: BufReader::new(stream),
        })
    }

    /// Whether the game still has this connection open and nothing unasked
    /// for is waiting on it. Looks without waiting.
    fn is_open(&self) -> bool {
        if !self.reader.buffer().is_empty() {
            return false;
        }
        let stream = self.reader.get_ref();
        if stream.set_nonblocking(true).is_err() {
            return false;
        }
        let waiting = matches!(stream.peek(&mut [0u8; 1]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock);
        stream.set_nonblocking(false).is_ok() && waiting
    }

    /// Writes `request` (one line) and reads the reply with `id`, which may
    /// take as long as `patience`.
    fn exchange(&mut self, request: &str, id: u64, patience: Duration) -> Result<Value, Failure> {
        use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, UnexpectedEof};
        let stream = self.reader.get_ref();
        stream.set_read_timeout(Some(patience)).map_err(Failure::Closed)?;
        self.writer.write_all(request.as_bytes()).map_err(Failure::Closed)?;
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => return Err(Failure::Closed(UnexpectedEof.into())),
            Err(e) if line.is_empty() && matches!(e.kind(), ConnectionReset | ConnectionAborted | BrokenPipe) => {
                return Err(Failure::Closed(e));
            }
            Err(e) => return Err(Failure::Bad(format!("no reply from the game: {e}"))),
            Ok(_) if !line.ends_with('\n') => {
                return Err(Failure::Bad(
                    "the game closed the connection in the middle of a reply".into(),
                ));
            }
            Ok(_) => {}
        }
        let reply: Value =
            serde_json::from_str(&line).map_err(|e| Failure::Bad(format!("bad reply from the game: {e}")))?;
        if reply["id"] == id {
            Ok(reply)
        } else if reply["id"].is_null() && reply["error"].is_string() {
            Err(Failure::Refused(
                reply["error"].as_str().unwrap_or_default().to_string(),
            ))
        } else {
            Err(Failure::Bad(format!(
                "the game answered request {} instead of {id}",
                reply["id"]
            )))
        }
    }
}

/// `Some((pid, port))` if `path` is named like a registry file: `<pid>-<port>.json`.
fn registry_name(path: &Path) -> Option<(u64, u16)> {
    let stem = path.file_name()?.to_str()?.strip_suffix(".json")?;
    let (pid, port) = stem.split_once('-')?;
    Some((pid.parse().ok()?, port.parse().ok()?))
}

/// Reads every registry file. Entries whose endpoint refuses connections
/// belong to games that crashed; their files are removed. Only files that
/// are registry entries (named `<pid>-<port>.json`, with a matching pid,
/// port and a token inside) are ever touched; anything else in the
/// directory is left alone.
fn discover(dir: &Path, connections: &Connections) -> Vec<Instance> {
    let found = discover_in(dir, connections);
    connections.keep_only(&found);
    found
}

/// [`discover`], before the connections to games that are gone are closed.
fn discover_in(dir: &Path, connections: &Connections) -> Vec<Instance> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some((pid, port)) = registry_name(&path) else {
            continue;
        };
        let Some(info) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        else {
            continue; // being written right now
        };
        if info["pid"].as_u64() != Some(pid)
            || info["port"].as_u64() != Some(u64::from(port))
            || !info["token"].is_string()
        {
            continue; // not a registry entry after all
        }
        let inst = Instance {
            info,
            file: path,
            connections: connections.clone(),
            launch: None,
        };
        // A game whose kept connection is open is running; others are
        // asked with a new connection.
        if !connections.has_open(&inst.connection_key())
            && TcpStream::connect_timeout(&inst.addr(), Duration::from_millis(300)).is_err()
        {
            let _ = std::fs::remove_file(&inst.file);
            continue;
        }
        out.push(inst);
    }
    out.sort_by_key(|i| i.info["started"].as_u64().unwrap_or(0));
    out
}

fn random_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    format!("{:016x}", h.finish())
}

// --------------------------------------------------------------------- tools

struct Tool {
    name: &'static str,
    description: &'static str,
    /// Changes the game (hidden with `--read-only`).
    writes: bool,
    /// JSON schema properties, besides `instance`.
    params: fn() -> Value,
    required: &'static [&'static str],
}

const INSTANCE_DOC: &str = "Which game or editor: its id, pid, port or name from list_instances. Optional when only one that runs can do this.";

const DOCS_CWD: &str =
    "The game's folder, which says which engine version it uses (default: the folder this server runs in)";

/// The tools that need no program that runs.
const WITHOUT_INSTANCE: [&str; 6] = [
    "search_docs",
    "read_docs",
    "list_instances",
    "launch",
    "launch_status",
    "open_editor",
];

/// The tools that only the editor's window has something for.
const EDITOR_TOOLS: &[&str] = &[
    "editor_batch",
    "editor_commands",
    "run_editor_command",
    "call_editor_method",
];

fn no_params() -> Value {
    json!({})
}

fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "search_docs",
            description: "Search Ponko's guide and API reference, those of the engine version the project uses. Look here before you guess a name, a signature or how a thing is done: the engine is newer than what you know. Works without a network and without a running game. Returns short passages, the best first, with signatures and links; `read_docs` reads one in full.",
            writes: false,
            params: || {
                json!({
                    "query": { "type": "string", "description": "A name (`FollowCamera`, `keep_seconds`) or a few words about what you want (`camera follows the player`, `save game slots`)" },
                    "within": { "type": "string", "enum": ["guide", "rust", "cpp"], "description": "Only the guide (with the cookbook), only the Rust API or only the C++ API. Default: the guide and the Rust API" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 30, "description": "Max results (default 8)" },
                    "cwd": { "type": "string", "description": DOCS_CWD }
                })
            },
            required: &["query"],
        },
        Tool {
            name: "read_docs",
            description: "Read a section of Ponko's guide with its examples, or an item of the API with its documentation, signature and members, for the engine version the project uses. Works without a network and without a running game.",
            writes: false,
            params: || {
                json!({
                    "at": { "type": "string", "description": "The `at` of a `search_docs` result: `guide/rewind#in-a-game`, `Rewind::back`, `d2::FollowCamera`. A chapter alone (`guide/rewind`) gives its beginning and lists the sections; `guide` lists the chapters" },
                    "cwd": { "type": "string", "description": DOCS_CWD }
                })
            },
            required: &["at"],
        },
        Tool {
            name: "list_instances",
            description: "List running Ponko games that have the control endpoint on (started with PONKO_CONTROL=1 or launched with `launch`), and open Ponko editors that let scripts in (`open_editor`, or \"Scripts and agents\" in the editor's settings). `kind` says which is which: a `game` runs, the `editor` has the level that is being made. Shows id, name, pid, port, headless, cwd, start time, and whether this session launched it (`launched_here`).",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "instance_info",
            description: "Live status of a game: simulation tick and time, paused, speed, fps, entity count.",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "instance_capabilities",
            description: "What one running game can do, before you call anything that changes it: engine version, headless or windowed, compiled features (window, audio, physics, 3d, ...), subsystems (renderer, physics, audio, networking, control) and why each is off, the tools that don't work here and why, the methods the game added, and the names of reflected components, resources and events. `about` gives the details of one of them, such as a component's field schema (status `opaque` when the game didn't describe it). Older engines without this report say so instead of guessing.",
            writes: false,
            params: || {
                json!({
                    "about": { "type": "string", "description": "Details of what has this name: a tool, method, feature, subsystem, component, resource or event (`Transform2D`, `screenshot`, `renderer`), or of a whole part: features, subsystems, methods, tools, components, resources, events, project. `everything` is the full report, which is long" }
                })
            },
            required: &[],
        },
        Tool {
            name: "world_summary",
            description: "Overview of a game's world: entity count, archetypes (which component sets exist and how many entities each has), and which components and resources are reflected (readable/writable as JSON).",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "list_entities",
            description: "List entities with their reflected components as JSON and the names of their other components. Filter with `with` (component names) and `where` (conditions on reflected fields); page with `limit`/`offset`. To summarize many entities, use entity_stats instead. `total` is how many match; while there are more, `next_offset` is the `offset` of the next page.",
            writes: false,
            params: || {
                json!({
                    "with": { "type": "array", "items": { "type": "string" }, "description": "Only entities that have all these components, e.g. [\"Transform2D\", \"Health\"]" },
                    "where": { "type": "array", "items": { "type": "string" }, "description": "Only entities passing all of these, e.g. [\"Health.current < 5\", \"Team == Red\", \"Transform2D.position.0 > 100\"]. Operators: == != < <= > >=" },
                    "limit": { "type": "integer", "minimum": 0, "description": "Max entities to return (max 10000). Without it 100, or fewer when they are long" },
                    "offset": { "type": "integer", "minimum": 0, "description": "Skip this many matching entities first" }
                })
            },
            required: &[],
        },
        Tool {
            name: "entity_stats",
            description: "Summarize reflected fields over all matching entities without listing them: count, min, max and mean for numbers (per axis for vectors), counts per value for names and enums (e.g. how many units per team). Without `fields`, just counts the entities that match `with` and `where`. Works on millions of entities.",
            writes: false,
            params: || {
                json!({
                    "fields": { "type": "array", "items": { "type": "string" }, "description": "Field paths, e.g. [\"Health.current\", \"Transform2D.position\", \"Team\"] (a bare component name means its whole value); omit to only count" },
                    "with": { "type": "array", "items": { "type": "string" }, "description": "Only entities that have all these components" },
                    "where": { "type": "array", "items": { "type": "string" }, "description": "Only entities passing all of these, e.g. [\"Team == Red\"]" }
                })
            },
            required: &[],
        },
        Tool {
            name: "get_entity",
            description: "All reflected components of one entity, as JSON keyed by component name.",
            writes: false,
            params: || json!({ "entity": { "type": "integer", "description": "Entity id from list_entities" } }),
            required: &["entity"],
        },
        Tool {
            name: "list_resources",
            description: "Every reflected resource (game-wide state such as scores, settings, the current round) with its value as JSON; null when it's not in the world right now. Resources must be reflected in the game (world.reflect_resource::<T>()).",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "get_resource",
            description: "One reflected resource as JSON.",
            writes: false,
            params: || json!({ "resource": { "type": "string", "description": "Resource name from list_resources, e.g. \"Score\"" } }),
            required: &["resource"],
        },
        Tool {
            name: "system_timings",
            description: "How long each system took (last frame and smoothed average, in ms), simulation systems first. Use it to find what's slow.",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "shader_status",
            description: "The game's custom WGSL shaders (material shaders, screen effects, compute passes) and how their last compile or hot reload went: outcome (compiled, reloaded, failed, or reload_failed while the last good version stays in use), reload count, frame, and each error's line and column in the game's own .wgsl file, cause, source line and GPU variant. Check it after editing a shader to confirm the edit took effect.",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "ecs_diagnostics",
            description: "Why the ECS costs what it does and why systems run in the order they do, built only when asked: archetypes (full component names, entity count, bytes per entity, allocated bytes), each component type's size and how many entities and bytes it has, and every system in run order with its phase (Input, BeforePhysics, Physics, AfterPhysics, SimLast, Frame, Animate, Late, Draw), tick interval, last/average ms, `access` (`exclusive`: undeclared, may touch anything; `declared`: a declared `&mut Ctx` system, still alone; `view`: a view system that may share a batch), `declared` (the components, resources, events and services it reads and writes, by name), `stage` and `alone` (why it can't share a batch). `schedule` has `parallel` (the parallel scheduler is on), the threshold, `stages` (systems `first..first+len`, `batch`, why the stage starts there: `phase`, `alone`, `conflict` with system `after` on `conflicts`, `barrier` or `order`; and how often a batch went to other threads or ran inline) and `dependencies` (pairs of declared systems that must stay in order, with the conflicts; at most 1000, `dependencies_total` counts all). Every stage ends with a barrier: commands apply and events become visible there. `query_cache` has the archetype index's counters. Pass `with` to count the archetypes and entities a query for those components visits. Field names are stable; `version` changes only if one is renamed or removed.",
            writes: false,
            params: || {
                json!({
                    "with": { "type": "array", "items": { "type": "string" }, "description": "Component names (short like \"Health\" or full type names): adds `matching` with the archetypes and entities that have them all" },
                    "limit": { "type": "integer", "minimum": 0, "description": "Most archetypes to list (non-empty ones, world order; default 100)" }
                })
            },
            required: &[],
        },
        Tool {
            name: "perf_report",
            description: "Where a windowed game's frame time goes, over the last few seconds: fps and frame-time percentiles; CPU time in systems, rendering and waiting on the display; GPU time per pass (shadows, opaque, bloom, ...); draw calls and the 3D models and triangles drawn for the camera and the shadows; the slowest systems; optionally the meshes drawing the most triangles. Start here for any performance question: a large display wait means the GPU is the limit. For exact numbers, run the game with PONKO_BENCH=<frames> instead (a fixed-length, vsync-off run that prints a report and quits). Pass profiling=true to also time the game's own profile_scope!/PONKO_PROFILE_SCOPE scopes and count allocations per system; ask again a few seconds later and the answer has `report` with the slowest frames and warnings with advice. The answer always has `render_inspector` (versioned `schema`): the renderer's CPU ms split into extract, prepare, encode, submit and other; GPU ms per frame and per pass; draw/model/triangle/occlusion counts; `counts.state_changes` (model-pass pipeline, bind-group, vertex/index-buffer changes and recorded draws for the last frame); the active graphics quality preset and settings; `quality_autotune` (null when disabled) with active choices, pins, freeze state, reason and the last 16 GPU-driven decisions; `memory_estimate_bytes` (what the renderer's tables hold for the game: its textures, meshes, GPU buffers and instance pools, with the total; not the frame's own render targets, shadow maps or skinning buffers); `gpu_memory_bytes` (every GPU texture and buffer the engine holds, by class: textures, meshes, gpu_buffers, frame_targets, shadows, atlases, skinning, probes, instance_batches, other, and the total; `adapter` is the platform's own figure where it reports one, null elsewhere with the reason in `unavailable`: compare it across set_graphics_quality to see what a preset costs in memory; `assets.gpu` is the game's assets only and repeats this total as `all_gpu_memory_bytes`); with gpu_allocations, `gpu_allocations` (each render target, post-chain image, shadow map and buffer with label, size, format, samples, usage and bytes); `adapter` (GPU name, backend, driver, tier); `counts.frustum_culled_models` (plain models outside the camera's view; LOD groups, terrain, skinned models, models with morph targets and GPU-culled batches aren't counted); and with `history`, the last drawn frames one by one. A metric that can't be measured is null, never 0, and `unavailable` says why (for example a GPU without timestamp queries). To see what a setting costs: perf_report, set_graphics_quality, wait a few seconds, perf_report again, and compare `render_inspector.gpu_ms.frame` (the inspector's top-level GPU time, and the answer's `frame_ms`), not the GPU fields of the `render_inspector.history` entries.",
            writes: false,
            params: || {
                json!({
                    "meshes": { "type": "integer", "minimum": 0, "description": "Also list this many meshes drawing the most triangles (3D games; default 0)" },
                    "profiling": { "type": "boolean", "description": "true turns on scope timing and allocation counting (and the deeper `report`), false turns it off" },
                    "history": { "type": "integer", "minimum": 0, "description": "Also list this many of the last drawn frames in `render_inspector.history`, oldest first (frame, cpu_ms, gpu_smoothed_ms: the smoothed GPU time then, gpu_latest_ms and gpu_latest_frames_ago: the newest single frame's GPU time that had come back and how many frames earlier it was drawn, draw_calls, models, triangles, shadow_triangles, upload_bytes); at most 120 are kept; default 0" },
                    "gpu_allocations": { "type": ["boolean", "integer"], "minimum": 0, "description": "List the GPU textures and buffers the engine holds in `render_inspector.gpu_allocations`, largest first: true for all of them, a number for that many of the largest (default: none). Each entry has class, label (`3d color`, `3d depth`, `3d shadow map`, `3d light shadow atlas`, `3d bloom`, ...), kind, bytes, and a texture's size (width, height, layers), mips, samples and format or a buffer's usage (uniform, storage, vertex, index, indirect, staging, query, copy); beside them count, unlisted_bytes and buffer_bytes_by_usage. Built only when asked: use it to find which render target or shadow map a gpu_memory_bytes class is made of" }
                })
            },
            required: &[],
        },
        Tool {
            name: "record_trace",
            description: "Record the next frames of a windowed game as a Chrome/Perfetto trace JSON (each frame's systems, render, display wait and GPU passes on a timeline), to find hitches: slow frames and what was in them. Returns the path; the file is written once the frames are done (about frames / fps seconds). Each event has name, ts and dur in microseconds.",
            writes: false,
            params: || {
                json!({
                    "frames": { "type": "integer", "minimum": 1, "description": "How many frames (default 120, max 10000)" },
                    "path": { "type": "string", "description": "A new .json file relative to the game's folder, without `..` (default: a temp file)" }
                })
            },
            required: &[],
        },
        Tool {
            name: "slow_frames",
            description: "Why a running game hung for a moment: the last 32 frames that took more than twice as long as the frames before them, each with its cause in words and numbers (a file loaded in the middle of play, with the call and the system; a system that did more than usual; a shader's first use; the graphics card) and what to do. Start here when a game stutters. Debug builds that draw, with a window or offscreen, watch by themselves.",
            writes: false,
            params: || json!({}),
            required: &[],
        },
        Tool {
            name: "perf_hud",
            description: "Show or hide a windowed game's on-screen performance overlay (fps, frame-time percentiles, CPU and GPU ms, the slowest GPU passes), e.g. before a screenshot.",
            writes: false,
            params: || json!({ "on": { "type": "boolean", "description": "true shows it, false hides it" } }),
            required: &["on"],
        },
        Tool {
            name: "why_not_visible",
            description: "Why an entity of a running game isn't on the screen, 2D or 3D, in words, with what to do: every reason there is (hidden or disabled, itself or by a parent; nothing on it can be drawn; no transform or the wrong one; a scale of 0; see-through; no camera shows its layer; how far outside the view and to which side; smaller than a pixel). Start here when something was spawned and a screenshot doesn't show it. When it is on the screen, it says where.",
            writes: false,
            params: || json!({ "entity": { "type": "integer", "description": "Entity id from list_entities" } }),
            required: &["entity"],
        },
        Tool {
            name: "why_no_contact",
            description: "Why two colliders of a running game don't touch, 2D or 3D, in words: one sentence for each thing that keeps them apart (collision layers that pass through each other, a layer name the game doesn't declare, two bodies that never move, a sensor, a missing component, how far apart their colliders are). Start here when a bullet flies through an enemy or a trigger doesn't fire. When they do touch, it says so.",
            writes: false,
            params: || {
                json!({
                    "a": { "type": "integer", "description": "Entity id from list_entities" },
                    "b": { "type": "integer", "description": "The other entity's id" }
                })
            },
            required: &["a", "b"],
        },
        Tool {
            name: "debug_draw",
            description: "Turn a running game's debug drawing on or off (the lines, shapes and labels its code draws with ctx.debug) and the engine's own debug views: physics colliders, the navigation mesh, bounds, light volumes, the transform hierarchy's axes. Returns what is on and how many lines and labels the next frame shows. Use it before a screenshot to see colliders or navigation, then turn the views off again. With no arguments, just reports.",
            writes: false,
            params: || {
                json!({
                    "on": { "type": "boolean", "description": "Debug drawing on or off" },
                    "views": {
                        "type": "object",
                        "description": "View names to true (show) or false (hide): colliders, navmesh, bounds, lights, hierarchy",
                        "additionalProperties": { "type": "boolean" }
                    },
                    "toggles": {
                        "type": "object",
                        "description": "The game's own debug toggle names (the answer's `toggles` lists them) to true (on) or false (off)",
                        "additionalProperties": { "type": "boolean" }
                    },
                    "clear": { "type": "boolean", "description": "true drops everything drawn so far, timed shapes too" }
                })
            },
            required: &[],
        },
        Tool {
            name: "console_help",
            description: "List the game's developer console commands and variables with their argument types and help text.",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "run_console",
            description: "Run one line in the game's developer console and return its text output. Use console_help to see commands and variables. Commands can change the game, so read-only servers refuse this tool.",
            writes: true,
            params: || {
                json!({
                    "line": { "type": "string", "description": "A command with positional arguments, or a variable name with an optional new value" }
                })
            },
            required: &["line"],
        },
        Tool {
            name: "call_game_method",
            description: "Call a method the game or one of its plugins added to its control endpoint (Rust `Game::control_method`): game-specific tools such as `weather.set_rain`. instance_capabilities lists them in `methods`, marked `added: true`, with what each takes; engine methods are reached through this server's other tools. Returns the method's answer, or its error.",
            writes: true,
            params: || {
                json!({
                    "method": { "type": "string", "description": "The method's name, `namespace.method`" },
                    "params": { "type": "object", "description": "The method's parameters (default {})" }
                })
            },
            required: &["method"],
        },
        Tool {
            name: "set_graphics_quality",
            description: "Switch a 3D game's graphics quality preset while it runs (render scale, shadows, ambient occlusion, reflections, anti-aliasing), fitted to what its GPU can do. Returns the settings before (`previous`) and after (`quality`), and `fitted_to_gpu`: true when the preset had to be lowered for the GPU (always false for `recommended`, which already fits); after fitting, `quality.level` may read `custom`. Use it between two perf_report calls to measure what quality costs. It only changes the picture, never the simulation, and it pins render scale and shadow resolution against the game's automatic quality tuning until the game restarts. Not offered by a read-only server: it changes what the player sees.",
            writes: true,
            params: || {
                json!({
                    "level": { "type": "string", "enum": ["low", "medium", "high", "ultra", "recommended"], "description": "The preset; `recommended` is the engine's choice for this GPU" }
                })
            },
            required: &["level"],
        },
        Tool {
            name: "list_events",
            description: "Event types the game lets tools see (ctx.events.reflect, or C events whose type is a reflected component) and how many of each are in flight now.",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "subscribe_events",
            description: "Start collecting a game's events (messages between systems, e.g. Died or Scored) as they happen, so take_events can show what happened while ticks ran. Starts fresh; the newest `capacity` are kept. The reply's `types` are the types collected (every type list_events has, when none were named); a name the game has no event type of comes back under `unknown`, with a hint.",
            writes: false,
            params: || {
                json!({
                    "types": { "type": "array", "items": { "type": "string" }, "description": "Event type names from list_events (default: all)" },
                    "capacity": { "type": "integer", "minimum": 0, "description": "Max events kept between takes (default 1000, max 100000)" }
                })
            },
            required: &[],
        },
        Tool {
            name: "take_events",
            description: "Events collected since subscribe_events or the last take, oldest first, each with its tick, type and data; plus how many were dropped for space.",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "read_logs",
            description: "The game's recent stdout/stderr (println, printf, panics, engine messages), for any running game, also while a frame is stuck. Pass the returned `next` as `since` to get only newer lines.",
            writes: false,
            params: || {
                json!({
                    "lines": { "type": "integer", "minimum": 1, "description": "How many lines at most (default 100): the newest, or the first ones after `since`" },
                    "since": { "type": "integer", "minimum": 0, "description": "`next` from a previous read_logs: only lines printed after it" },
                })
            },
            required: &[],
        },
        Tool {
            name: "launch",
            description: "Build and start a game or example with `cargo run` (or start an executable that is already built, with `program`), with the control endpoint on, and wait until it is ready. Starts headless and paused by default, so you can inspect it and step it with run_ticks. Returns the new instance. A first release build takes minutes: with `wait: false` it returns a `launch_id` at once, for launch_status. The game ends with this session unless `keep` is true.",
            writes: true,
            params: || {
                json!({
                    "cwd": { "type": "string", "description": "Cargo project directory, or the directory `program` starts in (default: this server's working directory)" },
                    "program": { "type": "string", "description": "Start this executable instead of `cargo run` (a packaged game, a C or C++ game, a build made earlier); `example`, `bin`, `package`, `features` and `release` are then unused" },
                    "example": { "type": "string", "description": "Run `--example <name>`" },
                    "bin": { "type": "string", "description": "Run `--bin <name>`" },
                    "features": { "type": "array", "items": { "type": "string" }, "description": "Cargo features to turn on, e.g. [\"physics\"] or [\"3d\"]" },
                    "package": { "type": "string", "description": "Run `-p <package>`" },
                    "release": { "type": "boolean", "description": "Release build (default true; debug is 10-50x slower)" },
                    "headless": { "type": "boolean", "description": "Set HEADLESS=1, which the engine's examples read (default true)" },
                    "offscreen": { "type": "boolean", "description": "Draw every frame without opening a window, so `screenshot` works on a headless game (needs a GPU; default false)" },
                    "paused": { "type": "boolean", "description": "Start with the simulation paused (default true)" },
                    "env": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Extra environment variables, e.g. {\"BOIDS\": \"100000\"}" },
                    "args": { "type": "array", "items": { "type": "string" }, "description": "Arguments passed to the game" },
                    "timeout_secs": { "type": "integer", "minimum": 1, "description": "How long the build and the start may take (default 600)" },
                    "wait": { "type": "boolean", "description": "Wait until the game is ready (default true); false returns a `launch_id` at once" },
                    "keep": { "type": "boolean", "description": "Leave the game running when this session ends (default false)" }
                })
            },
            required: &[],
        },
        Tool {
            name: "launch_status",
            description: "How the games launched in this session are: starting (with the last line of the build), running (with the instance), failed (with the reason) or ended (with the exit status and last log lines). Of one launch, or of all, newest first.",
            writes: false,
            params: || {
                json!({
                    "launch_id": { "type": "string", "description": "The launch to tell about, from `launch` (default: all of them)" },
                    "wait_secs": { "type": "integer", "minimum": 0, "description": "Wait up to this long for it to be ready or to fail (default 0; needs `launch_id`)" },
                    "cancel": { "type": "boolean", "description": "End it: the build, or the game (needs `launch_id`)" }
                })
            },
            required: &[],
        },
        Tool {
            name: "compare_images",
            description: "Compare two local PNG paths, or a reference path with a full-size live screenshot (omit b). Returns JSON summary, within, and optional heatmap path. Channel errors include alpha; SSIM measures global Rec.709 luminance. Paths belong to the MCP server; heatmap must be a new file. No game needed when b is supplied.",
            writes: false,
            params: || {
                json!({
                    "a": { "type": "string", "description": "Reference PNG path" },
                    "b": { "type": "string", "description": "Actual PNG path; omit to capture the selected windowed game" },
                    "tolerance": { "type": "integer", "minimum": 0, "maximum": 255, "description": "Per-channel tolerance, default 0" },
                    "threshold": { "type": "number", "minimum": 0, "maximum": 100, "description": "Allowed percent over tolerance, default 0" },
                    "edge": { "type": "integer", "minimum": 0, "maximum": 16, "description": "Symmetric edge allowance in pixels, default 0" },
                    "heatmap": { "type": "string", "description": "New output PNG path (never overwritten)" }
                })
            },
            required: &["a"],
        },
        Tool {
            name: "screenshot",
            description: "Capture the next frame of a game and return it as an image, to check what the game looks like. A headless game draws only when launched with offscreen: true; a paused one is drawn as it stands, without a tick.",
            writes: false,
            params: || {
                json!({
                    "max_size": { "type": "integer", "minimum": 16, "description": "Scale down so neither side is bigger than this many pixels (default 1024; 0 keeps full size)" },
                    "path": { "type": "string", "description": "Also keep the PNG here: a new .png file relative to the game's folder, without `..` (default: a temp file)" }
                })
            },
            required: &[],
        },
        Tool {
            name: "record_clip",
            description: "See how a running game moves: takes a few frames over the next seconds and returns them side by side in one image, row by row from the top left, with the time of each. For animation, camera, physics and effects, which one screenshot can't show. Let the thing happen while it records: resume a paused game first, or start the input just before. Not for a game in a browser.",
            writes: false,
            params: || {
                json!({
                    "seconds": { "type": "number", "minimum": 0.05, "maximum": 10, "description": "From the first frame to the last (default 2)" },
                    "frames": { "type": "integer", "minimum": 2, "maximum": 64, "description": "How many frames (default 9). Fewer are bigger" },
                    "max_size": { "type": "integer", "minimum": 64, "maximum": 4096, "description": "The longer side of the whole image in pixels (default 1536)" },
                    "path": { "type": "string", "description": "Also keep the PNG here: a new .png file relative to the game's folder, without `..` (default: a temp file)" }
                })
            },
            required: &[],
        },
        Tool {
            name: "set_camera",
            description: "Move a game's camera, e.g. before a screenshot: look_at centers a world point, zoom scales (2 = twice as big), position sets the world point at the window's top-left. With no arguments, just returns the camera.",
            writes: false,
            params: || {
                json!({
                    "look_at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "World point to center, [x, y]" },
                    "zoom": { "type": "number", "exclusiveMinimum": 0, "description": "Window pixels per world unit" },
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "World point at the top-left, [x, y]" }
                })
            },
            required: &[],
        },
        Tool {
            name: "run_ticks",
            description: "Run exactly N simulation ticks (the game should be paused) and wait for them to finish. Returns the new status. On a timeout the ticks that did not run are taken back, and the error says at which tick the game stopped. Use it to advance a simulation step by step and check results.",
            writes: true,
            params: || {
                json!({
                    "ticks": { "type": "integer", "minimum": 1, "description": "How many ticks" },
                    "timeout_secs": { "type": "integer", "minimum": 1, "description": "How long to wait (default 120)" }
                })
            },
            required: &["ticks"],
        },
        Tool {
            name: "run_input_scenario",
            description: "Run a tick-indexed input scenario against a paused game that allows input injection (launched with `launch`, or started with PONKO_INPUT_INJECTION=1) and wait for it to end. The scenario is a versioned JSON object: input steps (key, mouse, gamepad_button, gamepad_axis, focus_lost, gamepad_disconnected, gamepad_connected with an optional info object {name, family: Generic|Xbox|PlayStation|Nintendo, vendor_id, product_id, rumble, trigger_rumble, motion} so the game sees that controller (its button prompts, its capabilities), gamepad_motion with gyro (rad/s) and accel (m/s², gravity included) [x, y, z] on the pad's axes (x right, y up, z toward the player), mouse_move with position [x, y], mouse_wheel with delta [x, y], mouse_motion with delta [x, y] in raw mouse units to look around) fed through the game's real input path before the tick's systems run, UI steps (ui_click, ui_type) that click or type into the retained UI's node of that name (in a window, in the frame after the tick), IME steps (ime_enabled, ime_preedit with text and optional cursor [start, end] in bytes, ime_commit with text, ime_disabled) that replay an input-method composition into the focused text input, a safe_insets step (top, right, bottom, left in logical pixels) that feeds the window's safe area as a notched phone reports it, and checks (expect_action, expect_resource, expect_count, expect_ui) evaluated after them; tick 0 is the next simulation tick. Returns the report: status passed/failed/cancelled, ticks run, and for a failed check its step, tick, expected and actual values. The run stops at the first failed check. Held inputs are released when the run ends, fails or is cancelled (also on a timeout or error here), unless `keep_input_when_done` is set; then cancel_input_scenario releases them. A failed check or a cancel takes back only the ticks this run queued, not ticks someone else asked for.",
            writes: true,
            params: || {
                json!({
                    "scenario": {
                        "type": "object",
                        "description": "{\"version\": 1, \"id\"?, \"duration\"?, \"release_when_done\"?, \"steps\": [{\"tick\": 10, \"type\": \"key\", \"key\": \"Space\", \"down\": true}, {\"tick\": 10, \"type\": \"expect_action\", \"action\": \"jump\", \"pressed\": true, \"player\"?: 1}, {\"tick\": 12, \"type\": \"expect_resource\", \"resource\": \"Score\", \"pointer\": \"/points\", \"equals\": 3}, {\"tick\": 12, \"type\": \"expect_count\", \"component\": \"Coin\", \"equals\": 2}, {\"tick\": 12, \"type\": \"expect_ui\", \"node\": \"hud.score\", \"shown\": true, \"text\": \"Score: 3\"}]}. Key names: A-Z, Num0-Num9, F1-F12, Up, Down, Left, Right (not ArrowRight), Space, Enter, Escape, Tab, LeftShift, ... (an unknown name's error lists them all). expect_ui also takes exists and focused"
                    },
                    "max_ticks": { "type": "integer", "minimum": 1, "description": "Refuse scenarios longer than this (default 100000), before the running one is touched" },
                    "keep_input_when_done": { "type": "boolean", "description": "Leave the keys the scenario holds pressed when it ends (default: release them). They stay owned by the scenario: cancel_input_scenario releases them" },
                    "timeout_secs": { "type": "integer", "minimum": 1, "description": "How long to wait (default 120)" }
                })
            },
            required: &["scenario"],
        },
        Tool {
            name: "cancel_input_scenario",
            description: "End the running input scenario and release the keys, buttons and axes it holds. Returns whether one was running and its report.",
            writes: true,
            params: || json!({ "reason": { "type": "string", "description": "Why, shown in the report" } }),
            required: &[],
        },
        Tool {
            name: "watch",
            description: "Run N simulation ticks (the game should be paused) and sample it every K ticks: the tick, wall-clock ms per tick (including polling), the given reflected resources, and entity counts for the given components. Use it to see how a simulation develops (who's winning, does the population grow, does it get slower) in one call.",
            writes: true,
            params: || {
                json!({
                    "ticks": { "type": "integer", "minimum": 1, "description": "How many ticks in total" },
                    "every": { "type": "integer", "minimum": 1, "description": "Ticks between samples (default: ticks / 10)" },
                    "resources": { "type": "array", "items": { "type": "string" }, "description": "Reflected resources to read at each sample, e.g. [\"Score\"]" },
                    "count": { "type": "array", "items": { "type": "string" }, "description": "Components to count entities of at each sample, e.g. [\"Unit\"]" },
                    "timeout_secs": { "type": "integer", "minimum": 1, "description": "How long to wait in total (default 300)" }
                })
            },
            required: &["ticks"],
        },
        Tool {
            name: "pause",
            description: "Pause the simulation (rendering and input keep running in windowed games). Ticks that were still queued are dropped (`dropped_ticks`).",
            writes: true,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "resume",
            description: "Resume the simulation.",
            writes: true,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "rewind",
            description: "Take a running game back in time: the whole world with its physics, over ticks the game keeps. First call it with keep_seconds (e.g. 10) so that the game starts to keep them, unless it does itself; then with ticks (how far back) or tick (the state before that tick; while the game is paused also a later one, to go forward again). Pause first to look around in the past; without a pause the game runs on from there, with the same input to the same world. To find when something went wrong: pause, rewind, look, go nearer. Returns tick (where the game stands now), oldest and newest (the ticks to go to), problem (why nothing is kept, such as components that aren't `Clone`) and left_out (resources of the game that keep their present values: the game names those that should go back with `World::snapshot_resource`).",
            writes: true,
            params: || {
                json!({
                    "ticks": { "type": "integer", "minimum": 0, "description": "How many ticks back (60 are a second unless the game says otherwise)" },
                    "tick": { "type": "integer", "minimum": 0, "description": "The tick to go to, instead of `ticks`" },
                    "keep_seconds": { "type": "number", "minimum": 0, "description": "Keep this many seconds from now on; 0 stops it and frees the memory" },
                    "memory_mb": { "type": "integer", "minimum": 1, "description": "The memory it may take (default 256); with too little, older ticks are kept further apart" }
                })
            },
            required: &[],
        },
        Tool {
            name: "set_speed",
            description: "Set simulation speed: 1 real time, 4 four times as fast, 0.5 half. Results don't depend on speed.",
            writes: true,
            params: || json!({ "speed": { "type": "number", "minimum": 0 } }),
            required: &["speed"],
        },
        Tool {
            name: "spawn_entity",
            description: "Spawn an entity from reflected components, e.g. {\"Transform2D\": {\"position\": [10, 20]}, \"Health\": {\"current\": 5, \"max\": 5}}. Returns its id.",
            writes: true,
            params: || json!({ "components": { "type": "object", "description": "Component name -> JSON value" } }),
            required: &["components"],
        },
        Tool {
            name: "despawn_entity",
            description: "Despawn an entity.",
            writes: true,
            params: || json!({ "entity": { "type": "integer" } }),
            required: &["entity"],
        },
        Tool {
            name: "set_component",
            description: "Write a reflected component of an entity (adds it if missing). For an existing component, object fields you give are changed and the rest keep their values, e.g. {\"current\": 1}. Returns the new value.",
            writes: true,
            params: || {
                json!({
                    "entity": { "type": "integer" },
                    "component": { "type": "string", "description": "Component name, e.g. \"Transform2D\"" },
                    "value": { "description": "JSON value (or partial object)" }
                })
            },
            required: &["entity", "component", "value"],
        },
        Tool {
            name: "set_resource",
            description: "Write a reflected resource (inserts it if missing). For an existing resource, object fields you give are changed and the rest keep their values, e.g. {\"blue\": 0}. Returns the new value.",
            writes: true,
            params: || {
                json!({
                    "resource": { "type": "string", "description": "Resource name from list_resources" },
                    "value": { "description": "JSON value (or partial object)" }
                })
            },
            required: &["resource", "value"],
        },
        Tool {
            name: "remove_component",
            description: "Remove a reflected component from an entity.",
            writes: true,
            params: || json!({ "entity": { "type": "integer" }, "component": { "type": "string" } }),
            required: &["entity", "component"],
        },
        Tool {
            name: "save_world",
            description: "Save every entity that has reflected components (with its id), and every reflected resource, to a JSON file. Use it as a checkpoint before experiments; restore with load_world. An existing file is refused unless overwrite is true.",
            writes: false,
            params: || {
                json!({
                    "path": { "type": "string", "description": "A .json file relative to the game's folder, without `..`, e.g. saves/before.json" },
                    "overwrite": { "type": "boolean", "description": "Replace the file if it exists (default false: refused). Not on a read-only server." }
                })
            },
            required: &["path"],
        },
        Tool {
            name: "load_world",
            description: "Replace every entity with those in a save file from save_world, with the same ids. The file is checked first: on error nothing changes. Reflected resources in the file are restored too; the tick, seed and other resources don't change.",
            writes: true,
            params: || json!({ "path": { "type": "string", "description": "A file from save_world, relative to the game's folder" } }),
            required: &["path"],
        },
        Tool {
            name: "save_scene",
            description: "Save the world as a scene file in the game's assets/ folder, the format the game loads with ctx.load_scene and the inspector's editor reads. Entities spawned from a prefab are saved as a link to its file plus what they changed, so a later change to the prefab reaches the level. Use it to write a level the game ships with.",
            writes: true,
            params: || json!({ "path": { "type": "string", "description": "Path inside assets/, e.g. levels/beach.json" } }),
            required: &["path"],
        },
        Tool {
            name: "load_scene",
            description: "Replace the world with a scene from the game's assets/ folder (entities keep their ids; images that sprites name are loaded). On error nothing changes.",
            writes: true,
            params: || json!({ "path": { "type": "string", "description": "Path inside assets/, e.g. levels/beach.json" } }),
            required: &["path"],
        },
        Tool {
            name: "spawn_prefab",
            description: "Spawn a prefab (an entity, or a tree of entities with its children, from a file in assets/) with its root's position at a world point. Returns the root entity and its parts.",
            writes: true,
            params: || {
                json!({
                    "path": { "type": "string", "description": "Path inside assets/, e.g. prefabs/palm.json" },
                    "at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "World position [x, y]" }
                })
            },
            required: &["path", "at"],
        },
        Tool {
            name: "save_prefab",
            description: "Save an entity's reflected components as a prefab file in assets/ (its position isn't kept: each spawn says where), with its prefab parts and what is attached to them, for spawn_prefab, ctx.spawn_prefab and the editor's palette (assets/prefabs/).",
            writes: true,
            params: || {
                json!({
                    "entity": { "type": "integer", "description": "Entity id" },
                    "path": { "type": "string", "description": "Path inside assets/, e.g. prefabs/palm.json" }
                })
            },
            required: &["entity", "path"],
        },
        Tool {
            name: "despawn_prefab",
            description: "Despawn a prefab's root entity and the parts spawn_prefab made with it. Returns how many entities went.",
            writes: true,
            params: || json!({ "entity": { "type": "integer", "description": "The root entity spawn_prefab returned" } }),
            required: &["entity"],
        },
        Tool {
            name: "pick_entity",
            description: "What is under a window point of a 3D game, as a click in the editor picks it: the entity whose mesh bounds the camera's ray through that point enters first, with distance and hit point, and where the ray meets the ground (y = 0). Use set_camera_3d first to look at the level.",
            writes: false,
            params: || json!({ "at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Window point [x, y] in pixels (0, 0 is the top left)" } }),
            required: &["at"],
        },
        Tool {
            name: "transform_entities",
            description: "Move, turn and scale 3D entities the way the editor's gizmo does, as one undo step: translate by [x, y, z], rotate by degrees about each axis (about the entities' middle), scale by a factor along each entity's own axes, in world or local space, with optional snapping. Attached entities keep their parent; what hangs off them follows.",
            writes: true,
            params: || {
                json!({
                    "entities": { "type": "array", "items": { "type": "integer" }, "minItems": 1, "description": "Entity ids" },
                    "translate": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "World units [x, y, z] (along the first entity's own axes with space: local)" },
                    "rotate": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "Degrees about the X, Y and Z axes, in that order" },
                    "scale": { "description": "A factor, or [x, y, z] factors along each entity's own axes" },
                    "space": { "type": "string", "enum": ["world", "local"], "description": "Whose axes: the world's (default) or the first entity's own" },
                    "snap": { "description": "true to snap to the grid (0.5 units, 15°, 0.1 scale steps), or { step, angle (degrees), scale }" }
                })
            },
            required: &["entities"],
        },
        Tool {
            name: "drag_gizmo",
            description: "Drag a handle of a 3D move, turn or scale gizmo from one window point to another, as a mouse would, as one undo step: an axis (x, y, z), a plane (xy, xz, yz) or the center (move in the view plane, or scale evenly). Use it to check what a person dragging would get.",
            writes: true,
            params: || {
                json!({
                    "entities": { "type": "array", "items": { "type": "integer" }, "minItems": 1, "description": "Entity ids" },
                    "mode": { "type": "string", "enum": ["translate", "rotate", "scale"] },
                    "handle": { "type": "string", "enum": ["x", "y", "z", "xy", "xz", "yz", "center"] },
                    "from": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Window point where the drag starts" },
                    "to": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Window point where it ends" },
                    "space": { "type": "string", "enum": ["world", "local"] },
                    "snap": { "description": "true to snap to the grid (0.5 units, 15°, 0.1 scale steps), or { step, angle (degrees), scale }" }
                })
            },
            required: &["entities", "mode", "handle", "from", "to"],
        },
        Tool {
            name: "set_parent",
            description: "Make an entity follow another in the scene hierarchy without moving it (Attached3D in 3D, Attached in 2D), or follow nothing (parent: null). Moving the parent then carries it. Refuses loops. One undo step.",
            writes: true,
            params: || {
                json!({
                    "entity": { "type": "integer", "description": "The child" },
                    "parent": { "type": ["integer", "null"], "description": "The new parent, or null to detach" }
                })
            },
            required: &["entity"],
        },
        Tool {
            name: "scene_hierarchy",
            description: "The scene as a tree, as the editor's hierarchy panel shows it: each entity with its parent and how it hangs off it (attached, attached3d, joint, skin, prefab_part), its depth, how many hang off it (`children`), whether it is a prefab instance's root, and its component names, each followed by what hangs off it. In pages like list_entities; a big scene is easier to read from the top (`depth` 0) and then one `entity` at a time.",
            writes: false,
            params: || {
                json!({
                    "entity": { "type": "integer", "minimum": 0, "description": "Only this entity and what hangs off it" },
                    "depth": { "type": "integer", "minimum": 0, "description": "How many levels to go down: 0 is only the roots (or `entity`), 1 also what hangs off them" },
                    "limit": { "type": "integer", "minimum": 0, "description": "Max entities to return (max 10000). Without it 100, or fewer when they are long" },
                    "offset": { "type": "integer", "minimum": 0, "description": "Skip this many first: `next_offset` of the page before" }
                })
            },
            required: &[],
        },
        Tool {
            name: "list_assets",
            description: "What the editor's asset browser offers: glTF meshes, prefabs and scenes in the game's assets/ folder, and the materials of the mesh files loaded so far (mesh, index, name), for place_asset and paint_material. The editor's window answers with a list of all files, each with its kind, by pages.",
            writes: false,
            params: || {
                json!({
                    "kind": { "type": "string", "description": "In the editor's window: only this kind, e.g. Model, Prefab, Level, Material, Image, Sound" },
                    "search": { "type": "string", "description": "In the editor's window: only names with this in them" },
                    "limit": { "type": "integer", "minimum": 0, "description": "In the editor's window: at most so many" },
                    "offset": { "type": "integer", "minimum": 0, "description": "In the editor's window: skip so many" }
                })
            },
            required: &[],
        },
        Tool {
            name: "image_limits",
            description: "The image size limits in force, read only: the game's (longest side in pixels, most decoded RGBA8 bytes) and the asset sources (mod packs, download caches, folders) that have limits of their own. A picture past them fails to load with an error naming them. They can't be changed from here.",
            writes: false,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "place_asset",
            description: "Drop an asset into the scene as the editor's asset browser does, as one undo step: a glTF mesh becomes a model, a prefab is spawned with its parts. At a world point, or where a window point's ray meets the ground, optionally snapped to the grid. Returns the entity and its prefab parts.",
            writes: true,
            params: || {
                json!({
                    "path": { "type": "string", "description": "A .glb, .gltf or prefab .json inside assets/, e.g. models/house.glb" },
                    "at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3, "description": "World point [x, y, z] ([x, y] for a 2D prefab)" },
                    "screen": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Window point to drop at (where its ray meets the ground); default the middle of the view" },
                    "snap": { "description": "true to snap to the grid (0.5 units, 15°, 0.1 scale steps), or { step, angle (degrees), scale }" }
                })
            },
            required: &["path"],
        },
        Tool {
            name: "paint_material",
            description: "Draw a model with a material of a loaded mesh file instead of its own (a ModelMaterial), as dropping a material from the asset browser does. One undo step.",
            writes: true,
            params: || {
                json!({
                    "entity": { "type": "integer" },
                    "mesh": { "type": "string", "description": "The mesh file the material is in, from list_assets" },
                    "material": { "description": "The material's name, or its number in the file" }
                })
            },
            required: &["entity", "mesh", "material"],
        },
        Tool {
            name: "delete_entities",
            description: "Delete entities with everything that hangs off them (prefab parts, attachments), as the editor's Delete key does. One undo step: undo_edit brings them back, still linked.",
            writes: true,
            params: || json!({ "entities": { "type": "array", "items": { "type": "integer" }, "minItems": 1, "description": "Entity ids" } }),
            required: &["entities"],
        },
        Tool {
            name: "duplicate_entities",
            description: "Copy entities with everything that hangs off them (links inside a copy point at the copies), moved by an offset. One undo step. Returns the copies.",
            writes: true,
            params: || {
                json!({
                    "entities": { "type": "array", "items": { "type": "integer" }, "minItems": 1, "description": "Entity ids" },
                    "offset": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3, "description": "[x, y, z] in 3D, [x, y] in 2D" }
                })
            },
            required: &["entities"],
        },
        Tool {
            name: "undo_edit",
            description: "Undo the last editor change, made by an agent or by a person in the inspector (they share one history).",
            writes: true,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "redo_edit",
            description: "Redo the last undone editor change.",
            writes: true,
            params: no_params,
            required: &[],
        },
        Tool {
            name: "save_edited_scene",
            description: "Save the edited document back to its file (the scene loaded or saved last, or the prefab opened), as the editor's Save does, or to path, inside assets/, as the editor's Save as does. Clears the unsaved-changes mark.",
            writes: true,
            params: || {
                json!({
                    "path": { "type": "string", "description": "Path inside assets/, e.g. levels/yard.json (default: the document's file)" },
                    "as": { "type": "string", "enum": ["scene", "prefab"], "description": "Save as a scene (the whole world) or a prefab (the world's one root entity and what hangs off it); default: the document's kind. Not in the editor's window" },
                    "overwrite": { "type": "boolean", "description": "In the editor's window: replace another file that is there already" }
                })
            },
            required: &[],
        },
        Tool {
            name: "editor_document",
            description: "The document the editor edits: its file, kind (scene or prefab), whether it has unsaved changes (dirty), and whether another program changed the file meanwhile. new starts an empty untitled scene, open opens a scene or prefab file from assets/ (a prefab alone in an empty world), reload reads the file again; in a game each clears the undo history and drops unsaved changes. In the editor's window levels open beside each other, in tabs, and reload is a step to undo.",
            writes: true,
            params: || {
                json!({
                    "new": { "type": ["boolean", "string"], "description": "Start an empty, untitled scene; in the editor's window a new file, which may be named here" },
                    "open": { "type": "string", "description": "A scene or prefab .json file inside assets/" },
                    "reload": { "type": "boolean", "description": "Read the document's file again" }
                })
            },
            required: &[],
        },
        Tool {
            name: "set_camera_3d",
            description: "Read or move the 3D camera as the editor's fly camera does, e.g. before pick_entity, drag_gizmo or a screenshot: position, look_at, fov (degrees), turn [dx, dy] (mouse pixels), fly [right, up, forward] (world units), focus (an entity to frame). With no arguments, just returns the camera.",
            writes: false,
            params: || {
                json!({
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "look_at": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "fov": { "type": "number" },
                    "turn": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "fly": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "focus": { "type": "integer", "description": "An entity to frame" }
                })
            },
            required: &[],
        },
        Tool {
            name: "open_editor",
            description: "Open the Ponko editor on a project, for a person to see, and wait until it can be used. The tools for scenes (scene_hierarchy, place_asset, set_component, undo_edit, ...) then work on the level that is open in it: what they change is seen at once and is in its History, where the person can undo it; nothing is saved before save_edited_scene. It stays open when this session ends. If one is open already (list_instances, kind `editor`), use that one.",
            writes: true,
            params: || {
                json!({
                    "project": { "type": "string", "description": "The project's folder (default: this server's working directory)" },
                    "open": { "type": "string", "description": "A level or another file inside assets/ to open, e.g. levels/main.json" },
                    "timeout_secs": { "type": "integer", "minimum": 1, "description": "How long the start may take (default 600: in a checkout of the engine the editor is built first)" }
                })
            },
            required: &[],
        },
        Tool {
            name: "editor_batch",
            description: "Many changes in the editor as one named step to undo, or none of them if one fails. Use it for anything of more than a few changes: it is faster too. Each request is an endpoint method with its params, such as {\"method\": \"editor.place\", \"params\": {\"path\": \"props/lamp.json\", \"at\": [2, 0, 1]}, \"as\": \"lamp\"}; a later one says \"$lamp\" for the entity that made, or \"$lamp.entities.0\" for another part of its answer. Methods: editor.add {what, at, name} (`what` as in Add Entity: Cube, Point Light, Empty, ...), editor.place, editor.transform, editor.parent, editor.duplicate, editor.delete, editor.material, entity.spawn {components, name, parent}, component.set, component.remove, resource.set, editor.run {command, entities}; instance_capabilities with about: \"methods\" lists them all with their params.",
            writes: true,
            params: || {
                json!({
                    "name": { "type": "string", "description": "What the step is called in the editor's History, e.g. \"put lamps beside doors\"" },
                    "do": { "type": "array", "minItems": 1, "items": {
                        "type": "object",
                        "properties": {
                            "method": { "type": "string" },
                            "params": { "type": "object" },
                            "as": { "type": "string", "description": "A name for its answer, for later requests" }
                        },
                        "required": ["method"]
                    } }
                })
            },
            required: &["do"],
        },
        Tool {
            name: "editor_commands",
            description: "What the editor's menus and keys do, each with its id, menu, keys and whether it can run now, the project's own commands (menu Project) among them. For run_editor_command.",
            writes: false,
            params: || json!({ "search": { "type": "string", "description": "Only those with this in their name or id, e.g. \"align\"" } }),
            required: &[],
        },
        Tool {
            name: "run_editor_command",
            description: "Run a command of the editor's menus by its id from editor_commands, such as entity.group, play.start or project:Put Lamps, on what is selected or on `entities`.",
            writes: true,
            params: || {
                json!({
                    "command": { "type": "string" },
                    "entities": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Selected first: ids, or names that only one entity has" }
                })
            },
            required: &["command"],
        },
        Tool {
            name: "call_editor_method",
            description: "Call any other method of the editor, as instance_capabilities with about: \"methods\" lists them, e.g. editor.select {entities, look} (shows them to the person), editor.add {what, at}, editor.file {path, value} (reads or writes a material, a menu, project.json), editor.panel {panel}.",
            writes: true,
            params: || {
                json!({
                    "method": { "type": "string" },
                    "params": { "type": "object" }
                })
            },
            required: &["method"],
        },
        Tool {
            name: "quit_instance",
            description: "Ask a game to exit.",
            writes: true,
            params: no_params,
            required: &[],
        },
    ]
}

/// The endpoint methods an MCP tool needs from the game. `None` for an
/// unknown tool; empty for tools that work without one (or fall back).
fn tool_methods(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "search_docs" | "read_docs" | "list_instances" | "launch" | "launch_status" | "open_editor" | "read_logs"
        | "compare_images" => &[],
        "instance_info" => &["info"],
        "instance_capabilities" => &["capabilities"],
        "world_summary" => &["world.summary"],
        "list_entities" => &["entities.list"],
        "entity_stats" => &["entities.stats"],
        "get_entity" => &["entity.get"],
        "list_resources" => &["resources.list"],
        "get_resource" => &["resource.get"],
        "set_resource" => &["resource.set"],
        "system_timings" => &["systems.timings"],
        "ecs_diagnostics" => &["ecs.diagnostics"],
        "perf_report" => &["perf.get"],
        "shader_status" => &["shaders.status"],
        "record_trace" => &["perf.trace"],
        "slow_frames" => &["perf.slow_frames"],
        "perf_hud" => &["perf.hud"],
        "why_not_visible" => &["entity.why_not_visible"],
        "why_no_contact" => &["physics.why_no_contact"],
        "debug_draw" => &["debug.draw"],
        "console_help" => &["debug.console.help"],
        "run_console" => &["debug.console.run"],
        // Methods the game added; checked against its list when called.
        "call_game_method" => &[],
        "set_graphics_quality" => &["quality.set"],
        "list_events" => &["events.list"],
        "subscribe_events" => &["events.subscribe"],
        "take_events" => &["events.take"],
        "screenshot" => &["screenshot"],
        "record_clip" => &["clip.frames"],
        "set_camera" => &["camera.set"],
        "run_ticks" => &["info", "sim.step"],
        "watch" => &["info", "sim.step", "resource.get", "world.summary"],
        "run_input_scenario" => &[
            "info",
            "sim.step",
            "input.scenario.load",
            "input.scenario.status",
            "input.scenario.cancel",
        ],
        "cancel_input_scenario" => &["input.scenario.cancel"],
        "pause" => &["sim.pause"],
        "resume" => &["sim.resume"],
        "set_speed" => &["sim.speed"],
        "rewind" => &["sim.rewind"],
        "spawn_entity" => &["entity.spawn"],
        "despawn_entity" => &["entity.despawn"],
        "set_component" => &["component.set"],
        "remove_component" => &["component.remove"],
        "save_world" => &["world.save"],
        "load_world" => &["world.load"],
        "save_scene" => &["scene.save"],
        "load_scene" => &["scene.load"],
        "spawn_prefab" => &["prefab.spawn"],
        "save_prefab" => &["prefab.save"],
        "despawn_prefab" => &["prefab.despawn"],
        "quit_instance" => &["game.quit"],
        "pick_entity" => &["editor.pick"],
        "transform_entities" => &["editor.transform"],
        "drag_gizmo" => &["editor.drag"],
        "set_parent" => &["editor.parent"],
        "scene_hierarchy" => &["editor.hierarchy"],
        "list_assets" => &["editor.assets"],
        "image_limits" => &["assets.image_limits"],
        "place_asset" => &["editor.place"],
        "paint_material" => &["editor.material"],
        "delete_entities" => &["editor.delete"],
        "duplicate_entities" => &["editor.duplicate"],
        "editor_batch" => &["editor.batch"],
        "editor_commands" => &["editor.commands"],
        // Checked by the editor when it is called.
        "run_editor_command" | "call_editor_method" => &["editor.run"],
        "undo_edit" => &["editor.undo"],
        "redo_edit" => &["editor.redo"],
        "save_edited_scene" => &["editor.save"],
        "editor_document" => &["editor.document"],
        "set_camera_3d" => &["editor.camera"],
        _ => return None,
    })
}

/// Each MCP tool's availability for one game, from the game's method
/// report (`[{name, available, reason?}]`) and this server's mode.
fn tool_availability(methods: &[Value], read_only: bool) -> Vec<Value> {
    tools()
        .iter()
        .map(|t| {
            let refused = if read_only && t.writes {
                Some("changes the game and this server is read-only".to_string())
            } else {
                tool_methods(t.name).unwrap_or(&[]).iter().find_map(|m| {
                    match methods.iter().find(|x| x["name"] == *m) {
                        None => Some(format!("this game's engine has no `{m}` method")),
                        Some(x) if x["available"] == false => {
                            Some(x["reason"].as_str().unwrap_or("refused by the game").to_string())
                        }
                        Some(_) => None,
                    }
                })
            };
            match refused {
                Some(reason) => json!({ "name": t.name, "available": false, "reason": reason }),
                None => {
                    let mut tool = json!({ "name": t.name, "available": true });
                    // Accepted, but with less effect than in a windowed game.
                    let note = tool_methods(t.name)
                        .unwrap_or(&[])
                        .iter()
                        .find_map(|m| methods.iter().find(|x| x["name"] == *m)?.get("limited"));
                    if let Some(note) = note {
                        tool["limited"] = note.clone();
                    }
                    tool
                }
            }
        })
        .collect()
}

fn tool_schema(t: &Tool) -> Value {
    let mut props = (t.params)();
    if !WITHOUT_INSTANCE.contains(&t.name) {
        props.as_object_mut().unwrap().insert(
            "instance".into(),
            json!({ "type": ["string", "integer"], "description": INSTANCE_DOC }),
        );
    }
    json!({
        "name": t.name,
        "description": t.description,
        "inputSchema": arguments::schema(&props, t.required),
        "annotations": { "readOnlyHint": !t.writes, "destructiveHint": destructive(t.name) },
    })
}

/// Tools whose change can't simply be undone: they delete, replace the
/// whole world, write or overwrite files, or start or stop a process. MCP
/// clients use the hint to ask the user before calling them.
fn destructive(tool: &str) -> bool {
    matches!(
        tool,
        "despawn_entity"
            | "remove_component"
            | "quit_instance"
            | "launch"
            | "run_editor_command"
            | "call_editor_method"
            | "load_world"
            | "load_scene"
            | "save_scene"
            | "save_prefab"
            | "delete_entities"
            | "save_edited_scene"
            | "editor_document"
    )
}

// -------------------------------------------------------------------- server

/// The MCP server state. One per agent connection.
///
/// ```
/// use ponko_mcp::{Config, Server, json};
///
/// let mut server = Server::new(Config::from_env());
/// let reply = server.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).unwrap();
/// assert!(reply["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "list_instances"));
/// ```
pub struct Server {
    config: Config,
    /// The games this server started. They end with it.
    launches: Launches,
    /// The connections to games, kept between tool calls.
    connections: Connections,
    /// The guide and the API of the engines that were asked about.
    library: docs::Library,
}

impl Server {
    /// A server with `config`, before any request.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config,
            launches: Launches::default(),
            connections: Connections::default(),
            library: docs::Library::default(),
        }
    }

    /// Handles one JSON-RPC message. Returns the reply, or `None` for
    /// notifications (which get no reply). A tool that waits, such as
    /// `launch`, holds it up until it is done; [`serve_stdio`] answers other
    /// messages meanwhile.
    pub fn handle(&mut self, msg: &JsonValue) -> Option<JsonValue> {
        self.answer(msg, &Call::default())
    }

    /// [`handle`](Self::handle), for a tool call that can be cancelled.
    fn answer(&self, msg: &JsonValue, call: &Call) -> Option<JsonValue> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": self.visible_tools().iter().map(tool_schema).collect::<Vec<_>>() })),
            "tools/call" => Ok(self.call_tool(&params, call)),
            m if m.starts_with("notifications/") => return None,
            m => Err((-32601, format!("method not found: {m}"))),
        };
        let id = id?; // a request without id is a notification: no reply
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, message)) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
            }
        })
    }

    fn initialize(&self, params: &Value) -> Value {
        let asked = params["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSIONS[0]);
        let version = PROTOCOL_VERSIONS
            .iter()
            .find(|v| **v == asked)
            .unwrap_or(&PROTOCOL_VERSIONS[0]);
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "ponko-mcp", "version": env!("CARGO_PKG_VERSION") },
            "instructions": "Tools for Ponko games and the Ponko editor. Before you write code for the engine, look things up with search_docs: it knows the guide and the API of the version the project uses. To work with a running game, start with list_instances; if none is running, use launch (headless and paused by default). Then world_summary and list_entities to look around, run_ticks to advance the simulation, and get_entity / set_component to check and change state. Game tools take `instance`, optional when only one that runs can do it. To make or change a level with a person, use open_editor (or the editor that list_instances shows): the scene tools then change the level that is open there, as steps the person sees and can undo, and editor_batch does many as one. A running game has other entities than the level in the editor, with ids of their own. compare_images can compare local files without a game. Components that derive Component, Serialize and Deserialize can be read and written as JSON; a generic type also needs world.reflect::<T>() in setup."
        })
    }

    fn visible_tools(&self) -> Vec<Tool> {
        tools()
            .into_iter()
            .filter(|t| !(self.config.read_only && t.writes))
            .collect()
    }

    fn call_tool(&self, params: &Value, call: &Call) -> Value {
        let name = params["name"].as_str().unwrap_or("");
        let sent = params.get("arguments").unwrap_or(&Value::Null);
        let visible = self.visible_tools();
        let tool = visible.iter().find(|t| t.name == name);
        let args = match tool.map(|t| arguments::checked(name, &tool_schema(t)["inputSchema"], sent)) {
            Some(Err(e)) => return json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            Some(Ok(args)) => args,
            None => Value::Null,
        };
        let result = match tool {
            None if tools().iter().any(|t| t.name == name) => {
                Err(format!("`{name}` changes the game and this server is read-only"))
            }
            None => Err(format!("unknown tool `{name}`")),
            Some(_) if name == "screenshot" || name == "record_clip" => {
                let picture = if name == "screenshot" {
                    self.screenshot(&args)
                } else {
                    self.record_clip(&args)
                };
                return match picture {
                    Ok(content) => json!({ "content": content, "isError": false }),
                    Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
                };
            }
            Some(_) => self.run_tool(name, &args, call),
        };
        match result {
            Ok(v) => json!({
                "content": [{ "type": "text", "text": v.to_string() }],
                "isError": false,
            }),
            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
        }
    }

    /// Finds the instance an agent means, for `tool`.
    fn instance(&self, tool: &str, args: &Value) -> Result<Instance, String> {
        let mut found = self.find_instance(tool, args)?;
        found.launch = self.launches.of(&found);
        Ok(found)
    }

    fn find_instance(&self, tool: &str, args: &Value) -> Result<Instance, String> {
        let all = discover(&self.config.instances_dir, &self.connections);
        let wanted = match args.get("instance") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(v) => Some(v.to_string()),
        };
        let Some(wanted) = wanted else {
            // A game and the editor beside each other: many tools are only
            // for one of the two.
            let (there, mut all) = (all.len(), all);
            if there > 1 || all.iter().any(|i| i.kind() == "editor") {
                all.retain(|i| i.has(tool));
            }
            return match all.len() {
                1 => Ok(all.into_iter().next().unwrap()),
                0 if there > 0 => Err(format!(
                    "`{tool}` is for {}, and none is running",
                    if EDITOR_TOOLS.contains(&tool) {
                        "the editor (`open_editor` opens it)"
                    } else {
                        "a running game (`launch` starts one, and `run_editor_command` with play.start plays the level in the editor)"
                    }
                )),
                0 => Err(match self.launches.gone(None) {
                    Some((_, why)) => why,
                    None => "no game is running with the control endpoint on; start one with `launch`, or run it with PONKO_CONTROL=1".into(),
                }),
                n => Err(format!(
                    "{n} {} are running; pass `instance` (one of: {})",
                    if all.iter().all(|i| i.kind() == "game") { "games" } else { "programs that can do that" },
                    all.iter().map(|i| format!("{} \"{}\", {}", i.id(), i.name(), i.kind())).collect::<Vec<_>>().join("; ")
                )),
            };
        };
        let mut matches: Vec<Instance> = all
            .iter()
            .filter(|i| i.id() == wanted || i.pid().to_string() == wanted || i.port().to_string() == wanted)
            .cloned()
            .collect();
        if matches.is_empty() {
            matches = all.iter().filter(|i| i.name() == wanted).cloned().collect();
        }
        match matches.len() {
            1 => Ok(matches.pop().unwrap()),
            0 => Err((self.launches.gone(Some(&wanted)).map(|(_, why)| why))
                .unwrap_or_else(|| format!("no running instance `{wanted}`; see list_instances"))),
            _ => Err(format!(
                "several instances match `{wanted}`; pass the id from list_instances"
            )),
        }
    }

    fn run_tool(&self, name: &str, args: &Value, call: &Call) -> Result<Value, String> {
        let pass = |keys: &[&str]| {
            let mut m = Map::new();
            for k in keys {
                if let Some(v) = args.get(*k) {
                    m.insert((*k).into(), v.clone());
                }
            }
            Value::Object(m)
        };
        match name {
            "search_docs" => self.library.search(args),
            "read_docs" => self.library.read(args),
            "compare_images" => self.compare_images(args),
            "list_instances" => Ok(Value::Array(
                discover(&self.config.instances_dir, &self.connections)
                    .iter()
                    .map(|i| {
                        let mut v = i.public();
                        v["launched_here"] = json!(self.launches.of(i).is_some());
                        v
                    })
                    .collect(),
            )),
            "instance_info" => {
                let i = self.instance(name, args)?;
                let mut info = i.call("info", json!({}))?;
                info["name"] = json!(i.name());
                Ok(info)
            }
            "instance_capabilities" => self.capabilities(args),
            "world_summary" => self.instance(name, args)?.call("world.summary", json!({})),
            "list_entities" => self
                .instance(name, args)?
                .call("entities.list", pass(&["with", "where", "limit", "offset"])),
            "entity_stats" => self
                .instance(name, args)?
                .call("entities.stats", pass(&["fields", "with", "where"])),
            "get_entity" => self.instance(name, args)?.call("entity.get", pass(&["entity"])),
            "system_timings" => self.instance(name, args)?.call("systems.timings", json!({})),
            "ecs_diagnostics" => self
                .instance(name, args)?
                .call("ecs.diagnostics", pass(&["with", "limit"])),
            "perf_report" => self
                .instance(name, args)?
                .call("perf.get", pass(&["meshes", "profiling", "history", "gpu_allocations"])),
            "shader_status" => self.instance(name, args)?.call("shaders.status", json!({})),
            "record_trace" => self.instance(name, args)?.call("perf.trace", pass(&["frames", "path"])),
            "slow_frames" => self.instance(name, args)?.call("perf.slow_frames", json!({})),
            "perf_hud" => self.instance(name, args)?.call("perf.hud", pass(&["on"])),
            "why_not_visible" => self
                .instance(name, args)?
                .call("entity.why_not_visible", pass(&["entity"])),
            "why_no_contact" => self
                .instance(name, args)?
                .call("physics.why_no_contact", pass(&["a", "b"])),
            "debug_draw" => self
                .instance(name, args)?
                .call("debug.draw", pass(&["on", "views", "toggles", "clear"])),
            "console_help" => self.instance(name, args)?.call("debug.console.help", json!({})),
            "run_console" => self.instance(name, args)?.call("debug.console.run", pass(&["line"])),
            "call_game_method" => {
                let method = args
                    .get("method")
                    .and_then(Value::as_str)
                    .ok_or("`method` must be the name of a method the game added")?;
                let instance = self.instance(name, args)?;
                let methods = instance.call("methods", json!({}))?;
                let added = methods
                    .as_array()
                    .is_some_and(|all| all.iter().any(|m| m["name"] == method && m["added"] == true));
                if !added {
                    return Err(format!(
                        "`{method}` is not a method this game added (instance_capabilities lists them, marked `added`); engine methods have tools of their own"
                    ));
                }
                instance.call(method, args.get("params").cloned().unwrap_or_else(|| json!({})))
            }
            "set_graphics_quality" => self.instance(name, args)?.call("quality.set", pass(&["level"])),
            "list_resources" => self.instance(name, args)?.call("resources.list", json!({})),
            "get_resource" => self.instance(name, args)?.call("resource.get", pass(&["resource"])),
            "set_resource" => self
                .instance(name, args)?
                .call("resource.set", pass(&["resource", "value"])),
            "read_logs" => self.read_logs(args),
            "list_events" => self.instance(name, args)?.call("events.list", json!({})),
            "subscribe_events" => self
                .instance(name, args)?
                .call("events.subscribe", pass(&["types", "capacity"])),
            "take_events" => self.instance(name, args)?.call("events.take", json!({})),
            "set_camera" => self
                .instance(name, args)?
                .call("camera.set", pass(&["position", "zoom", "look_at"])),
            "launch" => self.launch(args, call),
            "open_editor" => self.open_editor(args, call),
            "editor_batch" => self.instance(name, args)?.call("editor.batch", pass(&["name", "do"])),
            "editor_commands" => self.instance(name, args)?.call("editor.commands", pass(&["search"])),
            "run_editor_command" => self
                .instance(name, args)?
                .call("editor.run", pass(&["command", "entities"])),
            "call_editor_method" => {
                let method = args["method"].as_str().unwrap_or_default();
                let editor = self.instance(name, args)?;
                if editor.kind() != "editor" {
                    return Err(format!(
                        "{} is a game, not the editor: call_game_method is for its own methods",
                        editor.id()
                    ));
                }
                editor.call(method, args.get("params").cloned().unwrap_or_else(|| json!({})))
            }
            "launch_status" => self.launches.status(args, call),
            "run_ticks" => self.run_ticks(args, call),
            "watch" => self.watch(args, call),
            "run_input_scenario" => self.run_input_scenario(args, call),
            "cancel_input_scenario" => self
                .instance(name, args)?
                .call("input.scenario.cancel", pass(&["reason"])),
            "pause" => self.instance(name, args)?.call("sim.pause", json!({})),
            "resume" => self.instance(name, args)?.call("sim.resume", json!({})),
            "set_speed" => self.instance(name, args)?.call("sim.speed", pass(&["speed"])),
            "rewind" => self
                .instance(name, args)?
                .call("sim.rewind", pass(&["ticks", "tick", "keep_seconds", "memory_mb"])),
            "spawn_entity" => self.instance(name, args)?.call("entity.spawn", pass(&["components"])),
            "despawn_entity" => self.instance(name, args)?.call("entity.despawn", pass(&["entity"])),
            "set_component" => self
                .instance(name, args)?
                .call("component.set", pass(&["entity", "component", "value"])),
            "remove_component" => self
                .instance(name, args)?
                .call("component.remove", pass(&["entity", "component"])),
            "save_world" => {
                // Replacing a file changes more than the game; a read-only
                // server may only make new ones.
                if self.config.read_only && args["overwrite"] == true {
                    return Err("this server is read-only: save_world may only write a new file (no overwrite)".into());
                }
                self.instance(name, args)?
                    .call("world.save", pass(&["path", "overwrite"]))
            }
            "load_world" => self.instance(name, args)?.call("world.load", pass(&["path"])),
            "save_scene" => self.instance(name, args)?.call("scene.save", pass(&["path"])),
            "load_scene" => self.instance(name, args)?.call("scene.load", pass(&["path"])),
            "spawn_prefab" => self.instance(name, args)?.call("prefab.spawn", pass(&["path", "at"])),
            "save_prefab" => self
                .instance(name, args)?
                .call("prefab.save", pass(&["entity", "path"])),
            "despawn_prefab" => self.instance(name, args)?.call("prefab.despawn", pass(&["entity"])),
            "quit_instance" => self.instance(name, args)?.call("game.quit", json!({})),
            "pick_entity" => self.instance(name, args)?.call("editor.pick", pass(&["at"])),
            "transform_entities" => self.instance(name, args)?.call(
                "editor.transform",
                pass(&["entities", "translate", "rotate", "scale", "space", "snap"]),
            ),
            "drag_gizmo" => self.instance(name, args)?.call(
                "editor.drag",
                pass(&["entities", "mode", "handle", "from", "to", "space", "snap"]),
            ),
            "set_parent" => self
                .instance(name, args)?
                .call("editor.parent", pass(&["entity", "parent"])),
            "scene_hierarchy" => self
                .instance(name, args)?
                .call("editor.hierarchy", pass(&["entity", "depth", "limit", "offset"])),
            "list_assets" => self
                .instance(name, args)?
                .call("editor.assets", pass(&["kind", "search", "limit", "offset"])),
            "image_limits" => self.instance(name, args)?.call("assets.image_limits", json!({})),
            "place_asset" => self
                .instance(name, args)?
                .call("editor.place", pass(&["path", "at", "screen", "snap"])),
            "paint_material" => self
                .instance(name, args)?
                .call("editor.material", pass(&["entity", "mesh", "material"])),
            "delete_entities" => self.instance(name, args)?.call("editor.delete", pass(&["entities"])),
            "duplicate_entities" => self
                .instance(name, args)?
                .call("editor.duplicate", pass(&["entities", "offset"])),
            "undo_edit" => self.instance(name, args)?.call("editor.undo", json!({})),
            "redo_edit" => self.instance(name, args)?.call("editor.redo", json!({})),
            "save_edited_scene" => self
                .instance(name, args)?
                .call("editor.save", pass(&["path", "as", "overwrite"])),
            "editor_document" => self
                .instance(name, args)?
                .call("editor.document", pass(&["new", "open", "reload"])),
            "set_camera_3d" => self.instance(name, args)?.call(
                "editor.camera",
                pass(&["position", "look_at", "fov", "turn", "fly", "focus"]),
            ),
            _ => Err(format!("unknown tool `{name}`")),
        }
    }

    /// The `instance_capabilities` tool: the game's own report plus which
    /// MCP tools it supports here, in short or what it says of `about`. Engines older than the `capabilities`
    /// method get a report that says what can't be known.
    fn capabilities(&self, args: &Value) -> Result<Value, String> {
        let i = self.instance("instance_capabilities", args)?;
        let mut report = match i.call("capabilities", json!({})) {
            Ok(r) => r,
            Err(e) if e.contains("unknown method") => {
                // Only names: an older engine can't say what it would refuse.
                let methods: Vec<Value> = i
                    .call("methods", json!({}))?
                    .as_array()
                    .map(|m| {
                        m.iter()
                            .map(|m| json!({ "name": m["name"], "about": m["about"], "available": null }))
                            .collect()
                    })
                    .unwrap_or_default();
                json!({
                    "format": "ponko-capabilities",
                    "version": null,
                    "supported": false,
                    "reason": "this game's engine predates the `capabilities` method: features, subsystems, method availability and schemas are unknown",
                    "engine_version": i.info.get("engine_version").cloned().unwrap_or(Value::Null),
                    "mode": match i.info.get("headless").and_then(Value::as_bool) {
                        Some(true) => json!("headless"),
                        Some(false) => json!("windowed"),
                        None => Value::Null,
                    },
                    "methods": methods,
                })
            }
            Err(e) => return Err(e),
        };
        let methods = report["methods"].as_array().cloned().unwrap_or_default();
        let mut tools = tool_availability(&methods, self.config.read_only);
        if report.get("supported") == Some(&json!(false)) {
            // Present methods may still be refused at run time: unknown, not available.
            for t in &mut tools {
                if t["available"] == true && !tool_methods(t["name"].as_str().unwrap_or("")).unwrap_or(&[]).is_empty() {
                    t["available"] = Value::Null;
                    t["reason"] = json!("unknown: the engine can't report availability");
                }
            }
        }
        report["name"] = json!(i.name());
        report["mcp"] = json!({ "read_only": self.config.read_only, "tools": tools });
        match args["about"].as_str() {
            Some(name) => capabilities::about(&report, name),
            None => Ok(capabilities::summary(&report)),
        }
    }

    fn compare_images(&self, args: &Value) -> Result<Value, String> {
        use ponko_image_diff::{Tolerance, compare_files};
        let a = args["a"].as_str().ok_or("`a` must be a PNG path")?;
        let channel = match args.get("tolerance") {
            None => 0,
            Some(v) => v.as_u64().filter(|n| *n <= 255).ok_or("`tolerance` must be 0..255")? as u8,
        };
        let threshold = match args.get("threshold") {
            None => 0.0,
            Some(v) => v
                .as_f64()
                .filter(|n| (0.0..=100.0).contains(n))
                .ok_or("`threshold` must be 0..100")?,
        };
        let edge = match args.get("edge") {
            None => 0,
            Some(v) => v.as_u64().filter(|n| *n <= 16).ok_or("`edge` must be 0..16")? as u32,
        };
        let heatmap = match args.get("heatmap") {
            None => None,
            Some(v) => Some(Path::new(v.as_str().ok_or("`heatmap` must be a path")?)),
        };
        let shot;
        let live = !args.as_object().is_some_and(|o| o.contains_key("b"));
        let b = if live {
            shot = self
                .instance("screenshot", args)?
                .call("screenshot", json!({ "max_size": 0 }))?;
            shot["path"]
                .as_str()
                .ok_or("the game didn't return a screenshot path")?
        } else {
            args["b"].as_str().ok_or("`b` must be a PNG path")?
        };
        let tolerance = Tolerance {
            channel,
            outliers: (threshold / 100.0) as f32,
            edge,
        };
        let compared = compare_files(Path::new(a), Path::new(b), tolerance, heatmap);
        // The live capture is a temporary file owned by this call.
        if live {
            let _ = std::fs::remove_file(b);
        }
        let summary = compared?;
        Ok(json!({ "summary": summary, "within": summary.within(tolerance), "heatmap": heatmap }))
    }

    /// The `screenshot` tool: the image plus a line saying where it is.
    fn screenshot(&self, args: &Value) -> Result<Value, String> {
        let max_size = match args.get("max_size") {
            None | Some(Value::Null) => 1024,
            Some(v) => v.as_u64().ok_or("`max_size` must be a whole number")?,
        };
        let mut params = json!({ "max_size": max_size });
        if let Some(path) = args.get("path").filter(|p| !p.is_null()) {
            params["path"] = path.clone();
        }
        let shot = self.instance("screenshot", args)?.call("screenshot", params)?;
        let path = shot["path"]
            .as_str()
            .ok_or("the game didn't say where it saved the screenshot")?;
        let png = std::fs::read(path).map_err(|e| format!("could not read {path}: {e}"))?;
        Ok(json!([
            { "type": "image", "data": base64(&png), "mimeType": "image/png" },
            { "type": "text", "text": format!("{}x{} screenshot, saved at {path}", shot["width"], shot["height"]) },
        ]))
    }

    /// The `record_clip` tool: the image plus when each frame was.
    fn record_clip(&self, args: &Value) -> Result<Value, String> {
        let mut params = json!({});
        for name in ["seconds", "frames", "max_size", "path"] {
            if let Some(value) = args.get(name).filter(|v| !v.is_null()) {
                params[name] = value.clone();
            }
        }
        let clip = self.instance("record_clip", args)?.call("clip.frames", params)?;
        let path = clip["path"]
            .as_str()
            .ok_or("the game didn't say where it saved the frames")?;
        let png = std::fs::read(path).map_err(|e| format!("could not read {path}: {e}"))?;
        let about = format!(
            "{} frames, {} in a row, at these seconds: {}; saved at {path}",
            clip["frames"], clip["columns"], clip["seconds"]
        );
        Ok(json!([
            { "type": "image", "data": base64(&png), "mimeType": "image/png" },
            { "type": "text", "text": about },
        ]))
    }

    fn run_ticks(&self, args: &Value, call: &Call) -> Result<Value, String> {
        let ticks = args["ticks"]
            .as_u64()
            .filter(|t| *t > 0)
            .ok_or("`ticks` must be a positive integer")?;
        let deadline = deadline_after(args["timeout_secs"].as_u64().unwrap_or(120));
        let i = self.instance("run_ticks", args)?;
        let start = paused_tick(&i)?;
        let begun = Instant::now();
        let info = step_and_wait(&i, start..start + ticks, &(start..start + ticks), deadline, call)?;
        Ok(json!({
            "ticks_run": ran(&info) - start,
            "seconds": begun.elapsed().as_secs_f64(),
            "status": info,
        }))
    }

    fn run_input_scenario(&self, args: &Value, call: &Call) -> Result<Value, String> {
        let max_ticks = args["max_ticks"].as_u64().unwrap_or(MAX_SCENARIO_TICKS);
        let deadline = deadline_after(args["timeout_secs"].as_u64().unwrap_or(120));
        let scenario = args
            .get("scenario")
            .filter(|s| s.is_object())
            .ok_or("`scenario` must be an object")?;
        let keep = args["keep_input_when_done"].as_bool().unwrap_or(false);
        let i = self.instance("run_input_scenario", args)?;
        paused_tick(&i)?; // refuses a running game, so the ticks are exactly the run's
        // The game checks the length and the steps before it touches a running
        // scenario, queues the run's own ticks, takes back the ones a failed
        // check leaves unrun, and releases the input when the run ends.
        let loaded = i.call_until(
            "input.scenario.load",
            json!({
                "scenario": scenario,
                "max_ticks": max_ticks,
                "queue_ticks": true,
                "keep_input_when_done": keep,
            }),
            deadline,
        )?;
        let duration = loaded["report"]["duration"].as_u64().unwrap_or(0);
        let outcome = (|| loop {
            let status = i.call_until("input.scenario.status", json!({}), deadline)?;
            if !matches!(status["status"].as_str(), Some("pending" | "running")) {
                return Ok(status);
            }
            if call.is_cancelled() {
                return Err("the call was cancelled".to_string());
            }
            let ran = status["ticks_run"].as_u64().unwrap_or(0);
            call.progress(ran as f64, Some(duration as f64), || {
                format!("{ran} of {duration} ticks")
            });
            if Instant::now() > deadline {
                return Err(format!(
                    "the scenario ran {} of {duration} ticks within the timeout",
                    status["ticks_run"]
                ));
            }
            std::thread::sleep(Duration::from_millis(2));
        })();
        match outcome {
            Ok(report) => Ok(json!({ "passed": report["status"] == "passed", "report": report })),
            Err(e) => {
                // Don't leave the game holding keys because this call gave up.
                let _ = i.call_even_late(
                    "input.scenario.cancel",
                    json!({ "reason": "the run_input_scenario call failed" }),
                );
                Err(e)
            }
        }
    }

    fn watch(&self, args: &Value, call: &Call) -> Result<Value, String> {
        let ticks = args["ticks"]
            .as_u64()
            .filter(|t| *t > 0)
            .ok_or("`ticks` must be a positive integer")?;
        let every = match args.get("every") {
            None | Some(Value::Null) => (ticks / 10).max(1),
            Some(v) => v
                .as_u64()
                .filter(|t| *t > 0)
                .ok_or("`every` must be a positive integer")?,
        };
        if ticks / every > MAX_SAMPLES {
            return Err(format!(
                "{} samples is too many (at most {MAX_SAMPLES}); raise `every`",
                ticks / every
            ));
        }
        let names = |key: &str| -> Result<Vec<String>, String> {
            match args.get(key) {
                None | Some(Value::Null) => Ok(Vec::new()),
                Some(v) => serde_json::from_value(v.clone()).map_err(|_| format!("`{key}` must be a list of names")),
            }
        };
        let (resources, count) = (names("resources")?, names("count")?);
        let deadline = deadline_after(args["timeout_secs"].as_u64().unwrap_or(300));
        let i = self.instance("watch", args)?;
        let mut done = paused_tick(&i)?;
        let end = done + ticks;
        let whole = done..end;
        let sample = |i: &Instance, info: &Value, ms_per_tick: Value| -> Result<Value, String> {
            let mut out =
                json!({ "tick": info["tick"], "entities": info["entities"], "wall_ms_per_tick": ms_per_tick });
            if !resources.is_empty() {
                let mut values = serde_json::Map::new();
                for r in &resources {
                    values.insert(r.clone(), i.call("resource.get", json!({ "resource": r }))?);
                }
                out["resources"] = Value::Object(values);
            }
            if !count.is_empty() {
                let mut counts = serde_json::Map::new();
                for c in &count {
                    let having = i.call("entities.stats", json!({ "with": [c] }))?;
                    counts.insert(c.clone(), having["entities"].clone());
                }
                out["counts"] = Value::Object(counts);
            }
            Ok(out)
        };
        let mut samples = vec![sample(&i, &i.call("info", json!({}))?, Value::Null)?];
        while done < end {
            let step = every.min(end - done);
            let begun = Instant::now();
            let info = step_and_wait(&i, done..done + step, &whole, deadline, call)?;
            // Wall time includes the polling round trips: an upper bound.
            let ms = begun.elapsed().as_secs_f64() * 1000.0 / step as f64;
            done = ran(&info);
            samples.push(sample(&i, &info, json!((ms * 1000.0).round() / 1000.0))?);
        }
        Ok(json!({ "ticks_run": ticks, "every": every, "samples": samples }))
    }

    fn launch(&self, args: &Value, call: &Call) -> Result<Value, String> {
        let flag = |k: &str| args[k].as_bool().unwrap_or(true);
        let cwd = args["cwd"]
            .as_str()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let program = args["program"].as_str();
        let mut cmd = match program {
            // An executable that is already built: started as it is.
            Some(program) => Command::new(program),
            None => Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())),
        };
        cmd.current_dir(&cwd);
        if program.is_none() {
            cmd.arg("run");
            if flag("release") {
                cmd.arg("--release");
            }
            for (key, opt) in [("package", "-p"), ("example", "--example"), ("bin", "--bin")] {
                if let Some(v) = args[key].as_str() {
                    cmd.args([opt, v]);
                }
            }
            // Release builds honor PONKO_CONTROL only with the engine's
            // `control-env` feature, so a shipped game never opens a port.
            let control_env = if flag("release") {
                control_env_feature(&cwd, args["package"].as_str())
            } else {
                None
            };
            let list = launch_features(args, control_env.as_deref());
            if !list.is_empty() {
                cmd.args(["--features", &list.join(",")]);
            }
        }
        if let Some(extra) = args["args"].as_array() {
            if program.is_none() {
                cmd.arg("--");
            }
            cmd.args(extra.iter().filter_map(Value::as_str));
        }
        let launch = self.launches.start(cmd, args, &self.config, &self.connections)?;
        if flag("wait") {
            self.launches.ready(&launch, call)
        } else {
            Ok(launch.report())
        }
    }

    /// Starts the editor as `ponko editor` does: the program beside this
    /// one, or the one that is installed.
    fn open_editor(&self, args: &Value, call: &Call) -> Result<Value, String> {
        let project = PathBuf::from(args["project"].as_str().unwrap_or("."));
        if !project.join("Cargo.toml").is_file() {
            return Err(format!("{} has no Cargo.toml: it isn't a project", project.display()));
        }
        let own = std::env::current_exe().ok();
        let beside = |name: &str| {
            let file = own
                .as_ref()?
                .with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            file.is_file().then_some(file)
        };
        let mut cmd = match (beside("ponko_editor"), beside("ponko")) {
            (Some(editor), _) => Command::new(editor),
            (None, ponko) => {
                let mut cmd = Command::new(ponko.unwrap_or_else(|| "ponko".into()));
                cmd.arg("editor");
                cmd
            }
        };
        cmd.arg(&project);
        if let Some(open) = args["open"].as_str() {
            cmd.args(["--open", open]);
        }
        let launch = self.launches.start_editor(cmd, args, &self.config, &self.connections)?;
        self.launches.ready(&launch, call)
    }

    fn read_logs(&self, args: &Value) -> Result<Value, String> {
        let lines = args["lines"].as_u64().unwrap_or(100) as usize;
        let i = match self.instance("read_logs", args) {
            Ok(i) => i,
            // Of a game that is over, its file is still there.
            Err(e) => {
                let wanted = args.get("instance").filter(|v| !v.is_null());
                let wanted = wanted.map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string));
                let Some((over, _)) = self.launches.gone(wanted.as_deref()) else {
                    return Err(e);
                };
                return Ok(json!({ "log_file": over.log(), "text": tail(over.log(), lines), "ended": over.end() }));
            }
        };
        // The game keeps its own recent output: works for any game, also
        // mid-frame. Older engines don't have `logs.get`; then the log file
        // of a game started with `launch`.
        let mut params = json!({ "lines": lines });
        if let Some(since) = args.get("since").and_then(Value::as_u64) {
            params["since"] = json!(since);
        }
        let kept = i.call("logs.get", params);
        if let Ok(logs) = &kept {
            let text: Vec<&str> = logs["lines"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            return Ok(json!({ "text": text.join("\n"), "next": logs["next"], "missed": logs["missed"] }));
        }
        let Some(id) = i.info["launch_id"].as_str() else {
            return Err(kept.unwrap_err());
        };
        let path = (i.launch.as_ref().map(|l| l.log().to_path_buf()))
            .unwrap_or_else(|| self.config.logs_dir.join(format!("{id}.log")));
        Ok(json!({ "log_file": path, "text": tail(&path, lines) }))
    }
}

fn tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Runs the server on stdin/stdout until stdin closes, then ends the games
/// that `launch` started without `keep`.
///
/// Other messages are answered while a tool waits for a build or for ticks. A
/// `notifications/cancelled` stops such a call, and one with a progress token
/// tells how far it is.
///
/// # Errors
///
/// If reading stdin or writing stdout fails. A line that isn't JSON is not an
/// error: it gets a JSON-RPC parse-error reply and the server carries on.
///
/// ```no_run
/// ponko_mcp::serve_stdio(ponko_mcp::Config::from_env()).unwrap();
/// ```
pub fn serve_stdio(config: Config) -> std::io::Result<()> {
    calls::serve(Server::new(config), std::io::stdin().lock(), std::io::stdout())
}

/// Standard base64 with padding (what MCP image content uses).
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Most samples one `watch` call returns.
const MAX_SAMPLES: u64 = 1000;
/// The longest a tool call may wait, whatever `timeout_secs` asks for (a year).
const MAX_WAIT_SECS: u64 = 365 * 24 * 3600;

/// When a call that may wait `secs` seconds must give up. Huge values are
/// clamped: adding them to `Instant::now()` would overflow and panic.
fn deadline_after(secs: u64) -> Instant {
    let now = Instant::now();
    now.checked_add(Duration::from_secs(secs.min(MAX_WAIT_SECS)))
        .unwrap_or(now)
}
/// The longest scenario `run_input_scenario` accepts unless told otherwise.
const MAX_SCENARIO_TICKS: u64 = 100_000;

/// How many ticks a game has run ([`ran`]) that is paused; an error if it's
/// running, since "exactly N ticks" can't hold then.
fn paused_tick(i: &Instance) -> Result<u64, String> {
    let info = i.call("info", json!({}))?;
    if info["paused"] != json!(true) {
        return Err("the simulation is running; call `pause` first so exactly N ticks run".into());
    }
    Ok(ran(&info))
}

/// How many ticks a game has run, from its `info` and the like. Unlike its
/// tick that never goes down: a game may take itself back in time.
fn ran(info: &Value) -> u64 {
    // A game built with an engine before `ran` has only its tick.
    info["ran"].as_u64().or(info["tick"].as_u64()).unwrap_or(0)
}

/// Runs the ticks `ticks` of a paused game and waits for them; returns its
/// `info`. They are part of the ticks `whole` that `call` is for.
fn step_and_wait(
    i: &Instance,
    ticks: Range<u64>,
    whole: &Range<u64>,
    deadline: Instant,
    call: &Call,
) -> Result<Value, String> {
    let Range { start, end } = ticks;
    let total = whole.end - whole.start;
    i.call_until("sim.step", json!({ "ticks": end - start }), deadline)?;
    loop {
        let info = i.call_until("info", json!({}), deadline);
        let late = Instant::now() > deadline || call.is_cancelled();
        let now = info.as_ref().map_or(0, ran);
        match info {
            Ok(info) if now >= end => return Ok(info),
            _ if late => return stop_steps(i, start, end - start),
            Ok(_) => {
                let ran = now.saturating_sub(whole.start);
                call.progress(ran as f64, Some(total as f64), || format!("{ran} of {total} ticks"));
            }
            Err(e) => return Err(e),
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Out of time: takes back the ticks that did not run, so that the game stands
/// still for whoever looks at it next.
fn stop_steps(i: &Instance, start: u64, ticks: u64) -> Result<Value, String> {
    let end = start + ticks;
    match i.call_even_late("sim.cancel_steps", json!({ "until": end })) {
        Ok(stopped) if ran(&stopped) >= end => i.call("info", json!({})),
        Ok(stopped) => Err(format!(
            "only {} of {ticks} ticks ran within the timeout; the game stopped at tick {} and runs no more of them",
            ran(&stopped).saturating_sub(start),
            stopped["tick"]
        )),
        Err(e) => Err(format!(
            "not all of {ticks} ticks ran within the timeout, and the game is still in one: it stops after that ({e})"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in endpoint on its own thread. `serve(connection, request)`
    /// answers the `request`-th request (from 0) on the `connection`-th
    /// connection (from 0): a reply line, or `None` to close the connection
    /// without one. It closes a connection after `per_connection` replies.
    /// Returns the instance and the thread, which ends after `connections`
    /// connections and says how many requests it read.
    fn fake_game(
        connections: usize,
        per_connection: usize,
        serve: impl Fn(usize, usize, &Value) -> Option<Value> + Send + 'static,
    ) -> (Instance, std::thread::JoinHandle<usize>) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let game = std::thread::spawn(move || {
            let mut requests = 0;
            for connection in 0..connections {
                let (stream, _) = listener.accept().unwrap();
                let mut writer = stream.try_clone().unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                for request in 0..per_connection {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    requests += 1;
                    let msg: Value = serde_json::from_str(&line).unwrap();
                    match serve(connection, request, &msg) {
                        Some(reply) => writeln!(writer, "{reply}").unwrap(),
                        None => break,
                    }
                }
            }
            requests
        });
        let instance = Instance {
            info: json!({ "pid": 1, "port": port, "token": "t", "name": "fake" }),
            file: PathBuf::new(),
            connections: Connections::default(),
            launch: None,
        };
        (instance, game)
    }

    fn answer(msg: &Value, result: Value) -> Option<Value> {
        Some(json!({ "id": msg["id"], "result": result }))
    }

    #[test]
    fn calls_share_one_connection() {
        let (game, server) = fake_game(1, usize::MAX, |connection, request, msg| {
            answer(msg, json!({ "connection": connection, "request": request }))
        });
        for i in 0..5 {
            assert_eq!(
                game.call("info", json!({})).unwrap(),
                json!({ "connection": 0, "request": i })
            );
        }
        game.connections.keep_only(&[]); // closes it, so the game's thread ends
        assert_eq!(server.join().unwrap(), 5);
    }

    #[test]
    fn a_connection_the_game_closed_is_replaced_without_an_error() {
        // Like the browser bridge: one request per connection, then it hangs up.
        let (game, server) = fake_game(3, 1, |connection, _, msg| answer(msg, json!(connection)));
        for i in 0..3 {
            assert_eq!(game.call("info", json!({})).unwrap(), json!(i));
        }
        game.connections.keep_only(&[]);
        assert_eq!(server.join().unwrap(), 3);
    }

    #[test]
    fn a_connection_that_breaks_under_a_request_is_retried_once() {
        // The game reads the second request on the kept connection and
        // closes it without a reply; the call asks again on a new one.
        let (game, server) = fake_game(2, usize::MAX, |connection, request, msg| {
            (connection == 1 || request == 0)
                .then(|| answer(msg, json!(connection)))
                .flatten()
        });
        assert_eq!(game.call("info", json!({})).unwrap(), json!(0));
        assert_eq!(game.call("info", json!({})).unwrap(), json!(1));
        game.connections.keep_only(&[]);
        assert_eq!(server.join().unwrap(), 3);

        // Only once: a game that hangs up on every request is an error.
        let (game, server) = fake_game(2, usize::MAX, |_, _, _| None);
        let error = game.call("info", json!({})).unwrap_err();
        assert!(error.contains("not reachable"), "{error}");
        assert!(game.connections.map().is_empty(), "a failed connection isn't kept");
        drop(TcpStream::connect(game.addr()).unwrap()); // the second connection it waits for
        server.join().unwrap();
    }

    #[test]
    fn a_reply_to_another_request_is_an_error_and_ends_the_connection() {
        let (game, server) = fake_game(2, usize::MAX, |connection, _, msg| match connection {
            0 => Some(json!({ "id": msg["id"].as_u64().unwrap() + 1000, "result": "stale" })),
            _ => answer(msg, json!("fresh")),
        });
        let error = game.call("info", json!({})).unwrap_err();
        assert!(error.contains("instead of"), "{error}");
        assert_eq!(game.call("info", json!({})).unwrap(), json!("fresh"));
        game.connections.keep_only(&[]);
        assert_eq!(server.join().unwrap(), 2);
    }

    #[test]
    fn a_huge_timeout_is_clamped_instead_of_overflowing_the_clock() {
        let now = Instant::now();
        for secs in [0, 1, MAX_WAIT_SECS, u64::MAX] {
            let deadline = deadline_after(secs);
            assert!(deadline >= now);
            assert!(deadline <= now + Duration::from_secs(MAX_WAIT_SECS + 5));
        }
    }

    #[test]
    fn base64_matches_the_rfc_examples() {
        for (input, want) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), want);
        }
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
    }

    #[test]
    fn discovery_removes_dead_entries_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("ponko-mcp-discover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Port 1 is never listening: a crashed game's entry.
        let dead = dir.join("4242-1.json");
        std::fs::write(&dead, r#"{"pid": 4242, "port": 1, "token": "t", "name": "gone"}"#).unwrap();
        let mismatch = dir.join("4242-2.json"); // name and content disagree: not ours
        std::fs::write(&mismatch, r#"{"pid": 1, "port": 1, "token": "t"}"#).unwrap();
        let save = dir.join("checkpoint.json");
        std::fs::write(&save, r#"{"format": "crabby-world"}"#).unwrap();
        let note = dir.join("notes.txt");
        std::fs::write(&note, "hi").unwrap();

        assert!(discover(&dir, &Connections::default()).is_empty());
        assert!(!dead.exists(), "dead registry entries are cleaned up");
        assert!(
            mismatch.exists() && save.exists() && note.exists(),
            "other files are left alone"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tools_that_replace_state_or_write_files_are_destructive() {
        let tools = tools();
        for name in [
            "launch",
            "load_world",
            "load_scene",
            "save_scene",
            "save_prefab",
            "despawn_entity",
            "remove_component",
            "quit_instance",
            "delete_entities",
            "save_edited_scene",
        ] {
            let t = tools
                .iter()
                .find(|t| t.name == name)
                .unwrap_or_else(|| panic!("no tool {name}"));
            let schema = tool_schema(t);
            assert_eq!(schema["annotations"]["destructiveHint"], true, "{name}");
            assert_eq!(schema["annotations"]["readOnlyHint"], false, "{name}");
        }
        // Read-only tools leave the game as it was (save_world and
        // screenshot only add files), and MCP ignores the hint on them.
        for t in &tools {
            if !t.writes {
                assert!(!destructive(t.name), "{} is read-only but marked destructive", t.name);
            }
        }
        assert_eq!(
            tool_schema(tools.iter().find(|t| t.name == "spawn_entity").unwrap())["annotations"]["destructiveHint"],
            false
        );
    }

    #[test]
    fn release_launches_add_control_env_once() {
        let args = json!({ "features": ["physics"] });
        assert_eq!(
            launch_features(&args, Some("engine/control-env")),
            ["physics", "engine/control-env"]
        );
        assert_eq!(launch_features(&args, None), ["physics"]);
        assert_eq!(
            launch_features(&json!({}), Some("ponko/control-env")),
            ["ponko/control-env"]
        );
        // Any spelling the caller already chose is kept, not doubled.
        for own in ["engine/control-env", "ponko/control-env", "control-env"] {
            let args = json!({ "features": [own] });
            assert_eq!(launch_features(&args, Some("ponko/control-env")), [own]);
        }
        assert!(crate::CONTROL_ENV_IGNORED.starts_with("ponko: PONKO_CONTROL"));
    }

    #[test]
    fn the_control_env_feature_uses_the_games_name_for_the_engine() {
        let metadata = json!({ "packages": [
            { "name": "ponko", "manifest_path": "/w/Cargo.toml", "dependencies": [] },
            { "name": "renamed", "manifest_path": "/w/games/renamed/Cargo.toml", "dependencies": [
                { "name": "serde", "rename": null, "kind": null },
                { "name": "ponko", "rename": "engine", "kind": null },
            ] },
            { "name": "plain", "manifest_path": "/w/games/plain/Cargo.toml", "dependencies": [
                { "name": "ponko", "rename": null, "kind": "dev" },
            ] },
            { "name": "both", "manifest_path": "/w/games/both/Cargo.toml", "dependencies": [
                { "name": "ponko", "rename": "dev-engine", "kind": "dev" },
                { "name": "ponko", "rename": "engine", "kind": null },
            ] },
            { "name": "indirect", "manifest_path": "/w/games/indirect/Cargo.toml", "dependencies": [
                { "name": "my-framework", "rename": null, "kind": null },
                { "name": "ponko", "rename": null, "kind": "build" },
            ] },
        ] });
        let feature = |cwd: &str, package: Option<&str>| control_env_feature_in(&metadata, Path::new(cwd), package);
        assert_eq!(feature("/w", None).as_deref(), Some("ponko/control-env"));
        assert_eq!(
            feature("/w/games/renamed/src", None).as_deref(),
            Some("engine/control-env")
        );
        assert_eq!(feature("/w", Some("renamed")).as_deref(), Some("engine/control-env"));
        // A dev-dependency alone doesn't count; a normal one wins over it.
        assert_eq!(feature("/w/games/plain", None), None);
        assert_eq!(feature("/w/games/both", None).as_deref(), Some("engine/control-env"));
        // No direct dependency (only through another crate, or a build
        // script's): no feature.
        assert_eq!(feature("/w/games/indirect", None), None);
        assert_eq!(feature("/w", Some("missing")), None);
        assert_eq!(feature("/elsewhere", None), None);
    }

    #[test]
    fn a_renamed_engine_dependency_is_found_with_cargo_metadata() {
        let engine = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        let game = std::env::temp_dir().join(format!("ponko-mcp-renamed-{}", random_id()));
        std::fs::create_dir_all(game.join("src")).unwrap();
        std::fs::write(
            game.join("Cargo.toml"),
            format!(
                "[package]\nname = \"my-game\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
                 [dependencies]\nengine = {{ package = \"ponko\", path = {:?} }}\n\n[workspace]\n",
                // Cargo doesn't take Windows' verbatim `\\?\` prefix,
                // which canonicalize adds.
                engine.to_str().unwrap().trim_start_matches(r"\\?\")
            ),
        )
        .unwrap();
        std::fs::write(game.join("src/main.rs"), "fn main() {}\n").unwrap();
        let feature = control_env_feature(&game, None);
        let by_name = control_env_feature(&game, Some("my-game"));
        std::fs::remove_dir_all(&game).unwrap();
        assert_eq!(feature.as_deref(), Some("engine/control-env"));
        assert_eq!(by_name.as_deref(), Some("engine/control-env"));
        // The engine's own folder.
        assert_eq!(control_env_feature(&engine, None).as_deref(), Some("ponko/control-env"));
    }

    #[test]
    fn launch_overrides_replace_the_launch_defaults_and_nothing_else() {
        let mut cmd = Command::new("game");
        cmd.env("PONKO_START_PAUSED", "1");
        launches::apply_env(
            &mut cmd,
            json!({"PONKO_START_PAUSED": "0", "UNITS": 400}).as_object().unwrap(),
        );
        let env: Vec<_> = cmd.get_envs().collect();
        let get = |key: &str| env.iter().find(|(name, _)| *name == key).and_then(|(_, v)| *v);
        assert_eq!(get("PONKO_START_PAUSED"), Some(std::ffi::OsStr::new("0")));
        assert_eq!(get("UNITS"), Some(std::ffi::OsStr::new("400")));
        assert_eq!(env.len(), 2, "no other spellings are added: {env:?}");
    }

    #[test]
    fn every_tool_names_the_methods_it_needs() {
        for t in tools() {
            assert!(tool_methods(t.name).is_some(), "add `{}` to tool_methods", t.name);
        }
        assert!(tool_methods("nope").is_none());
    }

    #[test]
    fn tool_availability_follows_the_game_and_the_server_mode() {
        let methods = vec![
            json!({ "name": "info", "available": true }),
            json!({ "name": "screenshot", "available": false, "reason": "headless games have no window" }),
            json!({ "name": "entity.spawn", "available": true }),
        ];
        let find = |list: &[Value], name: &str| list.iter().find(|t| t["name"] == name).unwrap().clone();
        let all = tool_availability(&methods, false);
        assert_eq!(all.len(), tools().len());
        assert_eq!(find(&all, "instance_info")["available"], true);
        assert_eq!(find(&all, "list_instances")["available"], true, "needs no game method");
        let shot = find(&all, "screenshot");
        assert_eq!(
            (shot["available"].clone(), shot["reason"].clone()),
            (json!(false), json!("headless games have no window"))
        );
        let missing = find(&all, "save_world");
        assert_eq!(missing["available"], false);
        assert!(
            missing["reason"].as_str().unwrap().contains("no `world.save`"),
            "{missing}"
        );
        assert_eq!(find(&all, "spawn_entity")["available"], true);
        let read_only = tool_availability(&methods, true);
        let spawn = find(&read_only, "spawn_entity");
        assert_eq!(spawn["available"], false);
        assert!(spawn["reason"].as_str().unwrap().contains("read-only"));
        assert_eq!(find(&read_only, "instance_info")["available"], true);
    }

    #[test]
    fn a_tool_finds_the_editor_or_the_game_that_has_it() {
        let dir = std::env::temp_dir().join(format!("ponko-mcp-kinds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let open = |kind: &str| {
            let about = ponko::endpoint::About {
                name: kind.into(),
                kind: kind.into(),
                ..Default::default()
            };
            let endpoint = ponko::endpoint::Endpoint::open(&about, "the test", || {}).unwrap();
            let file = endpoint.file().unwrap().to_path_buf();
            std::fs::copy(&file, dir.join(file.file_name().unwrap())).unwrap();
            std::thread::spawn(move || {
                while let Some(asked) = endpoint.wait(Duration::from_secs(20)) {
                    let methods = json!([{ "name": "methods" }, { "name": "editor.batch" }, { "name": "entity.get" }]);
                    let over = asked.method() == "over";
                    asked.answer(Ok(methods));
                    if over {
                        break;
                    }
                }
            });
        };
        open("editor");
        let server = Server::new(Config {
            instances_dir: dir.clone(),
            logs_dir: dir.join("logs"),
            read_only: false,
        });
        let kind = |tool: &str| server.instance(tool, &json!({})).map(|i| i.kind().to_string());
        assert_eq!(kind("get_entity").as_deref(), Ok("editor"));
        open("game");
        assert_eq!(kind("editor_batch").as_deref(), Ok("editor"));
        assert_eq!(kind("run_ticks").as_deref(), Ok("game"), "the editor has no ticks");
        assert_eq!(kind("call_game_method").as_deref(), Ok("game"));
        let both = kind("get_entity").unwrap_err();
        assert!(
            both.contains("\"editor\", editor") && both.contains("\"game\", game"),
            "{both}"
        );
        for i in discover(&dir, &server.connections) {
            let _ = i.call("over", json!({}));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An engine from before `capabilities`: knows `methods` only.
    #[test]
    fn older_engines_report_capabilities_as_unknown() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = std::thread::spawn(move || {
            let mut answered = 0;
            while answered < 2 {
                let (stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                // Discovery connects just to see the game is alive.
                if BufReader::new(stream.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap_or(0)
                    == 0
                {
                    continue;
                }
                answered += 1;
                let req: Value = serde_json::from_str(&line).unwrap();
                let reply = match req["method"].as_str().unwrap() {
                    "methods" => json!({ "id": req["id"], "result": [
                        { "name": "info", "about": "status" },
                        { "name": "screenshot", "about": "a frame" },
                    ] }),
                    m => {
                        json!({ "id": req["id"], "error": format!("unknown method `{m}` (call `methods` for the list)") })
                    }
                };
                writeln!(&stream, "{reply}").unwrap();
            }
        });
        let dir = std::env::temp_dir().join(format!("ponko-mcp-old-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pid = std::process::id();
        let entry = json!({ "name": "old", "pid": pid, "port": port, "token": "t", "headless": true, "engine_version": "0.0.0" });
        std::fs::write(dir.join(format!("{pid}-{port}.json")), entry.to_string()).unwrap();
        let server = Server::new(Config {
            instances_dir: dir.clone(),
            logs_dir: dir.join("logs"),
            read_only: false,
        });
        let caps = server.capabilities(&json!({ "about": "everything" })).unwrap();
        fake.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            (caps["supported"].clone(), caps["version"].clone()),
            (json!(false), Value::Null)
        );
        assert!(caps["reason"].as_str().unwrap().contains("predates"));
        assert_eq!(
            (caps["mode"].clone(), caps["engine_version"].clone()),
            (json!("headless"), json!("0.0.0"))
        );
        assert!(
            caps["methods"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| m["available"].is_null())
        );
        let tools = caps["mcp"]["tools"].as_array().unwrap();
        let find = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap();
        assert!(find("screenshot")["available"].is_null(), "present but unknown");
        assert_eq!(find("save_world")["available"], false, "absent method");
        assert_eq!(find("list_instances")["available"], true);
    }

    #[test]
    fn registry_names_parse() {
        assert_eq!(registry_name(Path::new("/x/123-4567.json")), Some((123, 4567)));
        assert_eq!(registry_name(Path::new("/x/checkpoint.json")), None);
        assert_eq!(registry_name(Path::new("/x/1-99999.json")), None); // not a port
        assert_eq!(registry_name(Path::new("/x/1-2.txt")), None);
    }
}
