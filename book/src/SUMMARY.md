# Summary

[Introduction](introduction.md)

# Start here

- [Getting started](getting-started.md)
- [Key concepts](key-concepts.md)
- [The calls on one page](cheatsheet.md)
- [Conventions: units, axes, names](conventions.md)
- [Tutorial: a first 2D game](tutorial-2d.md)
- [Tutorial: a first 3D game](tutorial-3d.md)
- [A small 3D adventure, from start to download](small-adventure.md)
- [Starter kits](kits.md)
  - [Platformer](kit-platformer.md)
  - [Top-down](kit-top-down.md)
  - [Adventure](kit-adventure.md)
  - [First person](kit-first-person.md)
- [A game of building](builder-games.md)
- [Cookbook: small recipes](cookbook/index.md)
  - [Moving things](cookbook/moving.md)
  - [Fighting and collecting](cookbook/gameplay.md)
  - [Time and timers](cookbook/time.md)
  - [Menus and screens](cookbook/menus.md)
  - [Cameras](cookbook/camera.md)
  - [Bodies and collisions](cookbook/physics.md)
  - [In 3D](cookbook/three-d.md)
  - [Levels and objects](cookbook/world.md)
  - [Sound and saves](cookbook/sound-and-saves.md)
  - [Bigger systems](cookbook/systems.md)
- [Troubleshooting](troubleshooting.md)
- [Coming from Bevy](from-bevy.md)
- [Ponko vs Bevy vs Unity](comparison.md)

# Core concepts

- [Ctx and its services](services.md)
- [Entities, components, queries](ecs.md)
- [Systems and the frame](systems.md)
  - [Plugins for other crates](plugins.md)
- [Game states: menus, loading, playing, paused](states.md)
- [Events: messages between systems](events.md)
- [The simulation clock](sim-clock.md)
- [Tweens: things on their way](tweens.md)
- [Timelines: things animated by keys](timelines.md)
- [Sequences: one thing after another](sequences.md)
- [Paths: things that go along a line](paths.md)
- [Roads and rails](roads.md)
- [The entity hierarchy](hierarchy.md)
- [Attachments: things that follow things](attachments.md)
- [Handles: freeing what you made](handles.md)
- [When something fails: reading the message](errors.md)

# Input, window and UI

- [Window service](window.md)
  - [HDR displays](hdr.md)
- [Input: keyboard, mouse, gamepads](input.md)
- [Named input actions](actions.md)
- [Controllers: rumble, prompts, motion, players](controllers.md)
- [Touch: gestures and on-screen controls](touch.md)
- [Click and drag things](pointer.md)
- [Camera, text and UI](camera-ui.md)
- [Retained game UI](ui.md)
  - [Menus as files](ui-files.md)
  - [One menu for every screen](ui-layout.md)
  - [Themes and styles](ui-themes.md)
  - [Widget gallery](ui-widgets.md)
  - [UI animation](ui-animation.md)
  - [Localization](localization.md)

# 2D

- [Drawing](drawing.md)
- [Sprite sheets, animation, tilemaps](tiles.md)
- [2D skeletons: bones, skinned sprites and blending](skeleton2d.md)
- [Physics: bodies that fall, stack and bounce](physics.md)
- [Several cameras: split screen and minimaps](viewports.md)

# 3D

- [3D: the first scene](3d.md)
- [Models and materials](3d-models.md)
  - [Materials as files](materials.md)
- [Animated characters](3d-animation.md)
  - [Crowds: thousands of animated characters](crowds.md)
- [Light and shadows](3d-light.md)
  - [Global illumination and baking](3d-bake.md)
- [Sky, fog and weather](3d-sky.md)
- [The 3D camera](3d-camera.md)
- [The picture: exposure, colour, glow](3d-picture.md)
- [Graphics quality and cost](3d-quality.md)
- [Particles, trails, decals and text](3d-effects.md)
- [Terrain and big worlds](terrain.md)
  - [Grass and flowers](grass.md)
