//! What `src/three/readback.rs` in `crates/ponko_render` leaves to the engine.

use super::compute::GpuBuffer;
use super::target::RenderTarget;
use crate::error::{Error, ErrorKind};
use crate::gfx::Graphics;
use glam::{UVec2, Vec4};
#[allow(unused_imports)]
pub use ponko_render::three::readback::*;

/// # Reading back from the GPU
impl Graphics {
    /// Asks for elements `range` of `buffer` back on the CPU, as they are
    /// once this frame's compute passes have run. The values arrive
    /// through [`readback`](Self::readback) on a later frame, typically one
    /// to three frames from now: read the handle again each frame until
    /// they do.
    ///
    /// Read a few values, not a whole simulation each frame: a second
    /// compute pass can sum up the grid on the GPU (cells burning per
    /// region, a total) into a small buffer, and only that is read. The
    /// copy and the staging memory cost about what is read.
    ///
    /// GPU results are **not deterministic**: floating point differs
    /// between GPUs and drivers, and the frame an answer arrives on
    /// varies. Use them for presentation and single-player rules, never in
    /// a `sim_system`, a replay, rollback or lockstep networking (see
    /// STABILITY.md).
    ///
    /// Where nothing runs compute passes, the read fails (with
    /// [`ErrorKind::Unsupported`]) instead of returning the CPU's data: in
    /// headless runs and builds without a window, and on GPUs without
    /// storage buffers (WebGL2), where a GPU buffer has no GPU copy.
    ///
    /// # Panics
    ///
    /// For a buffer that is freed or from another game, or an empty range
    /// or one that doesn't fit in the buffer.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let counts = ctx.gfx.create_gpu_buffer(64, &[]);
    ///     let pending = ctx.gfx.read_gpu_buffer(counts, 0..4); // elements 0 to 3
    ///     # let _ = pending;
    /// });
    /// ```
    #[track_caller]
    pub fn read_gpu_buffer(&mut self, buffer: GpuBuffer, range: std::ops::Range<u32>) -> Readback {
        let len = self.gpu_buffer_len(buffer).expect(
            "ponko: GPU buffer was freed or belongs to another game; read a live buffer made with create_gpu_buffer",
        );
        assert!(
            range.start < range.end && range.end <= len,
            "ponko: read_gpu_buffer range must hold at least one element and fit in the buffer's {len}; got {range:?}"
        );
        let read = self.assets3d.readbacks.start(self.frame);
        if let Some(r) = self.renderer.as_mut()
            && !self.headless
        {
            r.read_gpu_buffer(read.id, buffer.slot(), range.start, range.end - range.start);
        }
        read
    }

    /// Asks for the texels of `target` in the rectangle at `at` (its top
    /// left corner, in pixels from the target's top left) of `size` back
    /// on the CPU, as they are once this frame's passes have written it.
    /// The values arrive through [`readback`](Self::readback) on a later
    /// frame, row by row from the top, `size.x` texels a row; each texel
    /// is the target's linear RGBA (half floats on the GPU, so about three
    /// significant digits).
    ///
    /// As with [`read_gpu_buffer`](Self::read_gpu_buffer): read small
    /// rectangles (a target a compute pass reduced to a few texels), the
    /// values are not deterministic, and in headless runs and builds
    /// without a window the read fails with [`ErrorKind::Unsupported`].
    /// WebGL2 reads render targets too.
    ///
    /// # Panics
    ///
    /// For a render target that is freed or from another game, or an
    /// empty rectangle or one that doesn't fit in the target.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let heat = ctx.gfx.create_render_target(64, 64);
    ///     // The 2 x 2 texels at the top left.
    ///     let pending = ctx.gfx.read_render_target(heat, uvec2(0, 0), uvec2(2, 2));
    ///     # let _ = pending;
    /// });
    /// ```
    #[track_caller]
    pub fn read_render_target(&mut self, target: RenderTarget, at: UVec2, size: UVec2) -> Readback {
        assert!(
            self.textures_live.contains(target.texture.id) && self.is_render_target(target.texture),
            "ponko: render target was freed or belongs to another game; read a live one made with create_render_target"
        );
        let (width, height) = (target.width(), target.height());
        assert!(
            size.x > 0
                && size.y > 0
                && at.x.checked_add(size.x).is_some_and(|x| x <= width)
                && at.y.checked_add(size.y).is_some_and(|y| y <= height),
            "ponko: read_render_target rectangle must be at least 1 x 1 and fit in the {width} x {height} target; got {size} at {at}"
        );
        let read = self.assets3d.readbacks.start(self.frame);
        if let Some(r) = self.renderer.as_mut()
            && !self.headless
        {
            r.read_render_target(read.id, target.texture.id, [at.x, at.y], [size.x, size.y]);
        }
        read
    }

