# Kit: first-person

<!-- Maturity: not a feature. One of the starter kits; "Starter kits" has their level. -->

```sh
ponko new my-game --kit first-person
```

A break-in, seen through your own eyes. Somewhere in the old cellar are gems,
and the guards have good ears: boards creak, earth swallows a step, and who
crouches is hardly heard. A bottle thrown into a corner sends them there; one
thrown well lays a guard down for a while.

![The cellar of the first-person kit](images/kit-first-person.jpg)

| | Keyboard and mouse | Gamepad |
|---|---|---|
| Walk | W, A, S, D or the arrow keys | left stick |
| Look around | the mouse | right stick |
| Crouch: slow, low and quiet; again to stand up | C or Shift | B |
| Jump | Space | A |
| Open, take | E | X |
| Throw the bottle | left mouse button or Q | right trigger |
| Torch on or off; guards see it far away | F | Y |
| Pause | Escape or P | Start |

The game saves when a level starts, and the hearts are full again.

## Where things are

| To change | Look in |
|---|---|
| How the player walks, jumps and throws, and how far it is heard | `assets/player.json` for the numbers, `src/player.rs` for the rules |
| Keys and buttons | `assets/input.json`; in the editor, File > Controls |
| What a floor sounds like | the [`Surface`](physics3d.md#what-things-are-made-of) in the floor's prefab; `src/steps.rs` |
| The hands: torch and bottle | `src/hands.rs` |
| The guards | `src/guards.rs`, and the numbers in `assets/prefabs/guard.json` |
| Where a guard goes | its round, a `Path` in the level |
| Gems, keys, doors, the way out, hints | `src/things.rs` |
| Levels | `assets/levels` |
| Things to put into levels | `assets/prefabs` |
| Menus, the hearts and the eye on the screen | `assets/ui`, `src/menus.rs` |
| Particles, fires, sounds | `src/effects.rs` |

## Five first changes

1. **Lighter feet.** Start the game, open `assets/player.json`, make
   `step_heard` 3 and save. Then try `throw_speed` and `jump_speed`.
2. **Another round.** `ponko editor`, open `levels/cellar.json`, click "Round
   of guard 1" and drag its points.
3. **More light.** In `LevelLook`, raise the light of the sky. It is another
   game when the guards are seen from far away.
4. **A sleeping guard.** Take a guard's `round` away: it stands where it is.
   Set `sees` to 3, and it only hears.
5. **Something else to throw.** Copy `assets/prefabs/bottle.json` as
   `chair.json`, give it the model `models/chair.glb`, and put two chairs into
   the cellar. In `assets/player.json`, `throw_heard` says how far a throw is
   heard.

`AGENTS.md` in the project has the steps for a new enemy, a new level and a
new menu entry.

## How it is put together

`src/lib.rs` lists one plugin a file. The player is a
[`Character`](physics3d.md), which walks up the stairs by itself. To crouch,
the code makes it lower; where there is no room to stand up, the engine keeps
it low. The view is the engine's
[first-person camera](3d-camera.md#camera-rigs).

The torch and the bottle in the hand are
[held items](3d-camera.md#held-items-in-first-person): they are drawn over the world,
so they never go into a wall. A bottle that is thrown becomes a body again.

What `Usable` stands on shows its text when the player looks at it, and the
button sends a `Used`: doors, bottles and the gate read it.

You hear the guards too. Their steps are sounds with a place, so the engine
[muffles them behind a wall](audio.md#rooms-doors-and-walls) and lets them
through an open door.

Every noise calls `guards::hear` with a place and how far it carries; a guard
within that distance goes to look. A guard sees what is before it with
`cast_ray`, half as far when the torch is out. It walks on a
[navigation mesh](navigation3d.md) that is baked when a level begins, along a
[path](paths.md) you draw in the editor.
