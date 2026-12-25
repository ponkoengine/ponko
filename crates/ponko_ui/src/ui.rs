//! The UI's tree of widgets: `ponko::ui` has the documentation.

#[doc(hidden)]
pub mod access;
#[cfg(feature = "accessibility")]
#[doc(hidden)]
pub mod access_kit;
#[cfg(feature = "accessibility")]
#[doc(hidden)]
pub mod access_native;
#[doc(hidden)]
pub mod anim;
#[doc(hidden)]
pub mod build;
#[doc(hidden)]
pub mod chart;
#[doc(hidden)]
pub mod check;
mod clipboard;
#[doc(hidden)]
pub mod color_picker;
#[doc(hidden)]
pub mod events;
#[doc(hidden)]
pub mod file;
#[doc(hidden)]
pub mod file_parts;
#[doc(hidden)]
pub mod file_rows;
#[doc(hidden)]
pub mod file_text;
#[doc(hidden)]
pub mod file_tools;
#[doc(hidden)]
pub mod file_tree;
#[doc(hidden)]
pub mod file_when;
#[doc(hidden)]
pub mod flick;
#[doc(hidden)]
pub mod fly;
#[doc(hidden)]
pub mod group_fade;
#[doc(hidden)]
pub mod image;
#[doc(hidden)]
pub mod immediate;
#[doc(hidden)]
pub mod keyboard;
#[doc(hidden)]
pub mod layout;
#[doc(hidden)]
pub mod navigation;
#[doc(hidden)]
pub mod pin;
#[doc(hidden)]
pub mod player;
#[doc(hidden)]
pub mod retained;
#[doc(hidden)]
pub mod retained_ime;
#[doc(hidden)]
pub mod retained_layout;
#[doc(hidden)]
pub mod retained_locale;
#[doc(hidden)]
pub mod rich;
#[doc(hidden)]
pub mod rich_actions;
#[doc(hidden)]
pub mod same_frame;
#[doc(hidden)]
pub mod sounds;
#[doc(hidden)]
pub mod still;
#[doc(hidden)]
pub mod table;
#[doc(hidden)]
pub mod text_input;
#[doc(hidden)]
pub mod theme_file;
#[doc(hidden)]
pub mod toast;
#[doc(hidden)]
pub mod widget_look;
#[doc(hidden)]
pub mod widgets;
#[doc(hidden)]
pub mod window;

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
pub use fly::fan;
pub use image::UiImage;
pub use immediate::{UiImmediate, UiStyle};
pub use keyboard::OnscreenKeyboard;
pub use layout::{UiAlign, UiCorners, UiPin, UiSpread};
pub use navigation::{UiDirection, UiHeldInput};
pub use pin::{BehindWalls, PinEach, PinOffset, UiWorldPin};
pub(crate) use ponko_input::ui::UiUsed;
pub use ponko_input::ui::{UiDevice, UiNavigation};
pub use retained::{ScreenMode, Ui, UiEvent, UiId, UiInput, UiPaint, UiWidget};
pub use rich_actions::GlyphPictures;
pub use sounds::UiSounds;
pub use table::{UiColumn, UiSortDirection, UiTableOptions};
pub use toast::{ToastBuilder, ToastKind, ToastPlace};
pub use widgets::UiAxis;
pub use window::{UiWindowLayout, UiWindowOptions};

pub use taffy as unstable_taffy;
