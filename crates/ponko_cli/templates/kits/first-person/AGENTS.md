# Agent instructions

{{project-name}} is a 3D game in first person about sneaking, made with the Ponko engine
(<https://ponko.dev/guide/>), from its first-person kit
(<https://ponko.dev/guide/kit-first-person.html>).

## Commands

- `cargo test`: the headless tests in `tests/game.rs`, which press keys and look at the world. Run them after every change.
- `cargo run` opens the window; `HEADLESS=1 cargo run` runs 600 ticks without one (`TICKS` sets how many).
- `ponko package` builds the download for players, `ponko package --web` the web page.
- Never open a window in tests: use `run_headless(ticks)`.

## Layout

| File | What is in it |
|---|---|
| `src/lib.rs` | The screens, what a run remembers (`Run`), the list of plugins, the buttons on a phone |
| `assets/input.json` | The keys and gamepad buttons of every action, such as `"crouch"`; File > Controls in the editor changes them |
| `src/player.rs` | Walking, crouching, jumping, looking around, getting hurt; its numbers are in `assets/player.json` and reload while the game runs |
| `src/steps.rs` | Footsteps: what each ground sounds like and how far it carries |
| `src/hands.rs` | The torch and the bottle in the hands, taking and throwing |
| `src/guards.rs` | The guards: their rounds, seeing, hearing, hunting |
| `src/things.rs` | Gems, keys, doors, the way out, and the hints |
| `src/level.rs` | Going to a level and back to a save |
| `src/saves.rs` | The saved games and their list |
| `src/menus.rs` | What the buttons do and what the HUD shows |
| `src/effects.rs` | Particles, fires, marks over heads, sounds |
| `assets/levels`, `assets/prefabs`, `assets/ui` | Levels, prefabs, menus: JSON the editor opens |
| `assets/models` | Models with their clips; who made them is in `assets/CREDITS.md` |

One unit is a metre, Y is up, models look along +Z, walls and floors are 4 m
wide. A system that moves the player runs in `Phase::BeforePhysics`, what looks
at the result in `Phase::AfterPhysics`, menus in `.system(..)` (once a frame).
The world stands still in the states given to `pause_in`. Whatever makes a
noise calls `guards::hear` with how far it carries.

## How to add an enemy

1. The quick way: copy `assets/prefabs/guard.json` under a new name and change
   the numbers of its `Guard`: how far it sees, how fast it walks and runs.
2. For one that acts in its own way, copy the component `Guard` and its system
   `think` in `src/guards.rs` under new names, and add the system in
   `Guards::build`. Its model needs the clips the code plays.
3. Put it into a level. For a round, add a `Path` (Add > Path in the editor)
   and pick it as the guard's `round`. It finds its way round walls by itself
   (`find_ways`) and opens doors that aren't locked.

## How to add a level

1. Copy `assets/levels/cellar.json`; set the title and the music in its
   `Level`. `LevelLook` holds the light, the sky and the fog.
2. Every level needs one `prefabs/player.json`, where the player starts, at
   least one `prefabs/gem.json`, and one `prefabs/gate.json`: it opens when all
   gems of the level are taken, and `Exit.to` names the next level. Without
   one the game is won.
3. Build it from floors, walls and doors 4 m wide. What a floor sounds like is
   in the `Surface` of its prefab: stone, wood (loud) or earth (quiet).
4. Name it in the gate of the level before, or in `FIRST_LEVEL`.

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
