# The editor

> **Maturity: [experimental](maturity.md).** Game: none. Tests: the unit tests
> of `crates/ponko_editor`, without a window. Platforms: no
> recorded run. Graphics: no recorded run. Missing: a game built with it, and
> recorded runs on Linux, macOS and Windows.

The editor is a program of its own that opens, edits and plays 2D and 3D
levels. It is still being built.

```sh
ponko editor                 # the start page: new projects and recent ones
ponko editor games/yard      # the project in that folder
```

![A level in the editor](images/new-editor.jpg)

The level is in the middle, its entities are on the left, the components of
the selected ones on the right, and the project's files and the game's output
at the bottom. Panels can be dragged to another place, onto each other as
tabs, or out as windows. **Command+P** (Ctrl+P on Windows and Linux)
finds files, entities and every command by name, and shows its shortcut.

The game isn't running while you edit. **Play** builds and starts it as a
program of its own, with the level as it is on the screen, saved or not. It is
shown in the **Game** tab, beside the level.

Nothing is lost when something goes wrong: unsaved levels are kept every few
seconds, and offered when you open them again.

## Looking around

| | 2D | 3D |
|---|---|---|
| Mouse | Drag with the middle or right button, or hold Space and drag, to move; the wheel zooms at the pointer | Drag with the right button to look around, and fly with W A S D, Q and E meanwhile; Alt and the left button to go around; the middle button to slide, with Shift to go around; the wheel to go closer |
| Trackpad | Two fingers to move, pinch to zoom | Two fingers to go around, with Shift to slide, pinch to go closer |

**F** shows the selection, **Shift+F** follows it, **Home** shows everything.
A click on an axis of the cross in the corner looks along it.

In 3D the cube beside **Look** opens the rooms: the ceilings and walls between
you and a room aren't drawn, and a click goes through them. The light stays as
it is with them. Fly into a room and it closes around you; what is selected is
always there. On a terrain houses stay closed, so that you see them as they
are; select something in a room, or fly in, to see that room. A thing is left
out whole, so a house that is one model keeps its roof. The pictures of levels
in **Files** are taken like this too, with more light if a level is dark.

## Settings and keys

**Command+,** (Ctrl+,) opens the settings: they are yours, for all your games.

- **Keys** lists every key the editor reacts to. Find one by what it does, or
  press **By key** and then the key itself. A click on a key has the next one
  you press take its place. If two things have the same key, both say so, and
  **Only here** takes it from the other.
- **Keys like** has sets that move the view and the tools as Godot, Unity or
  Blender do. Keys you changed yourself stay as you made them.
- **Code** is the program that errors and components open in.
- **Mouse and trackpad** has the speed of flying, scrolling the other way
  round, and whether the middle button slides or turns the view in 3D.
