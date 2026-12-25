//! GPU asset loading by name: residency budgets, asynchronous streaming
//! with a per-frame upload budget, deterministic asset states, and textures
//! that stream in from a small stand-in up to full resolution.
//!
//! See [Streaming](https://ponko.dev/guide/streaming.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `streaming.md`. Game: none. Tests:
//! `tests/streaming.rs`, `tests/residency.rs`, `residency_render_test.rs`. Platforms: Linux, macOS
//! and Windows, headless (the workspace tests in the list of checks). Graphics: offscreen render
//! tests, required on Windows (DirectX 12 on the WARP software adapter) and run on Linux and macOS
//! only where a GPU is found. Missing: a reference game that uses it.
//!
//! [`Graphics`](crate::gfx::Graphics) (`ctx.gfx`) is the one service that
//! owns GPU assets. Which loader to use:
//!
//! | Call | Waits for the file | Under a residency budget |
//! |---|---|---|
//! | [`load_texture`](crate::gfx::Graphics::load_texture), `load_mesh` | yes | no: kept until freed |
//! | [`resident_texture`](crate::gfx::Graphics::resident_texture), `resident_mesh` | the first time | yes |
//! | [`stream_texture`](crate::gfx::Graphics::stream_texture), `stream_mesh` | never | yes |
//!
//! Two budgets, both on `Graphics`:
//! [`set_upload_budget`](crate::gfx::Graphics::set_upload_budget) limits
//! the bytes uploaded per frame, and
//! [`set_residency_budget`](crate::gfx::Graphics::set_residency_budget) the
//! bytes of each [`ResidencyKind`] kept on the GPU. The calls that can evict
//! take the [`World`] too, because eviction never takes what an entity shows.
//!
//! The module also holds the tools for a game's own content, which hold no
//! assets: [`Job`] runs background work (loading and building a tile,
//! decoding a file) on a worker thread, and `CellStreamer` (with the `3d`
//! feature) says which cells of a grid to load or drop as the camera moves.
//!
//! [`Graphics::stream_texture`](crate::gfx::Graphics::stream_texture) (and, with the `3d` feature,
#![cfg_attr(
    feature = "3d",
    doc = " [`Graphics::stream_mesh`](crate::gfx::Graphics::stream_mesh)) never wait: the first call starts decoding the file"
)]
#![cfg_attr(
    not(feature = "3d"),
    doc = " `Graphics::stream_mesh`) never wait: the first call starts decoding the file"
)]
//! on a [`Job`] thread and returns `None`; once decoded, the
//! asset is uploaded at the start of a frame, within the
//! [upload budget](crate::gfx::Graphics::set_upload_budget). A texture appears first as a
//! stand-in at most 32 pixels a side and doubles in resolution each upload
//! until it is full size or its [residency budget](crate::gfx::Graphics::set_residency_budget)
//! is reached. Evicted textures drop back to that stand-in; evicted meshes
//! keep their id for when they come back.
//!
//! Each asset's [`AssetState`] changes only in that upload step, and
//! uploads run in the order the assets were asked for. With
//! [`Graphics::set_deterministic_uploads`](crate::gfx::Graphics::set_deterministic_uploads) the step waits for decoding instead of
//! moving on, so which frame each state changes in depends only on the
//! order of requests and the budget: the same run gives the same frames.
//! States are fixed per frame, not per simulation tick (a frame may run
//! several ticks or none). Without it, decodes finish when the workers do:
//! the frame an asset arrives in, and so the order new textures get their
//! ids in, can differ between runs.

#![deny(missing_docs)]

use crate::error::OrPanic as _;
use std::collections::{BTreeMap, VecDeque};

use crate::assets::{self, Origin};
#[cfg(feature = "3d")]
#[doc(inline)]
pub use crate::jobs::CellStreamer;
#[doc(inline)]
pub use crate::jobs::Job;
pub use crate::residency::{ResidencyKind, ResidencyStats};
use crate::{ctx::Ctx, texture::Texture};
use ponko_ecs::World;

/// The longest side of a streamed texture's stand-in.
pub(crate) const STAND_IN: u32 = 32;

/// The default [upload budget](crate::gfx::Graphics::set_upload_budget): 16 MiB a frame.
pub const DEFAULT_UPLOAD_BUDGET: u64 = 16 << 20;

/// Where a streamed asset is ([`Graphics::asset_state`](crate::gfx::Graphics::asset_state)). States change only
/// in the upload step at the start of a frame, in the order assets were
/// asked for.
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::streaming::AssetState;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let state = ctx.gfx.asset_state(ponko::streaming::ResidencyKind::Texture, "never/asked.png");
///     assert_eq!(state, AssetState::Unknown);
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AssetState {
    /// Never asked for through streaming or residency (or freed since).
    Unknown,
    /// Being read and decoded on a worker thread.
    Loading,
    /// Decoded, waiting for its turn within the upload budget.
    Uploading,
    /// A texture shown at less than full resolution, getting sharper as
    /// uploads go on (or held there by its residency budget).
    Streaming,
    /// Fully loaded and on the GPU.
    Resident,
    /// Evicted to fit its residency budget: a texture shows its small
    /// stand-in, a mesh draws nothing. Asking for it again brings it back
    /// under the same handle.
    Evicted,
    /// Loading failed; [`Graphics::asset_error`](crate::gfx::Graphics::asset_error) says why. Streaming doesn't
    /// retry it by itself; loading it with `resident_*` does.
    Failed,
}

impl AssetState {
    /// Its name in reports, such as `"streaming"`.
    ///
    /// ```
    /// use ponko::streaming::AssetState;
    /// assert_eq!(AssetState::Streaming.name(), "streaming");
    /// assert_eq!(AssetState::Evicted.name(), "evicted");
    /// ```
    ///
    /// Also what [`Display`](std::fmt::Display) writes.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            AssetState::Unknown => "unknown",
            AssetState::Loading => "loading",
            AssetState::Uploading => "uploading",
            AssetState::Streaming => "streaming",
            AssetState::Resident => "resident",
            AssetState::Evicted => "evicted",
            AssetState::Failed => "failed",
        }
    }
}

impl std::fmt::Display for AssetState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The upload queue's budget and counters ([`Graphics::upload_stats`](crate::gfx::Graphics::upload_stats)).
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let uploads = ctx.gfx.upload_stats();
///     assert_eq!(uploads.budget, Some(ponko::streaming::DEFAULT_UPLOAD_BUDGET));
///     assert_eq!(uploads.pending, 0);
/// });
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct UploadStats {
    /// Bytes uploaded per frame at most; `None` for no limit. One upload
    /// larger than the budget still goes, alone in its frame.
    pub budget: Option<u64>,
    /// Assets decoding or waiting to upload.
    pub pending: usize,
    /// Bytes uploaded in the last upload step.
    pub frame_bytes: u64,
    /// Uploads in the last upload step.
    pub frame_uploads: u32,
    /// Bytes uploaded since the game started.
    pub total_bytes: u64,
    /// Uploads since the game started.
    pub total_uploads: u64,
    /// Steps that went over the budget because a single upload was larger.
    pub oversized: u64,
    /// Times the game thread waited for a decode: only with
    /// [deterministic uploads](crate::gfx::Graphics::set_deterministic_uploads) or in
    /// [`Ctx::finish_uploads`](crate::ctx::Ctx::finish_uploads).
    pub decode_waits: u64,
    /// Texture uploads held back because the texture budget was full.
    pub held_by_budget: u64,
    /// Loads that failed.
    pub failures: u64,
    /// Slices of decodes the last streaming step ran on the game thread:
    /// where there are no worker threads, streamed textures and meshes are
    /// decoded a slice at a time within the [asset group frame
    /// budget](crate::assets::Assets::set_group_frame_budget) (what the
    /// group step left of it); 0 elsewhere.
    pub frame_slices: u32,
    /// Milliseconds the last upload step took on the game thread.
    pub step_ms: f32,
    /// The longest upload step so far, in milliseconds.
    pub max_step_ms: f32,
    /// The GPU's own time copying the textures and mesh buffers the latest
    /// timed upload step uploaded, in milliseconds: what `step_ms` leaves
    /// out. It arrives a frame or a few after that step. `None` before the
    /// first, and always where the GPU can't time uploads (see
    /// `gpu_upload_timing`). Asset groups' uploads are timed apart, in
    /// [`GroupStats`](crate::assets::GroupStats).
    pub gpu_upload_ms: Option<f32>,
    /// The GPU's own time copying the textures made outside the upload
    /// steps (with [`create_texture`](crate::gfx::Graphics::create_texture),
    /// `load_texture` and the like) in the latest frame that made any, in
    /// milliseconds. It arrives a few frames later; `None` before the
    /// first, and always where the GPU can't time uploads.
    pub gpu_created_ms: Option<f32>,
    /// Whether the GPU times uploads (it has timestamp queries): `false`
    /// headless, on GPUs without them, and in browsers that don't offer
    /// them; then only the game thread's time is measured.
    pub gpu_upload_timing: bool,
}

/// One streamed asset, for diagnostics ([`Graphics::streamed_assets`](crate::gfx::Graphics::streamed_assets)).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct StreamedAsset {
    /// Its kind.
    pub kind: ResidencyKind,
    /// The name it was asked for by.
    pub name: String,
    /// Where it is.
    pub state: AssetState,
    /// Its handle's id (a texture or mesh id); `None` before it has one.
    pub id: Option<u32>,
    /// For a texture, the resolution on the GPU now; for a mesh, `[0, 0]`.
    pub size: [u32; 2],
}

/// One resolution of a texture: RGBA8 pixels, or block-compressed ones.
pub(crate) struct Level {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Block-compressed instead of `rgba` (then empty): this resolution
    /// and its mipmaps, from a KTX2 or DDS file's chain.
    #[cfg(feature = "compressed-textures")]
    pub blocks: Option<crate::compressed::CompressedImage>,
}

impl Level {
    fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self {
            width,
            height,
            rgba,
            #[cfg(feature = "compressed-textures")]
            blocks: None,
        }
    }

    /// Bytes on the GPU.
    fn bytes(&self) -> u64 {
        #[cfg(feature = "compressed-textures")]
        if let Some(blocks) = &self.blocks {
            return blocks.bytes();
        }
        crate::inventory::rgba8_bytes(self.width, self.height)
    }

    fn duplicate(&self) -> Self {
        Self {
            width: self.width,
            height: self.height,
            rgba: self.rgba.clone(),
            #[cfg(feature = "compressed-textures")]
            blocks: self.blocks.clone(),
        }
    }
}

