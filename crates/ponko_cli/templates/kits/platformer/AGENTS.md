# Agent instructions

{{project-name}} is a 2D platformer made with the Ponko engine
(<https://ponko.dev/guide/>), from its platformer kit
(<https://ponko.dev/guide/kit-platformer.html>).

## Commands

- `cargo test`: the headless tests in `tests/game.rs`, which press keys and look at the world. Run them after every change.
- `cargo run` opens the window; `HEADLESS=1 cargo run` runs 600 ticks without one (`TICKS` sets how many).
- `ponko package` builds the download for players, `ponko package --web` the web page.
- Never open a window in tests: use `run_headless(ticks)`.

## Layout

| File | What is in it |
|---|---|
| `src/lib.rs` | The screens, what a run remembers (`Run`), the list of plugins, the buttons on a phone |
| `assets/input.json` | The keys and gamepad buttons of every action, such as `"jump"`; File > Controls in the editor changes them |
| `src/player.rs` | Running, jumping, wall jump, dash, getting hurt; its numbers are in `assets/player.json` and reload while the game runs |
| `src/enemies.rs` | The slug and the bat |
| `src/boss.rs` | The toad and its seeds |
| `src/things.rs` | What the player touches: coins, hearts, springs, spikes, checkpoints, doors, signs |
| `src/level.rs` | Going to a level, coming back to the last save |
| `src/saves.rs` | The saved games and the list of them |
| `src/menus.rs` | What the buttons do and what the HUD shows |
| `src/effects.rs` | Particles, squashing, blinking, sounds |
| `assets/levels`, `assets/prefabs`, `assets/ui` | Levels, prefabs, menus: JSON the editor opens |
| `assets/maps` | The tiles of the levels, in the Tiled editor's format; Ponko's editor paints them |

A system that moves the player or an enemy runs in `Phase::BeforePhysics`,
what looks at the result in `Phase::AfterPhysics`, menus in `.system(..)`
(once a frame). The world stands still in the states given to `pause_in`.

## How to add an enemy

1. In `src/enemies.rs`, copy the component `Slug` and its system `slugs`
   under new names; write how it moves.
2. Add the system in `Enemies::build` and the component in `is_enemy`. The
   player can now defeat it and be hurt by it.
3. Copy `assets/prefabs/slug.json` under a new name; put the new component in
   the place of `Slug`, and set the picture and the collider's size. A sheet's
   frames and clips are in `assets/art/import.json`.
4. Put it into a level: in the editor, or as an entity with
   `"prefab": "prefabs/<name>.json"` and a `Transform2D`.

## How to add a level

1. Copy `assets/levels/meadow.json` and `assets/maps/meadow.tmj`; name the map
   in the level's `TileMapFile`, and the level's title and music in its `Level`.
2. `LevelLook` holds the background and the camera's bounds; falling below
   them costs a heart.
3. Every level needs one `prefabs/player.json`, where the player starts, and a
   `prefabs/door.json` whose `Door.to` names the next level.
4. Let a door of another level lead to it, or name it in `FIRST_LEVEL`.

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
