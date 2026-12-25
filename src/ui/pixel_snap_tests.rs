//! Screen-space UI text on the physical pixel grid: retained labels, rich
//! text runs and inline images, and the immediate UI, at fractional
//! positions and window scale factors 1 and 2 (1.5 too). Glyph bitmaps are
//! rasterized for whole physical pixels and the atlas is sampled linearly,
//! so a glyph quad between pixels smears its stems.
use glam::{Vec2, vec2};

use crate::color::Color;
use crate::ctx::Ctx;
use crate::text::Font;
use crate::text::TextAlign;
use crate::texture::Texture;
use crate::ui::UiLayout;

/// The texture id of the glyph atlas (`stand_in_textures`).
const ATLAS: u32 = 1;
/// The texture id of the inline image.
const IMAGE: u32 = 2;

fn ctx(scale_factor: f32) -> Ctx {
    let mut ctx = Ctx::new(1.0 / 60.0, vec2(400.0, 200.0));
    ctx.gfx.stand_in_textures();
    ctx.set_scale_factor(scale_factor);
    ctx.ui.set_inline_image("pad", Texture::new(IMAGE, 32, 32));
    letters_alone(&mut ctx);
    ctx
}

/// No soft edge around text, whose quads reach past the letters'.
fn letters_alone(ctx: &mut Ctx) {
    let theme = crate::ui::UiTheme {
        text_halo: false,
        ..ctx.ui.theme().clone()
    };
    ctx.ui.set_theme(theme);
}

/// The quads `ctx` drew with `texture` since the last call, as top-left
/// corner and size in physical pixels.
fn quads(ctx: &mut Ctx, texture: u32) -> Vec<(Vec2, Vec2)> {
    let scale = ctx.gfx.scale_factor;
    let (sprites, batches) = ctx.gfx.ui_list.finish();
    let out = batches
        .iter()
        .filter(|b| b.texture == texture)
        .flat_map(|b| &sprites[b.start as usize..b.end as usize])
        .map(|s| (Vec2::from(s.pos) * scale, Vec2::from(s.size) * scale))
        .collect();
    ctx.gfx.ui_list.clear();
    out
}

fn whole(v: Vec2) -> bool {
    (v - v.round()).abs().max_element() < 1e-3
}

/// A screen with one label at `offset` (UI units) from the window's
/// corner, `width` wide, holding `text`; drawn as the window draws it.
fn label(ctx: &mut Ctx, offset: Vec2, width: f32, text: &str, rich: bool) -> crate::ui::UiId {
    let root = ctx
        .ui
        .root()
        .layout(UiLayout::fill())
        .background(Color::TRANSPARENT)
        .id();
    let layout = UiLayout::fixed(width, 40.0).left(offset.x).top(offset.y);
    let label = ctx
        .ui
        .label(root, text)
        .size(17.0)
        .align(TextAlign::Center)
        .background(Color::TRANSPARENT)
        .layout(layout)
        .id();
    ctx.ui.set_rich(label, rich);
    ctx.ui.push_modeless(root);
    ctx.draw_retained_ui();
    label
}

/// UI scales that put labels at fractional window pixels.
const UI_SCALES: [f32; 3] = [1.0, 1.25, 1.3];
/// Fractions of a UI unit the labels are moved by.
const FRACTIONS: [f32; 4] = [0.0, 0.25, 0.5, 0.75];

#[test]
fn centered_retained_labels_land_on_whole_physical_pixels() {
    for scale_factor in [1.0, 1.5, 2.0] {
        for ui_scale in UI_SCALES {
            let mut first: Option<Vec<Vec2>> = None;
            for f in FRACTIONS {
                let mut ctx = ctx(scale_factor);
                ctx.ui.set_scale(ui_scale);
                // An odd width so centering adds half a pixel too.
                label(&mut ctx, vec2(10.0 + f, 5.0 + f), 151.0 + f, "Wave 12: ready", false);
                let glyphs = quads(&mut ctx, ATLAS);
                assert!(glyphs.len() >= 10, "{} glyphs", glyphs.len());
                let what = format!("scale factor {scale_factor}, UI scale {ui_scale}, offset {f}");
                for (at, _) in &glyphs {
                    assert!(whole(*at), "glyph at {at} physical pixels ({what})");
                }
                // The label looks the same wherever it sits: the glyphs keep
                // their places relative to the first.
                let relative: Vec<Vec2> = glyphs.iter().map(|(at, _)| *at - glyphs[0].0).collect();
                match &first {
                    None => first = Some(relative),
                    Some(first) => assert_eq!(&relative, first, "{what}"),
                }
            }
        }
    }
}