- [Thousands of things](3d-crowds.md)
- [Shaders of your own](3d-shaders.md)
- [The project file](project.md)
- [The look of a level](looks.md)
- [Drawn and retro styles](styles.md)
- [3D physics: bodies, terrain, characters and vehicles](physics3d.md)
- [Block maps: levels to walk in, built of blocks](blocks.md)
- [3D navigation meshes](navigation3d.md)
- [Water: lakes, rivers and seas](water.md)
- [VR and XR: where the engine stands](xr.md)

# Sound and video

- [Sound](audio.md)
- [Video: intros and screens in the world](video.md)

# Assets, scenes and saves

- [Loading screens: asset groups with progress](loading.md)
- [Streaming: memory budgets and loading without waiting](streaming.md)
- [Data files: tune without restarting](data-files.md)
- [Tables from a spreadsheet](tables.md)
- [Import settings: what an asset is meant to be](import.md)
- [Asset sources: assets that don't live in `assets/`](asset-sources.md)
  - [Mods: what players can add and change](mods.md)
- [Scenes and prefabs](scenes.md)
- [From Blender to the game](blender.md)
- [Importing from Unity](unity.md)
- [Saves and settings](storage.md)
  - [Player settings](player-settings.md)
  - [Options page](options-page.md)
  - [Captions](captions.md)
- [Reflection: components as JSON](reflection.md)
- [Randomness, determinism and saving](determinism.md)

# Simulation at scale

- [Spatial queries](spatial.md)
- [Pathfinding with flow fields](pathfinding.md)
- [Fog of war](fog.md)
- [Game AI: behaviour trees and utility scoring](ai.md)
- [Declared system access](system-access.md)
- [Parallel systems](parallel-systems.md)
- [Headless runs and testing](headless.md)

# Multiplayer

- [A small game with friends](friends.md)
- [Multiplayer: pick a model](multiplayer.md)
  - [Replication: the server owns the world](replication.md)
  - [Levels in multiplayer](shared-levels.md)
  - [Lockstep: every machine runs the game](lockstep.md)
  - [Application messages](messages.md)
  - [Rollback](rollback.md)
  - [Parts for your own protocol](net-parts.md)
  - [Dedicated servers](servers.md)
  - [Lobbies, matchmaking and relays](lobby.md)
  - [Peer to peer over WebRTC](webrtc.md)
  - [Putting a game online](online.md)

# Tools

- [The `ponko` command](cli.md)
- [The inspector: look inside a running game](inspector.md)
- [The editor](new-editor.md)
- [Rewind: going back in time](rewind.md)
- [Debug drawing](debug-draw.md)
- [Changing code while the game runs](hot-patching.md)
- [What the game says is wrong](screen-messages.md)
- [Performance and profiling](profiling.md)
- [Tools and agents: the control endpoint](control.md)
- [Working with AI agents (MCP)](agents.md)

# Shipping

- [A complete game, packaged](packaging.md)
  - [Shipping on Steam](steam.md)
- [Ready for the Steam Deck and phones](devices.md)
- [Crash reports](crash-reports.md)
- [Problem reports](problem-reports.md)
- [Clips](clips.md)
- [Web builds: games in the browser](web.md)
  - [Threads on the web](web-threads.md)
- [iOS: games on iPhone and iPad](ios.md)
- [Android: games on phones and tablets](android.md)
- [PlayStation, Xbox and Switch](consoles.md)

# Complete games

- [Ember Hop: a platformer, start to finish](ember-hop.md)
- [Shard Grove: a 3D game, start to finish](shard-grove.md)
- [Legions: 100,000 units that replay bit for bit](legions.md)

# Other languages

- [C and C++](c-cpp.md)
  - [The C ABI](c-abi.md)

# Reference

- [API reference](api.md)
- [Naming](naming.md)
- [Maturity levels](maturity.md)
- [Performance and benchmarks](performance.md)
- [Security: what reads untrusted bytes](security.md)

# For engine contributors

- [Contributing](contributing.md)
  - [GPU regression tests](render-tests.md)
  - [Well-known content](known-content.md)
  - [Validation bundles](validation-bundles.md)
  - [Screen reader records](ui-accessibility.md)
  - [Workspace test coverage](test-coverage.md)
  - [Check results: macOS](check-results/macos.md)
  - [Check results: Linux](check-results/linux.md)
  - [Check results: guide review](check-results/guide-review.md)
