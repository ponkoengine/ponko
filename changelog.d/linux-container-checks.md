### Added
- `scripts/linux-container.sh`: the Linux side of the list of checks in a container from any
  machine with Docker (colima on a Mac): Debian 13 with Mesa's lavapipe and llvmpipe, Xvfb,
  a headless Wayland compositor and PipeWire. One command runs the list, the `render::`
  tests on Vulkan and OpenGL, the reference games on X11 and Wayland with screenshots, and
  a package played on Fedora. The guide's "Linux in a container" says what it can and
  can't stand in for; the first run is in "Check results: Linux".
