### Added
- `ponko::text::TextAlign` (`Start`, `Center`, `End`): the engine's one text-alignment
  vocabulary. Start and end follow each line's writing direction. UI paint takes it now
  (`UiPaint::align`, `.align(...)` on a label), and 3D text moves to it in 0.3.0 (#904).
  C++: `ponko::text_align`, which `ponko::ui::text_align` is now an alias of.
- `ai::BlackboardKey`, `skeleton2d::Keyframe<T>` and `anim::SkeletonJoint`: the new names of
  `ai::Key`, `skeleton2d::Key<T>` and `anim::Joint`, the same types (#905).

### Deprecated
- `ui::UiTextAlign`: use `text::TextAlign`, the same enum. It goes in 0.3.0 (#904).
- `ai::Key`, `skeleton2d::Key<T>` and `anim::Joint`: use `ai::BlackboardKey`,
  `skeleton2d::Keyframe<T>` and `anim::SkeletonJoint`. They clashed with names that the
  globs the guide recommends bring in together. With `use ponko::prelude::*;` and
  `use ponko::ai::*;`, `Key` was both the keyboard key and the blackboard key, so its
  first use was an error. In the same way, `anim::*` with `d3::*` brought two `Joint`s.
  The old names are aliases of the same types until 0.3.0 removes them (#905).