/// A texture's resolutions, full size first, halving down to the stand-in.
pub(crate) type Pyramid = Vec<Level>;

/// Halves `level` by averaging 2 × 2 blocks (edge pixels repeat for odd sizes).
fn halve(level: &Level) -> Level {
    let (nw, nh) = halved(level);
    let mut rgba = vec![0u8; (nw * nh * 4) as usize];
    halve_rows(level, &mut rgba, 0..nh);
    Level::new(nw, nh, rgba)
}

/// The size [`halve`] makes of `level`.
fn halved(level: &Level) -> (u32, u32) {
    ((level.width / 2).max(1), (level.height / 2).max(1))
}

/// Rows `rows` of [`halve`]'s output, into `rgba` (the whole output).
fn halve_rows(level: &Level, rgba: &mut [u8], rows: std::ops::Range<u32>) {
    let (w, h) = (level.width, level.height);
    let (nw, _) = halved(level);
    for y in rows {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let sx = (2 * x + dx).min(w - 1);
                let sy = (2 * y + dy).min(h - 1);
                let i = ((sy * w + sx) * 4) as usize;
                for (s, &v) in sum.iter_mut().zip(&level.rgba[i..i + 4]) {
                    *s += u32::from(v);
                }
            }
            let o = ((y * nw + x) * 4) as usize;
            for (d, s) in rgba[o..o + 4].iter_mut().zip(sum) {
                *d = ((s + 2) / 4) as u8;
            }
        }
    }
}

/// The resolutions of `image`, from the largest that fits `max` down to
/// one whose longest side is at most [`STAND_IN`].
pub(crate) fn pyramid(image: assets::Image, max: u32) -> Pyramid {
    let mut levels = vec![Level::new(image.width, image.height, image.rgba)];
    loop {
        let last = levels.last().expect("one level");
        if last.width.max(last.height) <= STAND_IN {
            break;
        }
        let next = halve(last);
        levels.push(next);
    }
    fitting(levels, max)
}

/// `levels` without those larger than `max`: they never upload.
fn fitting(mut levels: Pyramid, max: u32) -> Pyramid {
    let fits = levels
        .iter()
        .position(|l| l.width.max(l.height) <= max)
        .unwrap_or(levels.len() - 1);
    levels.drain(..fits);
    levels
}

/// The resolutions of a block-compressed image: its own mip levels, each
/// with the rest of the chain, from the largest that fits `max` down to one
/// whose longest side is at most [`STAND_IN`]. Only whole-block levels can
/// be a texture's largest, so the stand-in may be larger for odd sizes.
#[cfg(feature = "compressed-textures")]
pub(crate) fn block_pyramid(image: &crate::compressed::CompressedImage, max: u32) -> Pyramid {
    let mut levels = Vec::new();
    for i in 0..image.levels.len() {
        let (w, h) = image.level_size(i);
        if !crate::compressed::block_aligned(w, h) {
            break;
        }
        if w.max(h) <= max || i + 1 == image.levels.len() {
            let mut level = Level::new(w, h, Vec::new());
            level.blocks = Some(image.starting_at_level(i));
            levels.push(level);
        }
        if w.max(h) <= STAND_IN {
            break;
        }
    }
    levels
}

/// Where a streamed asset's decode is: on a worker, a slice at a time on
/// the game thread (where there are no workers), or done.
pub(crate) enum Decoded<T> {
    Job(Job<Result<T, crate::error::Error>>),
    Slices(Box<dyn StreamSlices<T>>),
    Done(Result<T, crate::error::Error>),
}

/// A streamed asset decoded a slice at a time by the streaming step, where
/// there are no workers ([`Graphics::slice_streams`](crate::gfx::Graphics)).
pub(crate) trait StreamSlices<T>: Send {
    /// Does the next slice of the work (reading files from `sources`, on
    /// the game thread): its result once done.
    fn step(&mut self, sources: &assets::SharedSources) -> Result<Option<T>, crate::error::Error>;
}

/// Reads a streamed asset's file, wherever the decode runs.
pub(crate) type ReadFile = Box<dyn FnOnce() -> Result<(Origin, Vec<u8>), crate::error::Error> + Send>;

/// A texture decoded a slice at a time: read, a PNG a few rows a slice, a
/// KTX2 or DDS file a few block rows (or a piece of a supercompressed
/// level) a slice (other formats in one piece), then the smaller
/// resolutions of an RGBA8 image a few rows a slice. The same levels as
/// [`decode_texture`] and [`pyramid`] make.
struct TextureSlices {
    name: String,
    max: u32,
    gpu: TextureFormats,
    /// The sources' own image limits, for the file once its source is known.
    limits: assets::SourceLimits,
    phase: TexturePhase,
}

impl TextureSlices {
    /// Starts decoding a texture file that was just read, under the image
    /// limits of the source it came from.
    fn begin(&mut self, origin: Origin, bytes: Vec<u8>) -> Result<Option<(Origin, Pyramid)>, crate::error::Error> {
        let name = &self.name;
        #[cfg(feature = "compressed-textures")]
        if let Some(slices) = crate::compressed::DecodeSlices::new(&bytes, name, &origin.describe(name), self.gpu) {
            self.phase = TexturePhase::Compressed(origin, bytes, Box::new(slices?));
            return Ok(None);
        }
        let bytes = std::sync::Arc::new(bytes);
        match assets::group::sliced::PngSlices::new(&bytes) {
            Some(png) => self.phase = TexturePhase::Png(origin, Box::new(png)),
            // Not a PNG it can split: in one piece, as on a worker.
            None => {
                let bytes = std::sync::Arc::unwrap_or_clone(bytes);
                return decode_texture(name, origin, Ok(bytes), self.max, self.gpu).map(Some);
            }
        }
        Ok(None)
    }
}

enum TexturePhase {
    Read(ReadFile),
    Png(Origin, Box<assets::group::sliced::PngSlices>),
    /// A KTX2 or DDS file: its bytes and its decode.
    #[cfg(feature = "compressed-textures")]
    Compressed(Origin, Vec<u8>, Box<crate::compressed::DecodeSlices>),
    Pyramid(Origin, PyramidSlices),
    Taken,
}

impl StreamSlices<(Origin, Pyramid)> for TextureSlices {
    fn step(&mut self, _: &assets::SharedSources) -> Result<Option<(Origin, Pyramid)>, crate::error::Error> {
        let name = &self.name;
        match std::mem::replace(&mut self.phase, TexturePhase::Taken) {
            TexturePhase::Read(read) => {
                let (origin, bytes) = read().map_err(|e| e.with_path(name))?;
                let limits = self.limits.clone();
                limits.scope(&origin.clone(), || self.begin(origin, bytes))
            }
            TexturePhase::Png(origin, mut png) => {
                let done = png.step().map_err(|e| {
                    crate::error::Error::decode(name, format!("{} is not a valid image: {e}", origin.describe(name)))
                })?;
                self.phase = if done {
                    TexturePhase::Pyramid(origin, PyramidSlices::new(png.finish()))
                } else {
                    TexturePhase::Png(origin, png)
                };
                Ok(None)
            }
            #[cfg(feature = "compressed-textures")]
            TexturePhase::Compressed(origin, bytes, mut slices) => {
                match slices.step(&bytes)? {
                    None => self.phase = TexturePhase::Compressed(origin, bytes, slices),
                    Some(crate::compressed::Decoded::Rgba(image)) => {
                        self.phase = TexturePhase::Pyramid(origin, PyramidSlices::new(image));
                    }
                    Some(crate::compressed::Decoded::Blocks(image)) => {
                        let levels = blocks_pyramid(name, &origin, &image, self.max)?;
                        return Ok(Some((origin, levels)));
                    }
                }
                Ok(None)
            }
            TexturePhase::Pyramid(origin, mut levels) => {
                if levels.step() {
                    return Ok(Some((origin, fitting(levels.levels, self.max))));
                }
                self.phase = TexturePhase::Pyramid(origin, levels);
                Ok(None)
            }
            TexturePhase::Taken => Err(crate::error::Error::new(
                crate::error::ErrorKind::Invalid,
                format!("{name} was decoded already"),
            )),
        }
    }
}

/// [`pyramid`]'s halving, a few rows a slice.
struct PyramidSlices {
    levels: Pyramid,
    /// The level being made: its pixels so far and the rows done.
    next: Option<(Vec<u8>, u32)>,
}

impl PyramidSlices {
    fn new(image: assets::Image) -> Self {
        Self {
            levels: vec![Level::new(image.width, image.height, image.rgba)],
            next: None,
        }
    }

    /// Halves the next few rows; `true` once every level is made.
    fn step(&mut self) -> bool {
        let last = self.levels.last().expect("one level");
        if last.width.max(last.height) <= STAND_IN {
            return true;
        }
        let (nw, nh) = halved(last);
        let (mut rgba, row) = self
            .next
            .take()
            .unwrap_or_else(|| (vec![0u8; (nw * nh * 4) as usize], 0));
        let rows = u32::try_from(assets::group::sliced::SLICE_BYTES / (nw as usize * 4))
            .unwrap_or(u32::MAX)
            .max(1);
        let end = row.saturating_add(rows).min(nh);
        halve_rows(last, &mut rgba, row..end);
        if end < nh {
            self.next = Some((rgba, end));
            return false;
        }
        self.levels.push(Level::new(nw, nh, rgba));
        let last = self.levels.last().expect("one level");
        last.width.max(last.height) <= STAND_IN
    }
}

/// A streamed texture.
pub(crate) struct StreamedTexture {
    /// Its handle: the full size, whatever resolution is on the GPU. `None`
    /// until the stand-in is uploaded.
    pub texture: Option<Texture>,
    /// The size of its image, which can be kept smaller (`import.json`).
    full: (u32, u32),
    origin: Option<Origin>,
    /// The resolutions still to upload (all of them while streaming up).
    levels: Pyramid,
    /// Which of `levels` is on the GPU (0 is the largest).
    at: usize,
    /// The resolution on the GPU now.
    pub size: [u32; 2],
    /// The stand-in, kept for eviction.
    stand_in: Option<Level>,
    job: Option<Decoded<(Origin, Pyramid)>>,
    pub state: AssetState,
    /// In the upload queue now.
    queued: bool,
    /// Held by the texture budget: the bytes its next resolution needs. It is
    /// decoded again only once there is room for that many
    /// (`retry_held_textures`).
    held: Option<u64>,
    /// Asked for since the last streaming step, while held.
    asked: bool,
}

