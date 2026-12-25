//! [`Ui`]: the screen's UI, as `ctx.ui`.
//!
//! See [User interfaces](https://ponko.dev/guide/ui.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `ui.md`. Game: Coin Dash and Ember Hop, packaged
//! and played by the list of checks (recorded on macOS) (Coin Dash's menus and settings). Tests:
//! `tests/ui_retained.rs`, `tests/ui.rs`, `tests/coin_dash_menus.rs`, `ui_render_test.rs`.
//! Platforms: Linux, macOS and Windows, headless (the workspace tests in the list of checks).
//! Graphics: the packaged games run in a window on Linux (software Vulkan under Xvfb), macOS and
//! Windows (DirectX 12, WARP when there is no GPU); Coin Dash also runs in headless Chromium and
//! WebKit on WebGL2; offscreen render tests, required on Windows (DirectX 12 on the WARP software
//! adapter) and run on Linux and macOS only where a GPU is found. Missing: screen readers are
//! checked by hand (Screen reader records). Also missing: a run on Linux and Windows recorded under
//! `check-results/` for this release (#500, #528); the level is tested until it lands (#474).
//!
//! **What lives here.** The retained widget tree with its screen stack,
//! focus and queued events ([`Ui`]); who has the pointer and the keyboard
//! ([`Ui::wants_pointer`], [`Ui::wants_keyboard`], [`Ui::wheel_consumed`]); and the immediate
//! widgets for debug overlays, `ctx.ui.immediate` ([`UiImmediate`]), with
#![cfg_attr(
    feature = "3d",
    doc = " their [`UiStyle`]. A [`d3::UiPanel`](crate::d3::UiPanel) (feature `3d`) carries a tree of its own for a"
)]
#![cfg_attr(
    not(feature = "3d"),
    doc = " their [`UiStyle`]. A `d3::UiPanel` (feature `3d`) carries a tree of its own for a"
)]
//! surface in the 3D world.
//!
//! **When to call it.** Build the tree in setup, then change its text,
//! values and screens from any system. The engine lays it out and feeds it
//! input before the frame's systems, so events queued this frame are read
//! with [`Ui::events`] in a frame or simulation system, and it is drawn
//! above the scene after them. Immediate widgets are drawn the frame they
//! are called: call them every frame from a frame system.
//!
//! **What it needs.** Nothing to build and query: the tree lays itself out
//! and takes input without a window, so tests drive it headless. Drawing
//! needs a window. The immediate widgets are drawn through
//! [`ctx.immediate_ui()`](crate::ctx::Ctx::immediate_ui), which lends them the
//! graphics and input services, so `ctx.ui` holds none of them and borrows
//! apart from the world and the other services: read its events while
//! playing sounds or changing entities.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn menu(ctx: &mut Ctx) {
//!     let click = *ctx.world.resource::<Sound>();
//!     // `ctx.ui` and `ctx.audio` are separate fields.
//!     for event in ctx.ui.events() {
//!         if let ponko::ui::UiEvent::Clicked(_) = event {
//!             ctx.audio.play(click);
//!         }
//!     }
//! }
//!
//! Game::new("ui", 320, 240).sim_system(menu).run_headless_with(1, |ctx| {
//!     let click = ctx.audio.create(8000, &[0.0; 80]);
//!     ctx.world.insert_resource(click);
//!     let start = ctx.ui.add(ponko::ui::UiWidget::Button, ponko::ui::UiLayout::auto());
//!     ctx.ui.push_modeless(start);
//! });
//! ```
//!
//! Layout is delegated to [Taffy](https://docs.rs/taffy/0.15.1/taffy/), which
//! provides flexbox/grid without owning rendering or an event loop. The
//! engine's sprites and text render the widgets.
//! [Egui](https://github.com/emilk/egui) is easy to embed but
//! immediate-mode; it remains the inspector rather than the game UI.
//! [Xilem/Masonry](https://docs.rs/xilem/latest/xilem/) is retained but its
//! standard integration brings Vello rendering and winit window handling.
//! An owned tree plus Taffy keeps game textures, styling and input ownership
//! in one place while using a proven layout implementation.
//!
//! UI is drawn in window pixels on top of everything, built from sprites, so
//! it batches with everything else.

#![deny(missing_docs)]

use crate::color::Color;

/// Colors and sizes of the immediate widgets:
/// [`ctx.ui.immediate.style`](UiImmediate::style). The screen's [`UiTheme`]
/// sets them together with the retained tree ([`Ui::set_theme`]), and its
/// [`Ui::set_scale`] scales them.
///
/// ```
/// # use ponko::prelude::*;
/// # fn setup(ctx: &mut Ctx) {
/// ctx.ui.immediate.style.accent = Color::hex(0x2e8b57);
/// ctx.ui.immediate.style.text_size = 18.0;
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiStyle {
    /// A panel's background.
    pub panel: Color,
    /// A button's background.
    pub button: Color,
    /// A button's background while the mouse is over it.
    pub button_hovered: Color,
    /// A button's background while held down.
    pub button_pressed: Color,
    /// Used for highlights, such as a button's outline while hovered.
    pub accent: Color,
    /// Text color.
    pub text: Color,
    /// Text size in UI units: pixels at the default [`Ui::set_scale`], and
    /// scaled with it.
    pub text_size: f32,
    /// Space between a panel's edge and its contents, in UI units (scaled
    /// like the text size).
    pub padding: f32,
}

impl Default for UiStyle {
    fn default() -> Self {
        Self {
            panel: Color::rgba(0.08, 0.09, 0.12, 0.85),
            button: Color::rgba(0.20, 0.22, 0.28, 1.0),
            button_hovered: Color::rgba(0.27, 0.30, 0.38, 1.0),
            button_pressed: Color::rgba(0.15, 0.16, 0.21, 1.0),
            accent: Color::hex(0xf28c28),
            text: Color::rgba(0.93, 0.93, 0.95, 1.0),
            text_size: 16.0,
            padding: 10.0,
        }
    }
}

