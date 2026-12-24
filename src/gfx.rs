//! [`Graphics`]: drawing and everything that lives on the GPU, as `ctx.gfx`.
//!
//! See [Drawing](https://ponko.dev/guide/drawing.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `drawing.md`. Game: Coin Dash and Ember Hop,
//! packaged and played by the list of checks (recorded on macOS). Tests: the 2D render tests
//! (`draw_order_render_test.rs`, `views2d_render_test.rs`, `atlas_render_test.rs`, ...). Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics: the
//! packaged games run in a window on Linux (software Vulkan under Xvfb), macOS and Windows (DirectX
//! 12, WARP when there is no GPU); Coin Dash also runs in headless Chromium and WebKit on WebGL2;
//! offscreen render tests, required on Windows (DirectX 12 on the WARP software adapter) and run on
//! Linux and macOS only where a GPU is found. Missing: a run on Linux and Windows recorded under
//! `check-results/` for this release (#500, #528); the level is tested until it lands (#474).
//!
//! **What lives here.** The frame's draw queues (sprites, text, shapes),
//! textures and fonts, screenshots, and with the `3d` feature the meshes,
//! materials, shaders, effects, compute shaders, GPU buffers, instance
//! batches, terrain, render targets, texture arrays and reflection probes.
//! The cameras, lights, sky and post-processing settings are plain fields of
//! [`Ctx`](crate::ctx::Ctx) (`ctx.scene3d.camera`, `ctx.scene3d.lighting`, `ctx.scene3d.post`): the
//! renderer reads them when the frame is drawn.
//!
//! **When to call it.** Load and create in setup (or any system: a file is
//! read once, then cached by name). Draw calls queue work for the current
//! frame, so call them every frame from a frame system or `.draw(...)`; a
//! draw queued in a simulation system is drawn once per step. Handles
//! (`Texture`, `Mesh`, `Material`, ...) are small `Copy` ids: keep them in
//! components and resources, and free them with
//! [`Ctx::free`](crate::ctx::Ctx::free).
//!
//! **What it needs.** A window for anything to appear. In a headless run
//! (tests, servers) loading and creating still give working handles with
//! the right sizes, draws are dropped, and nothing touches a GPU. It never
//! needs the world: the few calls that read or write entities
//! (`write_animated_morphs`, the reflection probe calls) take `&mut World`
//! explicitly, so `ctx.gfx` borrows apart from `ctx.world`.
//!
//! ```
//! use ponko::prelude::*;
//!
//! #[derive(Component)]
//! struct Crab(Texture);
//!
//! fn draw(ctx: &mut Ctx) {
//!     // `ctx.gfx` is its own field: draw while a query borrows the world.
//!     for (crab, at) in ctx.world.query::<(&Crab, &ponko::d2::Transform)>().iter() {
//!         ctx.gfx.draw(crab.0, at.position);
//!     }
//! }
//!
//! Game::new("gfx", 320, 240).sim_system(draw).run_headless_with(1, |ctx| {
//!     let pixel = ctx.gfx.create_texture(1, 1, &[255; 4]);
//!     ctx.world.spawn((Crab(pixel), ponko::d2::Transform::at(vec2(10.0, 20.0))));
//! });
//! ```

#![deny(missing_docs)]

use crate::error::OrPanic as _;
use glam::{Vec2, vec2};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use crate::asset_cache::{AssetCache, AssetKind};
use crate::assets;
use crate::camera::Rect;
use crate::color::Color;
use crate::ctx::region;
use crate::hot_reload::Asset;
use crate::render::Renderer;
use crate::render::batch::{DrawList, SpriteInstance, uv_region};
pub use crate::render::report::PresentSupport;
use crate::text::{Font, Text, TextParams, TextShaping};
use crate::texture::{DrawParams, Texture, TextureFilter};

/// A screenshot someone asked for: where to save it, and who to tell.
pub(crate) struct ScreenshotRequest {
    pub(crate) path: PathBuf,
    /// Scale down so neither side exceeds this (0: full size).
    pub(crate) max_size: u32,
    pub(crate) reply: Option<Sender<Result<Value, String>>>,
    /// The file the control endpoint claimed for it, written through this
    /// handle (and removed if the screenshot fails).
    pub(crate) claimed: Option<crate::control::ClaimedFile>,
}

/// Side of the circle texture behind [`Graphics::draw_circle`], in pixels.
const CIRCLE: u32 = 128;

/// Which queue a shape goes to: the world (under the camera) or the screen.
#[derive(Clone, Copy)]
enum Layer {
    World,
    Screen,
}

/// Drawing and GPU assets: `ctx.gfx`.
///
/// Every call is spelled here: [`draw`](Self::draw),
/// [`draw_text`](Self::draw_text) and [`load_texture`](Self::load_texture)
/// as `ctx.gfx.draw(..)` and so on.
///
/// - **What lives here:** the frame's draw queues (sprites, text, shapes),
///   textures, fonts and screenshots, and with the `3d` feature meshes,
///   materials, shaders, effects, compute shaders, GPU buffers, instance
///   batches, terrain, render targets, texture arrays and reflection
///   probes. Cameras, lights, sky and post-processing are plain fields of
///   [`Ctx`](crate::ctx::Ctx).
/// - **When to call it:** load and create in setup (or any system: a file
///   is read once, then cached by name). Draw calls queue work for the
///   current frame, so make them every frame from a frame system; a draw
///   queued in a simulation system is drawn once per step.
/// - **What it needs:** a window for anything to appear. Headless, loading
///   and creating still give working handles with the right sizes, draws
///   are dropped and nothing touches a GPU. The few calls that read or
///   write entities take `&mut World`, so `ctx.gfx` borrows apart from
///   `ctx.world`.
///
/// # Finding a call
///
/// The calls below stand in titled groups, everyday ones first:
///
/// | To | Start with |
/// |---|---|
/// | draw this frame | [`draw`](Self::draw), [`draw_text`](Self::draw_text), [`draw_rect`](Self::draw_rect) |
/// | load a file | [`load_texture`](Self::load_texture), [`load_font`](Self::load_font), and with `3d` `load_mesh`, `load_clip`, `load_shader` |
/// | make an asset in code | [`create_texture`](Self::create_texture), and with `3d` `create_mesh`, `create_material` |
/// | show many copies of one mesh | `create_instance_batch`, `create_crowd` (`3d`) |
/// | set up the screen | [`set_vsync`](Self::set_vsync), [`set_frame_limit`](Self::set_frame_limit), [`set_hdr_output`](Self::set_hdr_output) |
/// | see what it costs | [`video_memory`](Self::video_memory), [`sprite_count`](Self::sprite_count), and with `3d` `mesh_costs` |
///
/// Every `load_*` has a `try_load_*` twin that returns the error instead of
/// stopping the game.
///
/// ```
/// use ponko::prelude::*;
///
/// #[derive(Component)]
/// struct Crab(Texture);
///
/// fn draw(ctx: &mut Ctx) {
///     // `ctx.gfx` is its own field: draw while a query borrows the world.
///     for (crab, at) in ctx.world.query::<(&Crab, &ponko::d2::Transform)>().iter() {
///         ctx.gfx.draw(crab.0, at.position);
///     }
/// }
///
/// Game::new("gfx", 320, 240).sim_system(draw).run_headless_with(1, |ctx| {
///     let pixel = ctx.gfx.create_texture(1, 1, &[255; 4]);
///     ctx.world.spawn((Crab(pixel), ponko::d2::Transform::at(vec2(10.0, 20.0))));
/// });
/// ```
pub struct Graphics {
    /// Assets loaded under residency budgets (`resident_mesh`,
    /// `resident_texture`), by kind. Calls that can evict take the world,
    /// since eviction never takes what an entity shows.
    pub(crate) residency: crate::residency::Residency,
    /// The upload queue and streamed assets (`stream_texture`, `stream_mesh`).
    pub(crate) streaming: crate::streaming::Streaming,
    /// The simulation tick when the running system started (residency
    /// orders assets by the frame and tick they were last used in).
    pub(crate) sim_tick: u64,
    /// No window and no GPU: handles are made up, draws are dropped.
    pub(crate) headless: bool,
    /// The frame being built (for shader status reports).
    pub(crate) frame: u64,
    /// Texture ids handed out while headless (no GPU to allocate them).
    pub(crate) headless_textures: ponko_base::slots::SlotCounter,
    /// The textures the game made and hasn't freed.
    pub(crate) textures_live: ponko_base::slots::SlotLiveSet,
    /// How the game's textures are sampled from when they are made.
    pub(crate) default_filter: TextureFilter,
    /// The textures sampled with [`TextureFilter::Nearest`].
    nearest: std::collections::HashSet<u32>,
    /// The textures whose filter `import.json` says.
    pub(crate) filter_said: std::collections::HashSet<u32>,
    /// Those it says go on past their edges with their other side.
    repeating: std::collections::HashSet<u32>,
    /// Those kept smaller on the GPU than their image.
    pub(crate) limited: std::collections::HashSet<u32>,
    /// What the live assets cost (see `Ctx::asset_inventory`).
    pub(crate) asset_ledger: crate::inventory::Ledger,
    /// Shared with the other services that load files.
    pub(crate) asset_sources: assets::SharedSources,
    /// Hot reload's watch list, shared the same way.
    pub(crate) watcher: crate::hot_reload::SharedWatcher,
    /// The same two for the UIs, which can't hold them.
    pub(crate) ui_files: crate::ui::UiFilesHome,
    /// The buttons that text shows for actions, each with the label it was
    /// drawn with.
    pub(crate) glyph_pictures: Vec<(crate::input::Glyph, String, Texture)>,
    /// Textures loaded from files, by where they came from.
    pub(crate) loaded_textures: AssetCache<Texture>,
    /// The textures of level tilesets with a margin or spacing, by the
    /// image and how it's cut.
    pub(crate) packed_tilesets: std::collections::HashMap<(assets::Origin, crate::tilemap::TilePacking), Texture>,
    /// Aseprite atlases and timelines shared by the game and hot reload.
    pub(crate) aseprite: std::collections::HashMap<(String, bool), crate::aseprite::Aseprite>,
    pub(crate) imports: crate::import::Imports,
    /// Shared with the world, as `texture_names` is.
    pub(crate) clip_files: crate::import::ClipFiles,
    /// Kept for its memory: those of a frame, until they are sent.
    pub(crate) sprite_events: Vec<crate::sheet::SpriteEvent>,
    /// The textures that changed size since they were made.
    pub(crate) resized: crate::texture::Resized,
    /// Fonts loaded from files, by where they came from.
    pub(crate) loaded_fonts: AssetCache<Font>,
    /// Texture file names for scene saves, shared with the world's copy.
    pub(crate) texture_names: crate::reflect::TextureNames,
    /// The files of sprite materials, the same way.
    pub(crate) sprite_material_names: crate::reflect::SpriteMaterialNames,
    /// Mesh file names, the same way.
    #[cfg(feature = "3d")]
    pub(crate) mesh_names: crate::reflect::MeshNames,
    /// The materials of loaded mesh files, the same way.
    #[cfg(feature = "3d")]
    pub(crate) material_names: crate::reflect::MaterialNames,
    /// Those of fonts, so a text in a level can name its own.
    pub(crate) font_names: crate::reflect::FontNames,
    pub(crate) renderer: Option<Renderer>,
    /// Why the renderer's GPU is lost, once the game was told: the run ends
    /// after the frame that hears of it (`Ctx::notice_gpu_loss`).
    pub(crate) gpu_lost: Option<String>,
    /// What material files said.
    pub(crate) material_files: crate::material_load::MaterialFiles,
    pub(crate) stand_ins: crate::stand_in::StandIns,
    /// Sprite shaders and materials.
    pub(crate) sprites: crate::sprite_material::SpriteAssets,
    /// The texts in the 2D world as they were last laid out.
    pub(crate) texts2d: crate::text2d::Texts2D,
    /// Full-screen looks over the 2D world: bloom, a vignette, a color
    /// table, an old television, and the game's own effects. Off by default.
    pub post2d: crate::post2d::Post2D,
    pub(crate) effects2d: crate::post2d::EffectAssets,
    /// What masks this frame's draws.
    pub(crate) masks: crate::render::masks::MaskTable,
    /// Room for `follow_masks`.
    pub(crate) masked: Vec<ponko_ecs::Entity>,
    /// 2D lighting: the ambient light, normal maps and this frame's lights.
    pub(crate) lights2d: crate::light2d::Lighting2D,
    /// What the 2D cameras see, noted before the world's sprites, skeletons
    /// and particles are drawn (`Ctx::note_seen2d`).
    pub(crate) seen2d: crate::camera2d::Seen2D,
    pub(crate) backdrops: BackdropView,
    /// The values the game's shaders declare.
    pub(crate) declared: crate::shader_api::Declared,
    /// The latest compile of each of the game's shaders (`Graphics::shader_status`).
    pub(crate) shader_statuses: Vec<crate::render::ShaderStatus>,
    pub(crate) screenshots: Vec<ScreenshotRequest>,
    /// What `set_frame_generation` asked for.
    #[cfg(feature = "3d")]
    frame_generation: bool,
    pub(crate) draw_list: DrawList,
    pub(crate) ui_list: DrawList,
    /// This frame's 2D cameras when there are views (the main one first);
    /// empty while the main camera alone draws the whole window.
    pub(crate) cameras2d: Vec<crate::render::viewport::Camera2DFrame>,
    pub(crate) clear_color: Color,
    /// HDR output settings (`render/hdr.rs`).
    pub(crate) hdr_output: crate::render::HdrOutput,
    pub(crate) text: Text,
    /// Reused for a text field's selection spans.
    pub(crate) selection_scratch: Vec<[f32; 2]>,
    /// Reused for the glyphs `draw_text_ex` lays out.
    glyph_scratch: Vec<GlyphQuad>,
    /// Texts too small for the device the game is played as.
    pub(crate) letters: crate::device::SmallLetters,
    /// The glyph atlas's pages (`Text::atlas_pages`), made as they are drawn from.
    pub(crate) font_pages: Vec<Texture>,
    pub(crate) scale_factor: f32,
    /// A 1x1 white texture, for rectangles and lines.
    white: Option<Texture>,
    /// A white circle with a soft edge, for circles.
    circle: Option<Texture>,
    /// The UI's round borders, by outer radius and width in half pixels.
    rings: std::collections::HashMap<(u16, u16), Texture>,
    /// The rings made since a test rig that draws them last took them.
    #[cfg(test)]
    pub(crate) ring_uploads: Option<Vec<(Texture, Vec<u8>)>>,
    #[cfg(feature = "3d")]
    pub(crate) assets3d: crate::three::Assets3D,
    #[cfg(feature = "3d")]
    pub(crate) files3d: crate::three::Files3D,
    #[cfg(feature = "3d")]
    pub(crate) instance_cells: crate::three::instance_cells::InstanceCells,
    #[cfg(feature = "3d")]
    pub(crate) frame3d: crate::three::Frame3D,
    /// Where the game's 3D coordinates sit in a larger world (see
    /// [`ponko::origin`](crate::origin)).
    #[cfg(feature = "3d")]
    pub(crate) world_origin: crate::origin::WorldOrigin,
    /// Camera-relative rendering (see `Graphics::set_camera_relative`).
    #[cfg(feature = "3d")]
    pub(crate) camera_relative: bool,
    /// Item icons waiting for their frame (`Graphics::render_icon`).
    #[cfg(feature = "3d")]
    pub(crate) icons: Vec<crate::three::PendingIcon>,
    /// Automatic quality's running controller, following the policy in
    /// `Ctx::scene3d` (`Ctx::update_quality_autotune`).
    #[cfg(feature = "3d")]
    pub(crate) autotune: Option<crate::three::autotune::Controller>,
    /// The engine's own choice of the graphics quality, in a game's window
    /// (`three/auto_quality.rs`).
    #[cfg(feature = "3d")]
    pub(crate) auto_quality: Option<crate::three::AutoQuality>,
    /// The textures in a block-compressed format on the GPU.
    #[cfg(feature = "compressed-textures")]
    pub(crate) compressed: std::collections::HashSet<u32>,
    /// How many of their largest mip levels 3D textures loaded from now on
    /// drop (`set_texture_mip_limit`).
    #[cfg(feature = "3d")]
    pub(crate) texture_mip_limit: u32,
    /// Whether frames are presented with vsync (`set_vsync`).
    pub(crate) vsync: bool,
    /// Whether vsync gives way to tearing for a late frame
    /// (`set_adaptive_vsync`).
    pub(crate) adaptive_vsync: bool,
    /// Frames a second at most (`set_frame_limit`), and while the window
    /// isn't in focus (`set_background_frame_limit`).
    pub(crate) frame_limit: Option<f32>,
    background_frame_limit: Option<f32>,
}