impl StreamedTexture {
    /// What its file has, without the resolutions that are over the `limit`
    /// of its import settings.
    fn set_levels(&mut self, origin: Origin, mut levels: Pyramid, limit: Option<u32>) {
        self.origin = Some(origin);
        self.full = levels.first().map_or((0, 0), |l| (l.width, l.height));
        let within = |l: &Level| limit.is_none_or(|limit| l.width.max(l.height) <= limit);
        let first = levels.iter().position(within).unwrap_or(levels.len().saturating_sub(1));
        levels.drain(..first);
        self.levels = levels;
    }
}

/// A mesh being streamed in.
#[cfg(feature = "3d")]
pub(crate) struct StreamedMesh {
    pub job: Option<Decoded<(Origin, crate::three::LoadedFile)>>,
    /// Decoded, waiting for room in the upload budget.
    pub ready: Option<(Origin, crate::three::LoadedFile)>,
    pub state: AssetState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Request {
    Texture(String),
    #[cfg(feature = "3d")]
    Mesh(String),
    /// A streamed instance cell, by handle id.
    #[cfg(feature = "3d")]
    InstanceCell(u32),
}

/// The upload queue and every streamed asset (a `Ctx` field).
pub(crate) struct Streaming {
    budget: Option<u64>,
    deterministic: bool,
    queue: VecDeque<Request>,
    pub textures: BTreeMap<String, StreamedTexture>,
    /// Streamed texture names by texture id.
    pub texture_names: std::collections::HashMap<u32, String>,
    #[cfg(feature = "3d")]
    pub meshes: BTreeMap<String, StreamedMesh>,
    errors: BTreeMap<(u8, String), crate::error::Error>,
    pub stats: UploadStats,
    /// Streamed LOD groups this frame: reused, so it doesn't allocate.
    #[cfg(feature = "3d")]
    pub lod_scratch: Vec<(ponko_ecs::Entity, std::sync::Arc<[String]>, u64)>,
    /// Bytes and uploads asset groups made this frame, before the upload
    /// step: they count against its budget.
    pub group_uploads: (u64, u32),
    /// Tests: decode a slice at a time on the game thread (as where there
    /// are no workers) or not, instead of what the platform has.
    pub(crate) sliced: Option<bool>,
    /// A held texture was asked for since the last streaming step.
    held_asked: bool,
}

impl Default for Streaming {
    fn default() -> Self {
        Self {
            budget: Some(DEFAULT_UPLOAD_BUDGET),
            deterministic: false,
            queue: VecDeque::new(),
            textures: BTreeMap::new(),
            texture_names: std::collections::HashMap::new(),
            #[cfg(feature = "3d")]
            meshes: BTreeMap::new(),
            errors: BTreeMap::new(),
            stats: UploadStats {
                budget: Some(DEFAULT_UPLOAD_BUDGET),
                ..UploadStats::default()
            },
            #[cfg(feature = "3d")]
            lod_scratch: Vec::new(),
            group_uploads: (0, 0),
            sliced: None,
            held_asked: false,
        }
    }
}

fn kind_key(kind: ResidencyKind) -> u8 {
    match kind {
        ResidencyKind::Mesh => 0,
        ResidencyKind::Texture => 1,
    }
}

impl Streaming {
    /// The per-frame upload budget in bytes (`None`: no limit).
    pub(crate) fn budget(&self) -> Option<u64> {
        self.budget
    }

    fn pending(&self) -> usize {
        self.queue.len()
    }

    /// Whether decodes run a slice at a time in the streaming step.
    pub(crate) fn sliced(&self) -> bool {
        self.sliced.unwrap_or_else(assets::group::sliced::jobs_run_here)
    }

    /// The resolution texture `id` has on the GPU, if it is a streamed one
    /// at less than its full size.
    pub(crate) fn reduced_size(&self, id: u32) -> Option<[u32; 2]> {
        let name = self.texture_names.get(&id)?;
        let t = self.textures.get(name)?;
        let full = t.texture.map(|t| [t.width(), t.height()])?;
        (t.size != full).then_some(t.size)
    }

    /// Texture `texture.id` has `texture`'s size at full resolution now.
    pub(crate) fn texture_resized(&mut self, texture: Texture) {
        if let Some(t) = self
            .texture_names
            .get(&texture.id)
            .and_then(|name| self.textures.get_mut(name))
        {
            t.texture = Some(texture);
        }
    }

    pub(crate) fn fail(&mut self, kind: ResidencyKind, name: &str, error: crate::error::Error) {
        ponko_base::say!(Error in name, "could not stream {name}: {error}");
        self.stats.failures += 1;
        self.errors.insert((kind_key(kind), name.to_string()), error);
    }

    /// Queues a mesh's upload step.
    #[cfg(feature = "3d")]
    pub(crate) fn queue_mesh(&mut self, name: &str) {
        self.queue.push_back(Request::Mesh(name.to_string()));
    }

    /// Queues a streamed instance cell's upload step.
    #[cfg(feature = "3d")]
    pub(crate) fn queue_instance_cell(&mut self, id: u32) {
        self.queue.push_back(Request::InstanceCell(id));
    }
}

/// What one upload did: its bytes, or nothing.
pub(crate) enum Step {
    /// Uploaded this many bytes; keep the request queued if `again`.
    Uploaded { bytes: u64, again: bool },
    /// Not decoded yet: try again later.
    NotReady,
    /// Dropped from the queue (done, failed, held or freed).
    Dropped,
}

/// # Waiting for uploads
impl Ctx {
    /// The engine's per-frame streaming work, before the game's systems:
    /// streamed LOD groups ask for their levels, then the upload step.
    pub(crate) fn pump_streaming(&mut self) {
        self.collect_upload_times();
        #[cfg(feature = "3d")]
        self.stream_lod_levels();
        // What entities stopped showing (LOD levels, despawned models) can
        // go now. While a kind is over its budget this looks, every frame,
        // at each entity that shows an asset of that kind (it allocates
        // nothing); under budget it costs a comparison.
        for kind in ResidencyKind::ALL {
            self.gfx.enforce_residency(&mut self.world, kind);
        }
        self.gfx.retry_held_textures(&mut self.world);
        self.gfx.streaming.stats.frame_slices = 0;
        if !self.gfx.streaming.queue.is_empty() {
            if self.gfx.streaming.sliced() {
                // What the group step left of the frame budget (at least
                // one slice).
                let mut clock = self.assets.groups.clock_after_step();
                self.gfx.slice_streams(&mut clock);
                self.gfx.streaming.stats.frame_slices = clock.pieces();
            }
            self.gfx.begin_timed_uploads(false);
            self.gfx.upload_step(&mut self.world);
            self.gfx.end_timed_uploads();
        } else {
            let (bytes, uploads) = std::mem::take(&mut self.gfx.streaming.group_uploads);
            let stats = &mut self.gfx.streaming.stats;
            stats.frame_bytes = bytes;
            stats.frame_uploads = uploads;
            stats.total_bytes += bytes;
            stats.total_uploads += u64::from(uploads);
        }
    }

    /// Takes the GPU's times of earlier steps' uploads that came back.
    fn collect_upload_times(&mut self) {
        #[cfg(feature = "window")]
        {
            let gfx = &mut self.gfx;
            let renderer = if gfx.headless { None } else { gfx.renderer.as_mut() };
            let timing = renderer.as_ref().is_some_and(|r| r.times_uploads());
            let (streams, groups) = (&mut gfx.streaming.stats, &mut self.assets.groups.stats);
            streams.gpu_upload_timing = timing;
            groups.gpu_upload_timing = timing;
            if let Some(renderer) = renderer {
                renderer.collect_upload_times(|step, ms| match step {
                    crate::render::upload_timer::UploadStep::Groups => {
                        groups.gpu_upload_ms = Some(ms);
                        groups.total_gpu_upload_ms += f64::from(ms);
                    }
                    crate::render::upload_timer::UploadStep::Streaming => streams.gpu_upload_ms = Some(ms),
                    crate::render::upload_timer::UploadStep::Created => streams.gpu_created_ms = Some(ms),
                });
            }
        }
    }

