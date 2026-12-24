# Problem reports

> **Maturity: [experimental](maturity.md).** Game: `ember_hop` (F8). Tests:
> `tests/problem_reports.rs`. Platforms: macOS, headless and drawn without a
> window, and Chromium (runs by hand). Graphics: Metal, WebGL2. Missing: runs on
> Windows and Linux, and in other browsers.

Most problems aren't crashes: "I fell through the floor", "the shop is
empty". With problem reports a tester presses a key at that moment, writes a
sentence, and gets one file to pass on. You open the file and stand at the
same place in the game.

```rust,no_run
# use ponko::prelude::*;
use ponko::problem_reports::ProblemReports;
# fn main() {
Game::new("Crab Quest", 1280, 720)
    .app_id("crab-quest")
    .problem_reports(ProblemReports::on_key(Key::F8).game_version(env!("CARGO_PKG_VERSION")))
    .run();
# }
```

The key stops the game and asks "What went wrong?". A controller and a finger
have no F8: give the pause menu a button and call `ctx.report_problem()` when
it is pressed. `ProblemReports::from_the_menu()` is for a game with only that.

Without `.problem_reports(…)` a game has none of this. To leave it out of the
game you ship, call it only `if cfg!(debug_assertions)`.

## What is in the file

It is a zip, `crab-quest-report-2026-12-23_14-03-07.zip`, in the folder
`problem-reports` of the [player's data](storage.md); in a browser it is a
download.

| File | What it is |
|---|---|
| `report.json` | The player's words, the game's and the engine's version, the system, the graphics card and settings, the level, frames per second. `missing` says what isn't there and why. |
| `screen.png` | The moment the key was pressed. Not in a browser. |
| `world.json` | The world, as [`Ctx::save_world`](storage.md) saves it: what your game doesn't save isn't in it. |
| `input.json` | The keys, buttons and mouse of the last 30 to 60 seconds, as an [input scenario](actions.md#input-scenarios). |
| `game.log` | The last 1000 lines the game printed. Not in a browser. |

The player sees this list and switches off what they don't want to pass on.
Home folders in it become `~`, so it doesn't name the player. Keys pressed
while a text field of the engine's UI has the focus are not in `input.json`:
no password and no chat. A name the player gave in the game is in the world
if your game saves it there.

## Sending it

**The engine sends nothing.** `send_button` puts a button beside the finished
file and runs your code when the player presses it. That is the question and
the answer in one: without the press nothing leaves the machine.

```rust,no_run
# use ponko::prelude::*;
use ponko::problem_reports::ProblemReports;
# fn post_to_our_server(_name: String, _file: Vec<u8>) {}
# fn main() {
let reports = ProblemReports::on_key(Key::F8).send_button("Send to Crab Studio", |_ctx, report| {
    let (name, file) = (report.name().to_string(), report.bytes().to_vec());
    // Your HTTP client, on a thread: the game goes on meanwhile.
    std::thread::spawn(move || post_to_our_server(name, file));
});
# Game::new("Crab Quest", 1280, 720).problem_reports(reports).run();
# }
```

Say on the button who gets the file, and answer people who ask you to delete
theirs.

## Opening one

In the game's folder:

```sh
ponko open-report crab-quest-report-2026-12-23_14-03-07.zip
```

This builds the game, starts it with the world of the report, and prints what
the player wrote. Your own saves stay as they are. If your game does something
after its own `ctx.load_world`, such as spawning the level its saves leave out,
name that function in `ProblemReports::when_opened(…)` too: otherwise the player
stands in an empty world here. Use the code of the
version in the report if it differs much from yours: a world that doesn't fit
the components says so and the game starts as always.

A report may come from anyone, so only debug builds open one. Nothing in it
runs as code, and names in its world that lead out of the game's own files
are dropped. The other files are for you to look at; `input.json` leads up to
the moment, so it doesn't play back from the world, which is the moment itself.

C and C++ games have no setting for this yet.
