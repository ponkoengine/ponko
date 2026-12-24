# Changing code while the game runs

> **Maturity: [experimental](maturity.md).** Game: none. Tests: which changes
> are patched and which restart the game, and the engine's headless,
> determinism and events tests through the jump table. By hand, with
> `ponko run --hot` on a game from `ponko new`, on macOS (Apple silicon) only:
> changed systems, a mistake and its repair, a changed `setup` and a changed
> component.
> Platforms: macOS; Windows and Linux are written for, and nobody has tried
> them. Graphics: not involved. Missing: a patch applied in the list of checks.

Change a number in a system, save, and the running game uses the new code from
the next frame on. Nothing starts over: every entity, resource, the camera and
the tick count stay as they are. With a battle half fought, you can change how
units pick targets and watch the same fight go on.

```sh
ponko run --hot
```

In the [editor](new-editor.md) it is the flash beside Play. Neither needs a
change in your project.

The first time it asks to fetch a helper, `dx` of the
[Dioxus project](https://dioxuslabs.com), which builds the patches (30 MB, kept
in a folder of Ponko's own; its usage reports are turned off). Then the game is
built once more in a way that can be patched, which takes as long as the first
`cargo run` did: several minutes. Later starts take about ten seconds, and a
change is in the game within a second or two.

```text
ponko: the game runs; save a file of its code to change it
ponko: new code runs (979 ms after saving)
ponko: the game starts again: the fields of `Crab` changed
```

A mistake in the code doesn't stop the game: it goes on with the code it has,
and the compiler says what is wrong.

## What can change

| Change | What happens |
|---|---|
| A system, and any function it calls | runs from the next frame on |
| Constants and numbers in them (speeds, colors, ranges) | the same |
| New functions and new types | the same |
| A function given to `setup` | goes in, and you are told that it has already run: start the game again to see it |
| The fields of a component, a resource or any other type | the game starts again |
| `main`, and every function that takes or returns a `Game` (adding a system, a window size) | the game starts again |
| A `static`, a macro, `Cargo.toml`, a crate outside the project | the game starts again |
| Anything, in a project with a `static` that holds something (an atomic, a `Mutex`, `thread_local!`) | the game starts again |

When the game has to start again, it is because the change doesn't fit what it
has in memory: a crab that was spawned with one field can't suddenly have two.
Ponko compares the code before and after each save, says which part it was, and
starts the new version as soon as it is built.

New code brings its own copy of every `static`, so one that counts or remembers
something would silently begin anew. That is why a project with such a static
always starts again. Keep what the game remembers in resources, which stay.

Systems written as closures inside `main` or `game()` are part of that
function, so changing one starts the game again. Give a system a function of its
own to change it while the game runs.

For numbers without any code, see [data files](data-files.md); for looking at
and changing the running world, the [inspector](inspector.md).

## How fast it is

The helper compiles only your own crates and links a small library with the
changed functions. In a game made with `ponko new`, a change was in the running
game 1 to 2.4 seconds after saving (five changes in a row, Apple silicon, with
other builds keeping every core busy). A restart for a changed component took 11
seconds, most of it linking the whole game; the game that runs stays open until
the new one is ready.

The game itself is as fast as any debug build: a system looks itself up in a
table once each time it runs, and functions it calls are called directly.
Release builds have none of this.

## When it doesn't work

- **`dx` can't be fetched**: `cargo install dioxus-cli@0.7.10` builds it from
  source, and Ponko finds it on your `PATH`. `PONKO_DX` names one somewhere else.
- **Several players** in the editor: patches are made for one running program,
  so the switch is for one player.
- **The engine's own systems** (`draw_sprites`, `camera_controls`, ...) aren't
  part of your project, and a change of the engine starts the game again.
- **The web, phones and C++**: not possible. C and C++ games can keep their
  numbers in [data files](data-files.md), which are read again when saved.
