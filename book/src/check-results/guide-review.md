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

| Chapter | Reviewed for | Commit | By | Findings | Fixes |
|---|---|---|---|---|---|
| `introduction.md` | — | | | | |
| `getting-started.md` | — | | | | |
| `key-concepts.md` | — | | | | |
| `tutorial-2d.md` | — | | | | |
| `tutorial-3d.md` | — | | | | |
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
| `camera-ui.md` | — | | | | |
| `ui.md` | — | | | | |
| `ui-widgets.md` | — | | | | |
| `ui-animation.md` | — | | | | |
| `localization.md` | — | | | | |
| `drawing.md` | — | | | | |
| `tiles.md` | — | | | | |
| `skeleton2d.md` | — | | | | |
| `physics.md` | — | | | | |
| `viewports.md` | — | | | | |
| `3d.md` | — | | | | |
| `physics3d.md` | — | | | | |
| `navigation3d.md` | — | | | | |
| `crowds.md` | — | | | | |
| `water.md` | — | | | | |
| `xr.md` | — | | | | |
| `audio.md` | — | | | | |
| `video.md` | — | | | | |
| `loading.md` | — | | | | |
| `streaming.md` | — | | | | |
| `data-files.md` | — | | | | |
| `asset-sources.md` | — | | | | |
| `mods.md` | — | | | | |
| `scenes.md` | — | | | | |
| `blender.md` | — | | | | |
| `unity.md` | — | | | | |
| `storage.md` | — | | | | |
| `reflection.md` | — | | | | |
| `determinism.md` | — | | | | |
| `spatial.md` | — | | | | |
| `pathfinding.md` | — | | | | |
| `ai.md` | — | | | | |
| `system-access.md` | — | | | | |
| `parallel-systems.md` | — | | | | |
| `headless.md` | — | | | | |
| `multiplayer.md` | — | | | | |
| `replication.md` | — | | | | |
| `networking.md` | — | | | | |
| `servers.md` | — | | | | |
| `lobby.md` | — | | | | |
| `webrtc.md` | — | | | | |
| `online.md` | — | | | | |
| `cli.md` | — | | | | |
| `inspector.md` | — | | | | |
| `editor.md` | — | | | | |
| `debug-draw.md` | — | | | | |
| `hot-patching.md` | — | | | | |
| `profiling.md` | — | | | | |
| `control.md` | — | | | | |
| `agents.md` | — | | | | |
| `packaging.md` | — | | | | |
| `steam.md` | — | | | | |
| `crash-reports.md` | — | | | | |
| `web.md` | — | | | | |
| `web-threads.md` | — | | | | |
| `ios.md` | — | | | | |
| `android.md` | — | | | | |
| `ember-hop.md` | — | | | | |
| `shard-grove.md` | — | | | | |
| `legions.md` | — | | | | |
| `c-cpp.md` | — | | | | |
| `c-abi-1.0.md` | — | | | | |
| `api.md` | — | | | | |
| `performance.md` | — | | | | |
| `security.md` | — | | | | |
| `naming.md` | — | | | | |
| `migrating-to-0.1.md` | — | | | | |
| `release-0.2.md` | — | | | | |
| `migrating-to-0.2.md` | — | | | | |
| `contributing.md` | — | | | | |
| `render-tests.md` | — | | | | |
| `known-content.md` | — | | | | |
| `validation-bundles.md` | — | | | | |
| `ui-accessibility.md` | — | | | | |
| `test-coverage.md` | — | | | | |
| `check-results/macos.md` | — | | | | |
| `check-results/linux.md` | — | | | | |
| `check-results/guide-review.md` | — | | | | |
