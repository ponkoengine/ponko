//! The retained UI drawn offscreen: the tree `examples/ui_panel.rs` builds
//! with the builders, layout presets and names gives the same pixels, state
//! by state, as the same tree made by hand with `add_child`, raw layout
//! styles and setters.
//!
//! The pictures are real: the example file itself is included, its
//! tree goes through the engine's UI drawing, and its sprites are drawn with
//! the sprite shader, pipeline and pass the window uses, into a texture read
//! back here. Only the window is missing. Skips without a GPU (a skip is not
//! a pass).
use super::batch::SpriteInstance;
use super::gpu::{GpuTexture, Renderer, SpritePass, sprite_pipeline};
use super::render_test_support::{Image, TestGpu, gpu, output_dir, target};
use crate::render::shader_code::ShaderDevice as _;
use crate::text::Text;
use crate::ui::Ui;
use crate::ui::UiEvent;
use crate::ui::UiInput;
use crate::{color::Color, ctx::Ctx, d3::UiPanel as UiPanel3D};
use glam::{Vec2, vec2};

#[allow(dead_code)]
#[path = "../../examples/ui_panel.rs"]
mod panel;

/// The example's tree made by hand.
mod by_hand {
    use crate::ui::unstable_taffy::prelude::*;
    #[allow(unused_imports)]
    use ponko::prelude::*;
    #[allow(unused_imports)]
    use ponko::ui::{Ui, UiEvent, UiId, UiInput, UiLayout, UiPaint, UiWidget};

    /// The terminal's tree; returns its button.
    pub fn panel(ui: &mut Ui) -> UiId {
        let root = ui.add(
            UiWidget::Panel,
            crate::ui::UiLayout::unstable_custom(Style {
                size: Size {
                    width: percent(1.0),
                    height: percent(1.0),
                },
                flex_direction: FlexDirection::Column,
                padding: crate::ui::unstable_taffy::Rect::length(28.0),
                ..Default::default()
            }),
        );
        let label = crate::ui::UiLayout::unstable_custom(Style::default());
        let price = ui.add_child(root, UiWidget::Label, label);
        ui.set_text(price, "Coffee: 2 coins");
        ui.set_paint(
            price,
            UiPaint {
                font_size: 44.0,
                ..ui.paint(price).expect("just added")
            },
        );
        let buy = ui.add_child(
            root,
            UiWidget::Button,
            crate::ui::UiLayout::unstable_custom(Style {
                position: Position::Absolute,
                inset: crate::ui::unstable_taffy::Rect {
                    left: length(140.0),
                    top: length(145.0),
                    right: auto(),
                    bottom: auto(),
                },
                size: Size {
                    width: length(320.0),
                    height: length(110.0),
                },
                ..Default::default()
            }),
        );
        ui.set_text(buy, "Buy");
        ui.set_paint(
            buy,
            UiPaint {
                font_size: 48.0,
                ..ui.paint(buy).expect("just added")
            },
        );
        ui.push_modeless(root);
        buy
    }
}

