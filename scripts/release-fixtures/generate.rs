//! Writes the compatibility fixtures of one release, built against that
//! release's own engine.
//!
//! `scripts/release-fixtures.py generate <tag>` checks the tag out in a
//! scratch worktree, copies this file in as an example, builds it there and
//! runs it; it is never built against the current engine. The same source
//! has to compile against every release from 0.1.0 on, so it uses only API
//! those releases share. Where a release lacks something, a `--cfg` the script
//! passes leaves that part out:
//!
//! - `fixture_binary_save`: `SaveFormat::Binary` exists (0.2.0-rc.1 and later).
//! - `fixture_version_refusal`: a message host answers a hello of another
//!   protocol version with a refusal (0.2.0-rc.1 and later).
//!
//! What it writes into the folder named by its one argument, which must be
//! empty (the asset pack is the script's, made with that release's `ponko
//! pack`):
//!
//! | File | What |
//! |---|---|
//! | `world.json` | `World::save` of the world below, as JSON |
//! | `world.save` | the same world in the binary save format |
//! | `prefab.json` | `Assets::save_prefab` of one entity |
//! | `messages-hello.bin` | the first datagram a `NetMessages` client sends |
//! | `messages-refusal.bin` | a `NetMessages` host's answer to a hello of an unknown version |
//! | `lockstep-hello.bin` | the first datagram a lockstep `Net` client sends |
//!
//! The game-side types and the values are the ones `tests/release_compat.rs`
//! asserts: change neither without the other, and never after a release's
//! fixtures are recorded.

#![allow(unused_imports, unexpected_cfgs)]

use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ponko::d2::Transform as Transform2D;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Component)]
struct Health {
    current: f32,
    max: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Component)]
struct Team(u8);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Component)]
struct Follows(Entity);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Component)]
struct Label {
    name: String,
    note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Component)]
