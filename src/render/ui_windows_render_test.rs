//! Floating windows and a colour picker drawn offscreen at UI scale 1 with
//! the window's sprite pipeline (the rig of `ui_render_test`):
//! - two overlapping windows on a desk: the front one framed in the accent
//!   and drawn over the other where they overlap, both titled, each with a
//!   resize grip;
//! - an inline colour picker with opacity: its square shows the colours
//!   [`Color::hsv`] gives for its hue, the hue strip the hue circle, the
//!   opacity strip a checkerboard under the colour, the palette its
//!   colours.
//!
//! Each picture is checked against its reference image with a negative
//! control (the other window in front; the picker at another hue), after
//! the assertions on what it must show. Skips without a GPU (a skip is not
//! a pass).
use super::render_test_support::{Image, Tolerance, check_reference, keep_image, reference_rejects};
use super::ui_render_test::{Painter, Screen};
use crate::color::Color;
use crate::ui::{UiColorPickerOptions, UiId, UiInput, UiLayout, UiTheme, UiWindowOptions};
use glam::{Vec2, vec2};

/// Text is rasterized on the CPU and sampled texel for texel, round corners
/// sample one disc texture and the gradients are filtered: adapters differ
/// only in the last bits of blending and filtering.
const REFERENCE: Tolerance = Tolerance {
    channel: 24,
    outliers: 0.004,
    edge: 1,
};

/// The pictures (references stay at most 256 pixels on a side).
const DESK: Vec2 = Vec2::new(256.0, 200.0);
const PICKER: Vec2 = Vec2::new(256.0, 232.0);

const PIPELINE: &str = "UI scale 1, drawn with the window's sprite pipeline into an sRGB target";

const OFF: Vec2 = Vec2::new(-10.0, -10.0);

fn frame(screen: &mut Screen, size: Vec2) {
    screen.ctx.ui.frame(
        size,
        &UiInput {
            pointer: OFF,
            ..Default::default()
        },
    );
}

/// Draws what `screen`'s UI shows, with the textures its drawing made.
fn draw(painter: &Painter, screen: &mut Screen, size: Vec2) -> Image {
    screen.ctx.make_color_textures_for_tests();
    for (texture, rgba) in std::mem::take(&mut screen.ctx.ui_state.colors.uploads) {
        painter.upload(screen, texture.id, [texture.width(), texture.height()], &rgba);
    }
    screen.ctx.draw_retained_ui();
    let image = painter.shot(screen, size);
    keep_image(&image);
    image
}

fn at(image: &Image, p: Vec2) -> [u8; 4] {
    image.pixel(p.x as u32, p.y as u32)
}

fn near(a: [u8; 4], b: [u8; 4], within: u8) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= within)
}

fn far(a: [u8; 4], b: [u8; 4]) -> bool {
    (0..3).any(|c| a[c].abs_diff(b[c]) > 60)
}

/// The dark theme with a panel nothing shows through: the painter has no
/// place for the ring that frames a see-through one.
fn opaque_dark() -> UiTheme {
    let theme = UiTheme::dark();
    UiTheme {
        panel: theme.panel.with_alpha(1.0),
        ..theme
    }
}

/// The two windows of the desk sheet.
struct Desk {
    map: UiId,
    tools: UiId,
}

/// "Map" at (10, 10) and "Tools" at (96, 76), both 150 x 110, on a desk;
/// `map_in_front` raises "Map" over "Tools" (made last, so first in front).
fn desk(screen: &mut Screen, map_in_front: bool) -> Desk {
    let ui = &mut screen.ctx.ui;
    ui.set_theme(opaque_dark());
    let desk = ui.desk();
    let options = UiWindowOptions::default().with_size(vec2(150.0, 110.0));
    let map = ui.window(desk, "Map", options.with_position(vec2(10.0, 10.0))).id();
    let content = ui.window_content(map).unwrap();
    ui.label(content, "Routes");
    let tools = ui.window(desk, "Tools", options.with_position(vec2(96.0, 76.0))).id();
    let content = ui.window_content(tools).unwrap();
    ui.button(content, "Build").layout(UiLayout::fixed(64.0, 28.0));
    if map_in_front {
        ui.raise_window(map);
    }
    Desk { map, tools }
}

fn desk_image(painter: &Painter, map_in_front: bool) -> (Image, Screen, Desk) {
    let mut screen = painter.screen(DESK);
    let d = desk(&mut screen, map_in_front);
    frame(&mut screen, DESK);
    let image = draw(painter, &mut screen, DESK);
    (image, screen, d)
}

