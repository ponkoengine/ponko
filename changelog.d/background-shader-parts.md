<!-- area: Rendering -->
### Changed
- Switching between a tent shadow filter (`ShadowFilter::Tent5`, `Tent7`) and
  another, or between `LightShaftMode::InMaterial` and a pass, no longer stops
  the frames while every material shader is composed again. The new pipelines
  (with the stencil materials' and crowds' that draw with them) are built on
  threads of their own, never on the frame's thread pool, while the frames
  keep drawing with the old ones (a tent drawn as `Softest`'s filter, the
  shafts marched in the material); they are drawn once all are built.
  Shaders made meanwhile are composed for the new parts at once. The sets
  drawn before are kept, so switching back is immediate.
  `Graphics::warm_render_pipelines_for` counts a rebuild in progress, so a
  loading screen can wait for it. Measured in a 3D game on a GTX 1650 SUPER
  (Vulkan, about 1,240 material pipelines): the switch froze the window for
  about 75 s with a cold driver cache and 2 to 6 s with a warm one; it now
  leaves one frame of under a second and the frames run on. The first frame's
  parts are still composed inside it while there are at most 8 shader sets.
