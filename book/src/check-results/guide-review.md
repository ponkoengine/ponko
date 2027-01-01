# Check results: guide review

<!-- Maturity: not a feature. A record of which chapters were read against
     which release. -->

Which chapters of this guide someone read against the code of a release, at
which commit, who (a person or an agent), what they found and what fixed it.
A review reads the whole chapter against the code at that commit: every
number, default, limit and "always" or "never" against the source, every
snippet compiled (`scripts/check-book-snippets.py`, or the C++ in
`examples/cpp/guide.cpp`), every command run, every link followed, every
picture against what the text says, and the maturity level against the
evidence [Maturity levels](../maturity.md) asks for. Text that was wrong is
fixed in the pull request named under "Fixes"; a claim the code doesn't keep
is fixed in the code when the claim is the intended behaviour, otherwise in
the text, and a problem outside the chapter's reach is filed as an issue.

"Reviewed for" is the release the reviewed commit becomes. A chapter not
reviewed yet says `—`. A newer review replaces the chapter's row; the git
history of this page keeps the older ones.

`scripts/guide-review.py` keeps the table in step with the book (the `book`
check) and tells the next release what to read:

```sh
python3 scripts/guide-review.py --stale    # not reviewed for this minor; a minor release needs none
python3 scripts/guide-review.py --changed  # reviewed chapters whose text or cited tests moved since
python3 scripts/guide-review.py --sync     # rows for new chapters, none for removed ones
```

A chapter counts as changed when a commit since its review touched the
chapter or a file its maturity line names. The release step is in
RELEASING.md.

Two more modes do the mechanical part of a review, for one chapter or the
whole guide, so the reading can go to the claims:

```sh
mdbook build book && python3 scripts/guide-review.py --links navigation3d.md
python3 scripts/guide-review.py --names navigation3d.md
```

`--links` follows every link inside the guide and to the repository's
files, anchors included (links to other sites are followed by hand).
`--names` lists the names in the prose's inline code that the release
doesn't have: C functions, types and constants missing from the headers,
`PONKO_*` variables and `ponko_*` crates that nothing outside the guide
mentions, and `Type::member` pairs missing from the sources. It
skips the Bevy comparison, which names other APIs on purpose; what it prints is for the reviewer to
judge, not a failure.

Every review below also ran `--links` and `--names` on its chapter and
`scripts/check-book-snippets.py` on the guide at the reviewed commit, so the
rows don't repeat them. Figures a chapter gives as a dated measurement (a
benchmark on a named machine and day) are history: a row says when one was
not measured again.