/// # Everyday drawing
///
/// Sprites, text and shapes, queued for this frame: call these every frame.
/// How a tool shows the [backdrops](crate::d2::Backdrop) of a level.
#[derive(Debug, Clone, Default, PartialEq)]
#[doc(hidden)]
pub struct BackdropView {
    pub hidden: bool,
    /// These are where their transform says, wherever the camera is.
    pub in_place: Vec<ponko_ecs::Entity>,
}

impl Graphics {
    /// For editors: hides backdrops, or shows some at their place to move
    /// them there. True if that changes something.
    #[doc(hidden)]
    pub fn show_backdrops(&mut self, how: BackdropView) -> bool {
        let new = self.backdrops != how;
        self.backdrops = how;
        new
    }

    /// Draws `texture` centered at `pos`, in world units (window pixels until
    /// you move or zoom [`camera`](crate::ctx::Ctx::camera)).
    ///
    /// Drawing is cheap: calls are collected and sent to the GPU in big
    /// batches at the end of the frame. Call it every frame for everything
    /// you want visible.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Crabs", 800, 600).run_headless_with(0, |ctx| {
    ///     let crab = ctx.gfx.create_texture(1, 1, &[255; 4]);
    ///     ctx.gfx.draw(crab, vec2(400.0, 300.0));
    ///     assert_eq!(ctx.gfx.sprite_count(), 1);
    /// });
    /// ```
    pub fn draw(&mut self, texture: Texture, pos: Vec2) {
        push_sprite(
            &mut self.draw_list,
            &self.resized,
            texture,
            pos,
            Vec2::ONE,
            0.0,
            0.0,
            Vec2::splat(0.5),
            [255; 4],
            None,
            0,
        );
    }

    /// Draws `texture` with rotation, scale, tint, draw order or pivot.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Crabs", 800, 600).run_headless_with(0, |ctx| {
    ///     let crab = ctx.gfx.create_texture(1, 1, &[255; 4]);
    ///     let params = DrawParams::default()
    ///         .with_rotation(ctx.time.elapsed() as f32)
    ///         .with_color(Color::RED.with_alpha(0.5))
    ///         .with_z(1.0); // on top of everything at z = 0
    ///     ctx.gfx.draw_ex(crab, vec2(400.0, 300.0), params);
    ///     assert_eq!(ctx.gfx.sprite_count(), 1);
    /// });
    /// ```
    pub fn draw_ex(&mut self, texture: Texture, pos: Vec2, params: DrawParams) {
        push_sprite(
            if params.screen {
                &mut self.ui_list
            } else {
                &mut self.draw_list
            },
            &self.resized,
            texture,
            pos,
            params.scale,
            params.rotation,
            params.z,
            params.pivot,
            params.color.to_rgba8(),
            params.region,
            crate::sprite_material::style_key(params.blend, params.material),
        );
    }

    /// Draws `text` with its top-left corner at `pos`, in window pixels (on
    /// top of the world, ignoring the camera). `size` is the line height in
    /// pixels. `\n` starts a new line. Headless runs draw no text; measure
    /// it with [`measure_text`](Self::measure_text) instead.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn hud(ctx: &mut Ctx) {
    /// let fps = ctx.time.fps();
    /// ctx.gfx.draw_text(&format!("{fps:.0} FPS"), vec2(10.0, 10.0), 18.0, Color::WHITE);
    /// # }
    /// ```
    pub fn draw_text(&mut self, text: &str, pos: Vec2, size: f32, color: Color) {
        self.draw_text_ex(
            text,
            pos,
            TextParams {
                size,
                color,
                ..Default::default()
            },
        );
    }

    /// [`draw_text`](Self::draw_text) with a font and draw order.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn hud(ctx: &mut Ctx, title: Font) {
    /// let params = TextParams::default().with_font(title).with_size(40.0).with_z(1.0);
    /// ctx.gfx.draw_text_ex("Colony", vec2(20.0, 20.0), params);
    /// # }
    /// ```
    pub fn draw_text_ex(&mut self, text: &str, pos: Vec2, params: TextParams) {
        self.letters.drawn(text, params.size);
        if self.headless || text.is_empty() {
            return;
        }
        let mut quads = std::mem::take(&mut self.glyph_scratch);
        quads.clear();
        self.lay_out_glyphs(text, params, &mut quads);
        self.push_glyphs(&quads, pos, params, TextPart::All);
        self.glyph_scratch = quads;
    }

    /// The size `text` would take with [`draw_text`](Self::draw_text) at
    /// `size`, in window pixels. Works headless too.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn centered(ctx: &mut Ctx) {
    /// let label = "Paused";
    /// let size = ctx.gfx.measure_text(label, 32.0);
    /// let at = (ctx.window_size() - size) / 2.0;
    /// ctx.gfx.draw_text(label, at, 32.0, Color::WHITE);
    /// # }
    /// ```
    pub fn measure_text(&mut self, text: &str, size: f32) -> Vec2 {
        self.measure_text_ex(text, Font::DEFAULT, size)
    }

    /// [`measure_text`](Self::measure_text) for another font.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, title: Font) {
    /// let width = ctx.gfx.measure_text_ex("Colony", title, 40.0).x;
    /// # }
    /// ```
    pub fn measure_text_ex(&mut self, text: &str, font: Font, size: f32) -> Vec2 {
        let scale = self.scale_factor;
        self.text.layout(text, font, size * scale, false) / scale
    }

    /// Where a caret stands in the one-line `text` drawn at `size`: how far
    /// from its left edge, before the byte `index` (`text.len()`: after the
    /// last character). In text that is read from the right it moves left
    /// as `index` goes up. For a text field that a game draws itself;
    /// [`text_index_at`](Self::text_index_at) is the way back.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let name = "Coral";
    ///     let end = ctx.gfx.text_caret(name, Font::DEFAULT, 20.0, name.len());
    ///     assert_eq!(end, ctx.gfx.measure_text(name, 20.0).x);
    ///     assert_eq!(ctx.gfx.text_index_at(name, Font::DEFAULT, 20.0, end), name.len());
    ///     assert_eq!(ctx.gfx.text_index_at(name, Font::DEFAULT, 20.0, 0.0), 0);
    /// });
    /// ```
    pub fn text_caret(&mut self, text: &str, font: Font, size: f32, index: usize) -> f32 {
        let scale = self.scale_factor;
        let index = text.floor_char_boundary(index);
        self.text.caret_x(text, font, size * scale, index) / scale
    }

    /// The place between two characters of the one-line `text` that is
    /// nearest to `x`, measured from its left edge: where a click puts the
    /// caret (see [`text_caret`](Self::text_caret)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn clicked(ctx: &mut Ctx, name: &str, left: f32) -> usize {
    /// let x = ctx.input.mouse_position().x - left;
    /// ctx.gfx.text_index_at(name, Font::DEFAULT, 20.0, x)
    /// # }
    /// ```
    pub fn text_index_at(&mut self, text: &str, font: Font, size: f32, x: f32) -> usize {
        let scale = self.scale_factor;
        self.text.hit(text, font, size * scale, x * scale)
    }

    /// Fills `rect` (world units) with `color`, at draw order `z = 0`.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Bars", 800, 600).run_headless_with(0, |ctx| {
    ///     let health = Rect::new(0.0, 0.0, 200.0, 20.0);
    ///     ctx.gfx.draw_rect(health, Color::hex(0x3a5a40));
    ///     assert_eq!(ctx.gfx.sprite_count(), 1);
    /// });
    /// ```
    pub fn draw_rect(&mut self, rect: Rect, color: Color) {
        let white = self.white_texture().id;
        self.queue_shape(Layer::World, white, rect.min, rect.size(), 0.0, Vec2::ZERO, color, 0.0);
    }

    /// Fills `rect`, in window pixels, over the world and under the UI.
    pub(crate) fn draw_screen_rect(&mut self, rect: Rect, color: Color) {
        let white = self.white_texture().id;
        self.queue_shape(Layer::Screen, white, rect.min, rect.size(), 0.0, Vec2::ZERO, color, 0.0);
    }

    /// A line from `a` to `b`, `width` world units thick.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, from: Vec2, to: Vec2) {
    /// ctx.gfx.draw_line(from, to, 2.0, Color::RED);
    /// # }
    /// ```
    pub fn draw_line(&mut self, a: Vec2, b: Vec2, width: f32, color: Color) {
        let white = self.white_texture().id;
        let d = b - a;
        self.queue_shape(
            Layer::World,
            white,
            a,
            Vec2::new(d.length(), width),
            d.to_angle(),
            Vec2::new(0.0, 0.5),
            color,
            0.0,
        );
    }

    /// A filled circle around `center`, `radius` world units wide, at draw
    /// order `z = 0`.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Towers", 800, 600).run_headless_with(0, |ctx| {
    ///     let tower = vec2(300.0, 200.0);
    ///     ctx.gfx.draw_circle(tower, 120.0, Color::BLUE.with_alpha(0.2)); // its range
    ///     assert_eq!(ctx.gfx.sprite_count(), 1);
    /// });
    /// ```
    pub fn draw_circle(&mut self, center: Vec2, radius: f32, color: Color) {
        let circle = self.circle_texture().id;
        self.queue_shape(
            Layer::World,
            circle,
            center,
            Vec2::splat(radius * 2.0),
            0.0,
            Vec2::splat(0.5),
            color,
            0.0,
        );
    }

    /// Sets the background color. It stays until you change it. In 3D it
    /// shows only behind a flat sky (`ctx.scene3d.sky.atmosphere` off): the
    /// default atmosphere draws the whole sky itself.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// ctx.gfx.clear(Color::hex(0x203040));
    /// # }
    /// ```
    pub fn clear(&mut self, color: Color) {
        self.clear_color = color;
    }

    /// Puts what is drawn in the world from now on (this frame) on
    /// `layers`: a 2D camera ([`ctx.camera`](crate::ctx::Ctx::camera) or a
    /// [`d2::View`](crate::d2::View)'s) draws it only if its
    /// [`layers`](crate::d2::Camera::layers) share one. Each frame starts
    /// on [`RenderLayers::DEFAULT`](crate::camera::RenderLayers::DEFAULT),
    /// which every camera draws unless told otherwise. Sprite entities
    /// take theirs from a [`RenderLayers`](crate::camera::RenderLayers)
    /// component instead. Screen UI is drawn over every camera, whatever
    /// its layers. Sprites off the default layer batch like clipped ones:
    /// a little extra work for each sprite drawn while it is set.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::camera::RenderLayers;
    /// # fn update(ctx: &mut Ctx, crab: Texture, marker: Texture) {
    /// ctx.gfx.draw(crab, vec2(400.0, 300.0)); // every camera
    /// ctx.gfx.set_layers(RenderLayers::layer(1));
    /// ctx.gfx.draw(marker, vec2(400.0, 300.0)); // the minimap only
    /// ctx.gfx.set_layers(RenderLayers::DEFAULT);
    /// ctx.camera.layers = RenderLayers::ALL.without(1);
    /// # }
    /// ```
    pub fn set_layers(&mut self, layers: crate::camera::RenderLayers) {
        self.draw_list.set_layers(layers.0);
    }

    /// Sorts what is at depth `z` by where it stands: what is lower on the
    /// screen covers what is further up, as in a game seen from above where
    /// one walks behind a tree and in front of it. It stays on until
    /// `set_y_sort(z, false)`; other depths are drawn as always.
    ///
    /// A sprite stands on the lower edge of its picture, or on its `pivot`
    /// if that isn't in the middle of the height: put the pivot at the feet
    /// when there is empty space or a shadow below them. What is attached to
    /// something stands where that does, so a hat stays on its head. The
    /// tiles of a [`TileMap`](crate::tilemap::TileMap) at that depth stand
    /// on the lower edge of their row, however tall their pictures are.
    /// What stands at the same height is drawn in the usual order.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx, crab: Texture, tree: Texture) {
    /// ctx.gfx.set_y_sort(0.0, true);
    /// ctx.world.spawn((d2::Transform::at(vec2(100.0, 80.0)), d2::Sprite::new(tree)));
    /// ctx.world.spawn((d2::Transform::at(vec2(100.0, 95.0)), d2::Sprite::new(crab)));
    /// # }
    /// ```
    ///
    /// In a level from Tiled or LDtk the boolean layer property `y_sort` does
    /// this ([`LevelOptions`](crate::tilemap::LevelOptions)).
    pub fn set_y_sort(&mut self, z: f32, on: bool) {
        self.draw_list.set_y_sort(z, on);
    }
}

