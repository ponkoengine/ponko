//! Games that run without the editor's doing, from a terminal or in a
//! browser: those that say how they are reached (`PONKO_CONTROL=1`) can be
//! looked into like one that Play started. They show no picture in here, and
//! go on when the editor lets go of them.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::remote::Remote;

/// A game that runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Where it says how it is reached.
    pub file: PathBuf,
    pub name: String,
    /// The folder it was started in; a browser has none.
    pub folder: Option<PathBuf>,
    /// Whether it is a game of the open project, as far as can be told.
    pub ours: bool,
    /// When it started, in seconds since 1970.
    started: u64,
}

impl Found {
    /// How long it runs, in words.
    pub fn age(&self) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        match now.saturating_sub(self.started) {
            0..60 => "just started".into(),
            s @ 60..3600 => format!("for {} min", s / 60),
            s => format!("for {} h", s / 3600),
        }
    }
}

/// What is known of them.
#[derive(Default)]
pub struct Elsewhere {
    pub found: Vec<Found>,
    looked: Option<Instant>,
    coming: Option<Receiver<Vec<Found>>>,
    /// The next answer is for somebody who wants to look into one.
    pub wanted: bool,
}

/// Where games write down how they are reached, unless they are told another
/// place (`ponko::control`).
pub fn folder() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("PONKO_INSTANCES_DIR") {
        return Some(folder.into());
    }
    let (home, inside) = if cfg!(windows) {
        ("LOCALAPPDATA", "ponko/instances")
    } else {
        ("HOME", ".ponko/instances")
    };
    Some(PathBuf::from(std::env::var_os(home)?).join(inside))
}

/// Whether a game that `about` describes belongs to the project in `root`,
/// whose programs have these names.
fn is_ours(about: &Value, root: &Path, programs: &[String]) -> bool {
    // A tab doesn't say where it is from.
    if about["transport"] == "web" {
        return true;
    }
    let path = |key: &str| about[key].as_str().map(Path::new);
    let (exe, cwd) = (path("exe"), path("cwd"));
    if exe.is_some_and(|exe| exe.starts_with(root)) || cwd.is_some_and(|cwd| cwd.starts_with(root)) {
        return true;
    }
    // One of several projects that are built together, from above them.
    let name = exe.and_then(Path::file_stem).and_then(|name| name.to_str());
    cwd.is_some_and(|cwd| root.starts_with(cwd)) && name.is_some_and(|name| programs.iter().any(|p| p == name))
}

fn look(folder: &Path, root: &Path, programs: &[String]) -> Vec<Found> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let ask = |file: PathBuf| {
        let about: Value = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
        // Another editor, or this one.
        if about["kind"] == "editor" {
            return None;
        }
        // What a killed game left behind leads nowhere.
        Remote::open(&file)?.call("info", &json!({})).ok()?;
        Some(Found {
            name: about["name"].as_str().unwrap_or("A game").to_string(),
            folder: about["cwd"].as_str().map(PathBuf::from),
            ours: is_ours(&about, &root, programs),
            started: about["started"].as_u64().unwrap_or(0),
            file,
        })
    };
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"));
    // All at once: a game answers between two frames, and one may hang.
    let mut found: Vec<Found> = std::thread::scope(|scope| {
        let asked: Vec<_> = files.map(|file| scope.spawn(|| ask(file))).collect();
        asked.into_iter().filter_map(|asked| asked.join().ok()?).collect()
    });
    found.sort_by_key(|found| (!found.ours, std::cmp::Reverse(found.started)));
    found
}

impl Editor {
    /// Looks for such games, at most once a second; the last answer is in
    /// [`Elsewhere::found`].
    pub fn look_elsewhere(&mut self) {
        let now = &self.elsewhere;
        let fresh = now.looked.is_some_and(|at| at.elapsed() < Duration::from_secs(1));
        if now.coming.is_some() || fresh {
            return;
        }
        let (Some(folder), Some(project)) = (folder(), &self.project) else {
            return;
        };
        let root = project.root.clone();
        let programs: Vec<String> = self.runner.programs().iter().map(|p| p.name.clone()).collect();
        let (send, coming) = channel();
        let ctx = self.ctx.clone();
        crate::runner::spawn("games elsewhere", move || {
            // Nobody waits for it once the project is closed.
            let _ = send.send(look(&folder, &root, &programs));
            ctx.request_repaint();
        });
        self.elsewhere.looked = Some(Instant::now());
        self.elsewhere.coming = Some(coming);
    }

    /// Looks into the newest game of the project that runs elsewhere, or
    /// says how there can be one.
    pub fn attach_newest(&mut self) {
        self.elsewhere.looked = None;
        self.elsewhere.wanted = true;
        self.look_elsewhere();
    }

    /// At the start of each frame.
    pub fn update_elsewhere(&mut self) {
        let Some(found) = self.elsewhere.coming.as_ref().and_then(|coming| coming.try_recv().ok()) else {
            return;
        };
        self.elsewhere.coming = None;
        self.elsewhere.found = found;
        // Those that Play started are told to others, not to the editor.
        let told = &self.outside;
        self.elsewhere.found.retain(|found| !told.has_told(&found.file));
        if !std::mem::take(&mut self.elsewhere.wanted) {
            return;
        }
        match self.elsewhere.found.iter().find(|found| found.ours).cloned() {
            Some(found) => self.attach(&found),
            None => self.toast(
                Weight::Info,
                "No game of this project runs elsewhere. Start one with PONKO_CONTROL=1, as in: PONKO_CONTROL=1 cargo run",
            ),
        }
    }

    /// Looks into a game that somebody else started.
    pub fn attach(&mut self, found: &Found) {
        if !self.runner.attach(&found.file, &found.name) {
            self.toast(Weight::Info, "Stop the game that runs in the editor first.");
        }
    }

    /// The runner has it.
    pub fn attached(&mut self, name: &str) {
        self.log.say(
            Weight::Info,
            format!("Looking into {name}, which was started elsewhere. What it prints stays there."),
        );
        self.note_levels();
        self.running_began();
        self.game_view_began();
        self.running.shown = true;
        self.request(Request::Panel("hierarchy"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_belongs_to_the_project_it_was_started_from() {
        let root = Path::new("/games/crab");
        let programs = ["crab".to_string()];
        let ours = |about: Value| is_ours(&about, root, &programs);
        assert!(ours(json!({ "exe": "/games/crab/target/debug/crab", "cwd": "/" })));
        assert!(ours(json!({ "exe": "/tmp/build/crab", "cwd": "/games/crab" })));
        assert!(
            ours(json!({ "exe": "/games/target/debug/crab", "cwd": "/games" })),
            "built together with others"
        );
        assert!(!ours(json!({ "exe": "/games/target/debug/duck", "cwd": "/games" })));
        assert!(!ours(
            json!({ "exe": "/games/duck/target/debug/crab", "cwd": "/games/duck" })
        ));
        assert!(ours(json!({ "transport": "web" })), "nobody knows, so it can be tried");
    }

    #[test]
    fn what_a_killed_game_left_behind_is_no_game() {
        let folder = std::env::temp_dir().join(format!("ponko-elsewhere-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Nobody listens there any more.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let about = json!({ "name": "Crab", "port": port, "token": "x", "cwd": "/games/crab" });
        std::fs::write(folder.join("1.json"), about.to_string()).unwrap();
        std::fs::write(folder.join("2.json"), "{").unwrap();
        assert_eq!(look(&folder, Path::new("/games/crab"), &[]), []);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
