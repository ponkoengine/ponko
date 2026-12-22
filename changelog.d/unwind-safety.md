<!-- area: API and crate layout -->
### Breaking changes
- `ui::Ui`, `ui::UiBuilder`, `ui::UiPanel3D` and `storage::Storage` no longer implement `UnwindSafe` and `RefUnwindSafe` as they did.
  What they hold inside changed. Only code that passes one of them into `std::panic::catch_unwind` notices.
  Instead: wrap the closure in `std::panic::AssertUnwindSafe`, and don't go on using the value if the closure panicked.
  Before:
  ```rust
  let ok = std::panic::catch_unwind(|| ctx.storage.exists("save")).is_ok();
  ```
  After:
  ```rust
  use std::panic::{catch_unwind, AssertUnwindSafe};
  let ok = catch_unwind(AssertUnwindSafe(|| ctx.storage.exists("save"))).is_ok();
  # let _ = ok;
  ```
