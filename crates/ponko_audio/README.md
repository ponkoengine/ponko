# ponko_audio

The sound player of the [Ponko](https://ponko.dev/) engine. A game doesn't
depend on this crate: `ponko` has everything in it at `ponko::audio`.

- `src/backend.rs` plays sounds with Kira: voices and their limit, music on
  its beat, the output device. `src/silent.rs` stands in for it without the
  feature `audio`.
- `src/bus.rs`, `src/bus_effects.rs` and `src/tracks.rs` are the mixer's
  buses, what is on them, and the Kira track of each.
- `src/sound_file.rs`, `src/slices.rs`, `src/stream_decoder.rs` and
  `src/chunked.rs` decode a file: whole, in slices, on a thread, or a packet at
  a time where there is no thread.
- `src/web_output.rs` is the output of a web page.

It knows no assets, world or listener. Loading a sound by name, where one is
heard from and what a wall does to it is in [src/audio](../../src/audio) of the
engine.
