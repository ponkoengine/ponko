//! A game drawn inside another program's window: the host opens the window
//! and the GPU device, the game draws each frame into a texture the host
//! shows wherever it likes. What a level editor's viewport or a preview
//! pane in a tool is made of (feature `embed`).
//!
//! **Maturity: experimental**, no guide chapter. Game: none. Tests: `tests/embed.rs`. Platforms:
//! only where that test runs. Graphics: whatever device the host opens. Missing: a program that
//! embeds a game and is packaged.
//!
//! 1. Open the host's device with [`device_descriptor`], so it has the
//!    features and limits the engine draws with, and wrap it in a [`Gpu`].
//! 2. Turn a [`Game`](crate::Game) into an [`Embedded`] one with
//!    [`Game::embed`](crate::Game::embed): its
//!    setup runs, and it can load assets right away.
//! 3. Change its world through [`Embedded::ctx`], draw it with
//!    [`Embedded::frame`], and show [`Embedded::texture`].
//!
//! The simulation stands still: a frame runs the frame, animation and
//! drawing systems, and only [`Embedded::step`] runs ticks. An embedded game
//! makes no sound unless it is [allowed to](Embedded::open_audio), and reads
//! no input by itself: hand on what it should get with
//! [`Input::feed`](crate::input::Input::feed), positions in points from the
//! picture's top left corner. A click on its UI, or on a UI panel in its 3D
//! world:
//!
//! ```no_run
//! use ponko::actions::InputEvent;
//! use ponko::prelude::*;
//!
//! fn click(game: &mut ponko::embed::Embedded, at: Vec2) {
//!     let input = &mut game.ctx().input;
//!     input.feed(InputEvent::MouseMove(at));
//!     input.feed(InputEvent::Mouse(MouseButton::Left, true));
//!     game.frame(1.0 / 60.0);
//!     game.ctx().input.feed(InputEvent::Mouse(MouseButton::Left, false));
//!     game.frame(1.0 / 60.0);
//! }
//! ```
//!
//! From the host's device to the first frame:
//!
//! ```no_run
//! use ponko::embed::{self, Gpu, wgpu};
//! use ponko::prelude::*;
//!
//! fn preview(adapter: wgpu::Adapter) -> Result<(), Box<dyn std::error::Error>> {
//!     let (device, queue) = pollster::block_on(adapter.request_device(&embed::device_descriptor(&adapter)))?;
//!     let gpu = Gpu::new(adapter, device, queue);
//!     let mut game = Game::new("Preview", 640, 360).embed(&gpu, 640, 360)?;
//!     let crab = game.ctx().gfx.load_texture("crab.png");
//!     game.ctx().world.spawn((ponko::d2::Transform::default(), ponko::d2::Sprite::new(crab)));
//!     game.frame(1.0 / 60.0);
//!     let _picture: Option<wgpu::TextureView> = game.view();
//!     Ok(())
//! }
//! ```

use std::sync::Arc;

use glam::Vec2;

use crate::ctx::Ctx;
use crate::game::Game;
use crate::render::Renderer;

/// The version of wgpu the engine draws with, for the types this module
/// takes and returns.
pub use wgpu;

/// What to open a GPU device with so the engine can draw on it: the
/// features it uses where `adapter` has them, and the limits it needs.
#[must_use]
pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    crate::render::device_descriptor(adapter, crate::render::GpuTier::forced())
}

/// The host's GPU device, as embedded games share it. Cheap to clone; make
/// one per device and give it to every
/// [`Game::embed`](crate::Game::embed).
#[derive(Clone)]
pub struct Gpu {
    pub(crate) adapter: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) loss: Arc<crate::render::gpu_loss::Loss>,
    #[cfg(windows)]
    pub(crate) dx12_shaders: Option<Arc<crate::render::dx12_shaders::Dx12Shaders>>,
}

impl std::fmt::Debug for Gpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gpu")
            .field("adapter", &self.adapter.get_info().name)
            .finish_non_exhaustive()
    }
}