#[test]
fn rich_text_runs_share_one_baseline_on_whole_pixels() {
    // Runs in two sizes; capitals with flat bottoms, so every glyph's
    // bottom is the baseline.
    let text = "[size=13]HI[/size][size=29]EL[/size]H";
    let mut naive_split = false;
    for scale_factor in [1.0, 1.5, 2.0] {
        for ui_scale in UI_SCALES {
            for f in FRACTIONS {
                let mut ctx = ctx(scale_factor);
                ctx.ui.set_scale(ui_scale);
                let id = label(&mut ctx, vec2(10.0 + f, 5.0 + f), 150.0, text, true);
                let glyphs = quads(&mut ctx, ATLAS);
                assert_eq!(glyphs.len(), 5);
                let what = format!("scale factor {scale_factor}, UI scale {ui_scale}, offset {f}");
                let bottoms: Vec<f32> = glyphs.iter().map(|(at, size)| at.y + size.y).collect();
                for (at, _) in &glyphs {
                    assert!(whole(*at), "glyph at {at} physical pixels ({what})");
                }
                assert!(
                    bottoms.iter().all(|b| (b - bottoms[0]).abs() < 1e-3),
                    "baselines {bottoms:?} ({what})"
                );
                // The negative control: snapping each run's top on its own
                // (where the layout puts it) splits the baseline somewhere.
                let rect = ctx.ui.text_box(id).unwrap();
                let items = &ctx.ui_state.rich_layout.items;
                let snap = |y: f32| (y * scale_factor).round();
                let naive: Vec<f32> = [(0, 0), (1, 0), (2, 1), (3, 1), (4, 2)]
                    .iter()
                    .map(|&(glyph, item)| {
                        let item = &items[item];
                        let ascent = (item.baseline - item.at.y) * scale_factor;
                        let ours = snap(rect.min.y + item.baseline) - ascent.round();
                        bottoms[glyph] - ours + snap(rect.min.y + item.at.y)
                    })
                    .collect();
                naive_split |= naive.iter().any(|b| (b - naive[0]).abs() > 0.5);
            }
        }
    }
    assert!(naive_split, "snapping each run's top alone never split the baseline");
}

#[test]
fn inline_images_have_whole_pixel_edges() {
    for scale_factor in [1.0, 1.5, 2.0] {
        for ui_scale in UI_SCALES {
            for f in FRACTIONS {
                let mut ctx = ctx(scale_factor);
                ctx.ui.set_scale(ui_scale);
                label(&mut ctx, vec2(10.0 + f, 5.0 + f), 150.0, "Press [img=pad] now", true);
                let images = quads(&mut ctx, IMAGE);
                assert_eq!(images.len(), 1);
                let (at, size) = images[0];
                let what = format!("scale factor {scale_factor}, UI scale {ui_scale}, offset {f}");
                assert!(whole(at) && whole(at + size), "image {at}..{} ({what})", at + size);
            }
        }
    }
}

#[test]
fn immediate_labels_and_buttons_land_on_whole_physical_pixels() {
    for scale_factor in [1.0, 2.0] {
        for f in FRACTIONS {
            let mut ctx = ctx(scale_factor);
            ctx.ui.set_scale(1.3);
            let mut ui = ctx.immediate_ui();
            ui.label(vec2(10.0 + f, 20.0 + f), "Score 120");
            ui.button(crate::camera::Rect::new(40.0 + f, 60.0 + f, 101.0, 30.0), "Play");
            let glyphs = quads(&mut ctx, ATLAS);
            assert!(glyphs.len() >= 12, "{} glyphs", glyphs.len());
            for (at, _) in glyphs {
                assert!(whole(at), "glyph at {at} (scale factor {scale_factor}, offset {f})");
            }
        }
    }
}

