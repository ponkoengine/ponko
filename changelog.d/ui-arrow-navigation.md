### Added

- **UI neighbours.** `Ui::set_neighbor(id, UiDirection::Up, Some(other))`
  names the control the focus goes to from another in a direction, for layouts
  where position isn't enough (a menu that wraps around). In C,
  `ponko_ctx_ui_set_neighbor`; in C++, `tree.set_neighbor`.

### Fixed

- **The arrow keys and d-pad skip no controls.** On a settings page, Down and
  Up passed over controls narrower than the ones above and below them, such as
  a toggle between two sliders. They now go to the nearest control in line, and
  the rows a scroll area hides come before a button past it.