    /// Waits until every streamed asset asked for so far is loaded (or
    /// failed, or held by its residency budget), and every
    /// [asset group](crate::assets::AssetGroup) is ready, failed or
    /// cancelled (a failed one with what it had started before failing
    /// loaded or failed too, so its progress is the same every run),
    /// uploading without the per-frame budgets, and evicting what the
    /// residency budgets need gone as the frame's streaming step does. For tests and tools; it blocks the game thread, which a
    /// loading screen that keeps drawing avoids. On `Ctx` because eviction
    /// looks at what the game's world shows.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.gfx.stream_texture("missing.png"), None);
    ///     ctx.finish_uploads(); // a loading screen; games just keep asking
    ///     let state = ctx.gfx.asset_state(ponko::streaming::ResidencyKind::Texture, "missing.png");
    ///     assert_eq!(state, ponko::streaming::AssetState::Failed);
    /// });
    /// ```
    pub fn finish_uploads(&mut self) {
        self.finish_groups();
        self.gfx.finish_uploads(&mut self.world);
    }
}

/// # Loading textures in the background
impl crate::gfx::Graphics {
    /// Texture `path`, streamed in without waiting: `None` the first time
    /// (it starts loading on a worker thread) and until a small stand-in
    /// (at most 32 pixels a side) is uploaded; from then on the same
    /// [`Texture`], at its full size, while its pixels get sharper over the
    /// next frames. Ask for it each tick or frame you need it, as with
    /// [`resident_texture`](Self::resident_texture): asking marks it used
    /// for the [texture budget](Self::set_residency_budget), and asking for
    /// an evicted one streams it back in under the same handle.
    ///
    /// A missing or broken file gives `None` (or, coming back from
    /// eviction, keeps the stand-in), with [`AssetState::Failed`] and the
    /// error in [`asset_error`](crate::gfx::Graphics::asset_error). Asking again doesn't
    /// retry, so a missing file costs nothing each frame;
    /// [`resident_texture`](Self::resident_texture) loads it again. Files from [asset sources](crate::assets::Assets::add_source)
    /// added with `add_source` are read on the game thread (their trait runs
    /// there), and decoded on a worker; ones added with
    /// [`add_background_source`](crate::assets::Assets::add_background_source)
    /// are read on the worker too. In a browser, decoding runs when the load starts.
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mut png = Vec::new();
    ///     image::RgbaImage::from_pixel(256, 128, image::Rgba([90, 160, 60, 255]))
    ///         .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    ///         .unwrap();
    ///     ctx.assets.add_source(MemorySource::new("mem").with("grass.png", png));
    ///     assert_eq!(ctx.gfx.stream_texture("grass.png"), None); // loading
    ///     ctx.finish_uploads(); // a loading screen; games just keep asking
    ///     let grass = ctx.gfx.stream_texture("grass.png").unwrap();
    ///     assert_eq!((grass.width(), grass.height()), (256, 128));
    ///     assert_eq!(ctx.gfx.asset_state(ponko::streaming::ResidencyKind::Texture, "grass.png"), ponko::streaming::AssetState::Resident);
    /// });
    /// ```
    pub fn stream_texture(&mut self, path: &str) -> Option<Texture> {
        let now = self.residency_now();
        self.forget_freed_texture(path);
        let state = self
            .streaming
            .textures
            .get(path)
            .map(|t| (t.state, t.texture, t.queued));
        match state {
            None => {
                self.start_texture_decode(path);
                self.streaming.textures.get(path).and_then(|t| t.texture)
            }
            Some((AssetState::Evicted, texture, queued)) => {
                // Asked for again while its decode runs: wait for that one.
                if !queued {
                    self.continue_texture(path);
                }
                texture
            }
            // Not retried each frame: see `asset_error`.
            Some((AssetState::Failed, texture, _)) => texture,
            Some((AssetState::Streaming, texture, queued)) => {
                self.residency.set_mut(ResidencyKind::Texture).touch(path, now);
                if !queued {
                    self.continue_texture(path);
                }
                texture
            }
            Some((_, texture, _)) => {
                self.residency.set_mut(ResidencyKind::Texture).touch(path, now);
                texture
            }
        }
    }

    /// Texture `path` at full resolution, loaded now if it isn't (decoding
    /// on this thread, as [`load_texture`](Self::load_texture) does), under
    /// the [texture budget](Self::set_residency_budget). Ask for it each
    /// tick or frame you need it: when resident textures go over the
    /// budget, the least recently used ones that no [`Sprite`](crate::d2::Sprite)
    /// shows drop to a small stand-in (at most 32 pixels a side) until they
    /// are asked for again. The handle stays the same throughout and is
    /// never freed by the budget.
    ///
    /// The budget is checked when a texture loads and at the start of every
    /// frame. Never evicted: textures asked for in this or the previous
    /// frame or tick, ones a `Sprite` shows, and [pinned](Self::pin_resident_texture) ones.
    /// Textures that only materials use are kept while asked for; evicted,
    /// those materials sample the stand-in.
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mut png = Vec::new();
    ///     image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 30, 30, 255]))
    ///         .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    ///         .unwrap();
    ///     ctx.assets.add_source(MemorySource::new("mem").with("brick.png", png));
    ///     ctx.gfx.set_residency_budget(ponko::streaming::ResidencyKind::Texture, Some(64 << 20));
    ///     let brick = ctx.gfx.resident_texture("brick.png");
    ///     assert_eq!(brick.width(), 64);
    ///     assert!(ctx.gfx.is_resident(ponko::streaming::ResidencyKind::Texture, "brick.png"));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// With the loading error if the file is missing or isn't an image, as
    /// `load_texture` does.
    #[track_caller]
    pub fn resident_texture(&mut self, path: &str) -> Texture {
        self.try_resident_texture(path).or_panic()
    }

    /// [`resident_texture`](Self::resident_texture) with errors as values,
    /// the same ones [`try_load_texture`](crate::gfx::Graphics::try_load_texture) returns.
    ///
    /// # Errors
    ///
    /// As `try_load_texture`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_resident_texture("no/such.png").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_resident_texture(&mut self, path: &str) -> Result<Texture, crate::error::Error> {
        let now = self.residency_now();
        self.forget_freed_texture(path);
        if let Some(t) = self.streaming.textures.get(path)
            && t.state == AssetState::Resident
            && let Some(texture) = t.texture
        {
            self.residency.set_mut(ResidencyKind::Texture).touch(path, now);
            return Ok(texture);
        }
        let (origin, levels) = self.decode_texture_now(path)?;
        let limit = self.image_settings(path)?.limit();
        let entry = self.texture_entry(path);
        entry.set_levels(origin, levels, limit);
        entry.job = None;
        self.upload_texture_level(path, 0);
        let texture = self.streaming.textures[path].texture.expect("uploaded");
        Ok(texture)
    }

    /// Like [`resident_texture`](Self::resident_texture), and never evicted
    /// until [`unpin_resident_texture`](Self::unpin_resident_texture).
    ///
    /// # Panics
    ///
    /// As `resident_texture`.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// // The player's portrait must never be the blurry stand-in.
    /// let portrait = ctx.gfx.pin_resident_texture("ui/portrait.png");
    /// # let _ = portrait;
    /// # }
    /// ```
    pub fn pin_resident_texture(&mut self, path: &str) -> Texture {
        let texture = self.resident_texture(path);
        self.residency.set_mut(ResidencyKind::Texture).set_pinned(path, true);
        texture
    }

    /// Lets a [pinned](Self::pin_resident_texture) texture be evicted
    /// again, from the start of the next frame if the budget needs it gone.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.gfx.pin_resident_texture("ui/portrait.png");
    /// // ... the portrait screen closes:
    /// ctx.gfx.unpin_resident_texture("ui/portrait.png");
    /// # }
    /// ```
    pub fn unpin_resident_texture(&mut self, path: &str) {
        self.residency.set_mut(ResidencyKind::Texture).set_pinned(path, false);
    }

    /// Uploads everything queued, without the per-frame budget
    /// ([`Ctx::finish_uploads`]).
    pub(crate) fn finish_uploads(&mut self, world: &mut World) {
        let (budget, deterministic) = (self.streaming.budget, self.streaming.deterministic);
        self.streaming.budget = None;
        self.streaming.deterministic = true;
        self.retry_held_textures(world);
        while !self.streaming.queue.is_empty() {
            self.upload_step(world);
        }
        self.streaming.budget = budget;
        self.streaming.deterministic = deterministic;
    }

    /// Uploads queued assets in order, within the budget.
    pub(crate) fn upload_step(&mut self, world: &mut World) {
        let start = crate::perf::Instant::now();
        let budget = self.streaming.budget.unwrap_or(u64::MAX);
        // What asset groups uploaded this frame counts against the budget.
        let (mut spent, mut uploads) = std::mem::take(&mut self.streaming.group_uploads);
        let mut later = Vec::new();
        while let Some(request) = self.streaming.queue.pop_front() {
            if uploads > 0 && spent >= budget {
                self.streaming.queue.push_front(request);
                break;
            }
            let step = match &request {
                Request::Texture(name) => self.texture_step(world, name, budget.saturating_sub(spent), uploads == 0),
                #[cfg(feature = "3d")]
                Request::Mesh(name) => self.mesh_step(world, name, budget.saturating_sub(spent), uploads == 0),
                #[cfg(feature = "3d")]
                Request::InstanceCell(id) => self.instance_cell_step(*id, budget.saturating_sub(spent), uploads == 0),
            };
            match step {
                Step::Uploaded { bytes, again } => {
                    if uploads == 0 && bytes > budget {
                        self.streaming.stats.oversized += 1;
                    }
                    spent += bytes;
                    uploads += 1;
                    if again {
                        later.push(request);
                    }
                }
                Step::NotReady => later.push(request),
                Step::Dropped => {}
            }
        }
        // Requests that go on (or aren't ready) wait behind the rest, in
        // their order.
        self.streaming.queue.extend(later);
        let stats = &mut self.streaming.stats;
        stats.frame_bytes = spent;
        stats.frame_uploads = uploads;
        stats.total_bytes += spent;
        stats.total_uploads += u64::from(uploads);
        stats.step_ms = start.elapsed().as_secs_f32() * 1000.0;
        stats.max_step_ms = stats.max_step_ms.max(stats.step_ms);
    }

    /// Times the texture uploads that follow on the GPU, where it can:
    /// the asset group step's (`groups`) or the streaming step's.
    pub(crate) fn begin_timed_uploads(&mut self, groups: bool) {
        #[cfg(feature = "window")]
        if !self.headless
            && let Some(renderer) = self.renderer.as_mut()
        {
            use crate::render::upload_timer::UploadStep;
            renderer.begin_timed_uploads(if groups {
                UploadStep::Groups
            } else {
                UploadStep::Streaming
            });
        }
        #[cfg(not(feature = "window"))]
        let _ = groups;
    }

    /// Stops timing texture uploads (see `begin_timed_uploads`).
    pub(crate) fn end_timed_uploads(&mut self) {
        #[cfg(feature = "window")]
        if !self.headless
            && let Some(renderer) = self.renderer.as_mut()
        {
            renderer.end_timed_uploads();
        }
    }

    /// Decodes slices of the queued streamed assets that decode on the game
    /// thread, in the order they were asked for, while `clock` allows.
    pub(crate) fn slice_streams(&mut self, clock: &mut assets::group::sliced::WorkClock) {
        fn advance<T>(
            job: &mut Option<Decoded<T>>,
            sources: &assets::SharedSources,
            clock: &mut assets::group::sliced::WorkClock,
        ) {
            let Some(Decoded::Slices(slices)) = job else {
                return;
            };
            while clock.may_work() {
                clock.piece();
                match slices.step(sources) {
                    Ok(None) => {}
                    Ok(Some(done)) => return *job = Some(Decoded::Done(Ok(done))),
                    Err(e) => return *job = Some(Decoded::Done(Err(e))),
                }
            }
        }
        let streaming = &mut self.streaming;
        let sources = &self.asset_sources;
        for request in &streaming.queue {
            if !clock.may_work() {
                return;
            }
            match request {
                Request::Texture(name) => {
                    if let Some(t) = streaming.textures.get_mut(name) {
                        advance(&mut t.job, sources, clock);
                    }
                }
                #[cfg(feature = "3d")]
                Request::Mesh(name) => {
                    if let Some(m) = streaming.meshes.get_mut(name) {
                        advance(&mut m.job, sources, clock);
                    }
                }
                #[cfg(feature = "3d")]
                Request::InstanceCell(_) => {}
            }
        }
    }

