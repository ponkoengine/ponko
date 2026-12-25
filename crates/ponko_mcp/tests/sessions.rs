//! The `ponko-mcp` program as an agent's client talks to it: messages that
//! arrive while a call runs, and what becomes of launched games.
//!
//! The launched game is this test program itself: see `the_launched_game`.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use ponko::prelude::*;
use serde_json::{Value, json};

/// The longest anything here may take: a hang detector.
const LONG: Duration = Duration::from_secs(30);

/// Not a test: what `launch` starts. A tick takes a while, and at tick 100
/// the game ends.
#[test]
fn the_launched_game() {
    if std::env::var_os("SESSIONS_GAME").is_none() {
        return;
    }
    Game::new("launched", 1, 1)
        .control_endpoint(true)
        .sim_system(|ctx: &mut Ctx| {
            std::thread::sleep(Duration::from_millis(20));
            if ctx.time.sim_tick() == 100 {
                println!("the last words");
                ctx.quit();
            }
        })
        .run_headless(u64::MAX);
}

struct Session {
    program: Child,
    input: Option<ChildStdin>,
    output: Receiver<Value>,
    /// Messages that arrived while another was waited for.
    kept: Vec<Value>,
}

impl Session {
    fn new(dir: &Path) -> Self {
        let mut program = Command::new(env!("CARGO_BIN_EXE_ponko-mcp"))
            .env("PONKO_INSTANCES_DIR", dir)
            .env("HOME", dir)
            .env("LOCALAPPDATA", dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, output) = channel();
        let lines = BufReader::new(program.stdout.take().unwrap()).lines();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                let _ = tx.send(serde_json::from_str(&line).unwrap());
            }
        });
        let input = program.stdin.take();
        Self {
            program,
            input,
            output,
            kept: Vec::new(),
        }
    }

    fn send(&mut self, msg: Value) {
        writeln!(self.input.as_ref().unwrap(), "{msg}").unwrap();
    }

    fn call(&mut self, id: u64, tool: &str, args: Value) {
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": tool, "arguments": args, "_meta": { "progressToken": id } },
        }));
    }

    /// The next message for which `is` holds.
    fn wait(&mut self, is: impl Fn(&Value) -> bool) -> Value {
        if let Some(at) = self.kept.iter().position(&is) {
            return self.kept.remove(at);
        }
        let deadline = Instant::now() + LONG;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let msg = (self.output.recv_timeout(left)).unwrap_or_else(|e| panic!("{e}; kept: {:#?}", self.kept));
            if is(&msg) {
                return msg;
            }
            self.kept.push(msg);
        }
    }

    /// The answer to call `id`: what the tool returned or its error.
    fn answer(&mut self, id: u64) -> Result<Value, String> {
        let result = self.wait(|m| m["id"] == id)["result"].take();
        let text = result["content"][0]["text"].as_str().unwrap().to_string();
        if result["isError"] == true {
            return Err(text);
        }
        Ok(serde_json::from_str(&text).unwrap())
    }

    fn tool(&mut self, id: u64, tool: &str, args: Value) -> Result<Value, String> {
        self.call(id, tool, args);
        self.answer(id)
    }

    /// Closes its input, and waits until the program is over.
    fn close(mut self) {
        self.input.take();
        until("the server ends", || self.program.try_wait().unwrap().is_some());
    }
}