    /// The answer to `read`, once it has arrived: `None` while the GPU is
    /// still working on it (always on the frame it was asked for), then
    /// the values (`Some(Ok(..))`) or why there are none (`Some(Err(..))`,
    /// see [`read_gpu_buffer`](Self::read_gpu_buffer)). A buffer read gives
    /// one `Vec4` per element, a render target read one per texel.
    ///
    /// Once answered, the answer stays for the rest of that frame; from
    /// the next frame `read` is used up and gives
    /// [`ErrorKind::BadHandle`], as a handle from another game does. Read
    /// every read you ask for: an answer nobody reads is kept, because
    /// reading it is the only way to free it (there is no `free` for a
    /// [`Readback`]). The engine never drops a result silently; when more
    /// than 64 finished results are waiting to be read, it logs one
    /// warning per run (naming `readback`) and keeps them all.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// #[derive(Default)]
    /// struct Fire {
    ///     counts: Option<ponko::render::GpuBuffer>,
    ///     pending: Option<ponko::render::Readback>,
    ///     burning: f32,
    /// }
    ///
    /// fn read_fire(ctx: &mut Ctx) {
    ///     let mut fire = ctx.world.remove_resource::<Fire>().unwrap_or_default();
    ///     let counts = *fire.counts.get_or_insert_with(|| ctx.gfx.create_gpu_buffer(4, &[]));
    ///     // One read in flight at a time: ask again once the last one is answered.
    ///     let pending = *fire.pending.get_or_insert_with(|| ctx.gfx.read_gpu_buffer(counts, 0..1));
    ///     match ctx.gfx.readback(pending) {
    ///         None => {}
    ///         Some(Ok(values)) => {
    ///             fire.burning = values[0].x;
    ///             fire.pending = None;
    ///         }
    ///         Some(Err(e)) => {
    ///             // No GPU here (headless): keep the last value.
    ///             assert_eq!(e.kind(), ErrorKind::Unsupported);
    ///             fire.pending = None;
    ///         }
    ///     }
    ///     ctx.world.insert_resource(fire);
    /// }
    /// # Game::new("t", 1, 1).headless_frames(true).system(read_fire).run_headless(3);
    /// ```
    pub fn readback(&mut self, read: Readback) -> Option<Result<&[Vec4], Error>> {
        let frame = self.frame;
        let Some(slot) = self.assets3d.readbacks.slot_mut(read) else {
            return Some(Err(Error::new(
                ErrorKind::BadHandle,
                "this readback was used up (read on an earlier frame) or belongs to another game; ask again with read_gpu_buffer or read_render_target",
            )));
        };
        if slot.asked >= frame {
            return None;
        }
        let answer = match slot.state {
            State::Pending => return None,
            State::Done => Ok(&slot.values[..]),
            State::Failed(kind, why) => Err(Error::new(kind, why)),
        };
        slot.answered.get_or_insert(frame);
        Some(answer)
    }

    /// Start of a frame (after `frame` is set): takes the answers the
    /// renderer has, retires reads answered on an earlier frame, and with
    /// no GPU fails the reads still waiting.
    pub(crate) fn collect_readbacks(&mut self) {
        let gpu = !self.headless && self.renderer.is_some();
        let readbacks = &mut self.assets3d.readbacks;
        if gpu && let Some(r) = self.renderer.as_mut() {
            r.collect_readbacks(|id, values| readbacks.arrive(id, values));
        }
        readbacks.settle(self.frame, gpu);
    }

    /// End of a frame, after it was drawn: the renderer copies what this
    /// frame's reads asked for.
    pub(crate) fn submit_readbacks(&mut self) {
        if let Some(r) = self.renderer.as_mut()
            && !self.headless
        {
            r.submit_readbacks();
        }
    }
}
