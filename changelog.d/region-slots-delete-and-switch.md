<!-- area: Assets, scenes and saves -->
### Fixed
- `Storage::delete_world` deletes a slot that was saved by region more than
  once, with whatever an interrupted write left. It stopped at the manifest's
  backup and left a slot that was listed but didn't load.
- A crash while a slot switches between a region save and a single file no
  longer brings back the older save: `Ctx::load_world` loads the newer of the
  two, or the other one if the newer can't be read.
