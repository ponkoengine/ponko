<!-- area: UI, text and input -->
### Breaking changes
- `d3::TextAlign` (`Left`, `Center`, `Right`) is removed: 3D text takes `text::TextAlign` (`Start`, `Center`, `End`), the enum UI labels take.
  Start and end follow each line's writing direction. A right-to-left line (Arabic, Hebrew) set to `Start` lines up along the block's right edge, as in the UI. Left-to-right text looks as before. `d3::Text::align` still defaults to `Center`. In C, `PonkoTextAlign3D` keeps its values and ABI 2 names: `PONKO_TEXT_ALIGN3D_LEFT` is now the start of the line and `_RIGHT` the end. ABI 3 renames them `START` and `END` (STABILITY.md, "Planned for ABI 3").
  Instead: `text::TextAlign::Start` for `Left` and `End` for `Right`.
  Before:
  ```rust
  use ponko::d3::{Text, TextAlign};
  let sign = Text { align: TextAlign::Left, ..Text::new("OPEN") };
  ```
  After:
  ```rust
  use ponko::d3::Text;
  use ponko::text::TextAlign;
  let sign = Text { align: TextAlign::Start, ..Text::new("OPEN") };
  ```
- The C++ `ponko::text_align3d` is removed: `text3d::align` takes `ponko::text_align` (`start`, `center`, `end`), the enum UI paint takes (`ui::text_align` is the same type).
  The values are the same numbers, so code that casts a number keeps working.
  Instead: `ponko::text_align::start` for `left` and `end` for `right`.
  Before:
  ```cpp
  ponko::text3d sign("OPEN");
  sign.align = ponko::text_align3d::left;
  ```
  After:
  ```cpp
  ponko::text3d sign("OPEN");
  sign.align = ponko::text_align::start;
  ```
- `ui::UiTextAlign` is removed. 0.2.1 deprecated it for `text::TextAlign`, the same enum.
  Instead: `ponko::text::TextAlign`. Its variants are the same: `Start`, `Center` and `End`.
  Before:
  ```rust
  use ponko::ui::UiTextAlign;
  let paint = ponko::ui::UiPaint { align: UiTextAlign::Center, ..Default::default() };
  ```
  After:
  ```rust
  use ponko::text::TextAlign;
  let paint = ponko::ui::UiPaint { align: TextAlign::Center, ..Default::default() };
  ```