/// The window's sprite pipeline on a device with no window.
pub(super) struct Painter {
    pub(super) gpu: TestGpu,
    pipeline: wgpu::RenderPipeline,
    camera_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

impl Painter {
    /// `None` without a GPU.
    pub(super) fn new() -> Option<Self> {
        let gpu = gpu()?;
        let device = &gpu.device;
        let shader =
            device.create_shader_module(wgpu::include_wgsl!("../../crates/ponko_render/src/render/sprite.wgsl"));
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
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let texture_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&camera_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        // The window's sampler for sprites and text.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Some(Self {
            pipeline: sprite_pipeline(device, &layout, &shader, FORMAT),
            camera_layout,
            texture_layout,
            sampler,
            gpu,
        })
    }

    /// A texture of `side` x `side` sprites can draw, with `rgba` or empty.
    fn texture(&self, side: u32, rgba: Option<&[u8]>) -> GpuTexture {
        self.texture_of([side, side], rgba)
    }

    /// Gives `screen` texture `id` with `rgba`, made as a size-only handle
    /// with no renderer to make it (see [`Screen::headless_textures`]).
    pub(super) fn upload(&self, screen: &mut Screen, id: u32, size: [u32; 2], rgba: &[u8]) {
        let slot = (id & ponko_base::slots::INDEX_MASK) as usize;
        while screen.textures.len() <= slot {
            screen.textures.push(self.texture(1, Some(&[255; 4])));
        }
        screen.textures[slot] = self.texture_of(size, Some(rgba));
    }

    fn texture_of(&self, size: [u32; 2], rgba: Option<&[u8]>) -> GpuTexture {
        let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if let Some(rgba) = rgba {
            self.write(&texture, [0, 0], size, rgba);
        }
        let view = texture.create_view(&Default::default());
        GpuTexture {
            bind_group: self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.texture_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            }),
            texture,
            nearest: false,
            mips: None,
        }
    }

    fn write(&self, texture: &wgpu::Texture, at: [u32; 2], size: [u32; 2], rgba: &[u8]) {
        self.gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: at[0],
                    y: at[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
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

    /// A screen to draw UI on: a `Ctx` with no window and no renderer, and
    /// the three textures its UI draws with (white, the glyph atlas, the
    /// disc of round corners and radio buttons).
    pub(super) fn screen(&self, size: Vec2) -> Screen {
        let mut ctx = Ctx::new(1.0 / 60.0, size);
        ctx.gfx.stand_in_textures();
        ctx.gfx.ring_uploads = Some(Vec::new());
        let (side, disc) = crate::gfx::Graphics::circle_pixels();
        let mut screen = Screen {
            ctx,
            textures: vec![
                self.texture(1, Some(&[255; 4])),
                self.texture(Text::ATLAS_SIZE, None),
                self.texture(side, Some(&disc)),
            ],
        };
        screen.headless_textures();
        screen
    }

    /// The picture of what `screen`'s `Ctx` has drawn into its UI list
    /// since the last one, `size` pixels, on the window's clear colour.
    pub(super) fn shot(&self, screen: &mut Screen, size: Vec2) -> Image {
        use wgpu::util::DeviceExt;
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        // Glyphs made while drawing go into the atlas, as the renderer does.
        for (_, at, glyph, rgba) in screen.ctx.gfx.text.uploads.drain(..) {
            self.write(&screen.textures[1].texture, at, glyph, &rgba);
        }
        let rings = screen.ctx.gfx.ring_uploads.as_mut().map(std::mem::take);
        for (ring, rgba) in rings.unwrap_or_default() {
            self.upload(screen, ring.id, [ring.width(), ring.height()], &rgba);
        }
        let (sprites, batches) = screen.ctx.gfx.ui_list.finish();
        assert!(!sprites.is_empty(), "the UI drew nothing");
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice::<SpriteInstance, u8>(sprites),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&crate::render::screen_projection(size).to_cols_array()),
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
        let output = target(device, (size.x as u32, size.y as u32), FORMAT);
        let view = output.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        Renderer::sprite_pass(
            &mut encoder,
            &view,
            Some(Color::BLACK),
            None,
            &SpritePass {
                viewport: [size.x as u32, size.y as u32],
                scale: 1.0,
                pipeline: &self.pipeline,
                instances: &instances,
                textures: &screen.textures,
                layers: &[(&camera, batches, 0)],
            },
        );
        queue.submit([encoder.finish()]);
        let image = Image::read(device, queue, &output);
        screen.ctx.gfx.ui_list.clear();
        image
    }
}

/// See [`Painter::screen`].
pub(super) struct Screen {
    pub(super) ctx: Ctx,
    textures: Vec<GpuTexture>,
}

impl Screen {
    /// Lets drawing make textures with no renderer: texture ids made as
    /// size-only handles come after the three stand-ins, for
    /// [`Painter::upload`].
    pub(super) fn headless_textures(&mut self) {
        self.ctx.gfx.headless_textures = ponko_base::slots::SlotCounter::starting_at(self.textures.len());
    }
}

/// One frame of pointer input.
fn pointer(at: Vec2, pressed: bool, released: bool) -> UiInput {
    UiInput {
        pointer: at,
        pressed,
        held: pressed,
        released,
        ..Default::default()
    }
}

/// Saves both pictures of a failing step to look at, and says where.
fn keep(step: &str, before: &Image, after: &Image) -> String {
    let dir = output_dir();
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("creating {}: {e}", dir.display()));
    let name = format!("ui_{}", step.replace(' ', "_"));
    for (side, image) in [("before", before), ("after", after)] {
        let path = dir.join(format!("{name}_{side}.png"));
        image::save_buffer(&path, &image.rgba, image.width, image.height, image::ColorType::Rgba8)
            .unwrap_or_else(|e| panic!("writing {}: {e}", path.display()));
    }
    format!("{}/{name}_{{before,after}}.png", dir.display())
}

