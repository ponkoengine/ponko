# {{title}}

An adventure in third person, made with [Ponko](https://ponko.dev/), from its
adventure kit: a village with somebody to talk to, three keys to find,
skeletons, a crypt and its captain, and everything round them. It is yours:
change it into the game you want.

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
| Run | W, A, S, D or the arrow keys | left stick |
| Look around | the mouse | right stick |
| Sword; press again for a second, harder swing | left mouse button or J | X |
| Roll, and nothing hurts | Space or right mouse button | A |
| Talk, open | E or Enter | Y |
| Drink a potion | Q | B |
| Pause | Escape or P | Start |

The player can change the keys under Options; yours are in
`assets/input.json`. On a phone there are a stick and buttons on the screen,
and a finger beside them turns the camera.

Start with `assets/player.json` while the game runs: save the file and the
player runs faster or hits harder at once. What to try next is in the guide,
<https://ponko.dev/guide/kit-adventure.html>. Coding agents read `AGENTS.md`.

Where the models, the sounds and the music are from is in `assets/CREDITS.md`.
