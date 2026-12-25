//! `ponko run --web`: builds the game for the browser, serves it from this
//! computer and builds it again when its code is saved. The page then loads
//! again by itself; a saved asset goes into the running game.
//!
//! The files are the project's own: nothing is packed or cooked, and the
//! build is a debug build (without its debug info, which a browser can't
//! show and which would make the page five times bigger).

use super::layout::{self, FileCopy, ISOLATION_HEADERS};
use super::{Options, Project, WASM, bindgen, build, game, program, project, tools};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The port tried first, and how many after it when it is taken.
const PORT: u16 = 8000;
const PORTS: u16 = 20;
/// How often the files are looked at.
const LOOK_EVERY: Duration = Duration::from_millis(300);
/// The script the page gets.
const LIVE: &str = include_str!("live.html");
/// Where it listens.
const LIVE_AT: &str = "ponko-live";

/// What `ponko run --web` was asked for.
#[derive(Default)]
pub(crate) struct Serve {
    /// The program, the features and the profile.
    pub options: Options,
    /// Install what is missing of Rust without asking.
    pub yes: bool,
    /// Let other devices on the network play too.
    pub lan: bool,
    pub port: Option<u16>,
    /// Open the page in the browser.
    pub open: bool,
}

/// Runs until the process is stopped.
pub(crate) fn run(mut serve: Serve, cwd: &Path) -> Result<String, String> {
    serve.options.web = true;
    if serve.options.profile.is_none() {
        serve.options.profile = Some("dev".into());
        serve.options.config = vec![
            "profile.dev.debug=false".into(),
            "profile.dev.package.\"*\".debug=false".into(),
        ];
    }
    let project = project(&serve.options, cwd)?;
    let target = program(&serve.options, &project.package)?;
    tools::check_web(&serve.options, &project, serve.yes)?;
    // Before the build, so a port that is taken is said at once.
    let (listener, port) = listen(serve.lan, serve.port)?;

    let site = Arc::new(Site::new(serve.lan, serve.options.threads));
    let mut maker = Maker {
        options: serve.options,
        project,
        target,
        code: HashMap::new(),
        assets: BTreeMap::new(),
        builds: 0,
    };
    maker.refresh(&site)?;
    maker.make(&site)?;

    let serving = site.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let site = serving.clone();
            std::thread::spawn(move || site.answer(stream));
        }
    });
    let here = format!("http://localhost:{port}");
    println!(
        "ponko: playing at {here}{}",
        match lan_address().filter(|_| serve.lan) {
            Some(ip) => format!(
                ", on this network at http://{ip}:{port}\n\
                 ponko: over the network a browser gives a page without https no WebGPU and no threads"
            ),
            None => String::new(),
        }
    );
    println!("ponko: save a file to see it there; stop with Ctrl-C");
    let _ = std::io::stdout().flush();
    if serve.open {
        open(&here);
    }
    loop {
        std::thread::sleep(LOOK_EVERY);
        maker.look(&site);
    }
}

/// Opens `address` in the person's browser, if there is one.
fn open(address: &str) {
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/C", "start", ""]);
        cmd
    } else {
        std::process::Command::new("xdg-open")
    };
    // The address is printed: without a browser nothing is lost.
    let _ = command
        .arg(address)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Whether a person sees the output: then the page opens by itself.
pub(crate) fn somebody_watches() -> bool {
    std::io::stdout().is_terminal()
}

/// Listens on `port`, or on the first free one from [`PORT`] on.
fn listen(lan: bool, port: Option<u16>) -> Result<(TcpListener, u16), String> {
    let ip = if lan {
        Ipv4Addr::UNSPECIFIED
    } else {
        Ipv4Addr::LOCALHOST
    };
    let bind = |port: u16| {
        let listener = TcpListener::bind(SocketAddr::from((ip, port)))?;
        let port = listener.local_addr()?.port();
        Ok::<_, std::io::Error>((listener, port))
    };
    if let Some(port) = port {
        return bind(port).map_err(|e| format!("can't listen on port {port}: {e}"));
    }
    let mut last = None;
    for port in PORT..PORT + PORTS {
        match bind(port) {
            Ok(found) => return Ok(found),
            Err(e) => last = Some(e),
        }
    }
    Err(format!(
        "no port from {PORT} to {} is free ({}): name one with --port",
        PORT + PORTS - 1,
        last.map(|e| e.to_string()).unwrap_or_default()
    ))
}

/// This computer's address on its network: the one it would send from (a
/// UDP socket that is only connected sends nothing).
fn lan_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// When a file was saved, and its length.
type Stamp = (Option<SystemTime>, u64);

