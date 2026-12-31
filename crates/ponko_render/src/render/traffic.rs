//! Counts what the renderer sends to the GPU: bytes written into buffers
//! and textures, by kind, and buffers created. Every upload and buffer
//! creation in the renderer goes through these functions; the renderer
//! takes the counts once per drawn frame into `RenderStats::uploads`.
//!
//! The counts live in a thread-local: a renderer prepares, uploads and
//! takes them on one thread, and renderers on other threads (tests run
//! side by side) don't mix into each other's counts.

use std::cell::Cell;

use super::GpuUploads;

/// What an upload is for: the field of [`GpuUploads`] it counts into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub enum Upload {
    /// Per-frame 3D model records (transforms and colors).
    Instances,
    /// 2D sprite records.
    Sprites,
    /// Persistent instance batches and their culling data.
    StaticBatches,
    /// Small per-frame uniforms: cameras, post-processing, effect settings.
    Uniforms,
    /// Light and decal grids.
    Lights,
    /// Material parameters.
    Materials,
    /// Skinning: joint matrices, weights, posed vertices.
    Skins,
    /// Mesh vertices and indices, and game-made GPU buffers.
    Meshes,
    /// Texture pixels (images, probes).
    Textures,
    /// Everything else (particles, 3D text, occlusion grids, ...).
    Other,
}

thread_local! {
    static COUNTS: Cell<GpuUploads> = const { Cell::new(GpuUploads::ZERO) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Upload calls: `write_buffer`, `write_texture`, `create_buffer_init`.
    /// In `wgpu` each write makes and maps a staging buffer of its own.
    static WRITES: Cell<[u32; 10]> = const { Cell::new([0; 10]) };
}

/// The upload calls since the last call on this thread, by [`Upload`] kind
/// (indexed `kind as usize`), which are then reset.
#[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
#[doc(hidden)]
pub fn take_writes() -> [u32; 10] {
    WRITES.with(|w| w.replace([0; 10]))
}

fn count(f: impl FnOnce(&mut GpuUploads)) {
    COUNTS.with(|c| {
        let mut counts = c.get();
        f(&mut counts);
        c.set(counts);
    });
}

fn add(kind: Upload, bytes: u64) {
    #[cfg(any(test, feature = "test-support"))]
    WRITES.with(|w| {
        let mut writes = w.get();
        writes[kind as usize] += 1;
        w.set(writes);
    });
    count(|c| {
        let field = match kind {
            Upload::Instances => &mut c.instances,
            Upload::Sprites => &mut c.sprites,
            Upload::StaticBatches => &mut c.static_batches,
            Upload::Uniforms => &mut c.uniforms,
            Upload::Lights => &mut c.lights,
            Upload::Materials => &mut c.materials,
            Upload::Skins => &mut c.skins,
            Upload::Meshes => &mut c.meshes,
            Upload::Textures => &mut c.textures,
            Upload::Other => &mut c.other,
        };
        *field += bytes;
    });
}

fn created(size: u64) {
    count(|c| {
        c.buffers_created += 1;
        c.buffer_bytes_created += size;
    });
}

/// Whether a buffer holding `capacity` items must be replaced to hold
/// `needed`; if so, sets `capacity` to the size to make it (`needed`
/// rounded up to a power of two, so a buffer that keeps growing is
/// replaced only a logarithmic number of times, but never past `most`,
/// the most the device's buffers hold) and counts a reallocation.
/// Capacities never shrink.
///
/// The caller then makes the new buffer, and everything that refers to the
/// old one (bind groups, a [`Mirror`]) anew: the old one is dropped. When
/// `needed` is more than `most`, `capacity` ends below it: the caller
/// draws only what fits, and says so (see [`too_big`]).
#[doc(hidden)]
pub fn outgrown(capacity: &mut usize, needed: usize, most: usize) -> bool {
    if needed <= *capacity {
        return false;
    }
    let grown = needed.next_power_of_two().min(most);
    if grown <= *capacity {
        return false;
    }
    *capacity = grown;
    reallocated();
    true
}

/// The most bytes a buffer of `usage` can hold on `device`, a multiple of
/// 4: storage buffers are bound whole, so also no more than one binding.
pub(crate) fn most_bytes(device: &wgpu::Device, usage: wgpu::BufferUsages) -> usize {
    let limits = device.limits();
    let mut most = limits.max_buffer_size;
    if usage.contains(wgpu::BufferUsages::STORAGE) {
        most = most.min(limits.max_storage_buffer_binding_size);
    }
    usize::try_from(most).unwrap_or(usize::MAX) / 4 * 4
}

/// Says `message` where a developer sees it on every platform: stderr,
/// or the browser's console (stderr goes nowhere there).
#[doc(hidden)]
pub fn warn(message: &str) {
    ponko_base::messages::say_plain(ponko_base::messages::Level::Warn, None, message);
}

/// Reports (see [`warn`]) that `what` needed `needed` bytes, more than the
/// `most` this device's buffers hold, and what is drawn instead (`then`).
/// The caller reports once until it fits again, not every frame.
pub(crate) fn too_big(what: &str, needed: usize, most: usize, then: &str) {
    #[cfg(any(test, feature = "test-support"))]
    TOO_BIG.with(|c| c.set(c.get() + 1));
    warn(&format!(
        "ponko: {what} need {needed} bytes, more than this GPU's buffers hold ({most}); {then}"
    ));
}

/// Like [`too_big`], for a count that isn't bytes: `what` are `needed`,
/// more than the `most` the device takes at once.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub fn too_many(what: &str, needed: u64, most: u64, then: &str) {
    #[cfg(any(test, feature = "test-support"))]
    TOO_BIG.with(|c| c.set(c.get() + 1));
    warn(&format!(
        "ponko: {what}: {needed}, more than this GPU takes at once ({most}); {then}"
    ));
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TOO_BIG: Cell<u32> = const { Cell::new(0) };
}

/// The [`too_big`] reports since the last call on this thread.
#[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
#[doc(hidden)]
pub fn take_too_big() -> u32 {
    TOO_BIG.with(|c| c.replace(0))
}

/// Counts a buffer or texture replaced by a bigger one (see [`outgrown`]).
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
pub(crate) fn reallocated() {
    count(|c| c.reallocations += 1);
}

/// Counted uploads and buffer creations: `device.new_buffer(&desc)` for
/// `create_buffer`, `device.uploading(kind).create_buffer_init(&desc)`,
/// and `queue.uploading(kind).write_buffer(..)` / `.write_texture(..)`.
#[doc(hidden)]
pub trait Counted {
    /// This device or queue, counting what it uploads as `kind`.
    fn uploading(&self, kind: Upload) -> Uploading<'_, Self> {
        Uploading { to: self, kind }
    }
}
impl Counted for wgpu::Device {}
impl Counted for wgpu::Queue {}

/// A device or queue whose uploads count as one kind.
#[doc(hidden)]
pub struct Uploading<'a, T: ?Sized> {
    to: &'a T,
    kind: Upload,
}