- **General** has the theme, the size of everything, and how often unsaved
  work is put aside. It also lets [scripts and agents](#scripts-and-agents) in.

**?** in a level shows the keys of the tool in use.

## Selecting

- A click takes what is drawn under the pointer. Clicking again in the same
  place takes what is behind it.
- Alt and a right click list everything under the pointer.
- A drag on empty space draws a rectangle: to the right it takes what is
  fully inside, to the left everything it touches. Shift adds, Command (Ctrl)
  removes.
- **H** hides the selection and **L** locks it, so that clicks go through.
  This is your own view: it is never part of the level.

A [prefab](scenes.md) is one thing here, whatever it is made of.

## The hierarchy

The list on the left has every entity of the level, in the order of the file.

- **Drag** entities between two rows to put them there, or onto a row to hang
  them off it. They stay where they are in the world; with Alt they keep
  their numbers instead.
- **Group** puts the selection under a new entity, **New Folder** into a
  folder. A folder only tidies the list: the game knows nothing of it.
- The **eye** and the **padlock** hide and lock in your own view. Drag down
  the column for many; Alt and a click shows that one only.
- **Hide or Show in the Game** and **Switch Off or On in the Game** are part
  of the level. Such entities are grey, with a mark that switches them back.
- A right click on the level offers what can be added there: solid ground, a
  falling box, a character, a trigger area, the project's prefabs.

The search above the list takes words from names and components, and:

| | Finds |
|---|---|
| `has:Light` | What has that component |
| `uses:crab.png` | What uses that file |
| `is:prefab`, `is:hidden`, `is:off`, `is:locked` | Prefabs, and what is hidden, switched off or locked |
| `missing` | What names a file that isn't there |

**Command+A** (Ctrl+A) with the pointer over the list selects everything found.

## Going back

**Undo** and **Redo** in the Edit menu say what they will do: *Undo Move Crab*.
**History** in the View menu opens a panel with every step made in the level,
the newest at the bottom. A click on one goes there, back or forwards; steps
that were undone are grey. The step that is in the file has a disk beside it,
and what a step changed lights up in the view while the pointer is on it.

Changing something else drops the grey steps. **Keep as a Copy**, on a grey
step or in the menu of any, first makes a level of its own of how it was then.

## The inspector

The panel on the right shows what the selection is made of. A dot marks what
is other than the default, or than its [prefab](scenes.md); a click on it
puts that back. Hold the pointer over a name to read what the field does, and
click it with the right button to copy, paste or reset it, or to keep it at the
top.

Numbers take sums: `3*4`, `90/2`, `+1` or `*2` on what is there, `=-1` for
exactly that. Drag them to change them, with Shift ten times finer.

**Prefabs** say how many changes this one has. The list behind that shows each
with what the prefab says, and takes it back. A component you remove here is
left out of this one only, and can be brought back.

### New components

What a thing does is written in Rust, in a component and a system
([Key concepts](key-concepts.md)). To begin one, click **Add component**, type
a name nobody has yet, and pick **New component**. A form asks for its fields.
A field can hold a number, a text or a color, or name a picture, a sound, a prefab
or a level, which you pick from a list.
**Create** then

- writes `src/patrol.rs` with the component, and a system that runs for each
  thing that has one,
- adds the two lines to `src/lib.rs` that make it part of the game,
- puts the component on what is selected, with the values from the form,
- opens the file in your code editor at the line to go on with, and builds.

Fields added later are written in the code. **Open the Code**, in the menu of
every component of the game, or a double click on its name, leads there. If
the editor finds no code editor, it asks which program to use. The list in the
**Log** panel changes that later.

If your project isn't laid out like one from `ponko new`, no file of yours is
changed: the form shows the lines to add.

### Many at once

Select several things, and what you change changes in all of them, as one step
for Undo.

- What differs shows as **—**, and stays as it is until you touch it. Type a
  value and all get it. Drag it, or type `+1`, `-1`, `*2` or `/2`, and each one
  goes on from its own.
- **Spread**, with a right click on a number, goes from the first to the last
  in even steps, or gives each a random one.
- Components only some of them have are listed at the bottom. A click goes on
  with those.
- If one of them can't take the value, nothing changes, and the panel says
  which it was.

**Select Similar** (Command+Shift+L, Ctrl+Shift+L) finds what is like the thing
selected last: from the same prefab, with the same name but for its number,
or with the same picture. A right click in the hierarchy lists all the ways.

### Copying values

The menu of a component copies the whole component, the menu of a field one
value. Command and a click (Ctrl) on the names picks several fields to copy
together. Paste them with any number of things selected.

### Comparing two things

The **padlock** keeps the panel on what it shows while you select something
else, for example to drag it from the hierarchy into a field. **View > New
Inspector** opens a second panel, locked on the selection. Fields that differ
between the two are tinted.

## Moving, turning, scaling

**W**, **E** and **R** choose the tool. Drag an arrow to go along one axis, a
square for two, the middle for every way. In 2D things can be dragged as they
are, and the scale tool has a frame with handles; outside of its corners it
turns.

In the middle of a drag:

| Key | Does |
|---|---|
| X, Y, Z | Keeps to that axis; the same key again to the thing's own axis, and once more lets go |
| Shift+X, Y, Z | Keeps out of that axis |
| `2.5`, `-90`, `3*4` | Exactly that far, in the level's units, degrees or times the size; Enter takes it |
| Command (Ctrl) | Turns the steps off, or on if they are off |
| Shift | Ten times finer |
| Escape | Puts everything back |

- **Alt and drag** leaves the thing where it is and drags a copy.
  **Shift+D** makes one more copy, as far on: a fence, a stair.
- **Hold V** and drag a corner onto a corner of something else: they meet
  exactly.
- **Stand on What Is Below** (the button beside the steps, 3D) has what you
  drag stand on whatever is under the pointer. **End** drops the selection
  onto what is below it.
- In 2D, lines show when edges, middles or gaps match those of other things.
  **Arrange** puts several in line with the one selected last.
- The **arrow keys** move by a pixel in 2D and a step in 3D, with Shift ten.
  Click in the view first: elsewhere they walk through the list they are in.

**X** switches the handles between the world's axes and the thing's own.
**Z** has several things turn and grow about their middle, or each about its
own point.

Every drag is one step for **Undo**, however many things it moved.

### Sizes and the ruler

**Size**, under the scale in the inspector, is how large a picture or model is
in the world: in pixels in 2D, in metres in 3D. Type another number and the
scale follows; with the chain beside it the proportions stay. A model from the
web that comes out a hundred metres high gets a button that makes it as tall
as a person.

While you scale something its size shows beside the mouse. With several things
selected, the line at the bottom has the size of all of them together.

The **Ruler** (**M**) measures from one point to another: drag. It catches
corners and edges, and straight across a gap; hold Command (Ctrl) to have it
let go. It shows the distance, how far that is along each axis, and the angle.
Escape puts it away, and nothing of it stays in the level.

### Shapes and reach

Select one thing, and what it reaches is drawn as thin lines with dots to drag:
the sides of a collider, the range and the cone of a light, how far a sound
carries, where particles begin, the path of a platform, the limits of a joint.

- The number shows beside the mouse and can be typed. **Shift** keeps the
  proportions, **Alt** the middle.
- A click on the line of a polygon or a path adds a point, **Delete** takes
  the clicked one away.
- **Fit**, at the top of a collider in the inspector, makes it as large as the
  picture or model. The icons beside it do so as a box, a circle, a capsule,
  a cylinder (in 3D) or an outline.
- With nothing selected, the camera the level starts with can be dragged, and
  a small picture shows what it sees. **View > Start the Game from This View**
  puts it where you look from.

Fields of your own components get dots with
[`#[field(handle = "..")]`](reflection.md).

### In front and behind

In 2D the **z** of a sprite says what is drawn over what. You need not type it:

- **Page Up** and **Page Down** bring the selection past the next thing it
  overlaps, with **Shift** past everything. Several things, and the parts of a
  prefab, keep their order among each other.
- What you drag into the view lands in front of what it is dropped on.
- The **Layers** panel lists everything from front to back. Drag a row to
  another place, or onto a layer.

**Add layers** there makes Background, Ground, Things and Front. A layer is a
name for a range of z: hide or lock all in it with the eye and the padlock,
and click it to have new things go there. The names are kept in
[`project.json`](project.md), for all levels.

## Painting tiles

**Add > Tilemap** asks for a picture with tiles, and you paint right away.
The size of the tiles is seen in the picture; if it is wrong, change it with
the scissors above the tiles. Dropping a picture onto the empty **Tiles**
panel does the same. Select a map later and press **Tab**, or double click it;
**Esc** ends painting.

![Painting a level](images/new-editor-tiles.jpg)

| Key | |
|---|---|
| **B** **R** **L** **F** **E** | brush, rectangle, line, fill, eraser |
| **S** | select cells: drag what is selected, with **Alt** a copy of it; copy, cut and paste also into other layers and maps; **W** takes equal tiles that touch |
| right click | picks the tile under the pointer, a drag picks several as a stamp |
| **Shift** click | a line from the last tile |
| **Ctrl+Shift** drag | a rectangle, with any tool |
| **X** **Y** **Z** | flip and turn |
| **D** | paints any of the chosen tiles, by chance |
| **Ctrl+1** to **9** | keep what you paint with, **1** to **9** take it again |
| **Ctrl** with a terrain | changes only that cell |
| **Alt** wheel | the next layer; **H** shows the others as clear as this one |

(**Cmd** instead of **Ctrl** on a Mac.) From press to release is one step for
**Undo**.

A new map has no edge: it grows where you paint. If a map should have one,
set it in the menu above the layers. A fill that nothing stops ends at what is
painted and what you see.

Select tiles in the panel to say what they are: **Solid**, **One-Way** (to
jump through from below), a slope or a shape you draw, how often chance takes
them, an animation, a class and properties for your code. It holds for every
such tile in every map, and in a running game at once, as does what you paint
([lockstep](lockstep.md) games aside).

### Isometric maps and hexagons

A picture with diamonds or hexagons starts a map of that shape. The editor
looks at the tiles, and at names such as `iso` or `hex`. If it guessed wrong,
the menu above the layers has the **Shape** of the cells and their size;
hexagons there stand on a corner or lie on a side. Brush, rectangle, line,
fill and selection follow the shape, and **Z** turns a tile on hexagons by a
sixth. Tiles higher than their cell are drawn from the back to the front.
Terrains, below, are for squares and isometric maps.

![Painting on hexagons](images/new-editor-hexagons.jpg)

### Ground whose borders come by themselves

Press **New Terrain** above the tiles. The editor looks at the picture and
says what it saw: sheets of 47 tiles with sides and corners, 16 tiles that
join at their sides, or grounds that blend, such as grass, sand and water, in
whatever order the tiles are. Choose some tiles first to have only those
looked at. If there are two grounds with borders of their own, like earth and
below it water, each becomes a terrain. For a ground of RPG Maker choose its two by three tiles and press
**From an RPG Maker Block**.

![Grass, sand and water](images/new-editor-terrain.jpg)

The small field below shows how it comes out, and you can paint in it. If
something is wrong, paint on the tiles above where the ground is, up to the
border it goes on over; the right button takes marks away. As long as the bar
above them says **Marking the tiles of**, a drag there marks; **Done** or
**Escape** lets you choose tiles again. Tiles that are missing are listed.

Then pick the terrain and paint with any tool. The borders around change with
it, the same shape always gets the same tiles, and between two grounds that
have no tile together comes the one that goes with both. **Ctrl** changes only
the cell under the pointer. A tile you put by hand stays until something
beside it changes. Where no tile fits, the nearest is taken and gets a mark.

**Decorations** are tiles that come on a terrain by chance, as flowers do:
choose their tiles, press **New Decoration**, and say how often they come and
what has to be around. They are on a layer of their own and follow what you
paint. What you put on that layer by hand stays.

### Pictures and files

When a picture gets more rows, its new tiles are taken in and what is painted
stays. In the menu for the steps of moving, **As Large as a Tile** has things
move from tile to tile; hold **V** to put a corner on the corner of a tile.

Maps are files of [Tiled](https://www.mapeditor.org), `.tmj` and `.tsj`, and
can be changed there too. What the editor doesn't know in them stays as it
is. A map in Tiled's older `.tmx` can be shown, and painted after a click on
**Make a Copy to Paint**. LDtk maps are shown and changed in LDtk.
[Levels from Tiled and LDtk](tiles.md#levels-from-tiled-and-ldtk) says what
the engine makes of a map.

## Paths

A guard's beat, a train's track, the lane of a tower defence game: **Add > Path**
(or `C`) and click where it goes. `Enter`, a double click or `Esc` ends it, a
click on the first point closes it. It works the same in 2D and in 3D, where the
points lie on what is under the pointer.

![A closed path around a lake, with arrows that show which way it goes](images/new-editor-path.jpg)

While you draw:

| | |
|---|---|
| Click | One more point, on the grid or on the corner of something |
| Drag | Moves the point you just made; with **Handles** it bends the line there |
| `Shift` | Straight across, up, or half between |
| `1` `2` `3` | Straight lines, a smooth curve, or a curve with handles |
| `O` | Closed, or open |
| `Backspace` | Takes the last point back |

Later, select the path and drag its points, or click its line for one more.
`Delete` takes out the point you clicked last. With handles, drag their ends:
both sides stay in line, and with `Alt` you bend one alone. `Alt` and a drag at a
point without handles pulls some out of it. `Tab` draws on at the end.

To send something along, select it and add the component **Path Follower**. It
takes the path nearest to it; choose another one there, how fast it goes, whether
it turns along, and what it does at the end. [Paths](paths.md) has the rest, for
your own code too.

## Blocks

Rooms to walk in, without a model: in a 3D level press `B` and build with blocks,
or take **Add > Block Map**. The panel **Blocks** has the grey ones, which every
project comes with: cubes, floors, ramps, stairs, walls, doors and windows.

![A house of two storeys, built of grey blocks](images/new-editor-blocks.jpg)

The quickest way to a house: `3` and drag a room, then pick a door and click a
wall. The wall gives way to it. Walls between two rooms are shared, and stairs
set against a wall leave it standing.

| | |
|---|---|
| `1` | Brush: click, or draw a line of blocks |
| `2` | Rectangle |
| `3` | Room: a floor with walls around |
| `4` | Fill, up to the walls |
| `5` | Eraser; `⌘` (`Ctrl`) makes one of the brush, the rectangle and the fill |
| `R` | Turns the block |
| `E` `Q` | One level up, or down |
| `H` | Hides what is above the level, to see inside |
| Right click | Goes on with the block under the pointer |
| `Shift` | Straight lines and squares; with a click, in place of the block itself |

Blocks go next to or on top of what you point at. `Esc` ends building, and with
the blocks selected `Tab` goes on.

Put in a **Character** and press **Play** to walk through:
[Block maps](blocks.md#walking-through-it) has the few lines of code for that.
Later choose a model file of your own above the blocks: its objects take the
places of the grey blocks with the same names, and the level stays as it is.

## Terrain

Hills, coasts and valleys are shaped with brushes: in a 3D level press `T`, or
select a terrain and press `Tab`. In a level without ground the panel
**Terrain** makes some: flat, hills, an island, or from a picture of heights
(a 16-bit PNG, or the RAW file other terrain programs write). It comes with
grass, and with rock, sand and snow that find their places by themselves. The
ring lies on the ground and shows how far the brush reaches; from the inner ring
on it fades out.

| | |
|---|---|
| `1` | Raise. The longer you hold, the higher it gets; with `Shift` lower |
| `2` | Flatten, to the height where you begin, or one you type |
| `3` | Ramp: drag from one end to the other, or click both. The wheel sets how wide it is |
| `4` | Smooth |
| `5` | Rough: uneven, as weather makes it |
| `6` | Stamp a mountain, a crater, a plateau, a dune, a canyon or a picture of yours: press, drag it to its place, turn it with the wheel. With `Shift` it goes into the ground |
| `7` | Paint the chosen layer; with `Shift` take paint away |
| `8` | Holes, for the way into a cave: nothing is drawn there, and one falls through. `Shift` closes them |
| `⌘` (`Ctrl`) | Smooths, with any of them |
| `[` `]` | The size; with `Shift` how strong it is |
| Right click | Takes the height there to flatten to, or the layer there to paint |

**Natural** in the panel is how uneven a hill gets: at 0 it is as round as a
dome. One stroke is one step to undo. The ground is saved with the level, in the
terrain's own files. Its heights are a 16-bit PNG: open it in another program,
and what you save there comes back in.

What stands on the ground goes up and down with it: trees, houses, lamps. The
tree in the bar turns that off.

The **layers** are pictures that repeat: grass, rock, sand. The first covers
everything, the others lie over it where you paint them, or by themselves: with
**Steeper than** 40° rock comes out of every cliff while you shape it, with
**Lower than** 1 m there is sand along the water. Where you painted by hand the
rules leave the ground alone, until you take the paint away.

A **+** at every edge makes more ground there, which goes on with the heights and
the paint of what it touches. Terrains of the same size and detail that lie side
by side are shaped as one: a stroke goes on over the edge, without a seam.

## Scatter

`Y` paints forests, rocks and plants over the ground, as does `Tab` with a scatter
selected. The panel **Scatter** begins one: trees, rocks or plants, with models and
prefabs of the project that sound like it. Drag others onto the panel, and say
how often each comes. For a whole meadow add the component [Grass](grass.md) to
the terrain instead.

| | |
|---|---|
| drag | paints: it grows as dense as **Density** says |
| **Shift** and drag | erases, for a clearing |
| `[` and `]` | make the brush smaller and larger, with **Shift** thinner and denser |
| `2` | single pieces: a click puts the chosen one, a drag moves one |
| the wheel, meanwhile | turns the piece, with **Shift** it grows |
| **Shift** and click, or **Delete** | takes the piece away |
| right click | chooses the kind under the pointer |
| `1` | paints again |

A stroke is one step to undo. What you paint is only how dense it is; where each
tree stands follows from the **Rules**, which you can change at any time: how far
apart, how steep the ground may be, on which of its layers, how large. The trees
follow while you shape the ground, and [paths](#paths) and roads keep their way
free. What you put, moved or took away by hand stays as it is when the rules
change.

A stroke that begins on a model paints on models: moss on a rock, a garden on a
roof. It keeps the heights that the model has then, so paint again after you move it.

The pieces are no entities: a forest is one line in the hierarchy, however many
trees it has. A click on one of them selects it, and `F` shows all of it.
[The game](terrain.md#forests-rocks-and-grass) can ask for the pieces near a place and
fell a tree, and a save remembers that.

## Light and sky

With nothing selected, the inspector shows the level itself. In 3D, pick a
look under **Light and Sky** to begin with, such as **Evening**, and change
from there what you like: sun, sky, fog, weather and picture. The view shows
it as the game will. A dot marks what is different from the look, and a click
on it takes that back.

- Drag the sun in its dial, or press **O** and drag anywhere in the view.
- The dots beside the title copy the light to paste into another level, put it
  back, or **Save as a Look**: a file in `looks/` that several levels can use.
  **Give Changes** puts what you changed in one level into that file, for all.
- **Baked Light** works out how light goes on from wall to wall and keeps it in
  a file beside the level, for [weak machines and the browser](3d-bake.md#bake-a-level).
  **Bake the light** takes a moment and says how long; when the level changed
  since, it says so, and **Bake again** brings it up to date. **Up to quality**
  keeps it for the graphics qualities that have no better light.
- **Camera at Start** is what the player sees first. **Use this view** takes
  it from the view.

In 2D it is the background, the light, where the camera starts, and the edges
it never shows past. [Light and sky of a level](looks.md) has what is written
in the file.

## Materials

A [material](materials.md) says what a surface looks like. Open one from the
**Files** panel: the picture shows it on a ball, a box or a model of your game,
and the settings beside it change it there and in the level at once. It is
saved by itself, and **Undo** takes a change back.

- **From images**: select those of a downloaded set, or one of them, and choose
  **Make a Material** in their menu. Each image goes where its name says: color,
  bumps, roughness. Images dropped on the picture do the same.
- **From a model**: **Make Materials of It** in its menu writes the ones the
  model came with as files. **Entity > Make Its Own Materials** also puts them on
  the selected thing. The model's file stays as it is.
- **New Material Based on It** makes a variant, such as wet stone: it is like the
  other one but for what you change, which has a dot.

Drag a material onto something in the view to put it there; with **Shift**, onto
all its parts.
With several things selected, a drop on one of them paints them all: the walls of
a whole room at once.

## Effects

Fire, smoke, sparks, rain, snow, magic, dust, an explosion, confetti: **New >
Effect** in the **Files** panel shows them moving, and the one you click is where
yours starts. **Add > Ready Effect** in a level puts one right there instead.

![A campfire in the making](images/new-editor-effects.jpg)

An effect is made of a few emitters, such as flames, sparks and smoke, that hang
off one entity. Select an emitter to change it: what gives off particles, and how
far and how wide, is dragged in the view, and everything else is in the
inspector, in groups. The eye in the hierarchy hides one, and **Alt+H** shows it
alone. Every change is seen at once.

The bar under the particles plays them like a clip:

- **Space** begins again. Drag the line to stop at any moment and look at it;
  a change made there shows that same moment.
- **1×** plays at half or a quarter of the speed, and the arrows beside it begin
  again when it is over or every so many seconds.
- The path moves the effect with the mouse or in a circle: that is how the trail
  of a torch or a missile looks.
- The dice throw other chances. Without them, every run looks the same, so that
  you see what your change did.
- The number says how many particles there are, of the most there can be. It turns
  yellow when that limit leaves some out.

When nothing can be seen, a line over the bar says why: no size, transparent
colors, a file that is missing, or that it is outside of the view.

An effect file is a [prefab](scenes.md) of emitters. Drag it into a level, hang it
off a torch in another prefab, or play it once from code:

```rust,no_run
# use ponko::prelude::*;
# fn hit(ctx: &mut Ctx, at: Vec3) {
ctx.play_effect("effects/hit.json", at);
# }
```

A game that runs plays it the new way as soon as it is saved.

## Animation graphs

An animation graph says which clip of a character plays when: standing, walking,
running, jumping. Right-click a model in the **Files** panel and choose **Make
Animation Graph**, or press **Animation Graph** beside the clips on the model's
page.

![A character that stands, walks, runs and jumps](images/new-editor-graph.jpg)

It starts from a ready arrangement: one that only stands and walks, one that walks,
runs and jumps, one that aims and walks sideways, one that uses its arms while its
legs go on. The editor guesses which clip is which from their names; put right
what it got wrong, and **Begin with It**. The character stands beside the graph and
moves by it: drag **speed** up and it walks, then runs; press **jump** and it jumps.

- A box is a **state**, an arrow a **transition**. Drag a clip from the list into
  the empty space for a new state, or onto a state to mix the two by a value. Drag
  from the edge of a state to another one for a transition.
- Click an arrow to say when it is taken, in sentences: "speed is over 0.1", "jump
  happens". The two clips are bars there; drag them to say how long one goes over
  into the other.
- The state that plays is lit, and so is the way it takes. A double click on a state
  goes there. While the game runs and you look at such a character, it is the one in
  the game that is lit.
- **Values** that say "How fast it goes" or "Whether it stands on something" follow
  the character by themselves. The code sets the others:
  `anim.set("armed", true)`, `anim.fire("wave")`.
- A **layer** plays over the rest on a part of the body: reloading while running.
- A yellow mark is on what can't work: a clip that the character doesn't have (after
  a new export, with the one that is likely meant), a state that nothing leads to, a
  transition that never comes.
- States are copied with their transitions, also into another graph. **F** shows all
  of them, and the magnifying glass finds one.

**Put into the Level** puts the character there, moved by its graph; dragging the
file into the view does the same. The graph inside the file of a
[2D skeleton](skeleton2d.md#blending-and-the-state-machine) opens in the same page.
For the code, see [Its graph](3d-animation.md#its-graph).

## Animations and cutscenes

A door that opens with a creak, a lamp that flickers, a lift, a whole cutscene: the
**Animation** panel under the view makes them out of keys, which say what a value is
at a moment.

![A gate that opens, with its sounds and a caption](images/new-editor-animation.jpg)

Select what is to move, give the animation a name and press **New Animation**. It
records at once, with a red line around the view:

1. Drag the cursor on the ruler to half a second.
2. Move, turn or change anything: the entity itself, what hangs off it, a light, a
   color, any field of the inspector, also of your own components. Each becomes a
   key at the cursor, and a first key keeps what it was before.
3. Press the red button to stop recording, and play it. In the panel, **Space** does
   that, and the arrow keys move the cursor: up and down from key to key.

The level stays as it is: what you see at the cursor is only shown, never saved into
the level, and has no place in its undo. Closing the animation shows the level as
it was.

- **When it plays** is chosen on the right: as soon as it is there, when something
  touches it, forward and back like a sliding door, when somebody uses it, or when
  the code says so. That menu has the line of code to copy.
- **Add** has everything that can have a row: values, sounds, captions, clips of a
  character, the camera, events for the code, and other animations. Sounds and
  animations can also be dragged in from the **Files** panel.
- Drag keys to move them, with **Alt** to copy, or around them to pick several; the
  line above those stretches them. They stick to round times and to each other;
  **Ctrl** or **Cmd** turns that around for a drag. The usual keys copy, paste,
  duplicate and delete.
- A picked key is in the inspector: its time, its value, and the curve to the next
  key, with handles to drag. The wave in the bar shows all values as lines.
- While an animation is open, the fields of the inspector have a small diamond: a
  click puts a key on it, or takes it away. **K** keys what is selected.
- Without recording, a value that has keys can be tried out. It goes back when the
  cursor moves, unless you press **K**.
- When something was renamed or is gone, its rows are grey. Select what it is now
  and click **find…**, or drag it there from the hierarchy.

One animation can be used by many: drag its file onto something else in the view.
Each plays it from where it stands, and in a prefab every instance has it.

### A cutscene

With nothing selected, the panel offers **New Cutscene**: an entity of its own that
moves the others. **Add > Camera** makes a row of places for the camera. Pick one,
and the inspector asks **From** which entity it looks: one with a **Camera Shot**, or
any other. **Blend** is how long the camera takes to get there; with 0 it cuts. The
picture in the corner of the view shows what the camera sees at the cursor, with the
captions.

`ctx.world.skip_timeline(it, "intro")` ends it as if it had played, for a player who
has seen it. The chapter on [timelines](timelines.md) has the file and the code.

## Shaders

A shader is a small program that says how a surface, a sprite or the whole picture
looks: water, a crate that dissolves, a flag in the wind. Choose **New ▸ Shader** in
the **Files** panel and take one of the ready ones. It does something at once, and its
code says line by line how.

![A shader that dissolves a crate, with its values](images/new-editor-shader.jpg)

- The picture follows a moment after the last key. What it is shown on is chosen
  above it: a ball, a box, water with a shore, a cloth, an image or a model of the
  project.
- **Errors** stand under their line, in words. Until they are put right, the picture
  stays as it was, with a red corner.
- **Values** are the numbers, colors and images that each material can set for itself.
  **+ Value** writes the line that declares one:
  `var<private> amount: f32 = 0.5; // value 0 to 1`. The slider under the picture
  changes the default in the code. See [Values with names](3d-shaders.md#values-with-names).
- **Show as a Color**, for the word at the cursor, paints that value on the model,
  for a number from black to white. It is how one looks for a mistake.
- While you type, the functions and inputs of the engine are offered with what they
  do. The line below the code explains the word at the cursor.
- A loop that never ends is stopped, and where that happened the picture is pink. The
  editor and what you haven't saved stay.
- What a browser or a phone can't do is said beside the values.

**Make a Material** makes a material file with the shader. Its page shows the values
under their names. When a value was renamed in the shader, the material keeps what it
had, marked as unused, and offers to have the new name take it over.

To write in another program, choose **Open in My Code Editor** in the menu with the
three dots; what is saved there is shown here.

## Menus

A title screen, a pause menu or a HUD is a [file](ui-files.md), and the editor
puts one together without typing it. **New > Menu** in the **Files** panel makes
one, and double-clicking any menu opens it. An empty one offers whole screens to
begin with: title, pause, options, HUD, dialogue, list.

![A title screen in the making](images/new-editor-menus.jpg)

The picture is drawn by the engine, in a window of the size chosen above it.
While it is in front, the hierarchy shows what is in the menu, with everything
that can be put in under **Add**, and the inspector the settings of what is
picked.

- **Add** something by dragging it in, or press **A** and type what it is. Images
  and other menus can be dragged in from the files.
- **Drag** things to put them in another order or into another box: a line shows
  where they land. **Alt** drags a copy.
- **P** pins the picked thing to a corner, side or the middle of its box, or
  puts it back among the others. Dragging a pinned one offers the nearest place.
- **Drag an edge** for the size and double-click it to leave the size to what is
  inside. **Drag the space between** two things to make it larger. A number typed
  while you drag counts instead.
- **Double-click a text** to write in it. A new button is named after what it says,
  which is what the code asks for.
- A click picks what is in front, and another one the box around it.
  **Command+G** puts a row or a column around what is picked, and
  **Shift+Command+G** takes it away. **Alt** shows how far it is to the
  sides.
- Double-click another menu that is part of this one, or a list, to go into its
  file. **Escape** leads back.
- **Try It** (**F6**) lets you press, type and scroll as a player does, until
  **Escape**.

Hover, focus, pressed and disabled can be shown for what is picked, at the top of
the inspector. Without a selection it shows the settings of the menu, the example
values it is drawn with, and **For the Code**: the names that the game sets and
listens to, to copy.

The file stays as somebody wrote it: only what you changed is written anew, and
what the editor doesn't know is kept.

### On every screen

The buttons above the picture show the menu in other ways. In all of them it can
be edited, and all pictures follow while you drag.

![A menu on three screens at once](images/new-editor-sizes.jpg)

- **Sizes**: on several screens side by side. Choose which; one may have a size
  of your own. The choice is yours and isn't in the file.
- **Languages**: in every language of the [string tables](localization.md), in
  longer words, and from right to left. It also says which texts are in no table.
- **Controller**: where the arrow keys and a controller lead. Thin arrows are what
  the game finds by itself; drag one to another control to change it, and it is
  thick. The flag is what has the focus first and can be dragged, too. What is
  red is never reached. The arrow keys walk the same way. **Back to Automatic**
  is in the menu of the right button.

The eye beside them shows the menu with larger text, as a player may choose it,
and with other values: none at all, or 9,999,999 coins, very long names and 500
rows. The examples themselves are in the inspector; while the game runs, **Take
Them from the Game** fills them in with what it shows.

**Always** beside them says where changes go: into the menu, for every screen.
Its list has the menu's [rules](ui-layout.md#when-the-window-is-narrow) and new
ones: for a narrow window, an upright screen, fingers, a controller. Choose one,
and the menu is shown on a screen where it applies, with a coloured bar above it
that says when that is. Whatever you change now, by dragging or in the inspector,
goes into the rule and leaves the other screens alone. A line marks each value
that a rule changes, and a click on it takes the change back. **Done** goes back
to all screens. A rule never adds or deletes anything; do that under **Always**.

![A shop on an upright phone, with a rule chosen](images/new-editor-rules.jpg)

The line under the pictures says what a player would stumble over: text that is
cut, things under the camera, small letters, small buttons on a touch screen,
controls that a controller doesn't reach. Click it for the list, and a line of
the list to go there. **It's Fine** keeps in the file that something is
[meant to be so](ui-files.md#what-a-player-stumbles-over).

### Colours and styles

A [theme](ui-themes.md) says how all menus of the game look. Its page shows the
styles as the game draws them, each in all its states beside each other, and
below them the menus that have the style.

![A style in all its states](images/new-editor-theme.jpg)

- A style begins on a node. Give a button the colours it should have, then press
  the palette beside **Style** in the inspector: **Make a New Style** takes its
  look into the theme under a name, and **Put into the Style** changes the one
  that it has, for everything with it. In a game without a theme the first new
  style asks where the file goes.
- The colours at the top of the page have names. Drag in one, and every menu and
  the running game follow while the mouse is down. **+** adds one, such as
  *danger*. A colour of a node that is almost a named one is offered its name.
- The hierarchy has the styles, each below the one it is based on. The inspector
  has the values of the picked one. What it doesn't say itself is grey, with the
  colour or number it has then and who says it; the arrow beside it goes there.
- The number below a state is how much its text stands out. Below 4.5 (3 for
  large text) many can't read it, and it is marked.
- With a **Picture**, a style has a frame. Four lines on the picture itself are
  dragged to where its edge ends: that part keeps its size, as the small, the
  wide and the high box beside it show.
- Renaming or deleting a style or a colour changes all menus that use it, in one
  step to undo. Code that names it is listed first; the editor doesn't change it.

## Project settings

**File > Project Settings…** (**Ctrl+Alt+,**, on a Mac **⌥⌘,**) shows what counts for
the whole game: its title and icon, the first level, the window, physics,
languages, sound and what is in the download. Type a word to find a setting; it
may be the word of another engine, such as "vertical sync" or "main scene".

- What you change is written to [`assets/project.json`](project.md), and a
  running game takes on nearly all of it at once. What only counts at the next
  start says so.
- **Collision layers** are kinds of things, such as player, enemy and coin. Tick
  which of them touch. Give one another name there and it changes at every
  collider that is on it, after showing you where.
- **In a larger window** says whether a big screen shows more of the world or
  shows it larger. The sketch under it has three screens.
- **Your Own** has the settings of your game's own type, with their help and
  ranges: [Settings of your own](project.md#settings-of-your-own).
- If the game's code sets one of them, the page says to what: code has the last
  word.

## Controls

**File > Controls…** shows what the player can do and what is pressed for it.
It is written to `assets/input.json`, which the project settings name; code
asks for the [actions](actions.md) by name.

- **+ Action** asks for a name, such as "jump", and then listens: press the
  key, a button of a controller, or in the box a mouse button or the wheel.
  Press more to bind them all, and Esc to end. An action that goes two ways or
  all ways asks for each of them, or takes a stick.
- **Usual Sets** has what many games need, for the keyboard, a controller and
  fingers at once.
- **Try it on the page:** everything you hold lights up beside its action, and
  a stick shows where it is and how large its dead zone is. The game needn't
  run; one that does takes on each change at once.
- The **…** of a key has it held for a while, pressed twice or together with
  another. The numbers beside a stick, the mouse and the wheel are the dead
  zone and the sensitivity.
- Without a controller at hand, **Controller** shows a picture of one to choose
  a button from. Escape is in the list of **Keyboard**.
- A key that does two things in one group is marked at both. In different
  groups, such as "On foot" and "Menu", it is fine.
- Names that the code asks for and the file doesn't have are listed with their
  line, and an action that no line of the code names has a mark. That is a
  guess from the text of the code. After you rename an action, the page shows
  the lines with its old name.
- **… > Copy the Names as Code** gives a constant for each action.

Keys are bound by their place and shown as they are printed on your keyboard:
W A S D is Z Q S D on a French one.

## Playing

**Play** (**F5**) starts the game with the level that is open, saved or not. The menu beside it
has more: from where you look, **from the Beginning** as a player starts it, several players
at once.

If the game begins with a title menu, one line in its code has Play go straight to the open level:
[`.play_from(Screen::Playing)`](states.md#a-title-and-play-in-the-editor).

## The Game tab

![A game that runs in the Game tab](images/new-editor-game.jpg)

The game is another program than the editor, although you see it in there: a
crash or a game that hangs leaves the last picture with what happened, and the
editor goes on.

- A click into the picture gives the game the keyboard, the mouse and the
  controllers; an orange line around it says so. **Shift+Escape**, or a click
  beside it, takes them back. That also frees a mouse that the game caught.
- **F7** pauses, **F10** goes one tick on and **F8** stops, whoever has the
  keyboard. Stop brings back the level.
- The slider beside them goes [back in time](rewind.md), up to ten seconds: the
  game runs on from where you let go. Paused, **Shift+F10** goes one tick back.
- **As the tab** is the size of the game's screen: it can also be 1080p, 720p, a
  Steam Deck, a phone upright or across with what is cut out of its screen,
  4:3 or ultra wide. **Fit** shows all of it; **Pixels** shows each pixel as
  one of yours.
- **F9** fills the window with the game, and brings the editor back.
- The loudspeaker silences the game. The camera puts a picture of it into
  `screenshots/` of the project.
- With several players, their games are side by side, and the one you clicked
  into gets the keys.
- **Own window** has it in a window of its own, for a second screen. The project
  remembers it.

The number at the right is how many pictures come a second; with the pointer
over it, how long the game needs for one and how old what you see is: one
frame of the editor. To measure a game, use its own window.

## Changing the code while it runs

The flash beside **Play** takes the code you save into the running game: change
a speed, save, and the game goes on where it was with the new one. The Log says
which files went in. When a change doesn't fit what the game has in memory, such
as a new field of a component, the game starts again by itself, and the Log says
why. A mistake in the code is a Problem as always, and the game keeps the code it
has.

The first time, the editor asks to fetch a helper, and then builds the game once
more in a way that can be changed. It works for one player, and is as new as
`ponko run --hot`: [Changing code while the game runs](hot-patching.md) says what
can change, and that nobody has tried it on Windows and Linux.

## Looking into the running game

While a game started with **Play** runs, the hierarchy has two pages: **Level**
and **Running**. Running lists what is in the game now, first what the level
has, then what the game made, equal things together (`Bullet × 300`). The
inspector shows the values of what you click there. As long as the two show the
game and not the level, they have an orange frame.

![The running game in the hierarchy and the inspector](images/new-editor-running.jpg)

- **Pick** something in the game: hold **Alt** (Option on a Mac) and
  click it, or press the crosshair and click. The game pauses, and the inspector
  shows it. As long as the game is paused, a frame in the Game tab shows
  where it is.
- **Change** a value, and the game has it at once. Below it stand what it was
  and what it is, with **Keep in the level**, or in its prefab, which writes it
  there as a step you can undo, and **Undo**. When the game ends, a list shows
  everything you changed and haven't kept, to keep it or let it go.
- **Watch**, in the menu of a number, draws it over the last ten seconds.
- With nothing selected, the inspector shows the frames a second and which
  systems take the time, and switches on what the engine can draw over the
  game: colliders, paths, lights, bounds and links.
- Pause, one tick on, and slower or faster are above the list. With several
  players, so is whose game it is.

What you change in the level also goes into the game at once, as far as the
thing is still there: move a platform and it moves in the game. The chain above
the list switches that off. Things added to the level or deleted from it are in
the game from the next Play.

In a [lockstep](lockstep.md) game nothing can be changed: it would drive the
players apart. A client can't change what the server says; look into the
server's game for that.

### A game that was started elsewhere

A game doesn't have to be started by the editor to be looked into. Start it
yourself with `PONKO_CONTROL=1`, from a terminal or your code editor's
debugger:

```sh
PONKO_CONTROL=1 cargo run
```

Then use **Play > Look into a Game Started Elsewhere**, or choose it in the
menu beside **Play**, which lists all that run. It keeps its own window, and
what it prints stays in its terminal; everything above works as with **Play**.
The broken chain beside **Play** lets go of it: the game goes on. A game in a
browser is in the list too while `ponko-mcp --web-bridge` holds its tab, see
[the control endpoint](control.md#controlling-a-browser-tab). One on a phone
can't be reached: a game only listens on the device it runs on.

## Files

The **Files** panel shows the project's `assets/`. Drag a file into the view
or onto a field to use it, drop files from outside to copy them in, and press
**Space** for a large preview.

An image from the clipboard is pasted with **Ctrl+V**: into the folder under
the pointer, or into the view.

**F2** renames a file or folder, and dragging it onto a folder moves it.
Levels, prefabs, materials, maps, sprite sheets and `cook.json` name files by
their path, so the editor changes those too. It first shows what it is going
to change:

![Moving a folder that is in use](images/new-editor-move.jpg)

- Fields of your own components are changed when they are marked as a file
  (`x-ponko-asset` in their schema). Other text that looks like the file is
  listed with a box to tick.
- Code is never changed. The lines that name the file are listed, and a click
  opens them.
- **Undo** puts the files and everything that names them back.
- **Delete** moves files to the system's trash. If something still uses them,
  it says what, and can put another file in their place.

**Find Uses** (Alt+F12, or a right click) lists everything that names a file.

If a file was renamed outside of the editor, it is recognised by its content
and a bar offers to follow it. Nothing changes until you say so.

### What a file is meant to be

Select files and the inspector shows their settings: sharp or smooth, how
large, what bodies touch, how loud, and in a fold how they are packed. With
several selected a change is for all of them, and **Use for this folder** makes
it a rule for the files that come later. The files themselves are never
changed: the settings are in [`import.json`](import.md) beside them, which the
game reads too.

A double click opens a file in a tab:

- **An image**, with the point it hangs from to be dragged. As a **Sprite
  sheet** it is cut into frames; the wand guesses their size. Drag over the
  frames of a movement, type its name and press Enter, and it plays below.
  Drag the frames there into another order, set the speed, and click under one
  to say what the game is told at that moment.
- **A model**, beside a person of 1.8 m. Its clips play below: drag over a part
  of one to make a clip of it, and add events with the flag. Its objects,
  materials, clips and joints are listed in the inspector, each to be dragged
  into the view.
- **A sound**, with the marks of its loop and its ends.
- **A font**, with a sample in every language of the project and the letters it
  lacks.
- **A table** from a spreadsheet, to look at and to type in: see
  [Tables from a spreadsheet](tables.md#in-the-editor).

### Translations

**Translations…** in the View menu is a table of what the player reads: a line
for each text, a column for each language, the original first. It reads and
writes the [string tables](localization.md) in `assets/lang/`.

![The texts of a game in four languages](images/new-editor-texts.jpg)

- Click and type. **Enter** goes down, **Tab** to the right, **Shift+Enter**
  starts a line. A column copied from a spreadsheet is pasted where the
  selection is. Text from right to left is typed that way too.
- **To do** shows only what is missing, wrong or older than the original. A
  text is wrong if it lacks a `{name}` of the original or has one the original
  hasn't, if it lacks a plural form, or if no font has its letters.
- When an original changes, its translations are marked until someone changes
  them too or says **Still Right**.
- A text with a number in it has one line for each form the language uses, with
  numbers that take it: `2, 3, 4 …`. A right click turns that on.
- Under the table stands where the text is used, and a note and a picture for
  the translator. A key that code puts together (`"item." + name`) counts as
  used by how it begins.
- **CSV** writes a table for translators and reads it back. It shows first what
  would change.
- A key gets another name with a double click. Levels, prefabs and menus follow,
  lines of code are listed.

In the inspector, the globe beside a text makes a key of it, and **Translate** in
the settings of a menu does that for all its texts at once. **Language** in the
view shows the level in any language, and the running game with it. **Longer
Texts (Test)** and **Right to Left (Test)** show what won't fit before a
translation is there.

Notes, and what is out of date, are kept in `lang/notes.json`. The game never
reads it and `ponko package` leaves it out.

**Check Project** in the File menu lists what is missing, broken or unused,
names that only work on some systems because of their capitals, and files that
are too large for the web, with a way to put each right.

## Scripts and agents

Whatever a person does in the editor, a script or a coding agent can do too, in
the same undo history: placing two hundred trees by a rule, renaming every
door, giving each coin a light.

Turn it on under **Settings > General > Scripts and agents**, or for one start
with `PONKO_EDITOR_CONTROL=1`. The plug at the bottom right shows that the
editor listens, and says so while a script is connected; click it to shut them
out. Only programs of the same user on the same computer get in.

- **Coding agents** use [`ponko-mcp`](agents.md#working-in-the-editor), which
  opens the editor on a project by itself if none runs.
- **A script** speaks the lines of JSON that a [running game](control.md#protocol)
  speaks.

This Python script puts ten boxes in a row, each a little larger than the one
before, as one step in the history:

```python
import glob, json, os, socket

folder = os.environ.get("PONKO_INSTANCES_DIR", os.path.expanduser("~/.ponko/instances"))
running = [json.load(open(path)) for path in glob.glob(folder + "/*.json")]
editor = next(one for one in running if one.get("kind") == "editor")
connection = socket.create_connection(("127.0.0.1", editor["port"]))
answers = connection.makefile("r")

def call(method, **params):
    request = {"id": 1, "token": editor["token"], "method": method, "params": params}
    connection.sendall((json.dumps(request) + "\n").encode())
    answer = json.loads(answers.readline())
    if answer.get("error"):
        raise RuntimeError(answer["error"])
    return answer["result"]

boxes = []
for n in range(10):
    box = f"box{n}"
    boxes.append({"method": "editor.add", "params": {"what": "Square", "at": [n * 160, 0]}, "as": box})
    boxes.append({
        "method": "editor.transform",
        "params": {"entities": [f"${box}.entity"], "scale": 1 + n / 10},
    })
call("editor.batch", name="Row of Boxes", do=boxes)
call("editor.save")
```

`editor.batch` does all of its requests or none: if one fails, the level is as
it was before, and the answer says which one and why. A later request uses the
answer of an earlier one by the name in its `as`: `$box3.entity` is the entity
that it made. Where an answer has a list, `$copies.entities.0` is its first. A
text that begins with a dollar sign is written with two.

### What can be asked for

| Method | Params | Does |
|---|---|---|
| `info` | | The project, the documents that are open and which one is in front |
| `editor.commands` | `search?` | Everything in the menus, with its key and whether it can be used right now |
| `editor.run` | `command`, `entities?` | Runs one of them, on what is selected or on `entities` |
| `editor.panel` | `panel` | Brings a panel to the front |
| `editor.select` | `entities`, `look?` | Selects, and with `look` shows them in the view |
| `editor.add` | `what`, `at?`, `screen?`, `snap?`, `name?` | What the Add menu makes |
| `editor.batch` | `do`, `name?` | Many requests as one step |
| `editor.assets` | `kind?`, `search?` | The files of the project |
| `editor.document` | `project?`, `open?`, `new?`, `reload?` | Opens a project, a level or a prefab, or starts one |
| `editor.save` | `path?`, `overwrite?` | Saves the document in front |
| `editor.file` | `path`, `value` | Changes a JSON file of the project, such as a material, with undo |
| `logs.get` | `lines?` | What the game, the compiler and the editor said |
| `screenshot` | `path?`, `max_size?` | A picture of the editor |

`entities.list`, `entities.stats`, `entity.get`, `entity.spawn`,
`entity.despawn`, `component.set`, `component.remove`, `resources.list`,
`resource.get`, `resource.set`, `world.summary`, `methods` and `capabilities`
are those of a [running game](control.md#protocol), and `editor.pick`,
`editor.transform`, `editor.parent`, `editor.hierarchy`, `editor.place`,
`editor.material`, `editor.delete`, `editor.duplicate`, `editor.undo`,
`editor.redo` and `editor.camera` are those for
[editing one](control.md#editing-from-an-agent). They differ in this:

- They change the level as it is saved, not a world that runs. So there is no
  clock, and no method to pause or step. To try the level, run the command
  **Play** and talk to the game that starts.
- An entity's number is that of the level file, and stays the same after undo,
  after saving and the next time the level is opened.
- Several documents can be open. Requests go to the one in front, and
  `editor.document` with `open` brings another there without dropping changes.
- Reading a file again is a step that can be undone.
- `editor.transform` takes the place of `editor.drag`: there is no mouse to
  imitate.

### Without a window

`ponko editor --run` makes changes on a computer without a screen, such as a
build server. The file has a list of requests, or a name and a list as
`editor.batch` takes them:

```json
{
  "name": "Lamp over the Door",
  "do": [
    { "method": "editor.add", "params": { "what": "Point Light", "at": [120, 80] }, "as": "lamp" },
    { "method": "component.set",
      "params": { "entity": "$lamp.entity", "component": "EntityName", "value": "Door Lamp" } }
  ]
}
```

```sh
ponko editor my_game --open levels/cave.json --run lamp.json --save levels/cave.json
```

It prints the answers as JSON. If a request fails, nothing is saved and the
command fails too. `--run -` reads the requests from standard input.

### Commands of your own

A project can put commands into the **Project** menu. They are programs, in any
language, named in `assets/project.json`:

```json
{
  "commands": {
    "Put Lamps beside Doors": ["python3", "tools/lamps.py"]
  }
}
```

The program runs in the project's folder. It gets the level on standard input
and prints the requests it wants done, which become one step in the history:

```python
import json, sys

level = json.load(sys.stdin)
do = []
for entity in level["entities"]:
    if not (entity["name"] or "").startswith("Door"):
        continue
    x, y = entity["components"]["Transform2D"]["position"]
    do.append({"method": "editor.add", "params": {"what": "Point Light", "at": [x + 40, y]}})
print(json.dumps(do))
```

Beside `entities` it gets `selection` (the numbers of the selected ones),
`project` (its `name` and `folder`), `level` (its path in `assets/`) and `kind`
(`2d` or `3d`). If it fails nothing is changed, and a message has the last
lines of its standard error.

The commands are in the search of all commands as well, can get a key under
**Settings > Keys**, and can be added in the
[project settings](#project-settings) without touching the file.
