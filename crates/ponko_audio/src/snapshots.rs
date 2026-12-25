//! What a mixer snapshot holds.

use crate::{AudioBus, BusEffect};
use serde::{Deserialize, Serialize};

/// A named mix to blend to: underwater, paused, a cave. It overrides some
/// buses' volumes and effect settings; everything it leaves out keeps its
/// own value. Add it with `Audio::add_snapshot`, then start and stop it
/// with fades. Snapshots started later blend over earlier ones.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::audio::{BusEffect, BusSnapshot, EffectOverride, FilterEffect, MixerSnapshot};
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let world = ctx.audio.bus("world");
///     ctx.audio.set_bus_effects(world, &[BusEffect::Filter(FilterEffect::default())]);
///     let muffled = BusEffect::Filter(FilterEffect { cutoff_hz: 600.0, ..Default::default() });
///     ctx.audio.add_snapshot("underwater", MixerSnapshot {
///         buses: vec![BusSnapshot {
///             bus: world,
///             volume: Some(0.7),
///             effects: vec![EffectOverride { index: 0, effect: muffled }],
///         }],
///     });
///     ctx.audio.start_snapshot("underwater", 0.0);
///     assert_eq!(ctx.audio.bus_gain(world), 0.7);
/// });
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixerSnapshot {
    /// What it changes, bus by bus.
    pub buses: Vec<BusSnapshot>,
}

/// What a [`MixerSnapshot`] changes on one bus.
///
/// ```
/// # use ponko::prelude::*;
/// let quiet = ponko::audio::BusSnapshot { bus: AudioBus::default(), volume: Some(0.2), effects: vec![] };
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BusSnapshot {
    /// The bus.
    pub bus: AudioBus,
    /// Its volume while the snapshot is on, or `None` to keep its own.
    pub volume: Option<f32>,
    /// New settings for effects in its chain.
    pub effects: Vec<EffectOverride>,
}

/// New settings for the effect at `index` in a bus's chain. It must be the
/// same kind as the effect there (a snapshot changes settings, never the
/// chain); otherwise it is ignored.
///
/// ```
/// use ponko::audio::{BusEffect, EffectOverride, FilterEffect};
/// let o: EffectOverride = serde_json::from_str(r#"{"index": 0, "effect": {"filter": {"cutoff_hz": 500}}}"#).unwrap();
/// assert_eq!(o.effect, BusEffect::Filter(FilterEffect { cutoff_hz: 500.0, ..Default::default() }));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectOverride {
    /// Position in the bus's chain, from 0.
    pub index: usize,
    /// The settings to blend to.
    pub effect: BusEffect,
}