fn stamp(file: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(file).ok()?;
    meta.is_file().then(|| (meta.modified().ok(), meta.len()))
}

/// Makes the site's files again when the project's change.
struct Maker {
    options: Options,
    project: Project,
    /// The program's name, and whether it is an example.
    target: (String, bool),
    /// The files the program is made of, as they were when it was built.
    code: HashMap<PathBuf, Stamp>,
    /// The assets, by name inside `assets/`, and as they were last.
    assets: BTreeMap<String, (PathBuf, Stamp)>,
    builds: u32,
}

impl Maker {
    /// Reads what the project says of the game: its name, page and assets.
    fn refresh(&mut self, site: &Site) -> Result<(), String> {
        let (game, icon, _) = game(&self.project, &self.target.0, self.target.1, &mut Vec::new())?;
        let mut files = site.files();
        files.name = game.name;
        files.page = game.web_page;
        files.icon = icon;
        files.others = game.assets.into_iter().chain(game.files).collect();
        self.assets = stamped(&files.others);
        Ok(())
    }

    /// Builds the game; the site then has it.
    fn make(&mut self, site: &Site) -> Result<(), String> {
        // What is saved while it builds isn't in it.
        let before = self.stamps(None);
        let target = (self.target.0.as_str(), self.target.1);
        let made = build(&self.options, &self.project, target, WASM, true, None, None)?;
        let tool = bindgen::find(&self.project.workspace_root)?;
        let dir = self.project.target_dir.join("ponko-web").join(&self.target.0);
        let debug = self.options.profile.as_deref() == Some("dev");
        bindgen::run(&tool, &made.program, &dir, debug)?;
        let read = |name: &str| {
            let file = dir.join(name);
            std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))
        };
        let (script, wasm) = (read("game.js")?, read("game_bg.wasm")?);
        self.builds += 1;
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        {
            let mut files = site.files();
            files.script = script.into();
            files.wasm = wasm.into();
            // A page of an earlier run is another build too.
            files.build = format!("{}-{}", since.as_millis(), self.builds);
        }
        self.code = self.stamps(Some(&made.program.with_extension("d")));
        for (file, was) in before {
            // Cargo writes this one itself.
            if file.file_name().is_some_and(|name| name != "Cargo.lock")
                && let Some(now) = self.code.get_mut(&file)
            {
                *now = was;
            }
        }
        Ok(())
    }

    /// The files the game's code is in: those cargo named for the last build
    /// (`listed`), and the package's own, where a new one can appear.
    fn stamps(&self, listed: Option<&Path>) -> HashMap<PathBuf, Stamp> {
        let mut files: BTreeSet<PathBuf> = self.code.keys().cloned().collect();
        if let Some(text) = listed.and_then(|file| std::fs::read_to_string(file).ok()) {
            files = made_of(&text).into_iter().collect();
        }
        let root = &self.project.workspace_root;
        let dir = self.project.manifest.parent().unwrap_or(root);
        files.extend([
            self.project.manifest.clone(),
            root.join("Cargo.toml"),
            root.join("Cargo.lock"),
            dir.join("build.rs"),
        ]);
        rust_files(&dir.join("src"), &mut files);
        files
            .into_iter()
            .filter_map(|file| stamp(&file).map(|stamp| (file, stamp)))
            .collect()
    }

    /// Whether the code isn't the one that was built.
    fn code_changed(&self) -> bool {
        self.stamps(None) != self.code
    }

    /// Does what the files saved since the last time ask for.
    fn look(&mut self, site: &Site) {
        if self.code_changed() {
            // An editor that saves several files is still at it.
            loop {
                let now = self.stamps(None);
                std::thread::sleep(Duration::from_millis(100));
                if now == self.stamps(None) {
                    break;
                }
            }
            site.say("Building…");
            let tried = self.stamps(None);
            match self.make(site) {
                Ok(()) => {
                    println!("ponko: built, the page loads again");
                    let build = site.files().build.clone();
                    site.tell("build", &build);
                }
                Err(why) => {
                    eprintln!("ponko: {why}; the page has the game from before");
                    site.say("That doesn't build: see the terminal");
                    self.code = tried;
                }
            }
        }
        let page = site.files().page.clone();
        let was = std::mem::take(&mut self.assets);
        if let Err(why) = self.refresh(site) {
            // Half of a file that is being written: the next look sees it all.
            self.assets = was;
            site.once(&why);
            return;
        }
        if site.files().page != page {
            site.tell("build", "another page");
            return;
        }
        for (name, saved) in &self.assets {
            if was.get(name) != Some(saved) {
                println!("ponko: assets/{name} saved");
                site.tell("asset", name);
            }
        }
    }
}

