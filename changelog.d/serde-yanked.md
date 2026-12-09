### Fixed
- `cargo install ponko_cli --locked` (and `ponko_mcp`) no longer warns that `serde`, `serde_core` and `serde_derive` 1.0.229 are yanked: the lock file has 1.0.230. 0.2.0 was published with the yanked version locked; its build still works, and the warning goes with 0.2.1.
