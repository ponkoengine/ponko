//! What each fuzz target does with the fuzzer's bytes (`fuzz_targets/`
//! are one line each). A target must never crash, hang or allocate without
//! bound, whatever the bytes; errors are fine. Where a load succeeds, the
//! targets also check what must hold for any file the engine accepted
//! (a loaded world saves and loads again, an action map written out reads
//! back).
//!
//! Everything goes through the engine's public API, as a game would load
//! the file, except the network protocols, whose packet parsers sit behind
//! connected sessions: those use the hidden `ponko::__fuzz` entry points
//! (only built with `--cfg fuzzing`, which `cargo fuzz` sets).

use ponko::assets::{AssetSource as _, MemorySource};
use ponko::prelude::*;
use ponko::reflect::WorldReflect;

/// Runs `f` in a headless game whose assets are `files`, then `ticks`
/// ticks, so systems see whatever `f` loaded.
fn headless(ticks: u64, files: MemorySource, f: impl FnOnce(&mut Ctx)) {
    Game::new("fuzz", 1, 1).run_headless(ticks, |ctx| {
        ctx.assets.add_source(files);
        f(ctx);
    });
}

/// A world save or scene (`load_scene`, the `World::load` format), then
/// two ticks of the engine's systems over it.
pub fn scene(data: &[u8]) {
    headless(2, MemorySource::new("fuzz").with("scene.json", data), |ctx| {
        if ctx.load_scene("scene.json").is_ok() {
            let saved = ctx.world.save().expect("a loaded world saves");
            if let Err(e) = ctx.world.load(&saved) {
                panic!("a loaded scene must load again after a save: {e}\n{saved}");
            }
        }
    });
}

/// A prefab (one entity or a tree, possibly including itself), spawned and
/// despawned, then two ticks.
pub fn prefab(data: &[u8]) {
    headless(2, MemorySource::new("fuzz").with("p.json", data), |ctx| {
        if let Ok(root) = ctx.spawn_prefab("p.json", Vec2::ZERO) {
            let _ = ctx.spawn_prefab("p.json", vec3(1.0, 2.0, 3.0));
            ctx.despawn_prefab(root);
        }
    });
}

/// A glTF model (`.glb`, or `.gltf` JSON; buffers and images it names by
/// file resolve to the same bytes): mesh data, the mesh with its materials
/// and images, its skeleton and clips.
pub fn gltf(data: &[u8]) {
    let files = MemorySource::new("fuzz")
        .with("m.glb", data)
        .with("m.gltf", data)
        .with("m.bin", data)
        .with("m.png", data);
    headless(0, files, |ctx| {
        for name in ["m.glb", "m.gltf"] {
            let _ = ctx.gfx.try_load_mesh_data(name);
            let _ = ctx.gfx.try_load_mesh(name);
            let _ = ctx.gfx.try_load_skeleton(name);
            let _ = ctx.gfx.try_load_clips(name);
        }
    });
}

/// An empty Unity project, for resolving references (none resolve).
fn empty_project() -> &'static ponko_unity::Project {
    static PROJECT: std::sync::OnceLock<ponko_unity::Project> = std::sync::OnceLock::new();
    PROJECT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("ponko-fuzz-project-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Assets")).expect("a temporary folder");
        ponko_unity::Project::open(&root).expect("an empty project")
    })
}

/// Everything the importer reads out of a parsed Unity file.
fn read_unity_file(file: &ponko_unity::UnityFile) {
    for object in &file.objects {
        let _ = ponko_unity::UnityMesh::from_object(object);
        let _ = ponko_unity::UnityTexture::from_object(object);
        let _ = ponko_unity::UnityMaterial::from_object(object);
        let _ = ponko_unity::UnityTerrain::from_object(object);
    }
    let _ = ponko_unity::Hierarchy::build(file, empty_project());
}

/// A Unity text (YAML) file: scene, prefab, mesh, material, clip.
pub fn unity_yaml(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else { return };
    if let Ok(file) = ponko_unity::UnityFile::parse(text) {
        read_unity_file(&file);
    }
    let _ = ponko_unity::AnimationClip::parse(text);
}

/// A Unity binary serialized file.
pub fn unity_binary(data: &[u8]) {
    if let Ok(file) = ponko_unity::UnityFile::parse_binary(data) {
        read_unity_file(&file);
    }
    let _ = ponko_unity::AnimationClip::parse_binary(data);
}