/// The files under `assets/` by name, with when each was saved.
fn stamped(files: &[FileCopy]) -> BTreeMap<String, (PathBuf, Stamp)> {
    let named = files.iter().filter_map(|file| {
        let name = address(file.to.strip_prefix("assets").ok()?);
        Some((name, (file.from.clone(), stamp(&file.from)?)))
    });
    named.collect()
}

/// A path as it is in an address.
fn address(path: &Path) -> String {
    let parts: Vec<_> = path.components().map(|c| c.as_os_str().to_string_lossy()).collect();
    parts.join("/")
}

/// The files after the colon of the `.d` file cargo writes beside a program.
fn made_of(text: &str) -> Vec<PathBuf> {
    let Some((_, list)) = text.lines().next().and_then(|line| line.split_once(": ")) else {
        return Vec::new();
    };
    let (mut files, mut file) = (Vec::new(), String::new());
    let mut chars = list.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&' ') => file.extend(chars.next()),
            ' ' => files.push(std::mem::take(&mut file)),
            c => file.push(c),
        }
    }
    files.push(file);
    files.retain(|file| !file.is_empty());
    files.into_iter().map(PathBuf::from).collect()
}

fn rust_files(dir: &Path, found: &mut BTreeSet<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.insert(path);
        }
    }
}

/// What the site shows now.
#[derive(Default)]
struct Files {
    name: String,
    /// The game's own page, if it has one.
    page: Option<String>,
    icon: Option<Vec<u8>>,
    script: Arc<[u8]>,
    wasm: Arc<[u8]>,
    /// Assets and what else goes with the game: where it is, and where the
    /// page finds it.
    others: Vec<FileCopy>,
    /// Which build this is.
    build: String,
}

/// The pages that listen, and what they are told.
struct Site {
    files: Mutex<Files>,
    listeners: Mutex<Vec<TcpStream>>,
    said: Mutex<String>,
    lan: bool,
    threads: bool,
}

