//! Finding desyncs in a lockstep session ([`Lockstep`](super::Lockstep)) and the
//! game's own part of the check: the [`StateHash`] hook, the check a peer
//! sends every [`checksum_every`](super::Lockstep::checksum_every) ticks, and
//! the report written when two checks differ.
//!
//! # The check
//!
//! | Bytes | What |
//! |---|---|
//! | 8 | the tick that ran |
//! | 8 | the total: the world's hash combined with the game's sections |
//! | 8 | the world's hash alone (the engine's `world_hash`) |
//! | 1 | part count, at most 64 |
//! | ... | per part: name length, name, hash. The game's sections first, as `game:<name>`, then the world's reflected components and resources |
//! | 4 | the sender's resync count: checks from before a resync are stale |
//!
//! A `RESYNC` message (host to player) carries the resync count it asks
//! for, then the host's check of the tick that differed.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ponko_ecs::World;

use super::Desync;
use super::engine::{Engine, Given, HashParts};

/// Parts a check message carries at most; a desync names only these.
pub(super) const CHECK_PARTS: usize = 64;
/// Bytes of a part's name a check message carries at most.
const NAME: usize = 64;
/// What a game section's name starts with among a check's parts.
const SECTION: &str = "game:";

/// The game's own part of the lockstep check, for a simulation whose state
/// lives outside the ECS world (a graph, a grid, an economy in a resource
/// the engine doesn't reflect): give it with
/// [`Lockstep::state_hash`](super::Lockstep::state_hash) on every peer.
///
/// Every [`checksum_every`](super::Lockstep::checksum_every) ticks, after the
/// tick, [`hash`](Self::hash) adds named sections to the check. The peers
/// compare them together with the world's reflected components, and a
/// [`Desync`] names the sections that differ. A game that keeps a hash up
/// to date as its state changes hands it over as it is, which costs next
/// to nothing; otherwise it can give bytes for the engine to hash.
///
/// [`dump`](Self::dump) is optional: with
/// [`Lockstep::desync_reports`](super::Lockstep::desync_reports) the engine writes
/// it into the report of a desync, so two peers' reports can be compared
/// line by line.
///
/// A closure `FnMut(&World, &mut StateSections)` is a `StateHash` too.
///
/// ```
/// # use ponko_net::ponko;
/// use ponko::net::{Lockstep, StateHash, StateSections};
/// use ponko::prelude::*;
///
/// /// The simulation: kept outside the ECS, in a resource.
/// struct Grid {
///     cells: Vec<u8>,
///     /// Updated by the simulation as cells change.
///     hash: u64,
/// }
///
/// struct GridHash;
///
/// impl StateHash for GridHash {
///     fn hash(&mut self, world: &World, sections: &mut StateSections) {
///         let grid = world.resource::<Grid>();
///         sections.hash("grid", grid.hash);
///     }
///     fn dump(&mut self, world: &World, out: &mut Vec<u8>) {
///         for row in world.resource::<Grid>().cells.chunks(16) {
///             out.extend(row.iter().map(|&c| b'0' + c % 10));
///             out.push(b'\n');
///         }
///     }
/// }
///
/// let net = Lockstep::host("127.0.0.1:0", 4).unwrap().state_hash(GridHash);
/// # let _ = net;
/// ```
pub trait StateHash: Send + 'static {
    /// After a checked tick: adds the game's sections with
    /// [`StateSections::hash`] or [`StateSections::bytes`]. Runs on the
    /// game thread every `checksum_every` ticks, on every peer.
    fn hash(&mut self, world: &World, sections: &mut StateSections);

    /// After a checked tick, only with
    /// [`desync_reports`](super::Lockstep::desync_reports): a readable account
    /// of the game's state (text is easiest to compare) for a report, should
    /// this tick turn out to differ. Writes nothing by default.
    fn dump(&mut self, world: &World, out: &mut Vec<u8>) {
        let _ = (world, out);
    }
}

