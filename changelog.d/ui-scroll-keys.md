### Added

- **Scroll areas work without a mouse.** A scroll area that holds only text
  takes the focus while its content doesn't fit: the arrows and the d-pad
  scroll it, and a press at the end moves on. `Ui::set_scroll_focus` decides it
  per area (C: `ponko_ctx_ui_set_scroll_focus`).
- Page Up, Page Down, Home and End scroll the area the focus is on or in, or
  move a list's choice, and the right stick scrolls it. `UiHeldInput` has
  `page` and `right_stick`; `PonkoUiInputEx` version 3 has the same.