/// One answer: the status, the type and the bytes.
type Answer = (&'static str, &'static str, Arc<[u8]>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Site {
    fn new(lan: bool, threads: bool) -> Self {
        Site {
            files: Mutex::default(),
            listeners: Mutex::default(),
            said: Mutex::default(),
            lan,
            threads,
        }
    }

    fn files(&self) -> MutexGuard<'_, Files> {
        lock(&self.files)
    }

    /// Tells every page; the ones that are gone are forgotten.
    fn tell(&self, event: &str, data: &str) {
        let message = message(event, data);
        lock(&self.listeners).retain_mut(|page| page.write_all(message.as_bytes()).is_ok());
    }

    /// Shows `text` on every page.
    fn say(&self, text: &str) {
        self.tell("say", text);
    }

    /// Prints `why`, unless it was the last thing printed so.
    fn once(&self, why: &str) {
        let mut said = lock(&self.said);
        if *said != why {
            eprintln!("ponko: {why}");
            *said = why.to_string();
        }
    }

    /// Reads one request and answers it; the page's listener stays open.
    fn answer(&self, stream: TcpStream) {
        // A browser opens connections ahead that it may never use.
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
        let Ok(mut out) = stream.try_clone() else { return };
        let Some((method, path, host)) = request(BufReader::new(stream)) else {
            return;
        };
        let (status, kind, body) = if !self.lan && !is_local(&host) {
            // Another site's name that leads here: that site must not read it.
            text(
                "403 Forbidden",
                "this address is for this computer: `ponko run --web --lan`",
            )
        } else if method != "GET" && method != "HEAD" {
            text("405 Method Not Allowed", "only GET")
        } else if path == LIVE_AT {
            self.listen(out);
            return;
        } else {
            self.file(&path)
        };
        let mut head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
            body.len()
        );
        if self.threads {
            for (name, value) in ISOLATION_HEADERS {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
        }
        head.push_str("\r\n");
        // A page that went away needs no answer.
        let _ = out.write_all(head.as_bytes()).and_then(|()| match method.as_str() {
            "HEAD" => Ok(()),
            _ => out.write_all(&body),
        });
    }

    fn listen(&self, mut out: TcpStream) {
        let mut head = String::from(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n",
        );
        if self.threads {
            for (name, value) in ISOLATION_HEADERS {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
        }
        // Which build is there now: the page may be of the one before.
        let hello = message("build", &self.files().build);
        let head = format!("{head}\r\nretry: 1000\n\n{hello}");
        if out.write_all(head.as_bytes()).is_ok() {
            lock(&self.listeners).push(out);
        }
    }

    /// The file at `path`, which has no slash before it.
    fn file(&self, path: &str) -> Answer {
        let files = self.files();
        match path {
            "" | "index.html" => {
                let template = files.page.as_deref().unwrap_or(layout::WEB_INDEX);
                let page = layout::web_index(template, &files.name, files.wasm.len() as u64, files.icon.is_some());
                let page = with_live(&page, &files.build);
                return ("200 OK", kind("index.html"), page.into_bytes().into());
            }
            "game.js" => return ("200 OK", kind(path), files.script.clone()),
            "game_bg.wasm" => return ("200 OK", kind(path), files.wasm.clone()),
            "ponko-worker.js" if self.threads => {
                return ("200 OK", kind(path), layout::WEB_WORKER.as_bytes().into());
            }
            "assets/index.json" => {
                let index = layout::web_asset_index(&files.others).unwrap_or_else(|| "[]".into());
                return ("200 OK", kind(path), index.into_bytes().into());
            }
            "icon.png" => {
                if let Some(icon) = &files.icon {
                    return ("200 OK", kind(path), icon.as_slice().into());
                }
            }
            _ => {}
        }
        // Only files the project names: no path leads out of it.
        let found = files.others.iter().find(|file| address(&file.to) == path);
        let from = found.map(|file| file.from.clone());
        drop(files);
        match from.map(std::fs::read) {
            Some(Ok(bytes)) => ("200 OK", kind(path), bytes.into()),
            _ => text("404 Not Found", "the game has no such file"),
        }
    }
}

fn text(status: &'static str, what: &str) -> Answer {
    (status, "text/plain; charset=utf-8", what.as_bytes().into())
}

/// One event for the pages, its data as JSON.
fn message(event: &str, data: &str) -> String {
    format!("event: {event}\ndata: {}\n\n", serde_json::Value::from(data))
}

/// The page with the script that listens for changes, and the canvas saying
/// that assets may change.
fn with_live(page: &str, build: &str) -> String {
    let live = LIVE.replace("{{BUILD}}", build);
    let page = page.replacen("id=\"ponko\"", "id=\"ponko\" data-hot-reload", 1);
    match page.rfind("</body>") {
        Some(end) => format!("{}{live}{}", &page[..end], &page[end..]),
        None => format!("{page}{live}"),
    }
}

/// The method, the path (without the first slash and what follows a `?`)
/// and the host of a request.
fn request(mut stream: impl BufRead) -> Option<(String, String, String)> {
    let mut first = String::new();
    // A browser's longest line is a few kilobytes.
    let mut read = |line: &mut String| {
        let mut limited = std::io::Read::take(&mut stream, 64 * 1024);
        limited.read_line(line).ok().filter(|n| *n > 0)
    };
    read(&mut first)?;
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next()?.to_string(), parts.next()?);
    let path = target.split(['?', '#']).next()?.strip_prefix('/')?;
    let path = decoded(path)?;
    let mut host = String::new();
    for _ in 0..200 {
        let mut line = String::new();
        read(&mut line)?;
        let line = line.trim_end();
        if line.is_empty() {
            return Some((method, path, host));
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("host")
        {
            host = value.trim().to_string();
        }
    }
    None
}

/// `path` with its `%20`s read.
fn decoded(path: &str) -> Option<String> {
    let mut out = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let digit = |b: Option<u8>| (b? as char).to_digit(16);
        out.push((digit(bytes.next())? * 16 + digit(bytes.next())?) as u8);
    }
    String::from_utf8(out).ok()
}

/// Whether the host a browser asked for is this computer's own name.
fn is_local(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    ["localhost", "127.0.0.1", "[::1]"].contains(&name) || name.ends_with(".localhost")
}