impl<F: FnMut(&World, &mut StateSections) + Send + 'static> StateHash for F {
    fn hash(&mut self, world: &World, sections: &mut StateSections) {
        self(world, sections);
    }
}

/// The sections a [`StateHash`] adds to a check, each a name and a 64-bit
/// hash. Names are short labels (a report shows up to 64 bytes of each);
/// a name given twice combines both values into one section, in order.
///
/// ```
/// # use ponko_net::ponko;
/// let mut sections = ponko::net::StateSections::default();
/// sections.hash("economy", 0x1234).bytes("map", &[1, 2, 3]);
/// assert_eq!(sections.get("economy"), Some(0x1234));
/// assert_eq!(sections.len(), 2);
/// ```
#[derive(Clone, Debug, Default)]
pub struct StateSections {
    parts: Vec<(&'static str, u64)>,
    /// The session's [`Lockstep::game_state_only`](super::Lockstep::game_state_only):
    /// the world is left out of the check, the sections are all of it.
    pub(super) game_only: bool,
    /// What hashes the world.
    pub(super) engine: Given,
}

impl StateSections {
    /// Adds a section whose hash the game computed (for example one it
    /// updates as the state changes).
    pub fn hash(&mut self, name: &'static str, hash: u64) -> &mut Self {
        match self.parts.iter_mut().find(|(n, _)| *n == name) {
            Some((_, h)) => *h = mix(h.rotate_left(29) ^ hash),
            None => self.parts.push((name, hash)),
        }
        self
    }

    /// Adds a section the engine hashes from `bytes` (a word at a time; about
    /// a gigabyte in 0.1 s).
    pub fn bytes(&mut self, name: &'static str, bytes: &[u8]) -> &mut Self {
        self.hash(name, super::join::checksum(bytes))
    }

    /// The hash of the section `name`, if it was added.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<u64> {
        self.parts.iter().find(|(n, _)| *n == name).map(|&(_, h)| h)
    }

    /// How many sections there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// None yet, of a session on a [`TestWorld`](super::test_world::TestWorld).
    #[cfg(test)]
    pub(super) fn tested() -> Self {
        Self {
            engine: Given(&super::test_world::TestEngine),
            ..Self::default()
        }
    }

    fn clear(&mut self) {
        self.parts.clear();
    }
}

/// SplitMix64's finalizer.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The world's hash parts with the game's sections in front (as
/// `game:<name>`) and in the total. Without sections, this is the world's
/// hash alone, as before the hook existed. Returns the world's own total
/// too. With [`game_only`](StateSections::game_only) the world is left
/// out: the sections are the whole check.
pub(super) fn full_hash(
    world: &World,
    game: Option<&mut dyn StateHash>,
    sections: &mut StateSections,
) -> (u64, HashParts) {
    let hash = world_parts(sections.engine.0, world, sections.game_only);
    let sections = game_sections(world, game, sections);
    with_sections(hash, sections)
}

/// The world's hash parts for a check: none when the session checks the
/// game's own state only ([`Lockstep::game_state_only`](super::Lockstep::game_state_only)).
pub(super) fn world_parts(engine: &dyn Engine, world: &World, game_only: bool) -> HashParts {
    if game_only {
        HashParts::default()
    } else {
        engine.hash(world)
    }
}

/// The game's sections now: the half of [`full_hash`] that needs the game,
/// on the game thread. Left in `sections` and returned.
pub(super) fn game_sections<'a>(
    world: &World,
    game: Option<&mut dyn StateHash>,
    sections: &'a mut StateSections,
) -> &'a [(&'static str, u64)] {
    sections.clear();
    if let Some(game) = game {
        game.hash(world, sections);
    }
    &sections.parts
}

