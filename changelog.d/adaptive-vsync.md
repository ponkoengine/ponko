### Added

- `Graphics::set_adaptive_vsync`: with vsync on, a late frame is shown at once instead of waiting for the next refresh (relaxed FIFO where the surface offers it), and `Graphics::present_support` says which presentation modes the window's surface offers.
- `Monitor::variable_refresh`: the variable refresh range a display reports (G-Sync Compatible, FreeSync, Adaptive-Sync from the EDID on Windows; ProMotion and Adaptive-Sync from the screen's refresh intervals on macOS), and `RefreshRange::frame_cap_hz`, a frame cap just under its top.
