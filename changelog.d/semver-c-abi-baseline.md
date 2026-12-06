### Fixed
- The Semver check's C ABI growth exception compares `ponko_ffi` with the
  baseline's source: a `#[repr(C)]` enum that renumbers an existing value, or
  a versioned descriptor whose `impl Versioned` no longer reads an older
  version the same way, is a break again, even when the tool only reports
  an added value or field. `semver-checks.py ffi-growth OUTPUT REV` classifies
  a saved `ponko_ffi` run against a tag or commit (#838).