#[test]
fn labels_are_laid_out_as_wide_as_they_are_drawn() {
    // Text is measured for layout at the size it is drawn, in physical
    // pixels: an auto-sized label is as wide as its drawn text, so
    // centering it in itself moves it by nothing.
    for scale_factor in [1.0, 1.5, 2.0] {
        for ui_scale in UI_SCALES {
            let mut ctx = ctx(scale_factor);
            ctx.ui.set_scale(ui_scale);
            let root = ctx.ui.root().layout(UiLayout::fill()).id();
            let mut layout = UiLayout::auto();
            layout.unstable_style_mut().position = crate::ui::unstable_taffy::Position::Absolute;
            let text = "Settings and more";
            let id = ctx.ui.label(root, text).size(17.0).layout(layout).id();
            ctx.ui.push_modeless(root);
            ctx.draw_retained_ui();
            let laid_out = ctx.ui.rect(id).unwrap().size().x;
            let drawn = ctx.gfx.measure_text_ex(text, Font::DEFAULT, 17.0 * ui_scale).x;
            // Taffy rounds edges to whole UI units.
            assert!(
                (laid_out - drawn).abs() <= 0.5 * ui_scale + 1e-3,
                "laid out {laid_out}, drawn {drawn} (scale factor {scale_factor}, UI scale {ui_scale})"
            );
        }
    }
}

#[test]
fn labels_can_shrink_and_center_in_a_fixed_box() {
    let mut ctx = ctx(1.0);
    let id = label(&mut ctx, vec2(10.0, 5.0), 60.0, "Wave 12: ready", false);
    let before = quads(&mut ctx, ATLAS);

    ctx.ui.set_label_fit(id, Some(6.0));
    ctx.ui.set_label_vertical_center(id, true);
    ctx.draw_retained_ui();
    let after = quads(&mut ctx, ATLAS);
    let rect = ctx.ui.rect(id).unwrap();

    let right = |glyphs: &[(Vec2, Vec2)]| {
        glyphs
            .iter()
            .map(|(at, size)| at.x + size.x)
            .fold(f32::NEG_INFINITY, f32::max)
    };
    assert_eq!(before.len(), after.len());
    assert!(right(&before) > rect.max.x);
    assert!(right(&after) <= rect.max.x + 1.0);
    assert!(after[0].0.y > before[0].0.y);
    assert!(after[0].1.y < before[0].1.y);

    // Removing the options invalidates the cached drawing.
    ctx.ui.set_label_fit(id, None);
    ctx.ui.set_label_vertical_center(id, false);
    ctx.draw_retained_ui();
    assert_eq!(quads(&mut ctx, ATLAS), before);
}

#[test]
fn a_texture_can_pick_up_hover_and_press_colours() {
    use crate::ui::{UiInput, UiPaint};
    const BUTTON_TEXTURE: u32 = 42;

    fn texture_tint(ctx: &mut Ctx) -> [u8; 4] {
        ctx.draw_retained_ui();
        let (sprites, batches) = ctx.gfx.ui_list.finish();
        let batch = batches.iter().find(|batch| batch.texture == BUTTON_TEXTURE).unwrap();
        let tint = sprites[batch.start as usize].color;
        ctx.gfx.ui_list.clear();
        tint
    }

    let mut ctx = ctx(1.0);
    ctx.ui.set_reduced_motion(true);
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    let button = ctx.ui.button(root, "").layout(UiLayout::fixed(80.0, 40.0)).id();
    let base = Color::rgb(0.5, 1.0, 1.0);
    ctx.ui.set_paint(
        button,
        UiPaint {
            background: Color::WHITE,
            hover: Color::RED,
            pressed: Color::GREEN,
            texture: Some(Texture::new(BUTTON_TEXTURE, 32, 32).into()),
            color: base,
            ..UiPaint::default()
        },
    );
    ctx.ui.set_texture_state_tint(button, true);
    ctx.ui.push_modeless(root);
    let viewport = vec2(400.0, 200.0);
    ctx.ui.frame(
        viewport,
        &UiInput {
            pointer: vec2(350.0, 150.0),
            ..UiInput::default()
        },
    );
    assert_eq!(texture_tint(&mut ctx), base.to_rgba8());

    ctx.ui.frame(
        viewport,
        &UiInput {
            pointer: vec2(20.0, 10.0),
            ..UiInput::default()
        },
    );
    assert_eq!(texture_tint(&mut ctx), Color::rgb(0.5, 0.0, 0.0).to_rgba8());
    ctx.draw_retained_ui();
    let (sprites, _) = ctx.gfx.ui_list.finish();
    let red = sprites.iter().filter(|s| s.color == Color::RED.to_rgba8()).count();
    assert_eq!(red, 0, "no box of that color under the picture");
    ctx.gfx.ui_list.clear();

    ctx.ui.frame(
        viewport,
        &UiInput {
            pointer: vec2(20.0, 10.0),
            pressed: true,
            held: true,
            ..UiInput::default()
        },
    );
    assert_eq!(texture_tint(&mut ctx), Color::GREEN.to_rgba8());

    ctx.ui.set_texture_state_tint(button, false);
    assert_eq!(texture_tint(&mut ctx), base.to_rgba8());
}