impl Uploading<'_, wgpu::Queue> {
    /// `Queue::write_buffer`, counted. While a [`WriteBatch`] gathers this
    /// thread's writes (see [`begin_batch`]), a small one joins it instead.
    pub fn write_buffer(&self, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) {
        add(self.kind, data.len() as u64);
        // A step whose uploads the GPU times makes a mesh buffer's copy
        // itself, after whatever is held, so the writes keep their order.
        if self.kind == Upload::Meshes && super::upload_timer::active() {
            submit_held();
            if super::upload_timer::write_buffer(buffer, offset, data) {
                return;
            }
        }
        if batched(buffer, offset, data) {
            return;
        }
        // wgpu's own allocations (a staging buffer a write) aren't the
        // caller's: tests that count a module's allocations leave them out.
        #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
        let _wgpu = crate::three::test_alloc::unmarked();
        // Lands at the next submission: what is held must go first.
        submit_held();
        self.to.write_buffer(buffer, offset, data);
    }
    /// `Queue::write_texture`, counted. While a [`WriteBatch`] gathers this
    /// thread's writes, a small one of an uncompressed format joins it.
    pub fn write_texture(
        &self,
        texture: wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        layout: wgpu::TexelCopyBufferLayout,
        size: wgpu::Extent3d,
    ) {
        add(self.kind, data.len() as u64);
        // A step whose uploads the GPU times makes the copy itself, after
        // whatever is held, so the writes keep their order.
        if self.kind == Upload::Textures && super::upload_timer::active() {
            submit_held();
            if super::upload_timer::write_texture(&texture, data, layout, size) {
                return;
            }
        }
        if batched_texture(&texture, data, layout, size) {
            return;
        }
        submit_held();
        self.to.write_texture(texture, data, layout, size);
    }
}

/// The largest write a [`WriteBatch`] gathers with the others. A larger one
/// gets a kept buffer of its own (see [`Kept`]), so its bytes aren't copied
/// twice; in a browser, which has none, it is written on its own, unless its
/// buffer already has batched writes this frame: it then joins them, to land
/// after them.
#[doc(hidden)]
pub const BATCHED_WRITE_BYTES: usize = 64 * 1024;

/// A frame's small buffer writes, gathered into one upload.
///
/// `wgpu` makes, maps and frees a staging buffer for every
/// `Queue::write_buffer` (`wgpu-core`'s `Queue::write_buffer` makes a
/// `StagingBuffer` each call), with a few heap allocations each. While a
/// batch is active on a thread (see [`begin_batch`]), the writes made
/// there go into one byte list instead, and [`upload`](Self::upload)
/// copies it into one staging buffer kept from frame to frame;
/// [`record`](Self::record) then records a copy from it into each
/// destination, at the start of the frame's first command buffer (before
/// anything that reads those buffers). Nothing changes
/// on the GPU: the same bytes land in the same places, in the order they
/// were written, before the frame's passes run.
///
/// A write too big for the byte list ([`BATCHED_WRITE_BYTES`]) goes into a
/// staging buffer of its own, kept as well, and is copied in its turn. An
/// unaligned one, or one made on another thread, goes straight to `wgpu`, and
/// so does a big one in a browser: it lands ahead of the
/// batch's copies, which is the order it was made in unless its buffer
/// already had a batched write, in which case it joins the batch. A
/// buffer grown while a batch gathers copies its old contents over after
/// the batch's writes so far (see [`submit_copy`]). Texture writes of
/// formats of single-texel blocks join it too.
#[derive(Default)]
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub struct WriteBatch {
    bytes: Vec<u8>,
    copies: Vec<BatchedCopy>,
    staging: Option<wgpu::Buffer>,
    /// While command buffers are held (see [`hold`]): the hold this batch's
    /// staging buffer is being filled for, and the bytes of it the held
    /// buffers' copies still read. Each upload goes after them.
    used: (u64, u64),
    /// The hold (see [`hold`]) of the last upload, for copies recorded on
    /// another thread, which doesn't know of it.
    hold: Option<u64>,
    kept: KeptBuffers,
    /// Kept buffers whose copies wait for [`record`](Self::record).
    filled: Vec<Kept>,
}

/// One batched write: `size` bytes from `from` in `source` to `to`.
struct BatchedCopy {
    to: Destination,
    from: u64,
    size: u64,
    source: Source,
}

/// Where a batched write's bytes are.
#[derive(Clone, Copy, PartialEq)]
enum Source {
    /// In the byte list, until the next upload.
    Bytes,
    /// In the batch's `staging` buffer.
    Staging,
    /// In this one of the batch's `filled` buffers.
    Kept(usize),
}

/// A staging buffer that stays mapped until it is filled, and is mapped
/// again once the GPU has copied from it.
///
/// `Queue::write_buffer` makes a staging buffer for every call: memory the
/// CPU touches for the first time. On an Apple M4 Max (Metal, release, median
/// of 300) one write of 8 MiB and its submission took 1.51 ms that way and
/// 0.29 ms with a kept buffer; 1 MiB 0.38 and 0.15 ms, 256 KiB 0.16 and
/// 0.07 ms.
struct Kept {
    buffer: wgpu::Buffer,
    /// Mapped, for the next bytes.
    ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Batches since it was filled.
    idle: u32,
    /// The hold (see [`hold`]) its copies were recorded in.
    hold: Option<u64>,
}

/// The batches after which a kept buffer nobody filled is freed.
const KEPT_IDLE_BATCHES: u32 = 240;
/// The smallest kept buffer.
const KEPT_BYTES: u64 = 16 * 1024;

/// A [`WriteBatch`]'s kept buffers (see [`Kept`]). None in a browser, where
/// mapping goes through another process, and where Safari on iOS sometimes
/// maps nothing (see `init_unmapped`).
#[derive(Default)]
struct KeptBuffers {
    device: Option<wgpu::Device>,
    /// Mapped, or about to be.
    free: Vec<Kept>,
    /// Their copies are recorded; mapped again at the next batch, when
    /// those are submitted.
    recorded: Vec<Kept>,
}

#[cfg_attr(not(feature = "3d"), allow(dead_code))]
impl KeptBuffers {
    /// Starts a batch: maps the buffers whose copies were submitted, and
    /// frees those nobody needed for a while.
    fn begin(&mut self, device: &wgpu::Device) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        if self.device.as_ref() != Some(device) {
            self.free.clear();
            self.recorded.clear();
            self.device = Some(device.clone());
        }
        for kept in &mut self.free {
            kept.idle += 1;
        }
        self.free.retain(|k| k.idle < KEPT_IDLE_BATCHES);
        // wgpu's allocations, as in `write_buffer`.
        #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
        let _wgpu = crate::three::test_alloc::unmarked();
        // Copies in held command buffers aren't submitted yet.
        let hold = held_generation();
        for kept in self.recorded.extract_if(.., |k| k.hold.is_none() || k.hold != hold) {
            let ready = kept.ready.clone();
            // One that can't be mapped (a lost device) is never ready, and
            // so freed.
            kept.buffer.slice(..).map_async(wgpu::MapMode::Write, move |mapped| {
                ready.store(mapped.is_ok(), std::sync::atomic::Ordering::Release);
            });
            self.free.push(kept);
        }
    }

    /// A buffer that holds `data`, unmapped, for a copy to read. `None` in a
    /// browser, and on a lost device.
    fn fill(&mut self, data: &[u8]) -> Option<Kept> {
        let device = self.device.as_ref()?;
        let len = data.len() as u64;
        // The smallest that fits, but none so much bigger that a big write
        // would then find it taken.
        let fits = |k: &Kept| {
            let size = k.buffer.size();
            size >= len && size <= (2 * len).max(KEPT_BYTES) && k.ready.load(std::sync::atomic::Ordering::Acquire)
        };
        let free = (0..self.free.len())
            .filter(|&i| fits(&self.free[i]))
            .min_by_key(|&i| self.free[i].buffer.size());
        // wgpu's allocations, as in `write_buffer`.
        #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
        let _wgpu = crate::three::test_alloc::unmarked();
        let kept = match free {
            Some(i) => self.free.swap_remove(i),
            None => {
                // Some room, for a write that grows from frame to frame.
                let step = (len.next_power_of_two() / 8).max(KEPT_BYTES);
                Kept {
                    buffer: device.new_buffer(&wgpu::BufferDescriptor {
                        label: Some("kept writes"),
                        size: len.next_multiple_of(step),
                        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::MAP_WRITE,
                        mapped_at_creation: true,
                    }),
                    ready: Default::default(),
                    idle: 0,
                    hold: None,
                }
            }
        };
        kept.ready.store(false, std::sync::atomic::Ordering::Release);
        let mut mapped = kept.buffer.get_mapped_range_mut(..len).ok()?;
        mapped.slice(..).copy_from_slice(data);
        drop(mapped);
        kept.buffer.unmap();
        Some(Kept { idle: 0, ..kept })
    }
}

