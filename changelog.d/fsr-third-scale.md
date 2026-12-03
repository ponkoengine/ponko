<!-- area: Rendering -->
### Fixed

- `Upscaler::Fsr` at a third of the window's size now runs FSR when the render width is rounded down (2560 / 3 = 853 pixels): it fell back to the engine's temporal upscaler.