/// # Loading
///
/// Textures and fonts from files. A file is read once, then cached by name.
/// `load_*` stops the game with the reason, `try_load_*` returns it.
impl Graphics {
    /// Loads an image from the `assets/` folder: PNG, and JPEG with the
    /// default `image-jpeg` feature. WebP, BMP, TGA, GIF, TIFF, ICO, QOI,
    /// PNM, DDS, HDR and EXR each have an opt-in `image-*` cargo feature
    /// (`image-formats` turns them all on), none of which needs `3d`. The
    /// format is found from the file's first bytes, not its extension (TGA,
    /// which has none, from the extension).
    ///
    /// Do this once in setup and keep the [`Texture`]; it's a cheap handle.
    /// Loading the same file again returns the same texture (use
    /// [`create_texture`](Self::create_texture) for a copy of your own).
    ///
    /// # Panics
    /// With a clear message if the file is missing, isn't a valid image, or is
    /// in a format the build doesn't read (the message names the feature to turn on).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Crabs", 800, 600)
    ///     .setup(|ctx| {
    ///         let crab = ctx.gfx.load_texture("crab.png");
    ///         assert_eq!(crab, ctx.gfx.load_texture("crab.png"));
    ///         move |ctx: &mut Ctx| ctx.gfx.draw(crab, vec2(400.0, 300.0))
    ///     })
    ///     .run();
    /// ```
    #[track_caller]
    pub fn load_texture(&mut self, path: &str) -> Texture {
        self.try_load_texture(path).or_panic()
    }

    /// [`load_texture`](Self::load_texture) with errors as values, for
    /// optional assets. Like `load_texture`, it also names the texture, so
    /// sprites showing it can be saved.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound)
    /// if no source has it, [`Io`](crate::error::ErrorKind::Io) if it can't be
    /// read, [`Decode`](crate::error::ErrorKind::Decode) if it isn't an image,
    /// [`Unsupported`](crate::error::ErrorKind::Unsupported) if it is an image in
    /// a format this build leaves out (the message names the `image-*`
    /// feature to enable).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     // A missing optional skin is not a bug: fall back to no skin.
    ///     let skin: Option<Texture> = ctx.gfx.try_load_texture("skins/gold.png").ok();
    ///     assert!(skin.is_none());
    /// });
    /// ```
    pub fn try_load_texture(&mut self, path: &str) -> Result<Texture, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_texture", path);
        let texture = match self
            .loaded_textures
            .lookup(&self.asset_sources, path, AssetKind::Texture)?
        {
            assets::Lookup::Cached(_, texture) => texture,
            assets::Lookup::Found(found) => {
                // Acquire, decode (CPU only), then create on the GPU (game thread).
                let origin = found.origin.clone();
                let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
                let limits = self.asset_sources.image_limits();
                let settings = self.image_settings(path)?;
                let texture = limits.scope(&origin, || {
                    self.texture_from_file(&bytes, path, &origin.describe(path), settings.limit())
                })?;
                self.dress_texture(texture, &settings);
                self.asset_ledger
                    .own(crate::inventory::AssetClass::Texture, texture.id, path);
                self.loaded_textures.insert(origin.clone(), AssetKind::Texture, texture);
                if let assets::Origin::File(file) = origin {
                    self.watcher.watch(path, file, Asset::Texture(texture));
                }
                texture
            }
        };
        let texture = self.resized.now(texture);
        if self.stand_ins.textures.remove(path).is_some() {
            self.texture_names.set(texture.id, path, texture);
        } else {
            self.texture_names.add(texture.id, path, texture);
        }
        Ok(texture)
    }

    /// The picture `texture` was loaded from, read again. `None` for a
    /// texture made in code, or in a format only the GPU reads.
    pub(crate) fn image_of(&self, texture: Texture) -> Option<assets::Image> {
        let path = self.texture_names.name(texture.id)?;
        let found = self.asset_sources.find(&path).ok()?;
        let origin = found.origin.clone();
        let bytes = found.into_bytes().ok()?;
        let limits = self.asset_sources.image_limits();
        limits
            .scope(&origin, || assets::decode_image(&bytes, &path, &origin.describe(&path)))
            .ok()
    }

    /// Decodes one picture from `bytes` (a PNG, JPEG, KTX2 or any other
    /// format this build reads, found from the first bytes) into a texture,
    /// under `limits` instead of the game's
    /// [`ImageLimits`](crate::assets::ImageLimits): for a picture you don't
    /// trust, such as a player's avatar, without changing the limits every
    /// other load follows. `name` is for messages. The texture isn't named or
    /// watched, as for [`create_texture`](Self::create_texture).
    ///
    /// A picture past `limits` is refused with
    /// [`ErrorKind::Limit`](crate::error::ErrorKind::Limit) before its pixels
    /// are allocated, and the message names the limits. Bytes that aren't a
    /// readable picture fail with [`Decode`](crate::error::ErrorKind::Decode),
    /// a format this build leaves out with
    /// [`Unsupported`](crate::error::ErrorKind::Unsupported).
    ///
    /// Limits above the game's are allowed too (one big source picture), but
    /// don't promise a texture: one wider than the GPU's own texture limit
    /// panics at upload, as [`create_texture`](Self::create_texture) does.
    ///
    /// ```
    /// use ponko::assets::ImageLimits;
    /// use ponko::error::ErrorKind;
    /// # use ponko::prelude::*;
    /// # fn avatar_bytes() -> Vec<u8> {
    /// #     let mut bytes = Vec::new();
    /// #     image::RgbaImage::new(64, 64)
    /// #         .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    /// #     bytes
    /// # }
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let bytes = avatar_bytes();
    ///     // Players' pictures: at most 32 pixels a side.
    ///     let err = ctx.gfx.try_decode_texture(&bytes, "avatar.png", ImageLimits::new(32, 1 << 20)).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Limit);
    ///     assert!(ctx.gfx.try_decode_texture(&bytes, "avatar.png", ImageLimits::new(64, 1 << 20)).is_ok());
    /// });
    /// ```
    pub fn try_decode_texture(
        &mut self,
        bytes: &[u8],
        name: &str,
        limits: crate::assets::ImageLimits,
    ) -> Result<Texture, crate::error::Error> {
        let what = format!("\"{name}\"");
        crate::assets::with_image_limits(limits, || self.texture_from_file(bytes, name, &what, None))
    }

    /// Loads a TrueType or OpenType font from the `assets/` folder.
    /// Loading the same file again returns the same handle.
    ///
    /// # Panics
    /// With a clear message if the file is missing or isn't a font.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let title = ctx.gfx.load_font("fonts/Title.ttf");
    /// # let _ = title;
    /// # }
    /// ```
    #[track_caller]
    pub fn load_font(&mut self, path: &str) -> Font {
        self.try_load_font(path).or_panic()
    }

    /// [`load_font`](Self::load_font) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound),
    /// [`Io`](crate::error::ErrorKind::Io), or [`Decode`](crate::error::ErrorKind::Decode)
    /// if it isn't a font.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let title = ctx.gfx.try_load_font("fonts/Fancy.ttf").unwrap_or(Font::DEFAULT);
    ///     # let _ = title;
    /// });
    /// ```
    pub fn try_load_font(&mut self, path: &str) -> Result<Font, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_font", path);
        let found = match self.loaded_fonts.lookup(&self.asset_sources, path, AssetKind::Font)? {
            assets::Lookup::Cached(_, font) => return Ok(font),
            assets::Lookup::Found(found) => found,
        };
        let origin = found.origin.clone();
        let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
        let font = self.text.add_font(&bytes).map_err(|e| {
            let what = match &origin {
                assets::Origin::File(file) => file.display().to_string(),
                assets::Origin::Source { .. } => origin.describe(path),
            };
            crate::error::Error::decode(path, format!("{what}: {}", e.message()))
        })?;
        self.loaded_fonts.insert(origin.clone(), AssetKind::Font, font);
        self.font_names.set(font.0, path, font);
        if let assets::Origin::File(file) = origin {
            self.watcher.watch(path, file, Asset::Font(font.0));
        }
        Ok(font)
    }

    /// Sets the fonts tried, in order, for characters `font` has no glyph
    /// for: a game localized into Arabic, Hindi and Japanese gives its UI
    /// font one font per script. Replaces the chain set before; an empty
    /// one turns fallback off. A freed font in the chain is skipped.
    ///
    /// Fallback works with or without the `text-shaping` feature: without
    /// it each character is drawn on its own, which is right for scripts
    /// whose letters don't join (Japanese, Chinese, Korean); Arabic and
    /// Devanagari need shaping.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let arabic = ctx.gfx.load_font("fonts/NotoSansArabic.ttf");
    /// let japanese = ctx.gfx.load_font("fonts/NotoSansJP.otf");
    /// ctx.gfx.set_font_fallbacks(Font::DEFAULT, &[arabic, japanese]);
    /// ctx.gfx.draw_text("スコア: 120", vec2(16.0, 16.0), 24.0, Color::WHITE);
    /// # }
    /// ```
    pub fn set_font_fallbacks(&mut self, font: Font, fallbacks: &[Font]) {
        self.text.set_fallbacks(font, fallbacks);
    }

    /// `font`'s fallback chain (see
    /// [`set_font_fallbacks`](Self::set_font_fallbacks)), with the system
    /// fonts found for it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(ctx.gfx.font_fallbacks(Font::DEFAULT).is_empty());
    /// });
    /// ```
    pub fn font_fallbacks(&self, font: Font) -> &[Font] {
        self.text.fallbacks(font)
    }

    /// Loads a font installed on the computer by family name ("Noto Sans
    /// Arabic", "Arial"), its regular face if it has one. Needs the
    /// `system-fonts` feature and a desktop system; the font folders are
    /// read on the first call. Loading the same family again returns the
    /// same handle.
    ///
    /// # Panics
    /// With a clear message if there is no such font, or no system fonts.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let arial = ctx.gfx.load_system_font("Arial");
    /// # let _ = arial;
    /// # }
    /// ```
    #[track_caller]
    pub fn load_system_font(&mut self, family: &str) -> Font {
        self.try_load_system_font(family).or_panic()
    }

    /// [`load_system_font`](Self::load_system_font) with errors as values.
    ///
    /// # Errors
    ///
    /// [`NotFound`](crate::error::ErrorKind::NotFound) if no installed font
    /// has that family,
    /// [`Unsupported`](crate::error::ErrorKind::Unsupported) without the
    /// `system-fonts` feature and on the web.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let ui = ctx.gfx.try_load_system_font("Noto Sans").unwrap_or(Font::DEFAULT);
    ///     # let _ = ui;
    /// });
    /// ```
    pub fn try_load_system_font(&mut self, family: &str) -> Result<Font, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_system_font", family);
        self.text.system_font(family)
    }

    /// With `on`, a character that neither a font nor its fallback chain
    /// has is looked up among the computer's fonts; the first one with a
    /// glyph for it is loaded and appended to the chain (feature
    /// `system-fonts`, desktop). For text the game can't know in advance,
    /// such as player names in chat. Each character is searched once; the
    /// first search reads the font folders. Returns whether system fonts
    /// can be searched in this build.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// if !ctx.gfx.set_system_font_fallback(true) {
    ///     // Ship fonts for every language and chain them instead.
    /// }
    /// # }
    /// ```
    pub fn set_system_font_fallback(&mut self, on: bool) -> bool {
        self.text.system_fallback(on)
    }
}

/// # Making assets in code
///
/// Textures from pixels the game computes, and changing them later.
impl Graphics {
    /// Creates a texture from raw RGBA pixels (4 bytes per pixel, row by row,
    /// top row first). Handy for generated images.
    ///
    /// # Panics
    /// If `rgba.len()` isn't `width * height * 4`, or the size is 0 or larger
    /// than the GPU supports.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Checkerboard", 1, 1).run_headless_with(0, |ctx| {
    ///     // A 2x2 checkerboard.
    ///     let w = [255, 255, 255, 255];
    ///     let b = [0, 0, 0, 255];
    ///     let pixels = [w, b, b, w].concat();
    ///     let checker = ctx.gfx.create_texture(2, 2, &pixels);
    ///     assert_eq!(checker.size(), vec2(2.0, 2.0));
    /// });
    /// ```
    pub fn create_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> Texture {
        let texture = self.make_texture(width, height, rgba);
        self.add_game_texture(texture);
        #[cfg(feature = "3d")]
        if let Some(sources) = self.files3d.bake_sources.as_mut() {
            sources.texture_made(texture.id, width, height, rgba);
        }
        texture
    }

    /// The size of `texture`'s image now, in pixels. An image loaded from a
    /// file and saved at another size while the game runs
    /// ([hot reload](crate::game::Game::hot_reload)) has a new one, while
    /// [`Texture::size`] of the handles the game holds stays what it was when
    /// they were made. Drawing asks for the size now by itself; ask for it
    /// where the game works with an image's pixels.
    ///
    /// A [`SpriteSheet`](crate::sheet::SpriteSheet) keeps the frames it was
    /// cut into. Load the file again to cut the image as it is now: the
    /// handle [`load_texture`](Self::load_texture) returns is the same one,
    /// with the new size.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let stripe = ctx.gfx.create_texture(2, 1, &[255; 8]);
    ///     assert_eq!(ctx.gfx.texture_size(stripe), vec2(2.0, 1.0));
    /// });
    /// ```
    #[must_use]
    pub fn texture_size(&self, texture: Texture) -> Vec2 {
        self.resized.now(texture).size()
    }

    /// What `sprite` covers around the position of its entity, at a scale
    /// of 1 and unturned: its part of the image in the size and at the point
    /// that are [said of it](crate::import), or as much as the entity's
    /// `slice` says. For what a click hits, or a box around it.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, at: Vec2, sprite: Sprite, mouse: Vec2) {
    /// let over = ctx.gfx.sprite_box(&sprite, None).contains(mouse - at);
    /// # }
    /// ```
    #[must_use]
    pub fn sprite_box(&self, sprite: &crate::ecs::Sprite, slice: Option<&crate::d2::SpriteSlice>) -> Rect {
        crate::sprite_slice::sprite_box(&self.resized, sprite, slice)
    }