#[test]
fn the_front_window_is_framed_in_the_accent_and_drawn_over_the_other() {
    let Some(painter) = Painter::new() else { return };
    let theme = UiTheme::dark();
    let (image, screen, d) = desk_image(&painter, false);
    let ui = &screen.ctx.ui;
    let (map, tools) = (ui.rect(d.map).unwrap(), ui.rect(d.tools).unwrap());
    assert_eq!((map.min, tools.min), (vec2(10.0, 10.0), vec2(96.0, 76.0)));
    // The frames, half way down their left edges.
    let edge = |r: crate::camera::Rect| at(&image, vec2(r.min.x + 0.5, r.center().y));
    assert!(
        near(edge(tools), theme.accent.to_rgba8(), 16),
        "front frame {:?}",
        edge(tools)
    );
    assert!(
        near(edge(map), theme.hover.to_rgba8(), 16),
        "back frame {:?}",
        edge(map)
    );
    // Where they overlap, the front window's title bar (in the hover fill)
    // covers the back window's content (the panel).
    let overlap = vec2(130.0, 90.0);
    assert!(map.contains(overlap) && tools.contains(overlap));
    let bar = ui.rect(ui.window_bar(d.tools).unwrap()).unwrap();
    assert!(bar.contains(overlap), "{bar:?}");
    assert!(
        near(at(&image, overlap), theme.hover.to_rgba8(), 16),
        "{:?}",
        at(&image, overlap)
    );
    // Both titles are drawn on their bars.
    for id in [d.map, d.tools] {
        let title = ui.rect(ui.window_title(id).unwrap()).unwrap();
        let fill = at(&image, vec2(title.max.x - 2.0, title.center().y));
        let mut ink = 0;
        for y in title.min.y as u32..title.max.y as u32 {
            for x in title.min.x as u32..(title.min.x + 30.0) as u32 {
                ink += far(image.pixel(x, y), fill) as u32;
            }
        }
        assert!(ink > 10, "a title on {title:?}");
    }
    // The resize grip's dots in the front window's lower corner.
    let corner = vec2(tools.max.x - 7.0, tools.max.y - 7.0);
    let panel = at(&image, vec2(tools.min.x + 6.0, tools.max.y - 6.0));
    let mut dots = 0;
    for y in corner.y as u32..tools.max.y as u32 - 2 {
        for x in corner.x as u32..tools.max.x as u32 - 2 {
            dots += (image.pixel(x, y) != panel) as u32;
        }
    }
    assert!(dots >= 4, "a grip");

    let reference = "ui_windows_desk";
    check_reference(
        reference,
        &image,
        REFERENCE,
        &format!(
            "UiTheme::dark() with an opaque panel, 256x200, a desk with two 150x110 windows: \"Map\" at (10, 10) with a \"Routes\" \
             label, and \"Tools\" at (96, 76) in front with a \"Build\" button. The front window framed in the \
             accent with its title bar in the hover fill, the back one framed in the hover colour with its bar \
             in the control fill; a dotted resize grip in each lower right corner; {PIPELINE}"
        ),
        &painter.gpu.info,
    );
    // The same windows with the other one in front.
    let (other, ..) = desk_image(&painter, true);
    assert!(
        !near(at(&other, overlap), theme.hover.to_rgba8(), 16),
        "Map's content in front"
    );
    reference_rejects(reference, &other, REFERENCE, "the other window in front");
}

const PALETTE: [u32; 4] = [0xc0392b, 0x27ae60, 0x2980b9, 0xf1c40f];

/// An inline picker with opacity and a palette, no fields, at `color`.
fn picker(screen: &mut Screen, color: Color) -> UiId {
    screen.headless_textures();
    let ui = &mut screen.ctx.ui;
    ui.set_theme(UiTheme::dark());
    let root = ui.root().layout(UiLayout::fill().padding(8.0)).id();
    ui.push_modeless(root);
    let options = UiColorPickerOptions::default()
        .with_alpha(true)
        .with_fields(false)
        .with_recent(false)
        .with_width(240.0)
        .with_area_height(110.0)
        .with_palette(PALETTE.map(Color::hex));
    ui.color_picker(root, color, options).id()
}

fn picker_image(painter: &Painter, color: Color) -> (Image, Screen, UiId) {
    let mut screen = painter.screen(PICKER);
    let id = picker(&mut screen, color);
    frame(&mut screen, PICKER);
    let image = draw(painter, &mut screen, PICKER);
    (image, screen, id)
}

