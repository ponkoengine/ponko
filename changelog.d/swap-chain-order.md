<!-- area: Rendering -->
### Fixed
- Vulkan: a window whose swap chain no longer fits it (while it is resized or
  moved to another monitor) no longer stops the game with a GPU error. The
  image already taken is shown first and the swap chain is made again after
  it, once: a driver that calls every image "suboptimal" isn't asked again
  each frame.
- Frame generation on Windows and Linux makes the window's swap chain again
  when a late image finds it outdated or lost, instead of showing nothing
  until the next resize.