/// Action bindings from JSON (players' saved key bindings), installed and
/// queried for a tick.
pub fn action_map(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let Ok(map) = ActionMap::from_json(text) else { return };
    let json = map.to_json().expect("an action map writes out");
    if let Err(e) = ActionMap::from_json(&json) {
        panic!("an action map that was read must read back: {e}\n{json}");
    }
    let names: Vec<String> = map.iter().map(|(name, _)| name.to_string()).collect();
    headless(1, MemorySource::new("fuzz"), |ctx| {
        ctx.input.set_actions(map);
        for name in &names {
            let _ = ctx.input.action_down(name.as_str());
            let _ = ctx.input.action_pressed(name.as_str());
            let _ = ctx.input.action_axis(name.as_str());
            let _ = ctx.input.action_axis2(name.as_str());
        }
    });
}

/// An asset pack (`ponko pack`, downloadable content): every file in it read.
pub fn asset_pack(data: &[u8]) {
    let Ok(pack) = ponko::assets::PackSource::from_bytes("fuzz", data.to_vec()) else {
        return;
    };
    let names: Vec<String> = pack.names().take(64).map(str::to_string).collect();
    for name in &names {
        assert!(pack.contains(name), "a pack has the files it names");
        let _ = pack.read(name);
    }
}

/// Lockstep datagrams to a running two-player session (`ponko::net::Net`).
pub fn lockstep(data: &[u8]) {
    ponko::__fuzz::lockstep_packets(data);
}

/// Message-protocol datagrams to a connected host and client
/// (`ponko::net::NetMessages`).
pub fn messages(data: &[u8]) {
    ponko::__fuzz::message_packets(data);
}

/// Replication messages (snapshots, inputs, events) to a server and a
/// client that joined it (`ponko::net::Replication`).
pub fn replication(data: &[u8]) {
    ponko::__fuzz::replication_packets(data);
}

/// Splits fuzzer bytes into `(flags, bytes)` records, `[flags: u8][length:
/// u16 LE][bytes]` each, the last one cut short where the data ends.
fn records(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let (&flags, rest) = data.split_first()?;
        let len = match rest {
            [a, b, ..] => usize::from(u16::from_le_bytes([*a, *b])),
            _ => return None,
        };
        let rest = &rest[2..];
        let (bytes, rest) = rest.split_at(len.min(rest.len()));
        data = rest;
        Some((flags, bytes))
    })
}

/// The lobby protocol both ways: frames from a hostile client to a running
/// lobby server (`ponko_lobby`, with an honest client in a room), and from a
/// hostile server to a lobby client (`LobbyClient`). Records as for the
/// network targets; flags: bit 0 picks the direction (to the server, to the
/// client), bit 1 the lane (reliable, unreliable). Every frame is also
/// decoded as a request and as a reply.
pub fn lobby(data: &[u8]) {
    use ponko::net::lobby::{LobbyClient, protocol};
    use ponko::net::{Lane, MessageEvent, NetMessages, PeerId};
    use std::time::Duration;

    const STEP: Duration = Duration::from_millis(10);
    let mut limits = ponko_lobby::LobbyLimits::default();
    limits.address_key = ponko_lobby::AddressKey::Connection;
    let mut server = ponko_lobby::LobbyServer::new(limits).seed(1);
    let mut endpoints = NetMessages::loopback(3).into_iter();
    server.listen(endpoints.next().expect("three endpoints"));
    let mut raw = endpoints.next().expect("three endpoints");
    let mut honest = LobbyClient::new(endpoints.next().expect("three endpoints"));
    let mut endpoints = NetMessages::loopback(2).into_iter();
    let mut fake_host = endpoints.next().expect("two endpoints");
    let mut client = LobbyClient::new(endpoints.next().expect("two endpoints"));
    let client_peer = std::cell::Cell::new(None);
    let step = |server: &mut ponko_lobby::LobbyServer,
                raw: &mut NetMessages,
                honest: &mut LobbyClient,
                fake_host: &mut NetMessages,
                client: &mut LobbyClient| {
        server.poll_elapsed(STEP);
        let _ = raw.poll_elapsed(STEP);
        while raw.next_event().is_some() {}
        let _ = honest.poll_elapsed(STEP);
        while honest.next_event().is_some() {}
        let _ = fake_host.poll_elapsed(STEP);
        while let Some(event) = fake_host.next_event() {
            if let MessageEvent::Connected(peer) = event {
                client_peer.set(Some(peer));
            }
        }
        let _ = client.poll_elapsed(STEP);
        while client.next_event().is_some() {}
    };
    for i in 0..60 {
        if i == 30 {
            let _ = honest.create_room(4);
        }
        step(&mut server, &mut raw, &mut honest, &mut fake_host, &mut client);
    }
    let Some(peer) = client_peer.get() else {
        panic!("the lobby client connects to its fake host")
    };
    for (flags, bytes) in records(data) {
        let _ = protocol::decode::<protocol::Request>(bytes);
        let _ = protocol::decode::<protocol::Reply>(bytes);
        let lane = if flags & 2 == 0 {
            Lane::Reliable
        } else {
            Lane::Unreliable
        };
        let _ = if flags & 1 == 0 {
            raw.send(PeerId::HOST, lane, bytes)
        } else {
            fake_host.send(peer, lane, bytes)
        };
        step(&mut server, &mut raw, &mut honest, &mut fake_host, &mut client);
    }
}

