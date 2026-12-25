# {{title}}

A quiet break-in seen through the player's eyes, made with
[Ponko](https://ponko.dev/), from its first-person kit: two levels with gems
to take, doors, keys, bottles to throw, guards that see and hear, and
everything round them. It is yours: change it into the game you want.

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
| Walk | W, A, S, D or the arrow keys | left stick |
| Look around | the mouse | right stick |
| Crouch: slow, low and quiet; again to stand up | C or Shift | B |
| Jump | Space | A |
| Open, take | E | X |
| Throw the bottle | left mouse button or Q | right trigger |
| Torch on or off; guards see it far away | F | Y |
| Pause | Escape or P | Start |

The player can change the keys under Options; yours are in
`assets/input.json`. On a phone there are a stick and buttons on the screen,
and a finger beside them turns the camera.

Start with `assets/player.json` while the game runs: save the file and the
player walks faster or throws further at once. What to try next is in the guide,
<https://ponko.dev/guide/kit-first-person.html>. Coding agents read `AGENTS.md`.

Where the models, the sounds and the music are from is in `assets/CREDITS.md`.
