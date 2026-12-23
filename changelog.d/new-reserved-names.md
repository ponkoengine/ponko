<!-- area: Development and releases -->
### Fixed
- `ponko new` refuses names that Cargo or Windows can't use (`build`, `deps`,
  `examples`, `incremental`, `serde_json`, `con`, `aux`, `com1`, ...) before
  it writes anything, and suggests another. It used to make a project the
  first `cargo` command refused.
