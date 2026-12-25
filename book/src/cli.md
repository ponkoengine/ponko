# The `ponko` command

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop are
> packaged with it. Tests: `crates/ponko_cli/tests/commands.rs` runs every
> command and option `--help` lists, and each command's own tests. Platforms:
> Linux, macOS, Windows. Graphics: none (the command opens no window).

`ponko` is the engine's command-line tool: it makes projects, opens them in
the editor, and turns a game into what players download. Install it once:

```sh
cargo install ponko_cli
```

`ponko` alone, `ponko help` or `ponko --help` lists the commands;
`ponko help <command>` or `ponko <command> --help` lists a command's
options. `ponko --version` (or `-V`) prints its version. Every command and
option below is one that `--help` shows; a test of the `ponko_cli` crate
reads this page and fails if one is missing here, or if the command doesn't
accept one it lists.

| Command | Does |
|---|---|
| [`ponko new`](#ponko-new) | Makes a game project from a template |
| [`ponko editor`](#ponko-editor) | Makes and edits games: projects, levels, assets, play |
| [`ponko run`](#ponko-run) | Starts the game; with `--hot`, changes its code while it runs; with `--web`, plays it in the browser |
| [`ponko clip`](#ponko-clip) | Plays the game without a window for a video or a GIF of it |
| [`ponko open-report`](#ponko-open-report) | Starts the game at the moment a player's problem report was made |
| [`ponko package`](#ponko-package) | Builds a game and packages it for players |
| [`ponko notices`](#ponko-notices) | Writes `THIRD-PARTY-NOTICES.txt` for a library |
| [`ponko pack`](#ponko-pack) | Packs a folder of assets into one asset pack |
| [`ponko cook`](#ponko-cook) | Turns source assets into runtime-ready ones |
| [`ponko textures`](#ponko-textures) | Compresses images into KTX2 GPU textures |
| [`ponko image-diff`](#ponko-image-diff) | Compares two PNG images |
| [`ponko strings`](#ponko-strings) | Turns all texts of a game into one table for a spreadsheet, and back |
| [`ponko schema`](#ponko-schema) | Writes what a game's components, resources and events look like |
| [`ponko bake`](#ponko-bake) | Works out the light that bounces around in a level, into a file |
| [`ponko blender`](#ponko-blender) | Puts the add-on into Blender that exports to the game when you save |
| `ponko help` | Lists the commands, or one command's options |

A command that fails prints `ponko: ` and what went wrong on the error
output and exits with 1.

## `ponko new`

```sh
ponko new <path> [--2d | --3d | --headless | --server | --plugin | --kit <name>]
                 [--path <engine> | --git <url>]
```

Makes a project in the folder `<path>` (it must not exist, or be empty),
named after the folder. [Getting started](getting-started.md#a-new-project)
walks through what it holds.

| Option | Does |
|---|---|
| `--2d` | A 2D game: a window, input, drawing, physics (the default) |
| `--3d` | A 3D game: a mesh, a camera, a sun, physics |
| `--headless` | A simulation without a window, GPU or sound |
| `--server` | A [dedicated server](servers.md): headless, a bot client, a Dockerfile |
| `--plugin` | A [plugin crate](plugins.md#making-a-plugin-crate) for other people's games |
| `--kit <name>` | A [starter kit](kits.md), a small finished game to change into your own: `platformer`, `top-down`, `adventure`, `first-person` |
| `--path <engine>` | Depend on an engine checkout on this machine |
| `--git <url>` | Depend on an engine Git repository (its default branch) |

Without `--path` or `--git` the project depends on the released engine from
crates.io.

Inside a [Cargo workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html)
the project becomes a workspace of its own, so its build profiles count. If
the workspace already lists it (`members = ["games/*"]`), it stays a member,
and `ponko new` says to copy the project's `[profile]` tables into the
workspace's `Cargo.toml`: Cargo reads profiles only from there.

## `ponko editor`

```sh
ponko editor [<project>] [--open <file>] [--run <file> [--save <file>]]
```

Opens the editor: its start screen, which lists your projects and makes new
ones, or a project. In a project's folder it opens that project.

| Option | Does |
|---|---|
| `<project>` | The game's folder |
| `--open <file>` | A level or another file of its `assets/` to open |
| `--run <file>` | No window: makes the [changes in this JSON file](new-editor.md#without-a-window) (`-` reads standard input), prints the answers and ends |
| `--save <file>` | With `--run`: saves the level there if all of them worked |

The editor is a program of its own, `ponko_editor`. `ponko editor` starts the
one installed beside it, or builds and starts the one of the engine checkout
it is run in or was installed from.

## `ponko run`

```sh
ponko run [<project>] [--hot] [-- <arguments of the game>]
ponko run [<project>] --web [--lan] [--threads]
```

Starts the game as `cargo run` does. With `--hot` you can change its code while
it runs: see [Changing code while the game runs](hot-patching.md). With `--web`
it plays in your browser and follows what you save: see [Playing while you
work](web.md#playing-while-you-work).

| Option | Does |
|---|---|
| `--hot` | Saved code runs in the game from the next frame on |
| `--web` | Plays in the browser |
| `--lan`, `--port <number>`, `--threads`, `--no-open` | With `--web`: see [there](web.md#playing-while-you-work) |
| `--record-input <file>` | Writes down what you press, for [`ponko clip`](clips.md#a-video-of-the-game) |
| `--yes` | Fetches what is missing without asking: with `--hot` the helper `dx`, with `--web` parts of Rust |
| `--bin <name>`, `--example <name>`, `-p <name>` or `--package <name>` | Which program, if there are several |
| `--features <list>` | Features of the game to turn on |
| `--release` | An optimized build; not with `--hot` |

## `ponko clip`

```sh
ponko clip [<project>] [--input <file>] [--out <file>] [--size <w>x<h>] [...]
```

Plays the game without a window and makes a video or a GIF of it, with every
frame on time and the sound of the game. See
[A video of the game](clips.md#a-video-of-the-game).

| Option | Does |
|---|---|
| `--input <file>` | Plays this input, which `ponko run` wrote with `--record-input <file>` |
| `--out <file>` | The clip; its ending says what it is (default `clip.mp4`) |
| `--seconds <number>` | How long (default: as long as the input, or 10) |
| `--size <w>x<h>` | How big, like `1920x1080` (default: the game's window) |
| `--fps <number>` | Frames per second (default 60; a GIF 20) |
| `--without-ui` | Leaves the game's interface out |
| `--release`, `--bin <name>`, `--example <name>`, `-p <name>`, `--features <list>` | As for [`ponko run`](#ponko-run) |

## `ponko open-report`

```sh
ponko open-report <report.zip> [<project>] [options of `ponko run`]
```

Starts the game at the moment a player's problem report was made. See
[Opening one](problem-reports.md#opening-one).

## `ponko package`

```sh
ponko package [--bin <name> | --example <name>] [options]
```

Run in the game's folder: builds the game in release, collects its assets
(cooked, in one `assets.pack`), licenses and notices, lays them out for the
platform, archives them and starts the result once headless to check it
runs. [Packaging any game](packaging.md#packaging-any-game-ponko-package)
explains each step and what the [project file](project.md) says about it.

| Option | Does |
|---|---|
| `--bin <name>`, `--example <name>` | The program (default: the package's binary) |
| `-p`, `--package <name>` | The package, in a workspace |
| `--manifest-path <path>` | The game's `Cargo.toml` (default: found from here) |
| `--target <triple>` | Build for another platform; `ios` and `ios-sim` are short for the [iOS](ios.md) targets |
| `--web` | Build for browsers ([Web builds](web.md)) |
| `--threads` | With `--web`: worker threads ([Threads on the web](web-threads.md#building-with-threads)) |
| `--isolation-worker` | With `--threads`: add the service worker for [hosts that can't send the headers](web-threads.md#hosts-that-cant-send-the-headers) |
| `--features <list>`, `--no-default-features` | As for `cargo build` |
| `--profile <name>` | The Cargo profile (default: `release`) |
| `--locked` | As for `cargo build` |
| `--no-build` | Package the program as already built |
| `--no-symbols` | Don't keep the program's symbols, which read [crash reports](crash-reports.md) |
| `--no-pack` | Ship the assets as loose files instead of one `assets.pack` |
| `--no-cook` | Ship the source assets as they are |
| `--max-entry-size <bytes>`, `--max-pack-size <bytes>`, `--max-entries <n>` | The [caps on what the pack may unpack to](packaging.md#caps-on-what-a-pack-may-unpack-to) |
| `--format <list>` | `folder`, `zip`, `tar.gz`, `dmg`, `ipa`, comma-separated |
| `--out <dir>` | Where to put the package (default: `target/package`) |
| `--no-smoke` | Don't start the packaged game |
| `--smoke-ticks <n>` | Ticks of the [smoke run](packaging.md#the-smoke-run-of-any-package) (default: 120) |
| `--smoke-timeout <seconds>` | How long the smoke run may take (default: 120) |
| `--sign <program>` | The [signing hook](packaging.md#signing-and-notarizing-the-hook) |

## `ponko notices`

```sh
ponko notices --out <file> [-p <package>] [--title <text>] [--manifest-path <path>]
              [--target <triple>] [--features <list>] [--no-default-features] [--locked]
```

Writes the third-party notices of a library the way `ponko package` writes
them for a game ([The notices](packaging.md#the-notices)): for shipping a
library, such as a C library built from Rust. It takes only these options;
`ponko package`'s others are refused.

| Option | Does |
|---|---|
| `--out <file>` | Where to write the notices (required) |
| `-p`, `--package <name>` | The crate, in a workspace |
| `--title <text>` | The heading (default: the crate's name) |
| `--manifest-path <path>` | The crate's `Cargo.toml` |
| `--target <triple>` | The platform it links for (default: this one) |
| `--features <list>`, `--no-default-features` | As for `cargo build` |
| `--locked` | As for `cargo build` |

## `ponko pack`

```sh
ponko pack [<folder>] [--out <file>] [--exclude <pattern>]... [--textures]
           [--cook [--platform <name>]] [--no-compress]
           [--max-entry-size <bytes>] [--max-pack-size <bytes>] [--max-entries <n>]
ponko pack --list <file>
```

Packs every file in `<folder>` (default: `assets`) into one asset pack,
named by its path in the folder; see [Assets in one pack](packaging.md#assets-in-one-pack-ponko-pack).

| Option | Does |
|---|---|
| `--out <file>` | Where to write the pack (default: `target/assets.pack`) |
| `--exclude <pattern>` | Leave out the files matching it (`*` within a folder name, `**` across folders: `**/*.psd` is every `.psd`, at the top too); repeat for more |
| `--textures` | Also convert the images per `textures.json` into `.ktx2` files in the pack |
| `--cook` | Pack the files as `ponko cook` makes them |
| `--platform <name>` | With `--cook`: `desktop` (default), `web` or `mobile` |
| `--no-compress` | Store every file as it is |
| `--max-entry-size <bytes>`, `--max-pack-size <bytes>`, `--max-entries <n>` | The [caps on what the pack may unpack to](packaging.md#caps-on-what-a-pack-may-unpack-to) |
| `--list <file>` | Print what a pack holds instead |

## `ponko cook`

```sh
ponko cook [<folder>] [--out <folder> | --pack <file>] [--platform <name>]
           [--cache <folder> | --no-cache]
           [--max-entry-size <bytes>] [--max-pack-size <bytes>] [--max-entries <n>]
```

Cooks every file in `<folder>` (default: `assets`) under the same names:
compressed textures, optimized meshes, FLAC sounds, checked shaders,
Aseprite sheets; see [Cooking assets](packaging.md#cooking-assets-ponko-cook)
for the kinds and `cook.json`.

| Option | Does |
|---|---|
| `--out <folder>` | Where the cooked files go (default: `target/cooked/<platform>`) |
| `--pack <file>` | Write one asset pack of them instead |
| `--platform <name>` | `desktop` (default), `web` or `mobile` |
| `--cache <folder>` | Where cooked results are kept (default: `target/cook-cache`) |
| `--no-cache` | Cook everything again and keep nothing |
| `--max-entry-size <bytes>`, `--max-pack-size <bytes>`, `--max-entries <n>` | With `--pack`: the [caps on what the pack may unpack to](packaging.md#caps-on-what-a-pack-may-unpack-to) |

## `ponko textures`

```sh
ponko textures [<folder>] [--out <folder>] [--force] [--check]
```

Converts every PNG and JPEG in `<folder>` (default: `assets`) into a `.ktx2`
of the same name; [Compressed textures](drawing.md#compressed-textures)
covers `textures.json` and the kinds. A `ponko` installed without its
default features has no `textures` command and says so.

| Option | Does |
|---|---|
| `--out <folder>` | Write the `.ktx2` files here instead, in the same subfolders |
| `--force` | Convert every image, even those whose `.ktx2` is up to date |
| `--check` | Convert nothing; fail if a `.ktx2` is missing or was made from another image or with other settings. It compares what is in the files, not their times, so it works in a fresh clone (CI) |

## `ponko image-diff`

```sh
ponko image-diff <a.png> <b.png> [--tolerance <0..255>] [--threshold <percent>] [--heatmap <out.png>]
```

Compares two PNG images on the CPU, without a game or a GPU, and prints the
result as JSON. It exits with 1 when more pixels differ than the threshold
allows, or when an image can't be read; see
[Capture, compare, fix](agents.md#capture-compare-fix).

| Option | Does |
|---|---|
| `--tolerance <0..255>` | How far a channel may differ and still count as equal (default 0) |
| `--threshold <percent>` | The share of pixels that may differ (default 0) |
| `--heatmap <out.png>` | Write where they differ as an image; never overwrites a file |

## `ponko schema`

```sh
ponko schema [--out <file>] [--bin <name> | --example <name>] [-p <package>]
             [--features <list>] [--manifest-path <Cargo.toml>]
```

Builds and runs the game once without a window and writes what it reflects: each
component, resource and event with its fields, their help, ranges and units, its
default and where it is in the code. The editor, agents and the
[Blender add-on](blender.md#a-schema-for-the-editor) read it;
[What tools know of a field](reflection.md#what-tools-know-of-a-field) shows the
file.

| Option | Does |
|---|---|
| `--out <file>` | Where to write it (default: `ponko-schema.json`) |
| `--bin <name>` | Run this binary of the package |
| `--example <name>` | Run this example instead |
| `-p`, `--package <name>` | The package to run, in a workspace |
| `--features <list>` | Cargo features to build with |
| `--manifest-path <path>` | The package's `Cargo.toml` |

## `ponko bake`

```sh
ponko bake <level>... [--bin <name> | --example <name>] [-p <package>]
           [--features <list>] [--release] [--manifest-path <Cargo.toml>]
```

Builds the game, runs it once for each level without a window, and writes the
level's [baked light](3d-bake.md#bake-a-level) beside it: `ponko bake
levels/house.json` writes `assets/levels/house.lit`. The level shows it when its
look names the file. The editor's **Bake the light** does the same.

| Option | Does |
|---|---|
| `--bin <name>` | Run this binary of the package |
| `--example <name>` | Run this example instead |
| `-p`, `--package <name>` | The package to run, in a workspace |
| `--features <list>` | Cargo features to build with |
| `--release` | Build with optimizations: faster for large levels |
| `--manifest-path <path>` | The package's `Cargo.toml` |

## `ponko strings`

```sh
ponko strings export [<folder>] [--out <file.csv>]
ponko strings import <file.csv> [<folder>]
ponko strings check [<folder>]
```

Writes all texts of a game (`<folder>`, default `assets/lang`) as one table for a
spreadsheet or translators, a column for each language, and takes such a table
back into the languages' files. Each of the three lists what is missing in a
language, what no file of the project asks for, and which texts are there twice.
See [One table for all languages](localization.md#one-table-for-all-languages).

| Option | Does |
|---|---|
| `--out <file.csv>` | Where `export` writes the table |

## `ponko blender`

```sh
ponko blender install [--blender <path>]
ponko blender install --zip <file>
```

Installs or updates the add-on this `ponko` holds in the newest Blender it
finds (3.6 or newer), and turns it on; see
[From Blender to the game](blender.md#the-add-on).

| Option | Does |
|---|---|
| `--blender <path>` | This Blender instead: the program, its folder or its `.app` |
| `--zip <file>` | Only write the add-on as a zip, to install by hand |
