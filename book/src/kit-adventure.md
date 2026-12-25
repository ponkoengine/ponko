# Kit: adventure

<!-- Maturity: not a feature. One of the starter kits; "Starter kits" has their level. -->

```sh
ponko new my-game --kit adventure
```

A knight in third person comes to a village with a worry: at night the
skeletons walk. The elder at the well tells what to do, three keys lie about,
and behind the village a door leads into the crypt, where the captain waits.

![The village of the adventure kit](images/kit-adventure.jpg)

| | Keyboard and mouse | Gamepad |
|---|---|---|
| Run | W, A, S, D or the arrow keys | left stick |
| Look around | the mouse | right stick |
| Sword; press again for a second, harder swing | left mouse button or J | X |
| Roll, and nothing hurts | Space or right mouse button | A |
| Talk, open | E or Enter | Y |
| Drink a potion | Q | B |
| Pause | Escape or P | Start |

The game saves when a level starts.

## Where things are

| To change | Look in |
|---|---|
| How the player runs, rolls and fights | `assets/player.json` for the numbers, `src/player.rs` for the rules |
| Keys and buttons | `assets/input.json`; in the editor, File > Controls |
| The skeletons | `src/enemies.rs`, and the numbers in `assets/prefabs/skeleton.json` |
| The captain | `src/boss.rs` |
| What somebody says | the `Talks` of the person in the level |
| What to do next, at the top of the screen | `Run::goal` in `src/lib.rs` |
| Keys, potions, chests, doors | `src/things.rs` |
| Levels | `assets/levels`; the ground of the village is `assets/terrain/village.json` |
| Light, sky and fog | the look of the level, in the editor under Level |
| Things to put into levels | `assets/prefabs` |
| Menus, the hearts and the talk box | `assets/ui`, `src/menus.rs` |
| Particles, damage numbers, sounds | `src/effects.rs` |

## Five first changes

1. **Run faster.** Start the game, open `assets/player.json`, make
   `run_speed` 9 and save. Then try `reach` and `camera_distance`.
2. **Another story.** `ponko editor`, open `levels/village.json`, click
   "Elder" and write your own lines into `Talks`.
3. **Evening.** In the same level, set the sun's height to 8 and its color to
   orange. The fires begin to matter.
4. **A stronger skeleton.** Copy `assets/prefabs/skeleton.json` as
   `guard.json`, give it a scale of 1.3, 8 health and more speed, and put
   three of them before the crypt.
5. **A chest with a surprise.** Select a chest and add
   `prefabs/skeleton.json` to what it `holds`.

`AGENTS.md` in the project has the steps for a new enemy, a new level and a
new menu entry.

## How it is put together

`src/lib.rs` lists one plugin a file. The player is a
[`Character`](physics3d.md) that the physics moves: a system writes its
velocity before the step. The camera is the engine's
[third-person camera](3d-camera.md#camera-rigs), and `walk_direction` turns the stick
into a way over the ground.

The skeletons find their way round walls and houses: `find_ways` bakes a
[navigation mesh](navigation3d.md) from everything in the level that stands
still, once when the level begins. So a wall you add in the editor is in it.

The sword has no body. A moment after the swing begins, everything with an
`Enemy` in front of the player and within reach is hit once; `strike` in
`src/enemies.rs` does it.

Talking, chests and doors use `Usable` and `Uses`: the nearest thing in reach
shows its text over it, and the button sends a `Used`, which `src/things.rs`
and `src/talk.rs` read.
