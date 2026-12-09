### Security
- serde_json is now 1.0.157 (the lowest version every crate of the workspace
  asks for), past three RustSec advisories against 1.0.154: RUSTSEC-2026-0649,
  RUSTSEC-2026-0650 (a crafted input could overflow the stack past the
  nesting limit) and RUSTSEC-2026-0659. The manifests ask for serde 1.0.230,
  the release the lockfile already has, and pin-project-lite moves off a
  yanked release (0.2.19). `cargo deny --locked check -D warnings` passes
  again.