/// Asserts two pictures are the same, pixel for pixel, and not blank. Only
/// a failing step writes its pictures (to the render tests' output folder).
fn assert_same(step: &str, before: &Image, after: &Image) {
    let colours: std::collections::HashSet<[u8; 4]> = after.rgba.as_chunks::<4>().0.iter().copied().collect();
    if colours.len() <= 8 {
        let saved = keep(step, before, after);
        panic!("{step}: the picture is blank ({} colours); see {saved}", colours.len());
    }
    let different = changed(before, after);
    if different != 0 {
        let saved = keep(step, before, after);
        panic!("{step}: the builders' picture differs from the hand-built tree's in {different} pixels; see {saved}");
    }
}

/// How many pixels differ between two pictures.
fn changed(a: &Image, b: &Image) -> usize {
    let (a, b) = (a.rgba.as_chunks::<4>().0, b.rgba.as_chunks::<4>().0);
    a.iter().zip(b).filter(|(a, b)| a != b).count()
}

#[test]
fn the_panel_example_draws_what_its_hand_built_tree_drew() {
    let Some(painter) = Painter::new() else { return };
    // The panel's pixels: 600 x 400, whatever the window is.
    let size = vec2(600.0, 400.0);
    let (mut old, mut new) = (painter.screen(size), painter.screen(size));
    let mut old_ui = Ui::default();
    let old_buy = by_hand::panel(&mut old_ui);
    // The example's setup makes a scene with the panel in it, with no window.
    let mut game = Ctx::new(1.0 / 60.0, vec2(960.0, 640.0));
    game.set_headless(true);
    panel::setup(&mut game);
    assert_eq!(game.world.query::<&UiPanel3D>().count(), 1);

    let mut pictures: Vec<Image> = Vec::new();
    let mut step = |name: &str, old_ui: &mut Ui, game: &mut Ctx, input: UiInput| {
        // The colours fade for a moment: a second later they are there.
        let later = UiInput {
            pressed: false,
            released: false,
            dt: 1.0,
            ..input.clone()
        };
        old_ui.frame(size, &input);
        while let Some(event) = old_ui.next_event() {
            if event == UiEvent::Clicked(old_buy) {
                old_ui.set_text(old_buy, "Bought!");
            }
        }
        old_ui.frame(size, &later);
        old.ctx.draw_ui_tree(old_ui, size);
        // The panel's tree gets the same input, then the example's system.
        game.world
            .query::<&mut UiPanel3D>()
            .for_each(|p| p.ui.frame(size, &input));
        panel::terminal(game);
        let mut ui = Ui::default();
        game.world
            .query::<&mut UiPanel3D>()
            .for_each(|p| std::mem::swap(&mut *p.ui, &mut ui));
        ui.frame(size, &later);
        new.ctx.draw_ui_tree(&mut ui, size);
        game.world
            .query::<&mut UiPanel3D>()
            .for_each(|p| std::mem::swap(&mut *p.ui, &mut ui));
        let (before, after) = (painter.shot(&mut old, size), painter.shot(&mut new, size));
        assert_same(&format!("panel {name}"), &before, &after);
        pictures.push(after);
    };
    // Its middle, where the example aims.
    let button = size / 2.0;
    step(
        "as built",
        &mut old_ui,
        &mut game,
        pointer(vec2(590.0, 390.0), false, false),
    );
    step(
        "hovering the button",
        &mut old_ui,
        &mut game,
        pointer(button, false, false),
    );
    step("pressed", &mut old_ui, &mut game, pointer(button, true, false));
    step("bought", &mut old_ui, &mut game, pointer(button, false, true));
    assert_eq!(old_ui.text(old_buy), Some("Bought!"));
    for pair in pictures.windows(2) {
        assert!(
            changed(&pair[0], &pair[1]) > 0,
            "a step that changed nothing compares nothing"
        );
    }
}

