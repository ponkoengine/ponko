<!-- area: Assets, scenes and saves -->
### Added
- `WorldCapture` (in `ponko::reflect`) copies a world's reflected
  components on the game thread, column by column, and builds the save,
  the hash parts and the arrangement from the copy on any thread: the same
  as `World::save`, `WorldHashParts::of` and `World::save_arrangement` at
  the capture. Its memory is reused by the next capture.
- `WorldCopy` and `World::copy_into` (in `ponko_ecs`): a reusable,
  read-only copy of a world's entities, arrangement and chosen components.
- `Storage::save_world_by_region` saves a slot as a folder with one file
  per `SaveRegion` key and a manifest written last: regions whose content
  didn't change aren't written again, and a crash part way leaves the slot
  as it was. `Storage::add_save_section` adds state kept outside the world
  (`SaveSection`): captured on the game thread, written on the job, and
  restored by `Ctx::load_world`. `RegionSaveStats` says what was written.
- `ponko_bench --bin capture` measures each stage of a save and a lockstep
  join capture at a given entity count.

### Changed
- `Storage::save_world_in_background` only copies the world on the game
  thread; the save is built on the job. For 1,000,000 entities the game
  thread's pause went from 13.4 s to 15 ms (100,000: 0.7 s to 2 ms).
- A lockstep join's capture on the host's game thread is a `WorldCapture`;
  the save, the hash's parts and the arrangement are made on the job.
  For 1,000,000 entities the pause went from 4.2 s to 14 ms.