#[test]
fn rounded_panels_and_buttons_draw_the_shared_corner_patches() {
    use crate::ui::UiTheme;

    let mut ctx = ctx(1.0);
    ctx.ui.set_theme(UiTheme {
        radius: 6.0,
        ..UiTheme::default()
    });
    let panel = ctx
        .ui
        .root()
        .layout(UiLayout::fixed(140.0, 80.0))
        .background(Color::RED)
        .id();
    ctx.ui
        .button(panel, "")
        .layout(UiLayout::fixed(60.0, 35.0))
        .background(Color::BLUE);
    ctx.ui.push_modeless(panel);
    ctx.draw_retained_ui();
    let (sprites, batches) = ctx.gfx.ui_list.finish();
    for fill in [Color::RED.to_rgba8(), Color::BLUE.to_rgba8()] {
        let corners = batches
            .iter()
            .filter(|batch| batch.texture == 2)
            .flat_map(|batch| &sprites[batch.start as usize..batch.end as usize])
            .filter(|sprite| sprite.color == fill && sprite.size[0] == sprite.size[1])
            .count();
        assert_eq!(corners, 4);
    }
}

#[test]
fn a_clipping_panel_limits_its_childs_draw_list_scissor() {
    use crate::camera::Rect;

    let mut ctx = ctx(1.0);
    let root = ctx
        .ui
        .root()
        .layout(UiLayout::fill())
        .background(Color::TRANSPARENT)
        .id();
    let panel = ctx
        .ui
        .panel(root)
        .layout(UiLayout::fixed(40.0, 40.0))
        .background(Color::TRANSPARENT)
        .clip_children(true)
        .id();
    ctx.ui
        .panel(panel)
        .layout(UiLayout::fixed(80.0, 25.0))
        .background(Color::RED);
    ctx.ui.push_modeless(root);

    let clip = |ctx: &mut Ctx| {
        ctx.draw_retained_ui();
        let (sprites, batches) = ctx.gfx.ui_list.finish();
        let batch = batches
            .iter()
            .find(|batch| {
                sprites[batch.start as usize..batch.end as usize]
                    .iter()
                    .any(|sprite| sprite.color == Color::RED.to_rgba8())
            })
            .unwrap();
        let clip = batch.clip;
        ctx.gfx.ui_list.clear();
        clip
    };
    assert_eq!(clip(&mut ctx), Some(Rect::new(0.0, 0.0, 40.0, 40.0)));
    ctx.ui.set_clip_children(panel, false);
    assert_eq!(clip(&mut ctx), Some(Rect::new(0.0, 0.0, 400.0, 200.0)));
}