/// Control endpoint request lines (`PONKO_CONTROL`): refused without the
/// token, then run by the game's dispatcher as if the token were right.
pub fn control(data: &[u8]) {
    ponko::__fuzz::control_requests(data);
}

/// A tile image for the level and Aseprite targets' sheets.
const TILES_PNG: &[u8] = include_bytes!("../../tests/fixtures/tilemaps/tiles.png");

/// An Aseprite file read directly (`aseprite-source`), and a cooked
/// Aseprite export (the JSON Array sheet `ponko cook` writes, with a valid
/// PNG beside it), each loaded split into layers and not, then every frame,
/// animation and slice asked for.
pub fn aseprite(data: &[u8]) {
    let files = MemorySource::new("fuzz")
        .with("a.aseprite", data)
        .with("c.json", data)
        .with("c.png", TILES_PNG)
        .with("layers.png", TILES_PNG);
    headless(0, files, |ctx| {
        for name in ["a.aseprite", "c.aseprite"] {
            for split in [false, true] {
                let Ok(sprite) = ctx.gfx.try_load_aseprite(name, split) else {
                    continue;
                };
                let layers = sprite.layers();
                for frame in 0..sprite.frame_count().min(16) {
                    let _ = sprite.frame_duration(frame);
                    let _ = sprite.sprite(frame, None);
                    for layer in &layers {
                        let _ = sprite.sprite(frame, Some(layer));
                    }
                    let _ = sprite.slice("s", frame);
                }
                if let Ok(run) = sprite.animation("Run", None) {
                    let _ = run.sprite_at(1.5);
                }
            }
        }
    });
}

/// A level: the bytes as an LDtk project, a Tiled JSON map and a Tiled XML
/// map (external levels, tilesets and templates they name read the same
/// bytes), loaded, its solid rectangles merged, and spawned.
pub fn levels(data: &[u8]) {
    use ponko::tilemap::LevelOptions;
    let mut files = MemorySource::new("fuzz").with("tiles.png", TILES_PNG);
    for name in ["l.ldtk", "l.tmj", "l.tmx", "l.ldtkl", "t.tsx", "t.tsj", "o.tx"] {
        files = files.with(name, data);
    }
    headless(0, files, |ctx| {
        for name in ["l.ldtk", "l.tmj", "l.tmx"] {
            if let Ok(level) = ctx.assets.load_level(name, &LevelOptions::default()) {
                let _ = level.solid_rects(&LevelOptions::default());
                if let Ok(root) = ctx.spawn_level(name, Vec2::ZERO) {
                    ctx.despawn_level(root);
                }
            }
        }
    });
}

/// A texture as `ponko cook` ships it (KTX2 with BCn or UASTC blocks,
/// Zstandard or zlib supercompressed; DDS) or any image file, decoded for a
/// GPU with every block format and for one with none, and streamed a slice
/// at a time.
pub fn cooked_texture(data: &[u8]) {
    ponko::__fuzz::texture(data);
}

/// A baked 3D navmesh file (`NavMesh3D::from_bytes`), read as it is and as
/// the body of a file with a good checksum, which a fuzzer could not make;
/// one that loads is queried, carved, walked on by agents and saved, and its
/// saved file must load again.
pub fn navmesh(data: &[u8]) {
    quiet_caught_panics();
    if let Some(saved_loads) = ponko::__fuzz::navmesh(data) {
        assert!(saved_loads, "a navmesh that loaded must load again after a save");
    }
}