    /// Replaces every pixel of `texture` with `rgba` (as many as the handle's
    /// [`size`](Texture::size), 4 bytes per pixel). For images that change while the
    /// game runs: a minimap, a heat map, a simulated field. Cheap enough to
    /// do every frame for textures up to a few megapixels.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let mut pixels = vec![0u8; 64 * 64 * 4];
    /// let heat = ctx.gfx.create_texture(64, 64, &pixels);
    /// pixels[0..4].copy_from_slice(&[255, 0, 0, 255]); // top-left pixel red
    /// ctx.gfx.update_texture(heat, &pixels);
    /// # }
    /// ```
    ///
    /// # Panics
    /// If `rgba` isn't `width * height * 4` bytes, or `texture` is a render
    /// target's; [`try_update_texture`](Self::try_update_texture) returns
    /// those as errors.
    #[track_caller]
    pub fn update_texture(&mut self, texture: Texture, rgba: &[u8]) {
        if let Err(e) = self.try_update_texture(texture, rgba) {
            panic!("{e}");
        }
    }

    /// [`update_texture`](Self::update_texture) with errors as values, for
    /// pixels and textures that come from outside the game's own code (a
    /// tool, a script, the C API).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) if `rgba`
    /// isn't `width * height * 4` bytes, or if `texture` is a render
    /// target's (its target camera draws it). Nothing changes then.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let t = ctx.gfx.create_texture(2, 2, &[255; 16]);
    ///     assert!(ctx.gfx.try_update_texture(t, &[0; 16]).is_ok());
    ///     let err = ctx.gfx.try_update_texture(t, &[0; 4]).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_update_texture(&mut self, texture: Texture, rgba: &[u8]) -> Result<(), crate::error::Error> {
        let (w, h) = (texture.width(), texture.height());
        let expected = w as usize * h as usize * 4;
        if rgba.len() != expected {
            return Err(crate::error::Error::new(
                crate::error::ErrorKind::Invalid,
                format!("a {w} x {h} texture needs {expected} bytes of RGBA, got {}", rgba.len()),
            ));
        }
        #[cfg(feature = "3d")]
        if self.is_render_target(texture) {
            return Err(crate::error::Error::new(
                crate::error::ErrorKind::Invalid,
                "a render target is drawn by its target camera, not updated with pixels",
            ));
        }
        self.write_texture_pixels(texture, rgba);
        Ok(())
    }

    /// `text` drawn in `font` at `px` pixels per line into an RGBA image of
    /// its own: `color` where the letters are, transparent around them
    /// (straight alpha, the coverage times `color`'s alpha), lines starting
    /// at the left. Make it a texture with [`create_texture`](Self::create_texture)
    /// to print words on things: a label on a box, a sign, writing baked
    /// into an icon. Works headless; an empty text is 0 by 0.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let label = ctx.gfx.text_image("MEAT", Font::DEFAULT, 48.0, Color::RED);
    ///     assert!(label.width > label.height && label.height > 0);
    ///     assert_eq!(label.rgba.len(), (label.width * label.height * 4) as usize);
    ///     let texture = ctx.gfx.create_texture(label.width, label.height, &label.rgba);
    /// #   let _ = texture;
    /// });
    /// ```
    pub fn text_image(&mut self, text: &str, font: Font, px: f32, color: Color) -> crate::text::TextImage {
        let (width, height, coverage) = self.text.rasterize_text(text, font, px.max(1.0));
        let [r, g, b, a] = color.to_rgba8();
        let rgba = coverage
            .iter()
            .flat_map(|&c| [r, g, b, ((u16::from(c) * u16::from(a) + 127) / 255) as u8])
            .collect();
        crate::text::TextImage { width, height, rgba }
    }

    /// Sets how `texture` is sampled when it is drawn in 2D. The default is
    /// smooth, or sharp in a game with
    /// [`pixel_art`](crate::game::Game::pixel_art); a texture that should
    /// be the exception says so here.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let tiles = ctx.gfx.load_texture("crab.png");
    /// ctx.gfx.set_texture_filter(tiles, TextureFilter::Nearest);
    /// # }
    /// ```
    pub fn set_texture_filter(&mut self, texture: Texture, filter: TextureFilter) {
        if !self.textures_live.contains(texture.id) {
            return;
        }
        if filter == TextureFilter::Nearest {
            self.nearest.insert(texture.id);
        } else {
            self.nearest.remove(&texture.id);
        }
        self.send_sampling(texture.id);
    }

    /// Whether what is past an edge of `texture` is its other side.
    pub(crate) fn set_texture_repeat(&mut self, texture: Texture, repeat: bool) {
        let changed = if repeat {
            self.textures_live.contains(texture.id) && self.repeating.insert(texture.id)
        } else {
            self.repeating.remove(&texture.id)
        };
        if changed {
            self.send_sampling(texture.id);
        }
    }

    fn send_sampling(&mut self, id: u32) {
        if let Some(r) = self.renderer.as_mut() {
            r.set_sampling(id, self.nearest.contains(&id), self.repeating.contains(&id));
        }
    }

    /// Whether texture `id` is smaller on the GPU than its image is.
    fn is_reduced(&self, id: u32) -> bool {
        self.limited.contains(&id) || self.streaming.reduced_size(id).is_some()
    }

    /// How `texture` is sampled: what
    /// [`set_texture_filter`](Self::set_texture_filter) said last, or the
    /// game's default ([`Game::default_texture_filter`](crate::game::Game::default_texture_filter)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).pixel_art(320, 180).run_headless_with(0, |ctx| {
    ///     let crab = ctx.gfx.load_texture("crab.png");
    ///     assert_eq!(ctx.gfx.texture_filter(crab), TextureFilter::Nearest);
    /// });
    /// ```
    #[must_use]
    pub fn texture_filter(&self, texture: Texture) -> TextureFilter {
        if self.nearest.contains(&texture.id) {
            TextureFilter::Nearest
        } else {
            TextureFilter::Linear
        }
    }

    /// Replaces a `width` x `height` block of `texture`'s pixels whose top
    /// left corner is at `(x, y)`, from `rgba` (`width * height * 4` bytes,
    /// row by row). For a large texture of which a little changes each
    /// frame: only the block is uploaded (and its mipmaps remade with the
    /// next frame), where [`update_texture`](Self::update_texture) uploads
    /// every pixel.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let map = ctx.gfx.create_texture(1024, 1024, &vec![0u8; 1024 * 1024 * 4]);
    /// // The first row only: 1024 x 1 texels.
    /// ctx.gfx.update_texture_region(map, 0, 0, 1024, 1, &vec![255u8; 1024 * 4]);
    /// # }
    /// ```
    ///
    /// # Panics
    /// On the errors [`try_update_texture_region`](Self::try_update_texture_region) returns.
    #[track_caller]
    pub fn update_texture_region(&mut self, texture: Texture, x: u32, y: u32, width: u32, height: u32, rgba: &[u8]) {
        if let Err(e) = self.try_update_texture_region(texture, x, y, width, height, rgba) {
            panic!("{e}");
        }
    }

    /// [`update_texture_region`](Self::update_texture_region) with errors as
    /// values. Nothing changes on an error.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) if the
    /// block is empty or reaches past the texture, if `rgba` isn't
    /// `width * height * 4` bytes, if `texture` is a render target's, or if
    /// it is block-compressed or streamed at less than full resolution
    /// (those take whole images: [`update_texture`](Self::update_texture)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let t = ctx.gfx.create_texture(4, 4, &[255; 64]);
    ///     assert!(ctx.gfx.try_update_texture_region(t, 2, 1, 2, 3, &[0; 24]).is_ok());
    ///     let past = ctx.gfx.try_update_texture_region(t, 3, 0, 2, 1, &[0; 8]).unwrap_err();
    ///     assert_eq!(past.kind(), ErrorKind::Invalid);
    ///     let short = ctx.gfx.try_update_texture_region(t, 0, 0, 2, 2, &[0; 4]).unwrap_err();
    ///     assert_eq!(short.kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_update_texture_region(
        &mut self,
        texture: Texture,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), crate::error::Error> {
        let invalid = |message: String| Err(crate::error::Error::new(crate::error::ErrorKind::Invalid, message));
        let now = self.resized.now(texture);
        let (w, h) = (now.width(), now.height());
        if width == 0
            || height == 0
            || x.checked_add(width).is_none_or(|r| r > w)
            || y.checked_add(height).is_none_or(|b| b > h)
        {
            return invalid(format!(
                "a {width} x {height} block at ({x}, {y}) isn't inside the {w} x {h} texture"
            ));
        }
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            return invalid(format!(
                "a {width} x {height} block needs {expected} bytes of RGBA, got {}",
                rgba.len()
            ));
        }
        #[cfg(feature = "3d")]
        if self.is_render_target(texture) {
            return invalid("a render target is drawn by its target camera, not updated with pixels".into());
        }
        // A freed texture (or `Texture::NONE`) has no pixels of its own.
        if !self.textures_live.contains(texture.id) {
            return Ok(());
        }
        #[cfg(feature = "compressed-textures")]
        let compressed = self.compressed.contains(&texture.id);
        #[cfg(not(feature = "compressed-textures"))]
        let compressed = false;
        if compressed || self.is_reduced(texture.id) {
            return invalid(
                "a block-compressed texture, or one kept at less than full resolution, takes whole images: \
                 use update_texture"
                    .into(),
            );
        }
        if !self.headless {
            self.renderer()
                .update_texture_region(texture.id, [x, y], [width, height], rgba);
        }
        Ok(())
    }
}

/// # Screen and quality settings
///
/// How frames reach the display, and how text and textures look on it.
impl Graphics {
    /// Turns vsync on or off while the game runs, as a settings screen
    /// does: with it, frames are shown at the display's refresh rate without
    /// tearing; without it, as fast as the game draws them (tearing where
    /// the platform shows frames at once). [`Game::vsync`](crate::game::Game::vsync)
    /// chooses how the window opens; this changes it from the next frame by
    /// configuring the window's surface again (nothing else is made again).
    /// On the web the browser paces frames either way. Headless, it only
    /// keeps the setting.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(ctx.gfx.vsync(), "on by default");
    ///     ctx.gfx.set_vsync(false);
    ///     assert!(!ctx.gfx.vsync());
    /// });
    /// ```
    pub fn set_vsync(&mut self, on: bool) {
        self.vsync = on;
        #[cfg(feature = "window")]
        if let Some(renderer) = &mut self.renderer {
            renderer.set_vsync(on, self.adaptive_vsync);
        }
    }

    /// Whether frames are presented with vsync: what
    /// [`Game::vsync`](crate::game::Game::vsync) or
    /// [`set_vsync`](Self::set_vsync) set last.
    pub fn vsync(&self) -> bool {
        self.vsync
    }

    /// Adaptive vsync, while vsync is on: a frame ready in time waits for
    /// the display's refresh as with vsync, and a late one is shown at once
    /// (it may tear) instead of waiting for the next refresh, so a frame
    /// rate a little under the refresh rate doesn't fall to half of it.
    /// This is the swap chain's relaxed FIFO mode; where the window's
    /// surface doesn't offer it ([`PresentSupport::adaptive`]), frames are
    /// presented with plain vsync. On macOS (3D builds), in fullscreen on a
    /// display with a variable refresh range (ProMotion, Adaptive-Sync),
    /// frames are presented paced instead
    /// (`presentDrawable:afterMinimumDuration:`), at the rate
    /// [`set_frame_limit`](Self::set_frame_limit) asks for;
    /// [`presented_intervals_ms`](Self::presented_intervals_ms) shows what
    /// the display did. Off by default.
    ///
    /// Variable refresh displays (G-Sync, FreeSync, Adaptive-Sync) need
    /// nothing here: the driver or the OS varies the refresh to the frames
    /// presented with vsync on in a fullscreen or borderless window; keep the
    /// frame rate a little under the display's highest refresh rate so it
    /// stays inside the variable range
    /// ([`Monitor::variable_refresh`](crate::window::Monitor::variable_refresh),
    /// [`RefreshRange::frame_cap_hz`](crate::window::RefreshRange::frame_cap_hz)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.set_adaptive_vsync(true);
    ///     assert!(ctx.gfx.adaptive_vsync() && ctx.gfx.vsync());
    /// });
    /// ```
    pub fn set_adaptive_vsync(&mut self, on: bool) {
        self.adaptive_vsync = on;
        #[cfg(feature = "window")]
        if let Some(renderer) = &mut self.renderer {
            renderer.set_vsync(self.vsync, on);
        }
    }

    /// What [`set_adaptive_vsync`](Self::set_adaptive_vsync) set last.
    pub fn adaptive_vsync(&self) -> bool {
        self.adaptive_vsync
    }

    /// Which presentation modes the window's surface offers (all `false`
    /// headless or before the window opens).
    pub fn present_support(&self) -> PresentSupport {
        #[cfg(feature = "window")]
        if let Some(renderer) = &self.renderer {
            return renderer.present_support();
        }
        PresentSupport::default()
    }

    /// Makes 3D textures loaded from now on drop their `levels` largest mip
    /// levels before they reach the GPU, as Unity's texture mipmap limit
    /// does: each level halves their width and height and quarters their
    /// video memory. Use it on GPUs with little video memory, where a world
    /// that doesn't fit spills into system memory and every frame waits on
    /// it. 0 (the default) keeps full resolution; at most 4.
    ///
    /// It applies to images loaded from files for 3D: the images of model
    /// files (`load_mesh`, scenes and their materials) and texture arrays
    /// loaded with `load_texture_array`, RGBA and block-compressed alike.
    /// Textures keep at least 32 pixels on each side, so small masks and
    /// lookup strips don't change. Never changed: textures and arrays made
    /// from pixels in code (`create_texture`, `create_texture_array`),
    /// which are often data a shader reads texel by texel at the size it
    /// was made (a weight map, a packed table), textures loaded with
    /// `load_texture` (sprites, UI) and render targets. Already loaded
    /// textures keep their size: set it before loading the world, or reload
    /// what should change.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.set_texture_mip_limit(1); // half resolution, a quarter of the memory
    ///     assert_eq!(ctx.gfx.texture_mip_limit(), 1);
    /// });
    /// ```
    #[cfg(feature = "3d")]
    pub fn set_texture_mip_limit(&mut self, levels: u32) {
        self.texture_mip_limit = levels.min(crate::mip_limit::MAX_LIMIT);
    }

    /// The limit [`set_texture_mip_limit`](Self::set_texture_mip_limit) set.
    #[cfg(feature = "3d")]
    pub fn texture_mip_limit(&self) -> u32 {
        self.texture_mip_limit
    }

