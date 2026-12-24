//! Changing the parts material shaders are composed with (the sun shadows'
//! tent filters, the read of the light shafts' own pass) without stopping
//! the frames: see [`Shaders::set_parts`].
//!
//! Every material shader is composed again and all its pipelines built
//! again for new parts, about as many pipelines as the game has. With a
//! cold driver cache that takes minutes; inside a frame it would freeze the
//! window. So the new sets are built on a thread of their own while frames
//! keep drawing with the sets they have, and are put in place in one frame
//! once all are built ([`Shaders::settle_parts`]), with the crowd pipelines
//! drawn with them (`crowds.rs`). Both compositions draw every setting
//! correctly: the one with a part branches on the setting at run time, and
//! the one without draws the fallback until the swap (a tent as the fixed
//! 3x3 filter, the shafts marched in the material).
//!
//! The threads build each set's pipelines one after another on themselves
//! ([`OffFrame`]), never on the frame pool that a set made on the frame
//! builds its pipelines on: the frames' own parallel work (culling,
//! recording) runs there, and would wait behind a compile that can take
//! seconds with a cold driver cache.
//!
//! The sets of the composition drawn before are kept ([`Parked`]), with
//! their crowd pipelines, so switching back is a swap with nothing to
//! build. One composition is kept that way; a third one replaces it.
//!
//! On the web (one thread) the sets are built at once, inside the frame.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::{Composition, Features, ShaderPipelines, Shaders, composed_like, recomposed};
use crate::render::gpu3d::ShaderVariant;
use crate::render::gpu3d::crowds::{CrowdBuilt, CrowdParts, compose_crowd};
use crate::render::gpu3d::stencil::{StencilBuilt, StencilParts};

/// What else draws with the material sets, built with them off the frame
/// so the first frame drawing the new sets builds nothing: the crowds'
/// pipelines and the stencil materials' pipelines drawn when the
/// composition started.
#[derive(Default)]
pub(in crate::render::gpu3d) struct Companions {
    pub(in crate::render::gpu3d) crowds: Option<CrowdParts>,
    pub(in crate::render::gpu3d) stencil: Option<StencilParts>,
}

/// [`Companions`] built for one new set.
#[derive(Default)]
pub(in crate::render::gpu3d) struct CompanionsBuilt {
    pub(in crate::render::gpu3d) crowds: Vec<CrowdBuilt>,
    pub(in crate::render::gpu3d) stencil: Vec<StencilBuilt>,
}

/// A set put in place, the set it replaced, and what was built with it.
pub(in crate::render::gpu3d) type Adopted = (Arc<ShaderPipelines>, Arc<ShaderPipelines>, CompanionsBuilt);

/// Where the composition of the material shaders is going.
#[derive(Default)]
pub(in crate::render::gpu3d) struct Parts {
    /// The parts the frames last asked for (`None` before any frame).
    wanted: Option<Features>,
    /// The sets being built for them.
    building: Option<Building>,
    /// The sets of the composition drawn before.
    parked: Option<Parked>,
    /// Sets put in place since the renderer last took them.
    adopted: Vec<Adopted>,
}

/// A composition being built off the frame (never on the web, which builds
/// at once).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct Building {
    at: Composition,
    /// Sets to build, and how many are built.
    total: usize,
    done: Arc<AtomicUsize>,
    /// Set when the composition is no longer wanted: the worker stops
    /// taking sets.
    cancel: Arc<AtomicBool>,
    off_frame: Arc<OffFrame>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<std::thread::JoinHandle<Vec<Rebuilt>>>,
}

/// One set composed for the new parts, the set it replaces, and what was
/// built with it.
pub(super) struct Rebuilt {
    old: Arc<ShaderPipelines>,
    new: ShaderPipelines,
    with: CompanionsBuilt,
}

/// The sets of an earlier composition, by the game's code and the parts
/// each was composed with, for one kind of target.
struct Parked {
    at: Composition,
    sets: Vec<(super::ModuleKey, Arc<ShaderPipelines>)>,
}

impl Parked {
    /// The kept set of `source` composed for `at`, if these sets were built
    /// for `at`'s targets.
    fn find(&self, source: &str, at: Composition) -> Option<&Arc<ShaderPipelines>> {
        let targets = |c: Composition| (c.samples, c.depth, c.float_depth);
        if targets(self.at) != targets(at) {
            return None;
        }
        self.sets
            .iter()
            .find(|(key, _)| &*key.source == source && key.features == at.features)
            .map(|(_, set)| set)
    }
}

