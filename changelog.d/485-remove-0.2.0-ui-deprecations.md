<!-- area: UI, text and input -->
### Breaking changes
- `Ui::push_screen(root, bool)` and the C++ `ponko::ui::tree::push_screen(id, bool)` overload are removed.
  0.2.0 deprecated the `bool` for a named mode. The C function `ponko_ctx_ui_push_screen` stays exported, unchanged, until ABI 3, because within ABI 2 releases only add functions (STABILITY.md, "Planned for ABI 3"); a program built against the ABI 2 header keeps working.
  Instead: `push_modal(root)` for a dialog, `push_modeless(root)` for a menu or page, or `push_screen_with_mode(root, mode)` (C++: `push_screen(root, ponko::ui::screen_mode::modal)`; C: `ponko_ctx_ui_push_screen_with_mode`).
  Before:
  ```rust
  ctx.ui.push_screen(dialog, true);
  ctx.ui.push_screen(menu, false);
  ```
  After:
  ```rust
  # let (dialog, menu) = (ctx.ui.root().id(), ctx.ui.root().id());
  ctx.ui.push_modal(dialog);
  ctx.ui.push_modeless(menu);
  ```
- `UiLayout::custom`, `UiLayout::style`, `UiLayout::style_mut` and `UiLayout::into_style` are removed.
  They hand out Taffy's types, so 0.2.0 renamed them `unstable_*` to say a Ponko release may change them with Taffy (STABILITY.md, "Unstable").
  Instead: `UiLayout::unstable_custom`, `unstable_style`, `unstable_style_mut` and `into_unstable_style`, or a stable preset (`UiLayout::row`, `column`, `fill`, ...) where one fits.
  Before:
  ```rust
  let mut layout = UiLayout::custom(style);
  layout.style_mut().flex_grow = 1.0;
  ```
  After:
  ```rust
  # let style = ponko::ui::unstable_taffy::Style::default();
  let mut layout = UiLayout::unstable_custom(style);
  layout.unstable_style_mut().flex_grow = 1.0;
  ```
- The immediate widgets' `panel`, `label` and `button` methods on `ctx.ui.immediate`, which took the graphics and input services as arguments, are removed.
  0.2.0 deprecated them for `ctx.immediate_ui()`, which borrows the services itself.
  Instead: `ctx.immediate_ui().panel(rect)`, `.label(pos, text)` and `.button(rect, label)`; keep `let mut ui = ctx.immediate_ui();` for several widgets.
  Before:
  ```rust
  ctx.ui.immediate.panel(&mut ctx.gfx, Rect::new(10.0, 10.0, 200.0, 120.0));
  if ctx.ui.immediate.button(&mut ctx.gfx, &ctx.input, Rect::new(20.0, 20.0, 100.0, 32.0), "Pause") {
      ctx.time.pause();
  }
  ```
  After:
  ```rust
  let mut ui = ctx.immediate_ui();
  ui.panel(Rect::new(10.0, 10.0, 200.0, 120.0));
  if ui.button(Rect::new(20.0, 20.0, 100.0, 32.0), "Pause") {
      ctx.time.pause();
  }
  ```
