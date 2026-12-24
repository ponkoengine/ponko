# Kit: top-down

> **Maturity: [experimental](maturity.md).** Game: the kit itself. Tests: its
> own `tests/game.rs`, which `scripts/checks.yml` runs in a new project.
> Platforms: macOS, headless. Graphics: drawn on Metal and looked at. Missing:
> a recorded run with a real gamepad, on a phone, in a browser and on Windows.

```sh
ponko new my-game --kit top-down
```

A wizard seen from above aims, shoots and dashes through waves of slimes,
wasps and mushrooms, first in a garden, then in old ruins, where a big slime
waits. Beaten enemies leave gems, now and then a heart or a book that makes
the staff better for a while. A little map in the corner shows who comes from
where.

![The garden of the top-down kit](images/kit-top-down.jpg)

| | Keyboard and mouse | Gamepad |
|---|---|---|
| Walk | W, A, S, D | left stick or d-pad |
| Aim | the mouse, or the arrow keys, which also shoot | right stick, which also shoots |
| Shoot | left mouse button | right trigger |
| Dash | Space, Shift or right mouse button | A or the left trigger |
| Pause | Escape or P | Start |

Nothing hurts during a dash. The game saves when a level starts.

## Where things are

| To change | Look in |
|---|---|
| How it walks, dashes and shoots | `assets/player.json` for the numbers, `src/player.rs` for the rules |
| Keys and buttons | `assets/input.json`; in the editor, File > Controls |
| The enemies | `src/enemies.rs`, one component and one system each |
| Who comes in which wave | the `Waves` of the entity "Level" in each level |
| The boss | `src/boss.rs` |
| What enemies leave | `drop_from` in `src/things.rs` |
| The little map | `src/map.rs` |
| Levels | `assets/levels`, their tiles in `assets/maps` |
| Things to put into levels | `assets/prefabs` |
| Menus, the hearts and the boss's bar on the screen | `assets/ui`, `src/menus.rs` |
| Particles, damage numbers, sounds | `src/effects.rs` |
| Pictures | `assets/art`; `import.json` there says which frames are which clip |

## Five first changes

1. **Shoot faster.** Start the game, open `assets/player.json`, make
   `shots_a_second` 12 and save. Then try `dash_speed` and `walk_speed`.
2. **Another wave.** `ponko editor`, open `levels/garden.json`, click "Level",
   add an entry to its `Waves` and press Play.
3. **Your own wizard.** Paint over `assets/art/wizard.png` in any pixel
   editor. Each frame is 16 by 16 pixels.
4. **Sparks that go through.** In `fly` in `src/shots.rs`, leave a spark that
   hit an enemy in the world: give `Shot` a field `goes_through: bool` and set
   it in `prefabs/spark.json`.
5. **Something to buy.** `Run` in `src/lib.rs` counts the gems. Copy the
   heart's prefab, give `Pickup` a field `price: u32` and take a pickup only
   when the player has as many gems.

`AGENTS.md` in the project has the steps for a new enemy, a new level and a
new menu entry.

## How it is put together

`src/lib.rs` lists one plugin a file. Everybody who walks is a
[dynamic body](physics.md) in a world without gravity: a system writes its
`Velocity` before the physics step and the step keeps it out of walls. The
layers `player` and `enemy` in `project.json` pass through each other, so
touching an enemy hurts and doesn't block.

The slimes and wasps find their way round the hedges with a
[flow field](pathfinding.md): `src/ways.rs` bakes a grid from the walls of the
level and writes into every `Enemy` which way leads to the player.

A spark is no body. Each tick it looks along the way it is about to fly
(`cast_ray`), so even a fast one hits what is in between.

The staff, the shadow and the dot on the little map are parts of the player's
prefab that hang on it. The dots are on a render layer that only the little
map's camera draws: see [several views](viewports.md).

New enemies show a ring on the ground for a moment before they stand there, in
the half of the level that is further from the player. That is `arrive` in
`src/waves.rs`; the boss calls its helpers with it too.
