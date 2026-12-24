//! A HUD over a game, drawn offscreen (issue #796): a game scene (a sky, a
//! ground band and a red square for the player) goes through the sprite
//! pipeline and pass the window uses, then the retained UI is drawn over it
//! in a second pass, as the window does, and the picture is read back.
//!
//! What must hold: the guide's HUD (a full-window root with a label, shown
//! with `show_hud`) leaves the game visible around its label. The negative
//! controls: the same root given the theme's panel color explicitly, and the
//! same root pushed as a screen, both cover the game with the panel. A
//! smaller HUD root (a box in a corner) keeps its panel too. Skips without a
//! GPU (a skip is not a pass).
use crate::render::shader_code::ShaderDevice as _;
use glam::vec2;

use super::batch::SpriteInstance;
use super::gpu::{GpuTexture, Renderer, SpritePass, sprite_pipeline};
use super::render_test_support::{Image, TestGpu, gpu, keep_image, target, white_textures};
use crate::camera::Rect;
use crate::color::Color;
use crate::ctx::Ctx;
use crate::text::Text;
use crate::ui::{Ui, UiId, UiLayout, UiTheme};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const SIZE: (u32, u32) = (320, 180);
const SKY: Color = Color::rgb(0.35, 0.6, 0.95);
const GROUND: Color = Color::rgb(0.2, 0.7, 0.25);
const PLAYER: Color = Color::rgb(0.95, 0.1, 0.1);
/// The player's square, in pixels.
const PLAYER_AT: (u32, u32, u32) = (150, 100, 24);

/// The engine's theme with a panel nothing shows through, so a pixel of it has
/// one color whatever is behind, and square corners: the rig has no texture
/// for round ones.
fn theme() -> UiTheme {
    let theme = UiTheme::default();
    UiTheme {
        panel: theme.panel.with_alpha(1.0),
        radius: 0.0,
        ..theme
    }
}

/// The window's sprite drawing, offscreen, with the glyph atlas as
/// texture 1.
struct Rig {
    gpu: TestGpu,
    pipeline: wgpu::RenderPipeline,
    camera_layout: wgpu::BindGroupLayout,
    textures: Vec<GpuTexture>,
}

impl Rig {
    fn new() -> Option<Self> {
        let gpu = gpu()?;
        let (device, queue) = (&gpu.device, &gpu.queue);
        let (texture_layout, _white, mut textures) = white_textures(device, queue);
        let camera_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&camera_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let shader =
            device.create_shader_module(wgpu::include_wgsl!("../../crates/ponko_render/src/render/sprite.wgsl"));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let side = Text::ATLAS_SIZE;
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = atlas.create_view(&Default::default());
        textures.push(GpuTexture {
            bind_group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &texture_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            }),
            texture: atlas,
            nearest: false,
            mips: None,
        });
        Some(Self {
            pipeline: sprite_pipeline(device, &layout, &shader, FORMAT),
            camera_layout,
            textures,
            gpu,
        })
    }

    /// The game's frame, then the UI `build` makes drawn over it, and the
    /// fill the root `build` returns is drawn with.
    fn draw(&self, build: impl FnOnce(&mut Ui) -> UiId) -> (Image, Color) {
        let size = vec2(SIZE.0 as f32, SIZE.1 as f32);
        // The scene, drawn with the same sprites a game's world is.
        let mut scene = Ctx::new(1.0 / 60.0, size);
        scene.gfx.stand_in_textures();
        scene.gfx.ui_fill(Rect::new(0.0, 120.0, size.x, 60.0), GROUND, 1.0);
        let (x, y, s) = PLAYER_AT;
        scene
            .gfx
            .ui_fill(Rect::new(x as f32, y as f32, s as f32, s as f32), PLAYER, 2.0);
        // The HUD.
        let mut ctx = Ctx::new(1.0 / 60.0, size);
        ctx.gfx.stand_in_textures();
        ctx.ui.set_theme(theme());
        let root = build(&mut ctx.ui);
        ctx.ui.layout(size);
        ctx.draw_retained_ui();
        let fill = ctx.ui.shown_fill(root).expect("a live root");

        let output = target(&self.gpu.device, SIZE, FORMAT);
        let view = output.create_view(&Default::default());
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.pass(&mut encoder, &view, &mut scene, Some(SKY));
        self.pass(&mut encoder, &view, &mut ctx, None);
        self.gpu.queue.submit([encoder.finish()]);
        let image = Image::read(&self.gpu.device, &self.gpu.queue, &output);
        keep_image(&image);
        (image, fill)
    }

    /// One sprite pass of what `ctx` put in its UI list; `clear` starts
    /// the picture, `None` draws over it.
    fn pass(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, ctx: &mut Ctx, clear: Option<Color>) {
        use wgpu::util::DeviceExt;
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        for (_, at, size, rgba) in ctx.gfx.text.uploads.drain(..) {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.textures[1].texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: at[0],
                        y: at[1],
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * size[0]),
                    rows_per_image: Some(size[1]),
                },
                wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
            );
        }
        let (sprites, batches) = ctx.gfx.ui_list.finish();
        assert!(!sprites.is_empty(), "nothing was drawn");
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice::<SpriteInstance, u8>(sprites),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(
                &crate::render::screen_projection(vec2(SIZE.0 as f32, SIZE.1 as f32)).to_cols_array(),
            ),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let camera = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        Renderer::sprite_pass(
            encoder,
            view,
            clear,
            None,
            &SpritePass {
                viewport: [SIZE.0, SIZE.1],
                scale: 1.0,
                pipeline: &self.pipeline,
                instances: &instances,
                textures: &self.textures,
                layers: &[(&camera, batches, 0)],
            },
        );
    }
}