#[test]
fn a_retained_label_draws_missing_glyphs_with_its_fallback_font() {
    let mut ctx = ctx(1.0);
    let font = ctx.gfx.load_font("fonts/NotoSansJP-Subset.otf");
    let id = label(&mut ctx, vec2(10.0, 5.0), 120.0, "日本語", false);
    let missing = quads(&mut ctx, ATLAS);

    ctx.gfx.set_font_fallbacks(Font::DEFAULT, &[font]);
    ctx.draw_retained_ui();
    let fallback = quads(&mut ctx, ATLAS);

    let node = ctx.ui.node_mut(id).unwrap();
    node.paint.font = font;
    ctx.draw_retained_ui();
    assert_ne!(fallback, missing);
    let relative = |glyphs: &[(Vec2, Vec2)]| {
        let origin = glyphs[0].0;
        glyphs
            .iter()
            .map(|(at, size)| (*at - origin, *size))
            .collect::<Vec<_>>()
    };
    // Fallback uses the primary font's baseline. Glyph sizes and spacing
    // should match drawing the same glyphs with the fallback font directly.
    assert_eq!(relative(&fallback), relative(&quads(&mut ctx, ATLAS)));
}

#[test]
fn named_rich_faces_and_synthetic_bold_reach_the_draw_list() {
    let mut ctx = ctx(1.0);
    let font = ctx.gfx.load_font("fonts/NotoSansJP-Subset.otf");
    ctx.ui.set_inline_font("italic", font);
    let id = label(&mut ctx, vec2(10.0, 20.0), 200.0, "[font=italic]日本語[/font]", true);
    let named = quads(&mut ctx, ATLAS);
    let sizes = |quads: &[(Vec2, Vec2)]| quads.iter().map(|&(_, size)| size).collect::<Vec<_>>();

    ctx.ui.set_rich(id, false);
    ctx.ui.set_text(id, "日本語");
    ctx.ui.node_mut(id).unwrap().paint.font = font;
    ctx.draw_retained_ui();
    assert_eq!(sizes(&named), sizes(&quads(&mut ctx, ATLAS)));

    ctx.ui.node_mut(id).unwrap().paint.font = Font::DEFAULT;
    ctx.ui.set_text(id, "Wave");
    ctx.draw_retained_ui();
    let plain = quads(&mut ctx, ATLAS);
    ctx.ui.set_text(id, "[b]Wave[/b]");
    ctx.ui.set_rich(id, true);
    ctx.draw_retained_ui();
    let bold = quads(&mut ctx, ATLAS);
    assert!(!plain.is_empty());
    assert_eq!(bold.len(), 2 * plain.len());
}

#[test]
fn a_vertically_centered_label_centers_text_taller_than_its_clip() {
    let mut ctx = ctx(1.0);
    let id = label(&mut ctx, vec2(10.0, 20.0), 100.0, "Tall", false);
    quads(&mut ctx, ATLAS);
    ctx.ui.set_layout(id, UiLayout::fixed(100.0, 8.0).top(20.0).left(10.0));
    ctx.draw_retained_ui();
    let top_aligned = quads(&mut ctx, ATLAS);

    ctx.ui.set_label_vertical_center(id, true);
    ctx.draw_retained_ui();
    let centered = quads(&mut ctx, ATLAS);
    assert_eq!(top_aligned.len(), centered.len());
    assert!(centered[0].0.y < top_aligned[0].0.y);
}

/// The widest horizontal extent of `quads`, in physical pixels.
fn span(quads: &[(Vec2, Vec2)]) -> f32 {
    let left = quads.iter().map(|(at, _)| at.x).fold(f32::INFINITY, f32::min);
    let right = quads
        .iter()
        .map(|(at, size)| at.x + size.x)
        .fold(f32::NEG_INFINITY, f32::max);
    right - left
}