/// Where a batched write goes.
enum Destination {
    /// At `offset` in a buffer.
    Buffer(wgpu::Buffer, u64),
    /// Into part of a texture, from rows of `bytes_per_row` (a multiple of
    /// `wgpu::COPY_BYTES_PER_ROW_ALIGNMENT`) in the staging buffer.
    Texture {
        texture: wgpu::Texture,
        mip_level: u32,
        origin: wgpu::Origin3d,
        aspect: wgpu::TextureAspect,
        extent: wgpu::Extent3d,
        bytes_per_row: u32,
    },
}

impl Destination {
    fn is_buffer(&self, buffer: &wgpu::Buffer) -> bool {
        matches!(self, Self::Buffer(b, _) if b == buffer)
    }
    fn is_texture(&self, texture: &wgpu::Texture) -> bool {
        matches!(self, Self::Texture { texture: t, .. } if t == texture)
    }
}

thread_local! {
    static BATCH: std::cell::RefCell<Option<WriteBatch>> = const { std::cell::RefCell::new(None) };
}

/// Gathers this thread's buffer writes, for `device`, into `batch` until
/// [`end_batch`]. What the batch recorded before must be submitted or held.
/// `false` (and `batch` dropped) when a batch is already gathering here:
/// the outer one takes the writes.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub fn begin_batch(mut batch: WriteBatch, device: &wgpu::Device) -> bool {
    BATCH.with(|b| {
        let mut b = b.borrow_mut();
        if b.is_some() {
            return false;
        }
        batch.kept.begin(device);
        *b = Some(batch);
        true
    })
}

/// Stops gathering this thread's writes and gives the batch back.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub fn end_batch() -> WriteBatch {
    BATCH.with(|b| b.borrow_mut().take()).unwrap_or_default()
}

/// The unchanged bytes a uniform's [`Mirror::upload`] writes along between
/// two changed runs rather than starting another write, while a
/// [`WriteBatch`] gathers this thread's writes: there a write costs a copy
/// command (and `wgpu` a heap allocation for its barriers), and a few
/// kilobytes more of a uniform cost next to nothing. Records written per
/// model (instances, motion) keep uploading only what changed.
pub(crate) const BATCHED_BRIDGE_BYTES: usize = 4096;

/// [`BATCHED_BRIDGE_BYTES`] in pages of `page` bytes while a batch gathers
/// this thread's writes, otherwise 0.
fn batched_bridge(page: usize) -> usize {
    if gathering() {
        BATCHED_BRIDGE_BYTES / page.max(1)
    } else {
        0
    }
}

/// Puts a write into this thread's batch, if one is gathering and the
/// write belongs there (see [`WriteBatch`]).
fn batched(buffer: &wgpu::Buffer, offset: u64, data: &[u8]) -> bool {
    let aligned = data.len().is_multiple_of(4) && offset.is_multiple_of(4) && !data.is_empty();
    BATCH.with(|b| {
        let Ok(mut b) = b.try_borrow_mut() else {
            return false;
        };
        let Some(batch) = b.as_mut() else {
            return false;
        };
        if !copies_into(buffer.usage(), cfg!(target_arch = "wasm32")) {
            return false;
        }
        if aligned && data.len() > BATCHED_WRITE_BYTES && batch.push_large(buffer, offset, data) {
            return true;
        }
        let joins = || batch.copies.iter().any(|c| c.to.is_buffer(buffer));
        // While command buffers are held (see `hold`), a write made on its
        // own would land ahead of them: every one that can joins.
        let own = data.len() > BATCHED_WRITE_BYTES && held_generation().is_none();
        if !aligned || own && !joins() {
            return false;
        }
        batch.push(buffer, offset, data);
        true
    })
}

/// Whether a buffer of `usage` can take the batch's copy from its staging
/// buffer: not an index buffer in a browser (`browser`), where WebGL2
/// copies into an index buffer only from another index buffer (wgpu's
/// `DownlevelFlags::UNRESTRICTED_INDEX_BUFFER`; WebGPU could, but which of
/// the two draws isn't known here). Such a write goes on its own, as
/// `Queue::write_buffer` (WebGL2's `bufferSubData`).
fn copies_into(usage: wgpu::BufferUsages, browser: bool) -> bool {
    !(browser && usage.contains(wgpu::BufferUsages::INDEX))
}

