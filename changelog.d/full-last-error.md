<!-- area: C and C++ -->
### Fixed
- `ponko_last_error()`, `ponko_last_error_path()` and C++'s
  `ponko::error::what()` return the whole text. They were cut at 511 bytes
  without a mark, which hid the end of longer messages: the advice for a
  missing file, the rest of a shader's log.
