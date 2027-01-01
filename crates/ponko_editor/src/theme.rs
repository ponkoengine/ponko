//! The look of the whole editor in one file: colours, spacing, type sizes
//! and fonts. Nothing else names a colour or a font size; panels and
//! widgets ask [`theme`] for the one they mean. The dark and the light
//! theme fill in the same names.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke,
    TextStyle, Ui, Vec2, style::WidgetVisuals,
};
use serde::{Deserialize, Serialize};

/// Which of the two themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Dark,
    Light,
}

/// Every colour the editor uses, by what it is for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub mode: Mode,
    /// Behind and between the panels.
    pub base: Color32,
    /// A panel's surface.
    pub panel: Color32,
    /// Headers, toolbars, menus: a step above the panel.
    pub raised: Color32,
    /// Text boxes, number fields and lists: a step below the panel.
    pub field: Color32,
    /// Under the pointer.
    pub hover: Color32,
    /// Pressed, or a button that is on.
    pub active: Color32,
    /// Hairlines between areas.
    pub line: Color32,
    pub text: Color32,
    /// Labels and secondary text.
    pub text_dim: Color32,
    /// Hints, disabled things.
    pub text_faint: Color32,
    /// Lines and icons of what is off: too faint to be read.
    pub mark: Color32,
    /// The one colour that calls for attention: the main action, the
    /// selection, the focus ring.
    pub accent: Color32,
    /// Text on [`accent`](Self::accent).
    pub on_accent: Color32,
    /// The background of selected rows.
    pub selected: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub error: Color32,
    /// The axes, X, Y and Z, everywhere they are shown.
    pub axes: [Color32; 3],
    /// Lines that show what something is in line with.
    pub guide: Color32,
    /// Icons of things that are drawn in 2D, in 3D, that give light, and
    /// that hold others.
    pub kind_2d: Color32,
    pub kind_3d: Color32,
    pub kind_light: Color32,
    pub kind_group: Color32,
    /// Behind a 2D level.
    pub view_2d: Color32,
    pub grid: Color32,
}

impl Theme {
    pub const fn of(mode: Mode) -> Self {
        match mode {
            Mode::Dark => Self::DARK,
            Mode::Light => Self::LIGHT,
        }
    }

    pub const DARK: Self = Self {
        mode: Mode::Dark,
        base: rgb(0x131417),
        panel: rgb(0x1c1d21),
        raised: rgb(0x25262b),
        field: rgb(0x141518),
        hover: rgb(0x2e3036),
        active: rgb(0x393b43),
        line: rgb(0x2c2e34),
        text: rgb(0xe6e7ea),
        text_dim: rgb(0xa3a6b0),
        text_faint: rgb(0x8b8e98),
        mark: rgb(0x6d707b),
        accent: rgb(0xf4824a),
        on_accent: rgb(0x1d0f07),
        selected: rgb(0x4a3024),
        ok: rgb(0x6cc083),
        warn: rgb(0xe3b04b),
        error: rgb(0xee6a5f),
        axes: [rgb(0xea6468), rgb(0x78c257), rgb(0x4f8ff0)],
        guide: rgb(0xf062b4),
        kind_2d: rgb(0x79a8f5),
        kind_3d: rgb(0xf0a06f),
        kind_light: rgb(0xedc95e),
        kind_group: rgb(0xa3a6b0),
        view_2d: rgb(0x202126),
        grid: rgb(0x9a9ca6),
    };