/// Engine-side UI state that lives across frames.
#[derive(Default)]
pub(crate) struct UiState {
    pub(crate) retained_spare: Option<Ui>,
    pub(crate) retained_input_text: String,
    /// Reused for the IME preedit handed to the retained UI.
    pub(crate) retained_preedit: String,
    /// Reused for a text input's text with its preedit spliced in.
    pub(crate) shown_scratch: String,
    /// Reused for laying out rich text to draw it.
    pub(crate) rich_layout: rich::RichLayout,
    /// The glyphs of the UI node drawn now, handed to it after drawing.
    pub(crate) glyphs: retained_draw::Glyphs,
    /// What keys and buttons are called now.
    pub(crate) names: std::sync::Arc<crate::input::binding_names::BindingNames>,
    /// The `Strings` revision the retained UI was last localized to.
    pub(crate) localized: u64,
    /// The retained UI allowed IME for its focused text input.
    pub(crate) ime_owned: bool,
    /// A click (and typed text) an input scenario asked for, applied by the
    /// retained UI's next frame.
    pub(crate) scripted: Option<retained_draw::ScriptedClick>,
    /// The on-screen keyboard, while it is open.
    pub(crate) keyboard: Option<Box<keyboard::Board>>,
    /// The on-screen touch controls' nodes.
    pub(crate) touch: touch::TouchControlsUi,
    /// World-space panels' input and drawing.
    #[cfg(feature = "3d")]
    pub panels: panel3d::Panels,
    /// Groups fading as one image: this frame's layers.
    pub(crate) fade: group_fade::FadeLayers,
    /// The colour pickers' gradient textures.
    pub(crate) colors: color_picker::ColorTextures,
    /// Reused for laying out a chart's axis labels and tooltip.
    pub(crate) chart_glyphs: Vec<crate::gfx::GlyphQuad>,
}

mod access;
#[cfg(feature = "accessibility")]
mod access_kit;
#[cfg(feature = "accessibility")]
mod access_native;
mod anim;
mod build;
mod chart;
mod check;
mod color_picker;
#[cfg(all(test, feature = "3d"))]
mod dense_alloc_tests;
mod events;
mod file;
mod file_parts;
mod file_rows;
mod file_text;
mod file_tools;
mod file_tree;
mod file_when;
mod flick;
mod fly;
mod group_fade;
mod image;
mod immediate;
mod keyboard;
mod layout;
mod navigation;
#[cfg(feature = "3d")]
pub(crate) mod panel3d;
#[cfg(feature = "3d")]
mod panel_ui;
#[cfg(feature = "3d")]
pub use panel_ui::PanelUi;
mod pin;
#[cfg(test)]
mod pixel_snap_tests;
mod player;
mod retained;
mod retained_draw;
mod retained_ime;
mod retained_layout;
mod retained_locale;
mod rich;
mod rich_actions;
mod same_frame;
mod sounds;
mod still;
mod table;
mod text_input;
mod theme_file;
mod toast;
pub mod touch;
mod widgets;
mod widgets_draw;
mod window;
pub use access::{
    UiAccessAction, UiAccessChanges, UiAccessNode, UiAccessTracker, UiAccessTree, UiAccessValue, UiLive, UiRole,
};
#[cfg(feature = "accessibility")]
pub use access_native::UiAccessAdapter;
pub use anim::{UiDrawn, UiProperty, UiRepeat, UiScreenTransition, UiTimeline, UiTransition, UiTween, UiValue};
pub use build::{UiBuilder, UiLayout, UiTheme};
pub use chart::{UiChartKind, UiChartOptions};
pub use check::{UiFlaw, UiFlawKind, UiLimits};
pub use color_picker::{UiColorPickerOptions, UiColorPickerParts};
pub use file::{UiFile, UiFileNames};
pub use file_rows::UiRow;
pub use file_tools::{UiFileNode, UiPose, UiShown, patched_text};
pub use file_tree::UiVar;
pub(crate) use file_tree::{UiFilesHome, load_ui_files};
pub use file_when::UiDevice;
pub use fly::fan;
pub use image::UiImage;
pub use immediate::{UiImmediate, UiImmediateFrame};
pub use keyboard::OnscreenKeyboard;
pub use layout::{UiAlign, UiCorners, UiPin, UiSpread};
pub use navigation::{UiDirection, UiHeldInput, UiNavigation};
pub(crate) use pin::follow_world;
pub use pin::{BehindWalls, PinEach, PinOffset, UiWorldPin};
pub(crate) use retained::UiUsed;
pub use retained::{ScreenMode, Ui, UiEvent, UiId, UiInput, UiPaint, UiWidget};
pub use sounds::UiSounds;
pub use table::{UiColumn, UiSortDirection, UiTableOptions};
pub(crate) use theme_file::FORMAT as THEME_FORMAT;
pub use toast::{ToastBuilder, ToastKind, ToastPlace};
pub use widgets::UiAxis;
pub use window::{UiWindowLayout, UiWindowOptions};

/// Unstable: the [Taffy](https://docs.rs/taffy/0.15.1/taffy/) layout crate
/// behind [`UiLayout`], for the settings its presets and refinements don't
/// cover ([`UiLayout::unstable_custom`], [`UiLayout::unstable_style_mut`]).
/// Not covered by ponko's stability promise: its types change when ponko upgrades Taffy.
/// Prefer [`UiLayout`]'s own methods.
pub use taffy as unstable_taffy;
