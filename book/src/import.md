# Import settings: what an asset is meant to be

> **Maturity: [tested](maturity.md).** Game: Ember Hop (one cuts its hero
> into frames). Tests: `tests/import_settings.rs`. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> covered by an image test of its own.

An image that should stay sharp, a model a hundred times too big, a song that
loops from its second bar: say it once, in a file `import.json` in the folder
of the asset. It holds wherever the game loads the asset by name: from code,
from a level, in an [asset group](loading.md) and in the packaged game. The
asset itself is never changed, so you can export it again and keep what you
said.

```json
{
  "format": "ponko-import",
  "version": 1,
  "files": {
    "*.png": { "filter": "nearest" },
    "hero.png": { "pivot": [0.5, 1.0], "scale": 0.5 },
    "crate.glb": { "scale": 0.01, "up": "z", "collider": "box" },
    "theme.ogg": { "loop": [1.5, 32.0], "volume": 0.6, "stream": true }
  }
}
```

An asset nothing is said of is used as it is. With [hot
reload](data-files.md) on, an edit of the file shows while the game runs. The
[new editor](new-editor.md) writes the same file: select files to change their
settings, or open one in a tab to cut a sheet, drag loop points or try a
clip.

## Names and rules

The names are files of the folder. One with a `*` is a rule for all files that
match: `*` stands for any part of a name, and `**` for folders too, so
`**/*.png` is every image in the folder and below it. When several fit, a rule
of a nearer folder counts more than one from further up, a longer pattern more
than a shorter one, and the file's own name most. They are put together: a
file can take its filter from a rule and its pivot from its own entry.

A name the engine doesn't know, or a value that can't be, fails the load of
that asset with a message that names the file and the entry.

## Images

| Setting | What it says |
|---|---|
| `filter` | `"nearest"` for pixel art, `"linear"` for smooth. Without it, the game's default |
| `repeat` | `true` if it goes on from its start where it ends, for materials that move over a sprite |
| `pivot` | The point that is where the entity is: `[0.5, 1.0]` is the middle of its feet, `[0.5, 0.5]` its center |
| `scale` | How large one pixel is in a level. Default 1 |
| `corners` | Pixels at the edges that keep their size when the [UI](ui-themes.md) or a `SpriteSlice` stretches it |
| `limit` | The longest side it has on the graphics card. A larger image is made smaller as it loads and shown as large as before |
| `sheet` | How it is cut into frames and clips: see [Clips in a file](tiles.md#clips-in-a-file) |

`Graphics::sprite_box` tells what a sprite covers around its entity with all
of that.

## Sounds

| Setting | What it says |
|---|---|
| `volume` | Times the volume it is played at |
| `loop` | `[start, end]` in seconds: a looping sound begins at the start of the file and then goes around between the two |
| `trim` | `[start, end]` in seconds: the rest is not used |
| `vary` | A little slower or faster each time it is played, by up to this share: `0.08` keeps footsteps from sounding all the same |
| `stream` | `true` reads it while it plays, for music |

All times are those of the file. While it plays, positions count from the
start of the trimmed part.

## Models

| Setting | What it says |
|---|---|
| `scale` | How large one unit of the file is: `0.01` for a file in centimeters |
| `up` | The axis that is up in the file: `"y"`, `"z"`, `"x"`, `"-y"`, `"-z"` or `"-x"` |
| `collider` | `"box"`, `"capsule"`, `"cylinder"`, `"trunk"`, `"hull"` or `"mesh"`: every entity that shows the model and has no collider gets this one. `"trunk"` is a capsule as wide as the model is at the ground, for a tree. `"mesh"` is for what stands still |
| `sway` | How far the wind moves it, for [trees and bushes](grass.md#trees-and-bushes): `1` as a tree, up to `4` |
| `light_through` | How much light comes through its leaves, `0` to `1`; `0.5` for what sways if nothing is said |
| `clips` | What is said of its clips, below |

One long clip can be cut into several, a clip can stop at its end, and things
can happen at a moment of it:

```json
"hero.glb": {
  "clips": {
    "walk": { "events": { "0.3": "step", "0.8": "step" } },
    "attack": { "from": "Take 001", "start": 2.0, "end": 2.9, "once": true }
  }
}
```

The names `walk` and `attack` then work wherever a clip is named. The times
of `events` are seconds in the clip; the game hears of them as of those made
[in code](3d-animation.md#a-character-and-its-clips). Clips are found by name after the next export. One that is
gone is reported, and what was said of it stays in the file.

A file with many things in it can also be used one by one:
`load_mesh("kit.glb#Wall")` loads the object called `Wall` with all that is
under it, standing where it is placed, and a level says
`"mesh": "kit.glb#Wall"`.
