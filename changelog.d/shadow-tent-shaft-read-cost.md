<!-- area: Rendering -->
### Changed
- Material shaders have the sun shadows' tent filters (`ShadowFilter::Tent5`,
  `Tent7`) only while one is chosen, and read the light shafts' own pass
  (`LightShaftMode::Half`, `Quarter`) only while it runs. Their code cost every
  pixel that looks up the sun's shadow (the opaque pass, and the depth prepass
  and shadow maps of materials whose `surface` calls `sunlight`) and every
  opaque pixel, even with the default filter and shaft mode: about 0.45 ms of a
  15 ms frame on a GTX 1650 SUPER at 1080p (issue #923). Switching between a
  tent and another filter, or between `InMaterial` and a pass, now composes the
  material shaders again and rebuilds their pipelines, as changing the sample
  count does. Pictures are unchanged.
