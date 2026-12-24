# Starter kits

> **Maturity: [experimental](maturity.md).** Game: the kits themselves.
> Tests: each kit's `tests/game.rs`, which plays it without a window.
> Platforms: macOS, headless. Graphics: a picture in each kit's chapter, none
> compared by a test. Missing: recorded runs on a phone and on Windows.

A starter kit is a small finished game that you change into your own. It has
what every game needs and nobody likes to write first: a title, a pause menu,
options, saving, sounds, a second level, a way to win and to lose, and it plays with
the keyboard, a gamepad and on a phone.

```sh
ponko new my-game --kit platformer
cd my-game
cargo run
```

| Kit | What it is |
|---|---|
| [`platformer`](kit-platformer.md) | Run, jump, climb walls and dash through three levels to a boss. 2D, pixel art |
| [`top-down`](kit-top-down.md) | Aim, shoot and dash through waves of enemies in two levels to a boss. 2D, pixel art |
| [`adventure`](kit-adventure.md) | Third person: talk, fight, find keys and chests in a village and a crypt. 3D |
| [`first-person`](kit-first-person.md) | Sneak past guards with a torch in your hand, find gems and keys in two levels. 3D |

Want to start from nearly nothing? `ponko new my-game` alone makes a window
with a player and coins. The plain templates are in
[Getting started](getting-started.md#a-new-project).

## What all kits share

- **Levels, prefabs and menus are files** in `assets/`. `ponko editor` opens
  them, and its Play button starts in the level that is open.
- **The numbers of the player** are in `assets/player.json`. Save the file
  while the game runs and the next step uses them.
- **`src/menus.rs`, `src/level.rs` and `src/saves.rs` are the same in every
  kit**: the title, the pause, going to a level, and saving. Each run has its
  own save, and "Load" lists them with a [picture](storage.md#a-load-menu). A
  menu's look is in `assets/ui`, what its buttons do is in `menus.rs`.
- **The options page** is [the engine's](options-page.md), in the look of the
  kit's `ui/main.theme.json`; the keys are in `assets/input.json`.
- **`Run`** in `src/lib.rs` is what the player has done so far. It is saved
  with the world, so add a field and it is in the save.
- **The tests press keys** and look at the world, with no window.
- `AGENTS.md` tells a coding agent where everything is, and how to add an
  enemy, a level and a menu entry. The same steps are good for people.

The code has no layer of its own between the game and the engine: what you
read in a kit is the [ECS](ecs.md), [states](states.md) and [UI files](ui.md)
of this guide. Delete what your game doesn't need; the compiler says what
else belonged to it.

The pictures of the kits are drawn for them and free to use as you like. The
sounds and music are CC0; `assets/CREDITS.md` says where each is from.
