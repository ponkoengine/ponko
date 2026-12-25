# Clips

> **Maturity: [experimental](maturity.md).** Game: none yet. Tests:
> `tests/clips.rs`. Platforms: macOS, drawn without a window. Graphics: Metal.
> Missing: runs on Windows and Linux; browsers can't make them. Rust only.

A jump that worked, a wall somebody fell through, a trailer: Ponko records the
game itself, without a screen recorder.

| You want | Use |
|---|---|
| to show what just happened | [a key](#what-just-happened), which saves the last ten seconds as a GIF |
| a video in which every frame is on time | [`ponko clip`](#a-video-of-the-game), which plays the game without a window |
| to record from the game's code | [`ctx.clips`](#from-code) |

## What just happened

```rust,no_run
# use ponko::prelude::*;
# fn main() {
Game::new("Crab Quest", 1280, 720)
    .clip_key(Key::F10)
    .run();
# }
```

The key writes `clips/crab-quest-1.gif`, then `-2` and so on, beside
`Cargo.toml`, and prints where. The game goes on meanwhile. Projects from
`ponko new` have the key already.

The GIF has 20 pictures a second and is up to 360 pixels high. For
[pixel art](window.md) it is up to 540, and each pixel of the art gets the
same whole number of the GIF's, so nothing is blurred. A GIF has 256 colors
at a time: a game with fewer keeps them exactly, in a richer one the nearest
ones are mixed in a fine pattern that doesn't flicker.

This is for you, not for your players: a release build ignores the key. For a
"share" button see [below](#from-code).

## A video of the game

In the game's folder:

```sh
ponko clip --seconds 20 --out trailer.mp4
```

The game plays without a window, as fast as the machine can, and each frame
goes into the clip with the sound that belongs to it. A slow machine takes
longer; the clip is smooth all the same.

To show somebody playing, play first:

```sh
ponko run --record-input play.json
ponko clip --input play.json --size 1920x1080 --out trailer.mp4
ponko clip --input play.json --size 1080x1920 --out phone.mp4
ponko clip --input play.json --without-ui --out clean.gif
```

`play.json` holds your keys, buttons and mouse, tick by tick, as an
[input scenario](actions.md#input-scenarios). You play once, in a small window
if you like, and make as many clips from it as you need. Both runs start
without saved games and settings; yours stay as they are.

The clip shows the same game as long as the game does the same with the same
input: chance from `ctx.rng`, time from `ctx.time`. A game that asks
the system for the time or for random numbers goes another way. Another shape
of picture shows more or less at the sides, so what the mouse points at can
be elsewhere: keep the shape for a game that is played with it.

| Option | |
|---|---|
| `--input <file>` | input to play |
| `--out <file>` | the clip; `clip.mp4` if you say nothing |
| `--seconds <n>` | how long; else as long as the input, or 10 seconds |
| `--size <w>x<h>` | how big; else as big as the window |
| `--fps <n>` | frames per second: 60, and 20 for a GIF, which can have 50 |
| `--without-ui` | without the game's interface |

The ending of the file says what it is:

| | |
|---|---|
| `.gif` | a GIF, without sound |
| `.mp4`, `.mov`, `.mkv` | H.264, with sound; needs [ffmpeg](https://ffmpeg.org/) |
| `.webm` | VP9, with sound; needs ffmpeg |
| no ending | a folder with a PNG for each frame, and `sound.wav` |

Ponko brings no video encoder. Without ffmpeg you get the folder of pictures
and the ffmpeg command that makes the video from it, for another machine.
Such a folder is never written over: delete it, or name another.

## From code

`ctx.clips` does the same from inside the game:

```rust
# use ponko::prelude::*;
use ponko::clips::{Clip, ClipSaved};

fn clips(ctx: &mut Ctx) {
    // A replay for the players: call this once, at the start.
    if ctx.time.frame() == 0 {
        ctx.clips.keep_last(8.0);
    }
    if ctx.input.key_pressed(Key::P) {
        ctx.clips.save_last("best-shot.gif");
    }
    // Every frame from here until it is pressed again.
    if ctx.input.key_pressed(Key::F9) {
        if ctx.clips.is_recording() {
            ctx.clips.stop();
        } else {
            ctx.clips.start(Clip::new("boss-fight.mp4").height(720).without_ui());
        }
    }
    for clip in ctx.events.read::<ClipSaved>() {
        match &clip.error {
            None => println!("saved {}", clip.path.display()),
            Some(why) => println!("no clip: {why}"),
        }
    }
}
# fn main() { Game::new("t", 1, 1).system(clips).run_headless(1); }
```

- `keep_last` keeps the last seconds packed in memory, 160 MB at most, and
  then fewer seconds. It never holds the game up: when the machine is behind,
  a picture is left out and the one before it stays longer.
- `start` records *every* frame. Meanwhile the game's clock goes on by the
  same step with each frame, so on a machine that is too slow for it the game
  runs in slow motion and the clip is smooth. It has no sound: `ponko clip`
  makes one with sound. Don't use it in a game that plays with others over the
  network, who don't wait.

A frame is drawn once. It is made smaller on the graphics card and packed and
saved on another thread.

## For agents

The MCP tool [`record_clip`](agents.md) takes a few frames over the next
seconds and returns them side by side in one picture. An agent sees with it
how something moves, which one screenshot can't show.

## Leaving it out

All this is the cargo feature `clips`, which is on by default. Without it the
game contains none of it:

```toml
ponko = { version = "0.2", default-features = false, features = ["audio", "window", "gamepad"] }
```