#[test]
fn the_colour_picker_draws_the_colours_it_chooses_from() {
    let Some(painter) = Painter::new() else { return };
    let color = Color::hsv(210.0, 0.6, 0.8).with_alpha(0.5);
    let (image, screen, id) = picker_image(&painter, color);
    let ui = &screen.ctx.ui;
    let parts = ui.color_picker_parts(id).unwrap();
    let picker = ui.rect(id).unwrap();
    assert!(picker.max.y <= PICKER.y && picker.max.x <= PICKER.x, "{picker:?}");
    let inner = |id| ui.rect(id).unwrap().expand(-UiTheme::dark().border_width);
    // The square: saturation across, value down, the hue's colours as
    // `Color::hsv` gives them (sRGB values, no linear-light mixing).
    let area = inner(parts.area);
    for (s, v) in [(0.1, 0.9), (0.9, 0.9), (0.25, 0.3), (0.85, 0.15), (0.5, 0.55)] {
        let p = area.min + area.size() * vec2(s, 1.0 - v);
        let want = Color::hsv(210.0, s, v).to_rgba8();
        assert!(
            near(at(&image, p), want, 8),
            "square at s {s} v {v}: {:?}, want {want:?}",
            at(&image, p)
        );
    }
    // The thumb marks the colour.
    let thumb = area.min + area.size() * vec2(0.6, 0.2);
    let under = Color::hsv(210.0, 0.6, 0.8).to_rgba8();
    let ring = (-6..=6).any(|dx| far(at(&image, thumb + vec2(dx as f32, 0.0)), under));
    assert!(ring, "a thumb at {thumb}");
    // The hue strip, clear of its thumb (at 210 degrees).
    let hue = inner(parts.hue);
    for h in [2.0, 60.0, 120.0, 300.0] {
        let x = (hue.min.x + hue.size().x * h / 360.0).floor();
        let p = vec2(x, hue.center().y);
        // The hue at the pixel's centre.
        let want = Color::hsv((x + 0.5 - hue.min.x) / hue.size().x * 360.0, 1.0, 1.0).to_rgba8();
        assert!(
            near(at(&image, p), want, 12),
            "hue {h}: {:?}, want {want:?}",
            at(&image, p)
        );
    }
    // The opacity strip: the checkerboard where clear, the opaque colour
    // where opaque.
    let alpha = inner(parts.alpha.unwrap());
    let clear = [
        vec2(alpha.min.x + 2.0, alpha.min.y + 2.0),
        vec2(alpha.min.x + 2.0, alpha.max.y - 2.0),
    ];
    let (a, b) = (at(&image, clear[0]), at(&image, clear[1]));
    assert!(
        near(a, [204; 4], 6) && near(b, [140; 4], 6),
        "a checkerboard {a:?} {b:?}"
    );
    let opaque = at(&image, vec2(alpha.max.x - 2.0, alpha.center().y));
    assert!(near(opaque, under, 10), "opaque end {opaque:?}, want {under:?}");
    // The palette's swatches.
    let row = ui.rect(parts.palette).unwrap();
    for (i, hex) in PALETTE.iter().enumerate() {
        let p = row.min + vec2(10.0 + 24.0 * i as f32, 10.0);
        let want = Color::hex(*hex).to_rgba8();
        assert!(
            near(at(&image, p), want, 6),
            "swatch {i}: {:?}, want {want:?}",
            at(&image, p)
        );
    }

    let reference = "ui_windows_color_picker";
    check_reference(
        reference,
        &image,
        REFERENCE,
        &format!(
            "UiTheme::dark(), 256x232, an inline colour picker 240 wide with 8 unit padding at hsv(210, 0.6, 0.8) \
             and half opacity: a 110 high saturation-value square in that hue (white top left, the pure hue top \
             right, black along the bottom) with a ring thumb; the hue strip with its thumb at 210 degrees; the \
             opacity strip over a grey checkerboard, clear on the left, the opaque colour on the right, thumb \
             half way; the preview and \"#528fcc80\" in the hex field; four palette swatches red, green, blue, \
             yellow; {PIPELINE}"
        ),
        &painter.gpu.info,
    );
    let (other, ..) = picker_image(&painter, Color::hsv(30.0, 0.6, 0.8).with_alpha(0.5));
    reference_rejects(reference, &other, REFERENCE, "the picker at another hue");
}
