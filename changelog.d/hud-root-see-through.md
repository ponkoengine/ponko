<!-- area: UI, text and input -->
### Fixed
- A HUD no longer hides the game (#796). A root shown with `show_hud`
  that fills the window (`UiLayout::fill()`, padding allowed; C/C++
  `ui::fill()`) and that was never given a background now draws no
  background of its own, so the scene shows around its labels. Before, the
  guide's own HUD pattern covered the whole window in the theme's opaque
  panel color. **This changes pictures:** games whose full-window HUD root
  had no background set now show the scene behind it. To get the old look
  back, give that root a background: `.background(ctx.ui.theme().panel)`
  in Rust, or `ui.set_paint(root, ponko::ui::paint(ui.resolved_paint(root)))` in C++
  (`ponko_ctx_ui_set_paint` in C). Any background a game sets is drawn as
  before, including the theme's own panel color. Roots pushed as screens
  (menus, pause screens), HUD roots smaller than the window (a box in a
  corner) and roots with a texture keep their panel. Nothing in the API
  or the C ABI changes; the `.background(Color::TRANSPARENT)` the guide
  added for #722 is no longer needed.
