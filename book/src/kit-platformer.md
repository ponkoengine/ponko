# Kit: platformer

> **Maturity: [experimental](maturity.md).** Game: the kit itself. Tests: its
> own `tests/game.rs`, which `scripts/checks.yml` runs in a new project.
> Platforms: macOS, headless. Graphics: drawn on Metal and looked at. Missing:
> a recorded run with a real gamepad, on a phone, in a browser and on Windows.

```sh
ponko new my-game --kit platformer
```

A fox runs, jumps, climbs walls and dashes through a meadow and a cave to the
toad on top of a tower. There are coins, hearts, springs, moving platforms,
planks to jump up through, two enemies and a boss.

![The meadow of the platformer kit](images/kit-platformer.jpg)

| | Keyboard | Gamepad |
|---|---|---|
| Run | A and D, or the arrow keys | left stick or d-pad |
| Jump, hold for higher | Space or Z | A |
| Dash, also in the air | Shift or X | X or the right trigger |
| Down through a plank | down and jump | down and jump |
| Pause | Escape or P | Start |

Jump against a wall to slide down slowly and jump off it. Jump on an enemy, or
dash through it. A flag saves the game.

## Where things are

| To change | Look in |
|---|---|
| How it moves | `assets/player.json` for the numbers, `src/player.rs` for the rules |
| Keys and buttons | `assets/input.json`; in the editor, File > Controls |
| The enemies | `src/enemies.rs`, one component and one system each |
| The boss | `src/boss.rs` |
| Coins, hearts, springs, spikes, flags, doors, signs | `src/things.rs` |
| Levels | `assets/levels`, their tiles in `assets/maps` |
| Things to put into levels | `assets/prefabs` |
| Menus and the hearts on the screen | `assets/ui`, `src/menus.rs` |
| Particles, sounds, the shaking camera | `src/effects.rs` |
| Pictures | `assets/art`; `import.json` there says which frames are which clip |

## Five first changes

1. **Jump higher.** Start the game, open `assets/player.json`, make
   `jump_speed` 380 and save. The next jump is higher. Then try
   `fall_gravity` and `air_acceleration`.
2. **Another coin.** `ponko editor`, open `levels/meadow.json`, drag
   `prefabs/coin.json` into the level and press Play.
3. **Your own hero.** Paint over `assets/art/hero.png` in any pixel editor.
   Each frame is 16 by 16 pixels.
4. **A faster slug.** Click a slug in the editor and change its `speed` and
   `reach`. To make all of them faster, change `prefabs/slug.json`.
5. **A second jump in the air.** In `src/player.rs`, give `Player` a field
   `air_jump: bool`, make it true where `dash_ready` becomes true, and in
   `control` jump when `jump && !body.grounded && player.air_jump`, then make
   it false.

`AGENTS.md` in the project has the steps for a new enemy, a new level and a
new menu entry.

## How it is put together

`src/lib.rs` lists one plugin a file. The player is a
[`Character2D`](physics.md): it walks, takes stairs, rides platforms and
remembers a jump that was pressed a little early or late. Its picture is a
second entity that hangs on it, so squashing the picture doesn't change the
body. What the player touches is looked up once a tick in `things.rs`, in one
place, so there is one place to add something new.

The camera follows whoever has a `CameraTarget` and stays in the bounds of the
[level's look](looks.md). Going through a door closes a circle round the
player, loads the level behind it and opens it again: `change` in
`src/level.rs`.