    /// Draws at most `rate` frames a second, the setting players look for
    /// against fan noise and battery use; `None` (the default) doesn't limit.
    /// It holds with vsync on and off. The simulation keeps its own rate, so
    /// nothing in the game changes speed. The wait comes before the input is
    /// read, so a limit adds no delay between a click and its picture.
    ///
    /// On macOS with adaptive vsync
    /// ([`set_adaptive_vsync`](Self::set_adaptive_vsync)) on a variable
    /// refresh display in fullscreen, each frame also stays on screen at
    /// least `1 / rate` seconds, so frames that take a little less reach the
    /// screen at an even pace (the display shows each at its own steps: a
    /// 120 Hz ProMotion panel steps in 4.17 ms, so 240 divided by a whole
    /// number, such as 60, 48 or 40, paces exactly). On the web the browser
    /// calls for frames and those that come too early are left out, so a
    /// rate the display's divides by is the most even one.
    ///
    /// A rate that isn't above 0 is no limit.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.set_frame_limit(Some(60.0));
    ///     ctx.gfx.set_background_frame_limit(Some(15.0));
    ///     assert_eq!(ctx.gfx.frame_limit(), Some(60.0));
    /// });
    /// ```
    pub fn set_frame_limit(&mut self, rate: Option<f32>) {
        self.frame_limit = rate.filter(|hz| hz.is_finite() && *hz > 0.0);
        #[cfg(feature = "window")]
        if let Some(renderer) = &mut self.renderer {
            renderer.set_present_rate(self.frame_limit);
        }
    }

    /// What [`set_frame_limit`](Self::set_frame_limit) set last.
    pub fn frame_limit(&self) -> Option<f32> {
        self.frame_limit
    }

    /// Draws at most `rate` frames a second while the window isn't in focus
    /// (another program is in front); `None` (the default) leaves only
    /// [`set_frame_limit`](Self::set_frame_limit). The lower of the two holds.
    pub fn set_background_frame_limit(&mut self, rate: Option<f32>) {
        self.background_frame_limit = rate.filter(|hz| hz.is_finite() && *hz > 0.0);
    }

    /// What [`set_background_frame_limit`](Self::set_background_frame_limit)
    /// set last.
    pub fn background_frame_limit(&self) -> Option<f32> {
        self.background_frame_limit
    }

    /// The limit that holds now.
    #[cfg(feature = "window")]
    pub(crate) fn frame_limit_now(&self, in_focus: bool) -> Option<f32> {
        let background = self.background_frame_limit.filter(|_| !in_focus);
        match (self.frame_limit, background) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Turns frame generation on or off: one generated frame is shown
    /// between each two the game draws, so the window shows about twice as
    /// many frames as are drawn. Each generated frame is made from the two
    /// drawn frames around it, their depth and motion, with this frame's UI
    /// laid over it unchanged, so text and the HUD don't smear.
    ///
    /// Frames are then presented with vsync, whatever
    /// [`set_vsync`](Self::set_vsync) says, so the display shows the
    /// generated and drawn frames on consecutive refreshes: evenly when the
    /// game draws at half the display's rate or a little less. Each drawn
    /// frame reaches the screen one refresh later than without it, and
    /// what moves fast between two frames can show artifacts in the
    /// generated one, more so the lower the drawn rate: it suits games that
    /// already draw 50 to 60 frames a second or more.
    ///
    /// Where this device can't generate frames
    /// ([`GpuFeature::FrameGeneration`](crate::render::GpuFeature::FrameGeneration)
    /// in [`gpu_capabilities`](Self::gpu_capabilities): MetalFX's
    /// interpolator on macOS 26 or later, else AMD's FSR frame generation,
    /// which needs compute shaders), frames are drawn and shown as without it. Not
    /// while a screenshot is taken, with HDR output, or with 3D window
    /// views. Headless, it only keeps the setting.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.set_frame_generation(true);
    ///     assert!(ctx.gfx.frame_generation());
    ///     assert_eq!(ctx.gfx.frame_generation_stats().shown, 0, "headless: nothing is shown");
    /// });
    /// ```
    #[cfg(feature = "3d")]
    pub fn set_frame_generation(&mut self, on: bool) {
        self.frame_generation = on;
        #[cfg(feature = "window")]
        if let Some(renderer) = &mut self.renderer {
            renderer.set_frame_generation(on);
        }
    }

    /// Whether frame generation is asked for: what
    /// [`set_frame_generation`](Self::set_frame_generation) set last.
    #[cfg(feature = "3d")]
    pub fn frame_generation(&self) -> bool {
        self.frame_generation
    }

    /// Sets how far italic text without an italic font leans: the angle
    /// from upright, in degrees (12 to start with; kept between 0 and 45).
    /// It applies to all slanted text: `[i]` in rich text and
    /// [`Ui::set_italic`](crate::ui::Ui::set_italic). Set it once at
    /// startup to match a design; text is measured and drawn again when
    /// it changes.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// ctx.gfx.set_italic_slant_degrees(18.0);
    /// assert!((ctx.gfx.italic_slant_degrees() - 18.0).abs() < 1e-3);
    /// # }
    /// ```
    pub fn set_italic_slant_degrees(&mut self, degrees: f32) {
        self.text.set_italic_slant_degrees(degrees);
    }

    /// The angle italic text without an italic font leans at, in degrees
    /// from upright.
    pub fn italic_slant_degrees(&self) -> f32 {
        self.text.italic_slant().atan().to_degrees()
    }

    /// Sets which strings are shaped with the `text-shaping` feature (see
    /// [`TextShaping`]). Without the feature nothing is shaped.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// ctx.gfx.set_text_shaping(TextShaping::Always);
    /// assert_eq!(ctx.gfx.text_shaping(), TextShaping::Always);
    /// # }
    /// ```
    pub fn set_text_shaping(&mut self, shaping: TextShaping) {
        self.text.set_shaping(shaping);
    }

    /// Which strings are shaped; [`TextShaping::Auto`] unless set.
    pub fn text_shaping(&self) -> TextShaping {
        self.text.shaping()
    }

    /// The render scales (`Post::render_scale`) Apple's MetalFX temporal
    /// scaler (`Upscaler::MetalFxTemporal`) takes on this GPU: on Apple
    /// silicon MetalFX states 1x to 3x, so 0.33 to 1. `None` where it can't
    /// run (another platform, a GPU MetalFX doesn't support, a build
    /// without the `3d` feature), in headless runs and before the window
    /// opens; [`GpuFeature::MetalFxTemporalUpscaling`](crate::render::GpuFeature::MetalFxTemporalUpscaling)
    /// in [`gpu_capabilities`](Self::gpu_capabilities) says why.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// // Whether half the window's resolution can be handed to MetalFX.
    /// fn half_fits(ctx: &Ctx) -> bool {
    ///     ctx.gfx.metalfx_temporal_render_scale().is_some_and(|r| r.contains(0.5))
    /// }
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(!half_fits(ctx));
    ///     // No GPU is opened without a window.
    ///     assert!(ctx.gfx.metalfx_temporal_render_scale().is_none());
    /// });
    /// ```
    #[must_use]
    pub fn metalfx_temporal_render_scale(&self) -> Option<crate::render::RenderScaleRange> {
        self.renderer.as_ref().and_then(Renderer::metalfx_temporal_render_scale)
    }
}

/// # Budgets and diagnostics
///
/// What the GPU can do, what the frame and the assets cost, and screenshots.
impl Graphics {
    /// What the operating system says about the GPU's own memory (VRAM)
    /// for this game: the card's size, how much the game may use before
    /// the system moves some of it to system memory (every frame then
    /// waits on it), and how much it uses now. For a settings screen that
    /// warns when the chosen quality won't fit (compare an estimate built
    /// from [`gpu_memory`](Self::gpu_memory) against `budget`).
    ///
    /// Where it comes from: DXGI on Windows (whichever backend draws);
    /// Metal's recommended working set and allocated size on macOS and iOS;
    /// `VK_EXT_memory_budget` on the Vulkan backend elsewhere, so `None` on
    /// a Vulkan driver without that extension (or one wgpu keeps it off on,
    /// such as Mesa's RADV for now). `None` too on OpenGL, WebGPU and
    /// WebGL, headless, and when the system doesn't say.
    /// [`VideoMemory::shared`](crate::perf::VideoMemory::shared) says
    /// whether the GPU has memory of its own. It asks the system each call:
    /// a few times a second at most, not every frame.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(ctx.gfx.video_memory().is_none(), "no GPU when headless");
    /// });
    /// ```
    pub fn video_memory(&self) -> Option<crate::perf::VideoMemory> {
        self.renderer.as_ref().filter(|_| !self.headless)?.video_memory()
    }

    /// The GPU memory the engine holds for this game, by class (textures,
    /// meshes, shadows, frame targets, ...), as the performance report
    /// counts it: [`GpuMemory`](crate::perf::GpuMemory). Built when asked
    /// for, walking every texture and buffer: not every frame. `None`
    /// headless.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(ctx.gfx.gpu_memory().is_none(), "no GPU when headless");
    /// });
    /// ```
    pub fn gpu_memory(&self) -> Option<crate::perf::GpuMemory> {
        self.renderer.as_ref().filter(|_| !self.headless)?.gpu_memory()
    }

    /// Frames drawn and shown since frame generation was turned on, and
    /// whether the last frame showed a generated one: shown over drawn is
    /// how many frames the window gets for each one drawn.
    #[cfg(feature = "3d")]
    pub fn frame_generation_stats(&mut self) -> crate::render::FrameGenerationStats {
        #[allow(unused_mut)] // without a window there is nothing to fill in
        let mut stats = crate::render::FrameGenerationStats::default();
        #[cfg(feature = "window")]
        if let Some(renderer) = &mut self.renderer {
            (stats.drawn, stats.shown, stats.generating) = renderer.frame_generation_counts();
            stats.shown_intervals_ms = renderer.frame_generation_shown_intervals();
            stats.generation_gpu_ms = renderer.frame_generation_gpu_ms();
        }
        stats
    }

    /// The intervals between the last frames that reached the screen, in
    /// milliseconds, oldest first (up to about two seconds' worth), where
    /// their real presentation times are known: macOS with frame
    /// generation, or with adaptive vsync on a variable refresh display
    /// ([`set_adaptive_vsync`](Self::set_adaptive_vsync)). Empty elsewhere
    /// and headless. What the display really did, not what was drawn.
    #[cfg(feature = "3d")]
    pub fn presented_intervals_ms(&mut self) -> Vec<f32> {
        #[cfg(feature = "window")]
        if let Some(renderer) = &mut self.renderer {
            return renderer.frame_generation_shown_intervals();
        }
        Vec::new()
    }

    /// Saves the next generated frame (with frame generation on) as a PNG
    /// at `path`, instead of a drawn one: for looking at what generation
    /// makes between two frames. Without frame generation it waits.
    #[cfg(feature = "3d")]
    pub fn save_generated_frame(&mut self, path: impl Into<PathBuf>) {
        #[cfg(feature = "window")]
        if let Some(renderer) = &mut self.renderer {
            renderer.shoot_generated_frame();
        }
        self.save_screenshot(path);
    }

    /// How many sprites have been drawn so far this frame, in the world and
    /// on the screen. Shapes such as [`draw_rect`](Self::draw_rect) count
    /// as one sprite each; entities that no camera sees don't count.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Count", 800, 600).run_headless_with(0, |ctx| {
    ///     let before = ctx.gfx.sprite_count();
    ///     ctx.gfx.draw_rect(Rect::new(0.0, 0.0, 10.0, 10.0), Color::RED);
    ///     ctx.gfx.draw_circle(vec2(50.0, 50.0), 8.0, Color::BLUE);
    ///     assert_eq!(ctx.gfx.sprite_count(), before + 2);
    /// });
    /// ```
    pub fn sprite_count(&self) -> usize {
        self.draw_list.len() + self.ui_list.len()
    }

    /// Saves the next frame as a PNG at `path`, once it has been drawn.
    /// Does nothing in headless runs, which draw nothing, unless they
    /// [draw without a window](crate::game::Game::draw_offscreen). Errors are printed.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// fn photo_mode(ctx: &mut Ctx) {
    ///     if ctx.input.key_pressed(Key::F12) {
    ///         ctx.gfx.save_screenshot("screenshot.png");
    ///     }
    /// }
    /// # Game::new("t", 1, 1).system(photo_mode).run_headless(1);
    /// ```
    pub fn save_screenshot(&mut self, path: impl Into<PathBuf>) {
        if !self.headless {
            self.queue_screenshot(path.into(), 0, None);
        }
    }

    /// What the GPU can do: the adapter, its main limits, and for each
    /// device-dependent renderer feature (compute passes, TAA, SSR, global
    /// illumination, GPU timestamps, ...) whether it's available and, if
    /// not, the fallback used and why. `None` in headless runs and before
    /// the window opens. See [`GpuCapabilities`](crate::render::GpuCapabilities).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     // No GPU is opened without a window.
    ///     assert!(ctx.gfx.gpu_capabilities().is_none());
    /// });
    /// ```
    #[must_use]
    pub fn gpu_capabilities(&self) -> Option<&crate::render::GpuCapabilities> {
        self.renderer.as_ref().map(Renderer::capabilities)
    }
}

// What the engine itself calls.
impl Graphics {
    pub(crate) fn new(
        asset_sources: assets::SharedSources,
        watcher: crate::hot_reload::SharedWatcher,
        texture_names: crate::reflect::TextureNames,
        sprite_material_names: crate::reflect::SpriteMaterialNames,
        clip_files: crate::import::ClipFiles,
        font_names: crate::reflect::FontNames,
        #[cfg(feature = "3d")] (mesh_names, material_names): (crate::reflect::MeshNames, crate::reflect::MaterialNames),
    ) -> Self {
        Self {
            residency: Default::default(),
            streaming: Default::default(),
            sim_tick: 0,
            headless: false,
            frame: 0,
            headless_textures: ponko_base::slots::SlotCounter::starting_at(1),
            textures_live: Default::default(),
            default_filter: TextureFilter::default(),
            nearest: Default::default(),
            filter_said: Default::default(),
            repeating: Default::default(),
            limited: Default::default(),
            asset_ledger: Default::default(),
            glyph_pictures: Vec::new(),
            ui_files: crate::ui::UiFilesHome::new(asset_sources.clone(), watcher.clone()),
            asset_sources,
            watcher,
            loaded_textures: AssetCache::default(),
            packed_tilesets: Default::default(),
            aseprite: Default::default(),
            imports: Default::default(),
            clip_files,
            sprite_events: Vec::new(),
            resized: Default::default(),
            loaded_fonts: AssetCache::default(),
            texture_names,
            sprite_material_names,
            #[cfg(feature = "3d")]
            mesh_names,
            #[cfg(feature = "3d")]
            material_names,
            font_names,
            renderer: None,
            gpu_lost: None,
            material_files: Default::default(),
            stand_ins: Default::default(),
            sprites: Default::default(),
            texts2d: Default::default(),
            post2d: Default::default(),
            effects2d: Default::default(),
            masks: Default::default(),
            masked: Vec::new(),
            lights2d: Default::default(),
            seen2d: Default::default(),
            backdrops: Default::default(),
            declared: Default::default(),
            shader_statuses: Vec::new(),
            screenshots: Vec::new(),
            #[cfg(feature = "3d")]
            frame_generation: false,
            draw_list: DrawList::default(),
            ui_list: DrawList::default(),
            cameras2d: Vec::new(),
            clear_color: Color::PONKO_DARK,
            hdr_output: crate::render::HdrOutput::default(),
            text: Text::new(),
            selection_scratch: Vec::new(),
            glyph_scratch: Vec::new(),
            letters: Default::default(),
            font_pages: Vec::new(),
            scale_factor: 1.0,
            white: None,
            circle: None,
            rings: Default::default(),
            #[cfg(test)]
            ring_uploads: None,
            #[cfg(feature = "3d")]
            assets3d: Default::default(),
            #[cfg(feature = "3d")]
            files3d: Default::default(),
            #[cfg(feature = "3d")]
            instance_cells: Default::default(),
            // The main view's frame looks only at the models that changed:
            // the game loop keeps the removal logs it reads.
            #[cfg(feature = "3d")]
            world_origin: crate::origin::WorldOrigin::default(),
            #[cfg(feature = "3d")]
            camera_relative: false,
            #[cfg(feature = "3d")]
            frame3d: {
                let mut frame = crate::three::Frame3D::default();
                frame.follow_changes(true);
                frame
            },
            #[cfg(feature = "3d")]
            icons: Vec::new(),
            #[cfg(feature = "3d")]
            autotune: None,
            #[cfg(feature = "3d")]
            auto_quality: None,
            #[cfg(feature = "compressed-textures")]
            compressed: Default::default(),
            #[cfg(feature = "3d")]
            texture_mip_limit: 0,
            vsync: true,
            adaptive_vsync: false,
            frame_limit: None,
            background_frame_limit: None,
        }
    }

