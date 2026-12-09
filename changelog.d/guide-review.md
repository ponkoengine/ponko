### Added
- A record of which guide chapters were read against which release
  (`book/src/check-results/guide-review.md`), checked by
  `scripts/guide-review.py`: `--stale` lists the chapters not reviewed for
  the current minor (a step of a minor release in RELEASING.md), `--changed`
  the reviewed chapters whose text or cited tests moved since their review.
