# {{title}}

A shooter seen from above, made with [Ponko](https://ponko.dev/), from its
top-down kit: two levels with waves of enemies, a boss, and everything round
them. It is yours: change it into the game you want.

```sh
cargo run              # play it
ponko editor           # open its levels, prefabs and menus, and play them
cargo test             # the tests, which play it without a window
ponko clip             # a video of it, without a window
ponko package          # the download for players (zip, app, tar.gz)
ponko package --web    # for a web page
```

| | Keyboard and mouse | Gamepad |
|---|---|---|
| Walk | W, A, S, D | left stick or d-pad |
| Aim | the mouse, or the arrow keys, which also shoot | right stick, which also shoots |
| Shoot | left mouse button | right trigger |
| Dash | Space, Shift or right mouse button | A or the left trigger |
| Pause | Escape or P | Start |

The player can change the keys under Options; yours are in
`assets/input.json`. On a phone there are two sticks and buttons on the screen.

Start with `assets/player.json` while the game runs: save the file and the
player walks or shoots faster at once. What to try next is in the guide,
<https://ponko.dev/guide/kit-top-down.html>. Coding agents read `AGENTS.md`.

Where the sounds and the music are from is in `assets/CREDITS.md`.
