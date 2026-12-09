### Fixed

- Web: the WebGL2 fallback asks the game's canvas again (for about a second) when the browser refuses a WebGL2 context, as it can right after losing a WebGPU device, instead of stopping the game at once; the startup error then gives the browser's own words (its `webglcontextcreationerror`) instead of wgpu's "webgl2 not available or canvas already in use", and a canvas that something on the page already took is named as such (#907).
