### Added
- `ponko::text::TextAlign` (`Start`, `Center`, `End`): the engine's one text-alignment
  vocabulary. Start and end follow each line's writing direction. UI paint takes it now
  (`UiPaint::align`, `.align(...)` on a label), and so does 3D text (#904).
  C++: `ponko::text_align`, which `ponko::ui::text_align` is now an alias of.
- `ai::BlackboardKey`, `skeleton2d::Keyframe<T>` and `anim::SkeletonJoint`: the new names of
  `ai::Key`, `skeleton2d::Key<T>` and `anim::Joint`, the same types (#905).