    /// Lays `text` out in `params`' font and size, as
    /// [`draw_text_ex`](Self::draw_text_ex) draws it, appending its glyphs
    /// and the shapes under them (its shadow, outline or halo)
    /// to `out` (missing ones go into the atlas) for
    /// [`push_glyphs`](Self::push_glyphs) to draw wherever the text goes.
    /// Headless, it only measures. Returns the size, as
    /// [`measure_text_ex`](Self::measure_text_ex) does: an italic text's is
    /// the upright text's, and what is under the letters doesn't count.
    pub(crate) fn lay_out_glyphs(&mut self, text: &str, params: TextParams, out: &mut Vec<GlyphQuad>) -> Vec2 {
        let TextParams {
            font,
            size,
            italic: slanted,
            ..
        } = params;
        let scale = self.scale_factor;
        if self.headless || text.is_empty() {
            return self.text.layout(text, font, size * scale, false) / scale;
        }
        if self.font_pages.is_empty()
            && let Some(renderer) = &self.renderer
        {
            self.text.set_max_page_side(renderer.max_texture_size());
        }
        let measured = self.text.layout_styled(text, font, size * scale, true, slanted) / scale;
        let start = out.len();
        if params.has_edges() {
            let hard = self.text.pixel_font(font, size * scale);
            for (i, under) in params.under(scale, hard).into_iter().enumerate() {
                let Some(under) = under else { continue };
                for k in 0..self.text.placed().len() {
                    let p = &self.text.placed()[k];
                    // The glyph's own top left corner; its edge is larger
                    // by the same on every side.
                    let (source, pos, own) = (p.source, p.pos, p.glyph);
                    let glyph = if under.edge.is_none() {
                        Some(own)
                    } else {
                        self.text.edge_glyph(source, size * scale, slanted, under.edge, hard)
                    };
                    if let Some(glyph) = glyph.filter(|g| g.at.is_some()) {
                        let pad = (glyph.size[0] as f32 - own.size[0] as f32) * 0.5;
                        out.push(GlyphQuad::unplaced(&glyph, pos - pad, 1 + i as u8));
                    }
                }
            }
        }
        out.extend(
            self.text
                .placed()
                .iter()
                .filter(|p| p.glyph.at.is_some())
                .map(|p| GlyphQuad::unplaced(&p.glyph, p.pos, 0)),
        );
        // A test rig draws from one stand-in page, with no renderer to make more.
        while self.font_pages.len() < self.text.atlas_pages() && (self.renderer.is_some() || self.font_pages.is_empty())
        {
            let side = self.text.page_side(self.font_pages.len());
            let page = self.make_texture(side, side, &vec![0; (side * side * 4) as usize]);
            self.font_pages.push(page);
        }
        if !self.text.uploads.is_empty()
            && let Some(renderer) = self.renderer.as_mut()
        {
            for (page, at, size, rgba) in self.text.uploads.drain(..) {
                renderer.update_texture_region(self.font_pages[page].id, at, size, &rgba);
            }
        }
        // The pages have their sizes now.
        for q in &mut out[start..] {
            let side = self.text.page_side(q.page.into()) as f32;
            let (at, size) = (Vec2::from(q.at), Vec2::from(q.size));
            q.uv = uv_region((at / side).into(), (size / side).into());
            q.size = (size / scale).into();
        }
        measured
    }

    /// Draws glyphs [`lay_out_glyphs`](Self::lay_out_glyphs) laid out, with
    /// their run's origin at `pos` (snapped to a physical pixel), in
    /// `params`' colors and depth (the rest is the layout's). A text of
    /// several runs draws the shapes under all of them first, or one run's
    /// shadow would fall on its neighbor's letters.
    pub(crate) fn push_glyphs(&mut self, quads: &[GlyphQuad], pos: Vec2, params: TextParams, part: TextPart) {
        if self.headless {
            return;
        }
        let scale = self.scale_factor;
        let under = if params.has_edges() {
            let hard = self.text.pixel_font(params.font, params.size * scale);
            params.under(scale, hard)
        } else {
            [None; 2]
        };
        // How each layer of the text is tinted and moved: its letters, then
        // what is under them.
        let layers = [
            (params.color.to_rgba8(), Vec2::ZERO),
            under[0].map_or(([0; 4], Vec2::ZERO), |u| (u.color.to_rgba8(), u.offset)),
            under[1].map_or(([0; 4], Vec2::ZERO), |u| (u.color.to_rgba8(), u.offset)),
        ]
        .map(|(color, offset)| (color, (offset * scale).round()));
        // Glyphs are rasterized for whole physical pixels and placed at
        // whole-pixel offsets from the run's origin; the origin goes on the
        // physical pixel grid too, or the linearly filtered atlas would
        // smear every glyph across two pixels.
        let origin = snap_to_pixels(pos, scale) * scale;
        for q in quads {
            if !part.has(q.layer) {
                continue;
            }
            let (color, offset) = layers[usize::from(q.layer)];
            // A top-left pivot. What is under the letters isn't marked as
            // one: a shadow stays as soft as it is.
            let pivot = if q.layer == 0 {
                crate::render::batch::LETTER
            } else {
                [0; 2]
            };
            let instance = SpriteInstance {
                pos: ((origin + q.pos + offset) / scale).into(),
                size: q.size,
                pivot,
                rotation: 0.0,
                color,
                uv: q.uv,
            };
            if let Some(page) = self.font_pages.get(usize::from(q.page)) {
                self.ui_list.push(page.id, params.z, instance);
            }
        }
    }

    /// Start of a frame: the glyph atlas starts over or gives pages back
    /// when it should ([`Text::begin_frame`]).
    pub(crate) fn begin_text_frame(&mut self) {
        self.text.begin_frame();
        for page in self
            .font_pages
            .split_off(self.font_pages.len().min(self.text.atlas_pages()))
        {
            self.free_made_texture(page);
        }
    }

    /// Frees a texture [`make_texture`](Self::make_texture) made.
    pub(crate) fn free_made_texture(&mut self, texture: Texture) {
        self.asset_ledger.textures.remove(&texture.id);
        self.asset_ledger
            .freed(crate::inventory::AssetClass::Texture, texture.id);
        if self.headless {
            self.headless_textures.release(texture.id);
        } else if let Some(renderer) = self.renderer.as_mut() {
            renderer.free_texture(texture.id);
        }
    }

    /// `pos`, in window pixels, moved to the nearest physical pixel.
    pub(crate) fn snap_to_pixels(&self, pos: Vec2) -> Vec2 {
        snap_to_pixels(pos, self.scale_factor)
    }

    /// Counts `texture` as the game's, sampled the way its textures are
    /// unless it says otherwise.
    pub(crate) fn add_game_texture(&mut self, texture: Texture) {
        self.textures_live.insert(texture.id);
        if self.default_filter == TextureFilter::Nearest {
            self.set_texture_filter(texture, TextureFilter::Nearest);
        }
    }

    /// The window-pixel spans that show bytes `lo..hi` of `text` selected
    /// (see [`Text::selection`]).
    pub(crate) fn selection_spans(
        &mut self,
        text: &str,
        font: Font,
        size: f32,
        lo: usize,
        hi: usize,
        out: &mut Vec<[f32; 2]>,
    ) {
        let scale = self.scale_factor;
        self.text.selection(text, font, size * scale, lo, hi, out);
        for span in out {
            *span = [span[0] / scale, span[1] / scale];
        }
    }

    /// Decodes a texture file's bytes and makes a game texture of it: a
    /// block-compressed one for KTX2 and DDS files the GPU samples (feature
    /// `compressed-textures`), RGBA8 otherwise. It is kept with no side
    /// above `limit`.
    pub(crate) fn texture_from_file(
        &mut self,
        bytes: &[u8],
        path: &str,
        what: &str,
        limit: Option<u32>,
    ) -> Result<Texture, crate::error::Error> {
        #[cfg(feature = "compressed-textures")]
        if let Some(decoded) = crate::compressed::decode(bytes, path, what, self.compressed_formats()) {
            return Ok(match decoded? {
                crate::compressed::Decoded::Rgba(image) => {
                    self.create_limited_texture((image.width, image.height), &image.rgba, limit)
                }
                crate::compressed::Decoded::Blocks(image) => self.create_limited_blocks(&image, limit),
            });
        }
        let image = assets::decode_image(bytes, path, what)?;
        Ok(self.create_limited_texture((image.width, image.height), &image.rgba, limit))
    }

    /// Hot reload of texture file `file` (asset `name`) into `texture`, at
    /// the size the image has now: that is what this returns. On an error
    /// the old image stays.
    pub(crate) fn reload_texture(
        &mut self,
        texture: Texture,
        file: &std::path::Path,
        name: &str,
    ) -> Result<Texture, String> {
        let settings = self.image_settings(name).map_err(String::from)?;
        let limit = settings.limit();
        #[cfg(feature = "compressed-textures")]
        let compressed = self.reload_compressed_texture(texture, file, name, limit);
        #[cfg(not(feature = "compressed-textures"))]
        let compressed: Option<Result<Texture, String>> = None;
        let texture = match compressed {
            Some(reloaded) => reloaded?,
            None => {
                let image = assets::load_image_at(file, name).map_err(|e| format!("could not reload {name}: {e}"))?;
                self.reload_pixels(texture, (image.width, image.height), &image.rgba, name, limit)?
            }
        };
        self.dress_texture(texture, &settings);
        Ok(texture)
    }

    /// Puts the `width` x `height` pixels of image `name` into `texture`.
    fn reload_pixels(
        &mut self,
        texture: Texture,
        (width, height): (u32, u32),
        rgba: &[u8],
        name: &str,
        limit: Option<u32>,
    ) -> Result<Texture, String> {
        let halvings = crate::render::block_format::halvings(width, height, limit);
        self.fits_gpu(width >> halvings, height >> halvings, name)?;
        let was = self.resized.now(texture);
        let texture = Texture::new(texture.id, width, height);
        if halvings > 0 {
            let (w, h, small) = crate::mip_limit::reduce(width, height, rgba, halvings);
            self.put_small_pixels(was, texture, (w, h), &small);
        } else {
            self.put_pixels(was, texture, rgba);
        }
        #[cfg(feature = "3d")]
        if let Some(sources) = self.files3d.bake_sources.as_mut() {
            sources.texture_made(texture.id, width, height, rgba);
        }
        Ok(texture)
    }

    /// An error if the GPU has no textures of `width` x `height`.
    fn fits_gpu(&self, width: u32, height: u32, name: &str) -> Result<(), String> {
        let Some(max) = self.renderer.as_ref().map(Renderer::max_texture_size) else {
            return Ok(());
        };
        if width <= max && height <= max {
            return Ok(());
        }
        Err(format!(
            "{name} is now {width} x {height}, larger than this GPU's maximum texture size ({max}); \
             the old image stays"
        ))
    }

    /// Notes that game texture `texture.id` has `texture`'s size from now
    /// on, wherever its size is kept.
    fn texture_resized(&mut self, texture: Texture) {
        self.resized.set(texture);
        self.texture_names.replace(|t| t.id == texture.id, texture);
        self.streaming.texture_resized(texture);
    }

    /// [`reload_texture`](Self::reload_texture) for a KTX2 or DDS file;
    /// `None` for any other file.
    #[cfg(feature = "compressed-textures")]
    fn reload_compressed_texture(
        &mut self,
        texture: Texture,
        file: &std::path::Path,
        name: &str,
        limit: Option<u32>,
    ) -> Option<Result<Texture, String>> {
        let bytes = assets::read(file).ok()?;
        let decoded = crate::compressed::decode(&bytes, name, &format!("\"{name}\""), self.compressed_formats())?;
        let decoded = match decoded {
            Ok(decoded) => decoded,
            Err(e) => return Some(Err(format!("could not reload {name}: {e}"))),
        };
        Some(match decoded {
            crate::compressed::Decoded::Rgba(image) => {
                self.reload_pixels(texture, (image.width, image.height), &image.rgba, name, limit)
            }
            crate::compressed::Decoded::Blocks(image) => {
                let full = (image.width, image.height);
                let small = image.first_within(limit).map(|level| image.starting_at_level(level));
                let limited = small.is_some();
                let image = small.unwrap_or(image);
                if let Err(e) = self.fits_gpu(image.width, image.height, name) {
                    return Some(Err(e));
                }
                let was = self.resized.now(texture);
                let texture = Texture::new(texture.id, full.0, full.1);
                if self.textures_live.contains(texture.id) {
                    if was.size() != texture.size() {
                        self.texture_resized(texture);
                    }
                    self.asset_ledger.textures.insert(texture.id, image.bytes());
                    self.compressed.insert(texture.id);
                    if limited {
                        self.limited.insert(texture.id);
                    } else {
                        self.limited.remove(&texture.id);
                    }
                    if !self.headless {
                        self.renderer().replace_compressed_texture(texture.id, &image);
                    }
                    self.streamed_texture_restored(texture.id);
                }
                Ok(texture)
            }
        })
    }

