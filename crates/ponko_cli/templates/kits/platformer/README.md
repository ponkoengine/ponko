# {{title}}

A platformer made with [Ponko](https://ponko.dev/), from its platformer kit:
three levels, a boss, and everything round them. It is yours: change it into
the game you want.

```sh
cargo run              # play it
ponko editor           # open its levels, prefabs and menus, and play them
cargo test             # the tests, which play it without a window
ponko clip             # a video of it, without a window
ponko package          # the download for players (zip, app, tar.gz)
ponko package --web    # for a web page
```

| | Keyboard | Gamepad |
|---|---|---|
| Run | A and D, or the arrow keys | left stick or d-pad |
| Jump, hold for higher | Space or Z | A |
| Dash | Shift or X | X or the right trigger |
| Through a plank | down and jump | down and jump |
| Pause | Escape or P | Start |

The player can change the keys under Options; yours are in
`assets/input.json`. On a phone there are a stick and buttons on the screen.

Start with `assets/player.json` while the game runs: save the file and the
player runs faster or jumps higher at once. What to try next is in the guide,
<https://ponko.dev/guide/kit-platformer.html>. Coding agents read `AGENTS.md`.

Where the sounds and the music are from is in `assets/CREDITS.md`.
