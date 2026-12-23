# The new editor

> **Maturity: experimental.** A program of its own that is still being built:
> it opens, edits and plays 2D and 3D levels. What it can't do yet, the
> [editor before it](editor.md) can, with `ponko editor --old`.

```sh
ponko editor                 # the start page: new projects and recent ones
ponko editor games/yard      # the project in that folder
```

![A level in the new editor](images/new-editor.jpg)

The level is in the middle, its entities are on the left, the components of
the selected ones on the right, and the project's files and the game's output
at the bottom. Panels can be dragged to another place, onto each other as
tabs, or out as windows. **Command+P** (Ctrl+P on Windows and Linux)
finds files, entities and every command by name, and shows its shortcut.

The game isn't running while you edit. **Play** builds and starts it as a
program of its own, with the level as it is on the screen, saved or not.

Nothing is lost when something goes wrong: unsaved levels are kept every few
seconds, and offered when you open them again.

## Looking around

| | 2D | 3D |
|---|---|---|
| Mouse | Drag with the middle or right button, or hold Space and drag, to move; the wheel zooms at the pointer | Drag with the right button to look around, and fly with W A S D, Q and E meanwhile; Alt and the left button to go around; the middle button to slide; the wheel to go closer |
| Trackpad | Two fingers to move, pinch to zoom | Two fingers to go around, with Shift to slide, pinch to go closer |

**F** shows the selection, **Shift+F** follows it, **Home** shows everything.
A click on an axis of the cross in the corner looks along it.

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