/// [`batched`] for a texture write: one of a format of single-texel
/// blocks, whose rows are laid out again (padded to
/// `wgpu::COPY_BYTES_PER_ROW_ALIGNMENT`) to be copied from the staging
/// buffer.
fn batched_texture(
    texture: &wgpu::TexelCopyTextureInfo<'_>,
    data: &[u8],
    layout: wgpu::TexelCopyBufferLayout,
    extent: wgpu::Extent3d,
) -> bool {
    let format = texture.texture.format();
    let Some(block) = format.block_copy_size(Some(texture.aspect)) else {
        return false;
    };
    if format.block_dimensions() != (1, 1)
        || extent.width == 0
        || extent.height == 0
        || extent.depth_or_array_layers == 0
    {
        return false;
    }
    let row = u64::from(extent.width) * u64::from(block);
    let src_row = layout.bytes_per_row.map_or(row, u64::from);
    let rows = u64::from(layout.rows_per_image.unwrap_or(extent.height));
    let (height, layers) = (u64::from(extent.height), u64::from(extent.depth_or_array_layers));
    // What wgpu would refuse is left for it to say.
    let last = layout.offset + ((layers - 1) * rows + height - 1) * src_row + row;
    if src_row < row || rows < height || last > data.len() as u64 {
        return false;
    }
    let padded = row.next_multiple_of(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
    BATCH.with(|b| {
        let Ok(mut b) = b.try_borrow_mut() else {
            return false;
        };
        let Some(batch) = b.as_mut() else {
            return false;
        };
        let joins = || batch.copies.iter().any(|c| c.to.is_texture(texture.texture));
        let own = padded * height * layers > BATCHED_WRITE_BYTES as u64 && held_generation().is_none();
        if own && !joins() {
            return false;
        }
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
        batch.bytes.resize(batch.bytes.len().next_multiple_of(align), 0);
        let from = batch.bytes.len() as u64;
        for layer in 0..layers {
            for y in 0..height {
                let at = (layout.offset + (layer * rows + y) * src_row) as usize;
                batch.bytes.extend_from_slice(&data[at..at + row as usize]);
                batch.bytes.resize(batch.bytes.len() + (padded - row) as usize, 0);
            }
        }
        batch.copies.push(BatchedCopy {
            to: Destination::Texture {
                texture: texture.texture.clone(),
                mip_level: texture.mip_level,
                origin: texture.origin,
                aspect: texture.aspect,
                extent,
                bytes_per_row: padded as u32,
            },
            from,
            size: padded * height * layers,
            source: Source::Bytes,
        });
        true
    })
}

#[cfg_attr(not(feature = "3d"), allow(dead_code))]
impl WriteBatch {
    /// A write in a kept buffer of its own, if there are any.
    fn push_large(&mut self, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) -> bool {
        let Some(kept) = self.kept.fill(data) else {
            return false;
        };
        self.copies.push(BatchedCopy {
            to: Destination::Buffer(buffer.clone(), offset),
            from: 0,
            size: data.len() as u64,
            source: Source::Kept(self.filled.len()),
        });
        self.filled.push(kept);
        true
    }

    fn push(&mut self, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) {
        let from = self.bytes.len() as u64;
        let size = data.len() as u64;
        self.bytes.extend_from_slice(data);
        // A write right after the last one, into the same buffer: one copy.
        if let Some(last) = self.copies.last_mut()
            && last.source == Source::Bytes
            && let Destination::Buffer(to, at) = &last.to
            && to == buffer
            && at + last.size == offset
            && last.from + last.size == from
        {
            last.size += size;
            return;
        }
        self.copies.push(BatchedCopy {
            to: Destination::Buffer(buffer.clone(), offset),
            from,
            size,
            source: Source::Bytes,
        });
    }

    /// Uploads the gathered bytes at once, into a kept buffer or, in a
    /// browser, with one write into the staging buffer (made, or made
    /// bigger, when they don't fit). Their copies into place
    /// wait for [`record`](Self::record), which must come before anything
    /// reads those buffers and before the next `upload`, unless command
    /// buffers are held (see [`hold`]): then each upload of the hold goes
    /// after the last one in the staging buffer, as copies of earlier ones
    /// wait in held buffers.
    #[doc(hidden)]
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.hold = held_generation();
        if self.copies.is_empty() || self.bytes.is_empty() {
            self.bytes.clear();
            return;
        }
        if let Some(kept) = self.kept.fill(&self.bytes) {
            self.uploaded(Source::Kept(self.filled.len()), 0);
            self.filled.push(kept);
            return;
        }
        let hold = self.hold;
        // Texture copies read rows from a multiple of the row alignment.
        let mut at = match hold {
            Some(hold) if self.used.0 == hold => self
                .used
                .1
                .next_multiple_of(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)),
            _ => 0,
        };
        let len = self.bytes.len() as u64;
        if self.staging.as_ref().is_none_or(|s| s.size() < at + len) {
            // Held copies keep reading the old one; this upload starts the
            // new one, which fits a whole hold's uploads next time.
            self.staging = Some(device.new_buffer(&wgpu::BufferDescriptor {
                label: Some("frame writes"),
                size: (at + len).next_power_of_two().max(4096),
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            at = 0;
        }
        if let Some(hold) = hold {
            self.used = (hold, at + len);
        }
        if let Some(staging) = &self.staging {
            // Counted when each write was gathered.
            queue.write_buffer(staging, at, &self.bytes);
        }
        self.uploaded(Source::Staging, at);
    }

    /// The gathered bytes are in `source` now, from `at` on.
    fn uploaded(&mut self, source: Source, at: u64) {
        for copy in self.copies.iter_mut().filter(|c| c.source == Source::Bytes) {
            copy.source = source;
            copy.from += at;
        }
        self.bytes.clear();
    }

    /// Whether uploaded writes wait for [`record`](Self::record).
    #[doc(hidden)]
    pub fn has_copies(&self) -> bool {
        !self.copies.is_empty()
    }

    /// Records the uploaded writes' copies into place, first in `encoder`,
    /// on any thread.
    #[doc(hidden)]
    pub fn record(&mut self, encoder: &mut wgpu::CommandEncoder) {
        for copy in &self.copies {
            let staging = match copy.source {
                Source::Kept(i) => Some(&self.filled[i].buffer),
                Source::Staging => self.staging.as_ref(),
                Source::Bytes => None,
            };
            if let Some(staging) = staging {
                match &copy.to {
                    Destination::Buffer(to, offset) => {
                        encoder.copy_buffer_to_buffer(staging, copy.from, to, *offset, copy.size);
                    }
                    Destination::Texture {
                        texture,
                        mip_level,
                        origin,
                        aspect,
                        extent,
                        bytes_per_row,
                    } => encoder.copy_buffer_to_texture(
                        wgpu::TexelCopyBufferInfo {
                            buffer: staging,
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: copy.from,
                                bytes_per_row: Some(*bytes_per_row),
                                rows_per_image: Some(extent.height),
                            },
                        },
                        wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: *mip_level,
                            origin: *origin,
                            aspect: *aspect,
                        },
                        *extent,
                    ),
                }
            }
        }
        self.copies.clear();
        // Writes of a frame that wasn't drawn go into a later hold.
        let hold = held_generation().or(self.hold);
        let recorded = self.filled.drain(..).map(|k| Kept { hold, ..k });
        self.kept.recorded.extend(recorded);
    }
}

/// Command buffers held back to be submitted together (see [`hold`]).
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
struct Held {
    /// The queue they go to, while holding.
    queue: Option<wgpu::Queue>,
    /// Kept between holds, so holding allocates nothing once warm.
    buffers: Vec<wgpu::CommandBuffer>,
    /// Command buffers held since [`hold`], submitted or not.
    held: usize,
    /// Which hold this is (counts up from 1), for [`WriteBatch::upload`].
    generation: u64,
    /// Submissions made while holding: one at the end, and one each time
    /// a write that cannot wait in a batch made them go early.
    submits: u32,
}

thread_local! {
    static HELD: std::cell::RefCell<Held> = const {
        std::cell::RefCell::new(Held {
            queue: None,
            buffers: Vec::new(),
            held: 0,
            generation: 0,
            submits: 0,
        })
    };
}

/// Holds the command buffers this thread submits through [`submit`] back,
/// for [`release`] to submit together: several frames (a window's views)
/// recorded one after another, in one submission instead of one each.
///
/// Nothing changes on the GPU: the buffers run in the order they were
/// made, and every write lands where it would have. A frame's buffer
/// writes are made at the next submission, ahead of every buffer in it, so
/// while buffers are held each write that can is gathered into the
/// preparing frame's [`WriteBatch`] (whose copies its own first buffer
/// records); one that cannot (unaligned, a compressed texture's, made
/// outside a batch) submits what is held first.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub fn hold(queue: &wgpu::Queue) {
    HELD.with(|held| {
        let mut held = held.borrow_mut();
        held.queue = Some(queue.clone());
        held.generation += 1;
        held.held = 0;
        held.submits = 0;
    });
}

/// The hold this thread is in, if it holds command buffers.
fn held_generation() -> Option<u64> {
    HELD.with(|h| {
        let h = h.try_borrow().ok()?;
        h.queue.as_ref().map(|_| h.generation)
    })
}

/// Submits `buffers`, or holds them after the ones held (see [`hold`]).
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub fn submit(queue: &wgpu::Queue, buffers: impl IntoIterator<Item = wgpu::CommandBuffer>) {
    let buffers = HELD.with(|h| {
        let mut h = h.borrow_mut();
        if h.queue.is_none() {
            return Some(buffers);
        }
        let before = h.buffers.len();
        h.buffers.extend(buffers);
        h.held += h.buffers.len() - before;
        None
    });
    if let Some(buffers) = buffers {
        queue.submit(buffers);
    }
}

/// Submits a copy that `record` records into a new encoder (`label`),
/// after every buffer write this thread made so far: a buffer about to be
/// replaced by a bigger one, copied over. Writes a batch gathered (see
/// [`WriteBatch`]) are recorded first in it (otherwise they would land
/// after it, in the frame's first buffer); writes made on their own land
/// first anyway, at its submission.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub fn submit_copy(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: Option<&str>,
    record: impl FnOnce(&mut wgpu::CommandEncoder),
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label });
    BATCH.with(|b| {
        if let Ok(mut b) = b.try_borrow_mut()
            && let Some(batch) = b.as_mut()
        {
            batch.upload(device, queue);
            batch.record(&mut encoder);
        }
    });
    record(&mut encoder);
    submit(queue, [encoder.finish()]);
}