    /// Takes a streamed asset's decoded result if it is done, or finishes
    /// it in deterministic mode (waiting for its worker, or decoding its
    /// remaining slices here); `None` if it isn't done.
    pub(crate) fn take_stream_decode<T: Send + 'static>(
        &mut self,
        job: &mut Option<Decoded<T>>,
    ) -> Option<Result<T, crate::error::Error>> {
        match job.take()? {
            Decoded::Done(result) => Some(result),
            Decoded::Job(mut work) => {
                if let Some(result) = work.take() {
                    return Some(result);
                }
                if !self.streaming.deterministic {
                    *job = Some(Decoded::Job(work));
                    return None;
                }
                self.streaming.stats.decode_waits += 1;
                Some(work.wait())
            }
            Decoded::Slices(mut slices) => {
                if !self.streaming.deterministic {
                    *job = Some(Decoded::Slices(slices));
                    return None;
                }
                self.streaming.stats.decode_waits += 1;
                loop {
                    match slices.step(&self.asset_sources) {
                        Ok(None) => {}
                        Ok(Some(done)) => return Some(Ok(done)),
                        Err(e) => return Some(Err(e)),
                    }
                }
            }
        }
    }

    /// Takes `job`'s result if it is done, or waits for it in
    /// deterministic mode; `None` if it isn't done.
    #[cfg(feature = "3d")]
    pub(crate) fn take_decoded<T: Send + 'static>(&mut self, job: &mut Option<Job<T>>) -> Option<T> {
        let ready = job.as_mut()?.take();
        if ready.is_some() {
            *job = None;
            return ready;
        }
        if !self.streaming.deterministic {
            return None;
        }
        self.streaming.stats.decode_waits += 1;
        job.take().map(Job::wait)
    }

    /// One upload of streamed texture `name`: its stand-in first, then each
    /// larger resolution.
    fn texture_step(&mut self, world: &mut World, name: &str, room: u64, first: bool) -> Step {
        self.forget_freed_texture(name);
        let Some(t) = self.streaming.textures.get_mut(name) else {
            return Step::Dropped;
        };
        if t.job.is_some() {
            let mut job = t.job.take();
            let decoded = self.take_stream_decode(&mut job);
            let t = self.streaming.textures.get_mut(name).expect("still there");
            t.job = job;
            let decoded = decoded.map(|decoded| {
                let settings = self.image_settings(name)?;
                decoded.map(|(origin, levels)| (origin, levels, settings.limit()))
            });
            let t = self.streaming.textures.get_mut(name).expect("still there");
            match decoded {
                None => return Step::NotReady,
                Some(Err(e)) => {
                    t.state = AssetState::Failed;
                    t.queued = false;
                    self.streaming.fail(ResidencyKind::Texture, name, e);
                    return Step::Dropped;
                }
                Some(Ok((origin, levels, limit))) => {
                    t.set_levels(origin, levels, limit);
                    // Coming back (evicted, or held by the budget): carry on
                    // from the resolution on the GPU.
                    let size = t.size;
                    t.at = t
                        .levels
                        .iter()
                        .position(|l| [l.width, l.height] == size)
                        .unwrap_or(t.levels.len().saturating_sub(1));
                    if t.texture.is_none() {
                        t.state = AssetState::Uploading;
                    }
                }
            }
        }
        let t = self.streaming.textures.get_mut(name).expect("still there");
        if t.levels.is_empty() {
            t.queued = false;
            return Step::Dropped;
        }
        let next = if t.texture.is_none() {
            t.levels.len() - 1
        } else {
            t.at.min(t.levels.len()).saturating_sub(1)
        };
        let bytes = t.levels[next].bytes();
        let current = if t.texture.is_some() && t.at < t.levels.len() {
            t.levels[t.at].bytes()
        } else {
            0
        };
        if !first && bytes > room {
            return Step::NotReady;
        }
        // The texture budget: make room, or stay at this resolution.
        if t.texture.is_some() && !self.texture_fits(world, name, bytes.saturating_sub(current)) {
            let t = self.streaming.textures.get_mut(name).expect("still there");
            t.queued = false;
            t.levels.clear();
            t.held = Some(bytes.saturating_sub(current));
            self.streaming.stats.held_by_budget += 1;
            return Step::Dropped;
        }
        self.upload_texture_level(name, next);
        self.enforce_residency(world, ResidencyKind::Texture);
        let t = &self.streaming.textures[name];
        let again = t.state == AssetState::Streaming;
        if !again && let Some(t) = self.streaming.textures.get_mut(name) {
            t.queued = false;
        }
        Step::Uploaded { bytes, again }
    }

    /// Whether `extra` more texture bytes fit the texture budget, evicting
    /// others (never `name`) to make room.
    fn texture_fits(&mut self, world: &mut World, name: &str, extra: u64) -> bool {
        let set = self.residency.set(ResidencyKind::Texture);
        let Some(budget) = set.budget() else {
            return true;
        };
        if set.resident_bytes() + extra <= budget {
            return true;
        }
        let now = self.residency_now();
        let keep = self.streaming.textures.get(name).and_then(|t| t.texture).map(|t| t.id);
        let shown = self.shown_textures(world);
        // Evict as if the budget were lower by `extra`.
        let set = self.residency.set_mut(ResidencyKind::Texture);
        set.set_budget(Some(budget.saturating_sub(extra)));
        let evicted = set.evict(now, |id| Some(id) == keep || shown.contains(&id));
        set.set_budget(Some(budget));
        self.residency.shown = shown;
        self.drop_to_stand_ins(evicted);
        self.residency.set(ResidencyKind::Texture).resident_bytes() + extra <= budget
    }

    /// Uploads resolution `index` of streamed texture `name` (making the
    /// texture if it has none yet) and updates its state and bytes.
    fn upload_texture_level(&mut self, name: &str, index: usize) {
        let now = self.residency_now();
        let t = self.streaming.textures.get_mut(name).expect("a streamed texture");
        let levels = std::mem::take(&mut t.levels);
        let existing = t.texture;
        if t.stand_in.is_none() {
            let small = levels.last().expect("a level");
            t.stand_in = Some(small.duplicate());
        }
        // The size the game sees: the file's (or the largest the GPU holds).
        let full = t.full;
        let level = &levels[index];
        let (w, h) = (level.width, level.height);
        let bytes = level.bytes();
        let id = match existing {
            Some(texture) => {
                self.set_texture_level(texture.id, level);
                texture.id
            }
            None => {
                let texture = self.make_streamed_texture(full, level);
                self.name_streamed_texture(name, texture);
                texture.id
            }
        };
        let t = self.streaming.textures.get_mut(name).expect("a streamed texture");
        t.levels = levels;
        t.at = index;
        t.size = [w, h];
        t.state = if index == 0 {
            // Full size: the other resolutions aren't needed any more.
            t.levels.clear();
            AssetState::Resident
        } else {
            AssetState::Streaming
        };
        let origin = t.origin.clone().unwrap_or(Origin::File(name.into()));
        let set = self.residency.set_mut(ResidencyKind::Texture);
        if set.get(name).is_some() {
            set.set_bytes(name, bytes);
            set.touch(name, now);
        } else {
            set.insert(name, (id, origin), bytes, false, now);
        }
    }

    /// Makes a game texture of `logical` size holding `level`.
    fn make_streamed_texture(&mut self, logical: (u32, u32), level: &Level) -> Texture {
        #[cfg(feature = "compressed-textures")]
        if let Some(blocks) = &level.blocks {
            let small = self.make_compressed_texture(blocks);
            self.add_game_texture(small);
            return Texture::new(small.id, logical.0, logical.1);
        }
        let small = self.make_texture(level.width, level.height, &level.rgba);
        self.add_game_texture(small);
        Texture::new(small.id, logical.0, logical.1)
    }

    fn name_streamed_texture(&mut self, name: &str, texture: Texture) {
        let t = self.streaming.textures.get_mut(name).expect("a streamed texture");
        t.texture = Some(texture);
        let file = match &t.origin {
            Some(Origin::File(file)) => Some(file.clone()),
            _ => None,
        };
        self.streaming.texture_names.insert(texture.id, name.to_string());
        self.texture_names.add(texture.id, name, texture);
        // One that can't be read failed the image before it got here.
        if let Ok(settings) = self.image_settings(name) {
            self.dress_texture(texture, &settings);
        }
        self.asset_ledger
            .own(crate::inventory::AssetClass::Texture, texture.id, name);
        if let Some(file) = file {
            self.watcher
                .watch(name, file, crate::hot_reload::Asset::Texture(texture));
        }
    }

    /// Puts `level` into texture `id`, which may change its resolution.
    fn set_texture_level(&mut self, id: u32, level: &Level) {
        self.asset_ledger.textures.insert(id, level.bytes());
        #[cfg(feature = "compressed-textures")]
        if let Some(blocks) = &level.blocks {
            self.compressed.insert(id);
            if !self.headless
                && let Some(renderer) = self.renderer.as_mut()
            {
                renderer.replace_compressed_texture(id, blocks);
            }
            return;
        }
        #[cfg(feature = "compressed-textures")]
        self.compressed.remove(&id);
        if !self.headless
            && let Some(renderer) = self.renderer.as_mut()
        {
            renderer.replace_texture(id, level.width, level.height, &level.rgba);
        }
    }

    /// Drops the evicted textures to their stand-ins.
    fn drop_to_stand_ins(&mut self, evicted: Vec<(String, crate::residency::Entry)>) {
        for (name, entry) in evicted {
            if !self.textures_live.contains(entry.handle) {
                continue;
            }
            let Some(t) = self.streaming.textures.get_mut(&name) else {
                continue;
            };
            let Some(stand_in) = t.stand_in.take() else {
                continue;
            };
            t.levels.clear();
            t.job = None;
            t.held = None;
            t.state = AssetState::Evicted;
            t.size = [stand_in.width, stand_in.height];
            self.set_texture_level(entry.handle, &stand_in);
            self.streaming.textures.get_mut(&name).expect("there").stand_in = Some(stand_in);
        }
    }

    /// Evicts textures to fit the budget (`enforce_residency`).
    pub(crate) fn evict_textures(&mut self, world: &mut World, now: (u64, u64)) {
        let shown = self.shown_textures(world);
        let evicted = self
            .residency
            .set_mut(ResidencyKind::Texture)
            .evict(now, |id| shown.contains(&id));
        self.residency.shown = shown;
        self.drop_to_stand_ins(evicted);
    }

    /// Ids of the textures sprites show, in the reused set taken from
    /// `residency.shown` (put it back after use, so it doesn't allocate).
    fn shown_textures(&mut self, world: &mut World) -> std::collections::HashSet<u32> {
        let mut ids = std::mem::take(&mut self.residency.shown);
        ids.clear();
        world.query::<&crate::d2::Sprite>().include_disabled().for_each(|s| {
            ids.insert(s.texture.id);
        });
        ids
    }

    /// Decodes streamed texture `name` for its next resolution; one that the
    /// budget holds only once there is room, which the next streaming step
    /// sees.
    fn continue_texture(&mut self, name: &str) {
        match self.streaming.textures.get_mut(name) {
            Some(t) if t.held.is_some() => {
                t.asked = true;
                self.streaming.held_asked = true;
            }
            _ => self.start_texture_decode(name),
        }
    }

    /// Decodes the textures again that the budget held at a lower resolution
    /// (or at their stand-in), that were asked for since the last streaming
    /// step and that fit now, in free room or in what can be evicted. Without
    /// room a decode would only be thrown away.
    fn retry_held_textures(&mut self, world: &mut World) {
        if !std::mem::take(&mut self.streaming.held_asked) {
            return;
        }
        let now = self.residency_now();
        let set = self.residency.set(ResidencyKind::Texture);
        let free = set
            .budget()
            .map_or(u64::MAX, |b| b.saturating_sub(set.resident_bytes()));
        let asked = |t: &StreamedTexture| t.held.filter(|_| t.asked);
        // What sprites show costs a look at the world: only when it matters.
        let may_fit = self.streaming.textures.iter().any(|(name, t)| {
            asked(t).is_some_and(|extra| free.saturating_add(set.evictable_bytes(now, name, |_| false)) >= extra)
        });
        let mut fit = Vec::new();
        if may_fit {
            let shown = self.shown_textures(world);
            let set = self.residency.set(ResidencyKind::Texture);
            // The room is for the first of them that needs it.
            let mut taken = 0u64;
            for (name, t) in &self.streaming.textures {
                let Some(extra) = asked(t) else { continue };
                let room = free.saturating_add(set.evictable_bytes(now, name, |id| shown.contains(&id)));
                if room >= extra.saturating_add(taken) {
                    taken = taken.saturating_add(extra);
                    fit.push(name.clone());
                }
            }
            self.residency.shown = shown;
        }
        for t in self.streaming.textures.values_mut() {
            t.asked = false;
        }
        for name in fit {
            self.start_texture_decode(&name);
        }
    }

    /// The entry for streamed texture `name`, made if new.
    fn texture_entry(&mut self, name: &str) -> &mut StreamedTexture {
        self.streaming
            .textures
            .entry(name.to_string())
            .or_insert_with(|| StreamedTexture {
                texture: None,
                full: (0, 0),
                origin: None,
                levels: Vec::new(),
                at: 0,
                size: [0, 0],
                stand_in: None,
                job: None,
                state: AssetState::Loading,
                queued: false,
                held: None,
                asked: false,
            })
    }

    /// Forgets streamed texture `name` if the game freed it.
    fn forget_freed_texture(&mut self, name: &str) {
        let Some(t) = self.streaming.textures.get(name) else {
            return;
        };
        if let Some(texture) = t.texture
            && !self.textures_live.contains(texture.id)
        {
            self.streaming.texture_names.remove(&texture.id);
            self.streaming.textures.remove(name);
            self.residency.set_mut(ResidencyKind::Texture).forget(name);
        }
    }

    /// Reads and decodes texture `name` on this thread.
    fn decode_texture_now(&mut self, name: &str) -> Result<(Origin, Pyramid), crate::error::Error> {
        let found = self.asset_sources.find(name)?;
        let max = self.max_texture_side();
        let gpu = self.texture_formats();
        let origin = found.origin.clone();
        self.asset_sources.image_limits().scope(&origin, || {
            decode_texture(name, origin.clone(), found.into_bytes(), max, gpu)
        })
    }

    /// The block formats streamed textures may stay in.
    #[cfg(feature = "compressed-textures")]
    fn texture_formats(&self) -> TextureFormats {
        self.compressed_formats()
    }

    /// Nothing to choose without the `compressed-textures` feature.
    #[cfg(not(feature = "compressed-textures"))]
    fn texture_formats(&self) -> TextureFormats {
        TextureFormats
    }

    /// Starts decoding texture `name` on a worker, and queues its uploads.
    /// Sources only the game thread may read are read here; the rest of
    /// the search runs on the worker.
    fn start_texture_decode(&mut self, name: &str) {
        match self.asset_sources.plan(name) {
            assets::ReadPlan::Now(read) => self.start_texture_decode_from(name, move || read),
            assets::ReadPlan::Later(read) => self.start_texture_decode_from(name, move || read.read()),
        }
    }

    /// Starts decoding texture `name` from what `read` gives, on a worker,
    /// and queues its uploads.
    pub(crate) fn start_texture_decode_from(
        &mut self,
        name: &str,
        read: impl FnOnce() -> Result<(Origin, Vec<u8>), crate::error::Error> + Send + 'static,
    ) {
        self.streaming
            .errors
            .remove(&(kind_key(ResidencyKind::Texture), name.to_string()));
        let max = self.max_texture_side();
        let gpu = self.texture_formats();
        let name_owned = name.to_string();
        // The worker finds the file's source only once it has read it: the
        // job carries every source's own limits.
        let limits = self.asset_sources.image_limits();
        let job = if self.streaming.sliced() {
            Decoded::Slices(Box::new(TextureSlices {
                name: name_owned,
                max,
                gpu,
                limits,
                phase: TexturePhase::Read(Box::new(read)),
            }))
        } else {
            Decoded::Job(Job::spawn(move || {
                let (origin, bytes) = read()?;
                limits.scope(&origin.clone(), || {
                    decode_texture(&name_owned, origin, Ok(bytes), max, gpu)
                })
            }))
        };
        let entry = self.texture_entry(name);
        entry.job = Some(job);
        entry.held = None;
        // One with a texture keeps showing it (and its state) meanwhile.
        if entry.texture.is_none() {
            entry.state = AssetState::Loading;
        }
        if !entry.queued {
            entry.queued = true;
            self.streaming.queue.push_back(Request::Texture(name.to_string()));
        }
    }

    /// Streams texture `name` for an asset group: from `read` if it isn't
    /// streamed yet (or failed), else asked for as
    /// [`stream_texture`](Self::stream_texture) asks.
    pub(crate) fn stream_texture_from(
        &mut self,
        name: &str,
        read: impl FnOnce() -> Result<(Origin, Vec<u8>), crate::error::Error> + Send + 'static,
    ) {
        self.forget_freed_texture(name);
        match self.streaming.textures.get(name).map(|t| t.state) {
            None | Some(AssetState::Failed) => self.start_texture_decode_from(name, read),
            Some(_) => {
                self.stream_texture(name);
            }
        }
    }

    /// Whether streamed texture `name` is as loaded as it will get for now:
    /// `None` while it loads or uploads; its error if it failed; `Ok` once
    /// it is resident, held at a lower resolution by its budget, evicted
    /// since, or gone (freed, or never streamed).
    pub(crate) fn streamed_texture_settled(&self, name: &str) -> Option<Result<(), crate::error::Error>> {
        let Some(t) = self.streaming.textures.get(name) else {
            return Some(Ok(()));
        };
        match t.state {
            AssetState::Failed => Some(Err(self
                .streaming
                .errors
                .get(&(kind_key(ResidencyKind::Texture), name.to_string()))
                .cloned()
                .unwrap_or_else(|| {
                    crate::error::Error::new(crate::error::ErrorKind::Io, format!("could not stream \"{name}\""))
                        .with_path(name)
                }))),
            AssetState::Resident | AssetState::Evicted | AssetState::Unknown => Some(Ok(())),
            AssetState::Streaming if !t.queued => Some(Ok(())),
            AssetState::Streaming | AssetState::Loading | AssetState::Uploading => None,
        }
    }

    /// Stops streaming texture `name` if nothing of it is on the GPU yet
    /// (a cancelled asset group); one with a stand-in up streams on.
    pub(crate) fn cancel_texture_stream(&mut self, name: &str) {
        if let Some(t) = self.streaming.textures.get(name)
            && t.texture.is_none()
        {
            self.streaming.textures.remove(name);
        }
    }

    /// Whether streamed texture `name` is there or on its way.
    pub(crate) fn knows_streamed_texture(&self, name: &str) -> bool {
        self.streaming.textures.get(name).is_some_and(|t| {
            t.state != AssetState::Failed && t.texture.is_none_or(|t| self.textures_live.contains(t.id))
        })
    }

    /// Frees streamed texture `name`, wherever its stream is.
    pub(crate) fn free_streamed_texture(&mut self, name: &str) {
        match self.streaming.textures.get(name).map(|t| t.texture) {
            Some(Some(texture)) => self.free(texture),
            Some(None) => {
                self.streaming.textures.remove(name);
            }
            None => {}
        }
    }

    fn max_texture_side(&self) -> u32 {
        if self.headless {
            return u32::MAX;
        }
        self.renderer
            .as_ref()
            .map_or(u32::MAX, crate::render::Renderer::max_texture_size)
    }
}

