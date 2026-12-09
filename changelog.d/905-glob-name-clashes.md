<!-- area: API and crate layout -->
### Breaking changes
- `ai::Key` is removed. 0.2.1 renamed it `ai::BlackboardKey` and deprecated the old name.
  With `use ponko::prelude::*;` and `use ponko::ai::*;`, `Key` was both the keyboard key and the blackboard key, so its first use was an error (E0659).
  Instead: `ai::BlackboardKey`, the same type.
  Before:
  ```rust
  use ponko::ai::Key;
  const ALERT: Key = Key::new("alert");
  ```
  After:
  ```rust
  use ponko::ai::BlackboardKey;
  const ALERT: BlackboardKey = BlackboardKey::new("alert");
  ```
- `skeleton2d::Key<T>` is removed. 0.2.1 renamed it `skeleton2d::Keyframe<T>` and deprecated the old name.
  It clashed with the keyboard `Key` of the prelude when `skeleton2d::*` was glob-imported.
  Instead: `skeleton2d::Keyframe`, the same type.
  Before:
  ```rust
  use ponko::skeleton2d::Key;
  let up = Key::new(0.5, 30f32.to_radians());
  ```
  After:
  ```rust
  use ponko::skeleton2d::Keyframe;
  let up = Keyframe::new(0.5, 30f32.to_radians());
  ```
- `anim::Joint` is removed. 0.2.1 renamed it `anim::SkeletonJoint` and deprecated the old name.
  With `use ponko::d3::*;` and `use ponko::anim::*;`, `Joint` was both the physics joint and a skeleton's joint. `d3::Joint` stays the physics joint.
  Instead: `anim::SkeletonJoint`, the same type.
  Before:
  ```rust
  use ponko::anim::{Joint, Skeleton};
  let arm = Skeleton::new(vec![Joint::new("shoulder", None), Joint::new("elbow", 0)]);
  ```
  After:
  ```rust
  use ponko::anim::{Skeleton, SkeletonJoint};
  let arm = Skeleton::new(vec![SkeletonJoint::new("shoulder", None), SkeletonJoint::new("elbow", 0)]);
  ```

### Added
- `tests/glob_imports.rs`: the prelude with `d2` or `d3` and each topic module, and every two topic modules, compile with rustc's `ambiguous_glob_reexports` lint denied. A new name that two recommended globs would both bring fails there. book/src/naming.md, "Names that two globs would both bring", lists the pairs kept on purpose and why.
