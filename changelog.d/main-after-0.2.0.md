### Changed
- `main` is at version 0.2.0 plus the changes listed in `changelog.d/`, now that 0.2.0 is on crates.io: the crates' versions, `CHANGELOG.md`'s `[0.2.0]` section (from the release branch) and the fragments that release folded in. The guide, the README and the project templates no longer tell people to install the release candidate (`--version 0.2.0-rc.1`) or say that 0.2.0 is not released yet; plain `cargo install ponko_cli` and `cargo add ponko` give 0.2.0.

### Fixed
- `cargo install ponko_cli --locked` (and `ponko_mcp`) no longer warns that `serde`, `serde_core` and `serde_derive` 1.0.229 are yanked: the lock file has 1.0.230. 0.2.0 was published with the yanked version locked; the build still works, the warning goes with 0.2.1.
