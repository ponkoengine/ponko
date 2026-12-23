### Changed
- When more point and spot lights ask for shadows than
  `Lighting::light_shadow_views` allows, a shadow that passes from one light on
  screen to another fades out and in over a quarter of a second instead of
  popping.

### Fixed
- Shadowed point and spot lights that no camera sees no longer take shadow
  views from those on screen: a lamp behind the camera could leave a visible one
  further away without a shadow. Skipping them also saves drawing their shadow
  maps. With global illumination on, lights that only its probes see take the
  views that are left.
- A shadowed light hidden by a scale of zero takes no shadow views.
