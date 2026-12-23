<!-- area: UI, text and input -->
### Breaking changes
- `UiInput` has a new field, `keys_held`.
  It holds the arrows, d-pad, left stick, Backspace and Delete as they are down now, and the UI steps and repeats from it. The engine fills it. Code that ends a `UiInput` with `..Default::default()` is unaffected.
  Instead: end the literal with `..Default::default()`.
  Before:
  ```rust
  let input = UiInput { pointer, pressed, held, released, /* every other field */ captured };
  ```
  After:
  ```rust
  use ponko::ui::UiInput;
  let input = UiInput { pointer: vec2(20.0, 20.0), pressed: true, ..Default::default() };
  # let _ = input;
  ```

### Added
- `Ui::set_navigation` with `UiNavigation`: the delay and rate of held keys, the gamepad buttons that confirm, cancel and open a context menu, and whether the left stick moves the focus. In C, `ponko_ctx_ui_set_navigation` and `PonkoUiNavigation`; in C++, `tree.set_navigation`. `PonkoUiInputEx` version 2 has what is held (#1128, #1150).

### Fixed
- Backspace, Delete, the arrow keys and the d-pad repeat while held in the UI's text fields, lists, grids, sliders, number fields and menus. Before, holding one did a single step (#1128).
- The left stick moves the focus in menus, as the guide said it did (#1150).