/// The mixed screen at `scale`: a retained panel and button on the left, the
/// immediate ones on the right, in the same units, under one theme.
/// Returns the picture and the window-pixel rectangles of the four.
fn mixed_screen(painter: &Painter, scale: f32, immediate_text: f32) -> (Image, [crate::camera::Rect; 4]) {
    use crate::camera::Rect;
    use crate::ui::{UiLayout, UiTheme};
    let size = vec2(400.0, 240.0) * scale;
    // Anchored places by fractions of the 400 x 240 UI units of the screen.
    let anchored = |x: f32, y: f32, w: f32, h: f32| UiLayout::anchored(x / 400.0, y / 240.0, w / 400.0, h / 240.0);
    let mut screen = painter.screen(size);
    let ctx = &mut screen.ctx;
    ctx.ui.set_scale(scale);
    ctx.ui.set_theme(UiTheme {
        panel: Color::rgb(0.1, 0.4, 0.2),
        control: Color::rgb(0.5, 0.1, 0.3),
        text_size: 20.0,
        ..Default::default()
    });
    let root = ctx
        .ui
        .root()
        .layout(UiLayout::fill())
        .background(Color::rgba(0.0, 0.0, 0.0, 0.0))
        .id();
    ctx.ui.push_modeless(root);
    let panel = ctx.ui.panel(root).layout(anchored(20.0, 100.0, 120.0, 40.0)).id();
    let button = ctx
        .ui
        .button(root, "Run")
        .layout(anchored(20.0, 20.0, 120.0, 40.0))
        .id();
    assert_eq!(ctx.ui.paint(button).unwrap().font_size, 20.0);
    // The pointer is off the screen: nothing is hovered.
    ctx.ui.frame(size, &pointer(vec2(-10.0, -10.0), false, false));
    ctx.draw_retained_ui();
    let rects = [
        ctx.ui.rect(panel).unwrap(),
        ctx.ui.rect(button).unwrap(),
        // The immediate ones, at the same height, as their rectangles in UI units.
        Rect::new(180.0, 100.0, 120.0, 40.0),
        Rect::new(180.0, 20.0, 120.0, 40.0),
    ];
    ctx.ui.immediate.style.text_size = immediate_text;
    ctx.immediate_ui().panel(rects[2]);
    ctx.immediate_ui().button(rects[3], "Run");
    let scaled = |r: Rect| Rect {
        min: r.min * scale,
        max: r.max * scale,
    };
    let rects = [rects[0], rects[1], scaled(rects[2]), scaled(rects[3])];
    (painter.shot(&mut screen, size), rects)
}

/// The size of the text ink in `rect`, clear of its round corners: pixels
/// well away from `fill`.
fn ink(image: &Image, rect: crate::camera::Rect, scale: f32, fill: [u8; 4]) -> Vec2 {
    let rect = rect.expand(-6.0 * scale);
    let (mut min, mut max) = (vec2(f32::MAX, f32::MAX), vec2(f32::MIN, f32::MIN));
    for y in rect.min.y as u32..rect.max.y as u32 {
        for x in rect.min.x as u32..rect.max.x as u32 {
            let p = image.pixel(x, y);
            let far = (0..3).any(|c| p[c].abs_diff(fill[c]) > 80);
            if far {
                min = min.min(vec2(x as f32, y as f32));
                max = max.max(vec2(x as f32, y as f32));
            }
        }
    }
    assert!(min.x <= max.x, "no text in {rect:?}");
    max - min + 1.0
}

#[test]
fn immediate_widgets_match_the_retained_ones_at_1x_and_2x() {
    let Some(painter) = Painter::new() else { return };
    let mut inks = Vec::new();
    for scale in [1.0f32, 2.0] {
        let (image, [panel, button, i_panel, i_button]) = mixed_screen(&painter, scale, 20.0);
        // Clear of the round corners.
        let inset = (6.0 * scale) as u32;
        let inside = |r: crate::camera::Rect| image.pixel(r.min.x as u32 + inset, r.min.y as u32 + inset);
        let control = Color::rgb(0.5, 0.1, 0.3).to_rgba8();
        let panel_color = Color::rgb(0.1, 0.4, 0.2).to_rgba8();
        // One theme: the same fills.
        assert_eq!(inside(button), control, "retained button at {scale}x");
        assert_eq!(inside(i_button), control, "immediate button at {scale}x");
        assert_eq!(inside(panel), panel_color, "retained panel at {scale}x");
        assert_eq!(inside(i_panel), panel_color, "immediate panel at {scale}x");
        // One scale: the same sizes (and so the same places on the screen).
        assert_eq!(i_button.size(), button.size());
        assert_eq!(i_button.size(), vec2(120.0, 40.0) * scale);
        let edge = |r: crate::camera::Rect| image.pixel(r.max.x as u32 + 2, r.min.y as u32 + 3);
        assert_ne!(
            edge(i_button),
            control,
            "the immediate button ends where it should at {scale}x"
        );
        // One text size: the same ink, to a pixel or two.
        let (retained, immediate) = (
            ink(&image, button, scale, control),
            ink(&image, i_button, scale, control),
        );
        eprintln!("ink at {scale}x: retained {retained}, immediate {immediate}");
        assert!(
            (retained - immediate).abs().max_element() <= 2.0 * scale,
            "text at {scale}x: retained {retained}, immediate {immediate}"
        );
        assert!(immediate.y > 8.0 * scale, "the text is drawn at {scale}x: {immediate}");
        inks.push(immediate);
    }
    // 2x is 1x twice as large.
    assert!(
        (inks[1] - inks[0] * 2.0).abs().max_element() <= 3.0,
        "ink {} at 1x, {} at 2x",
        inks[0],
        inks[1]
    );
    // The negative control: a style set by hand keeps its own size, and the
    // comparison above sees it.
    let (image, [_, button, _, i_button]) = mixed_screen(&painter, 1.0, 10.0);
    let control = Color::rgb(0.5, 0.1, 0.3).to_rgba8();
    let (retained, immediate) = (ink(&image, button, 1.0, control), ink(&image, i_button, 1.0, control));
    assert!(
        immediate.y < retained.y * 0.7,
        "retained {retained}, immediate {immediate}"
    );
}

