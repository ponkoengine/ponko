# Saves and settings

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop, packaged
> and played by the list of checks (recorded on macOS) (their saves and progress files, from
> the package). Tests: `tests/storage.rs`. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> involved. Missing: browser storage is not part of a recorded browser run.
> Also missing: a run on Linux and Windows recorded under `check-results/` for
> this release; the level is tested until it lands.

`ctx.storage` keeps the player's own files: settings, progress, save games.
For volume, language, window and keys there is a shorter way: [one line that
remembers them](player-settings.md).
On the desktop they live in the player's data folder; in a web build, in the
browser's storage. The calls are the same on both, and every write is safe
against crashes.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/storage.rs:storage}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:storage}}
```

</div>
</div>

## Where the files go

Give the game an app id with `Game::app_id` (C++ `game::app_id`, C
`ponko_game_app_id`). Its files go in a folder of that name:

| System | Folder |
|---|---|
| Windows | `%APPDATA%\<app id>\` |
| macOS | `~/Library/Application Support/<app id>/` |
| iOS | `Library/Application Support/<app id>/` in the app's own container, backed up with the device |
| Android | `files/<app id>/` in the app's own data folder, private to it and backed up with the device |
| Linux and other Unix | `$XDG_DATA_HOME/<app id>/`, else `~/.local/share/<app id>/` |
| Web | The page's IndexedDB database `ponko:<app id>` |

Pick the id once and keep it: a new id is a new folder, and the old saves stay
in the old one. Letters, digits, `-`, `_` and `.` (`"space-crab"`,
`"com.example.crabs"`). A game without an app id keeps no files: every call
fails with `ErrorKind::Unsupported`, and `ctx.storage.is_available()` is
`false`.

`ctx.storage.dir()` is the folder (`None` on the web). Two things move it:

- `PONKO_DATA_DIR=<folder>` replaces the system's data folder; the files go
  in `<folder>/<app id>/`. Handy for a smoke test of a packaged game that must
  not touch the real saves.
- `Game::data_dir(folder)` names the exact folder. Tests use it to give each
  test a folder of its own; a portable install can keep its saves beside the
  game.

## Reading and writing

| Call | What it does |
|---|---|
| `write(name, bytes)`, `write_json(name, &value)` | Writes the file, creating its folders. |
| `read(name)`, `read_json::<T>(name)` | The file's bytes, or the value. `ErrorKind::NotFound` if there is none. |
| `read_backup(name)` | The file as it was before its last write. |
| `exists(name)`, `list()` | Whether a file is there; every file's name, sorted. |
| `delete(name)` | Deletes the file and its backup. A missing file is fine. |

Names are relative, with `/` between folders (`"saves/slot1.json"`). Each part
uses letters, digits, spaces, `-`, `_` and `.`, and doesn't start with a `.`;
anything else (`..`, `\`, `:`, a device name like `NUL`) is
`ErrorKind::Invalid`, so a name can't leave the folder or mean something
different on another system. Names ending in `.tmp` or `.bak` are the engine's
own (see below).

Errors are `ponko::prelude::Error`s with the file's name as their path. A
missing file is a first run, not a failure: start from the defaults. A file
that doesn't parse, or holds values your game can't have produced, may be
damaged: start from the defaults, tell the player, and keep the bytes (the
reference game copies them to `<name>.bad`; in C++ `ctx.storage_load<T>` does
all of that). A write that fails (a read-only
or full disk) shouldn't stop the game either; say that it couldn't save.
Some writes fail only [after their call returned](#when-a-save-fails-later).

## Safe writes

A crash, a killed process or a power cut in the middle of a write never
leaves a half-written file. `write` does it in steps:

1. the bytes go to `<name>.tmp`, and are flushed to the disk;
2. the current file is kept as `<name>.bak`;
3. a rename puts the new file in place. A rename is atomic: the name is the
   old file or the new one, never a mix.

A crash before step 3 leaves the old file in place, and the next write
replaces the leftover `<name>.tmp`. `list` doesn't show either suffix.
`read_backup` gives the version before the last write, for a game that wants
to offer "the save before" when the newest one is damaged by something else.
The engine's tests simulate a crash between each step and check that the old
save is read back whole.

The scenes, prefabs and other files saved into `assets/` (`save_scene`,
`save_prefab`, the editor) are written the same way, but without the `.bak`:
version control keeps those.

## Save slots

`ctx.save_world(slot)` saves the world's reflected components and resources
([reflection](reflection.md)) to `saves/<slot>.json` (or `.save`, see
[large worlds](#large-worlds)), and `ctx.load_world(slot)` replaces the world
with it: the same load as [`load_scene`](scenes.md), from the player's storage
instead of the assets, so its table of what a load replaces and keeps applies.
`ctx.storage.world_slots()` lists the slots, `ctx.storage.delete_world(slot)`
removes one. C and C++: `ponko_ctx_save_world`,
`ponko_ctx_load_world` and `ctx.save_world`, `ctx.load_world`.

A save doesn't stop the game. The call copies the values and returns, and the
file is written in the background; the save holds the world as it was at the
call. You need not wait for it: a load, another save and the end of the game do.
A disk may still refuse the file later: [tell the
player](#when-a-save-fails-later). `ctx.save_world_now(slot)` returns when the
file is on the disk, for a tool or a test. That takes 10 to 90 ms, which a player
sees.

A save holds what the game can't rebuild: entities with `NotSaved` and
[derived entities](ecs.md#derived-entities) are left out. A [level spawned from Tiled or LDtk](tiles.md#saves-of-a-level-that-doesnt-remember) is, all
but its prefab objects; after `load_world`, spawn it again with
`LevelOptions::without_saved_objects`.

A component that refers to an entity the save doesn't hold, because that one
has `NotSaved` or was despawned before, keeps the reference, and it is dead
after the load: `world.get` gives `None`, and no entity spawned later ever
gets that id. So check a loaded target as you would any other, and find or
spawn again what isn't saved.

A save slot is one player's file, so `load_world` is refused while a
[lockstep session](lockstep.md) is connecting or running: the other peers
don't have it. With [replication](replication.md) the server loads it and takes
the others along, each with the character they had:
[Go on from a save](shared-levels.md#go-on-from-a-save).

### A load menu

`ctx.save_slot(slot, note)` is `save_world` with something for the menu to show:
a line of text, and a picture if you ask for one.

```rust
{{#include ../../examples/save_slots.rs:save}}
```

`ctx.storage.slots()` lists the saves, the newest first, without reading a
world:

| Field | What |
|---|---|
| `name` | The slot, for `load_world` and `delete_world` |
| `text` | The line the save was made with |
| `saved_at`, `ago()` | When |
| `playtime` | How long it was played (`ctx.time.playtime()`): real time without the pauses. Loading goes on from it; set it to zero with `ctx.time.set_playtime` where a new game begins. |
| `picture(&mut ctx.gfx)` | The picture as a texture, or `None` |
| `from_newer_version` | A newer version of the game made it ([`SaveMigrations`](reflection.md)), this one can't load it |
| `broken` | It is damaged. It stays in the list, so the player can delete it. |
| `loads()` | Neither of the two |

`ctx.storage.latest_slot()` is the newest one that can be loaded, for
"Continue".

The picture is the world as the next frame draws it, without the UI, 320 pixels
wide. The game doesn't stop for it: it is there a few frames after the save, and
a "save and quit" waits for it. Headless runs draw nothing, so they make none.

An autosave gets the same from `ctx.storage.set_save_note(note)`: every save
from then on has it, also those made [by
region](#saving-by-region). Set it where the player gets to a new place.

C++ has the same list:

```cpp
{{#include ../../examples/cpp/guide.cpp:save_slots}}
```

The whole menu of the [`save_slots`](https://github.com/ponkoengine/ponko/blob/main/examples/save_slots.rs)
example, whose rows are [UI files](ui-files.md):

```rust
{{#include ../../examples/save_slots.rs:menu}}
```

Beside `saves/<slot>.json` there are `saves/<slot>.about` (the text, the times
and the version) and `saves/<slot>.png`. The engine writes and deletes them with
the save, in the browser too. [Steam's cloud](steam.md) takes them along with
`"saves/"`. A save that comes without them is listed with what it says itself.

### Clocks

A slot remembers the simulation clock, and `load_world` puts it back:
`sim_tick()` and `sim_time()` go on from where they were at the save. The
clocks of the running program don't change: `elapsed()` and `frame()` count
from its start. So store a moment in simulation time, never in `elapsed()`:

```rust
# use ponko::prelude::*;
# use serde::{Deserialize, Serialize};
/// The simulation time a dash is ready again at.
#[derive(Component, Clone, Serialize, Deserialize)]
struct DashReadyAt(f64);

fn dash(ctx: &mut Ctx) {
    let now = ctx.time.sim_time();
    ctx.world.query::<&mut DashReadyAt>().for_each(|ready| {
        if now >= ready.0 {
            ready.0 = now + 2.0; // also right after a save and a load
        }
    });
}
```

`World::save`, scenes and `load_scene` leave the clock alone, so does a slot
saved before slots had it, and while a [replication session](replication.md)
runs, its clock stays. The save holds the tick: a game that changes its
`fixed_hz` between two versions has other `sim_time()`s for it.

### What can't be saved

A save keeps every reflected component and resource or it fails. A component
that [isn't reflected](reflection.md), because it lacks the serde derives, is
left out, and the log names it the first time. While you make the game, so does
a resource of yours that lacks `#[derive(Resource, Serialize, Deserialize)]`. When a value can't be written, `World::save` and
everything built on it (the slots here, in the background and by region,
`save_scene`, `save_prefab`, the editor's Play) returns an error that names
the component and the entity, or the resource, and the old slot or file stays
as it was.

The usual reason is a map whose keys aren't text or numbers, such as tiles by
position: a save has the shape of JSON, whose keys are strings. Save such a
map as a list of pairs:

```rust
# use ponko::prelude::*;
use std::collections::HashMap;
use serde::{Deserialize, Serialize};

/// `#[serde(with = "pairs")]`: a map as `[[key, value], ...]`.
mod pairs {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::HashMap;

    pub fn serialize<S: Serializer>(map: &HashMap<(i32, i32), u8>, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(map)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<HashMap<(i32, i32), u8>, D::Error> {
        Ok(Vec::deserialize(d)?.into_iter().collect())
    }
}

#[derive(Component, Clone, Serialize, Deserialize)]
struct Explored(#[serde(with = "pairs")] HashMap<(i32, i32), u8>);
```

A value the game can rebuild needs no saving at all: mark the field
`#[serde(skip)]`.

Infinity and NaN are kept, in both formats, though JSON has no word for them:
a float that is one is saved as `{ "$float": "inf" }`, `"-inf"` or `"nan"`
(a NaN with other bits than Rust's `f32::NAN` has them in hex, such as
`"nan:ffc00000"`). A save migration that converts such a field sees that
object. As the key of a map they can't be saved.

### When a save fails later

`save_world` and `save_slot` write their file after the call returned,
and [in a browser](#in-the-browser) every write is only handed over: the
browser may still reject it, usually because the site's storage is full.
`take_write_errors()` has what failed since the last time you asked, each error
with its file as the path; the log says it too. Ask once a frame and tell the player:

```rust
# use ponko::prelude::*;
/// Frame system: tells the player what went wrong.
fn save_errors(ctx: &mut Ctx) {
    for e in ctx.storage.take_write_errors() {
        eprintln!("{e}"); // the reason, for the log
        let what = e.path().unwrap_or("your progress");
        ctx.ui.toast(format!("Not saved: {what}")).kind(ponko::ui::ToastKind::Error);
    }
}
# let dir = std::env::temp_dir().join(format!("ponko-book-save-errors-{}", std::process::id()));
# Game::new("Crabs", 800, 600).data_dir(&dir).system(save_errors).run_headless(1);
# let _ = std::fs::remove_dir_all(dir);
```

`ctx.storage.is_saving()` is for a "Saving..." sign. When it turns `false`, that
only says that nothing is on its way any more;
with no error, everything was kept. A file whose write failed holds what it held
before: the save before it is still there. C and C++:
`ponko_ctx_storage_take_write_errors` and `ctx.storage_take_write_errors()`,
one `<file>: <reason>` per failure.

## Large worlds

A JSON save is easy to read and diff, but for a world of a million entities
it is hundreds of megabytes. Choose the smaller and quicker format:

```rust
# use ponko::prelude::*;
use ponko::reflect::SaveFormat;
# let dir = std::env::temp_dir().join(format!("ponko-book-large-saves-{}", std::process::id()));
# Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
ctx.storage.set_save_format(SaveFormat::Binary); // once, in setup

// Later, when the player saves:
ctx.save_world("autosave").unwrap();
# });
# let _ = std::fs::remove_dir_all(dir);
```

- **`SaveFormat::Binary`** writes slots as `saves/<slot>.save`: the same
  save as the JSON (entities, components, resources, versions), as
  [MessagePack](https://msgpack.org) compressed with
  [LZ4](https://lz4.org), with a checksum that refuses a damaged file.
  Every load reads both formats, telling them apart by the first bytes, so
  slots saved as JSON before the switch still load, and
  [save migrations](#save-migrations) run on both. Saving a slot removes its
  file in the other format. `SaveFormat::encode` and `SaveFormat::decode`
  convert a save (`World::save`) yourself, for files of your own.
- **`save_world`** copies the world's reflected components
  on the game's thread, column by column (a few milliseconds for a million
  entities), and returns; a [job](streaming.md) builds the save from the
  copy, encodes it and writes it, so the game goes on changing the world
  meanwhile. The save holds the world as it was at the call. The copy's
  memory is kept for the next save, so repeated autosaves don't
  allocate it again. Storage acts as if the save were written at the call:
  saves are written in order, and a call that touches the slot
  (`read`, `list`, `load_world`, another save) waits for it. `is_saving()`
  is `true` until it is written, `finish_saves()` waits for all of them, and
  the game waits for them when it ends. `take_write_errors()` [says what
  failed](#when-a-save-fails-later). On the web, the save is handed to the browser before
  the call returns, and only `take_write_errors()` knows if it was kept.

A world of 1,000,000 entities in twelve archetypes (a `Transform2D` and a
two-field component each; some with a velocity, an enum, a `String` name,
a `Vec`, a component that isn't reflected or `NotSaved`), binary saves,
measured with `cargo run --release -p ponko_bench --bin capture` on a
14-core laptop with other builds running (2026-12-10; the median of five
runs):

| | Before: `World::save` on the game thread | After: `save_world` |
|---|---|---|
| Game thread stopped while saving | 13.4 s (best 6.5 s) | 15 ms (best 10 ms) |
| Until the file is written | the same | 2.9 s (best 2.2 s) |
| A lockstep join's capture | 4.2 s (best 1.7 s) | 14 ms (best 8 ms) |

For 100,000 entities the pause went from 0.7 s to 2 ms. While the job
works, nothing the game does waits for it: a pass over every entity on the
game thread takes as long as without it (median 0.17 ms for a million,
p99 0.04 ms for 100,000), and its rare slow pass is no slower than beside
the same number of threads that only spin. The job uses half the cores.

`WorldCapture` (in `ponko::reflect`) is the copy on its own, for a save of
your own: `capture(&world)` on the game thread, then `save()`,
`hash_parts()` or `save_arrangement()` from any thread, which give the
same as `World::save`, `WorldHashParts::of` and `World::save_arrangement`
on the world at the capture. A component whose `Clone` the ECS doesn't
know (registered without it) can't be copied: the capture then falls
back to saving on the game thread, and `uncopied()` names the component.

```rust
# use ponko::prelude::*;
use ponko::reflect::{WorldCapture, WorldReflect};
# let mut world = World::new();
# world.reflect::<ponko::d2::Transform>();
# world.spawn((ponko::d2::Transform::default(),));
let mut capture = WorldCapture::new(); // keep it: the next capture reuses its memory
capture.capture(&world); // on the game thread: a copy, no save yet
let save = std::thread::scope(|s| s.spawn(|| capture.save()).join().unwrap());
assert_eq!(save.unwrap(), world.save().unwrap());
```

### Saving by region

A large world of which little changes between autosaves (a map in
chunks, cities, levels) doesn't have to write all of it each time. Give
its entities a `SaveRegion` (in `ponko::storage`): a key of your choice,
one per chunk. `save_world_by_region` writes the slot as a folder,
`saves/<slot>.regions/`, with one file per region and one for the
entities without a key and the world's resources. A region that is the
same as at the slot's last save isn't written again:

```rust
# use ponko::prelude::*;
use ponko::storage::SaveRegion;
# let dir = std::env::temp_dir().join(format!("ponko-book-regions-{}", std::process::id()));
# Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
for chunk in 0..16 {
    ctx.world.spawn((ponko::d2::Transform::default(), SaveRegion(chunk)));
}
let saving = ctx.save_world_by_region("world").unwrap();
// Later, after the game changed chunk 3 only:
# let first = saving.wait().unwrap();
# assert_eq!(first.regions_written, 17);
# let mut q = ctx.world.query::<(&mut ponko::d2::Transform, &SaveRegion)>();
# q.for_each(|(t, r)| if r.0 == 3 { t.position.x += 1.0 });
let mut saving = ctx.save_world_by_region("world").unwrap();
// Each frame, until it's written:
if let Some(written) = saving.take() {
    let stats = written.expect("saved");
    println!("{} of {} regions written", stats.regions_written, stats.regions);
}
# ctx.storage.finish_saves();
ctx.load_world("world").unwrap(); // reads the folder back
# });
# let _ = std::fs::remove_dir_all(dir);
```

It takes the same copy as `save_world`, and the job makes
each region's save and compares it with the slot's files: regions that
didn't change cost the job their save, not a write. Every file is named
after its content and written before a small manifest that names them;
the manifest is written last, [safely](#safe-writes), and files no longer
named are deleted after it. A crash part way therefore leaves the slot as
it was last saved. `load_world`, `world_slots` and `delete_world` treat
the folder like any other slot; saving the slot with `save_world`
replaces the folder with one file, and the
other way round. If the game dies in the middle of such a switch, the slot
has both, and `load_world` takes the newer one, or the other if the newer
one can't be read.

A region slot has no backup: only the files of its last save are kept, and
`read_backup` can't bring back the save before it. A game that wants one
alternates between two slots.

**State outside the world.** A game that keeps large state in its own
structures (a terrain grid, a pathfinding graph) adds a `SaveSection` for
it, once, with `add_save_section(name, section)`. Its `capture` runs on
the game's thread at each save and returns a closure that writes the bytes
on the job: copy what it needs (or take an `Arc` of it) quickly, and
serialize in the closure. Its `restore` gets the bytes back after
`load_world` has loaded the world. A section's file is, like a region's,
written only when its bytes changed.

```rust
# use ponko::prelude::*;
use ponko::storage::{SaveSection, SectionWriter};
use std::sync::{Arc, Mutex};

/// Heights the game keeps beside the world.
struct Heights(Arc<Mutex<Vec<u8>>>);

impl SaveSection for Heights {
    fn capture(&self, _: &World) -> SectionWriter {
        let heights = self.0.lock().unwrap().clone(); // quick, on the game's thread
        Box::new(move |out: &mut Vec<u8>| out.extend_from_slice(&heights)) // on the job
    }
    fn restore(&self, _: &mut World, bytes: &[u8]) -> Result<(), Error> {
        *self.0.lock().unwrap() = bytes.to_vec();
        Ok(())
    }
}
# let dir = std::env::temp_dir().join(format!("ponko-book-sections-{}", std::process::id()));
# Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
let heights = Arc::new(Mutex::new(vec![7; 1024]));
ctx.storage.add_save_section("heights", Heights(Arc::clone(&heights))).unwrap();
ctx.save_world_by_region("world").unwrap().wait().unwrap();
heights.lock().unwrap().fill(0);
ctx.load_world("world").unwrap();
assert_eq!(heights.lock().unwrap()[0], 7);
# });
# let _ = std::fs::remove_dir_all(dir);
```

A slot with a section can only be loaded once a section of that name is
added: `load_world` refuses it before replacing the world. Lockstep joins
don't send sections; a game that needs its own state in a join gives a
`JoinState` ([lockstep](lockstep.md#joining-a-running-session)).

What isn't there yet: a region's save is still made at each save, even
when nothing in it changed (only the write is skipped), so the job's time
grows with the whole world, not with what changed. Region saves are
Rust-only.

C and C++ games save slots as JSON on the game's thread for now: the binary
format, background saves and region saves are Rust-only.

## Save migrations

The engine reads its own older save layouts by itself. Your components are
yours: rename one, or change what a field means, and the saves players
already have stop loading. `#[serde(default)]` covers a new field, but not a
rename or a conversion. `SaveMigrations` (in `ponko::reflect`) covers the
rest. It is the game's save version, plus the changes from each older
version to the next. Put it in the world as a resource before the first load:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/save_migrations.rs:migrations}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:save_migrations}}
```

</div>
</div>

- **The version.** Every world save records the game's version as
  `"game_version"`. A save without one, from before the game had
  migrations, is version 0. Raise the version whenever a change would break
  older saves, and add a step from the old version that says what changed.
  A version that needs no change needs no step.
- **Steps run in a chain.** Loading a save of version 1 into a game of
  version 3 runs the steps from 1 and from 2, in that order, on the save's
  JSON. Then the load goes on as usual: every component is checked before
  the world changes. A step never runs twice, and each step only has to know
  its own two versions.
- **Every load migrates.** `ctx.load_world`, `load_scene`, `World::load`,
  the editor and the control endpoint's `world.load` all run the steps, so a
  scene saved by an older version of the game loads too.
  `SaveMigrations::migrate(&save)` returns the migrated JSON without loading
  it, if you want to look at it or keep it.
- **A save from a newer game is refused.** If the save's version is above
  the game's, this build can't know what changed, so the load fails with
  `ReflectError::NewerSave { saved, current }` and the world is unchanged.
  Through `Ctx` it is an `Error` of kind `ErrorKind::Unsupported`, with both
  versions in the message: tell the player to update the game. A step that
  fails (a `convert_field` returning `Err`, a rename onto a component the
  entity already has) is `ReflectError::Migration` (kind `Json`). It names
  the versions, the entity and the component.

What a `Migration` can change:

| Change | Call |
|---|---|
| Component renamed | `rename_component(from, to)` |
| Component removed | `remove_component(name)`. An entity left with nothing is dropped. |
| Field renamed, added, removed | `rename_field`, `add_field(component, field, value)`, `remove_field` |
| Field retyped or its meaning changed | `convert_field(component, field, \|old\| Ok(new))` |
| Component retyped (a tuple struct, an enum) | `convert_component(name, \|old\| Ok(new))` |
| Component split | `split_component(from, &[(part, &[fields]), ...])` |
| Components merged | `merge_components(&[from, ...], into)` |
| Reflected resource renamed, removed, converted | `rename_resource`, `remove_resource`, `convert_resource` |
| Anything else | `entities(\|components\| ...)` for each entity, `save(\|save\| ...)` for the whole save |

Names are the names in the save: a component's reflected name (its type name
without module paths, or the name C++ gave it) and its serde field names.
Each change skips entities that don't have the component, so one step suits
every save of its version. Changes of one step run in the order you added
them, so a field of a renamed component goes by its new name.

Prefab and level files are the game's own assets, not players' saves: they
aren't migrated. Save them again after a change.

### Testing old saves

Keep a save from each released version in your tests, for example in
`tests/old-saves/`, and check that they still load:

```rust
# use ponko::prelude::*;
# fn setup(_: &mut Ctx) {}
# let dir = std::env::temp_dir().join(format!("ponko-book-old-saves-{}", std::process::id()));
# std::fs::create_dir_all(&dir).unwrap();
# std::fs::write(dir.join("v1.json"), r#"{"format":"ponko-world","version":1,"entities":[]}"#).unwrap();
# let old_saves = dir.clone();
Game::new("Crabs", 800, 600).run_headless_with(0, move |ctx| {
    setup(ctx); // the game's reflection and SaveMigrations
    let loaded = ctx.check_old_saves(&old_saves).expect("old saves load");
    assert!(loaded > 0);
});
# let _ = std::fs::remove_dir_all(dir);
```

`ctx.check_old_saves(folder)` loads every `.json` save in the folder the way
`load_world` does, then saves the world and loads that again. The error lists
every file that failed and why. The folder is read from the file system
(`cargo test` runs in the package's folder), not from the assets or the
player's storage. The engine's own test keeps saves of three versions of a
small game in `tests/fixtures/game-saves`. Don't edit an old save to make
the test pass: add a step instead.

### Migrations in C and C++

| C | C++ |
|---|---|
| `ponko_world_set_save_version`, `ponko_world_save_version` | `world.set_save_version(v)`, `world.save_version()` |
| `ponko_save_migration_rename_component(world, from_version, from, to)`, `_remove_component` | `world.migration(from_version).rename_component(from, to)`, `.remove_component(name)` |
| `ponko_save_migration_rename_field`, `_add_field` (value as JSON text), `_remove_field` | `.rename_field`, `.add_field`, `.remove_field` |
| `ponko_save_migration_split_component(world, v, from, parts_json)` (`[["Regen", ["hp_regen"]], ...]`), `_merge_components(world, v, names, count, into)` | `.split_component(from, parts_json)`, `.merge_components({...}, into)` |
| `ponko_save_migration_rename_resource`, `_remove_resource` | `.rename_resource`, `.remove_resource` |
| `ponko_save_migration_convert_field`, `_convert_component`, `_convert_resource`, `_change_entities`, `_change_save` | `.convert_field(component, field, fn)` and the rest, with a `std::function<std::string(const std::string&)>` |
| `ponko_world_migrate_save` | `world.migrate_save(json)` |
| `ponko_ctx_check_old_saves(ctx, folder, &count)` | `ctx.check_old_saves(folder)` |

A C conversion is a `PonkoJsonConvertFn`. It gets the saved value's JSON
text and returns `PONKO_OK`, with `*out_json` pointing to the new value's
JSON, which must stay valid until its next call. Any other status fails the
load, and `*out_json` may then point to the reason. The world keeps the
`user` pointer and calls `free(user)` once when it is dropped, or at once if
the call fails. A C++ conversion that throws fails the load with the
exception's message. A save from a newer game fails with the error kind
`PONKO_ERROR_UNSUPPORTED`.

## In the browser

Browsers only offer their storage asynchronously, so a web build reads every
stored file into memory while the page fetches its assets, before setup runs.
After that the calls work as on the desktop:

- reads, `exists` and `list` answer from memory;
- a write or delete changes memory at once, and the browser stores it in one
  IndexedDB transaction: the file and its backup together, and a save slot
  with all its files, so a tab closed halfway keeps the old version or the new
  one;
- a change the browser rejects (the site's storage is full) is taken back in
  memory too, so `read` gives what is really stored, and
  [`take_write_errors()`](#when-a-save-fails-later) reports it;
- `ctx.storage.is_saving()` is `true` until the browser confirmed every
  change. Closing the tab sooner may lose the last write (never half of it).
  On the desktop it is always `false`: `write` returns once the file is on the
  disk.

The same game code works on both; nothing needs to wait. Two
differences remain. Some private windows refuse a site its storage:
`ctx.storage.is_persistent()` is then `false` and files last until the page
closes. And browsers may clear a site's storage when the disk runs low, so
keep a player's work small and expect a first run now and then. The [web
smoke test](web.md#testing-in-a-browser) runs the reference game in a headless
browser, leaves its settings screen (which saves), reloads the page and checks
that the settings come back from the browser's storage.

## C and C++

| C | C++ (`ponko::ctx`) |
|---|---|
| `ponko_game_app_id`, `ponko_game_data_dir` | `game::app_id`, `game::data_dir` |
| `ponko_ctx_storage_write(ctx, name, bytes, len)` | `storage_write(name, bytes, size)`, `storage_write(name, text)` |
| `ponko_ctx_storage_read(ctx, name, buffer, capacity, &len)` | `storage_read(name)` (bytes), `storage_read_text(name)`: nothing if missing |
| `ponko_ctx_storage_read_backup` | `storage_read_backup(name)` |
| `ponko_ctx_storage_exists`, `ponko_ctx_storage_delete` | `storage_exists(name)`, `storage_delete(name)` |
| `ponko_ctx_storage_list` (names, one per line) | `storage_list()` |
| `ponko_ctx_storage_dir` (empty on the web) | `storage_dir()` |
| `ponko_ctx_save_world`, `ponko_ctx_save_world_now`, `ponko_ctx_load_world` | `save_world(slot)`, `save_world_now(slot)`, `load_world(slot)` |
| `ponko_ctx_storage_world_slots` (slots, one per line), `ponko_ctx_delete_world` | `storage_world_slots()`, `delete_world(slot)` |
| `ponko_ctx_save_slot`, `ponko_ctx_set_save_note` | `save_slot(slot, text, picture)`, `set_save_note(text, picture)` |
| `ponko_ctx_save_slots` with `ponko_save_slots_count`, `_get`, `_picture` and `_free`; `ponko_ctx_latest_save_slot` | `save_slots()`, `latest_save_slot()` |
| `ponko_ctx_storage_is_persistent`, `ponko_ctx_storage_is_saving` | `storage_is_persistent()`, `storage_is_saving()` |
| `ponko_ctx_storage_take_write_errors` (one `<file>: <reason>` per line) | `storage_take_write_errors()` |
| `ponko_resource_json`, `ponko_resource_set_json` with `ponko_ctx_storage_write` and `_read` | `storage_write_json<T>(name)`, `storage_load<T>(name)`, `storage_read_json<T>(name)`; `world_view::resource_json<T>()`, `set_resource_json<T>(text)` |

`Storage::write_json` and `read_json` are generic over serde types, so they
are Rust's (see [Still Rust-only](c-cpp.md#still-rust-only)). C and C++ save a
**resource** as JSON instead: describe its fields once with
`reflect_resource` (C `ponko_resource_reflect`), then
`storage_write_json<T>(name)` writes the world's `T` and
`storage_load<T>(name)` reads the file back into it at the start of the game. It
says whether the file was `missing` (a first run), `loaded`, or damaged and
`recovered` from: then the resource stays as it was and the file is kept as
`<name>.bad`. The file's fields merge into the resource, so a file saved before
a field existed loads with that field's current value. A second argument can
refuse values the game can't have written. (`storage_read_json<T>` throws for a
damaged file instead.) C composes the same from `ponko_resource_json` (the
resource as JSON text) and `ponko_resource_set_json` with the byte calls.

```cpp
{{#include ../../examples/cpp/guide.cpp:storage_json}}
```

The C reads take a buffer and always set the length: call with a null buffer
to learn the size, then again with one that big. A missing file is
`PONKO_NOT_FOUND`; storage without an app id fails with the error kind
`PONKO_ERROR_UNSUPPORTED` (`ponko_last_error_kind`).