/// Submits what is held now, and keeps holding.
fn submit_held() {
    HELD.with(|h| {
        let Ok(mut h) = h.try_borrow_mut() else { return };
        let h = &mut *h;
        if let Some(queue) = h.queue.as_ref().filter(|_| !h.buffers.is_empty()) {
            h.submits += 1;
            queue.submit(h.buffers.drain(..));
        }
    });
}

/// Ends the hold: submits what is held, in one submission. Gives the
/// command buffers and submissions made since [`hold`].
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub fn release() -> (usize, u32) {
    submit_held();
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        h.queue = None;
        (h.held, h.submits)
    })
}

#[cfg_attr(not(feature = "3d"), allow(dead_code))]
impl Uploading<'_, wgpu::Device> {
    /// `DeviceExt::create_buffer_init`, counted: a buffer created, and its
    /// contents uploaded. While a step's uploads are timed (see
    /// `upload_timer`), a mesh buffer is made empty and its contents copied
    /// in between two timestamps instead, so the GPU's copy is timed.
    pub fn create_buffer_init(&self, desc: &wgpu::util::BufferInitDescriptor<'_>) -> wgpu::Buffer {
        if self.kind == Upload::Meshes
            && super::upload_timer::active()
            && let Some(buffer) = self.timed_buffer(desc)
        {
            return buffer;
        }
        let unmapped = if cfg!(target_arch = "wasm32") {
            FILL_QUEUE.with(|q| {
                q.borrow()
                    .as_ref()
                    .and_then(|queue| init_unmapped(self.to, queue, desc))
            })
        } else {
            None
        };
        let buffer = unmapped.unwrap_or_else(|| init_mapped(self.to, desc));
        created(buffer.size());
        add(self.kind, desc.contents.len() as u64);
        buffer
    }

    /// [`create_buffer_init`](Self::create_buffer_init) with its contents
    /// copied in by the active upload timer; `None` (nothing made) when it
    /// can't time them.
    fn timed_buffer(&self, desc: &wgpu::util::BufferInitDescriptor<'_>) -> Option<wgpu::Buffer> {
        // Sized as `create_buffer_init` sizes it: whole 4-byte words.
        let size = (desc.contents.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        if size == 0 || !super::upload_timer::can_time() {
            return None;
        }
        let buffer = self.to.create_buffer(&wgpu::BufferDescriptor {
            label: desc.label,
            size,
            usage: desc.usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut padded;
        let contents = if desc.contents.len() as u64 == size {
            desc.contents
        } else {
            padded = desc.contents.to_vec();
            padded.resize(size as usize, 0);
            &padded
        };
        submit_held();
        if !super::upload_timer::write_buffer(&buffer, 0, contents) {
            return None;
        }
        created(size);
        add(self.kind, desc.contents.len() as u64);
        Some(buffer)
    }
}

thread_local! {
    /// The queue that fills new buffers on the web (see [`init_unmapped`]),
    /// once WebGPU is open.
    static FILL_QUEUE: std::cell::RefCell<Option<wgpu::Queue>> = const { std::cell::RefCell::new(None) };
}

/// Makes [`Uploading::create_buffer_init`] fill new buffers through `queue`
/// on the web (see [`init_unmapped`]).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn fill_new_buffers_with(queue: &wgpu::Queue) {
    FILL_QUEUE.with(|q| *q.borrow_mut() = Some(queue.clone()));
}

/// `DeviceExt::create_buffer_init` without mapping the buffer: it is made
/// empty, and its contents written in with `queue`. They land before
/// anything submitted after this reads them. `None` (nothing made) for a
/// buffer that can be mapped for writing, which can't take `COPY_DST`.
///
/// Safari on iOS sometimes gives an empty range for a buffer made mapped
/// (`getMappedRange` returns 0 bytes, with the device fine), and the game
/// stops on its first upload. So the web makes no buffer mapped; native
/// keeps the mapped path, which saves a copy.
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
pub(crate) fn init_unmapped(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    desc: &wgpu::util::BufferInitDescriptor<'_>,
) -> Option<wgpu::Buffer> {
    if desc.usage.contains(wgpu::BufferUsages::MAP_WRITE) {
        return None;
    }
    // Sized as `create_buffer_init` sizes it: whole 4-byte words.
    let size = (desc.contents.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: desc.label,
        size,
        usage: desc.usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if size == 0 {
        return Some(buffer);
    }
    if desc.contents.len() as u64 == size {
        queue.write_buffer(&buffer, 0, desc.contents);
    } else {
        let mut padded = desc.contents.to_vec();
        padded.resize(size as usize, 0);
        queue.write_buffer(&buffer, 0, &padded);
    }
    Some(buffer)
}

/// `DeviceExt::create_buffer_init`, which panics when the buffer couldn't be
/// made: on a lost device, or one out of memory, the buffer is as dead as
/// everything else, and the game hears of that (see `gpu_loss`).
fn init_mapped(device: &wgpu::Device, desc: &wgpu::util::BufferInitDescriptor<'_>) -> wgpu::Buffer {
    let len = desc.contents.len();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: desc.label,
        size: (len as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT),
        usage: desc.usage,
        mapped_at_creation: len > 0,
    });
    if len > 0
        && let Ok(mut mapped) = buffer.get_mapped_range_mut(..)
    {
        mapped.slice(..len).copy_from_slice(desc.contents);
        drop(mapped);
        buffer.unmap();
    }
    buffer
}

/// `Device::create_buffer`, counted.
#[doc(hidden)]
pub trait NewBuffer {
    fn new_buffer(&self, desc: &wgpu::BufferDescriptor<'_>) -> wgpu::Buffer;
}
impl NewBuffer for wgpu::Device {
    fn new_buffer(&self, desc: &wgpu::BufferDescriptor<'_>) -> wgpu::Buffer {
        created(desc.size);
        self.create_buffer(desc)
    }
}

/// The most writes a frame makes into one buffer whose changes can be
/// scattered (see [`Mirror::sync_capped`]).
///
/// `wgpu` makes and maps a staging buffer for every `write_buffer`. On an
/// Apple M4 Max (Metal) a write costs the CPU about 2 µs, as much as
/// copying about 30 KB more (`upload_bench`: 64 writes of 64 bytes take
/// 150 µs, one write of 256 KB 37 µs), so closing gaps narrower than that
/// saves time. In the benchmark's scattered scene (every 17th of 1,024
/// models and every other of 200 emitters changing) preparing a frame
/// took 0.56 ms uncapped (241 writes), 0.37 ms with 64 writes a list,
/// 0.27 ms with 32 and 0.17 ms with 16 (37 writes), for 98, 208, 264 and
/// 292 KB uploaded. A few changes still upload only themselves.
#[doc(hidden)]
pub const MAX_WRITES: usize = 16;

/// [`MAX_WRITES`] while a [`WriteBatch`] gathers the writes (see
/// [`gathering`]): a write is then a copy command from the batch's one
/// staging buffer, not a staging buffer of its own, and closing gaps only
/// adds bytes. In a large world seen from a moving camera (about 75,000
/// instance records, a thousand of them changing a frame, scattered as
/// models enter and leave the views) 16 writes a list uploaded about 2.4 MB
/// a frame for 75 KB of changes.
#[cfg(feature = "3d")]
#[doc(hidden)]
pub const MAX_BATCHED_WRITES: usize = 128;

/// Whether a [`WriteBatch`] gathers this thread's writes (see
/// [`begin_batch`]).
pub(crate) fn gathering() -> bool {
    BATCH.with(|b| b.try_borrow().is_ok_and(|b| b.is_some()))
}

/// Pages [`Mirror::sync_capped`] compares in one go before it looks at
/// them one by one: a block that is unchanged as a whole is passed over.
const SKIP_PAGES: usize = 64;

/// The usage a buffer written through a [`Mirror`] adds: in tests, it can
/// be read back to check that it holds what the mirror says
/// (`Renderer3D::check_mirrors`); otherwise none.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub const MIRRORED: wgpu::BufferUsages = if cfg!(any(test, feature = "test-support")) {
    wgpu::BufferUsages::COPY_SRC
} else {
    wgpu::BufferUsages::empty()
};