fn until(what: &str, is: impl FnMut() -> bool) {
    let mut is = is;
    let deadline = Instant::now() + LONG;
    while !is() {
        assert!(Instant::now() < deadline, "{what}: not in {LONG:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn game(more: Value) -> Value {
    let mut args = json!({
        "program": std::env::current_exe().unwrap(),
        "args": ["--exact", "the_launched_game", "--nocapture"],
        "env": { "SESSIONS_GAME": "1" },
    });
    args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    args
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-mcp-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Whether a game listens there.
fn runs(instance: &Value) -> bool {
    std::net::TcpStream::connect(("127.0.0.1", instance["port"].as_u64().unwrap() as u16)).is_ok()
}

#[test]
fn others_are_answered_while_a_call_waits_and_it_can_be_cancelled() {
    let dir = folder("beside");
    let mut s = Session::new(&dir);
    s.tool(1, "launch", game(json!({}))).unwrap();
    s.call(2, "run_ticks", json!({ "ticks": 90 }));
    // Its second progress message: it is under way.
    for _ in 0..2 {
        let p = s.wait(|m| m["method"] == "notifications/progress" && m["params"]["progressToken"] == 2);
        assert_eq!(p["params"]["total"], 90.0, "{p}");
    }
    s.send(json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }));
    s.wait(|m| m["id"] == 3);
    let listed = s.tool(4, "list_instances", json!({})).unwrap();
    assert_eq!(listed[0]["launched_here"], true, "{listed}");
    assert!(!s.kept.iter().any(|m| m["id"] == 2), "the ticks still run");

    s.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 2 } }));
    let mut tick = 0;
    until("the ticks stop", || {
        let before = tick;
        std::thread::sleep(Duration::from_millis(100));
        tick = s.tool(5, "instance_info", json!({})).unwrap()["tick"].as_u64().unwrap();
        tick == before
    });
    assert!(tick < 90, "{tick}");
    assert!(!s.kept.iter().any(|m| m["id"] == 2), "no answer to a cancelled call");
    s.close();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_launched_game_ends_with_the_session_unless_it_is_kept() {
    let dir = folder("ends");
    let mut s = Session::new(&dir);
    let mine = s.tool(1, "launch", game(json!({}))).unwrap();
    let kept = s.tool(2, "launch", game(json!({ "keep": true }))).unwrap();
    s.close();
    assert!(!runs(&mine), "{mine}");
    assert!(runs(&kept), "{kept}");

    // The next session finds the kept one, ends it, and another that is
    // killed takes its own game along.
    let mut s = Session::new(&dir);
    let listed = s.tool(1, "list_instances", json!({})).unwrap();
    assert_eq!(
        (listed[0]["id"].clone(), listed[0]["launched_here"].clone()),
        (kept["id"].clone(), json!(false))
    );
    s.tool(2, "quit_instance", json!({})).unwrap();
    until("the kept game ends", || !runs(&kept));
    let mine = s.tool(3, "launch", game(json!({}))).unwrap();
    s.program.kill().unwrap();
    s.program.wait().unwrap();
    until("the game of a killed server ends", || !runs(&mine));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_game_that_ended_by_itself_says_how() {
    let dir = folder("says");
    let mut s = Session::new(&dir);
    let game = s.tool(1, "launch", game(json!({ "paused": false }))).unwrap();
    until("the game ends", || !runs(&game));
    for (id, instance) in [
        (2, json!({})),
        (3, json!({ "instance": "launched" })),
        (4, json!({ "instance": game["id"] })),
    ] {
        let why = s.tool(id, "instance_info", instance).unwrap_err();
        assert!(
            why.contains("the game `launched` that this session launched has ended (exit status: 0)")
                || cfg!(windows) && why.contains("has ended (exit code: 0)"),
            "{why}"
        );
        assert!(why.contains("the last words"), "{why}");
    }
    let logs = s.tool(5, "read_logs", json!({})).unwrap();
    assert!(logs["text"].as_str().unwrap().contains("the last words"), "{logs}");
    let status = s
        .tool(6, "launch_status", json!({ "launch_id": game["launch_id"] }))
        .unwrap();
    assert_eq!(status["state"], "ended", "{status}");
    s.close();
    let _ = std::fs::remove_dir_all(dir);
}

/// A build that takes long, with a compiler of its own.
#[cfg(unix)]
#[test]
fn a_launch_is_followed_picked_up_and_cancelled_with_its_build() {
    let dir = folder("build");
    let pid_file = dir.join("compiler.pid");
    let script = format!(
        "echo Compiling ponko; sleep 600 & echo $! > '{}'; wait",
        pid_file.display()
    );
    let build = |wait: bool| json!({ "program": "/bin/sh", "args": ["-c", script], "wait": wait });
    let compiler_runs = || {
        let pid = std::fs::read_to_string(&pid_file).unwrap_or_default();
        !pid.trim().is_empty()
            && (Command::new("kill")
                .args(["-0", pid.trim()])
                .stderr(Stdio::null())
                .status())
            .is_ok_and(|s| s.success())
    };
    let mut s = Session::new(&dir);
    s.call(1, "launch", build(true));
    let p = s.wait(|m| m["method"] == "notifications/progress");
    until("the compiler runs", compiler_runs);
    assert!(p["params"]["message"].is_string(), "{p}");
    s.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 } }));
    until("the compiler is gone", || !compiler_runs());
    std::fs::remove_file(&pid_file).unwrap();

    let begun = s.tool(2, "launch", build(false)).unwrap();
    assert_eq!(begun["state"], "starting", "{begun}");
    until("the compiler runs", compiler_runs);
    let asked = json!({ "launch_id": begun["launch_id"], "wait_secs": 1 });
    let status = s.tool(3, "launch_status", asked).unwrap();
    assert_eq!(
        (&status["state"], &status["last_line"]),
        (&json!("starting"), &json!("Compiling ponko"))
    );
    let all = s.tool(4, "launch_status", json!({})).unwrap();
    assert_eq!(
        (all[0]["state"].clone(), all[1]["state"].clone()),
        (json!("starting"), json!("failed")),
        "{all}"
    );
    let ended = s
        .tool(
            5,
            "launch_status",
            json!({ "launch_id": begun["launch_id"], "cancel": true }),
        )
        .unwrap();
    assert_eq!(
        (&ended["state"], &ended["error"]),
        (&json!("failed"), &json!("the launch was cancelled"))
    );
    assert!(!compiler_runs());

    // A build that is under way when the session ends goes too.
    std::fs::remove_file(&pid_file).unwrap();
    s.tool(6, "launch", build(false)).unwrap();
    until("the compiler runs", compiler_runs);
    s.close();
    assert!(!compiler_runs());
    let _ = std::fs::remove_dir_all(dir);
}