/// A sound file in any format the engine plays (WAV, AIFF, ADPCM, OGG
/// Vorbis, FLAC, MP3): decoded whole, in slices, streamed from memory,
/// run through the desktop's streaming decoder (the one Kira's decoder
/// thread runs: decoding and seeking) and played as the web streams, which
/// must refuse absurd headers and stop at the length limit.
pub fn sound(data: &[u8]) {
    quiet_caught_panics();
    // What the engine's limits promise for any sound it decoded whole.
    if let Some((frames, rate)) = ponko::__fuzz::sound(data) {
        assert!(frames <= 64 * 1024 * 1024, "a sound over the length limit loaded");
        assert!((1..=768_000).contains(&rate), "a sound over the sample rate limit loaded");
    }
}

/// The sound of a WebM file (feature `video`): the tracks a video reads
/// first, then its soundtrack's header and a little of it played, with
/// seeks and a loop, as a video plays it.
pub fn webm_audio(data: &[u8]) {
    quiet_caught_panics();
    ponko::__fuzz::webm_audio(data);
}

/// The engine turns a panic inside a sound format's reader into an error
/// (`audio::sound_file::guarded`, and the streaming decoder's guard), but
/// cargo-fuzz's panic hook aborts at the first panic, caught or not, so the
/// same upstream bug would end every run. The hook is replaced with one
/// that only prints the first few; a panic the engine doesn't catch unwinds
/// out of the target (a function the fuzzer calls) and aborts it all the
/// same.
fn quiet_caught_panics() {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        static SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        std::panic::set_hook(Box::new(|info| {
            if SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 10 {
                eprintln!("a decoder panicked, caught by the engine: {info}");
            }
        }));
    });
}

/// Rollback packets (`ponko::net::Rollback::receive`) from a hostile peer
/// to a running three-player session, between honest packets and ticks.
/// Records as for the network targets; flags: bit 0 writes the sender's
/// valid header (magic, version, sender, players, delay) over the first
/// bytes, bits 1–2 the ticks the session runs after the packet, bit 3
/// whether an honest peer's packet arrives too.
pub fn rollback(data: &[u8]) {
    use ponko::net::{Rollback, RollbackGame};

    #[derive(Clone, Default)]
    struct Sum(i64);
    impl RollbackGame<i8> for Sum {
        type State = Sum;
        fn save(&mut self, into: &mut Sum) {
            into.clone_from(self);
        }
        fn load(&mut self, from: &Sum) {
            self.clone_from(from);
        }
        fn advance(&mut self, inputs: &[i8]) {
            for (i, x) in inputs.iter().enumerate() {
                self.0 = self.0.wrapping_mul(31).wrapping_add(i64::from(*x) * (i as i64 + 1));
            }
        }
        fn checksum(state: &Sum) -> Option<u64> {
            Some(state.0 as u64)
        }
    }

    let session = |player| Rollback::<i8, Sum>::new(3, player).input_delay(1).checksum_every(2);
    let (mut me, mut honest, mut hostile) = (session(0), session(1), session(2));
    let (mut game, mut honest_game, mut hostile_game) = (Sum::default(), Sum::default(), Sum::default());
    // A few honest ticks first, so there are inputs to predict and roll back.
    for tick in 0..4i8 {
        me.advance(&mut game, tick);
        honest.advance(&mut honest_game, -tick);
        hostile.advance(&mut hostile_game, tick);
        let (a, b, c) = (me.packet().to_vec(), honest.packet().to_vec(), hostile.packet().to_vec());
        me.receive(&b);
        me.receive(&c);
        honest.receive(&a);
        honest.receive(&c);
    }
    let header = hostile.packet()[..8].to_vec();
    let mut packet = Vec::new();
    for (flags, bytes) in records(data) {
        packet.clear();
        packet.extend_from_slice(bytes);
        if flags & 1 != 0 {
            let n = header.len().min(packet.len());
            packet[..n].copy_from_slice(&header[..n]);
        }
        me.receive(&packet);
        if flags & 8 != 0 {
            me.receive(&honest.packet().to_vec());
            honest.receive(&me.packet().to_vec());
        }
        for _ in 0..(flags >> 1) & 3 {
            me.advance(&mut game, 1);
            honest.advance(&mut honest_game, -1);
        }
        let _ = (me.frame(), me.confirmed_frame(), me.desync(), me.stats());
    }
}