    pub const LIGHT: Self = Self {
        mode: Mode::Light,
        base: rgb(0xd5d7dc),
        panel: rgb(0xf4f5f7),
        raised: rgb(0xe7e9ed),
        field: rgb(0xffffff),
        hover: rgb(0xdcdfe5),
        active: rgb(0xcdd1d9),
        line: rgb(0xcfd2d9),
        text: rgb(0x1d1f24),
        text_dim: rgb(0x4c505b),
        text_faint: rgb(0x646873),
        mark: rgb(0x868a96),
        accent: rgb(0xb04300),
        on_accent: rgb(0xffffff),
        selected: rgb(0xf8d9c8),
        ok: rgb(0x25773f),
        warn: rgb(0x8e5f04),
        error: rgb(0xbe372d),
        axes: [rgb(0xc42e33), rgb(0x34761c), rgb(0x2764ca)],
        guide: rgb(0xbd287e),
        kind_2d: rgb(0x2e65c3),
        kind_3d: rgb(0xa5501b),
        kind_light: rgb(0x846306),
        kind_group: rgb(0x4c505b),
        view_2d: rgb(0xe3e5ea),
        grid: rgb(0x6d707b),
    };
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Distances, in points. Everything is spaced with these.
pub mod space {
    pub const XS: f32 = 2.0;
    pub const S: f32 = 4.0;
    pub const M: f32 = 8.0;
    pub const L: f32 = 12.0;
    pub const XL: f32 = 20.0;
    pub const XXL: f32 = 32.0;
    /// The height of a row in a list, a field or a button.
    pub const ROW: f32 = 24.0;
    /// The height of the bar at the top of the window.
    pub const TOP_BAR: f32 = 40.0;
    /// The height of a panel's own toolbar.
    pub const TOOLBAR: f32 = 34.0;
    /// How round corners are: of controls, and of cards and menus.
    pub const ROUND: u8 = 5;
    pub const ROUND_LARGE: u8 = 9;
}

/// Type sizes, in points.
pub mod size {
    pub const SMALL: f32 = 11.5;
    pub const BODY: f32 = 13.0;
    pub const TITLE: f32 = 16.0;
    pub const ICON: f32 = 15.0;
}

/// The family of labels that stand out: panel titles, section names.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

/// The family of headings and main buttons.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// The theme in use.
pub fn theme(ui: &Ui) -> Theme {
    of(ui.ctx())
}

/// As [`theme`], where there is no `Ui`.
pub fn of(ctx: &Context) -> Theme {
    ctx.data(|d| d.get_temp(egui::Id::NULL)).unwrap_or(Theme::DARK)
}

/// Loads the fonts; once, when the editor starts.
pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add("inter", include_bytes!("../assets/fonts/Inter-Regular.ttf"));
    add("inter-medium", include_bytes!("../assets/fonts/Inter-Medium.ttf"));
    add("inter-semibold", include_bytes!("../assets/fonts/Inter-SemiBold.ttf"));
    add("icons", include_bytes!("../assets/fonts/Phosphor.ttf"));
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let family = |first: &str| {
        let mut list = vec![first.to_string(), "icons".to_string()];
        list.extend(fallback.iter().cloned());
        list
    };
    fonts.families.insert(FontFamily::Proportional, family("inter"));
    fonts
        .families
        .insert(FontFamily::Name("medium".into()), family("inter-medium"));
    fonts
        .families
        .insert(FontFamily::Name("semibold".into()), family("inter-semibold"));
    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        mono.insert(1.min(mono.len()), "icons".into());
    }
    ctx.set_fonts(fonts);
}

/// Dresses egui's own widgets in the theme.
pub fn apply(ctx: &Context, mode: Mode) {
    let t = Theme::of(mode);
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, t));
    ctx.set_theme(match mode {
        Mode::Dark => egui::Theme::Dark,
        Mode::Light => egui::Theme::Light,
    });
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, regular(size::SMALL)),
            (TextStyle::Body, regular(size::BODY)),
            (TextStyle::Button, regular(size::BODY)),
            (TextStyle::Heading, semibold(size::TITLE)),
            (TextStyle::Monospace, mono(12.0)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = Vec2::new(space::M - 2.0, space::S);
        s.button_padding = Vec2::new(space::M, 3.0);
        s.interact_size = Vec2::new(28.0, space::ROW);
        s.menu_margin = Margin::same(6);
        s.window_margin = Margin::same(12);
        s.indent = 14.0;
        s.icon_width = 16.0;
        s.icon_width_inner = 9.0;
        s.combo_height = 320.0;
        s.scroll = egui::style::ScrollStyle::thin();
        s.tooltip_width = 320.0;
        style.animation_time = 0.08;
        style.interaction.tooltip_delay = 0.35;
        style.interaction.selectable_labels = false;
        style.url_in_tooltip = true;

        let round = CornerRadius::same(space::ROUND);
        let v = &mut style.visuals;
        v.dark_mode = mode == Mode::Dark;
        v.override_text_color = None;
        v.weak_text_color = Some(t.text_dim);
        v.panel_fill = t.panel;
        v.window_fill = t.raised;
        v.window_stroke = Stroke::new(1.0, t.line);
        v.window_corner_radius = CornerRadius::same(space::ROUND_LARGE);
        v.menu_corner_radius = CornerRadius::same(space::ROUND_LARGE - 2);
        let shadow = Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(if v.dark_mode { 120 } else { 50 }),
        };
        v.window_shadow = shadow;
        v.popup_shadow = shadow;
        v.extreme_bg_color = t.field;
        v.text_edit_bg_color = Some(t.field);
        v.faint_bg_color = t.raised;
        v.code_bg_color = t.field;
        v.warn_fg_color = t.warn;
        v.error_fg_color = t.error;
        v.hyperlink_color = t.accent;
        v.selection.bg_fill = t.selected;
        v.selection.stroke = Stroke::new(1.0, t.accent);
        v.indent_has_left_vline = false;
        v.striped = false;
        v.interact_cursor = None;
        v.disabled_alpha = 0.45;
        let widget = |fill: Color32, text: Color32, line: Color32| WidgetVisuals {
            bg_fill: fill,
            weak_bg_fill: fill,
            bg_stroke: Stroke::new(1.0, line),
            corner_radius: round,
            fg_stroke: Stroke::new(1.0, text),
            expansion: 0.0,
        };
        v.widgets.noninteractive = widget(t.panel, t.text, t.line);
        v.widgets.inactive = widget(t.raised, t.text, t.line);
        v.widgets.hovered = widget(t.hover, t.text, t.active);
        v.widgets.active = widget(t.active, t.text, t.accent);
        v.widgets.open = widget(t.hover, t.text, t.active);
    });
}

