<!-- area: Development and releases -->
### Fixed
- `ponko new --server` makes a project that compiles again: its two `match`es
  on `net::MessageEvent`, now `#[non_exhaustive]`, have a wildcard arm.
- `python3 scripts/run-checks.py --quick` builds every project template on
  every OS, so a change to the engine's API can't break one unnoticed.