/// # Budgets and diagnostics: streamed assets
impl crate::gfx::Graphics {
    /// Texture `id` was freed (`Ctx::free`): forget its stream and its
    /// bytes in the texture budget now, not when its name is next asked for.
    pub(crate) fn forget_streamed_texture_id(&mut self, id: u32) {
        if let Some(name) = self.streaming.texture_names.remove(&id) {
            self.streaming.textures.remove(&name);
            self.residency.set_mut(ResidencyKind::Texture).forget(&name);
        }
    }

    /// Where the streamed or resident asset of `kind` called `name` is.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.gfx.asset_state(ponko::streaming::ResidencyKind::Texture, "sky.png"), ponko::streaming::AssetState::Unknown);
    ///     ctx.gfx.stream_texture("sky.png"); // not there: fails on a worker
    ///     ctx.finish_uploads();
    ///     assert_eq!(ctx.gfx.asset_state(ponko::streaming::ResidencyKind::Texture, "sky.png"), ponko::streaming::AssetState::Failed);
    ///     assert_eq!(ctx.gfx.asset_error(ponko::streaming::ResidencyKind::Texture, "sky.png").unwrap().kind(), ErrorKind::NotFound);
    /// });
    /// ```
    #[must_use]
    pub fn asset_state(&self, kind: ResidencyKind, name: &str) -> AssetState {
        match kind {
            ResidencyKind::Texture => match self.streaming.textures.get(name) {
                Some(t) if t.texture.is_some_and(|tex| !self.textures_live.contains(tex.id)) => AssetState::Unknown,
                Some(t) => t.state,
                None => AssetState::Unknown,
            },
            #[cfg(feature = "3d")]
            ResidencyKind::Mesh => self.mesh_state(name),
            #[cfg(not(feature = "3d"))]
            ResidencyKind::Mesh => AssetState::Unknown,
        }
    }