fn same(a: Composition, b: Composition) -> bool {
    a.features == b.features && a.samples == b.samples && a.depth == b.depth && a.float_depth == b.float_depth
}

/// How long [`Shaders::settle_parts`] may wait for a composition being built.
#[derive(Clone, Copy)]
pub(in crate::render::gpu3d) enum Wait {
    /// Not at all: a frame.
    No,
    /// Until then: a loading screen's slice. The web builds at once and
    /// never reads it.
    Until(#[cfg_attr(target_arch = "wasm32", allow(dead_code))] crate::perf::Instant),
    /// Until it is built.
    Done,
}

/// Whether the sets a composition builds are still built off the frame
/// (see [`SideBuilder`](super::SideBuilder)): until they are put in place
/// or dropped. After that their lazy variants are built like any set's.
pub(in crate::render::gpu3d) struct OffFrame(AtomicBool);

impl OffFrame {
    fn new() -> Self {
        Self(AtomicBool::new(true))
    }

    pub(in crate::render::gpu3d) fn active(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    fn end(&self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

impl Parts {
    /// Forgets what is being built and what is kept: the targets changed
    /// (a new sample count or depth format), so none of it fits.
    pub(super) fn reset(&mut self) {
        self.cancel();
        self.parked = None;
    }

    fn cancel(&mut self) {
        if let Some(building) = self.building.take() {
            building.cancel.store(true, Ordering::Relaxed);
            // Its threads end after the set in hand; what they built is dropped.
        }
    }
}

impl Drop for Parts {
    /// The renderer is gone: a build in progress stops after the set in hand.
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Shaders {
    /// The parts the frames ask for, remembered; see [`Shaders::settle_parts`].
    pub(super) fn want_parts(&mut self, wanted: Features) {
        self.parts.wanted = Some(wanted);
    }

    /// Whether a frame asked for parts yet.
    pub(super) fn parts_asked(&self) -> bool {
        self.parts.wanted.is_some()
    }

    /// The parts a shader made now is composed with: the ones the frames
    /// asked for (a composition built off the frame then has one set less
    /// to build), else the current ones.
    pub(super) fn compose_features(&self) -> Features {
        self.parts.wanted.unwrap_or(self.features)
    }

    /// Whether the material shaders are composed as the frames last asked.
    pub(in crate::render::gpu3d) fn parts_settled(&self) -> bool {
        self.parts.wanted.is_none_or(|wanted| wanted == self.features)
    }

    /// The composition being built: (sets built, sets), `None` when none is.
    pub(in crate::render::gpu3d) fn parts_progress(&self) -> Option<(usize, usize)> {
        let building = self.parts.building.as_ref()?;
        Some((
            building.done.load(Ordering::Relaxed).min(building.total),
            building.total,
        ))
    }

    /// The sets put in place since the last call, the sets they replaced
    /// and what was built with them (for `Crowds::adopt`,
    /// `StencilPipelines::adopt`).
    pub(in crate::render::gpu3d) fn take_adopted(&mut self) -> Vec<Adopted> {
        std::mem::take(&mut self.parts.adopted)
    }

    fn composition(&self, features: Features) -> Composition {
        Composition {
            features,
            samples: self.samples,
            depth: self.cache.targets.depth,
            float_depth: self.float_depth,
        }
    }

    /// Moves the composition toward the parts the frames asked for: starts
    /// building it (with what `with` lists), stops a build no
    /// longer wanted, and puts a finished one in place (only with `adopt`:
    /// no shader verdict is pending that could bring back a set composed
    /// the old way). Waits for a build as `wait` says. Returns whether the
    /// sets frames draw with changed.
    pub(in crate::render::gpu3d) fn settle_parts(
        &mut self,
        wait: Wait,
        adopt: bool,
        with: impl FnOnce() -> Companions,
    ) -> bool {
        let Some(wanted) = self.parts.wanted else {
            return false;
        };
        let at = self.composition(wanted);
        if self.parts.building.as_ref().is_some_and(|b| !same(b.at, at)) {
            self.parts.cancel();
        }
        // Every set composed as wanted (a shader made while a build that
        // was then called off ran is composed for its parts: built again).
        let mixed = || self.cache.live().any(|(key, _)| key.module.features != wanted);
        if (wanted == self.features && !mixed()) || !adopt {
            return false;
        }
        if self.parts.building.is_none() && self.start_parts(at, with()) {
            return true;
        }
        let Some(rebuilt) = self.finished_parts(wait) else {
            return false;
        };
        self.adopt_parts(at, rebuilt);
        true
    }

    /// Starts building the sets for `at`; true when nothing had to be built
    /// (every set was kept from before) and they are in place.
    fn start_parts(&mut self, at: Composition, with: Companions) -> bool {
        let parked = self.parts.parked.as_ref();
        let jobs: Vec<(Arc<str>, Arc<ShaderPipelines>)> = self
            .cache
            .live()
            .filter(|(key, _)| key.module.features != at.features)
            .filter(|(key, _)| parked.is_none_or(|p| p.find(&key.module.source, at).is_none()))
            .map(|(key, set)| (key.module.source.clone(), set))
            .collect();
        if jobs.is_empty() {
            self.adopt_parts(at, Vec::new());
            return true;
        }
        let counters = self.cache.counters.clone();
        let warm = self.warm_variants;
        let off_frame = Arc::new(OffFrame::new());
        let done = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let make = {
            let (off_frame, done, cancel) = (off_frame.clone(), done.clone(), cancel.clone());
            move |jobs: Vec<(Arc<str>, Arc<ShaderPipelines>)>| {
                build(&jobs, &done, &cancel, |source, old| {
                    let mut new = recomposed(source, old, at, &counters, Some(off_frame.clone()));
                    new.build_like(old, warm);
                    let crowds = with.crowds.as_ref().map_or_else(Vec::new, |crowds| {
                        let crowd_source =
                            composed_like(source, at.features, at.samples, at.float_depth, compose_crowd);
                        crowds.build_for(&new.builder.device, old, &new, &crowd_source)
                    });
                    let stencil = with
                        .stencil
                        .as_ref()
                        .map_or_else(Vec::new, |stencil| stencil.build_for(old, &new));
                    // Not drawn with until put in place (see `adopt_parts`).
                    new.in_use = false;
                    (new, CompanionsBuilt { crowds, stencil })
                })
            }
        };
        #[cfg(target_arch = "wasm32")]
        {
            off_frame.end();
            let rebuilt = make(jobs);
            self.adopt_parts(at, rebuilt);
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let total = jobs.len();
            let make = Arc::new(Mutex::new(Some(make)));
            let spawned = {
                let (make, jobs) = (make.clone(), jobs.clone());
                std::thread::Builder::new()
                    .name("ponko material parts".into())
                    .spawn(move || {
                        let make = make.lock().unwrap_or_else(PoisonError::into_inner).take();
                        make.map_or_else(Vec::new, |make| make(jobs))
                    })
                    .ok()
            };
            let Some(worker) = spawned else {
                // No thread to build on: build them now.
                off_frame.end();
                let make = make.lock().unwrap_or_else(PoisonError::into_inner).take();
                let rebuilt = make.map_or_else(Vec::new, |make| make(jobs));
                self.adopt_parts(at, rebuilt);
                return true;
            };
            self.parts.building = Some(Building {
                at,
                total,
                done,
                cancel,
                off_frame,
                worker: Some(worker),
            });
            false
        }
    }

    /// The built sets once the build in progress has finished (waiting as
    /// `wait` says), taking it.
    fn finished_parts(&mut self, wait: Wait) -> Option<Vec<Rebuilt>> {
        #[cfg(target_arch = "wasm32")]
        {
            // Built at once there: nothing is ever in progress.
            let _ = wait;
            self.parts.building.take();
            None
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let building = self.parts.building.as_mut()?;
            let finished = |b: &Building| b.worker.as_ref().is_none_or(std::thread::JoinHandle::is_finished);
            if let Wait::Until(deadline) = wait {
                while !finished(building) && crate::perf::Instant::now() < deadline {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            if !matches!(wait, Wait::Done) && !finished(building) {
                return None;
            }
            let worker = building.worker.take()?;
            let building = self.parts.building.take()?;
            let rebuilt = worker.join().ok();
            building.off_frame.end();
            rebuilt
        }
    }

    /// Puts the sets for `at` in place of the ones drawn now, in every
    /// shader slot and the cache: built ones from `rebuilt`, kept ones from
    /// the parked composition, and the few shaders made while building
    /// composed now. The sets drawn until now are kept.
    fn adopt_parts(&mut self, at: Composition, mut rebuilt: Vec<Rebuilt>) {
        let parked = self.parts.parked.take();
        let mut cache = super::MaterialCache::new(self.cache.targets);
        cache.counters = self.cache.counters.clone();
        let live: Vec<_> = self.cache.live().map(|(key, set)| (key.clone(), set)).collect();
        let mut kept = Vec::with_capacity(live.len());
        for (key, old) in live {
            if key.module.features == at.features {
                // Made while building, composed for these parts already.
                cache.insert(key, &old);
                continue;
            }
            let new = if let Some(i) = rebuilt.iter().position(|r| Arc::ptr_eq(&r.old, &old)) {
                let Rebuilt { mut new, with, .. } = rebuilt.swap_remove(i);
                new.in_use = true;
                let new = shared(new);
                self.parts.adopted.push((old.clone(), new.clone(), with));
                new
            } else if let Some(set) = parked.as_ref().and_then(|p| p.find(&key.module.source, at)) {
                set.clone()
            } else {
                // Made while the others were built: composed now.
                let mut new = recomposed(&key.module.source, &old, at, &self.cache.counters, None);
                new.build_like(&old, self.warm_variants);
                new.in_use = true;
                shared(new)
            };
            for slot in &mut self.sets {
                if Arc::ptr_eq(slot, &old) {
                    *slot = new.clone();
                }
            }
            let mut module = key.module.clone();
            module.features = at.features;
            cache.insert(cache.key(module), &new);
            kept.push((key.module.clone(), old));
        }
        self.parts.parked = Some(Parked { at, sets: kept });
        self.cache = cache;
        self.features = at.features;
    }
}

/// A set put in place. wgpu objects aren't `Send` on wasm (one thread): the
/// `Arc` only shares them.
#[allow(clippy::arc_with_non_send_sync)]
fn shared(set: ShaderPipelines) -> Arc<ShaderPipelines> {
    Arc::new(set)
}

impl ShaderPipelines {
    /// Builds what `old` (the same shader composed another way) had built
    /// beyond its plain variants, or every warmed variant too with `every_variant`, so
    /// the first frame drawing with this set builds nothing.
    pub(super) fn build_like(&self, old: &ShaderPipelines, every_variant: bool) {
        for (at, variant) in ShaderVariant::ALL.into_iter().enumerate() {
            if old.built(variant) || (every_variant && ShaderVariant::warmed().any(|v| v == variant)) {
                self.lookup(variant, false);
            }
            if old.view_model_cutout[at].get().is_some() {
                self.view_model_cutout[at].get_or_init(|| {
                    let start = crate::perf::Instant::now();
                    let pipeline = self.builder.build_view_model_cutout(variant, Default::default());
                    self.counters.built(start.elapsed());
                    pipeline
                });
            }
            for (always, slot) in self.in_front[at].iter().enumerate() {
                if old.in_front[at][always].get().is_some() {
                    slot.get_or_init(|| {
                        let start = crate::perf::Instant::now();
                        let pipeline = self.builder.build_in_front(variant, always == 1);
                        self.counters.built(start.elapsed());
                        pipeline
                    });
                }
            }
            for (cutout, slot) in self.prepass_normals[at].iter().enumerate() {
                if old.prepass_normals[at][cutout].get().is_some() {
                    slot.get_or_init(|| {
                        let start = crate::perf::Instant::now();
                        let pipeline = self.builder.build_prepass_normals(variant, cutout == 1);
                        self.counters.built(start.elapsed());
                        pipeline
                    });
                }
            }
        }
    }
}

/// Builds every job's set with `make` on a few threads of their own (a
/// quarter of the processor's, at most three: the frames keep the rest),
/// counting each in `done`; stops taking jobs once `cancel` is set. On the
/// web it builds them on the calling thread, so `make` needn't be `Sync`
/// there (wgpu's objects aren't).
fn build(
    jobs: &[(Arc<str>, Arc<ShaderPipelines>)],
    done: &AtomicUsize,
    cancel: &AtomicBool,
    make: impl Fn(&str, &ShaderPipelines) -> (ShaderPipelines, CompanionsBuilt) + wgpu::WasmNotSync,
) -> Vec<Rebuilt> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(jobs.len()));
    let work = || {
        while !cancel.load(Ordering::Relaxed) {
            let Some((source, old)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else {
                break;
            };
            let (new, with) = make(source, old);
            out.lock().unwrap_or_else(PoisonError::into_inner).push(Rebuilt {
                old: old.clone(),
                new,
                with,
            });
            done.fetch_add(1, Ordering::Relaxed);
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZero::get)
            .div_ceil(4)
            .clamp(1, 3)
            .min(jobs.len());
        std::thread::scope(|scope| {
            for _ in 1..threads {
                scope.spawn(work);
            }
            work();
        });
    }
    #[cfg(target_arch = "wasm32")]
    work();
    out.into_inner().unwrap_or_else(PoisonError::into_inner)
}