/// The type a browser needs to hear for a file.
fn kind(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "txt" | "md" => "text/plain; charset=utf-8",
        "woff2" => "font/woff2",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn requests_are_read() {
        let read = |text: &str| request(text.as_bytes());
        let got = read("GET /assets/my%20map.json?v=1 HTTP/1.1\r\nhost: localhost:8000\r\n\r\n").unwrap();
        assert_eq!(
            got,
            ("GET".into(), "assets/my map.json".into(), "localhost:8000".into())
        );
        assert_eq!(read("GET http://elsewhere/ HTTP/1.1\r\n\r\n"), None);
        assert_eq!(read("GET /%zz HTTP/1.1\r\n\r\n"), None);
        assert_eq!(read("GET / HTTP/1.1\r\n"), None, "cut off");
        for (host, local) in [
            ("localhost:8000", true),
            ("127.0.0.1", true),
            ("[::1]:8000", true),
            ("game.localhost:8000", true),
            ("evil.example:8000", false),
            ("localhost.evil.example", false),
            ("", false),
        ] {
            assert_eq!(is_local(host), local, "{host}");
        }
    }

    #[test]
    fn the_files_of_a_program_are_read_from_what_cargo_wrote() {
        let text = "/t/debug/game.wasm: /home/a b/x.rs /g/src/main.rs\n/g/src/main.rs:\n";
        assert_eq!(
            made_of(&text.replace("a b", "a\\ b")),
            [PathBuf::from("/home/a b/x.rs"), PathBuf::from("/g/src/main.rs")]
        );
        assert_eq!(
            made_of("C:\\t\\game.wasm: C:\\g\\src\\main.rs"),
            [PathBuf::from("C:\\g\\src\\main.rs")]
        );
        assert!(made_of("").is_empty());
    }

    /// The status line and headers, and the body, of a request to `site`.
    fn ask(site: &Arc<Site>, path: &str, host: &str) -> (String, Vec<u8>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        site.answer(listener.accept().unwrap().0);
        let mut all = Vec::new();
        stream.read_to_end(&mut all).unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8(all[..end].to_vec()).unwrap(), all[end + 4..].to_vec())
    }

    #[test]
    fn a_page_gets_the_game_its_files_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("ponko-serve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("map.json"), "{}").unwrap();
        std::fs::write(dir.join("secret.txt"), "s").unwrap();
        let site = Arc::new(Site::new(false, true));
        *site.files() = Files {
            name: "Crabs & Co".into(),
            script: b"js"[..].into(),
            wasm: b"\0asm"[..].into(),
            others: vec![FileCopy {
                from: dir.join("map.json"),
                to: "assets/levels/my map.json".into(),
            }],
            build: "1-1".into(),
            ..Default::default()
        };
        let (head, page) = ask(&site, "", "localhost:8000");
        let page = String::from_utf8(page).unwrap();
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        assert!(head.contains("text/html") && head.contains("no-store"), "{head}");
        assert!(head.contains("Cross-Origin-Opener-Policy: same-origin"), "{head}");
        assert!(page.contains("Crabs &amp; Co"), "{page}");
        assert!(page.contains("<canvas id=\"ponko\" data-hot-reload"), "{page}");
        assert!(
            page.contains("const build = \"1-1\"") && page.trim_end().ends_with("</html>"),
            "{page}"
        );
        let (head, body) = ask(&site, "game_bg.wasm", "localhost");
        assert!(head.contains("application/wasm") && body == b"\0asm", "{head}");
        assert_eq!(
            ask(&site, "assets/index.json", "localhost").1,
            b"[\"levels/my map.json\"]"
        );
        assert_eq!(ask(&site, "assets/levels/my%20map.json", "localhost").1, b"{}");
        for (path, host, status) in [
            ("secret.txt", "localhost", "404"),
            ("assets/../secret.txt", "localhost", "404"),
            ("assets/levels/%2e%2e/secret.txt", "localhost", "404"),
            ("", "evil.example", "403"),
        ] {
            let (head, _) = ask(&site, path, host);
            assert!(head.starts_with(&format!("HTTP/1.1 {status}")), "{path}: {head}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn listening_pages_hear_what_changed() {
        let site = Arc::new(Site::new(false, false));
        site.files().build = "7".into();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut page = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        write!(page, "GET /{LIVE_AT} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        site.answer(listener.accept().unwrap().0);
        site.tell("asset", "a \"b\".png");
        lock(&site.listeners).clear();
        let mut heard = String::new();
        page.read_to_string(&mut heard).unwrap();
        assert!(heard.contains("text/event-stream"), "{heard}");
        assert!(heard.contains("event: build\ndata: \"7\"\n\n"), "{heard}");
        assert!(
            heard.ends_with("event: asset\ndata: \"a \\\"b\\\".png\"\n\n"),
            "{heard}"
        );
    }

    #[test]
    fn a_taken_port_is_passed_over_unless_it_was_named() {
        let (_first, port) = listen(false, Some(0)).unwrap();
        assert!(listen(false, Some(port)).unwrap_err().contains(&port.to_string()));
        let (_a, a) = listen(false, None).unwrap();
        let (_b, b) = listen(false, None).unwrap();
        assert_ne!(a, b);
    }
}
