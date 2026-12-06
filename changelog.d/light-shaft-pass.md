<!-- area: Rendering -->
### Added
- `Sky::light_shaft_mode` (`LightShaftMode`): the light shafts can be marched
  in a pass of their own at half or a quarter of the resolution
  (`LightShaftMode::Half`, `Quarter`), once per block of pixels, instead of in
  every surface and every see-through layer over it. Solid surfaces use only
  the blocks whose rays end near them and march themselves at depth edges, so
  thin objects in front of bright shafts keep sharp edges. On a forest and a
  lake behind three panes of glass the shafts' GPU cost fell from 5.7 ms to
  2.4 ms (`Half`) at 1920 x 1080 and from 19.4 ms to 7.6 ms at 3456 x 2234
  (Apple M4 Max). The default stays `InMaterial`, the picture games had; on
  WebGL2, GPUs with too few texture slots, target cameras, the sky and held
  items the materials march as before. From C:
  `ponko_ctx_set_light_shaft_mode` and `ponko_ctx_light_shaft_mode`
  (`PonkoLightShaftMode`); from C++ `ctx::set_light_shaft_mode`.
- `examples/light_shafts.rs`: the scene the shafts' cost is measured on.