/// The world's `hash` with the game's `sections` in front and in the
/// total, and the world's own total: the other half of [`full_hash`],
/// which needs no world (a join capture runs it on its job, on the hash of
/// its copy).
pub(super) fn with_sections(mut hash: HashParts, sections: &[(&'static str, u64)]) -> (u64, HashParts) {
    let ecs = hash.total;
    if !sections.is_empty() {
        let mut total = ecs;
        for &(name, h) in sections {
            total = mix(total.rotate_left(23) ^ h ^ super::join::checksum(name.as_bytes()));
        }
        hash.total = total;
        let mut parts = Vec::with_capacity(sections.len() + hash.parts.len());
        parts.extend(sections.iter().map(|&(n, h)| (format!("{SECTION}{n}"), h)));
        parts.append(&mut hash.parts);
        hash.parts = parts;
    }
    (ecs, hash)
}

/// A hash of the simulation at one tick, part by part.
pub(super) struct Check {
    pub(super) tick: u64,
    /// The world's hash alone.
    pub(super) world: u64,
    /// The total over everything, and the parts: the game's sections first.
    pub(super) hash: HashParts,
    /// The sender's resyncs so far.
    pub(super) epoch: u32,
    /// Our own check: the game's dump after the tick, for a report.
    pub(super) dump: Vec<u8>,
}

impl Check {
    /// Hashes the simulation after `tick` (and dumps it, if `dump`).
    pub(super) fn of(
        world: &World,
        tick: u64,
        epoch: u32,
        mut game: Option<&mut dyn StateHash>,
        sections: &mut StateSections,
        dump: bool,
    ) -> Check {
        let (ecs, hash) = full_hash(world, game.as_deref_mut(), sections);
        let mut out = Vec::new();
        if dump && let Some(game) = game {
            game.dump(world, &mut out);
        }
        Check {
            tick,
            world: ecs,
            hash,
            epoch,
            dump: out,
        }
    }

    /// The world's check alone, for tests.
    #[cfg(test)]
    pub(super) fn plain(world: &World, tick: u64) -> Check {
        Check::of(world, tick, 0, None, &mut StateSections::tested(), false)
    }

    /// A copy without the dump, to send again.
    pub(super) fn copy(&self) -> Check {
        Check {
            tick: self.tick,
            world: self.world,
            hash: self.hash.clone(),
            epoch: self.epoch,
            dump: Vec::new(),
        }
    }

    pub(super) fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.tick.to_le_bytes());
        out.extend_from_slice(&self.hash.total.to_le_bytes());
        out.extend_from_slice(&self.world.to_le_bytes());
        let parts = self.hash.parts.len().min(CHECK_PARTS);
        out.push(parts as u8);
        for (name, hash) in &self.hash.parts[..parts] {
            let name = short(name).as_bytes();
            out.push(name.len() as u8);
            out.extend_from_slice(name);
            out.extend_from_slice(&hash.to_le_bytes());
        }
        out.extend_from_slice(&self.epoch.to_le_bytes());
    }

    pub(super) fn read(r: &mut super::lockstep::Reader) -> Option<Check> {
        let tick = r.u64()?;
        let total = r.u64()?;
        let world = r.u64()?;
        let n = r.u8()?;
        let mut parts = Vec::with_capacity(usize::from(n).min(CHECK_PARTS));
        for _ in 0..n {
            let len = r.u8()?;
            let name = String::from_utf8_lossy(r.take(usize::from(len))?).into_owned();
            parts.push((name, r.u64()?));
        }
        let epoch = r.u32()?;
        Some(Check {
            tick,
            world,
            hash: HashParts { total, parts },
            epoch,
            dump: Vec::new(),
        })
    }

    /// What differs between our check and `theirs` (from `player`), if
    /// anything.
    pub(super) fn compare(&self, theirs: &Check, player: usize) -> Option<Desync> {
        if self.hash.total == theirs.hash.total {
            return None;
        }
        Some(desync(
            self.tick,
            player,
            (self.world, &self.hash),
            (theirs.world, &theirs.hash),
        ))
    }
}

/// The start of a part's name that a message carries.
fn short(name: &str) -> &str {
    &name[..name.floor_char_boundary(NAME)]
}