enum Mood {
    Calm,
    Alert { since: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Score {
    red: u32,
    blue: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Round(u32);

/// Not reflected: counted under `"not_saved"`.
#[derive(Component)]
struct Secret;

/// The lockstep seed the hello carries; `tests` host with the same one.
const SEED: u64 = 0x5EED_0479;
/// The client nonce of the unknown-version hello, echoed by the refusal.
#[cfg(fixture_version_refusal)]
const REFUSAL_NONCE: u64 = 0x0102_0304_0506_0708;

fn reflect_all(w: &mut World) {
    w.reflect::<Transform2D>();
    w.reflect::<ponko::attach::Attached>();
    w.reflect::<Health>();
    w.reflect::<Team>();
    w.reflect::<Follows>();
    w.reflect::<Label>();
    w.reflect::<Mood>();
    w.reflect_resource::<Score>();
    w.reflect_resource::<Round>();
}

fn world() -> World {
    let mut w = World::new();
    reflect_all(&mut w);
    // Churn the allocator so saved ids have gaps and generations.
    for round in 0..3 {
        let tmp: Vec<Entity> = (0..3 + round).map(|_| w.spawn((Team(0),))).collect();
        for e in tmp {
            w.despawn(e);
        }
    }
    let base = w.spawn((
        Team(1),
        Transform2D {
            position: vec2(120.5, -64.0),
            rotation: 0.25,
            scale: vec2(2.0, -1.0),
        },
        Health {
            current: 37.5,
            max: 100.0,
        },
        Label {
            name: "Base \"north\" ✓".into(),
            note: Some("line one\nline two".into()),
        },
        Mood::Alert { since: 42 },
    ));
    w.spawn((
        Team(1),
        Transform2D::default(),
        ponko::attach::Attached::to(base).offset(vec2(0.0, -8.0)).rotated(1.5),
    ));
    w.spawn((Team(2), Follows(base), Mood::Calm));
    w.spawn((
        Label {
            name: "marker".into(),
            note: None,
        },
        Transform2D::at(vec2(-1.0, 0.5)),
    ));
    w.spawn((Secret,));
    w.insert_resource(Score { red: 3, blue: 7 });
    w.insert_resource(Round(12));
    w
}

fn write(dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    assert!(!path.exists(), "{} exists; fixtures are never overwritten", path.display());
    std::fs::write(&path, bytes).unwrap_or_else(|e| panic!("can't write {}: {e}", path.display()));
    println!("wrote {name} ({} bytes)", bytes.len());
}

/// The first datagram that arrives on `socket` within five seconds.
fn first_datagram(socket: &UdpSocket, mut drive: impl FnMut()) -> Vec<u8> {
    socket.set_nonblocking(true).unwrap();
    let start = Instant::now();
    let mut buf = [0u8; 2048];
    loop {
        drive();
        match socket.recv_from(&mut buf) {
            Ok((n, _)) => return buf[..n].to_vec(),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("receiving: {e}"),
        }
        assert!(start.elapsed() < Duration::from_secs(5), "nothing arrived in 5 s");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What `World::save` returns: the save itself up to 0.2, a `Result` after.
trait Saved {
    fn json(self) -> serde_json::Value;
}

impl Saved for serde_json::Value {
    fn json(self) -> serde_json::Value {
        self
    }
}

impl<E: std::fmt::Debug> Saved for Result<serde_json::Value, E> {
    fn json(self) -> serde_json::Value {
        self.unwrap()
    }
}

fn saves(dir: &Path) {
    let w = world();
    let text = serde_json::to_string_pretty(&w.save().json()).unwrap() + "\n";
    write(dir, "world.json", text.as_bytes());
    #[cfg(fixture_binary_save)]
    write(dir, "world.save", &ponko::reflect::SaveFormat::Binary.encode(&w.save().json()));
}

/// `Assets::save_prefab` writes under the asset root; the script points
/// `CARGO_MANIFEST_DIR` at a scratch folder, so the root is its `assets/`.
fn prefab(dir: &Path) {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("the script sets CARGO_MANIFEST_DIR"));
    let name = "release-fixture-prefab.json";
    let saved = root.join("assets").join(name);
    let _ = std::fs::remove_file(&saved);
    Game::new("release fixtures", 1, 1).run_headless(0, |ctx| {
        reflect_all(&mut ctx.world);
        let model = ctx.world.spawn((
            Transform2D {
                position: vec2(300.0, 300.0),
                rotation: 0.75,
                scale: vec2(1.5, 1.5),
            },
            Health {
                current: 8.0,
                max: 12.0,
            },
            Team(3),
            Label {
                name: "Palm \"tall\" ✓".into(),
                note: Some("two\nlines".into()),
            },
            Mood::Alert { since: 7 },
        ));
        ctx.assets.save_prefab(&ctx.world, model, name).unwrap();
    });
    let bytes = std::fs::read(&saved).unwrap_or_else(|e| panic!("can't read {}: {e}", saved.display()));
    std::fs::remove_file(&saved).unwrap();
    write(dir, "prefab.json", &bytes);
}

fn messages_hello(dir: &Path) {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut client = ponko::net::NetMessages::join(socket.local_addr().unwrap()).unwrap();
    let hello = first_datagram(&socket, || client.poll().unwrap());
    write(dir, "messages-hello.bin", &hello);
}

/// A hello of protocol `9`, which no release speaks, sent to a host of this
/// release: the refusal is what every later client must still read.
#[cfg(fixture_version_refusal)]
fn messages_refusal(dir: &Path) {
    let mut host = ponko::net::NetMessages::host("127.0.0.1:0", 4).unwrap();
    let to = host.local_addr().unwrap();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut hello = b"CRM9".to_vec();
    hello.push(1); // HELLO
    hello.extend_from_slice(&REFUSAL_NONCE.to_le_bytes());
    hello.extend_from_slice(&0u64.to_le_bytes());
    hello.resize(64, 0);
    socket.send_to(&hello, to).unwrap();
    let refusal = first_datagram(&socket, || host.poll().unwrap());
    write(dir, "messages-refusal.bin", &refusal);
}

/// A lockstep client in a headless game on its own thread: its first
/// datagram is the hello.
fn lockstep_hello(dir: &Path) {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let to = socket.local_addr().unwrap();
    std::thread::spawn(move || {
        let net = ponko::net::Net::join(to).unwrap();
        Game::new("release fixtures", 1, 1)
            .seed(SEED)
            .lockstep(net)
            .run_headless(1_000_000, |_| {});
    });
    let hello = first_datagram(&socket, || {});
    write(dir, "lockstep-hello.bin", &hello);
}

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("usage: release_fixtures <empty folder>"));
    saves(&dir);
    prefab(&dir);
    messages_hello(&dir);
    #[cfg(fixture_version_refusal)]
    messages_refusal(&dir);
    lockstep_hello(&dir);
    // The lockstep game thread waits for a host forever.
    std::process::exit(0);
}
