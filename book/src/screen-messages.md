# What the game says is wrong

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/messages.rs`. Platforms: macOS, headless and offscreen. Graphics: text
> over the finished picture, looked at on macOS. Missing: a run in a window on
> Windows and Linux.

While you make a game you look at its window, not at the terminal behind it. So
a debug build shows what is wrong right there, at the bottom left:

```text
water.wgsl:41:9: error: unknown identifier `tiem`      ×3
reloaded levels/yard.json
```

- An **error** stays until its cause is gone, that is until the file loads again,
  or until you click it away.
- A **warning** stays for eight seconds, and "reloaded" for two.
- The same message counts up instead of filling the screen. There are five at
  most; the others are in the [inspector](inspector.md), under **Messages**.
- A click opens a message in full, and copies the place if it names a file and a
  line. Another click puts it away.

They take no other input, and they aren't in screenshots, in runs without a
window or in benchmarks. The terminal (in a browser, its console) gets the same
lines, and so does the Log of the [editor](new-editor.md), where a click leads to
the line.

## Your own

```rust
# use ponko::prelude::*;
# fn check(level: &str, spawns: usize, goods: usize) {
if spawns == 0 {
    ponko::warn!("no spawn point in {level}");
}
if goods == 0 {
    ponko::error!("the shop has no goods: is data/shop.json empty?");
}
# }
```

Both take what `println!` takes, and add the line of your code in the terminal. A
message that comes every frame is one line on the screen, but many in the
terminal: say it when something changes, not in every frame.

## Turning them off

`Game::on_screen_messages(false)`, or `PONKO_MESSAGES=0` for one run, for example
to record a trailer. Release builds show none unless you ask for them with
`true` or `PONKO_MESSAGES=1`, for playtests.

## From tests and tools

`ponko::messages::all()` has the last 200, with level, asset, text and count, so a
test can check that a level loads without a warning. Tools ask the [control
endpoint](control.md) for `messages.list`.

C and C++ games see the engine's messages; there is no function yet to say one of
their own there.