| Chapter | Reviewed for | Commit | By | Findings | Fixes |
|---|---|---|---|---|---|
| `introduction.md` | — | | | | |
| `getting-started.md` | — | | | | |
| `key-concepts.md` | — | | | | |
| `cheatsheet.md` | — | | | | |
| `conventions.md` | — | | | | |
| `tutorial-2d.md` | — | | | | |
| `tutorial-3d.md` | — | | | | |
| `small-adventure.md` | — | | | | |
| `kits.md` | — | | | | |
| `kit-platformer.md` | — | | | | |
| `kit-top-down.md` | — | | | | |
| `kit-adventure.md` | — | | | | |
| `kit-first-person.md` | — | | | | |
| `builder-games.md` | — | | | | |
| `cookbook/index.md` | — | | | | |
| `cookbook/moving.md` | — | | | | |
| `cookbook/gameplay.md` | — | | | | |
| `cookbook/time.md` | — | | | | |
| `cookbook/menus.md` | — | | | | |
| `cookbook/camera.md` | — | | | | |
| `cookbook/physics.md` | — | | | | |
| `cookbook/three-d.md` | — | | | | |
| `cookbook/world.md` | — | | | | |
| `cookbook/sound-and-saves.md` | — | | | | |
| `cookbook/systems.md` | — | | | | |
| `troubleshooting.md` | — | | | | |
| `from-bevy.md` | — | | | | |
| `comparison.md` | — | | | | |
| `services.md` | — | | | | |
| `ecs.md` | — | | | | |
| `systems.md` | — | | | | |
| `plugins.md` | — | | | | |
| `states.md` | — | | | | |
| `events.md` | — | | | | |
| `sim-clock.md` | — | | | | |
| `tweens.md` | — | | | | |
| `timelines.md` | — | | | | |
| `sequences.md` | — | | | | |
| `paths.md` | — | | | | |
| `roads.md` | — | | | | |
| `hierarchy.md` | — | | | | |
| `attachments.md` | — | | | | |
| `handles.md` | — | | | | |
| `errors.md` | — | | | | |
| `window.md` | — | | | | |
| `hdr.md` | — | | | | |
| `input.md` | — | | | | |
| `actions.md` | — | | | | |
| `controllers.md` | — | | | | |
| `touch.md` | — | | | | |
| `pointer.md` | — | | | | |
| `camera-ui.md` | — | | | | |
| `ui.md` | 0.2.1 | `9ea329d7` | an agent | ¾-spacing text inset, slider step 0.05, italic slant tan 12°, grid span 1 to 65535, 4 ms accessibility gap match; benchmark figures dated, not re-measured |  |
| `ui-files.md` | — | | | | |
| `ui-layout.md` | — | | | | |
| `ui-themes.md` | — | | | | |
| `ui-widgets.md` | — | | | | |
| `ui-animation.md` | 0.2.1 | `9ea329d7` | an agent | easing constants, `UiTransition::NONE` default, group-fade layers in 64-pixel steps (448 x 320 for 400 x 300) match; GPU and CPU timings dated, not re-measured |  |
| `localization.md` | 0.2.1 | `9ea329d7` | an agent | RTL list, plural rules, separators, pseudo-locale (2 dots for "Play", tests/locale.rs) match the chapter; the `Strings::PSEUDO` rustdoc said three dots | #PR |
| `drawing.md` | — | | | | |
| `tiles.md` | — | | | | |
| `skeleton2d.md` | — | | | | |
| `physics.md` | — | | | | |
| `viewports.md` | — | | | | |
| `3d.md` | — | | | | |
| `3d-models.md` | — | | | | |
| `materials.md` | — | | | | |
| `3d-animation.md` | — | | | | |
| `crowds.md` | — | | | | |
| `3d-light.md` | — | | | | |
| `3d-bake.md` | — | | | | |
| `3d-sky.md` | — | | | | |
| `3d-camera.md` | — | | | | |
| `3d-picture.md` | — | | | | |
| `3d-quality.md` | — | | | | |
| `3d-effects.md` | — | | | | |
| `terrain.md` | — | | | | |
| `grass.md` | — | | | | |
| `3d-crowds.md` | — | | | | |
| `3d-shaders.md` | — | | | | |
| `project.md` | — | | | | |
| `looks.md` | — | | | | |
| `styles.md` | — | | | | |
| `physics3d.md` | — | | | | |
| `blocks.md` | — | | | | |
| `navigation3d.md` | 0.2.1 | `9ea329d7` | an agent | defaults, tile limits (16,384 tiles, 8..=255 cells, 0.8/6.5 km), query caps (8192, 1M samples), endpoint tolerance, crowd (1.3 radius margin, 60 Hz/64 substeps, 16383 agents, 2.5 s horizon), carving detail every 6 cells, 16-gon cylinder, file magic/version message all match; bench numbers not re-measured |  |
| `water.md` | — | | | | |
| `xr.md` | — | | | | |
| `audio.md` | 0.2.1 | `9ea329d7` | an agent | effect defaults and clamps, voice limit 64 (1-256), priority 128, Ducking::MAX_KEYS 4, threshold 0.01, 64 MB decoded estimate match; "at most 1.6 MB more" streamed on the web not re-measured |  |
| `video.md` | — | | | | |
| `loading.md` | — | | | | |
| `streaming.md` | — | | | | |
| `data-files.md` | — | | | | |
| `tables.md` | — | | | | |
| `import.md` | — | | | | |
| `asset-sources.md` | — | | | | |
| `mods.md` | 0.2.1 | `9ea329d7` | an agent | ModLimits defaults (10,000 files, 64 MiB, 1 GiB), CodeLimits (10M fuel, 16 MiB), 256-byte text arguments, error kinds match; benchmark tables are dated history, not re-measured |  |
| `scenes.md` | — | | | | |
| `blender.md` | — | | | | |
| `unity.md` | 0.2.1 | `9ea329d7` | an agent | 95 muscles, T-pose muscle values, 0.5 s LOD cross-fade, four influences above 0.001 match `ponko_unity`; the import command needs a Unity project and was not run |  |
| `storage.md` | — | | | | |
| `player-settings.md` | — | | | | |
| `options-page.md` | — | | | | |
| `captions.md` | — | | | | |
| `reflection.md` | — | | | | |
| `determinism.md` | 0.2.1 | `9ea329d7` | an agent | `Rng::unit_vec2` integer disk sampling, `world_hash` order-free sum match the sources; the 0.45 ms hash figure is dated, not re-measured |  |
| `spatial.md` | — | | | | |
| `pathfinding.md` | — | | | | |
| `fog.md` | — | | | | |
| `ai.md` | 0.2.1 | `9ea329d7` | an agent | node kinds, curves, parallel defaults (all/any), error path format (tests/ai.rs), two inline actions (SmallVec<[Act;2]>) match; "152 bytes plus 24 a node" had no test | #PR |
| `system-access.md` | — | | | | |
| `parallel-systems.md` | — | | | | |
| `headless.md` | — | | | | |
| `friends.md` | — | | | | |
| `multiplayer.md` | — | | | | |
| `replication.md` | — | | | | |
| `shared-levels.md` | — | | | | |
| `lockstep.md` | — | | | | |
| `messages.md` | — | | | | |
| `rollback.md` | — | | | | |
| `net-parts.md` | — | | | | |
| `servers.md` | — | | | | |
| `lobby.md` | — | | | | |
| `webrtc.md` | — | | | | |
| `online.md` | — | | | | |
| `cli.md` | — | | | | |
| `inspector.md` | — | | | | |
| `new-editor.md` | — | | | | |
| `rewind.md` | — | | | | |
| `debug-draw.md` | — | | | | |
| `hot-patching.md` | — | | | | |
| `screen-messages.md` | — | | | | |
| `profiling.md` | 0.2.1 | `9ea329d7` | an agent | profiler history (1,800 / 50,000 frames), mesh arena quarter headroom, GPU memory count twice a second, `system.every`, `turns`, MSAA field match |  |
| `control.md` | — | | | | |
| `agents.md` | 0.2.1 | `9ea329d7` | an agent | `dependencies` capped at 1000, screenshot `max_size` 1024, image diff `edge` 0 to 16 and eight regions match; `cargo test -p ponko_mcp --test agent_suite` run (see PR) |  |
| `packaging.md` | — | | | | |
| `steam.md` | — | | | | |
| `devices.md` | — | | | | |
| `crash-reports.md` | — | | | | |
| `problem-reports.md` | — | | | | |
| `clips.md` | — | | | | |
| `web.md` | — | | | | |
| `web-threads.md` | — | | | | |
| `ios.md` | 0.2.1 | `9ea329d7` | an agent | 120-tick smoke, mute variable, safe-area figures match `scripts/ios-simulator.sh`; the simulator run itself was not repeated |  |
| `android.md` | 0.2.1 | `9ea329d7` | an agent | version code formula, SDK 30/36, 16 KiB pages match `ponko_cli`; **wrong**: "a 3D game on a phone starts at `GraphicsQuality::Low` and lets the autotuner move the render scale": nothing picks a preset per platform, and `set_quality` pins the two settings the autotuner moves; the emulator run was not repeated | #PR |
| `consoles.md` | — | | | | |
| `ember-hop.md` | — | | | | |
| `shard-grove.md` | — | | | | |
| `legions.md` | — | | | | |
| `c-cpp.md` | — | | | | |
| `c-abi.md` | — | | | | |
| `api.md` | — | | | | |
| `naming.md` | 0.2.1 | `9ea329d7` | an agent | ABI version 2, the deprecated 0.2.0 aliases (prelude transforms and cameras, `ai::Key`, `skeleton2d::Key`, `anim::Joint`, `ui::UiTextAlign`) exist as described; `check-naming.py` and `--modules` pass |  |
| `performance.md` | — | | | | |
| `security.md` | 0.2.1 | `9ea329d7` | an agent | hello 64 bytes, challenge 41 (21+20), 16 / 256 answers a second, 64 network budgets, control endpoint 4 MiB lines and 32 connections, image limits 16 384 px / 512 MiB match; `check-fuzz-list.py` passes |  |
| `contributing.md` | — | | | | |
| `render-tests.md` | 0.2.1 | `9ea329d7` | an agent | tolerances (`REFERENCE` 12 levels / 0.75 %, `EFFECT_REFERENCE` 16 / 1.5 %, edge 1), the script's limits (32 levels, 15 %, 2 px), one device at a time by default match; `check-reference-images.py` passes; the Windows timings are a dated record |  |
| `known-content.md` | — | | | | |
| `validation-bundles.md` | — | | | | |
| `ui-accessibility.md` | — | | | | |
| `test-coverage.md` | — | | | | |
| `check-results/macos.md` | — | | | | |
| `check-results/linux.md` | — | | | | |
| `check-results/guide-review.md` | — | | | | |

## Partial reviews

Parts of chapters read against the code, for the next reviewer to start
from; the chapter's row stays `—` until all of it is read.

| Chapter | Part | Reviewed for | Commit | Findings |
|---|---|---|---|---|
| `drawing.md` | "Sprites and animations from Aseprite" | 0.2.1 | `9ea329d7` | tileset links 8 files deep, the absolute-link error and the C calls match `ponko_aseprite` and the header |
| `3d.md`, before it became several pages | "Light and shadows" to "The shader contract", "Global illumination", "Baked lighting" | 0.2.1 | `9ea329d7` | sun shadow defaults and clamps (60 units, 1 to 4 cascades, 256 to 4096 texels, 64 MB, refresh 1 to 8, sun size 0.53°, up to 10), cutout at 0.5, the 32-entry see-through window, point and spot lights (16 x 9 x 24 clusters, 12 of 24 shadow views, tiles 64 to 2048, atlas 4096), the material-inputs layout (12 + 16 vectors, 256 bytes), the GI grid (17 x 9 x 17 probes, 1024² shadow map) and the bake defaults (`directional`, `compress`) match the sources; measurements are dated, not re-measured |