/// A focused text input holding "to " and, at its caret, `preedit`
/// (composed with an IME, cursor `cursor`), drawn at 2x. Returns the
/// picture, the field's inner rectangle and the field's fill.
fn composing_field(
    painter: &Painter,
    preedit: &str,
    cursor: Option<(usize, usize)>,
    committed: &str,
) -> (Image, crate::camera::Rect, [u8; 4]) {
    use crate::ui::UiLayout;
    let scale = 2.0;
    let size = vec2(400.0, 80.0) * scale;
    let mut screen = painter.screen(size);
    let ctx = &mut screen.ctx;
    ctx.ui.set_scale(scale);
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    let field = ctx.ui.text_input(root).layout(UiLayout::fixed(360.0, 40.0)).id();
    ctx.ui.push_modeless(root);
    ctx.ui.set_focus(field);
    let input = UiInput {
        text: format!("to {committed}"),
        preedit: preedit.to_string(),
        preedit_cursor: cursor,
        composing: !preedit.is_empty(),
        ..Default::default()
    };
    ctx.ui.frame(size, &input);
    assert_eq!(ctx.ui.preedit(field).unwrap_or(""), preedit);
    ctx.draw_retained_ui();
    let rect = ctx.ui.rect(field).unwrap().expand(-6.0 * scale);
    let fill = ctx.ui.paint(field).unwrap().hover.to_rgba8();
    (painter.shot(&mut screen, size), rect, fill)
}

/// The longest horizontal run of pixels away from `fill` in `rect`, per row
/// from the top of `rect`.
fn runs(image: &Image, rect: crate::camera::Rect, fill: [u8; 4]) -> Vec<u32> {
    (rect.min.y as u32..rect.max.y as u32)
        .map(|y| {
            let (mut best, mut run) = (0, 0);
            for x in rect.min.x as u32..rect.max.x as u32 {
                let p = image.pixel(x, y);
                if (0..3).any(|c| p[c].abs_diff(fill[c]) > 80) {
                    run += 1;
                    best = best.max(run);
                } else {
                    run = 0;
                }
            }
            best
        })
        .collect()
}

#[test]
fn an_ime_preedit_is_underlined_and_committed_text_is_not() {
    let Some(painter) = Painter::new() else { return };
    let word = "nihon";
    let (composing, rect, fill) = composing_field(&painter, word, Some((5, 5)), "");
    // The negative control: the same letters committed draw no underline.
    let (committed, _, _) = composing_field(&painter, "", None, word);
    let width = {
        let mut screen = painter.screen(vec2(8.0, 8.0));
        screen
            .ctx
            .gfx
            .measure_text_ex(word, crate::text::Font::DEFAULT, 2.0 * 20.0)
            .x
    };
    let (with, without) = (runs(&composing, rect, fill), runs(&committed, rect, fill));
    let longest = |r: &[u32]| r.iter().copied().max().unwrap_or(0) as f32;
    eprintln!(
        "underline: {} px with a preedit, {} without; the word is {width} px",
        longest(&with),
        longest(&without)
    );
    assert!(longest(&with) >= 0.8 * width, "the preedit is underlined: {with:?}");
    assert!(longest(&without) < 0.5 * width, "committed text is not: {without:?}");

    // The part being converted is underlined thicker than the rest.
    let (converting, _, _) = composing_field(&painter, word, Some((0, 5)), "");
    let thick = |r: &[u32]| r.iter().filter(|&&n| n as f32 >= 0.8 * width).count();
    let converting = runs(&converting, rect, fill);
    assert!(
        thick(&converting) > thick(&with),
        "converting: {} rows, composing: {} rows",
        thick(&converting),
        thick(&with)
    );
}