    /// Why loading the asset of `kind` called `name` failed, while it is
    /// [`AssetState::Failed`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     // Only a failed asset has an error.
    ///     assert!(ctx.gfx.asset_error(ponko::streaming::ResidencyKind::Texture, "fine.png").is_none());
    /// });
    /// ```
    #[must_use]
    pub fn asset_error(&self, kind: ResidencyKind, name: &str) -> Option<&crate::error::Error> {
        if self.asset_state(kind, name) != AssetState::Failed {
            return None;
        }
        self.streaming.errors.get(&(kind_key(kind), name.to_string()))
    }

    /// Every asset streamed or loaded under residency, by kind then name:
    /// its state, handle id and GPU resolution. For diagnostics (`perf.get`
    /// lists them too).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(ctx.gfx.streamed_assets().is_empty(), "nothing streamed yet");
    /// });
    /// ```
    #[must_use]
    pub fn streamed_assets(&self) -> Vec<StreamedAsset> {
        let mut out = Vec::new();
        self.streamed_assets_into(&mut out);
        out
    }

    /// Replaces `out` with [`streamed_assets`](Self::streamed_assets), by kind
    /// then name. The old contents are dropped and the vector and each
    /// record's name string are reused (clearing `out` yourself first only
    /// throws the strings away), so only new records or longer names allocate.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mut assets = Vec::new();
    ///     ctx.gfx.streamed_assets_into(&mut assets);
    ///     assert!(assets.is_empty(), "nothing streamed yet");
    /// });
    /// ```
    pub fn streamed_assets_into(&self, out: &mut Vec<StreamedAsset>) {
        let mut at = 0;
        self.visit_streamed_assets(|kind, name, state, id, size| {
            write_streamed(out, &mut at, kind, name, state, id, size);
        });
        out.truncate(at);
    }

    /// Visits the streamed and resident assets in the same order as
    /// [`streamed_assets`](Self::streamed_assets), without allocating.
    /// The visitor receives kind, name, state, optional handle id and GPU resolution.
    pub fn visit_streamed_assets(&self, mut visit: impl FnMut(ResidencyKind, &str, AssetState, Option<u32>, [u32; 2])) {
        #[cfg(feature = "3d")]
        self.visit_streamed_meshes(&mut visit);
        for (name, t) in &self.streaming.textures {
            visit(
                ResidencyKind::Texture,
                name,
                self.asset_state(ResidencyKind::Texture, name),
                t.texture.map(|t| t.id),
                t.size,
            );
        }
    }

    /// Sets how many bytes the upload step may send to the GPU each frame;
    /// `None` for no limit. Default [`DEFAULT_UPLOAD_BUDGET`]. A smaller
    /// budget spreads streaming over more frames and keeps each one short;
    /// one upload larger than the budget still goes, alone in its frame.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.set_upload_budget(Some(4 << 20)); // 4 MiB a frame
    ///     assert_eq!(ctx.gfx.upload_stats().budget, Some(4 << 20));
    ///     ctx.gfx.set_upload_budget(None); // no limit
    ///     assert_eq!(ctx.gfx.upload_stats().budget, None);
    /// });
    /// ```
    pub fn set_upload_budget(&mut self, bytes_per_frame: Option<u64>) {
        self.streaming.budget = bytes_per_frame;
        self.streaming.stats.budget = bytes_per_frame;
    }

    /// With `on`, the upload step waits for each queued asset's decoding
    /// instead of moving on to the next, so every [`AssetState`] changes in
    /// a frame that depends only on the order assets were asked for and the
    /// upload budget: replays, lockstep games and tests see the same
    /// frames each run. Off by default, so frames never wait for a decode;
    /// then the frame an asset arrives in, and the order new textures get
    /// their ids in, follow when decodes finish and can differ between runs.
    ///
    /// States are fixed per frame, not per simulation tick: a frame can run
    /// several ticks or none, so for the same ticks each run, also run the
    /// same frames (as headless runs and fixed frame rates do).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     // A replay or a lockstep game wants the same frames every run.
    ///     ctx.gfx.set_deterministic_uploads(true);
    /// });
    /// ```
    pub fn set_deterministic_uploads(&mut self, on: bool) {
        self.streaming.deterministic = on;
    }

    /// The upload queue's budget and counters.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let stats = ctx.gfx.upload_stats();
    ///     assert_eq!((stats.pending, stats.total_uploads, stats.failures), (0, 0, 0));
    /// });
    /// ```
    #[must_use]
    pub fn upload_stats(&self) -> UploadStats {
        let mut stats = self.streaming.stats;
        stats.budget = self.streaming.budget;
        stats.pending = self.streaming.pending();
        stats
    }

    /// Texture `id` was given pixels at its full size (`update_texture`, hot
    /// reload): if streamed, it is resident at full resolution now.
    pub(crate) fn streamed_texture_restored(&mut self, id: u32) {
        let Some(name) = self.streaming.texture_names.get(&id).cloned() else {
            return;
        };
        let now = (self.frame, self.sim_tick);
        let Some(t) = self.streaming.textures.get_mut(&name) else {
            return;
        };
        let Some(texture) = t.texture else {
            return;
        };
        t.size = [texture.width(), texture.height()];
        t.levels.clear();
        t.job = None;
        t.at = 0;
        t.state = AssetState::Resident;
        let bytes = self
            .asset_ledger
            .textures
            .get(&id)
            .copied()
            .unwrap_or_else(|| crate::inventory::rgba8_bytes(texture.width(), texture.height()));
        let set = self.residency.set_mut(ResidencyKind::Texture);
        if set.get(&name).is_some() {
            set.set_bytes(&name, bytes);
        } else {
            let origin = self.streaming.textures[&name]
                .origin
                .clone()
                .unwrap_or(Origin::File(name.clone().into()));
            set.insert(&name, (id, origin), bytes, false, now);
        }
    }
}

/// The block formats a streamed texture may stay in (nothing to choose
/// without the `compressed-textures` feature).
#[cfg(feature = "compressed-textures")]
type TextureFormats = crate::compressed::GpuFormats;
#[cfg(not(feature = "compressed-textures"))]
#[derive(Clone, Copy, Default)]
struct TextureFormats;

/// Decodes texture `name` from `bytes` into its resolutions: a KTX2 or DDS
/// file in a block format `gpu` samples into its own mip levels.
fn decode_texture(
    name: &str,
    origin: Origin,
    bytes: Result<Vec<u8>, crate::error::Error>,
    max: u32,
    gpu: TextureFormats,
) -> Result<(Origin, Pyramid), crate::error::Error> {
    let bytes = bytes.map_err(|e| e.with_path(name))?;
    let what = origin.describe(name);
    #[cfg(feature = "compressed-textures")]
    if let Some(decoded) = crate::compressed::decode(&bytes, name, &what, gpu) {
        return Ok(match decoded? {
            crate::compressed::Decoded::Rgba(image) => (origin, pyramid(image, max)),
            crate::compressed::Decoded::Blocks(image) => {
                let levels = blocks_pyramid(name, &origin, &image, max)?;
                (origin, levels)
            }
        });
    }
    #[cfg(not(feature = "compressed-textures"))]
    let TextureFormats = gpu;
    let image = assets::decode_image(&bytes, name, &what)?;
    Ok((origin, pyramid(image, max)))
}

/// [`block_pyramid`], or why there is none.
#[cfg(feature = "compressed-textures")]
fn blocks_pyramid(
    name: &str,
    origin: &Origin,
    image: &crate::compressed::CompressedImage,
    max: u32,
) -> Result<Pyramid, crate::error::Error> {
    let levels = block_pyramid(image, max);
    if levels.is_empty() {
        let what = origin.describe(name);
        return Err(crate::error::Error::new(
            crate::error::ErrorKind::Limit,
            format!("{what} is larger than this GPU's textures and has no smaller mip level to use"),
        )
        .with_path(name));
    }
    Ok(levels)
}