/// A world save slot (`ctx.load_world`) in either format: JSON, or the
/// binary save (a header, then an LZ4 frame of MessagePack). The first
/// byte picks the format the storage writes (its slot file's name).
pub fn save(data: &[u8]) {
    use ponko::reflect::SaveFormat;
    use ponko::storage::Storage;

    let Some((&format, bytes)) = data.split_first() else { return };
    let _ = SaveFormat::decode(bytes);
    static DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("ponko-fuzz-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder for the fuzzed save slots");
        dir
    });
    headless(2, MemorySource::new("fuzz"), |ctx| {
        ctx.storage = Storage::in_folder(dir);
        ctx.storage.set_save_format(if format & 1 == 0 {
            SaveFormat::Json
        } else {
            SaveFormat::Binary
        });
        let world = World::new();
        ctx.storage.save_world(&world, "fuzz").expect("an empty world saves");
        let slots: Vec<String> = ctx.storage.list().expect("the folder lists");
        for name in slots.iter().filter(|n| !n.ends_with(".bak") && !n.ends_with(".tmp")) {
            ctx.storage.write(name, bytes).expect("the slot file writes");
        }
        if ctx.load_world("fuzz").is_ok() {
            let saved = ctx.world.save().expect("a loaded world saves");
            if let Err(e) = ctx.world.load(&saved) {
                panic!("a loaded save must load again after a save: {e}\n{saved}");
            }
        }
    });
}

/// A translation table (`StringTable::from_json`, a mod's or a download's
/// language), made the current language and every string formatted with
/// arguments, plural forms included.
pub fn locale(data: &[u8]) {
    use ponko::locale::{Arg, StringTable, Strings};

    let Ok(text) = std::str::from_utf8(data) else { return };
    let Ok(table) = StringTable::from_json(text) else { return };
    let language = table.language().to_string();
    let keys: Vec<String> = table.iter_keys().take(64).map(str::to_string).collect();
    let _ = (table.name(), table.is_rtl(), table.font_path(), table.len());
    let mut strings = Strings::default();
    let mut english = StringTable::new("en");
    english.set("fallback", "Fallback {n}");
    strings.insert(english);
    strings.insert(table);
    strings.set_language(&language);
    let args = [
        ("n", Arg::from(3)),
        ("count", Arg::from(-1)),
        ("time", Arg::from(12.25)),
        ("x", Arg::from(f64::NAN)),
        ("name", Arg::from("Ada")),
    ];
    let mut out = String::new();
    for key in keys.iter().map(String::as_str).chain(["fallback", "missing"]) {
        let _ = strings.get(key);
        strings.format_into(key, &args, &mut out);
        assert!(out.len() < 1 << 20, "a string formats to {} bytes", out.len());
    }
    let _ = strings.number(1234.5, None);
}

/// A font file (TrueType, OpenType or a collection), from a mod or a
/// download: loaded through the asset sources and laid out.
pub fn font(data: &[u8]) {
    headless(1, MemorySource::new("fuzz").with("f.ttf", data), |ctx| {
        if let Ok(font) = ctx.gfx.try_load_font("f.ttf") {
            let _ = ctx.gfx.measure_text_ex("Hello, Ünïcödé ñ 漢字 مرحبا", font, 24.0);
            let _ = ctx.gfx.measure_text_ex("tiny", font, 1.0);
            let _ = ctx.gfx.measure_text_ex("big", font, 200.0);
        }
    });
}

/// A 2D skeleton: ponko's own JSON, a Spine export, and a Spine atlas. The
/// input is the skeleton's text, a 0 byte, then the atlas's text. Every
/// clip of what loaded is played for a few steps.
pub fn skeleton2d(data: &[u8]) {
    use ponko::skeleton2d::{Skeleton, SkeletonData, SpineAtlas};
    use std::sync::Arc;

    let (json, atlas) = match data.iter().position(|&b| b == 0) {
        Some(at) => (&data[..at], &data[at + 1..]),
        None => (data, &[][..]),
    };
    let Ok(json) = std::str::from_utf8(json) else { return };
    let atlas = std::str::from_utf8(atlas)
        .ok()
        .and_then(|text| SpineAtlas::parse(text, "s.atlas").ok());
    if let Some(atlas) = &atlas {
        let _ = (atlas.images(), atlas.has_region("head"));
    }
    let loaded = [
        SkeletonData::from_json(json, "s.json").ok(),
        SkeletonData::from_spine_json(json, "s.json").ok(),
        atlas
            .as_ref()
            .and_then(|atlas| SkeletonData::from_spine_json_with_atlas(json, "s.json", atlas).ok()),
    ];
    for data in loaded.into_iter().flatten() {
        let data = Arc::new(data);
        let clips: Vec<Arc<str>> = data.clips().iter().take(8).map(|c| c.name.clone()).collect();
        let mut skeleton = Skeleton::new(data);
        skeleton.update(0.0);
        for clip in &clips {
            skeleton.play(&**clip);
            for dt in [0.0, 0.016, 0.5, 3.0] {
                skeleton.update(dt);
            }
            let _ = skeleton.draw_order();
        }
    }
}

