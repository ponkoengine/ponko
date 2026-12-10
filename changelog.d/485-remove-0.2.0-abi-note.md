<!-- area: C and C++ -->
### Changed
- `ponko_ctx_ui_push_screen` (the `bool` form) stays in ABI 2, deprecated, and ABI 3 removes it; STABILITY.md's "Planned for ABI 3" says so. The C ABI version stays 2 in 0.3.0: no exported function, struct layout or enum value changed.
