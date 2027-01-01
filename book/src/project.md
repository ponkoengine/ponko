# The project file

> **Maturity: [tested](maturity.md).** Game: Coin Dash and
> Ember Hop take their title, window and package from it. Tests:
> `tests/project_file.rs`. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: none of its own.
> Missing: a reference game with a first level, layers and languages in it.

`assets/project.json` says what a game is: its title, its icon, how big the
window is, how things fall and which level comes first. The game, the editor
and `ponko package` all read it, so changing the title is one line in one place
and no build:

```json
{ "format": "ponko-project", "version": 1,
  "title": "Crab Cove",
  "id": "com.example.crab-cove",
  "icon": "icon.png",
  "start": "levels/beach.json",
  "window": { "size": [1280, 720], "pixel_art": [320, 180] },
  "physics": { "gravity": [0, 980], "layers": ["player", "enemy", "wall"] },
  "languages": ["en", "de"] }
```

```rust,no_run
# extern crate ponko;
use ponko::prelude::*;
# const _: &str = stringify!(
fn main() {
    Game::from_project(ponko::project!())   // assets/project.json
        .sim_system(walk)
        .run();
}
# );
# fn walk(_: &mut Ctx) {}
# fn main() { Game::from_project(ponko::project!("../../assets/coin_dash/project.json")).sim_system(walk).run(); }
```

`ponko new` makes one. Everything in it is optional, and a game made with
`Game::new` needs none.

## What it says

| Key | What it is |
|---|---|
| `title` | The name players see: on the window, the app and the web page |
| `id` | A name of its own, such as `com.example.crab-cove`: the folder of the [saves](storage.md) and the id of the app. Keep it once the game is out |
| `icon` | A square image in `assets/`, 512 or 1024 pixels wide. All other sizes are made from it |
| `start` | The level the game begins with |
| `edit_first` | The level the [editor](new-editor.md) shows when it opens the project for the first time, where the game begins with a title or a menu |
| `window.size` | Width and height; 1280 x 720 if nothing is said |
| `window.bars` | Never more of the 2D world than the picture that `pixel_art`, or else `size`, says: the color of the bars around it, such as `"#000000"`. See [`Game::with_bars`](camera-ui.md#pixel-art) |
| `window.pixel_art` | The size the art is drawn for, such as `[320, 180]`: see [`Game::pixel_art`](https://docs.rs/ponko/latest/ponko/struct.Game.html#method.pixel_art) |
| `window.fit` | How the 2D world fills a larger window: `"show_more"` of it, as it is by default, or `"scale"`, so that all of `size` is always seen and grows with the window |
| `window.resizable`, `window.fullscreen`, `window.vsync` | `true` or `false` |
| `physics.gravity` | Two numbers turn on 2D physics (`[0, 980]`, down is +y), three turn on 3D physics (`[0, -9.81, 0]`) |
| `physics.ticks` | How often a second the rules run; 60, or 50 with 3D physics |
| `physics.layers`, `physics.apart` | The [collision layers](physics.md#collision-layers) by name, and the pairs that pass through each other: `[["enemy", "coin"]]` |
| `input` | A file with the keys and buttons, an [action map](actions.md#actions-in-a-file); the editor's [page of controls](new-editor.md#controls) writes it |
| [`languages`](localization.md) | `"de"` reads `lang/de.json`, or its column of [`lang/texts.csv`](localization.md#one-table-for-all-languages); the first is the one the game starts in |
| `sound` | A [mixer](audio.md) file |
| `theme` | A [theme file](ui-themes.md): the look of the menus |
| `quality.desktop`, `.web`, `.phone` | The [picture quality](3d-quality.md#graphics-quality) to start with: `"minimal"`, `"low"`, `"medium"`, `"high"` or `"ultra"`. Without it the engine chooses one the graphics card can draw |
| `z_layers` | Names for ranges of `z` in 2D: `{ "Background": -200, "Things": 0 }`. A sprite is in the layer whose number is nearest. The [editor](new-editor.md) lists what is in front of what under them; the game draws by `z` alone |
| `commands` | [Commands of the game's own](new-editor.md#commands-of-your-own) for the editor's Project menu, by name: `{ "Put Lamps beside Doors": ["python3", "tools/lamps.py"] }` |
| `game` | The game's [own settings](#settings-of-your-own) |
| `package` | What [`ponko package`](packaging.md) puts in the download |

The version of the game stays in `Cargo.toml`, and passwords and signing keys
are in no file of the project: [Packaging](packaging.md) says where they go.

## Code has the last word

What is called after `from_project` counts more than the file:

```rust,no_run
# extern crate ponko;
# use ponko::prelude::*;
# fn main() {
# let project = ponko::project!("../../assets/coin_dash/project.json");
Game::from_project(project)
    .title("Crab Cove (demo)")
    .vsync(false)
    .run();
# }
```

`ctx.project()` has the file, what is wrong in it and what code changed, for a
settings page or a test. Tools read the same from `capabilities`.

## Settings of your own

How many lives there are, how fast the night comes: give them a type, and they
are changed in the same file, or in the editor, without a build:

```rust,no_run
# extern crate ponko;
use ponko::prelude::*;
use ponko::reflect::Describe;

#[derive(Describe, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Rules {
    /// How often a crab may be hit.
    #[field(range = 1..=9)]
    lives: u32,
}

impl Default for Rules {
    fn default() -> Self {
        Self { lives: 3 }
    }
}

# fn main() {
# let project = ponko::project!("../../assets/coin_dash/project.json");
Game::from_project(project)
    .project_settings::<Rules>()
    .setup(|ctx| println!("{} lives", ctx.world.resource::<Rules>().lives))
    .run();
# }
```

`"game": { "lives": 5 }` in the file is what it gets, and its `Default` where
the file says nothing. The help and the range are what the editor shows.

## The first level

It is loaded after the game's setups, so they can register and prepare what it
needs. A level replaces what was in the world, so a setup that spawns something,
or changes something in the level, loads it first. The game doesn't do it twice,
and stops with a message if a setup forgot:

```rust,no_run
# extern crate ponko;
# use ponko::prelude::*;
# #[derive(Component, serde::Serialize, serde::Deserialize)]
# struct Door { open: bool }
fn setup(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
    ctx.load_start_level()?;
    ctx.world.query::<&mut Door>().for_each(|door| door.open = true);
    ctx.world.spawn((Door { open: false },));
    Ok(())
}
# fn main() { Game::from_project(ponko::project!("../../assets/coin_dash/project.json")).try_setup(setup).run(); }
```

The editor's Play starts in the level that is open there. A game with a title menu says
[in one line](states.md#a-title-and-play-in-the-editor) how to go past it.

## Changing it

- While the game runs in a debug build, nearly all counts as soon as the file is
  saved. What can only count at the next start is the first level, the ticks a
  second, the languages, and turning pixel art, 2D or 3D physics on.
- A wrong value is printed with its line, and the game goes on as if it weren't
  there. A key that isn't known is printed too, and stays in the file when a
  tool saves it.
- `project!()` also puts the file into the program, for the web, where nothing
  can be read before the window is there. Everywhere else the one in `assets/`
  or in the game's pack counts.
- A tool reads and writes it with `ponko::project::ProjectFile`: one setting per
  line, always in the same order, so the changes of two people merge.
  [`ponko schema`](reflection.md) describes every key.

## C and C++

```cpp
{{#include ../../examples/cpp/guide.cpp:project}}
```

In C it is `ponko_game_from_project("project.json")`. The file is read when the
game starts, so it has to be beside the program.
