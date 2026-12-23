### Added
- `ctx.storage.take_write_errors()` (C `ponko_ctx_storage_take_write_errors`,
  C++ `ctx.storage_take_write_errors`): the writes that failed after their call
  returned, each with its file. In a browser these are the writes the browser
  rejected (the site's storage is full), on the desktop the background and
  region saves whose job failed.

### Changed
- In a browser, a write the browser rejects is taken back: reading the file
  gives what is really stored, not the bytes that will be gone after a reload.
- In a browser, all files of a save slot are stored in one transaction, a
  save by region included, so a slot is the old save or the new one whole.

### Fixed
- In a browser, a save that didn't fit the site's storage was reported nowhere
  but the console, and looked saved until the next visit.
- In a browser, a save by region one of whose files was rejected could replace
  the good save before it with one that didn't load.