/// How docked tabs look.
pub fn dock_style(ctx: &Context) -> egui_dock::Style {
    let t = of(ctx);
    let mut style = egui_dock::Style::from_egui(&ctx.global_style());
    style.dock_area_padding = Some(Margin::ZERO);
    style.main_surface_border_stroke = Stroke::NONE;
    style.separator.width = 4.0;
    style.separator.extra_interact_width = 4.0;
    style.separator.color_idle = t.base;
    style.separator.color_hovered = t.active;
    style.separator.color_dragged = t.accent;
    style.tab_bar.bg_fill = t.base;
    style.tab_bar.height = 30.0;
    style.tab_bar.hline_color = Color32::TRANSPARENT;
    style.tab_bar.corner_radius = CornerRadius::ZERO;
    style.tab_bar.fill_tab_bar = false;
    // egui_dock 0.22 gives this bar the same id in two floating windows,
    // which egui stops at in a debug build. The wheel scrolls the tabs.
    style.tab_bar.show_scroll_bar_on_overflow = false;
    style.tab.hline_below_active_tab_name = false;
    style.tab.spacing = 1.0;
    let top = CornerRadius {
        nw: space::ROUND + 1,
        ne: space::ROUND + 1,
        sw: 0,
        se: 0,
    };
    let tab = |fill: Color32, text: Color32| egui_dock::TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: top,
        bg_fill: fill,
        text_color: text,
    };
    style.tab.active = tab(t.panel, t.text);
    style.tab.focused = tab(t.panel, t.text);
    style.tab.active_with_kb_focus = tab(t.panel, t.text);
    style.tab.focused_with_kb_focus = tab(t.panel, t.text);
    style.tab.inactive = tab(t.base, t.text_dim);
    style.tab.inactive_with_kb_focus = tab(t.base, t.text_dim);
    style.tab.hovered = tab(t.raised, t.text);
    style.tab.tab_body.inner_margin = Margin::ZERO;
    style.tab.tab_body.stroke = Stroke::NONE;
    style.tab.tab_body.corner_radius = CornerRadius::ZERO;
    style.tab.tab_body.bg_fill = t.panel;
    style.buttons.close_tab_color = t.text_faint;
    style.buttons.close_tab_active_color = t.text;
    style.buttons.close_tab_bg_fill = t.hover;
    style.overlay.selection_color = t.accent.gamma_multiply(0.25);
    style.overlay.button_color = t.accent;
    style
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menus::styles::look::contrast;

    /// What the guidelines for readable text ask for (WCAG 2, AA).
    const READABLE: f32 = 4.5;

    #[test]
    fn all_text_can_be_read() {
        for t in [Theme::DARK, Theme::LIGHT] {
            let mut inks = vec![
                ("text", t.text),
                ("text_dim", t.text_dim),
                ("text_faint", t.text_faint),
                ("accent", t.accent),
                ("ok", t.ok),
                ("warn", t.warn),
                ("error", t.error),
                ("guide", t.guide),
                ("kind_2d", t.kind_2d),
                ("kind_3d", t.kind_3d),
                ("kind_light", t.kind_light),
                ("kind_group", t.kind_group),
            ];
            inks.extend(["x", "y", "z"].into_iter().zip(t.axes));
            for (on, back) in [("panel", t.panel), ("raised", t.raised), ("field", t.field)] {
                for (name, ink) in &inks {
                    let is = contrast(*ink, back);
                    assert!(is >= READABLE, "{:?}: {name} on {on} is {is:.2}", t.mode);
                }
            }
            // Names of rows and tabs, whatever they are on.
            let states = [t.base, t.view_2d, t.hover, t.active, t.selected];
            for (ink, back) in states.iter().flat_map(|back| [(t.text, back), (t.text_dim, back)]) {
                assert!(contrast(ink, *back) >= READABLE, "{:?}: {ink:?} on {back:?}", t.mode);
            }
            assert!(contrast(t.on_accent, t.accent) >= READABLE, "{:?}", t.mode);
        }
    }
}