/// The parts of `hash` a message carries, by the names it gives them: only
/// those can be compared.
fn as_sent(hash: &HashParts) -> HashParts {
    let parts = hash.parts.iter().take(CHECK_PARTS);
    HashParts {
        total: hash.total,
        parts: parts.map(|(name, h)| (short(name).to_string(), *h)).collect(),
    }
}

/// A [`Desync`] at `tick` with `player`, from both sides' hashes: (the
/// world's alone, all of it).
pub(super) fn desync(tick: u64, player: usize, ours: (u64, &HashParts), theirs: (u64, &HashParts)) -> Desync {
    let (mut sections, mut components) = (Vec::new(), Vec::new());
    for name in as_sent(ours.1).differing(&as_sent(theirs.1)) {
        match name.strip_prefix(SECTION) {
            Some(section) => sections.push(section.to_string()),
            None => components.push(name),
        }
    }
    Desync {
        tick,
        player,
        components,
        world: ours.0 != theirs.0,
        sections,
        ours: ours.1.total,
        theirs: theirs.1.total,
        report: None,
    }
}

/// The desyncs a peer found, and where its reports go.
#[derive(Default)]
pub(super) struct DesyncLog {
    /// The first desync since the last resync (what `Lockstep::desync` says).
    pub(super) first: Option<Desync>,
    /// Found since the last tick ran.
    found: Vec<Desync>,
    /// Found before the tick that ran last (what `Lockstep::desyncs` says).
    pub(super) events: Vec<Desync>,
    /// Where reports go, if anywhere.
    pub(super) reports: Option<PathBuf>,
}

impl DesyncLog {
    /// Records `desync`, found by player `me` comparing its `own` check
    /// with `theirs`: says so, and writes the report.
    pub(super) fn found(&mut self, mut desync: Desync, own: &Check, theirs: &Check, me: usize) {
        if let Some(dir) = &self.reports {
            desync.report = write_report(dir, &desync, own, theirs, me);
        }
        eprintln!("ponko lockstep: {desync}");
        if self.first.is_none() {
            self.first = Some(desync.clone());
        }
        self.found.push(desync);
    }

    /// Records a desync found without both checks at hand (a joiner whose
    /// loaded state differs): no report.
    pub(super) fn found_without_checks(&mut self, desync: Desync) {
        if self.first.is_none() {
            self.first = Some(desync.clone());
        }
        self.found.push(desync);
    }

    /// A tick runs: what was found since the last one becomes its events.
    pub(super) fn tick_ran(&mut self) {
        std::mem::swap(&mut self.events, &mut self.found);
        self.found.clear();
    }

    /// Whether reports want the game's dump with every check.
    pub(super) fn dumps(&self) -> bool {
        self.reports.is_some()
    }
}

