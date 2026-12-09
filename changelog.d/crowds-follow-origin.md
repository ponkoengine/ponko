### Fixed
- Crowds follow a world origin shift (`ponko::origin::shift`, #738). On the
  GPU path a compute pass moves both record buffers where they are, so no
  character is sent again and their clips play on without restarting; the
  CPU path moves its copy. Before, a crowd stayed at its old coordinates.
