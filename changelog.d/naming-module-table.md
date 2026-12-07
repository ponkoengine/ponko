### Changed
- The guide's naming chapter (`book/src/naming.md`, "Prelude and service
  imports") now names every root module of `ponko` in its table of canonical
  modules, by area: it listed 11 areas, and modules such as `origin`,
  `water`, `video`, `ai` and `crash` had no row. `python3
  scripts/check-naming.py --modules` (in the Format job of
  `scripts/checks.yml`) fails when a root module of the API snapshot has no
  row, so a new module gets one in the pull request that adds it.
