<!-- area: UI, text and input -->
### Fixed
- A screen or HUD root hidden with `display: none` (`UiLayout::hidden()`) is
  no longer drawn: Taffy lays a root out whatever its display says, so its
  background and padding stayed on screen as an empty box. Hidden nodes
  and everything inside them now get an empty rectangle and are neither
  drawn nor hit.
- Rich text in a button (or another control) and in a label with
  `set_label_vertical_center` sits in the middle of its height, as plain
  text does; it was drawn at the top.
- Wrapped rich text with bold or italic runs no longer breaks a line early:
  the wrapper added a bold run's extra width and an italic run's lean once
  per word, but the line is laid out with them once. A label with a fixed
  size inside a scroll area also stops growing the area's scroll extent
  by a line it doesn't have (#750).