/// Writes the report of `desync` into `dir` as
/// `desync-t<tick>-p<me>-vs-p<player>.txt`; its path, or `None` (and a
/// message) if it couldn't be written.
fn write_report(dir: &Path, desync: &Desync, own: &Check, theirs: &Check, me: usize) -> Option<PathBuf> {
    let path = dir.join(format!("desync-t{}-p{me}-vs-p{}.txt", desync.tick, desync.player));
    let mut text = String::new();
    let _ = writeln!(text, "ponko lockstep desync report");
    let _ = writeln!(text, "tick: {}", desync.tick);
    let _ = writeln!(text, "this peer: player {me}");
    let _ = writeln!(text, "compared with: player {}", desync.player);
    let _ = writeln!(
        text,
        "total: ours {:016x} theirs {:016x}",
        own.hash.total, theirs.hash.total
    );
    if own.world == 0 && theirs.world == 0 {
        // Lockstep::game_state_only: a hashed world is never 0 in practice.
        let _ = writeln!(text, "world (ECS): not checked (Lockstep::game_state_only)");
    } else {
        let _ = writeln!(
            text,
            "world (ECS): ours {:016x} theirs {:016x}{}",
            own.world,
            theirs.world,
            if desync.world { " (differs)" } else { "" }
        );
    }
    let _ = writeln!(text, "differing sections: {}", desync.sections.join(", "));
    let _ = writeln!(text, "differing components: {}", desync.components.join(", "));
    let _ = writeln!(text, "parts (name, ours, theirs):");
    let (ours, theirs) = (as_sent(&own.hash).parts, as_sent(&theirs.hash).parts);
    let find = |parts: &[(String, u64)], name: &str| parts.iter().find(|(n, _)| n == name).map(|&(_, h)| h);
    let mut names: Vec<&str> = ours.iter().map(|(n, _)| n.as_str()).collect();
    let only_theirs = theirs.iter().map(|(n, _)| n.as_str());
    names.extend(only_theirs.filter(|n| find(&ours, n).is_none()));
    let hex = |h: Option<u64>| h.map_or_else(|| "-".repeat(16), |h| format!("{h:016x}"));
    for name in names {
        let (a, b) = (find(&ours, name), find(&theirs, name));
        let mark = if a == b { "" } else { "  <- differs" };
        let _ = writeln!(text, "  {name} {} {}{mark}", hex(a), hex(b));
    }
    let _ = writeln!(
        text,
        "dump of this peer after tick {} ({} bytes):",
        desync.tick,
        own.dump.len()
    );
    let mut bytes = text.into_bytes();
    bytes.extend_from_slice(&own.dump);
    match std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, &bytes)) {
        Ok(()) => Some(path),
        Err(e) => {
            eprintln!(
                "ponko lockstep: couldn't write the desync report {}: {e}",
                path.display()
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_change_the_total_and_name_themselves() {
        let world = World::new();
        let mut sections = StateSections::tested();
        let (ecs, plain) = full_hash(&world, None, &mut sections);
        assert_eq!(plain.total, ecs, "without sections, the world's hash alone");
        let mut a = |_: &World, s: &mut StateSections| {
            s.hash("graph", 1).hash("economy", 2);
        };
        let (_, with) = full_hash(&world, Some(&mut a), &mut sections);
        assert_ne!(with.total, ecs);
        assert_eq!(with.parts[0], ("game:graph".to_string(), 1));
        let mut b = |_: &World, s: &mut StateSections| {
            s.hash("graph", 1).hash("economy", 3);
        };
        let (_, other) = full_hash(&world, Some(&mut b), &mut sections);
        let d = desync(9, 1, (ecs, &with), (ecs, &other));
        assert_eq!((d.sections.as_slice(), d.world), (&["economy".to_string()][..], false));
        assert!(d.components.is_empty());
    }

    #[test]
    fn game_only_checks_leave_the_world_out_and_still_name_sections() {
        use crate::test_world::{TestWorld, plain};
        #[derive(Clone, Copy, ponko_ecs::Component)]
        struct Camera(u32);
        plain!(Camera, |c| [c.0.into(), 0], |[c, _]| Camera(c as u32));
        // Two peers with the same game state and different views.
        let peer = |views: usize, cells: u64| {
            let mut world = World::new();
            world.count::<Camera>();
            world.spawn_batch((0..views).map(|i| (Camera(i as u32),)));
            let mut game = move |_: &World, s: &mut StateSections| {
                s.hash("cells", cells);
            };
            let mut sections = StateSections {
                game_only: true,
                ..StateSections::tested()
            };
            let check = Check::of(&world, 7, 0, Some(&mut game), &mut sections, false);
            sections.game_only = false;
            let whole = Check::of(&world, 7, 0, Some(&mut game), &mut sections, false);
            (check, whole)
        };
        let (a, a_whole) = peer(0, 1);
        let (b, b_whole) = peer(3, 1);
        assert!(a.compare(&b, 1).is_none(), "views differ, the game doesn't");
        assert_eq!(a.world, 0, "the world isn't hashed");
        assert_eq!(a.hash.parts, [("game:cells".to_string(), 1)]);
        let d = a_whole.compare(&b_whole, 1).expect("the world check sees the views");
        assert_eq!(d.components, ["Camera"]);
        let (c, _) = peer(3, 2);
        let d = a.compare(&c, 1).expect("the game differs");
        assert_eq!((d.sections.as_slice(), d.world), (&["cells".to_string()][..], false));
        assert!(d.components.is_empty());
    }

    #[test]
    fn a_check_reads_back_what_it_wrote() {
        use crate::test_world::{TestWorld, plain};
        #[derive(Clone, Copy)]
        struct Score(u32);
        plain!(Score, |s| [s.0.into(), 0], |[s, _]| Score(s as u32));
        let mut world = World::new();
        world.count_resource::<Score>();
        world.insert_resource(Score(5));
        let mut sections = StateSections::tested();
        let mut game = |_: &World, s: &mut StateSections| {
            s.bytes("cells", b"abc");
        };
        let check = Check::of(&world, 41, 3, Some(&mut game), &mut sections, false);
        let mut out = Vec::new();
        check.write(&mut out);
        let back = Check::read(&mut super::super::lockstep::Reader(&out)).expect("reads");
        assert_eq!((back.tick, back.world, back.epoch), (41, check.world, 3));
        assert_eq!(back.hash, check.hash);
        assert!(check.compare(&back, 1).is_none());
    }

    #[test]
    fn a_long_name_is_compared_by_what_a_message_carries_of_it() {
        const LONG: &str = "the economy of every city, its roads and the ships on their way: é";
        let check = |graph: u64| {
            let mut game = move |_: &World, s: &mut StateSections| {
                s.hash(LONG, 1).hash("graph", graph);
            };
            Check::of(
                &World::new(),
                1,
                0,
                Some(&mut game),
                &mut StateSections::tested(),
                false,
            )
        };
        let mut out = Vec::new();
        check(2).write(&mut out);
        let theirs = Check::read(&mut super::super::lockstep::Reader(&out)).expect("reads");
        let d = check(3).compare(&theirs, 1).expect("the graph differs");
        assert_eq!(d.sections, ["graph"]);
    }

    /// What the hook adds to a check when the game hands over a ready
    /// hash. `cargo test --release -p ponko_net --lib desync::tests::cost_of_a_ready_hash -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement; run in release with --nocapture"]
    fn cost_of_a_ready_hash() {
        use crate::test_world::{TestWorld, plain};
        #[derive(Clone, Copy, ponko_ecs::Component)]
        struct Pos(u32);
        plain!(Pos, |p| [p.0.into(), 0], |[x, _]| Pos(x as u32));
        struct Graph {
            hash: u64,
        }
        let mut ready = |world: &World, s: &mut StateSections| {
            s.hash("graph", world.resource::<Graph>().hash);
        };
        for entities in [0usize, 1_000, 10_000] {
            let mut world = World::new();
            world.count::<Pos>();
            world.insert_resource(Graph { hash: 0x1234 });
            world.spawn_batch((0..entities).map(|i| (Pos(i as u32),)));
            let mut sections = StateSections::tested();
            let runs: u64 = if entities == 0 {
                200_000
            } else {
                20_000_000 / entities as u64
            };
            fn time(
                world: &World,
                runs: u64,
                sections: &mut StateSections,
                mut hook: Option<&mut dyn StateHash>,
            ) -> f64 {
                let start = std::time::Instant::now();
                for t in 0..runs {
                    std::hint::black_box(Check::of(world, t, 0, hook.as_deref_mut(), sections, false));
                }
                start.elapsed().as_secs_f64() * 1e9 / runs as f64
            }
            // Warm up, then take the best of three of each, alternating.
            time(&world, runs, &mut sections, Some(&mut ready));
            let mut without = f64::MAX;
            let mut with = f64::MAX;
            for _ in 0..3 {
                without = without.min(time(&world, runs, &mut sections, None));
                with = with.min(time(&world, runs, &mut sections, Some(&mut ready)));
            }
            println!(
                "{entities:>6} reflected entities: check without hook {without:>9.0} ns, with a ready hash {with:>9.0} ns, hook adds {:>6.0} ns",
                with - without
            );
        }
    }
}