/// STUN messages (`ponko::net::stun`): binding requests as the lobby
/// server's responder answers them (from an IPv4 and an IPv6 address), and
/// responses as a client reads its mapped address. The first 12 bytes are
/// the transaction a client waits for.
pub fn stun(data: &[u8]) {
    use ponko::net::stun;
    use std::net::SocketAddr;

    let _ = stun::is_stun(data);
    if stun::is_binding_request(data) {
        let mut out = Vec::new();
        for from in ["203.0.113.7:4000", "[2001:db8::1]:5000"] {
            let from: SocketAddr = from.parse().expect("an address");
            if stun::binding_response(data, from, &mut out) {
                assert!(out.len() <= 64, "a binding response of {} bytes", out.len());
                let mut tx = [0u8; 12];
                tx.copy_from_slice(&data[8..20]);
                assert_eq!(stun::mapped_address(&out, tx), Some(from), "a response reads back");
            }
        }
    }
    if let Some((tx, response)) = data.split_first_chunk::<12>() {
        let _ = stun::mapped_address(response, *tx);
    }
}

/// The MCP server (`ponko_mcp::Server::handle`): one JSON-RPC message from
/// an agent, then what a game answers it. The input is the agent's message
/// (one line), then one reply line for each request the server makes to
/// the game; `$ID` in a reply is replaced with that request's id, so a
/// reply can be one the server takes. The game is a fake one on loopback,
/// registered in a temporary registry folder, and the server is read-only
/// (no `launch`, no tool that changes a game). `compare_images` and
/// `read_logs` read local files named in the request, by design, and are
/// left out.
pub fn mcp(data: &[u8]) {
    use std::collections::VecDeque;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    type Replies = Arc<Mutex<VecDeque<Vec<u8>>>>;
    struct FakeGame {
        dir: std::path::PathBuf,
        replies: Replies,
    }
    static GAME: std::sync::OnceLock<FakeGame> = std::sync::OnceLock::new();
    let game = GAME.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("its address").port();
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("ponko-fuzz-mcp-{pid}"));
        std::fs::create_dir_all(dir.join("instances")).expect("a registry folder");
        let replies: Replies = Arc::default();
        let queue = replies.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let queue = queue.clone();
                std::thread::spawn(move || {
                    let Ok(mut writer) = stream.try_clone() else { return };
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    while reader.read_line(&mut line).is_ok_and(|n| n > 0) {
                        let id = serde_json::from_str::<serde_json::Value>(&line)
                            .ok()
                            .and_then(|v| v["id"].as_u64())
                            .unwrap_or(0);
                        line.clear();
                        let Some(reply) = queue.lock().expect("replies").pop_front() else {
                            return; // nothing more to say: hang up
                        };
                        let mut reply = String::from_utf8_lossy(&reply).replace("$ID", &id.to_string());
                        reply.push('\n');
                        if writer.write_all(reply.as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        let entry = format!(
            r#"{{"pid":{pid},"port":{port},"token":"fuzz","name":"fuzz","started":1,"headless":true,"cwd":"/nonexistent"}}"#
        );
        std::fs::write(dir.join("instances").join(format!("{pid}-{port}.json")), entry).expect("a registry entry");
        FakeGame { dir, replies }
    });

    let mut lines = data.split(|&b| b == b'\n');
    let Some(request) = lines.next() else { return };
    let Ok(mut request) = serde_json::from_slice::<serde_json::Value>(request) else {
        return;
    };
    if let Some(name) = request.get_mut("params").and_then(|p| p.get_mut("name"))
        && matches!(name.as_str(), Some("compare_images" | "read_logs"))
    {
        *name = serde_json::Value::from("list_instances");
    }
    *game.replies.lock().expect("replies") = lines.take(64).map(<[u8]>::to_vec).collect();
    let mut server = ponko_mcp::Server::new(ponko_mcp::Config {
        instances_dir: game.dir.join("instances"),
        logs_dir: game.dir.join("logs"),
        read_only: true,
    });
    let _ = server.handle(&request);
    game.replies.lock().expect("replies").clear();
}