    /// The block-compressed formats textures can upload in: the GPU's, or
    /// every one headless (nothing is uploaded, so nothing is decoded).
    #[cfg(feature = "compressed-textures")]
    pub(crate) fn compressed_formats(&self) -> crate::compressed::GpuFormats {
        match &self.renderer {
            Some(renderer) if !self.headless => renderer.compressed_formats(),
            _ => crate::compressed::GpuFormats::ALL,
        }
    }

    /// [`make_texture`](Self::make_texture) for a block-compressed image
    /// (whole blocks, in a format the GPU samples).
    #[cfg(feature = "compressed-textures")]
    pub(crate) fn make_compressed_texture(&mut self, image: &crate::compressed::CompressedImage) -> Texture {
        let (width, height) = (image.width, image.height);
        let bytes = image.bytes();
        let id = if self.headless {
            self.headless_textures.make("texture")
        } else {
            let renderer = self.renderer();
            let max = renderer.max_texture_size();
            assert!(
                width <= max && height <= max,
                "ponko: {width} x {height} is larger than this GPU's maximum texture size ({max})"
            );
            renderer.create_compressed_texture(image)
        };
        self.asset_ledger.textures.insert(id, bytes);
        self.asset_ledger.made(crate::inventory::AssetClass::Texture, id);
        self.compressed.insert(id);
        Texture::new(id, width, height)
    }

    /// [`create_texture`](Self::create_texture) with its mip chain made by
    /// the caller (`chain`: the `width` × `height` RGBA pixels, then each
    /// level half as large, down to 1 × 1), so a 3D material showing it
    /// makes none on the GPU. For textures made many a
    /// frame (terrain tiles' colours).
    #[cfg(feature = "3d")]
    pub(crate) fn create_texture_with_mips(&mut self, width: u32, height: u32, chain: &[u8]) -> Texture {
        let full = width as usize * height as usize * 4;
        debug_assert_eq!(chain.len() as u64, crate::inventory::mip_chain_bytes(width, height, 4));
        let bytes = crate::inventory::mip_chain_bytes(width, height, 4);
        let texture = if self.headless {
            let id = self.headless_textures.make("texture");
            Texture::new(id, width, height)
        } else {
            let id = self.renderer().create_texture_with_mips(width, height, chain);
            Texture::new(id, width, height)
        };
        self.asset_ledger.textures.insert(texture.id, bytes);
        self.asset_ledger
            .made(crate::inventory::AssetClass::Texture, texture.id);
        self.textures_live.insert(texture.id);
        if let Some(sources) = self.files3d.bake_sources.as_mut() {
            sources.texture_made(texture.id, width, height, &chain[..full]);
        }
        texture
    }

    /// Replaces all of an engine texture's pixels (one from
    /// [`make_texture`](Self::make_texture), which the game's
    /// [`update_texture`](Self::update_texture) leaves alone as not the
    /// game's). `rgba` holds the texture's width x height pixels. Nothing to
    /// do headless.
    pub(crate) fn update_engine_texture(&mut self, texture: Texture, rgba: &[u8]) {
        if self.headless || rgba.len() != texture.width() as usize * texture.height() as usize * 4 {
            return;
        }
        self.renderer()
            .update_texture(texture.id, texture.width(), texture.height(), rgba);
    }

    /// [`create_texture`](Self::create_texture) for the engine's own
    /// textures (UI shapes, glyph atlases): not the game's to free, and not
    /// counted by [`live_counts`](crate::ctx::Ctx::live_counts).
    pub(crate) fn make_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> Texture {
        assert!(
            width > 0 && height > 0,
            "ponko: texture size must not be zero (got {width} x {height})"
        );
        let expected = width as usize * height as usize * 4;
        assert_eq!(
            rgba.len(),
            expected,
            "ponko: a {width} x {height} texture needs {expected} bytes of RGBA, got {}",
            rgba.len()
        );
        let bytes = crate::inventory::rgba8_bytes(width, height);
        if self.headless {
            // No GPU: a handle that remembers its size, so game logic still works.
            let id = self.headless_textures.make("texture");
            self.asset_ledger.textures.insert(id, bytes);
            self.asset_ledger.made(crate::inventory::AssetClass::Texture, id);
            return Texture::new(id, width, height);
        }
        let renderer = self.renderer();
        let max = renderer.max_texture_size();
        assert!(
            width <= max && height <= max,
            "ponko: {width} x {height} is larger than this GPU's maximum texture size ({max})"
        );
        let id = renderer.create_texture(width, height, rgba);
        self.asset_ledger.textures.insert(id, bytes);
        self.asset_ledger.made(crate::inventory::AssetClass::Texture, id);
        Texture::new(id, width, height)
    }

    /// Frees game texture `id` (see [`Ctx::free`]): what still shows it
    /// sees the renderer's white stand-in.
    pub(crate) fn free_texture_id(&mut self, id: u32) {
        if !self.textures_live.remove(id) {
            return;
        }
        self.nearest.remove(&id);
        self.filter_said.remove(&id);
        self.repeating.remove(&id);
        self.limited.remove(&id);
        self.asset_ledger.textures.remove(&id);
        self.asset_ledger.freed(crate::inventory::AssetClass::Texture, id);
        #[cfg(feature = "compressed-textures")]
        self.compressed.remove(&id);
        #[cfg(feature = "3d")]
        self.asset_ledger.freed(crate::inventory::AssetClass::RenderTarget, id);
        self.forget_streamed_texture_id(id);
        self.loaded_textures.release(&[AssetKind::Texture], |t| t.id == id);
        self.packed_tilesets.retain(|_, t| t.id != id);
        self.watcher
            .forget(|a| matches!(a, Asset::Texture(t) | Asset::PackedTileset(t, _) if t.id == id));
        self.texture_names.remove(id);
        self.resized.forget(id);
        self.lights2d
            .normal_maps
            .retain(|&texture, map| texture != id && map.id != id);
        #[cfg(feature = "3d")]
        {
            self.assets3d.render_targets.retain(|t| t.id != id);
            self.files3d.shared_images.retain(|_, t| t.id != id);
        }
        // The slot goes to the next texture made, under a new id.
        if self.headless {
            self.headless_textures.release(id);
        } else if let Some(renderer) = self.renderer.as_mut() {
            renderer.free_texture(id);
        }
    }

    /// Frees game font `id` (see [`Ctx::free`]); never the built-in one.
    pub(crate) fn free_font_id(&mut self, id: u32) {
        if !self.text.free_font(Font(id)) {
            return;
        }
        self.loaded_fonts.release(&[AssetKind::Font], |f| f.0 == id);
        self.font_names.remove(id);
        self.watcher.forget(|a| matches!(a, Asset::Font(f) if *f == id));
    }

    /// Puts a video frame's planes into `texture` (a live RGBA texture of
    /// their size, made by `create_texture` and never streamed or
    /// compressed), converted to RGBA on the GPU. Nothing to do headless.
    #[cfg(all(feature = "video", not(target_arch = "wasm32")))]
    pub(crate) fn update_texture_yuv(&mut self, texture: Texture, planes: &crate::video::yuv::Planes<'_>) {
        if self.headless || !self.textures_live.contains(texture.id) {
            return;
        }
        self.renderer().update_texture_yuv(texture.id, planes);
    }

    /// Writes checked pixels into `texture` (see [`update_texture`](Self::update_texture)).
    fn write_texture_pixels(&mut self, texture: Texture, rgba: &[u8]) {
        self.put_pixels(self.resized.now(texture), texture, rgba);
    }

    /// Writes `rgba` into `texture`, which had `was`'s size until now and
    /// has its own from now on.
    pub(crate) fn put_pixels(&mut self, was: Texture, texture: Texture, rgba: &[u8]) {
        let (w, h) = (texture.width(), texture.height());
        // A freed texture (or `Texture::NONE`) has no pixels of its own.
        if !self.textures_live.contains(texture.id) {
            return;
        }
        // A block-compressed texture takes pixels by becoming RGBA8.
        #[cfg(feature = "compressed-textures")]
        if self.compressed.remove(&texture.id) {
            self.asset_ledger
                .textures
                .insert(texture.id, crate::inventory::rgba8_bytes(w, h));
        }
        // A new size, or a streamed texture at less than full resolution
        // (back to full): a new image on the GPU.
        let resized = was.size() != texture.size();
        if resized {
            self.texture_resized(texture);
        }
        if resized || self.is_reduced(texture.id) {
            self.limited.remove(&texture.id);
            self.asset_ledger
                .textures
                .insert(texture.id, crate::inventory::rgba8_bytes(w, h));
            if !self.headless {
                self.renderer().replace_texture(texture.id, w, h, rgba);
            }
            self.streamed_texture_restored(texture.id);
            return;
        }
        if self.headless {
            return;
        }
        self.renderer().update_texture(texture.id, w, h, rgba);
    }

    /// [`put_pixels`](Self::put_pixels) of an image that is kept smaller on
    /// the GPU than `texture` says: at `w` x `h`.
    fn put_small_pixels(&mut self, was: Texture, texture: Texture, (w, h): (u32, u32), rgba: &[u8]) {
        if !self.textures_live.contains(texture.id) {
            return;
        }
        #[cfg(feature = "compressed-textures")]
        self.compressed.remove(&texture.id);
        if was.size() != texture.size() {
            self.texture_resized(texture);
        }
        self.limited.insert(texture.id);
        self.asset_ledger
            .textures
            .insert(texture.id, crate::inventory::rgba8_bytes(w, h));
        if !self.headless {
            self.renderer().replace_texture(texture.id, w, h, rgba);
        }
        self.streamed_texture_restored(texture.id);
    }

    /// Whether a picture of the next frame was asked for.
    #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
    pub(crate) fn screenshot_waits(&self) -> bool {
        !self.screenshots.is_empty()
    }

    pub(crate) fn queue_screenshot(
        &mut self,
        path: PathBuf,
        max_size: u32,
        reply: Option<Sender<Result<Value, String>>>,
    ) {
        self.screenshots.push(ScreenshotRequest {
            path,
            max_size,
            reply,
            claimed: None,
        });
    }

    /// [`queue_screenshot`](Self::queue_screenshot) into a file the control
    /// endpoint claimed.
    pub(crate) fn queue_claimed_screenshot(
        &mut self,
        claimed: crate::control::ClaimedFile,
        max_size: u32,
        reply: Sender<Result<Value, String>>,
    ) {
        self.screenshots.push(ScreenshotRequest {
            path: claimed.path.clone(),
            max_size,
            reply: Some(reply),
            claimed: Some(claimed),
        });
    }

    pub(crate) fn renderer(&mut self) -> &mut Renderer {
        self.renderer
            .as_mut()
            .expect("ponko: textures can only be created once the game is running (in setup or update)")
    }

    /// Engine side: forget queued draws (headless runs never render).
    pub(crate) fn discard_draws(&mut self) {
        self.draw_list.clear();
        self.ui_list.clear();
    }

    // ----------------------------------------------------------------- shapes

    /// For offscreen test rigs that draw `ui_list` themselves, with no
    /// renderer: gives shapes and text their textures (ids 0 and 1), so
    /// drawing them works. The rig uploads `text.uploads` into the second.
    /// `ponko_bench` draws text with them too.
    #[cfg(any(test, feature = "bench-internals"))]
    pub(crate) fn stand_in_textures(&mut self) {
        self.white = Some(crate::texture::Texture::new(0, 1, 1));
        self.font_pages = vec![crate::texture::Texture::new(1, Text::ATLAS_SIZE, Text::ATLAS_SIZE)];
        self.circle = Some(crate::texture::Texture::new(2, CIRCLE, CIRCLE));
    }

    /// The pixels of the circle texture (id 2 of [`Self::stand_in_textures`]),
    /// for a test rig to upload: a white disc with a one-pixel soft edge,
    /// `side` pixels square.
    #[cfg(all(test, feature = "window", feature = "3d"))]
    pub(crate) fn circle_pixels() -> (u32, Vec<u8>) {
        (CIRCLE, circle_rgba())
    }

    pub(crate) fn white_texture(&mut self) -> crate::texture::Texture {
        if let Some(t) = self.white {
            return t;
        }
        let t = self.make_texture(1, 1, &[255; 4]);
        self.white = Some(t);
        t
    }

