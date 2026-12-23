### Fixed
- A binary save that would unpack to far more than its size (over 64 MiB and
  32 times the file) is refused with an error instead of filling the memory.
- A replication client keeps history only for the entities it received,
  however high their ids are.