// Replace a slot without dropping its owned name buffer.
fn write_streamed(
    out: &mut Vec<StreamedAsset>,
    at: &mut usize,
    kind: ResidencyKind,
    name: &str,
    state: AssetState,
    id: Option<u32>,
    size: [u32; 2],
) {
    if *at == out.len() {
        out.push(StreamedAsset {
            kind,
            name: name.into(),
            state,
            id,
            size,
        });
    } else {
        let record = &mut out[*at];
        record.name.clear();
        record.name.push_str(name);
        record.kind = kind;
        record.state = state;
        record.id = id;
        record.size = size;
    }
    *at += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_state_display_is_its_name() {
        for v in [
            AssetState::Unknown,
            AssetState::Loading,
            AssetState::Uploading,
            AssetState::Streaming,
            AssetState::Resident,
            AssetState::Evicted,
            AssetState::Failed,
        ] {
            assert_eq!(v.to_string(), v.name());
        }
    }

    /// The formats a texture decode targets (a unit struct without compressed
    /// textures, a set of supported formats with them).
    #[allow(clippy::default_constructed_unit_structs)]
    fn formats() -> TextureFormats {
        TextureFormats::default()
    }

    fn image(w: u32, h: u32) -> assets::Image {
        assets::Image {
            width: w,
            height: h,
            rgba: vec![128; (w * h * 4) as usize],
        }
    }

    #[test]
    fn pyramid_halves_down_to_the_stand_in() {
        let p = pyramid(image(256, 64), u32::MAX);
        let sizes: Vec<(u32, u32)> = p.iter().map(|l| (l.width, l.height)).collect();
        assert_eq!(sizes, [(256, 64), (128, 32), (64, 16), (32, 8)]);
        assert!(p.iter().all(|l| l.rgba.len() == (l.width * l.height * 4) as usize));
    }

    #[test]
    fn pyramid_skips_levels_larger_than_the_gpu_allows() {
        let p = pyramid(image(1024, 1024), 256);
        assert_eq!((p[0].width, p[0].height), (256, 256));
        assert_eq!(p.last().map(|l| l.width), Some(32));
    }

    #[test]
    fn small_images_are_their_own_stand_in() {
        let p = pyramid(image(3, 5), u32::MAX);
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn halving_averages_blocks() {
        let level = Level::new(
            2,
            2,
            [
                [0, 0, 0, 255],
                [255, 255, 255, 255],
                [0, 0, 0, 255],
                [255, 255, 255, 255],
            ]
            .concat(),
        );
        let half = halve(&level);
        assert_eq!((half.width, half.height), (1, 1));
        assert_eq!(half.rgba, [128, 128, 128, 255]);
    }

    /// A PNG of `width` x `height` noise.
    fn noise_png(width: u32, height: u32) -> Vec<u8> {
        let mut s = 0x2545_F491u32;
        let image = image::RgbaImage::from_fn(width, height, |_, _| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            image::Rgba([s as u8, (s >> 8) as u8, (s >> 16) as u8, (s >> 24) as u8])
        });
        let mut bytes = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    /// Steps `slices` to the end: its result and the slices it took.
    fn run<T>(slices: &mut dyn StreamSlices<T>, sources: &assets::SharedSources) -> (T, u32) {
        let mut n = 0;
        loop {
            n += 1;
            if let Some(done) = slices.step(sources).unwrap() {
                return (done, n);
            }
        }
    }

    fn same(a: &Pyramid, b: &Pyramid) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(a, b)| (a.width, a.height) == (b.width, b.height) && a.rgba == b.rgba)
    }

    #[test]
    fn sliced_texture_decodes_make_the_levels_the_worker_decode_makes() {
        let sources = assets::SharedSources::default();
        for (w, h, max) in [
            (1024, 1024, u32::MAX),
            (300, 77, u32::MAX),
            (513, 1025, 256),
            (20, 9, u32::MAX),
        ] {
            let png = noise_png(w, h);
            let formats = formats();
            let whole = decode_texture("t.png", Origin::File("t.png".into()), Ok(png.clone()), max, formats).unwrap();
            let mut slices = TextureSlices {
                name: "t.png".into(),
                max,
                gpu: formats,
                limits: assets::SourceLimits::default(),
                phase: TexturePhase::Read(Box::new(move || Ok((Origin::File("t.png".into()), png)))),
            };
            let ((origin, levels), _) = run(&mut slices, &sources);
            assert_eq!(origin, whole.0);
            assert!(same(&levels, &whole.1), "{w} x {h} at most {max}: other levels");
        }
    }

    /// A KTX2 file of noise BC1 blocks, 256 x 256 down to 1 x 1, its levels
    /// Zstandard-packed.
    #[cfg(feature = "compressed-textures")]
    fn noise_ktx2() -> Vec<u8> {
        use crate::compressed::{BlockFormat, tests};
        let levels = tests::noise_levels(BlockFormat::Bc1, 256, 256);
        tests::ktx2_file(Some(ktx2::Format::BC1_RGBA_UNORM_BLOCK), 256, 256, &levels, true)
    }

    #[cfg(feature = "compressed-textures")]
    #[test]
    fn sliced_ktx2_texture_decodes_make_the_levels_the_worker_decode_makes() {
        let sources = assets::SharedSources::default();
        let rgba_only = crate::compressed::GpuFormats::default();
        // Kept as blocks, and decoded to RGBA8 (then halved) on the CPU.
        for (gpu, max) in [
            (crate::compressed::GpuFormats::ALL, u32::MAX),
            (crate::compressed::GpuFormats::ALL, 64),
            (rgba_only, u32::MAX),
        ] {
            let file = noise_ktx2();
            let whole = decode_texture("t.ktx2", Origin::File("t.ktx2".into()), Ok(file.clone()), max, gpu).unwrap();
            let mut slices = TextureSlices {
                name: "t.ktx2".into(),
                max,
                gpu,
                limits: assets::SourceLimits::default(),
                phase: TexturePhase::Read(Box::new(move || Ok((Origin::File("t.ktx2".into()), file)))),
            };
            let ((_, levels), n) = run(&mut slices, &sources);
            assert!(same(&levels, &whole.1), "{gpu:?} at most {max}: other levels");
            assert!(
                levels.iter().zip(&whole.1).all(|(a, b)| a.blocks == b.blocks),
                "{gpu:?} at most {max}: other blocks"
            );
            // The read, a slice a level (nine, each small enough for one),
            // the choice, and for RGBA8: the 256 KiB of the 256 x 256
            // decode at 64 KiB a slice (four bands of 16 block rows) and
            // the halvings to 128, 64 and 32 (one each).
            let expected = if gpu == rgba_only { 1 + 9 + 1 + 4 + 3 } else { 1 + 9 + 1 };
            assert_eq!(n, expected, "{gpu:?} at most {max}");
        }
    }

    #[test]
    fn a_sliced_texture_takes_a_slice_per_few_rows_of_each_level() {
        let png = noise_png(1024, 1024);
        let mut slices = TextureSlices {
            name: "t.png".into(),
            max: u32::MAX,
            gpu: formats(),
            limits: assets::SourceLimits::default(),
            phase: TexturePhase::Read(Box::new(move || Ok((Origin::File("t.png".into()), png)))),
        };
        let (_, n) = run(&mut slices, &assets::SharedSources::default());
        // The read; 64 KiB of output a slice: 16 rows of the 1024-pixel
        // decode (64 slices), then the halvings to 512 (16), 256 (4), and
        // 128, 64 and 32 (one each).
        assert_eq!(n, 1 + 64 + 16 + 4 + 3);
    }

    #[test]
    fn a_broken_png_fails_its_slices_with_a_decode_error() {
        let mut png = noise_png(256, 256);
        png.truncate(png.len() / 2);
        let mut slices = TextureSlices {
            name: "cut.png".into(),
            max: u32::MAX,
            gpu: formats(),
            limits: assets::SourceLimits::default(),
            phase: TexturePhase::Read(Box::new(move || Ok((Origin::File("cut.png".into()), png)))),
        };
        let sources = assets::SharedSources::default();
        let error = loop {
            match slices.step(&sources) {
                Ok(None) => {}
                Ok(Some(_)) => panic!("half a file decoded"),
                Err(e) => break e,
            }
        };
        assert_eq!(
            (error.kind(), error.path()),
            (crate::error::ErrorKind::Decode, Some("cut.png"))
        );
    }

    #[test]
    fn without_workers_a_streamed_texture_decodes_as_many_slices_a_frame_as_the_budget_holds() {
        use crate::prelude::*;
        Game::new("t", 1, 1).hot_reload(false).run_headless_with(0, |ctx| {
            ctx.gfx.streaming.sliced = Some(true);
            // Each piece counts as 0.125 ms whatever it takes: four a frame
            // at a 0.5 ms budget, however busy the machine is.
            ctx.assets.groups.piece_cost = Some(0.125 / 1000.0);
            ctx.assets.set_group_frame_budget(0.5);
            ctx.assets
                .add_background_source(assets::MemorySource::new("mem").with("big.png", noise_png(1024, 1024)));
            assert_eq!(ctx.gfx.stream_texture("big.png"), None);
            let mut frames = Vec::new();
            while ctx.gfx.asset_state(ResidencyKind::Texture, "big.png") != AssetState::Resident {
                ctx.pump_asset_groups();
                ctx.pump_streaming();
                frames.push(ctx.gfx.upload_stats().frame_slices);
                assert!(frames.len() < 1000, "never loaded");
            }
            let decoding: Vec<u32> = frames.iter().copied().filter(|&n| n > 0).collect();
            // The read and 87 slices (see the test above), four a frame.
            assert_eq!(decoding.iter().sum::<u32>(), 88, "{frames:?}");
            assert!(decoding.iter().all(|&n| n <= 4), "{frames:?}");
            assert_eq!(decoding.len(), 22, "{frames:?}");
            let texture = ctx.gfx.stream_texture("big.png").expect("loaded");
            assert_eq!((texture.width(), texture.height()), (1024, 1024));
        });
    }

    #[test]
    fn without_workers_a_group_leaves_streamed_decodes_what_its_step_did_not_spend() {
        use crate::prelude::*;
        Game::new("t", 1, 1).hot_reload(false).run_headless_with(0, |ctx| {
            ctx.gfx.streaming.sliced = Some(true);
            ctx.assets.groups.sliced = Some(true);
            ctx.assets.groups.piece_cost = Some(0.125 / 1000.0);
            ctx.assets.set_group_frame_budget(0.5);
            ctx.assets.add_background_source(
                assets::MemorySource::new("mem")
                    .with("a.png", noise_png(512, 512))
                    .with("b.png", noise_png(512, 512)),
            );
            let id = ctx.assets.start_group(assets::AssetGroup::new("g").texture("a.png"));
            assert_eq!(ctx.gfx.stream_texture("b.png"), None);
            let mut frames = 0;
            while ctx.assets.group_state(id) == assets::GroupState::Loading {
                ctx.pump_asset_groups();
                ctx.pump_streaming();
                let (group, streams) = (ctx.assets.group_stats().pieces, ctx.gfx.upload_stats().frame_slices);
                // The two share the frame's four pieces (the group's first,
                // streaming at least one).
                assert!(group + streams <= 4 || streams == 1, "{group} + {streams}");
                frames += 1;
                assert!(frames < 1000);
            }
            ctx.finish_uploads();
            assert_eq!(
                ctx.gfx.asset_state(ResidencyKind::Texture, "b.png"),
                AssetState::Resident
            );
        });
    }
}