impl Gpu {
    /// Wraps a device opened with [`device_descriptor`]. Sets the device's
    /// lost-device callback.
    #[must_use]
    pub fn new(adapter: wgpu::Adapter, device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let loss = Arc::new(crate::render::gpu_loss::Loss::default());
        loss.watch(&device);
        #[cfg(windows)]
        let dx12_shaders = crate::render::dx12_shaders::Dx12Shaders::open(&adapter, &device);
        Self {
            adapter,
            device,
            queue,
            loss,
            #[cfg(windows)]
            dx12_shaders,
        }
    }

    /// Whether the device was lost: nothing can be drawn on it any more.
    #[must_use]
    pub fn is_lost(&self) -> bool {
        self.loss.is_lost()
    }
}

/// A game drawing into a texture of its host's; made by [`Game::embed`](crate::Game::embed).
pub struct Embedded {
    pub(crate) game: Game,
    pub(crate) ctx: Box<Ctx>,
}

impl std::fmt::Debug for Embedded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Embedded").finish_non_exhaustive()
    }
}

impl Embedded {
    /// The game's context: its world, cameras and assets. Debug shapes drawn
    /// with it show in the next frame.
    pub fn ctx(&mut self) -> &mut Ctx {
        &mut self.ctx
    }

    /// Draws at `width` by `height` pixels from the next frame on, with
    /// `scale` pixels to a point (the host window's scale factor; positions
    /// on the screen, such as those of [`Camera2D::world_to_screen`](crate::camera::Camera2D::world_to_screen),
    /// are in points). A size of 0 keeps the last one.
    pub fn resize(&mut self, width: u32, height: u32, scale: f32) {
        if width == 0 || height == 0 {
            return;
        }
        self.ctx.set_scale_factor(scale);
        let scale = self.ctx.gfx.scale_factor;
        if let Some(renderer) = &mut self.ctx.gfx.renderer {
            renderer.resize_embedded(width, height, scale);
        }
        self.ctx.set_window_size(Vec2::new(width as f32, height as f32) / scale);
    }

    /// Lets the game be heard from now on: without this, what it plays runs
    /// its length in silence. The sound device opens with the first sound, which goes on
    /// while no frames are drawn; that it ended shows with the next frame.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(mut preview: ponko::embed::Embedded) -> Result<(), ponko::error::Error> {
    /// preview.open_audio();
    /// let audio = &mut preview.ctx().audio;
    /// let snap = audio.try_load_sound("snap.ogg")?;
    /// audio.play(snap);
    /// # Ok(())
    /// # }
    /// ```
    pub fn open_audio(&mut self) {
        self.ctx.audio.set_headless(false);
    }

    /// Draws one frame, `dt` seconds after the last one: the frame,
    /// animation and drawing systems run, the simulation doesn't tick.
    /// Pass 0 to draw the world as it is.
    pub fn frame(&mut self, dt: f32) {
        self.advance(dt, 0);
    }

    /// As [`frame`](Self::frame), running `ticks` ticks of the simulation
    /// first.
    pub fn step(&mut self, dt: f32, ticks: u32) {
        self.advance(dt, ticks);
    }

    fn advance(&mut self, dt: f32, ticks: u32) {
        self.game.embedded_frame(&mut self.ctx, dt, ticks);
    }

    /// The picture of the last frame, or `None` before the first one. It is
    /// `Rgba8UnormSrgb` and can be bound, sampled and copied from. A
    /// [`resize`](Self::resize) makes a new one, so ask again after each
    /// frame.
    #[must_use]
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        self.ctx.gfx.renderer.as_ref().and_then(Renderer::frame_texture)
    }

    /// A view of [`texture`](Self::texture) that gives its colors as they
    /// are stored (`Rgba8Unorm`), for hosts that blend in gamma space, as
    /// egui does. On a GPU without view formats (OpenGL) it is the plain
    /// sRGB view.
    #[must_use]
    pub fn view(&self) -> Option<wgpu::TextureView> {
        let renderer = self.ctx.gfx.renderer.as_ref()?;
        let texture = renderer.frame_texture()?;
        Some(texture.create_view(&wgpu::TextureViewDescriptor {
            format: renderer.sampled_view_format(),
            ..Default::default()
        }))
    }
}
