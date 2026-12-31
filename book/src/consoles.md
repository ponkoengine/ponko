# PlayStation, Xbox and Switch

<!-- Maturity: not a feature. It says what is missing for a kind of machine
     the engine doesn't run on. -->

**Ponko doesn't run on consoles today**, and nobody is working on a port. If
your game has to be on one within the next years, take an engine that has a
port you can get now.

The [Steam Deck](devices.md) and other handheld PCs aren't consoles in this
sense: they run the Linux and Windows builds.

## What stands in the way

**The agreement.** Each manufacturer gives its tools and documents only to
developers it has approved, under a contract that forbids publishing them. So
console code can't be in this repository, and nobody can test it in public. Any
engine has this problem: a port comes from a company that signed, not with the
download.

**The compiler.** The [list of targets](https://doc.rust-lang.org/nightly/rustc/platform-support.html)
that Rust supports has none for a PlayStation 4 or 5 or for the Xbox game
development kit. The one for the Switch comes without the standard library,
which the engine needs. A port therefore begins with a target of its own for the compiler and a
standard library that speaks to the console's system.

**The graphics.** Ponko draws through
[wgpu](https://github.com/gfx-rs/wgpu), which knows Vulkan, Metal, Direct3D
12, OpenGL and the browser. A console's own graphics interface needs a new
back end there, and a translation of the shaders from WGSL into the console's
format.

## Which parts of the engine touch the machine

Most of it doesn't: the entities, the systems, physics, scenes, animation, the
layout of menus, saves as data and the rules of your game are plain Rust. The
[headless run](headless.md) shows where the line is, since it does without a
window, a GPU and a sound device. A port has to replace the rest:

| Part | Today | Where |
|---|---|---|
| Window, main loop, keyboard and touch | `winit` | `src/game/window.rs`, `crates/ponko_input` |
| Graphics | `wgpu` | `crates/ponko_render` |
| Sound output | `cpal` | `crates/ponko_audio/src/backend/output.rs` |
| Gamepads | `gilrs`, or SDL with a feature | `crates/ponko_input/src/gamepad.rs` |
| Saves and settings | files in the player's folder | `src/storage.rs` |
| Reading assets | files, a pack file, or an [`AssetSource`](asset-sources.md) of your own | `src/assets.rs` |
| Threads | the standard library and `rayon` | throughout |
| Network | the standard library's sockets | `crates/ponko_net` |

Besides, each manufacturer has rules a game must follow: what happens when a
controller loses its connection, when the player signs out, when the game is
suspended. The engine can [pause by itself](states.md#when-the-player-is-away) when the player's
controller is gone or the window is left, and has nothing for accounts.

## Could a port live outside the repository?

Yes, and it would have to. The engine's [licences](../../LICENSE-MIT) allow a
closed port, without asking and without giving anything back. How well the
parts come apart today:

- **Graphics:** a back end can stay private. wgpu takes one from outside
  through its `custom` feature. The engine opens its device itself, so it
  needs a small change to be given one.
- **Assets** already come from any source you write.
- **Window, sound, gamepads and saves** are chosen inside the engine when it
  is compiled. A port would need a fork of these files, or a pull request that
  lets a game bring its own. Such a change helps every new platform and is
  welcome here, as long as nothing in it comes from a manufacturer's documents.

## What a studio can do

1. Make the game for PC first and keep it portable: play it with a
   [gamepad](input.md) only, on a [Steam Deck](devices.md), and hold to
   the [quality setting](3d-quality.md) that reaches 60 frames a second there.
2. Get the manufacturer's approval. That takes a game to show, and can begin
   long before a port.
3. Then decide who ports it: a company that does this for a living, or your
   own team with someone who knows Rust's compiler and the console's graphics.
   Ask it for an estimate of the three points above, not only of the game.
4. [Tell us](https://github.com/ponkoengine/ponko/discussions) before you
   begin, in general words. We can make room in the engine for the parts you
   keep to yourself.
