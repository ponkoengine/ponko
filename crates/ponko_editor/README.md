# The Ponko editor

A desktop program that makes games with the [Ponko](https://ponko.dev/)
engine: projects from templates, levels drawn by the engine in 2D and 3D,
an inspector for the game's own components, and Play in a process of its
own.

```sh
ponko editor                      # the start screen
ponko editor my-game              # a project
cargo run -p ponko_editor -- my-game --open levels/main.json
```

It is a workspace member that nothing depends on, so building the engine
never builds it. It uses the engine's public API only: what is missing there
is added to the engine, for every program that embeds a game.

The rest of this page is for people who work on it.

## The whole on one page

```text
              ┌────────────────────────── Editor (editor.rs) ───────────────────────────┐
 files ─────▶ │ Project      Level ── Document   the saved data: the truth              │
 (project.rs) │ (assets,       ├───── Selection                                          │
              │  watcher)      ├───── Stage      a world built from it, only for drawing│
              │ Catalog      Runner ── the game, another process                        │
              └──▲────────────────────────────▲─────────────────────────────▲───────────┘
          commands/   panels/   tools/   fields/   editors/      each file registers itself
```

| File | What it is |
|---|---|
| `main.rs` | Arguments, the window |
| `app.rs` | One frame: top bar, dock, status bar, questions, messages |
| `editor.rs` | `Editor`, the state everything gets as `&mut Editor`, and `Request` |
| `document.rs` | `Document`: a level as saved, `edit`, undo and redo |
| `level.rs` | `Level`: a document with its file, selection, camera and stage |
| `stage.rs` | `Stage`: draws a document with the engine, and keeps where everything is |
| `prefabs.rs` | Puts a link to a prefab together from the files: what it gives, and what is different here |
| `overrides.rs`, `changes.rs`, `commands/prefab.rs` | What an instance has other than its prefab, taken back or given to it; making, varying, swapping and unpacking; the list of changes in the inspector |
| `inside.rs`, `live.rs` | Editing a prefab where an instance stands; prefabs as they are before they are saved |
| `places.rs`, `shapes.rs` | Where an entity is and what can be seen of it: a model's triangles, an image's pixels |
| `level_view.rs`, `view.rs` | The view of a level and its camera |
| `overlay.rs`, `marks.rs`, `options.rs` | What floats over the view; icons of lights and the like; what is shown |
| `mood.rs`, `panels/level_look.rs` | The light and sky of a level: what it says, what the engine fills in for the rest, shown in the stage; the page in the inspector |
| `sun.rs`, `tools/sun.rs` | Where the sun stands and the dial to drag it; the tool |
| `panels/sections.rs` | A page of settings: parts that open and close, with a reset; notes, hints and chips |
| `sheet.rs` | Files that a page edits, with undo of their own: written when a drag ends, shown before that |
| `editors/material.rs`, `turntable.rs` | The page of a material; something to turn and look at, there and in the large preview |
| `effects/` | Particles: `ready.json` the effects to start from, `gallery.rs` the page that shows them moving, `player.rs` plays the emitters in a view like a clip, `bar.rs` the bar for that. An effect is a prefab of emitters and is edited in the view of a prefab |
| `graphs/` | Animation graphs: `start.rs` and `ready.rs` the arrangements to begin with, `canvas.rs` the boxes and arrows, `detail.rs` what is picked, `preview.rs` the character beside it, `checks.rs` what can't work |
| `timelines/` | The Animation panel: `panel.rs` the bar and the names, `lanes.rs` the keys and cues, `curves.rs` the values as lines, `inspect.rs` and `curve.rs` a picked key in the inspector, `add.rs` what can have a row, `start.rs` a new one, `file.rs` the changes of the file, `parts.rs` who in the level is meant, `values.rs` what the level looks like then, `scene.rs` the camera, the captions and the sounds |
| `posed.rs` | What a level shows that isn't in it: the moment of an animation, kept out of the file and undo; which changes are caught for the keys |
| `shaders/` | Shaders: `ready/` the ones to begin with, `code.rs` the code with its errors, `words.rs` completion and help, `check.rs` compiles beside the window's thread, `preview.rs` what it is shown on, `material.rs` its values on the page of a material |
| `menus/` | The page of a menu: `preview.rs` has the engine draw it, `canvas.rs` lets it be dragged, `outline.rs` and `inspect.rs` are what the hierarchy and the inspector show for it, `kinds.rs` what can be put in and the ready screens, `tree.rs` the nodes of the file |
| `editors/project/` | The page of the project file: `mod.rs` lists every setting with its name and the words it is found by; the collision layers, the languages and the sketch of the window have files of their own |
| `editors/controls/` | The page of the actions and their keys: `mod.rs` the list, `detail.rs` one action, `listen.rs` what comes of a press, `hands.rs` the keys and controllers while the page is in front, `file.rs` the changes of the file, `uses.rs` the names in the code, `sets.rs` the usual sets |
| `materials.rs`, `texture_set.rs`, `from_model.rs` | New materials: of images, by what their names say; of what a model came with; based on another |
| `tools/transform.rs`, `gizmo.rs`, `handles.rs` | The tool that moves, turns and scales; the maths of its handles for 2D and 3D; how they are drawn and hit |
| `tools/drag.rs`, `motion.rs`, `typed.rs`, `guides.rs` | A drag from start to end: how far, along what, in which steps, typed or as far as something else reaches |
| `dots/`, `tools/dots.rs` | What of a component can be dragged in the view: a radius, the sides of a box, points, angles. `dots/table.rs` has a row per component of the engine, `dots/marks.rs` reads the marks of a game's own; `tools/dots.rs` draws them and takes the drag |
| `order.rs`, `layers.rs`, `panels/layers.rs` | What is in front of what in 2D: finding a free `z`; the names of ranges of it, kept in the project file; the list from front to back |
| `sizes.rs`, `panels/size_row.rs`, `tools/ruler.rs` | How large things are in the world; the row in the inspector that sets it; measuring from point to point |
| `fit.rs` | Colliders as large as what is shown: the best shape, or one that was asked for |
| `tools/arrange.rs`, `nudge.rs` | Lining up and spacing out; the arrow keys |
| `entities.rs` | Adding, deleting, copying; names of copies and what they point at; the presets of the Add menu |
| `arrange.rs`, `folders.rs` | Order, parents, groups and folders: every way to put rows of the hierarchy somewhere |
| `components.rs`, `many.rs` | Changing a component of many entities at once, prefab instances included; which values differ among them, and how one change reaches each |
| `similar.rs` | What an entity has in common with others, to select them |
| `find.rs` | The search of the hierarchy: `has:Light`, `uses:crab.png`, `is:prefab` |
| `schema.rs` | `Catalog`: which components there are, their JSON Schemas and defaults |
| `project.rs` | The open project, its assets, new projects from templates |
| `panels/files/` | The Files panel: what is listed, how it is drawn, the New menu |
| `index.rs`, `literals.rs` | What is in every file: which others it names, what is broken in it; the names in code |
| `files.rs`, `trash.rs`, `import.rs` | Renaming, duplicating and deleting files; the system's trash; files dropped in from outside |
| `rearrange.rs`, `moving.rs`, `references.rs` | Renaming, moving and deleting files with everything that names them: the questions and undo; the plan and the writing; finding and changing names inside one file |
| `panels/uses.rs`, `panels/check.rs` | What uses a file; what is wrong in the project |
| `placing.rs` | A file dragged into a level |
| `thumbnails.rs`, `studio.rs`, `preview.rs` | Small pictures of files; the engine that draws them; the large preview |
| `physics.rs` | What a component needs in the game: the engine's feature, the call that turns physics on |
| `manifest.rs` | Changes single lines of the project's `Cargo.toml` and sources |
| `playing.rs` | Play: its options, buttons and status, and what becomes of the runner's reports |
| `game_view.rs`, `game_view.wgsl`, `panels/game.rs` | The Game tab: the pictures of the running game, its size, sound and what covers it when it crashed |
| `router.rs` | Who gets the keyboard, mouse and controllers: the game or the editor |
| `runner.rs` | The build and the running games, each with a thread of its own |
| `cargo.rs`, `problems.rs` | Running cargo; what the compiler and a panic say, with the place in the code |
| `remote.rs` | The connection to a running game |
| `elsewhere.rs` | Finding games that the editor didn't start, and looking into one |
| `running.rs`, `panels/live.rs` | Looking into the running game: what is known of it, what was changed there by hand and where that can be kept; how the hierarchy and the inspector show it |
| `code.rs` | Where a type is written; opening a line in the person's code editor |
| `new_component.rs`, `new_code.rs` | The form for a new component of the game; the code it writes |
| `panels/history.rs` | The steps of the level in front, to go back and forth among them |
| `keys.rs`, `panels/settings.rs` | Which key does what: sets like in other editors, what a person changed, clashes; the page to change it. Ask `keys::of` or `Command::shortcut` for a key, never the one it starts with |
| `dock.rs`, `settings.rs`, `recovery.rs` | Tabs and layout; what is remembered; unsaved work after a crash |
| `about.rs` | One line of help for each of the engine's components, its group in the list to add, and what comes along with it |
| `logo.rs` | The logo, from `assets/branding`, unchanged |
| `bake.rs` | Baking the light of a level on a thread of its own, and whether a bake is older than its level |
| `ids.rs` | Maps and sets of entities |
| `theme.rs`, `icons.rs`, `widgets.rs` | Colours, sizes and fonts; icons; buttons, rows, empty states |
| `shot.rs` | Pictures of the editor without a window |
| `outside/` | What scripts and agents ask of the editor: `mod.rs` the list of methods, the switch and the chip at the bottom, `params.rs` reads what is given, `entities.rs`, `place.rs` and `assets.rs` are the methods, `batch.rs` does many in one step, `own.rs` the commands of a project, `run.rs` the editor without a window, `game.rs` tells of the games it started |

## The document is the truth

A `Document` holds what the level's file holds: JSON components per entity,
and whatever else the file has, untouched. A component the editor has never
heard of is kept as it is.

What you see is a `Stage`: an engine embedded with `Game::embed`, whose
world is made from the document and thrown away freely. `Document` keeps a
list of touched entities, and `Stage::sync` updates only those before a
frame is drawn. Nothing ever flows from the stage to the document. So a level that
names a missing image still opens and saves (`Stage::problems` says what is
wrong), and no system of the game runs while you edit.

The hierarchy's order is the order of the file, `Tx::place` changes it, and
the game's `Children` follow it. What only the editor knows is under the key
`"editor"` (the folders at the top of the file, and each entity's folder);
the engine keeps it and never reads it.

Ids in the file, the document and the selection are the same number, `Id`.
Where an entity is in the world, with its parents, is in `transform.rs`:
`world_2d`, `world_3d`, and `place_2d`, `place_3d` to put it there.

A level has a prefab as one entity: a link to the file with only what is
different there. `Document::given` is what the link's root has from the
prefab, so a component is what that gives with the link's own on top. The
parts are entities of the stage alone, put together by `prefabs.rs`; in the
view they stand for the link, which is what a click selects.

A prefab file is a document like a level, with the entity that stands for it
first. Edited in place it belongs to the tab of the level it was entered from,
and the stage draws that level faintly around it (`Around`). What isn't saved
yet is in `live.rs`, so all instances show it. A step can write whole files
(`Tx::write_file`), which undo puts back: giving a change to a prefab is one
step of the level.

## Changes and undo

Every change goes through one function, which makes one undo step of
whatever happens inside:

```rust,ignore
let id = doc.edit("Add Lamp", |tx| tx.spawn(entity));
doc.edit("Rename Lamp", |tx| tx.set(id, "EntityName", json!("Porch")));
```

A step stores the touched entities before and after; undo puts them back and
selects them. For a drag use `edit_merged(label, key, ..)`: steps with the
same key join into one until the mouse is released. The label is what
"Undo Move Lamp" shows. `cancel` takes back a change that is still going on,
as Escape does during a drag.

There is no other way to change a document, so there is nothing a new panel
can forget: the unsaved mark, recovery files and the drawing follow from it.

## Adding things

Every kind of thing registers itself from its own file with `inventory`.
The only shared line you touch is the `mod` line in its folder (which git
merges by itself, see `.gitattributes`).

**A command**: anything with a name that a person can do. Menus, the
palette, shortcuts and `widgets::command_button` find it by its id.

```rust,ignore
inventory::submit! {
    Command::new("entity.spin", "Turn Around", icons::ARROW_CLOCKWISE, |editor| turn_around(editor))
        .menu(Menu::Entity, 40)
        .keys(Modifiers::SHIFT, Key::R)
        .when(has_selection)
}
```

**A panel** (`panels/`): implement `Panel` and submit a `PanelDef` with a
place in the first layout. Its state is the struct; it is made when the
panel is first shown.

**A view tool** (`tools/`): implement `Tool` and submit a `ToolDef` with an
icon and a key. It gets a `View`: the pointer, the camera, the document and
painters, for 2D and 3D alike. `pick.rs` says what is under a point. A tool
that doesn't use a click passes it on to `Select`. While `is_busy` says it is
in the middle of something, no letter runs a command, and Escape (or a second
mouse button) calls `cancel`. Its options go into `bar`. Escape ends a tool
that isn't `basic`.

**A field widget** (`fields/`): submit a `FieldDef`. `fits` looks at the
component, the path, the schema and the value; the highest `priority` wins.
So a widget for `Sprite.region` alone is a file with
`fits: |field, _| field.component == "Sprite" && field.path == "region"`. A
widget draws and changes the value and nothing else: the name, the help,
the mark of a changed value, reset, copy, paste, pinning and the search are
the same for all of them, and come from `fields/mod.rs`. One that needs rows
of its own says `own: true` and draws them with `line` and `inset`.

Several entities may be selected. Then `value` is that of the last one, and
`field.mixed()` says that others have another: show `DIFFER` in its place. A
change of `value` goes to all of them; for one that goes on from what each has,
say how with `field.each(How::…)`.

What a field is comes from its schema: `x-ponko-range`, `x-ponko-unit`,
`x-ponko-angle`, `x-ponko-asset`, `x-ponko-order`, `"format": "entity"` and
`description`. A component that reads badly is put right there, in the
engine or the game, not with a special case here.

Any panel can show a JSON value and its schema with the same widgets:

```rust,ignore
let mut env = Env::new(Some(&level.doc), project, thumbnails, &mut workspace.fields);
env.line_up(ui);
let changed = fields::rows(ui, &mut Field::new("Rules", &schema, Some(&default), &mut env), &mut value);
// `env.cancel`: Escape was pressed, take the change back (`Document::cancel`).
// `env.asks`: go to an entity, show a file, open the code.
```

**An asset editor** (`editors/`): implement `AssetEditor` and submit an
`EditorDef` for an `AssetKind`. It opens in a tab beside the levels.

**A new kind of file**: a `NewFile` with its name, its ending and what is in
an empty one. The New menu of the Files panel lists it and asks for the name.

**A preset** of the Add menu: a line in `presets!` in `entities.rs`.

Rules for code that writes files: a file is written whole or not at all
(`settings::write_file`), one that another program changed is never written
over without a question, and what the editor doesn't know in it stays.

Two rules for code that draws:

- What needs the dock or another command waits: `editor.request(..)` does it
  after the frame.
- Nothing that takes long runs on the window's thread. Give it a thread and
  a channel, look at the channel in `Editor::update`, and call
  `ctx.request_repaint()` from the thread. The window sleeps when nothing
  changes: only ask for another frame while something moves.

### Something scripts and agents can ask for

What a menu does they can run already, by the command's id. A method is for
what needs values or gives an answer. It registers itself from its file in
`outside/`:

```rust,ignore
inventory::submit! {
    Method::new(
        "editor.rename",
        Does::Changes,
        &["entity", "name"],
        "Gives an entity another name.",
        |editor, params| {
            let id = params::entity(editor, params, "entity")?;
            let name = params::needed_text(params, "name")?;
            // ... doc.edit("Rename", ..) as anywhere else
            Ok(json!({ "entity": id, "name": name }))
        },
    )
}
```

A name that isn't in the list of parameters is refused with what was probably
meant. `Does::Changes` puts everything the method does into one step, and into
that of the batch if there is one; if it returns an error, nothing was changed.

## The game's own components

The editor never loads the game's code. It builds the project and runs it
once with `PONKO_COMPONENTS=<file>`; the engine writes the JSON Schema and
the default value of every reflected component there and quits.
`Catalog::add` takes the file in, and the inspector and "Add component" then
know them as they know `Sprite`. The list is kept with the project's
settings, so they are there at once the next time, and it is read again
after each build.

A component gets there by deriving `Component`, `Serialize` and
`Deserialize`. With a `Default` it can be added with one click.

The engine's own components are those of the editor's engine, which is built
with everything. What a project's engine lacks is found out from the features
in its `Cargo.toml` (`ponko::reflect::feature_of`), and adding such a
component switches its feature on.

Until the project has been built once, its components are shown by their
values alone (`schema::guess`).

## The running game

Building and playing are apart. `cargo.rs` builds the project whenever its
code changes (`cargo build`, with the folder, features and profile that a
terminal uses, so neither makes the other build again); its messages come as
JSON and become `Problem`s with a place and maybe a safe change
(`problems.rs`). Play starts the program at once if nothing it was made from
has changed since, and else when the build is done. A game that runs goes on
until the new one can start. Nothing is saved for Play: levels with unsaved
changes are written to `target/ponko-editor/edits`, where the game looks
first.

With **Change Code While It Runs** on, the program is another one: `ponko_cli::hot`
builds it with `dx`, and gives it the patches while it runs (`Changing` in
`runner.rs`). Cargo builds as usual only when a change doesn't compile, for its
Problems.

The game gets:

| Variable | What for |
|---|---|
| `PONKO_LEVEL` | The level in front, for the game to load first |
| `PONKO_EDITS` | The folder with the levels that aren't saved |
| `PONKO_CONTROL=1` | Opens the engine's control endpoint |
| `PONKO_INSTANCES_DIR` | Where the endpoint writes its address and token |
| `PONKO_PLAY_KEYS=1` | F7, F8 and F10 work while the game has the keyboard, and Alt with a click picks |
| `PONKO_END_WITH_STDIN=1` | The game ends with the editor, which holds the other end of its standard input |
| `PONKO_MESSAGE_LEVELS=1` | What the engine says begins with how bad it is, for the Log |
| `PONKO_SHOWN_BY` | The game has no window: it sends its pictures to the Game tab |
| `PONKO_HOT` | Where a game that takes changed code gets it |
| `PONKO_WINDOW_PLACE`, `PONKO_DATA_DIR`, `PONKO_NET_LINK` | For several players: windows side by side, saves of their own, a bad connection |

`runner.rs` has a thread for the build and one for each game; the editor takes
in what they report once a frame (`playing.rs`). A game is paused, stepped and
asked through the endpoint (`remote.rs`; [the
guide](https://ponko.dev/guide/control.html) lists the requests). It is
another process: when it crashes, the Log panel shows the panic with the line
in the project, and nothing it does changes the level. One that doesn't end
when it is asked is ended after two seconds. A game that was started elsewhere
(`elsewhere.rs`) has the same thread, without a process or pictures, and is
let go of instead of ended.

A game in the Game tab talks to `ponko::shown`: it draws into one of four
pictures (textures both programs have on macOS, else a file in memory), and
draws the next one once the editor began a frame, so that it is never more than
a frame old. The system's events go to `Router` before egui sees them
(`First` in `main.rs`), and what the game takes never gets to the interface.
`bench:game` (below) says how long both take; with the step
`env:PONKO_SHOWN_COPY=1` before Play, for the way that isn't macOS's.

While the Running page is shown, the game's thread asks `live.look` ten times a
second, only for the rows in sight, the entity in the inspector and the watched
numbers (`Sight`). Values changed there go to the game alone. `Running::changes`
has each with what it was, until `Editor::keep` writes it into the level or
prefab it is from, or `left` has shown it after the game. The other way,
`level_into_game` compares the level with what the game was last told
whenever its revision changes, and sends the values that are different. An
entity in the level has the same id in the game.

## Looking at a change

`--shot` draws the editor into a PNG, without a window or sound, after
doing some steps:

```sh
PONKO_CONFIG_DIR=target/shots cargo run -p ponko_editor -- my-game \
  --open levels/main.json --shot target/shots/a.png --size 1600x1000 \
  --do "select:Player; run:entity.frame; palette:dup"
```

The steps are listed at the top of `shot.rs`; `bench:pan` says how long a
frame takes, `bench:game` how fast and how late the pictures of the running game are, and `idle` whether a still window sleeps. Look at it in both themes
(`theme:light`) and at 1280x800 before you call something done.

What makes it look like one program: colours, spacing and type sizes come
from `theme.rs` by name, never as numbers; one accent colour, for what is
selected or the one main action; an empty panel says what to do next
(`widgets::empty`); questions are asked in place (`Leaving`), not in a
dialog.

## Fonts

Inter (SIL Open Font License) and Phosphor (MIT) are in `assets/fonts` with
their licences.
