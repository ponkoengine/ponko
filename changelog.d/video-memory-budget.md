<!-- area: Rendering -->
### Added
- `Graphics::video_memory()` now answers on macOS and iOS (Metal: the
  device's recommended working set is the budget, its allocated size what
  the game uses) and on the Vulkan backend (`VK_EXT_memory_budget`, the
  largest device-local heap), not only on Windows. A Vulkan driver without
  that extension, or one where wgpu keeps it off (Mesa's RADV for now),
  still gives `None`, as do OpenGL, browsers and headless runs. The Vulkan
  path compiles for Linux and Windows but has not been run on a real GPU
  yet.
- `perf::VideoMemory::shared`: `true` when the GPU shares the computer's
  memory (Apple silicon, integrated GPUs), so a settings screen can say
  "of 24 GB shared" instead of "24 GB card". Then `total` is the computer's
  memory. It is `false` for a discrete card, and defaults to `false` when
  an older saved `VideoMemory` is read.