/// What a GPU buffer (or texture) holds, kept on the CPU, so a frame
/// writes only the parts that changed since the last.
///
/// Forget it whenever the GPU side is replaced (a buffer outgrown and made
/// anew), or the next writes would be skipped against the old contents.
#[derive(Default)]
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub struct Mirror {
    bytes: Vec<u8>,
    /// Scratch for `sync_capped`: the runs of changed pages, and the gaps
    /// between them.
    runs: Vec<(usize, usize)>,
    gaps: Vec<(usize, usize)>,
}

#[cfg_attr(not(feature = "3d"), allow(dead_code))]
impl Mirror {
    /// Brings `buffer`'s bytes `at..at + data.len()` (whose contents this
    /// mirrors) up to `data`, counted as `kind`: a uniform, compared a vec4
    /// at a time, so a frame uploads only the values that changed (with
    /// up to eight unchanged vec4s between two changed ones along, or up to
    /// [`BATCHED_BRIDGE_BYTES`] while a [`WriteBatch`] gathers the writes).
    pub fn upload(&mut self, queue: &wgpu::Queue, kind: Upload, buffer: &wgpu::Buffer, at: u64, data: &[u8]) {
        let uploads = queue.uploading(kind);
        // While writes are batched, a write costs a copy command: a few
        // kilobytes of a uniform along cost less than another one.
        let bridge = 8.max(batched_bridge(16));
        self.sync_bridged(0, data, 16, bridge, |offset, bytes| {
            uploads.write_buffer(buffer, at + offset as u64, bytes);
        });
    }

    /// The GPU side's contents are unknown (a new buffer): write everything next.
    pub fn forget(&mut self) {
        self.bytes.clear();
    }

    /// Brings bytes `offset..offset + new.len()` up to `new`: calls
    /// `write(at, bytes)` for each run of changed `page`-sized pages (one
    /// call per run of neighbouring ones). Writes past what is known are
    /// always made. `offset` and `page` keep `wgpu`'s 4-byte copy alignment
    /// when they and `new.len()` are multiples of 4.
    pub fn sync(&mut self, offset: usize, new: &[u8], page: usize, write: impl FnMut(usize, &[u8])) {
        self.sync_bridged(offset, new, page, 0, write);
    }

    /// Like [`sync`](Self::sync), but changed pages with up to `bridge`
    /// unchanged ones between them go in one write (the unchanged along
    /// with them): small pages then cost no more writes than large ones,
    /// while a lone change still uploads one page.
    pub fn sync_bridged(
        &mut self,
        offset: usize,
        new: &[u8],
        page: usize,
        bridge: usize,
        mut write: impl FnMut(usize, &[u8]),
    ) {
        let page = page.max(1);
        if offset > self.bytes.len() {
            // A gap of unknown bytes: only what's contiguous is mirrored.
            write(offset, new);
            return;
        }
        let end = offset + new.len();
        let known = self.bytes.len().min(end) - offset;
        // The run of pages to write: where it starts, and where its last
        // changed page ends.
        let mut run: Option<(usize, usize)> = None;
        let mut at = 0;
        while at < new.len() {
            let to = (at + page).min(new.len());
            let same = to <= known && self.bytes[offset + at..offset + to] == new[at..to];
            if !same {
                run = match run {
                    Some((start, last)) if at - last <= bridge * page => Some((start, to)),
                    Some((start, last)) => {
                        write(offset + start, &new[start..last]);
                        Some((at, to))
                    }
                    None => Some((at, to)),
                };
            }
            at = to;
        }
        if let Some((start, last)) = run {
            write(offset + start, &new[start..last]);
        }
        self.remember(offset, new);
    }

    /// Like [`sync_bridged`](Self::sync_bridged), but in at most
    /// `max_writes` writes: when more runs of pages changed, the runs with
    /// the narrowest gaps of unchanged bytes between them go in one write
    /// (the gap along), so what is uploaded beyond the changes is as
    /// little as that many writes allow. A few changes cost little, and
    /// changes scattered all over cost no more writes than `max_writes`,
    /// nor more bytes than writing all.
    ///
    /// Every write costs a staging buffer (see [`MAX_WRITES`]), so buffers
    /// whose changes can be scattered (one record per model, particle,
    /// joint) are written through this.
    pub fn sync_capped(
        &mut self,
        offset: usize,
        new: &[u8],
        (page, bridge): (usize, usize),
        max_writes: usize,
        mut write: impl FnMut(usize, &[u8]),
    ) {
        let page = page.max(1);
        if offset > self.bytes.len() {
            write(offset, new);
            return;
        }
        let end = offset + new.len();
        let known = self.bytes.len().min(end) - offset;
        let mut runs = std::mem::take(&mut self.runs);
        runs.clear();
        // Most of a large buffer is usually unchanged: whole blocks of
        // pages are compared first, and only a block that differs page by
        // page.
        let block = page * SKIP_PAGES;
        let mut at = 0;
        while at < new.len() {
            let block_end = (at + block).min(new.len());
            if block_end <= known && self.bytes[offset + at..offset + block_end] == new[at..block_end] {
                at = block_end;
                continue;
            }
            while at < block_end {
                let to = (at + page).min(new.len());
                let same = to <= known && self.bytes[offset + at..offset + to] == new[at..to];
                if !same {
                    match runs.last_mut() {
                        Some(run) if at - run.1 <= bridge * page => run.1 = to,
                        _ => runs.push((at, to)),
                    }
                }
                at = to;
            }
        }
        let splits = max_writes.max(1) - 1;
        if runs.len() > splits + 1 {
            // Keep the widest gaps (by the run before them), close the rest.
            let mut gaps = std::mem::take(&mut self.gaps);
            gaps.clear();
            gaps.extend(runs.windows(2).enumerate().map(|(i, w)| (w[1].0 - w[0].1, i)));
            if splits > 0 {
                gaps.select_nth_unstable_by(splits - 1, |a, b| b.cmp(a));
            }
            let kept = &mut gaps[..splits];
            kept.sort_unstable_by_key(|g| g.1);
            let mut start = runs[0].0;
            for &(_, i) in kept.iter() {
                write(offset + start, &new[start..runs[i].1]);
                start = runs[i + 1].0;
            }
            let last = runs[runs.len() - 1].1;
            write(offset + start, &new[start..last]);
            self.gaps = gaps;
        } else {
            for &(start, last) in &runs {
                write(offset + start, &new[start..last]);
            }
        }
        // The mirror holds the unchanged pages already: only the runs that
        // differ (and what lies past what it knew) are copied into it.
        if end > self.bytes.len() {
            self.bytes.resize(end, 0);
        }
        for &(start, last) in &runs {
            self.bytes[offset + start..offset + last].copy_from_slice(&new[start..last]);
        }
        self.runs = runs;
    }

    fn remember(&mut self, offset: usize, new: &[u8]) {
        let end = offset + new.len();
        if end > self.bytes.len() {
            self.bytes.resize(end, 0);
        }
        self.bytes[offset..end].copy_from_slice(new);
    }
}

