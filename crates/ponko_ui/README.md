# ponko_ui

The UI of the [Ponko](https://ponko.dev/) engine: the tree of widgets, its
layout, focus, animations and files. A game doesn't depend on this crate:
`ponko` has everything in it at `ponko::ui`.

- `src/ui/retained.rs` is `Ui`: the nodes, the screens over each other, who has
  the pointer and the focus, and a frame of input. `build.rs`, `layout.rs` and
  `widgets.rs` are how a game makes nodes, `retained_layout.rs` lays them out
  (with Taffy).
- `src/ui/widget_look.rs` says how each widget looks in each state;
  `window.rs`, `table.rs`, `chart.rs` and `color_picker.rs` are the large ones.
- `src/ui/file.rs` and the files that begin with `file_` read screens from JSON,
  `theme_file.rs` a theme.
- `src/ui/anim.rs` and `fly.rs` animate, `rich.rs` reads the tags in a text,
  `pin.rs` keeps what is pinned to things in the world.
- `src/ui/access.rs` is the tree for screen readers; with the feature
  `accessibility`, `access_native.rs` gives it to the system.
- `src/binding_names.rs` has the names of keys and buttons in the player's
  language.

It knows no window, GPU, sound player or asset folder. The engine feeds it
input, gives it the files and pictures it asks for and draws it:
[src/ui](../../src/ui).
