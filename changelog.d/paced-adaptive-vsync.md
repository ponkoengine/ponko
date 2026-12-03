### Added

- macOS: adaptive vsync on a variable refresh display in fullscreen presents frames paced (`presentDrawable:afterMinimumDuration:`) at `Graphics::set_present_rate`, so frames held to a rate reach the screen evenly; `Graphics::presented_intervals_ms` reads back the intervals the display really showed.