/// A 60-wide, 40-high box (at 10, 5) holding a long plain label of size 17, built with `style`,
/// drawn; the label's glyph quads and its node.
fn styled_label(
    ctx: &mut Ctx,
    style: impl FnOnce(crate::ui::UiBuilder<'_>) -> crate::ui::UiBuilder<'_>,
) -> (Vec<(Vec2, Vec2)>, crate::ui::UiId) {
    let root = ctx
        .ui
        .root()
        .layout(UiLayout::fill())
        .background(Color::TRANSPARENT)
        .id();
    let label = style(
        ctx.ui
            .label(root, "Wave 12: ready")
            .size(17.0)
            .align(TextAlign::Center)
            .background(Color::TRANSPARENT)
            .layout(UiLayout::fixed(60.0, 40.0).left(10.0).top(5.0)),
    )
    .id();
    ctx.ui.push_modeless(root);
    ctx.draw_retained_ui();
    (quads(ctx, ATLAS), label)
}

#[test]
fn a_label_built_with_label_fit_shrinks_to_its_box_and_never_below_the_minimum() {
    let (plain, _) = styled_label(&mut ctx(1.0), |b| b);
    let rect_of = |ctx: &Ctx, id| ctx.ui.rect(id).unwrap();
    let mut with_ctx = ctx(1.0);
    let (hard, hard_id) = styled_label(&mut with_ctx, |b| b.label_fit(6.0));
    let box_right = rect_of(&with_ctx, hard_id).max.x;
    let right = |q: &[(Vec2, Vec2)]| {
        q.iter()
            .map(|(at, size)| at.x + size.x)
            .fold(f32::NEG_INFINITY, f32::max)
    };
    assert_eq!(plain.len(), hard.len());
    assert!(span(&hard) < span(&plain), "the font shrank");
    assert!(right(&hard) <= box_right + 1.0, "and the label now fits its box");

    // The minimum is a floor: at the font's own size nothing shrinks, at 12 it shrinks no further.
    let (at_size, _) = styled_label(&mut ctx(1.0), |b| b.label_fit(17.0));
    assert_eq!(at_size, plain, "a minimum equal to the size changes nothing");
    let (at_twelve, _) = styled_label(&mut ctx(1.0), |b| b.label_fit(12.0));
    assert!(span(&at_twelve) > span(&hard), "a larger minimum shrinks less");
    assert!(
        span(&at_twelve) >= span(&plain) * 12.0 / 17.0 - 2.0,
        "never below the minimum: {} of {}",
        span(&at_twelve),
        span(&plain)
    );
}

#[test]
fn a_label_built_with_vertical_centering_sits_in_the_middle_of_its_box() {
    let (top, _) = styled_label(&mut ctx(1.0), |b| b);
    let (middle, _) = styled_label(&mut ctx(1.0), |b| b.label_vertical_center(true));
    assert_eq!(top.len(), middle.len());
    assert!(
        middle[0].0.y > top[0].0.y,
        "the lines moved down from the top of the box"
    );
    assert_eq!(middle[0].0.x, top[0].0.x, "and not sideways");
    let (off, _) = styled_label(&mut ctx(1.0), |b| {
        b.label_vertical_center(true).label_vertical_center(false)
    });
    assert_eq!(off, top, "`false` is the default again");
}

#[test]
fn a_texture_built_with_state_tint_follows_hover_and_a_plain_one_does_not() {
    use crate::ui::{UiInput, UiPaint};
    const BUTTON_TEXTURE: u32 = 42;

    let hovered_tint = |tinted: bool| -> [u8; 4] {
        let mut ctx = ctx(1.0);
        ctx.ui.set_reduced_motion(true);
        let root = ctx.ui.root().layout(UiLayout::fill()).id();
        let mut button = ctx
            .ui
            .button(root, "")
            .layout(UiLayout::fixed(80.0, 40.0))
            .paint(UiPaint {
                background: Color::WHITE,
                hover: Color::RED,
                pressed: Color::GREEN,
                texture: Some(Texture::new(BUTTON_TEXTURE, 32, 32).into()),
                color: Color::rgb(0.5, 1.0, 1.0),
                ..UiPaint::default()
            });
        if tinted {
            button = button.texture_state_tint(true);
        }
        let _ = button.id();
        ctx.ui.push_modeless(root);
        ctx.ui.frame(
            vec2(400.0, 200.0),
            &UiInput {
                pointer: vec2(20.0, 10.0),
                ..UiInput::default()
            },
        );
        ctx.draw_retained_ui();
        let (sprites, batches) = ctx.gfx.ui_list.finish();
        let batch = batches.iter().find(|batch| batch.texture == BUTTON_TEXTURE).unwrap();
        sprites[batch.start as usize].color
    };
    assert_eq!(
        hovered_tint(true),
        Color::rgb(0.5, 0.0, 0.0).to_rgba8(),
        "hover red times the tint"
    );
    assert_eq!(
        hovered_tint(false),
        Color::rgb(0.5, 1.0, 1.0).to_rgba8(),
        "without it the tint stays"
    );
}

/// A button 80 wide and 60 high holding `text` (rich or plain), drawn: its
/// glyph quads (in window pixels) and its rectangle.
fn button_glyphs(text: &str, rich: bool) -> (Vec<(Vec2, Vec2)>, crate::camera::Rect) {
    let mut ctx = ctx(1.0);
    let root = ctx
        .ui
        .root()
        .layout(UiLayout::fill())
        .background(Color::TRANSPARENT)
        .id();
    let button = ctx
        .ui
        .button(root, text)
        .size(17.0)
        .layout(UiLayout::fixed(80.0, 60.0).left(10.0).top(5.0))
        .id();
    ctx.ui.set_rich(button, rich);
    ctx.ui.push_modeless(root);
    ctx.draw_retained_ui();
    (quads(&mut ctx, ATLAS), ctx.ui.rect(button).unwrap())
}

/// The middle of the glyphs' height.
fn middle(quads: &[(Vec2, Vec2)]) -> f32 {
    let top = quads.iter().map(|(at, _)| at.y).fold(f32::INFINITY, f32::min);
    let bottom = quads
        .iter()
        .map(|(at, size)| at.y + size.y)
        .fold(f32::NEG_INFINITY, f32::max);
    (top + bottom) * 0.5
}

#[test]
fn a_buttons_rich_text_sits_in_the_middle_of_its_height_as_plain_text_does() {
    let (plain, rect) = button_glyphs("OK", false);
    let (rich, _) = button_glyphs("[color=#fff]OK[/color]", true);
    let (bold, _) = button_glyphs("[b]OK[/b]", true);
    assert!(!plain.is_empty() && !rich.is_empty() && !bold.is_empty());
    let centre = rect.center().y;
    assert!(
        (middle(&plain) - centre).abs() < 4.0,
        "plain: {} in {centre}",
        middle(&plain)
    );
    assert!(
        (middle(&rich) - centre).abs() < 4.0,
        "rich: {} in {centre}",
        middle(&rich)
    );
    assert!(
        (middle(&bold) - centre).abs() < 4.0,
        "bold: {} in {centre}",
        middle(&bold)
    );
    // The control: a rich label without vertical centring stays at the top.
    let mut ctx = ctx(1.0);
    let label = label(&mut ctx, Vec2::ZERO, 80.0, "[b]OK[/b]", true);
    let top = quads(&mut ctx, ATLAS);
    let label_rect = ctx.ui.rect(label).unwrap();
    assert!(
        middle(&top) < label_rect.center().y - 4.0,
        "a label keeps its text at the top"
    );
}

#[test]
fn a_hidden_screen_root_draws_nothing_and_has_no_room() {
    let mut ctx = ctx(1.0);
    let root = ctx
        .ui
        .root()
        .layout(UiLayout::fixed(200.0, 80.0).left(20.0).top(20.0).hidden())
        .background(Color::BLUE)
        .id();
    let button = ctx.ui.button(root, "OK").layout(UiLayout::fill()).id();
    ctx.ui.push_modeless(root);
    ctx.draw_retained_ui();
    assert!(quads(&mut ctx, ATLAS).is_empty(), "no text");
    let (sprites, _) = ctx.gfx.ui_list.finish();
    assert_eq!(sprites.len(), 0, "and no panel");
    ctx.gfx.ui_list.clear();
    assert_eq!(ctx.ui.rect(root).unwrap().size(), Vec2::ZERO);
    assert_eq!(ctx.ui.rect(button).unwrap().size(), Vec2::ZERO);
    // Shown again: the panel and its button come back.
    ctx.ui
        .set_layout(root, UiLayout::fixed(200.0, 80.0).left(20.0).top(20.0));
    ctx.draw_retained_ui();
    assert!(!quads(&mut ctx, ATLAS).is_empty());
    assert_eq!(ctx.ui.rect(root).unwrap().size(), vec2(200.0, 80.0));
}

/// The tints `ctx` drew the picture of node `id` with, by its texture.
fn picture_tints(ctx: &mut Ctx, texture: u32) -> Vec<[u8; 4]> {
    ctx.draw_retained_ui();
    let (sprites, batches) = ctx.gfx.ui_list.finish();
    let batches = batches.iter().filter(|batch| batch.texture == texture);
    let tints = batches.map(|b| sprites[b.start as usize].color).collect();
    ctx.gfx.ui_list.clear();
    tints
}

#[test]
fn the_text_color_of_a_theme_darkens_no_picture() {
    use crate::ui::{UiInput, UiTheme};

    let mut ctx = ctx(1.0);
    let theme = UiTheme {
        text: Color::BLACK,
        ..UiTheme::default()
    };
    ctx.ui.set_theme(theme);
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    let picture = |id| Texture::new(id, 32, 32);
    let box_of = || UiLayout::fixed(40.0, 20.0);
    ctx.ui.image(root, picture(40)).layout(box_of());
    ctx.ui.button(root, "Buy").texture(picture(41), 4.0).layout(box_of());
    ctx.ui.image(root, picture(42)).layout(box_of()).color(Color::RED);
    ctx.ui.push_modeless(root);
    ctx.ui.frame(vec2(400.0, 200.0), &UiInput::default());
    let white = Color::WHITE.to_rgba8();
    assert_eq!(picture_tints(&mut ctx, 40), [white]);
    assert_eq!(picture_tints(&mut ctx, 41), [white]);
    assert_eq!(
        picture_tints(&mut ctx, 42),
        [Color::RED.to_rgba8()],
        "one that was asked for"
    );
}

#[test]
fn the_picture_a_theme_has_for_panels_is_not_drawn_over_the_whole_game() {
    use crate::ui::UiInput;
    use crate::ui::theme_file::Loaded;

    let path = std::env::temp_dir().join(format!("ponko-panel-picture-{}.theme.json", std::process::id()));
    let theme = r#"{ "format": "ponko-ui-theme", "version": 1,
        "styles": { "panel": { "texture": "wood.png", "slice": 4 } } }"#;
    std::fs::write(&path, theme).unwrap();
    let mut ctx = ctx(1.0);
    ctx.ui.load_theme(path.to_str().unwrap());
    // It is given here: there is no graphics card to load it for.
    ctx.ui.styles.wanted.clear();
    let wood = Loaded::Picture(Texture::new(43, 32, 32));
    ctx.ui.style_file_loaded("wood.png", wood, None);
    ctx.ui.restyle(None);
    let hud = ctx.ui.root().layout(UiLayout::fill()).id();
    ctx.ui.show_hud(hud);
    ctx.ui.frame(vec2(400.0, 200.0), &UiInput::default());
    assert_eq!(picture_tints(&mut ctx, 43), [[0; 4]; 0], "a HUD lies over the game");
    let bare = ctx.ui.panel(hud).background(Color::TRANSPARENT);
    bare.layout(UiLayout::fixed(40.0, 20.0));
    ctx.ui.frame(vec2(400.0, 200.0), &UiInput::default());
    assert_eq!(picture_tints(&mut ctx, 43), [[0; 4]; 0], "a background was given to it");
    ctx.ui.tabs(hud).layout(UiLayout::fixed(40.0, 20.0));
    ctx.ui.frame(vec2(400.0, 200.0), &UiInput::default());
    assert_eq!(
        picture_tints(&mut ctx, 43),
        [[0; 4]; 0],
        "the bar of tabs is see-through"
    );
    ctx.ui.panel(hud).layout(UiLayout::fixed(40.0, 20.0));
    ctx.ui.frame(vec2(400.0, 200.0), &UiInput::default());
    assert_eq!(picture_tints(&mut ctx, 43), [Color::WHITE.to_rgba8()]);
    let _ = std::fs::remove_file(path);
}
