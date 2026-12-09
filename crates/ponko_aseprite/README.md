# ponko_aseprite

Decodes Aseprite source files (`.aseprite`, `.ase`) into sprite sheets
without an Aseprite installation: every frame on a whole canvas, the tags
(direction and repeats), slices, tilesets and, on request, each visible
layer, with the same JSON metadata Aseprite's own export writes.

It is part of [Ponko](https://ponko.dev/)'s asset pipeline, not something a
game depends on directly. `ponko cook` uses it to turn `hero.aseprite` into
`hero.json` and `hero.png`, and the engine's `aseprite-source` feature uses
it to load the source file itself while you develop, with hot reload. The
guide's "Drawing" chapter has both:
<https://ponko.dev/guide/drawing.html>.
