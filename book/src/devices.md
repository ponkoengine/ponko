# Ready for the Steam Deck and phones

> **Maturity: [experimental](maturity.md).** Game: none. Tests:
> `tests/device.rs`. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: not involved. Missing: a
> game that was checked with it and then by Valve.

You make the game on a large screen with a mouse. Somebody plays it on a small
one with a controller, and finds letters they can't read and a button they
can't reach. Start the game as on their device, and it says so now:

```sh
PONKO_DEVICE=steam-deck cargo run
```

```text
ponko: on a steam-deck:
       “12 left” has letters 7.0 high, 9 are needed (screen "shop")
       “Sell all” can't be reached with a controller (screen "shop")
```

| `PONKO_DEVICE` | Screen | Input |
|---|---|---|
| `steam-deck` | 1280 × 800 | controller; letters of at least 9 pixels |
| `phone` | 844 × 390, a camera at the left, a bar to swipe below | the mouse is a finger |
| `phone-upright` | 390 × 844, a camera above | the mouse is a finger |
| `tablet` | 1180 × 820 | the mouse is a finger |
| `television` | 1920 × 1080, 5 % at each edge may be cut off | controller; larger letters |

The game opens a window of that size. The keyboard goes on working, so that you
can play without a controller at hand, but prompts show a controller's buttons,
as they do on the device. It doesn't imitate how fast the device is, and a
player's saved window settings can still change the window.

`Game::device(Device::STEAM_DECK)` does the same in code, and `Device::new`
makes a device of your own.

## What it looks for

Twice a second it looks at the open screens and says each thing once:

- text that is **too small to read**: in the UI, and drawn with
  `ctx.gfx.draw_text`. What counts is how high a capital letter is;
- buttons that **a controller doesn't reach** with the arrows, or that are **too
  small for a finger**;
- text and buttons under **the camera, the corners or the edge** (the
  [safe area](touch.md));
- text that **has no room**, and things that stick out of the window.

It sees widgets and drawn text. Letters inside a picture, text in the world
([`Text2D`](drawing.md)) and a game drawn too small it can't judge: look at those
yourself. What is meant to be so gets `"fine": ["letters"]` in its
[UI file](ui-files.md).

## In a test

The same check without a window, so that a menu stays readable:

```rust
{{#include ../../tests/device.rs:check}}
```

Or start the whole game with `.device(Device::STEAM_DECK)`, play to the screen
with a [scenario](actions.md), and call `ctx.ui.check` there.

## Valve's list

Valve looks at every game on Steam and says whether it is *Verified* for the
Deck. What it [asks for](https://partner.steamgames.com/doc/steamdeck/compat),
and whose part it is:

| It asks | The engine | You |
|---|---|---|
| Everything works with the Deck's controls | Menus follow a controller by themselves; the check names what it doesn't reach | Give every action a [controller button](input.md) |
| Prompts show the right buttons, never a mouse or keys | `{jump}` in text and [`action_glyphs`](input.md) follow the device | No key names written into text or pictures |
| Text fields bring up a keyboard | [Steam's own](steam.md#steam-deck-and-big-picture-text-input) can be called | Call it where the player types |
| 1280 × 800 is supported | Any window size works, and rules for [small windows](ui-files.md) | Look at every screen once with `PONKO_DEVICE=steam-deck` |
| Letters are at least 9 pixels high there | The check measures them | Larger text, or a setting for its size |
| It runs well from the start | [Graphics quality](3d.md#graphics-quality) picks a level for the graphics card | Play on a Deck: this mode doesn't show its speed |
| No launcher, or one that a controller works with | It has none | |
| No message that the Deck isn't supported | It has none | Nor should the game |

Only a real Deck shows whether the game runs well there. In C and C++ the
variable works the same; the check and the devices have no functions there yet.
