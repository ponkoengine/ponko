### Added
- STABILITY.md, "After 1.0": what a patch, a minor and a major release may
  change for the Rust API, the C ABI, the C++ wrapper, saved worlds, scenes,
  prefabs and asset packs, the network protocols and MCP, with the
  deprecation period, what `unstable_` means, the MSRV rule, the support
  periods and the platform tiers. Each promise names the check that holds it.
- Compatibility fixtures from every release (`tests/fixtures/releases/<tag>/`),
  recorded from the tag's own engine by `scripts/release-fixtures.py
  generate`, and the tests that read them: every release's saved worlds,
  scenes, prefabs and packs load with the same meaning
  (`tests/release_compat.rs`), every release's hello is answered or refused
  by its protocol version and its refusal is read, and `include/ponko.h`
  keeps every declaration each release of the same ABI version shipped.
  `release-fixtures.py check` fails when a tag has no fixtures or a
  recorded file changed; the `compat` job runs it all, and RELEASING.md
  records a new release's fixtures.
- `scripts/semver-checks.py`: from 1.0 on, a break on `main` fails unless
  `main`'s version is already the next major.