/// A GPU buffer together with its [`Mirror`]: writes upload only the pages
/// that changed, and the buffer grows (see [`outgrown`]) with its mirror
/// forgotten in the same step, so no write is ever skipped against
/// contents a replaced buffer held.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub struct Synced {
    buffer: wgpu::Buffer,
    mirror: Mirror,
    /// How many bytes it holds.
    capacity: usize,
    label: &'static str,
    usage: wgpu::BufferUsages,
    kind: Upload,
    page: usize,
    bridge: usize,
    max_writes: usize,
    /// The most bytes the device lets it hold (see [`most_bytes`]).
    most: usize,
    /// More was asked for than `most`: reported, not yet fitting again.
    full: bool,
}

#[cfg_attr(not(feature = "3d"), allow(dead_code))]
impl Synced {
    /// A buffer of `bytes` (at least 4) whose writes count as `kind`, compared in
    /// `page`-byte pages (a multiple of 4), joined across up to `bridge`
    /// unchanged pages, and at most `max_writes` a frame (see
    /// [`Mirror::sync_capped`]).
    pub fn new(
        device: &wgpu::Device,
        label: &'static str,
        usage: wgpu::BufferUsages,
        bytes: usize,
        kind: Upload,
        (page, bridge, max_writes): (usize, usize, usize),
    ) -> Self {
        let most = most_bytes(device, usage);
        let capacity = bytes.max(4).next_multiple_of(4).min(most);
        Self {
            buffer: Self::make(device, label, usage, capacity),
            mirror: Mirror::default(),
            capacity,
            label,
            usage,
            kind,
            page,
            bridge,
            max_writes,
            most,
            full: false,
        }
    }

    fn make(device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages, bytes: usize) -> wgpu::Buffer {
        device.new_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST | MIRRORED,
            mapped_at_creation: false,
        })
    }

    /// The buffer, as it is until the next [`reserve`](Self::reserve) that
    /// returns true.
    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    /// Makes room for `bytes`, or as many as the device allows (see
    /// [`fits`](Self::fits); more is reported once). True when that took a
    /// new buffer: whatever refers to the old one (bind groups) must be made
    /// again.
    pub fn reserve(&mut self, device: &wgpu::Device, bytes: usize) -> bool {
        let grew = outgrown(&mut self.capacity, bytes, self.most);
        if grew {
            self.buffer = Self::make(device, self.label, self.usage, self.capacity);
            self.mirror.forget();
        }
        let full = bytes > self.capacity;
        if full && !self.full {
            too_big(self.label, bytes, self.most, "drawing only what fits");
        }
        self.full = full;
        grew
    }

    /// How many bytes it holds: writes past them are dropped.
    pub fn fits(&self) -> usize {
        self.capacity
    }

    /// Brings bytes `offset..offset + data.len()` up to `data`, uploading
    /// only the pages that changed, in at most its `max_writes` writes. What
    /// doesn't fit (see [`reserve`](Self::reserve)) is dropped; `offset` and
    /// `data.len()` are multiples of 4.
    pub fn write(&mut self, queue: &wgpu::Queue, offset: usize, data: &[u8]) {
        let data = &data[..data.len().min(self.capacity.saturating_sub(offset))];
        let (buffer, uploads) = (&self.buffer, queue.uploading(self.kind));
        let paging = (self.page, self.bridge);
        self.mirror
            .sync_capped(offset, data, paging, self.max_writes, |at, bytes| {
                uploads.write_buffer(buffer, at as u64, bytes);
            });
    }
}

#[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
impl Mirror {
    /// What the buffer holds, as far as this mirror knows.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Panics unless `buffer` holds, from `at`, what this mirror says it
    /// does: no write was skipped against contents it doesn't have.
    pub fn check(&self, device: &wgpu::Device, queue: &wgpu::Queue, buffer: &wgpu::Buffer, at: u64, what: &str) {
        if self.bytes.is_empty() {
            return;
        }
        let held = read_back(device, queue, buffer, at, self.bytes.len() as u64);
        let differ = held.iter().zip(&self.bytes).filter(|(a, b)| a != b).count();
        assert_eq!(
            differ,
            0,
            "{what}: {differ} of {} bytes differ from what was written",
            held.len()
        );
    }
}

#[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
impl Synced {
    /// See [`Mirror::check`].
    pub fn check(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.mirror.check(device, queue, &self.buffer, 0, self.label);
    }
}

/// Reads `len` bytes of `buffer` from `at` back from the GPU.
#[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
#[doc(hidden)]
pub fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, buffer: &wgpu::Buffer, at: u64, len: u64) -> Vec<u8> {
    let size = len.next_multiple_of(4);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("read back"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, at, &readback, 0, size);
    queue.submit([encoder.finish()]);
    readback.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = readback.get_mapped_range(..).unwrap().to_vec();
    bytes[..len as usize].to_vec()
}

