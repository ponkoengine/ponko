# Tools and agents: the control endpoint

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/control.rs`,
> `tests/console.rs`.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the
> list of checks). Graphics: not involved. Missing: a reference game that uses
> it.

A running game, windowed, headless or in a browser tab, can open a **control endpoint** that
tools use to look inside it and drive it: AI agents (through
[`ponko-mcp`](agents.md)), the inspector, test scripts. Several instances can run
at once; each gets its own endpoint. The [editor](new-editor.md#scripts-and-agents)
has one too, to change levels as they are saved.

## Turning it on

It's off by default, so shipped games never open a port. The game can turn
it on in code (C and C++ games too: `game.control_endpoint(true)`):

<div class="lang-pair">
<div>

```rust
Game::new("Colony", 1280, 720).control_endpoint(true)
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:control_on}}
```

</div>
</div>

Or, without code changes, the `PONKO_CONTROL=1` environment variable turns
it on in a debug build, or in a release build made with the engine's
`control-env` feature:

```sh
PONKO_CONTROL=1 cargo run --example boids
PONKO_CONTROL=1 PONKO_START_PAUSED=1 HEADLESS=1 cargo run --release --features control-env --example boids
```

A release build without `control-env` ignores the variable (and says so on
stderr), so a player can't open a port into a shipped game that didn't ask
for one. [`ponko-mcp`'s `launch`](agents.md) adds the feature to the
release builds it makes. Don't ship a game with it: Cargo turns a feature
on for the whole build when any crate in it asks for it, so check
`cargo tree -e features -i ponko` if you're unsure.
`PONKO_START_PAUSED=1` starts the simulation paused, so a tool can set
things up and step it tick by tick.

Builds that listen to `PONKO_CONTROL` also do what the editor's Play asks of
the game it starts. Your own tools can use the same variables:

| Variable | What it does |
|---|---|
| `PONKO_LEVEL=levels/cave.json` | The game's first `load_scene` loads this level instead |
| `PONKO_EDITS=<folder>` | This folder is searched before `assets/`: levels that aren't saved yet |
| `PONKO_PLAY_KEYS=1` | F8 ends the game, F7 pauses it, F10 goes one tick on; with Shift the keys are the game's. Alt and a click picks what is there, for `live.look`, and pauses |
| `PONKO_END_WITH_STDIN=1` | The game ends when its standard input does: give it a pipe, and it doesn't outlive the tool that started it, even one that was killed |
| `PONKO_WINDOW_PLACE=2/3` | The second of three windows side by side |
| `PONKO_SHOWN_BY=<address>/<token>` | The game has no window, and is [shown by the tool](viewports.md#a-game-that-runs-on-its-own) that listens there |

## Controlling a browser tab

Build the game with Ponko's `web-control` feature and serve it over HTTP
on loopback. The feature is off by default, and even a build with the
feature only connects when the page URL contains a bridge address. To try
it with the engine's 2D example, run these in separate terminals:

```sh
web/build.sh --features web-control web_smoke
python3 -m http.server --bind 127.0.0.1 -d target/web/web_smoke 8000
```

```sh
ponko-mcp --web-bridge
```

Append the entire `#ponko-control=ws://127.0.0.1:…/…` fragment printed by
the bridge to `http://127.0.0.1:8000/` and open the result in a browser tab.
The fragment contains a session credential, so keep it local. A bridge
accepts one tab at a time. Run another bridge for another tab. Closing
the tab removes its instance, and reloading reconnects it to the same
bridge while the bridge is running.
The tab answers between frames, so keep it visible: a browser stops
drawing a hidden tab, and its calls then fail after the bridge's
30-second timeout.

Use the regular [stdio MCP server](agents.md) with the same
`PONKO_INSTANCES_DIR` as the bridge (or leave it unset for both). Select
the **Browser game** in `list_instances` by its instance ID. Use
`instance_capabilities` to see which methods the tab supports, and
`world_summary`, `list_entities` or `list_resources` to inspect its
state. Call `pause` followed by `run_ticks` to advance by an exact number
of ticks, then use `screenshot` to get a PNG of the next drawn canvas
frame. The bridge saves the PNG in a temporary file on the host and
supports `max_size`. Omit `path` for browser captures.

