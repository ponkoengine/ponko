//! [`Ui`]: the screen's UI, as `ctx.ui`.
//!
//! ```
//! use ponko::prelude::*;
//!
//! use ponko::ui::{UiId, UiLayout};
//!
//! struct Continue(UiId);
//!
//! fn open_menu(ctx: &mut Ctx) {
//!     let menu = ctx.ui.root().layout(UiLayout::centered(300.0, 214.0).padding(24.0).gap(10.0)).id();
//!     ctx.ui.title(menu, "Paused");
//!     let go_on = ctx.ui.button(menu, "Continue").primary().focused().id();
//!     ctx.ui.push_modal(menu);
//!     ctx.world.insert_resource(Continue(go_on));
//! }
//!
//! fn menu(ctx: &mut Ctx) {
//!     let go_on = ctx.world.resource::<Continue>().0;
//!     if ctx.ui.clicked(go_on) { /* close it */ }
//! }
//! ```
//!
//! See [User interfaces](https://ponko.dev/guide/ui.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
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
    pub(crate) names: std::sync::Arc<ponko_ui::binding_names::BindingNames>,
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
    pub(crate) colors: color_picker_draw::ColorTextures,
    /// Reused for laying out a chart's axis labels and tooltip.
    pub(crate) chart_glyphs: Vec<crate::gfx::GlyphQuad>,
}

mod chart_draw;
#[cfg(test)]
mod clipboard_tests;
mod color_picker_draw;
#[cfg(all(test, feature = "3d"))]
mod dense_alloc_tests;
mod file_load;
mod follow;
mod group_fade;
mod immediate;
mod keyboard;
#[cfg(feature = "3d")]
pub(crate) mod panel3d;
#[cfg(feature = "3d")]
mod panel_ui;
#[cfg(test)]
mod pixel_snap_tests;
mod retained_draw;
mod same_frame;
mod table_draw;
pub mod touch;
mod widgets_draw;
mod window_draw;
pub(crate) use file_load::{UiFilesHome, load_ui_files};
pub(crate) use follow::follow_world;
pub use immediate::UiImmediateFrame;
#[cfg(feature = "3d")]
pub use panel_ui::PanelUi;
pub use ponko_input::ui::{UiDevice, UiNavigation};
#[cfg(feature = "accessibility")]
pub use ponko_ui::ui::UiAccessAdapter;
pub(crate) use ponko_ui::ui::*;
pub use ponko_ui::ui::{
    BehindWalls, GlyphPictures, OnscreenKeyboard, PinEach, PinOffset, ScreenMode, ToastBuilder, ToastKind, ToastPlace,
    Ui, UiAccessAction, UiAccessChanges, UiAccessNode, UiAccessTracker, UiAccessTree, UiAccessValue, UiAlign, UiAxis,
    UiBuilder, UiChartKind, UiChartOptions, UiColorPickerOptions, UiColorPickerParts, UiColumn, UiCorners, UiDirection,
    UiDrawn, UiEvent, UiFile, UiFileNames, UiFileNode, UiFlaw, UiFlawKind, UiHeldInput, UiId, UiImage, UiImmediate,
    UiInput, UiLayout, UiLimits, UiLive, UiPaint, UiPin, UiPose, UiProperty, UiRepeat, UiRole, UiRow,
    UiScreenTransition, UiShown, UiSortDirection, UiSounds, UiSpread, UiStyle, UiTableOptions, UiTheme, UiTimeline,
    UiTransition, UiTween, UiValue, UiVar, UiWidget, UiWindowLayout, UiWindowOptions, UiWorldPin, fan, patched_text,
};

/// Plays what a UI wants to be heard.
fn play_sound(now: sounds::UiSoundNow, audio: &mut crate::audio::Audio) {
    use crate::audio::{AudioEffects, SoundParams};
    if audio.is_live(now.sound) {
        let params = SoundParams::default().with_volume(now.volume).with_speed(now.speed);
        audio.play_on(now.sound, params, now.bus, AudioEffects::default());
    }
}

/// Unstable: the [Taffy](https://docs.rs/taffy/0.15.1/taffy/) layout crate
/// behind [`UiLayout`], for the settings its presets and refinements don't
/// cover ([`UiLayout::unstable_custom`], [`UiLayout::unstable_style_mut`]).
/// Not covered by ponko's stability promise: its types change when ponko upgrades Taffy.
/// Prefer [`UiLayout`]'s own methods.
pub use ponko_ui::ui::unstable_taffy;
