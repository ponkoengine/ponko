<!-- area: API and crate layout -->
### Breaking changes
- Enums that later features extend are `#[non_exhaustive]`: `render::GpuTier`, `water::WaterQuality`, `water::WaterReflection`, `d3::ProbeRefresh`, `render::ModelLightKind`, `render::LodPick`, `perf::GpuTiming`, `audio::AudioRolloff`, `ai::Curve`, `ai::Value`, `mods::ModValue`, `locale::Arg`, `net::MessageEvent` and `scenario::ScenarioStatus`.
  Each has a likely next variant (a mobile GPU tier, area lights, a sampled GPU timing, a text blackboard value, a timed-out scenario), and without the attribute adding it would break every `match`. The closed sets stay exhaustive on purpose, and their rustdoc says so (`StencilOp`, `StencilCompare`, `d3::JointAxis`, `TouchPhase`, `PluralCategory`, `GamepadStick`, `net::RawType`, `ButtonState`, `ai::Status`, `DrawSpace`, `ParticleSpace`). C and C++ are unchanged: their `switch` already needs a `default:` (STABILITY.md).
  Instead: give a `match` on these enums a `_` arm. A dedicated server made with `ponko new --server` in 0.2 matches `net::MessageEvent` twice in `src/lib.rs`, in `receive` and in `client`: add `_ => {}` to both.
  Before:
  ```rust
  use ponko::water::WaterQuality;
  fn label(q: WaterQuality) -> &'static str {
      match q {
          WaterQuality::Low => "low",
          WaterQuality::Medium => "medium",
          WaterQuality::High => "high",
      }
  }
  ```
  After:
  ```rust
  use ponko::water::WaterQuality;
  fn label(q: WaterQuality) -> &'static str {
      match q {
          WaterQuality::Low => "low",
          WaterQuality::Medium => "medium",
          WaterQuality::High => "high",
          _ => "other",
      }
  }
  ```