The bridge translates the same control JSON objects between WebSocket
frames and the local TCP endpoint. It accepts WebSocket connections from
loopback pages with the bridge credential, and the TCP endpoint still
checks the registry token. Browser tabs support inspection, pause,
resume, stepping and screenshots. File editing, input injection and hot
reload are unavailable through this transport.

## Finding instances

Each instance writes a small JSON file to `~/.ponko/instances/`
(`%LOCALAPPDATA%\ponko\instances` on Windows, or `$PONKO_INSTANCES_DIR`)
and removes it on exit:

```json
{
  "kind": "game",
  "name": "Ponko: boids",
  "pid": 41213,
  "port": 50113,
  "token": "9f1c…",
  "headless": false,
  "cwd": "/home/me/my_game",
  "exe": "/home/me/my_game/target/release/my_game",
  "started": 1793642400,
  "engine_version": "0.2.0"
}
```

`kind` is `editor` for a [Ponko editor](new-editor.md#scripts-and-agents). A file
whose `pid` is no longer running is stale (the game crashed); tools skip it.

## Security

- The endpoint listens on `127.0.0.1` only.
- Every request must carry the instance's `token`, 128 bits from the
  operating system's secure random source. The registry file is readable
  only by your user (mode `0600` on Unix).
- A request line may be at most 4 MiB, and at most 32 connections are
  served at once; past either limit the client gets an error and is
  disconnected. A new connection's first request must carry the right
  token, within 10 seconds; otherwise it gets one error reply and is
  closed. After that it may stay idle.
- A release build honors `PONKO_CONTROL` only with the `control-env`
  feature (see [Turning it on](#turning-it-on)).
- On a server reachable from the internet, keep it closed; what that means
  in containers and with host networking is in
  [Dedicated servers](servers.md#the-control-endpoint-on-a-public-host).

### File paths

Methods that read or write files take paths relative to a folder of the
game, and only of their own file type. Absolute paths, `..`, `.`, `\`,
`:`, names starting with `.` and Windows device names (`CON`, `NUL`,
`COM1`, `CONIN$`, ... with any extension) are refused, and so is a path
that a link inside the folder leads out of it. An `assets/` folder that is
itself a link (to assets shared between games, say) is trusted:

- `world.save` and `world.load`: a `.json` file below the game's working
  folder (the `cwd` in its registry file). `world.save` makes missing
  folders and refuses an existing file unless `overwrite` is `true`; even
  then it replaces only a plain file (not a link, a pipe or a device;
  on unix also not one with other names, hard links) and not one a
  `screenshot` or `perf.trace` will still write. On unix such a file is
  recognized by its device and inode; on Windows only by its full path,
  so another name for it (a hard link) isn't caught there.
- `scene.*`, `prefab.*` and `editor.save`: a `.json` file below
  `assets/`. `scene.save`, `prefab.save` and `editor.save` refuse a file a
  `screenshot` or `perf.trace` will still write, too. `editor.place` takes a
  prefab `.json` or a glTF mesh (`.glb`, `.gltf`) below `assets/`.
- `screenshot` (`.png`) and `perf.trace` (`.json`): a new file below the
  working folder (missing folders are made), created empty when the
  request arrives and written through that handle, so they never replace a
  file. If it can't be written, a newer `perf.trace` replaces the trace,
  or the game shuts down first, the file is removed. Leave `path` out for a
  new temp file with a random name. A headless game refuses `perf.trace`
  (it draws no frames to trace) before it makes any file or folder.

## Protocol

TCP, one JSON object per line in each direction.

```json
{"id": 1, "token": "9f1c…", "method": "entities.list", "params": {"with": ["Transform2D"], "limit": 2}}
{"id": 1, "result": {"total": 20000, "offset": 0, "entities": [{"entity": 4294967296, "components": {"Transform2D": {"position": [10.5, 3.0], "rotation": 0.0, "scale": [0.5, 0.5]}}, "other_components": ["Sprite", "Vel"]}, …]}}
```

Errors come back as `{"id": 1, "error": "entity 999 does not exist"}`.

Keep the connection open and send the next request on it: a request is
then one round trip, well under a millisecond on the same machine, instead
of a new connection and its token check. Replies come in the order of the
requests and carry their `id`. `ponko-mcp` keeps one connection per game
and opens a new one when the game closed it or restarted (a restarted
game registers with a new port and token).

Requests are applied by the game loop between frames (between ticks when
headless), so they never race the simulation or each other. A paused
headless game waits for requests and runs only the ticks you step.

A game that is busy in one long tick or frame (a level that loads, a world that
is made) answers after it. After 30 seconds, or after the `wait_secs` beside
`method`, the reply is an error instead, and the request is **not** carried out
later: it is safe to send it again. With `"even_late": true` it is carried out
when the game gets to it. `logs.get` is answered at once, also then.

| Method | Params | Returns |
|---|---|---|
| `methods` | | every method with a description |
| `capabilities` | | what this instance can do ([details](#capabilities)) |
| `info` | | pid, headless, tick, `ran` (how many ticks ran in all; unlike the tick it never goes down when the game [goes back in time](rewind.md)), sim time, paused, speed, fps, entity count, render stats (sprites, draw calls, CPU and GPU ms) |
| `world.summary` | | entity count, reflected components and resources, archetypes and sizes |
| `entities.list` | `with?`, `where?`, `limit?`, `offset?` | entities with reflected components as JSON, names of the others, in [pages](#long-lists); `left_out` ([below](#questions-about-many-entities)) |
| `entities.stats` | `fields?`, `with?`, `where?` | `{entities, fields: {path: {count, min, max, mean} or {count, values}}}` (see below) |
| `entity.get` | `entity` | `{component: value}` |
| `entity.why_not_visible` | `entity` | `visible`, the `reasons` it isn't on the screen (`why`, `text`, `entity`), and where it is (`on_screen`), with a `note` of what may cover it |
| `entity.spawn` | `components` | `{entity}` |
| `entity.despawn` | `entity` | `true` if it existed |
| `component.set` | `entity`, `component`, `value` | the new value (object fields merge) |
| `level.set_tiles` | `entity` (the level's), `layer` (its number), `cells`: `[x, y, tileset, tile, flip]` or `[x, y]` for none | how many cells were given |
| `component.remove` | `entity`, `component` | `true` if it had it |
| `resources.list` | | `{resource: value}` for every reflected resource (`null` if it's not in the world) |
| `resource.get` | `resource` | its value |
| `resource.set` | `resource`, `value` | the new value (object fields merge; inserted if missing) |
| `world.save` | `path`, `overwrite?` (false) | writes a [save](determinism.md#saving-and-loading-the-world) (see [file paths](#file-paths)); entity and resource counts, bytes, tick |
| `world.load` | `path` | replaces every entity from a save (same ids; checked first) |
| `scene.save` / `scene.load` | `path` | a [scene](scenes.md) in `assets/` (loading also loads sprite images) |
| `prefab.spawn` | `path`, `at` | spawns a [prefab](scenes.md) at `[x, y]`; returns `entity` (the root) and `parts` (its [children](scenes.md#prefabs-with-children)) |
| `prefab.save` | `entity`, `path` | saves an entity, with its parts and attachments, as a prefab in `assets/` |
| `prefab.despawn` | `entity` | despawns a prefab's root and its parts; how many entities went |
| `editor.*` | see [below](#editing-from-an-agent) | editing the running world: picking, moving, parenting, placing assets, undo and redo, saving |
| `live.look` | `rows?` `{first, count, open, search}`, `entity?`, `watch?`, `pick?`, `pick_at?` | what a tool shows of a running game, in one cheap answer ([below](#looking-into-a-running-game)) |
| `sim.pause` | | `tick`, and `dropped_ticks`: those that `sim.step` queued and that did not run yet are dropped |
| `sim.resume` | | |
| `sim.step` | `ticks?` (1) | ticks queued. It answers at once; `ran` in `info` says how many are done. A window runs a long request in parts and goes on drawing and answering |
| `sim.cancel_steps` | `until?` (the `ran` they would have led to) | takes back queued ticks: `dropped_ticks`, `tick`, `ran` |
| `sim.speed` | `speed` | |
| `sim.rewind` | `ticks?` or `tick?`, `keep_seconds?`, `memory_mb?` | [goes back in time](rewind.md): `ticks` ticks, or to the state before `tick`; paused, a later tick goes forward again. `keep_seconds` has the game keep that much from now on (0: nothing). Returns `tick` (where the game stands then), `oldest`, `newest`, `problem` (why nothing is kept) and `left_out` (resources that don't go back) |
| `texts.language` | `language?` | The language the game shows, and those it has. With `language` it shows that one from the next frame on: a code, `en-XA` for the original in longer words or `ar-XB` for it from right to left. |
| `ui.values` | | The [UI files](ui-files.md) on the screen with the values the game gave them: `[{file, values}]`. A list is an array of its rows, 500 at most. |
| `ui.file` | `path`, `text?` | Has a text stand for a UI file or a [theme file](ui-themes.md), for everything on the screen made from it, until a call without `text` lets the file count again. The editor's drags are seen in the running game with it. |
| `input.scenario.load` | `scenario`, `bind_connection?`, `keep_input_when_done?`, `max_ticks?`, `queue_ticks?` | starts a tick-indexed [input scenario](actions.md#input-scenarios) on the next tick, replacing a running one; refused unless the game allows input injection (`Game::input_injection(true)` or `PONKO_INPUT_INJECTION=1`). The keys it holds are released when it ends unless `keep_input_when_done`. With `bind_connection`, it is cancelled when this connection closes. `max_ticks` and an empty scenario are refused before anything running is touched; `queue_ticks` (paused games) queues the scenario's own ticks as steps. Returns `{report, bound_to_connection}` |
| `input.scenario.status` | | the latest scenario's report (`status`, `ticks_run`, `checks_passed`, `released`, `still_held`, and for a failed check its `step`, `tick`, `expected` and `actual`), or `null` |
| `input.scenario.cancel` | `reason?` | ends the running scenario, or releases what a finished one kept held, and releases the input; returns `{cancelled, report}`. A failed check or a cancel takes back only the steps the scenario queued itself (`queue_ticks`), not ticks queued with `sim.step` |
| `systems.timings` | | each system's last and average ms |
| `ecs.diagnostics` | `with?`, `limit?` (100) | archetypes, component storage, every system's declared access, the schedule's stages and dependencies, and the query index's counters (see [ECS diagnostics](agents.md#ecs-diagnostics)); with `with`, also `matching` |
| `events.list` | | reflected [event](events.md) types and how many are kept now |
| `events.subscribe` | `types?` (all), `capacity?` (1000) | starts collecting new events between frames; the newest `capacity` are kept. Replies with the `types` collected (all the game's when none were named), `all`, and, for a name the game has no event type of, `unknown` with a `hint` that lists the types it has |
| `events.take` | | `{events: [{tick, type, data}], dropped}` since the last take |
| `events.unsubscribe` | | `true` if there was a subscription |
| `messages.list` | `max?` (50) | `{messages}`: what the engine and [`ponko::warn!`](screen-messages.md) warned about: level, asset, text, how often, and the file and line it names |
| `logs.get` | `lines?` (100), `since?` | `{lines, next, missed}`: the game's recent stdout and stderr (see below) |
| `perf.get` | `meshes?` (0), `profiling?`, `history?` (0) | where frame time goes, over the last few seconds: fps; avg, p50, p95, p99 and max ms; CPU in systems, render and display wait; GPU ms in total and per pass; draw calls and 3D models and triangles (camera and shadows); the slowest systems; with `meshes`, the meshes drawing the most triangles; `render_inspector`, the last frame's rendering cost in a versioned schema, with the GPU memory estimate, the adapter and, with `history`, the last N drawn frames (at most 120) (see [Profiling a frame](performance.md#the-render-pass-inspector)) |
| `quality.set` | `level` | switches the 3D [graphics quality](3d-quality.md#graphics-quality) preset (`low`, `medium`, `high`, `ultra` or `recommended`), fitted to the GPU; returns `{requested, fitted_to_gpu, previous, quality}` (`fitted_to_gpu` is always `false` for `recommended`; a fitted preset's `quality.level` can read `custom`). Pins render scale and shadow resolution against automatic quality tuning until the game restarts. Needs the `3d` feature (`capabilities` says so otherwise); headless games accept it but draw nothing, and `recommended` is refused until a GPU is open (headless, or before the first frame). See [measuring what a quality level costs](performance.md#measuring-what-a-quality-level-costs) |
| `perf.trace` | `path?` (a new file; a temp file if left out), `frames?` (120) | records the next frames as a Chrome/Perfetto trace; returns the path, written once the frames are done. Refused by a headless game |
| `perf.slow_frames` | | the last 32 frames that took far longer than the ones before them, each with its cause in words and numbers (debug builds that draw, with a window or without one, or `Game::report_slow_frames(true)`) |
| `perf.hud` | `on` | shows or hides the performance overlay |
| `debug.draw` | `on`?, `views`?, `clear`? | turns [debug drawing](debug-draw.md) and the engine's debug views (`colliders`, `navmesh`, `bounds`, `lights`, `hierarchy`) on or off; answers what is on and how many lines and labels are drawn |
| `shaders.status` | | each custom shader's last compile or hot reload result (`compiled`, `reloaded`, `failed`, `reload_failed`), reload count, frame, and errors with line and column in the game's own WGSL, cause and GPU variant |
| `camera.get` | | position, zoom, center, visible rect |
| `camera.set` | `position`?, `zoom`?, `look_at`? | move the camera; returns `camera.get` |
| `screenshot` | `path`?, `max_size`? | save the next frame as a PNG (a game with a window, or one that [draws without one](headless.md#pictures-without-a-window)); returns `path`, `width`, `height` |
| `game.quit` | | |

Component values use [reflection](reflection.md): a component that derives
serde's traits is readable and writable, and so is a resource that derives
`Resource` and serde's traits.
Entity ids are the numbers from `Entity::to_bits`.

## Looking into a running game

`live.look` is what the editor's [Running page](new-editor.md#looking-into-the-running-game)
asks ten times a second. It writes out only what is asked for, so it stays
cheap with thousands of entities:

- Always: `tick`, `paused`, `speed`, `fps` (`null` without a window), `level`
  (the scene file loaded last) and `loads` (how many were), and `network`:
  `"lockstep"`, `"client"` or `null`.
- `rows`: `count` (at most 500) lines of the hierarchy from line `first` on, and
  `total`. First come the entities of the level, then `{made: n}` and what the
  game made, where several of one name are one line, `{group, count}`. What is
  below an entity or in a group is listed if its id or name is in `open`. With
  `search`, it is a plain list of the entities whose names have those words.
- `entity`: whether it is `alive`, its `name`, its `components`, those `closed`
  to reflection, whether it is `replicated`, and `from`: the `level`, or the
  `prefab` with the `part` of it and its `root`. `corners` are where it is in the
  window: the four of its sprite, or the eight of the box around its model.
- `watch`: a list of `[entity, component, path]`, like
  `[4, "Transform2D", "position.0"]`. `watched` has those numbers in the same
  order, `null` for what isn't there.
- `pick: true` lets the next click in the game's window pick an entity instead of
  reaching the game; `pick_at: [x, y]` picks at once. Both pause the game. `picks`
  counts them, and `picked` is the last one or `null`.

Which entities are from the level is known only in builds that listen to
`PONKO_CONTROL`; in others they count as made by the game.

## Editing from an agent

The `editor.*` methods change the running world as an editor does, with an
undo history: an agent can build a level, and a person can take back its last
step with **Undo** in the [inspector](inspector.md). Each change is one undo
step and returns `can_undo`, `can_redo` and `dirty` (whether the world differs
from the scene or prefab file it came from: undoing back to what was saved
makes it `false` again).
`editor.pick`, `editor.material` and `editor.camera` need the `3d` feature
(`capabilities` says so otherwise); the rest work in 2D games too, where
`editor.transform` and `editor.drag` take [x, y] and the handles `x`, `y`
and `center`, and `rotate` is one angle in degrees.

| Method | Params | Does |
|---|---|---|
| `editor.pick` | `at` [x, y] | the entity under a window point (the nearest mesh bounds the mouse ray enters; `null` if none), its distance and hit point, and where the ray meets the ground |
| `editor.transform` | `entities`, `translate?` [x, y, z], `rotate?` [x, y, z] (degrees), `scale?` (a factor or [x, y, z]), `space?` (`world` or `local`), `snap?` (`true` or `{step, angle, scale}`) | moves, turns (about the entities' middle) and scales; attached entities keep their parent, and what hangs off them follows |
| `editor.drag` | `entities`, `mode` (`translate`, `rotate`, `scale`), `handle` (`x`, `y`, `z`, `xy`, `xz`, `yz`, `center`), `from`, `to` (window points), `space?`, `snap?` | drags the handle of a gizmo in the middle of the entities, as a mouse would |
| `editor.parent` | `entity`, `parent` (an id or `null`) | makes it follow the parent (`Attached3D` in 3D, `Attached` in 2D) without moving it, or follow nothing; refuses loops |
| `editor.hierarchy` | `entity?`, `depth?`, `limit?`, `offset?` | entities as a tree, all or one and what hangs off it, `depth` levels down, in [pages](#long-lists): parent, link (`attached`, `attached3d`, `joint`, `skin`, `prefab_part`), depth, how many hang off it, prefab root or not, component names |
| `editor.assets` | | glTF meshes, prefabs and scenes in `assets/`, and the materials of the mesh files loaded so far |
| `editor.place` | `path`, `at?` [x, y, z] (or [x, y] for a 2D prefab), `screen?` [x, y], `snap?` | spawns a mesh as a model, or a prefab, at a point or where a window point's ray meets the ground (default: the middle of the view); returns the entity and its prefab parts |
| `editor.material` | `entity`, `mesh`, `material` (a name or a number) | paints a model with a material of a loaded mesh file |
| `editor.delete` | `entities` | despawns them with everything that hangs off them |
| `editor.duplicate` | `entities`, `offset?` | copies them with everything that hangs off them; returns the copies |
| `editor.undo` / `editor.redo` | | steps back or forward through the history; a new change drops what was undone |
| `editor.save` | `path?`, `as?` (`scene` or `prefab`) | saves the world as a scene (or its one root as a prefab), by default to the document's file; the document becomes that file |
| `editor.document` | `new?` (true), `open?` (a scene or prefab path), `reload?` (true): at most one | starts an empty scene, opens a file or reads the document's file again, dropping unsaved changes; with none, just answers. Returns the document: `path`, `kind`, `dirty`, `changed_on_disk` (something else wrote the file since it was opened or saved), `entities`, `can_undo`, `can_redo` |
| `editor.camera` | `position?`, `look_at?`, `fov?`, `turn?` [dx, dy], `fly?` [right, up, forward], `focus?` (an entity) | moves the 3D camera as the editor's fly camera does; returns where it is |

Loading a scene or a save (by any means) forgets the history: its entity
ids no longer mean what they did. The loaded scene becomes the document.

These methods change a game that runs. To work on a project's levels, ask the
editor instead: it has the same ones
[with a few differences](new-editor.md#what-can-be-asked-for), more besides,
and can make many changes as one step.

## Methods a game adds

A game or one of its plugins adds methods of its own with
`Game::control_method("weather.set_rain", about, f)`: `f` gets the `Ctx`
and the request's params and returns the answer. `methods` and
`capabilities` list them after the engine's, marked `"added": true`, and
`capabilities` names the game's plugins. ponko-mcp's `call_game_method`
tool calls them. Names are `namespace.method`, and the engine's
namespaces are taken ([Plugins for other crates](plugins.md#control-methods)).

## An endpoint for a tool

A program that is no game, such as a map maker of your own, can have the same
endpoint: the same protocol, token and registry file, with methods that are
all its own. It answers when it has time for it:

```rust,no_run
use ponko::endpoint::{About, Endpoint};
use serde_json::json;

# fn main() -> std::io::Result<()> {
let about = About { name: "Map maker".into(), kind: "tool".into(), ..About::default() };
let endpoint = Endpoint::open(&about, "the map maker", || { /* wake the window */ })?;
// Once a frame:
while let Some(asked) = endpoint.next() {
    let answer = match asked.method() {
        "info" => Ok(json!({ "maps": 3 })),
        other => Err(format!("unknown method `{other}`")),
    };
    asked.answer(answer);
}
# Ok(())
# }
```

## Developer console

Register the game's commands with `Game::console_command` and typed variables
with `Game::console_variable`. Commands receive the running `Ctx` and a slice
of checked arguments. They return output text or an engine error. Each entry
has a help line and a unique name. Names use lowercase ASCII letters, digits,
underscores and dot-separated segments, such as `paths.show`. The name
`help` and `why` are reserved: `why Crab` or `why 1234` says [why an entity can't be seen](troubleshooting.md#i-spawned-it-and-i-cant-see-it). See the [developer console recipe](cookbook/menus.md#add-a-developer-console)
and the example `console` (`cargo run --example console`).

Press **F8** (**Fn+F8** on many laptops) to open or close the console, or pick
another physical key with `Game::console_key`. Backquote belongs to the
[inspector](inspector.md), which is on in debug builds: a console given that
key can't open then, and the game prints a warning. Type `help` for the list or `help name` for one entry.
Use Enter to submit, Tab to complete a name, Up and Down to recall past commands,
and the mouse wheel or Page Up and Page Down to scroll the output. Escape
closes the console. The console uses a modal retained screen. Systems that
read gameplay input can check `ctx.ui.wants_keyboard()` and
`ctx.ui.wants_pointer()` before acting on it.

Arguments are positional. Separate them with whitespace, enclose text in
single or double quotes to include spaces, and use a backslash to escape the
next character. For example, `give "red gem" 2` passes a text value and an
integer. Integers are signed 64-bit values, floats are finite 64-bit numbers,
and booleans accept `true` and `false`. Enter a variable's name to read it or
follow it with a value to assign it. Systems can read the typed value with
`ctx.console.value(name)`, including its default when the console is disabled.
Values live for the current game run.

The console starts closed. Registering an entry enables it in debug builds.
Release builds require `Game::developer_console(true)`. Use
`Game::developer_console(false)` to disable it in any build.

### Headless runs and tools

Call `Console::run(ctx, "help")` or pass a command line during a headless run.
When the [control endpoint](#turning-it-on) is open, the same registry is
available over native and browser control.

| Method | Params | Result |
|---|---|---|
| `debug.console.help` | none | `{ "help": "..." }` with the signatures and help lines |
| `debug.console.run` | `line` (string) | `{ "output": "..." }`, or a control error |

In MCP, call `console_help` for signatures and `run_console` with a `line`.
A read-only MCP server offers help and refuses execution. Console commands
can mutate the game between frames or ticks, so register them for trusted
developer builds. Enabling the console leaves control transport opt-in.

### C and C++

The C builder uses `ponko_game_developer_console`, `ponko_game_console_key`,
`ponko_game_console_command` and `ponko_game_console_variable`. A command's
callback receives a slice of `PonkoConsoleValue` with a type tag on each value.
The context, argument array, any text bytes and the reply slot are borrowed
for that call. Reply with `ponko_console_reply_text`, which copies the bytes.
Read a variable with `ponko_ctx_console_value`, which lends a copy to a
callback. The C++ builder exposes the same operations and its
`ponko::console_value` is a variant of text, integer, float and bool.

Direct execution through `Console::run` is Rust-only.
Executing a command through a borrowed native context would call back into
native code while the outer context remains borrowed, which the C context
API does not support. The overlay and the control endpoint both dispatch
native commands through the engine.

## Capabilities

`capabilities` answers, without changing anything, what this running build
supports, so a tool can check before sending a request that would fail:

- `mode`: `headless` or `windowed`; `engine_version`; `features`: every
  Cargo feature and whether this build has it.
- `subsystems`: `renderer`, `inspector`, `gamepad`, `physics`, `physics3d`,
  `audio`, `networking`, `profiling`, `control`. Each says whether it's
  compiled in and active, with a `reason` when it isn't. What isn't known
  is `null` with a reason (the GPU adapter before a GPU opens; physics
  before the game loop starts), never a guess.
- `methods`: every method with `available` and, when it would be refused
  here (`screenshot` in a headless game), the same `reason` the refusal
  gives; `limited` notes calls that are accepted but do less.
- `project`: what the [project file](project.md) says, what is wrong in it and
  what code set to something else; `null` for a game without one.
- `reflection`: reflected components, resources and events, each with a
  `schema`: its fields with their types, help, ranges and units, as
  [JSON Schema](reflection.md#what-tools-know-of-a-field):

```json
{ "name": "Health", "schema": { "status": "described", "json_schema": {
  "type": "object", "description": "What it can take.",
  "properties": { "current": { "type": "number", "x-ponko-range": [0.0, 100.0] }, "max": { "type": "number" } },
  "required": ["current", "max"] } } }
```

A type that reads any JSON and sees what fits is `"status": "opaque"`; say its
shape with `world.describe_component("Name", ValueSchema::..)`. The game itself
can read the same answer with `ctx.capabilities_json()`.

All of it is long, so the MCP tool `instance_capabilities` answers in short:
the features that are on, the subsystems, the tools that don't work with that
game and server and why (a read-only server refuses the tools that change
games), the methods the game added, and the names of what is reflected. Its
`about` gives the details of one name (`Health`, `screenshot`, `renderer`), a
whole part (`components`, `methods`, ...) or `everything`. Against an engine from before this
method it reports `"supported": false` instead of guessing.

Components of C and C++ get theirs from the fields they list, with the help and
ranges given there. `ponko_ctx_capabilities_json` / `ctx.capabilities_json()`
return the answer.

## Long lists

`entities.list` and `editor.hierarchy` answer in pages. `total` is how many
there are, and `next_offset`, while there are more, the `offset` of the next
page. Say how many you want with `limit` (at most 10,000; 0 only counts).
Without it a page has 100, or fewer when they are long: it ends after about
16,000 characters.

## Questions about many entities

A simulation with a million units is too big to list. `entities.stats`
answers questions about all of them at once, from reflected fields:

```json
{"method": "entities.stats", "params": {
  "fields": ["Unit.hp", "Transform2D.position", "Unit.team"],
  "where": ["Unit.hp < 5"]}}
```

gives, for the matching entities, `count`, `min`, `max` and `mean` of
numbers (per axis for vectors like positions) and counts per value for
names and enums (`"values": {"Red": 120, "Blue": 98}`). A field path is a
component name, then fields, array elements by number:
`Transform2D.position.0` is x. A bare component name (`Team`) is its whole
value. Without `fields`, the answer is just how many entities match `with`
and `where` (`{"entities": 5, "fields": {}}`).

`where` takes conditions on field paths with `==`, `!=`, `<`, `<=`, `>`,
`>=` and a JSON value (a bare word is a string: `Unit.team == Red`). It
filters `entities.list` too.

A `Model` or `Sprite` whose mesh or texture the game made in code has no
JSON, as there is no file to name. An entity with one is left out when
`fields` or `where` name that component, and both answers then say so:
`"left_out": [{"component": "Model", "entities": 12, "why": "..."}]`.

On the battle demo, stats over 1M units take
about 0.3 s (release); the game is paused for that long.

## Logs

While the endpoint is open, the engine keeps the game's last 5,000 lines of
stdout and stderr: `println!`, C and C++ `printf` and `std::cout`, panic
messages and the engine's own notes. The terminal still shows everything.
So a tool can read the output of a game you started yourself, from a
terminal or an IDE. `logs.get` is answered right away, not between frames,
so it works while a frame is stuck too.

Without `since` you get the newest `lines`. Pass the `next` of one answer as
`since` in the next request to get only what's new; `missed` counts lines
that were dropped before you read them. This works on macOS, Linux and
Windows. A Windows game built as a GUI program (no console) has no output to
keep; `logs.get` then says it isn't captured.

## Trying it by hand

```sh
PONKO_CONTROL=1 cargo run --example boids &
f=$(ls ~/.ponko/instances/*.json | head -1)
port=$(jq .port "$f"); token=$(jq -r .token "$f")
echo "{\"id\":1,\"token\":\"$token\",\"method\":\"info\"}" | nc -q1 127.0.0.1 "$port"
```
