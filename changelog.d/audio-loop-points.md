<!-- area: Audio -->
### Fixed
- Loop points that make no loop (`Audio::set_loop` with the end at or before the start, or the start past
  the end of the sound, also after hot reload brought a shorter file) no longer stop every sound or freeze
  the game: the whole sound loops instead, and a message names the values. An end past the end of the sound
  is the end of the sound. The same on every platform; an empty looping sound simply ends.
