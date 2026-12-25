# Agent instructions

{{project-name}} is a 2D shooter seen from above, made with the Ponko engine
(<https://ponko.dev/guide/>), from its top-down kit
(<https://ponko.dev/guide/kit-top-down.html>).

## Commands

- `cargo test`: the headless tests in `tests/game.rs`, which press keys and look at the world. Run them after every change.
- `cargo run` opens the window; `HEADLESS=1 cargo run` runs 600 ticks without one (`TICKS` sets how many).
- `ponko package` builds the download for players, `ponko package --web` the web page.
- Never open a window in tests: use `run_headless(ticks)`.

## Layout

| File | What is in it |
|---|---|
| `src/lib.rs` | The screens, what a run remembers (`Run`), the list of plugins, the sticks and buttons on a phone |
| `assets/input.json` | The keys and gamepad buttons of every action, such as `"dash"`; File > Controls in the editor changes them |
| `src/player.rs` | Walking, dashing, aiming, shooting, getting hurt; its numbers are in `assets/player.json` and reload while the game runs |
| `src/shots.rs` | What flies: the player's sparks and the enemies' spores |
| `src/enemies.rs` | The slime, the wasp and the mushroom, and what a hit does |
| `src/boss.rs` | The big slime |
| `src/waves.rs` | Who comes when, and what happens after the last wave |
| `src/things.rs` | Gems, hearts and books, what enemies drop, gates |
| `src/ways.rs` | The way round walls to the player, for every enemy (`Enemy::way`) |
| `src/map.rs` | The little map in the corner |
| `src/level.rs` | Going to a level and back to a save |
| `src/saves.rs` | The saved games and their list |
| `src/menus.rs` | What the buttons do and what the HUD shows |
| `src/effects.rs` | Particles, damage numbers, squashing, blinking, sounds |
| `assets/levels`, `assets/prefabs`, `assets/ui` | Levels, prefabs, menus: JSON the editor opens |
| `assets/maps` | The tiles of the levels, in the Tiled editor's format; Ponko's editor paints them |

A system that moves the player or an enemy runs in `Phase::BeforePhysics`,
what looks at the result in `Phase::AfterPhysics`, menus in `.system(..)`
(once a frame). The world stands still in the states given to `pause_in`.
What stands lower on the screen is drawn over what is further up; a picture's
`pivot` is where it stands.

## How to add an enemy

1. In `src/enemies.rs`, copy the component `Slime` and its system `slimes`
   under new names; write how it moves.
2. Add the system in `Enemies::build`. Whatever has an `Enemy` can be shot
   and hurts who touches it.
3. Copy `assets/prefabs/slime.json` under a new name; put the new component in
   the place of `Slime`, and set the health in `Enemy`, the picture and the
   collider's size. A sheet's frames and clips are in `assets/art/import.json`.
4. Name the prefab in a wave: the `Waves` of the entity "Level" in a level.

## How to add a level

1. Copy `assets/levels/garden.json` and `assets/maps/garden.tmj`; name the map
   in the level's `TileMapFile`, and the level's title and music in its `Level`.
2. `LevelLook` holds the background and the camera's bounds, which the little
   map shows too.
3. Every level needs one `prefabs/player.json`, where the player starts, a few
   `prefabs/spawner.json`, where enemies come from, and its `Waves`.
4. A `prefabs/gate.json` whose `Gate.to` names the next level opens after the
   last wave. A level without a gate is the last one.
5. Let a gate of another level lead to it, or name it in `FIRST_LEVEL`.

## How to add a menu entry

1. In `assets/ui/title.json` (or `paused.json`), copy a button and give it
   another `name`, `text` and `action`.
2. In `buttons` in `src/menus.rs`, add `if ctx.ui.action(screen, "<action>")`
   with what it does.
3. For another page: a file in `assets/ui`, a state in `Screen`, and a line
   `state_screen_file` in `Menus::build`.
4. A setting of the game's own goes on the options page, which is the
   engine's: `OptionsPage::default().toggle(..)` in `buttons`, see
   <https://ponko.dev/guide/options-page.html>.

## Driving the running game (MCP)

`.mcp.json` registers `ponko-mcp`, an MCP server that launches the game,
reads and changes its reflected components and resources, steps ticks,
injects input and takes screenshots. Install it once with
`cargo install ponko_mcp`; the guide has a chapter on it:
<https://ponko.dev/guide/agents.html>.

Its `search_docs` and `read_docs` look things up in the guide and the API of
the engine version this game uses. Do that before you write engine code: Ponko
is newer than what you know.
