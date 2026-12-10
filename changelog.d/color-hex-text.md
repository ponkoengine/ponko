### Added
- `Color` implements `Display`: `to_string()` writes lowercase hex text,
  `#rrggbb`, or `#rrggbbaa` when it is not opaque, which parses back to the
  same color for channels that are whole bytes.