/// The counts since the last call on this thread, which are then reset.
#[doc(hidden)]
pub fn take() -> GpuUploads {
    COUNTS.with(|c| c.replace(GpuUploads::ZERO))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::util::DeviceExt as _;

    /// The web's way of filling a new buffer (no mapping) gives the GPU the
    /// same bytes as `create_buffer_init`, padded to whole words.
    #[test]
    #[cfg(feature = "3d")]
    fn buffers_filled_through_the_queue_hold_their_contents() {
        let Some(crate::render::render_test_support::TestGpu { device, queue, .. }) =
            crate::render::render_test_support::gpu()
        else {
            return;
        };
        let read = |buffer: &wgpu::Buffer| {
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: buffer.size(),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(buffer, 0, &readback, 0, buffer.size());
            queue.submit([encoder.finish()]);
            readback.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            readback.get_mapped_range(..).unwrap().to_vec()
        };
        let desc = |contents: &'static [u8], usage| wgpu::util::BufferInitDescriptor {
            label: Some("filled"),
            contents,
            usage,
        };
        // Six bytes: padded to eight, as `create_buffer_init` pads them.
        let filled = init_unmapped(
            &device,
            &queue,
            &desc(&[1, 2, 3, 4, 5, 6], wgpu::BufferUsages::COPY_SRC),
        )
        .expect("a buffer that isn't mapped for writing");
        let mapped = device.create_buffer_init(&desc(&[1, 2, 3, 4, 5, 6], wgpu::BufferUsages::COPY_SRC));
        assert_eq!(filled.size(), mapped.size());
        assert_eq!(read(&filled), [1, 2, 3, 4, 5, 6, 0, 0]);
        assert_eq!(read(&filled), read(&mapped));
        assert!(filled.usage().contains(wgpu::BufferUsages::COPY_DST));
        // Empty contents make an empty buffer, as there.
        let empty = init_unmapped(&device, &queue, &desc(&[], wgpu::BufferUsages::UNIFORM)).unwrap();
        assert_eq!(empty.size(), 0);
        // A buffer mapped for writing can't take COPY_DST: left to the
        // mapped path.
        let usage = wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC;
        assert!(init_unmapped(&device, &queue, &desc(&[1, 2, 3, 4], usage)).is_none());
    }

    #[test]
    fn counts_add_up_by_kind_and_reset_when_taken() {
        take();
        add(Upload::Instances, 64);
        add(Upload::Instances, 16);
        add(Upload::Lights, 8);
        created(256);
        let c = take();
        assert_eq!((c.instances, c.lights, c.bytes()), (80, 8, 88));
        assert_eq!((c.buffers_created, c.buffer_bytes_created), (1, 256));
        assert_eq!(take(), GpuUploads::default());
    }

    fn writes(mirror: &mut Mirror, offset: usize, new: &[u8]) -> Vec<(usize, Vec<u8>)> {
        let mut out = Vec::new();
        mirror.sync(offset, new, 4, |at, b| out.push((at, b.to_vec())));
        out
    }

    #[test]
    fn mirrors_write_only_changed_pages() {
        let mut m = Mirror::default();
        let first: Vec<u8> = (0..16).collect();
        assert_eq!(writes(&mut m, 0, &first), [(0, first.clone())], "unknown: all of it");
        assert!(writes(&mut m, 0, &first).is_empty(), "unchanged: nothing");
        let mut second = first.clone();
        second[5] = 99;
        second[6] = 98;
        second[13] = 97;
        assert_eq!(
            writes(&mut m, 0, &second),
            [(4, second[4..8].to_vec()), (12, second[12..16].to_vec())]
        );
        // Neighbouring changed pages are one write; a longer tail is new.
        let mut third = second.clone();
        third[0] = 1;
        third.extend_from_slice(&[7, 7, 7, 7]);
        assert_eq!(writes(&mut m, 0, &third), [(0, third[0..4].to_vec()), (16, vec![7; 4])]);
        assert_eq!(writes(&mut m, 8, &[9; 6]), [(8, vec![9; 6])]);
        let all = m.bytes.clone();
        assert!(writes(&mut m, 0, &all).is_empty());
    }

    #[test]
    fn bridged_writes_take_the_few_unchanged_pages_between_changes_along() {
        let mut m = Mirror::default();
        let first = vec![0u8; 40];
        m.sync(0, &first, 4, |_, _| {});
        // Pages 1, 3, 7 and 9 change: one unchanged page lies between the
        // first two and the last two, three between the pairs.
        let mut second = first.clone();
        for page in [1, 3, 7, 9] {
            second[page * 4] = 1;
        }
        let mut out = Vec::new();
        m.sync_bridged(0, &second, 4, 1, |at, b| out.push((at, b.len())));
        assert_eq!(out, [(4, 12), (28, 12)], "runs end with their last changed page");
        let mut third = second.clone();
        third[0] = 2;
        third[39] = 2;
        out.clear();
        m.sync_bridged(0, &third, 4, 8, |at, b| out.push((at, b.len())));
        assert_eq!(out, [(0, 40)], "a wide bridge joins them all");
        out.clear();
        m.sync_bridged(0, &third, 4, 8, |at, b| out.push((at, b.len())));
        assert!(out.is_empty(), "and what was bridged is known");
    }

    #[test]
    fn buffers_grow_by_powers_of_two_up_to_the_device_limit() {
        take();
        let mut capacity = 16;
        assert!(!outgrown(&mut capacity, 16, 1000), "it fits");
        assert!(outgrown(&mut capacity, 17, 1000));
        assert_eq!(capacity, 32);
        assert!(outgrown(&mut capacity, 600, 1000), "not rounded past the limit");
        assert_eq!(capacity, 1000);
        assert!(!outgrown(&mut capacity, 5000, 1000), "nothing bigger to make");
        assert_eq!(capacity, 1000);
        assert_eq!(take().reallocations, 2);
    }

    #[test]
    fn a_browsers_index_buffers_are_written_on_their_own_not_copied() {
        use wgpu::BufferUsages as U;
        // WebGL2 refuses a copy into an index buffer from the staging
        // buffer: the 3D scene's meshes then draw nothing.
        assert!(!copies_into(U::INDEX | U::COPY_DST, true));
        assert!(!copies_into(U::INDEX | U::VERTEX | U::COPY_DST, true));
        assert!(copies_into(U::VERTEX | U::COPY_DST, true));
        assert!(copies_into(U::UNIFORM | U::COPY_DST, true));
        // On the desktop every backend copies into them.
        assert!(copies_into(U::INDEX | U::COPY_DST, false));
    }

    #[test]
    fn capped_writes_close_the_narrowest_gaps_first() {
        let mut m = Mirror::default();
        let first = vec![0u8; 64];
        m.sync(0, &first, 4, |_, _| {});
        // Pages 0, 2, 3, 10 and 15 change: gaps of 1, 6 and 4 pages.
        let mut second = first.clone();
        for page in [0, 2, 3, 10, 15] {
            second[page * 4] = 1;
        }
        let mut out = Vec::new();
        m.clone_from_bytes(&first);
        m.sync_capped(0, &second, (4, 0), 8, |at, b| out.push((at, b.len())));
        assert_eq!(out, [(0, 4), (8, 8), (40, 4), (60, 4)], "under the cap: each run alone");
        m.clone_from_bytes(&first);
        out.clear();
        m.sync_capped(0, &second, (4, 1), 8, |at, b| out.push((at, b.len())));
        assert_eq!(out, [(0, 16), (40, 4), (60, 4)], "bridged across one page");
        for (cap, expected) in [
            (3, vec![(0, 16), (40, 4), (60, 4)]),
            (2, vec![(0, 16), (40, 24)]),
            (1, vec![(0, 64)]),
        ] {
            m.clone_from_bytes(&first);
            out.clear();
            m.sync_capped(0, &second, (4, 0), cap, |at, b| out.push((at, b.len())));
            assert_eq!(out, expected, "{cap} writes");
        }
        out.clear();
        m.sync_capped(0, &second, (4, 0), 1, |at, b| out.push((at, b.len())));
        assert!(out.is_empty(), "what was written is known");
        // Past what is known, everything.
        out.clear();
        m.sync_capped(80, &[1; 8], (4, 0), 4, |at, b| out.push((at, b.len())));
        assert_eq!(out, [(80, 8)]);
    }

    #[test]
    fn capped_writes_over_many_blocks_write_only_the_changes_and_remember_them() {
        // Several blocks of pages: whole unchanged blocks are passed over,
        // and the mirror ends up holding exactly what was synced.
        let page = 8;
        let len = page * SKIP_PAGES * 5 + 3 * page;
        let first: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let mut m = Mirror::default();
        m.sync_capped(0, &first, (page, 0), 16, |_, _| {});
        let mut second = first.clone();
        // One page in the second block, the last page of the fourth, and
        // the short tail past the last whole block.
        let changed = [SKIP_PAGES + 7, SKIP_PAGES * 4 - 1, SKIP_PAGES * 5 + 2];
        for &p in &changed {
            second[p * page + 1] ^= 0xFF;
        }
        let mut out = Vec::new();
        m.sync_capped(0, &second, (page, 0), 16, |at, b| out.push((at, b.to_vec())));
        let expected: Vec<(usize, Vec<u8>)> = (changed.iter())
            .map(|&p| (p * page, second[p * page..(p + 1) * page].to_vec()))
            .collect();
        assert_eq!(out, expected, "each changed page, nothing else");
        assert_eq!(m.bytes, second, "the mirror holds what was synced");
        out.clear();
        m.sync_capped(0, &second, (page, 0), 16, |at, b| out.push((at, b.to_vec())));
        assert!(out.is_empty(), "and nothing is written again");
        // Longer than the mirror knew: the new part is written and kept.
        let mut third = second.clone();
        third.extend_from_slice(&[7; 24]);
        let mut lens = Vec::new();
        m.sync_capped(0, &third, (page, 0), 16, |at, b| lens.push((at, b.len())));
        assert_eq!(lens, [(len, 24)]);
        assert_eq!(m.bytes, third);
    }

    impl Mirror {
        fn clone_from_bytes(&mut self, bytes: &[u8]) {
            self.bytes.clear();
            self.bytes.extend_from_slice(bytes);
        }
    }

    #[test]
    fn forgotten_and_far_mirrors_write_everything() {
        let mut m = Mirror::default();
        writes(&mut m, 0, &[1; 8]);
        m.forget();
        assert_eq!(writes(&mut m, 0, &[1; 8]), [(0, vec![1; 8])]);
        assert_eq!(writes(&mut m, 20, &[2; 4]), [(20, vec![2; 4])], "past a gap");
        assert_eq!(writes(&mut m, 20, &[2; 4]), [(20, vec![2; 4])], "still unknown");
    }
}