    fn circle_texture(&mut self) -> crate::texture::Texture {
        if let Some(t) = self.circle {
            return t;
        }
        let t = self.make_texture(CIRCLE, CIRCLE, &circle_rgba());
        self.circle = Some(t);
        t
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_shape(
        &mut self,
        layer: Layer,
        texture: u32,
        pos: Vec2,
        size: Vec2,
        rotation: f32,
        pivot: Vec2,
        color: Color,
        z: f32,
    ) {
        let instance = SpriteInstance::new(pos.into(), size.into(), pivot.into(), rotation, color.to_rgba8());
        match layer {
            Layer::World => self.draw_list.push(texture, z, instance),
            Layer::Screen => self.ui_list.push(texture, z, instance),
        }
    }

    /// A filled screen-space rectangle (UI building block).
    pub(crate) fn ui_fill(&mut self, rect: Rect, color: Color, z: f32) {
        // A clear fill (a label's background) changes no pixel: pushing it
        // would cost a sprite, and a draw call where it splits a batch.
        if color.to_rgba8()[3] == 0 {
            return;
        }
        let white = self.white_texture().id;
        self.queue_shape(Layer::Screen, white, rect.min, rect.size(), 0.0, Vec2::ZERO, color, z);
    }

    /// A filled screen-space rectangle with corners `radius` round (one
    /// radius, or one for each corner): quarters of the circle texture in the
    /// corners, its opaque middle stretched between them. A corner below half
    /// a pixel is square.
    pub(crate) fn ui_fill_rounded(
        &mut self,
        rect: Rect,
        color: Color,
        z: f32,
        radius: impl Into<crate::ui::UiCorners>,
    ) {
        let size = rect.size();
        let r = radius.into().fitted(size);
        if r.iter().all(|&r| r == 0.0) || size.cmple(Vec2::ZERO).any() || color.to_rgba8()[3] == 0 {
            self.ui_fill(rect, color, z);
            return;
        }
        let circle = self.circle_texture().id;
        let rgba = color.to_rgba8();
        let mut part = |x: f32, y: f32, w: f32, h: f32, uv: [f32; 2], uv_size: f32| {
            if w > 0.0 && h > 0.0 {
                self.ui_list.push(
                    circle,
                    z,
                    SpriteInstance::new((rect.min + Vec2::new(x, y)).into(), [w, h], [0.0, 0.0], 0.0, rgba)
                        .with_uv(crate::render::batch::uv_region(uv, [uv_size, uv_size])),
                );
            }
        };
        let [tl, tr, br, bl] = r;
        let (w, h) = (size.x, size.y);
        let (left, right) = (tl.max(bl), tr.max(br));
        let middle = [0.5, 0.5];
        part(0.0, 0.0, tl, tl, [0.0, 0.0], 0.5);
        part(w - tr, 0.0, tr, tr, [0.5, 0.0], 0.5);
        part(w - br, h - br, br, br, [0.5, 0.5], 0.5);
        part(0.0, h - bl, bl, bl, [0.0, 0.5], 0.5);
        // Between the corners of the left side, the middle, the right side.
        // Where two corners differ, the smaller one's row is filled up.
        part(tl, 0.0, left - tl, tl, middle, 0.0);
        part(bl, h - bl, left - bl, bl, middle, 0.0);
        part(0.0, tl, left, h - tl - bl, middle, 0.0);
        part(left, 0.0, w - left - right, h, middle, 0.0);
        part(w - right, 0.0, right - tr, tr, middle, 0.0);
        part(w - right, h - br, right - br, br, middle, 0.0);
        part(w - right, tr, right, h - tr - br, middle, 0.0);
    }

    /// The outline of a screen-space rectangle, `width` thick inside it, with
    /// corners `radius` round: for borders of see-through boxes, where a
    /// smaller box over a full one would show.
    pub(crate) fn ui_ring(
        &mut self,
        rect: Rect,
        color: Color,
        z: f32,
        radius: impl Into<crate::ui::UiCorners>,
        width: f32,
    ) {
        let size = rect.size();
        if width <= 0.0 || size.cmple(Vec2::ZERO).any() || color.to_rgba8()[3] == 0 {
            return;
        }
        let [tl, tr, br, bl] = radius.into().fitted(size);
        let (min, max, w) = (rect.min, rect.max, width);
        // Between the corners: straight strips.
        self.ui_fill(Rect::new(min.x + tl, min.y, size.x - tl - tr, w), color, z);
        self.ui_fill(Rect::new(min.x + bl, max.y - w, size.x - bl - br, w), color, z);
        let (top, bottom) = (tl.max(w), bl.max(w));
        self.ui_fill(Rect::new(min.x, min.y + top, w, size.y - top - bottom), color, z);
        let (top, bottom) = (tr.max(w), br.max(w));
        self.ui_fill(Rect::new(max.x - w, min.y + top, w, size.y - top - bottom), color, z);
        for (r, at, uv) in [
            (tl, min, [0.0, 0.0]),
            (tr, vec2(max.x - tr, min.y), [0.5, 0.0]),
            (bl, vec2(min.x, max.y - bl), [0.0, 0.5]),
            (br, max - Vec2::splat(br), [0.5, 0.5]),
        ] {
            if r == 0.0 {
                continue;
            }
            let ring = self.ring_texture(r, w).id;
            self.ui_list.push(
                ring,
                z,
                SpriteInstance::new(at.into(), [r, r], [0.0, 0.0], 0.0, color.to_rgba8())
                    .with_uv(crate::render::batch::uv_region(uv, [0.5, 0.5])),
            );
        }
    }

    /// A white ring of this outer radius and width, in window pixels: made
    /// once for each pair, in half physical pixels.
    fn ring_texture(&mut self, radius: f32, width: f32) -> crate::texture::Texture {
        let half = |v: f32| (v * self.scale_factor * 2.0).round().clamp(1.0, 1024.0) as u16;
        let key = (half(radius), half(width));
        if let Some(&t) = self.rings.get(&key) {
            return t;
        }
        #[cfg(any(test, feature = "bench-internals"))]
        if let (Some(white), Some(circle)) = (self.white, self.circle)
            && (white.id, circle.id) == (0, 2)
        {
            #[cfg(test)]
            if self.ring_uploads.is_some() {
                let (side, rgba) = ring_rgba(key);
                let ring = Texture::new(self.headless_textures.make("texture"), side, side);
                self.ring_uploads.get_or_insert_default().push((ring, rgba));
                self.rings.insert(key, ring);
                return ring;
            }
            // A rig with stand-in textures has no place for another one.
            return circle;
        }
        let (side, rgba) = ring_rgba(key);
        let t = self.make_texture(side, side, &rgba);
        self.rings.insert(key, t);
        t
    }

    /// A screen-space line from `a` to `b`, `width` thick (UI building
    /// block): one quad of the white texture, turned along the line.
    pub(crate) fn ui_line(&mut self, a: Vec2, b: Vec2, width: f32, color: Color, z: f32) {
        let d = b - a;
        let length = d.length();
        if length <= f32::EPSILON || width <= 0.0 {
            return;
        }
        let white = self.white_texture().id;
        self.queue_shape(
            Layer::Screen,
            white,
            (a + b) * 0.5,
            Vec2::new(length, width),
            d.y.atan2(d.x),
            Vec2::splat(0.5),
            color,
            z,
        );
    }

    /// A filled screen-space circle (UI building block).
    pub(crate) fn ui_circle(&mut self, center: Vec2, radius: f32, color: Color, z: f32) {
        if radius <= 0.0 {
            return;
        }
        let circle = self.circle_texture().id;
        self.queue_shape(
            Layer::Screen,
            circle,
            center,
            Vec2::splat(radius * 2.0),
            0.0,
            Vec2::splat(0.5),
            color,
            z,
        );
    }
}

/// A white ring's pixels, square: its outer radius and width in half pixels.
fn ring_rgba((radius, width): (u16, u16)) -> (u32, Vec<u8>) {
    let (r, w) = (f32::from(radius) * 0.5, f32::from(width) * 0.5);
    let side = (r * 2.0).ceil().max(2.0) as u32;
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    let middle = Vec2::splat(side as f32 * 0.5);
    for y in 0..side {
        for x in 0..side {
            let d = (vec2(x as f32 + 0.5, y as f32 + 0.5) - middle).length();
            let inside = |r: f32| (r - d + 0.5).clamp(0.0, 1.0);
            let alpha = inside(r) - if r > w { inside(r - w) } else { 0.0 };
            rgba.extend_from_slice(&[255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
    (side, rgba)
}

/// The circle texture's pixels: a white disc with one pixel of
/// antialiasing, `CIRCLE` pixels square.
fn circle_rgba() -> Vec<u8> {
    let r = CIRCLE as f32 / 2.0;
    let mut rgba = Vec::with_capacity((CIRCLE * CIRCLE * 4) as usize);
    for y in 0..CIRCLE {
        for x in 0..CIRCLE {
            let d = Vec2::new(x as f32 + 0.5 - r, y as f32 + 0.5 - r).length();
            let alpha = (r - d).clamp(0.0, 1.0); // one pixel of antialiasing
            rgba.extend_from_slice(&[255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
    rgba
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn push_sprite(
    draw_list: &mut DrawList,
    resized: &crate::texture::Resized,
    texture: Texture,
    pos: Vec2,
    scale: Vec2,
    rotation: f32,
    z: f32,
    pivot: Vec2,
    color: [u8; 4],
    region_px: Option<Rect>,
    style: u32,
) {
    let (size, uv) = region(resized, texture, region_px);
    let size = size * resized.look(texture).scale;
    let pivot = resized.pivot(texture, pivot);
    draw_list.push_styled(
        texture.id,
        style,
        z,
        SpriteInstance::new(pos.into(), (size * scale).into(), pivot.into(), rotation, color).with_uv(uv),
    );
}

/// One glyph of laid-out text ([`Graphics::lay_out_glyphs`]): where it sits
/// from its run's origin, in whole physical pixels, how big it is, and
/// where it is in the glyph atlas. Kept, text is drawn again anywhere at
/// the same size and scale factor without laying it out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GlyphQuad {
    /// From the run's origin, in physical pixels.
    pub(crate) pos: Vec2,
    /// In window pixels.
    pub(crate) size: [f32; 2],
    pub(crate) uv: [u16; 4],
    /// The atlas page it is on.
    pub(crate) page: u16,
    /// Where on it, in pixels.
    pub(crate) at: [f32; 2],
    /// 0: a letter; 1 and 2: a shape under one, in the order of
    /// [`TextParams::under`].
    pub(crate) layer: u8,
}

impl GlyphQuad {
    /// `glyph` at `pos`, its size in atlas pixels and its `uv` not known yet.
    fn unplaced(glyph: &crate::text::Glyph, pos: Vec2, layer: u8) -> Self {
        Self {
            pos,
            size: glyph.size.map(|v| v as f32),
            uv: [0; 4],
            page: glyph.page,
            at: glyph.at.unwrap_or_default().map(|v| v as f32),
            layer,
        }
    }
}

/// Which of a laid out text's quads to draw ([`Graphics::push_glyphs`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextPart {
    All,
    /// Its shadow, outline or halo.
    Under,
    Letters,
}

impl TextPart {
    pub(crate) const BOTH: [Self; 2] = [Self::Under, Self::Letters];

    fn has(self, layer: u8) -> bool {
        match self {
            Self::All => true,
            Self::Under => layer != 0,
            Self::Letters => layer == 0,
        }
    }
}

/// `pos`, in window pixels, moved to the nearest of the physical pixels
/// there are `scale` of per window pixel.
fn snap_to_pixels(pos: Vec2, scale: f32) -> Vec2 {
    (pos * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::{Vec2, vec2};
    use crate::ctx::Ctx;
    use crate::text::TextParams;

    /// Every glyph quad `draw_text_ex` makes for `text` at `pos`, as its
    /// top-left corner in physical pixels.
    fn glyph_origins(scale: f32, text: &str, pos: Vec2) -> Vec<Vec2> {
        glyph_origins_shaped(scale, text, pos, crate::text::TextShaping::Auto)
    }

    fn glyph_origins_shaped(scale: f32, text: &str, pos: Vec2, shaping: crate::text::TextShaping) -> Vec<Vec2> {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(320.0, 240.0));
        ctx.gfx.stand_in_textures();
        ctx.gfx.set_text_shaping(shaping);
        ctx.set_scale_factor(scale);
        let params = TextParams::default().with_size(16.0);
        ctx.gfx.draw_text_ex(text, pos, params);
        let (sprites, _) = ctx.gfx.ui_list.finish();
        sprites.iter().map(|s| Vec2::from(s.pos) * scale).collect()
    }

    fn whole(v: Vec2) -> bool {
        (v - v.round()).abs().max_element() < 1e-3
    }

    const FRACTIONS: [f32; 3] = [0.25, 0.5, 0.75];

    #[test]
    fn glyph_sprites_are_top_left_pivoted_sprites() {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(320.0, 240.0));
        ctx.gfx.stand_in_textures();
        ctx.set_scale_factor(1.5);
        ctx.gfx
            .draw_text_ex("Glyphs", vec2(10.3, 20.6), TextParams::default().with_size(16.0));
        let (sprites, _) = ctx.gfx.ui_list.finish();
        assert!(sprites.len() >= 5, "{} glyphs", sprites.len());
        for s in sprites {
            let mut made =
                crate::render::batch::SpriteInstance::new(s.pos, s.size, [0.0, 0.0], 0.0, s.color).with_uv(s.uv);
            // The white letters are marked for the shader, their dark halo isn't.
            if s.color[0] == 255 {
                made.pivot = crate::render::batch::LETTER;
            }
            assert_eq!(*s, made, "as SpriteInstance::new makes it");
        }
    }

    #[test]
    fn glyphs_land_on_whole_physical_pixels_at_fractional_positions() {
        for scale in [1.0, 2.0, 1.5] {
            for f in FRACTIONS {
                let pos = vec2(10.0 + f, 20.0 + f);
                let origins = glyph_origins(scale, "Hi, World!", pos);
                assert!(origins.len() >= 8, "{} glyphs drawn", origins.len());
                for o in origins {
                    assert!(whole(o), "glyph at {o} physical pixels (scale {scale}, pos {pos})");
                }
            }
        }
    }

    #[cfg(feature = "text-shaping")]
    #[test]
    fn shaped_glyphs_land_on_whole_physical_pixels_too() {
        for scale in [1.0, 2.0] {
            for f in FRACTIONS {
                let pos = vec2(10.0 + f, 20.0 + f);
                let origins = glyph_origins_shaped(scale, "Hi, World!", pos, crate::text::TextShaping::Always);
                assert!(origins.len() >= 8, "{} glyphs drawn", origins.len());
                for o in origins {
                    assert!(
                        whole(o),
                        "shaped glyph at {o} physical pixels (scale {scale}, pos {pos})"
                    );
                }
            }
        }
    }

    #[test]
    fn unsnapped_origins_fall_between_physical_pixels() {
        // The negative control: the old placement, `pos + offset / scale`
        // with the offsets `Text::layout` gives, puts every glyph between
        // pixels at these positions, so the test above would catch it.
        for scale in [1.0f32, 2.0] {
            for f in FRACTIONS {
                if (f * scale).fract() == 0.0 {
                    continue; // x.5 at scale 2 is a whole physical pixel.
                }
                let pos = vec2(10.0 + f, 20.0 + f);
                let snapped = super::snap_to_pixels(pos, scale);
                for o in glyph_origins(scale, "Hi, World!", pos) {
                    let old = o + (pos - snapped) * scale;
                    assert!(!whole(old), "old origin {old} is whole (scale {scale}, pos {pos})");
                }
            }
        }
    }

    #[test]
    fn a_label_looks_the_same_wherever_it_sits() {
        // Relative to its first glyph, every glyph of a run is in the same
        // physical pixel at every fractional position.
        for scale in [1.0, 2.0] {
            let relative = |pos| {
                let origins = glyph_origins(scale, "Wave 12", pos);
                origins.iter().map(|o| *o - origins[0]).collect::<Vec<_>>()
            };
            let at_whole = relative(vec2(40.0, 30.0));
            for f in FRACTIONS {
                assert_eq!(
                    relative(vec2(40.0 + f, 30.0 + f)),
                    at_whole,
                    "scale {scale}, offset {f}"
                );
            }
        }
    }
}
