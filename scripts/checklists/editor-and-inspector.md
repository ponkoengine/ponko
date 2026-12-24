# The inspector and the command line: the look of the real windows

Issue [#613](https://github.com/ponkoengine/ponko/issues/613), reported on [#484](https://github.com/ponkoengine/ponko/issues/484). Headless tests use every part of the overlay inspector and run every `ponko` command and option (see "Tests" in [book/src/cli.md](../../book/src/cli.md)). They check what each does, not how it looks. What only a person can judge, in a real window:

Read [the conventions](README.md#conventions) first. Do it once per OS you have (macOS, Windows, Linux), at the display scale you use, and once more at 200% (HiDPI) or on a Retina screen if you have one.

## K4. The overlay inspector

- **Run:** `cargo run --example inspector` (a debug build has the inspector on), press the backquote key (`` ` ``) to show it, pause, and open each section (Hierarchy, Entities, Resources if the game has any, Systems, GPU passes, Debug drawing). Click a crab in the world, change its `Walker`, press **Undo**, then despawn it.
- **Look for:** Every section opens onto something readable (an empty one says so: "no systems", "0 matching"). The selected crab has a ring around it. While paused, dragging with the right button pans the view and the wheel zooms. Nothing overlaps the game's own drawing in a way that hides a control.
- **Record:** date ______ · hardware ______ · OS and scale ______ · result ______ · issue # if it failed ______

## K5. `ponko --help` in a terminal

- **Run:** `cargo install --path crates/ponko_cli`, then `ponko --help` and `ponko help <command>` for each command, in an 80-column terminal (Windows: PowerShell and cmd).
- **Look for:** No line wraps mid-word in 80 columns, the option lists line up, and quotes and `…` show as such (not as `?` or boxes).
- **Record:** date ______ · hardware ______ · OS and terminal ______ · result ______ · issue # if it failed ______

## Where to report

Paste the filled lines as ONE comment on [#484](https://github.com/ponkoengine/ponko/issues/484), and open an issue for each failure; put its number on the line.
