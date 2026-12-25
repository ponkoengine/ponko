# Agent instructions

{{project-name}} is a 3D adventure in third person made with the Ponko engine
(<https://ponko.dev/guide/>), from its adventure kit
(<https://ponko.dev/guide/kit-adventure.html>).

## Commands

- `cargo test`: the headless tests in `tests/game.rs`, which press keys and look at the world. Run them after every change.
- `cargo run` opens the window; `HEADLESS=1 cargo run` runs 600 ticks without one (`TICKS` sets how many).
- `ponko package` builds the download for players, `ponko package --web` the web page.
- Never open a window in tests: use `run_headless(ticks)`.

## Layout

| File | What is in it |
|---|---|
| `src/lib.rs` | The screens, what a run remembers (`Run`) and what to do next (`Run::goal`), the list of plugins, the buttons on a phone |
| `assets/input.json` | The keys and gamepad buttons of every action, such as `"roll"`; File > Controls in the editor changes them |
| `src/player.rs` | Running, rolling, the sword, potions, getting hurt, the camera; its numbers are in `assets/player.json` and reload while the game runs |
| `src/enemies.rs` | The skeletons, where they can walk, and what a hit does |
| `src/boss.rs` | The captain |
| `src/things.rs` | Keys, potions, hearts, coins, chests and doors |
| `src/talk.rs` | Talking; what somebody says is in their `Talks` in the level |
| `src/level.rs` | Going to a level and back to a save |
| `src/saves.rs` | The saved games and their list |
| `src/menus.rs` | What the buttons do and what the HUD shows |
| `src/effects.rs` | Particles, damage numbers, fires, sounds |
| `assets/levels`, `assets/prefabs`, `assets/ui` | Levels, prefabs, menus: JSON the editor opens |
| `assets/terrain` | The ground of the village: heights and what grows where; the editor's terrain tools change it |
| `assets/models` | Models with their clips; who made them is in `assets/CREDITS.md` |

One unit is a metre, Y is up, models look along +Z. A system that moves the
player runs in `Phase::BeforePhysics`, what looks at the result in
`Phase::AfterPhysics`, menus in `.system(..)` (once a frame). The world stands
still in the states given to `pause_in`.

## How to add an enemy

1. The quick way: copy `assets/prefabs/skeleton.json` under a new name and
   change its numbers: `Enemy` (health, coins), `Skeleton` (how far it sees,
   how long it rests), `NavAgent3D` (its speed), the scale in `Transform3D`.
2. For one that fights in its own way, copy the component `Skeleton` and its
   system `skeletons` in `src/enemies.rs` under new names, and add the system
   in `Enemies::build`.
3. Whatever has an `Enemy` can be hit with the sword. Its model needs the
   clips the code plays: the names are in `src/enemies.rs`.
4. Put the prefab into a level. It finds its way by itself (`find_ways`).

## How to add a level

1. Copy `assets/levels/crypt.json` for a building, `village.json` for a place
   under the sky; set the title and the music in its `Level`.
2. `LevelLook` holds the light, the sky and the fog.
3. Every level needs one `prefabs/player.json`, where the player starts, and
   floors with a `Collider3D` (the prefabs have them).
4. Let a door lead to it: `prefabs/door.json` with `Door.to` and, if it is
   locked, `Door.keys`.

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