/// `color` (sRGB, as games give it) in the sRGB target's bytes.
fn bytes(color: Color) -> [u8; 3] {
    let c = color.to_rgba8();
    [c[0], c[1], c[2]]
}

/// Whether pixel `p` is `color`, give or take a few levels.
fn is(p: [u8; 4], color: Color) -> bool {
    let want = bytes(color);
    (0..3).all(|i| p[i].abs_diff(want[i]) <= 6)
}

/// The fraction of the player's square, and of the sky and ground well
/// away from the HUD's label, that shows the game.
fn game_seen(image: &Image) -> f32 {
    let (x, y, s) = PLAYER_AT;
    let player = image.fraction(x + 2..x + s - 2, y + 2..y + s - 2, |p| is(p, PLAYER));
    let sky = image.fraction(200..300, 20..80, |p| is(p, SKY));
    let ground = image.fraction(20..300, 140..170, |p| is(p, GROUND));
    player.min(sky).min(ground)
}

/// The guide's HUD: a full-window root with one label.
fn guide_hud(ui: &mut Ui) -> UiId {
    let corner = ui.root().layout(UiLayout::fill().padding(16.0)).id();
    ui.label(corner, "Coins: 0");
    corner
}

#[test]
fn the_guides_hud_root_shows_the_game_behind_its_label() {
    let Some(rig) = Rig::new() else { return };
    let (image, fill) = rig.draw(|ui| {
        let hud = guide_hud(ui);
        ui.show_hud(hud);
        hud
    });
    let seen = game_seen(&image);
    assert!(seen > 0.99, "the player, sky and ground show around the HUD: {seen}");
    assert_eq!(fill.a, 0.0, "drawn with no background");
    // The label is drawn: bright text in the top left corner.
    let text = image.fraction(16..120, 16..40, |p| p[0] > 200 && p[1] > 200 && p[2] > 200);
    assert!(text > 0.02, "the label is drawn over the game: {text}");
}

#[test]
fn a_hud_root_given_the_themes_panel_or_pushed_as_a_screen_covers_the_game() {
    let Some(rig) = Rig::new() else { return };
    let panel = theme().panel;
    let (explicit, explicit_fill) = rig.draw(|ui| {
        let hud = guide_hud(ui);
        ui.set_paint(hud, ui.paint(hud).unwrap());
        ui.show_hud(hud);
        hud
    });
    let (screen, screen_fill) = rig.draw(|ui| {
        let menu = guide_hud(ui);
        ui.push_modeless(menu);
        menu
    });
    assert_eq!(explicit_fill, panel, "the theme's panel, set by hand");
    // A screen's root may hold the focus, and be drawn in the hover color.
    assert_eq!(screen_fill.a, 1.0, "a screen's panel is opaque");
    for (name, image, fill) in [("explicit panel", &explicit, panel), ("screen", &screen, screen_fill)] {
        assert!(game_seen(image) < 0.01, "{name}: the game is covered");
        let covered = image.fraction(200..300, 20..170, |p| is(p, fill));
        assert!(covered > 0.99, "{name}: by its panel: {covered}");
    }
}

#[test]
fn a_hud_root_smaller_than_the_window_keeps_its_panel_and_only_covers_its_box() {
    let Some(rig) = Rig::new() else { return };
    let panel = theme().panel;
    let (image, _) = rig.draw(|ui| {
        let corner = ui.root().layout(UiLayout::fixed(120.0, 60.0)).id();
        ui.label(corner, "Coins: 0");
        ui.show_hud(corner);
        corner
    });
    let boxed = image.fraction(4..116, 30..56, |p| is(p, panel));
    assert!(boxed > 0.95, "the box keeps the panel: {boxed}");
    let seen = game_seen(&image);
    assert!(seen > 0.99, "the game shows outside the box: {seen}");
}
