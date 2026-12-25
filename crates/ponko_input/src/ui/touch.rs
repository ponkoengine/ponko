//! On-screen controls for touch screens: which there are, how they look and
//! where they sit. `ponko::ui::touch` has the documentation and draws them.

mod layout;

pub use layout::{TouchAdjust, TouchLayout, TouchPlace, TouchStyle};

use glam::{Vec2, vec2};

pub use crate::input::touch::TouchShow;
use crate::input::touch::{Zone, ZoneKind};
use crate::rect::Rect;

/// A control of a [`TouchControls`] set.
#[derive(Debug, Clone, PartialEq)]
#[doc(hidden)]
pub enum Spec {
    /// A stick in a bottom corner (`right`: the right one).
    Stick { action: String, right: bool },
    /// A round button at the bottom right.
    Button { action: String, label: String },
    /// A small button at the top right.
    Corner { action: String, label: String },
}

impl Spec {
    #[doc(hidden)]
    pub fn action(&self) -> &str {
        match self {
            Spec::Stick { action, .. } | Spec::Button { action, .. } | Spec::Corner { action, .. } => action,
        }
    }
}

/// A set of on-screen controls, each bound to an action by name, for
/// [`Input::set_touch_controls`](crate::input::Input::set_touch_controls). Build it once in setup; the order buttons
/// are added in is the order they are placed in, from the bottom-right
/// corner out (put the most used first).
///
/// - A **stick** ([`stick`](Self::stick), [`right_stick`](Self::right_stick))
///   drives an `Axis2` action with its direction and how far it is pushed
///   (length up to 1, y down, a small deadzone), like a gamepad stick; bound
///   to an `Axis` action it gives its x.
/// - A **button** ([`button`](Self::button), [`corner_button`](Self::corner_button))
///   holds a `Button` action down while a finger is on it (an `Axis`
///   action reads 1).
///
/// An action the map doesn't have yet is picked up when it is set.
///
/// ```
/// use ponko::ui::touch::{TouchControls, TouchShow};
/// let controls = TouchControls::new()
///     .stick("move")
///     .button("jump", "A")
///     .button("attack", "B")
///     .corner_button("pause", "II")
///     .show(TouchShow::Auto);
/// assert_eq!(controls.len(), 4);
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TouchControls {
    #[doc(hidden)]
    pub specs: Vec<Spec>,
    pub(crate) show: TouchShow,
    #[doc(hidden)]
    pub over_screens: bool,
    /// Every control's look.
    style: TouchStyle,
    /// Controls with a look of their own, by action.
    styles: Vec<(String, TouchStyle)>,
    /// Controls the game placed, by action.
    places: Vec<(String, TouchPlace)>,
}

impl TouchControls {
    /// No controls, shown on touch devices ([`TouchShow::Auto`]).
    pub fn new() -> Self {
        Self::default()
    }
    /// A stick at the bottom left, driving `action`.
    #[must_use]
    pub fn stick(mut self, action: impl Into<String>) -> Self {
        self.specs.push(Spec::Stick {
            action: action.into(),
            right: false,
        });
        self
    }
    /// A stick at the bottom right, driving `action` (a camera, aiming):
    /// the buttons move up above it.
    #[must_use]
    pub fn right_stick(mut self, action: impl Into<String>) -> Self {
        self.specs.push(Spec::Stick {
            action: action.into(),
            right: true,
        });
        self
    }
    /// A round button at the bottom right showing `label`, holding `action`.
    #[must_use]
    pub fn button(mut self, action: impl Into<String>, label: impl Into<String>) -> Self {
        self.specs.push(Spec::Button {
            action: action.into(),
            label: label.into(),
        });
        self
    }
    /// A small button at the top right showing `label`, for `action`s
    /// pressed now and then (pause, a menu, the map).
    #[must_use]
    pub fn corner_button(mut self, action: impl Into<String>, label: impl Into<String>) -> Self {
        self.specs.push(Spec::Corner {
            action: action.into(),
            label: label.into(),
        });
        self
    }
    /// When they are shown (and take touches): [`TouchShow::Auto`], the
    /// default, shows them on touch devices only.
    #[must_use]
    pub fn show(mut self, show: TouchShow) -> Self {
        self.show = show;
        self
    }
    /// Keeps the controls up (and taking touches) while a retained UI
    /// screen is open. By default they step aside while one is (a title
    /// menu, a pause dialog, a settings page), so the fingers press the
    /// menu's buttons; HUDs don't count. For a game that plays with a
    /// screen up (its in-game buttons on a modeless screen), turn this on.
    #[must_use]
    pub fn over_screens(mut self, on: bool) -> Self {
        self.over_screens = on;
        self
    }
    /// How every control looks (the engine's see-through white discs by
    /// default): colors, images, size. See [`TouchStyle`].
    #[must_use]
    pub fn style(mut self, style: TouchStyle) -> Self {
        self.style = style;
        self
    }
    /// How the control driving `action` looks, over [`style`](Self::style).
    #[must_use]
    pub fn control_style(mut self, action: impl Into<String>, style: TouchStyle) -> Self {
        let action = action.into();
        self.styles.retain(|(a, _)| *a != action);
        self.styles.push((action, style));
        self
    }
    /// Puts the control driving `action` at `place` instead of where the
    /// engine lays it out. The player can still move it
    /// ([`TouchLayout`]).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::touch::{TouchControls, TouchPlace, TouchShow};
    /// Game::new("touch", 960, 540).run_headless_with(0, |ctx| {
    ///     // The jump button low in the middle of the right half.
    ///     let jump = TouchPlace::new(vec2(0.75, 1.0), vec2(0.0, -60.0));
    ///     ctx.input.set_touch_controls(TouchControls::new().button("jump", "A").place("jump", jump).show(TouchShow::Always));
    ///     assert_eq!(ctx.input.touch_control_center("jump"), Some(vec2(720.0, 480.0)));
    /// });
    /// ```
    #[must_use]
    pub fn place(mut self, action: impl Into<String>, place: TouchPlace) -> Self {
        let action = action.into();
        self.places.retain(|(a, _)| *a != action);
        self.places.push((action, place));
        self
    }
    /// How the control driving `action` looks: its own style, or the set's.
    #[must_use]
    pub fn style_of(&self, action: &str) -> TouchStyle {
        self.styles
            .iter()
            .find(|(a, _)| a == action)
            .map_or(self.style, |(_, s)| *s)
    }
    /// Where the game put the control driving `action`, if it placed it.
    #[must_use]
    pub fn place_of(&self, action: &str) -> Option<TouchPlace> {
        self.places.iter().find(|(a, _)| a == action).map(|(_, p)| *p)
    }
    /// How many controls the set has.
    pub fn len(&self) -> usize {
        self.specs.len()
    }
    /// Whether the set has none.
    pub fn is_empty(&self) -> bool {
        self.specs.is_empty()
    }
}

/// `centre` moved so a disc of `radius` around it is inside a view `view`
/// large (where it fits).
fn keep_inside(centre: Vec2, radius: f32, view: Vec2) -> Vec2 {
    let axis = |c: f32, size: f32| {
        if size >= 2.0 * radius {
            c.clamp(radius, size - radius)
        } else {
            c
        }
    };
    vec2(axis(centre.x, view.x), axis(centre.y, view.y))
}

/// Where each control goes, in UI units, for a view `view` units large:
/// `(centre, radius, reach)`, in the order of `specs`.
fn place(specs: &[Spec], view: Vec2) -> Vec<(Vec2, f32, f32)> {
    let base = view.x.min(view.y);
    let stick = (base * 0.14).clamp(44.0, 96.0);
    let button = (base * 0.075).clamp(26.0, 48.0);
    // 44 across is what a finger hits without looking.
    let corner = (base * 0.045).clamp(22.0, 28.0);
    let margin = (base * 0.04).clamp(12.0, 32.0);
    let right_stick = specs.iter().any(|s| matches!(s, Spec::Stick { right: true, .. }));
    let first_button = if right_stick {
        vec2(view.x - margin - button, view.y - 2.0 * margin - 2.0 * stick - button)
    } else {
        vec2(view.x - margin - button, view.y - margin - button)
    };
    let (mut buttons, mut corners) = (0, 0);
    specs
        .iter()
        .map(|spec| match spec {
            Spec::Stick { right, .. } => {
                let x = if *right {
                    view.x - margin - stick
                } else {
                    margin + stick
                };
                (vec2(x, view.y - margin - stick), stick, stick * 1.6)
            }
            Spec::Button { .. } => {
                buttons += 1;
                let (column, row) = ((buttons - 1) % 2, (buttons - 1) / 2);
                let offset = vec2(
                    -(column as f32) * 2.3 * button,
                    -(row as f32) * 2.3 * button - column as f32 * 0.9 * button,
                );
                (first_button + offset, button, button * 1.25)
            }
            Spec::Corner { .. } => {
                let i = corners as f32;
                corners += 1;
                (
                    vec2(
                        view.x - margin - corner - i * (2.0 * corner + margin / 2.0),
                        margin + corner,
                    ),
                    corner,
                    corner * 1.5,
                )
            }
        })
        .collect()
}

/// The input zones of `controls`, not placed yet.
#[doc(hidden)]
pub fn zones(controls: &TouchControls) -> Vec<Zone> {
    controls
        .specs
        .iter()
        .map(|spec| Zone {
            kind: match spec {
                Spec::Stick { .. } => ZoneKind::Stick,
                _ => ZoneKind::Button,
            },
            action: spec.action().to_string(),
            slot: None,
            center: Vec2::ZERO,
            radius: 1.0,
            reach: 0.0,
            deadzone: 0.1,
            touch: None,
            holders: 0,
            value: Vec2::ZERO,
            shown: true,
        })
        .collect()
}

/// Places `zones` (those of `controls`) in `area` of the window (its safe
/// area, in window pixels) at UI scale `scale`, in window pixels: where the
/// engine lays them out, or where the game put them, or where the player
/// moved them, at the sizes of their style and the player's layout, inside
/// the area. The view their places count from is the area.
#[doc(hidden)]
pub fn place_zones(controls: &TouchControls, layout: &TouchLayout, zones: &mut [Zone], area: Rect, scale: f32) {
    let scale = scale.max(1e-3);
    let view = area.size() / scale;
    let spots = place(&controls.specs, view);
    for ((zone, spec), (centre, radius, reach)) in zones.iter_mut().zip(&controls.specs).zip(spots) {
        let action = spec.action();
        let adjust = layout.adjusted(action);
        let style = controls.style_of(action).size;
        let size = (if style.is_finite() { style.max(0.1) } else { 1.0 }) * layout.size * adjust.size;
        let (radius, reach) = (radius * size, reach * size);
        let centre = adjust
            .place
            .or_else(|| controls.place_of(action))
            .map_or(centre, |p| p.centre(view));
        zone.center = area.min + keep_inside(centre, radius, view) * scale;
        zone.radius = radius * scale;
        zone.reach = reach * scale;
    }
}

/// Where the centre of a control `radius` window pixels large dragged to
/// `at` goes, in window pixels: inside the area of the window the controls
/// are placed in (`view.0`, its safe area).
pub(crate) fn drag_to(at: Vec2, radius: f32, view: (Rect, f32)) -> Vec2 {
    let area = view.0;
    area.min + keep_inside(at - area.min, radius, area.size())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_sit_in_their_corners_inside_the_view() {
        let specs = TouchControls::new()
            .stick("move")
            .button("a", "A")
            .button("b", "B")
            .button("c", "C")
            .corner_button("pause", "II")
            .corner_button("map", "M")
            .specs;
        let view = vec2(960.0, 540.0);
        let spots = place(&specs, view);
        for &(c, r, reach) in &spots {
            assert!(
                c.x - r >= 0.0 && c.y - r >= 0.0 && c.x + r <= view.x && c.y + r <= view.y,
                "{c} {r}"
            );
            assert!(reach >= r);
        }
        let (stick, a, b, c, pause, map) = (spots[0].0, spots[1].0, spots[2].0, spots[3].0, spots[4].0, spots[5].0);
        assert!(stick.x < view.x / 4.0 && stick.y > view.y * 0.6, "bottom left: {stick}");
        assert!(a.x > view.x * 0.8 && a.y > view.y * 0.75, "bottom right: {a}");
        assert!(b.x < a.x && b.y < a.y, "the second left of and above the first");
        assert!(c.y < a.y - 2.0 * spots[1].1, "the third above the first");
        assert!(
            pause.y < view.y / 4.0 && pause.x > map.x,
            "corner buttons from the right"
        );
        // No two overlap.
        for i in 0..spots.len() {
            for j in i + 1..spots.len() {
                let (a, b) = (spots[i], spots[j]);
                assert!(a.0.distance(b.0) >= a.1 + b.1, "{i} and {j} overlap");
            }
        }
    }

    #[test]
    fn a_right_stick_lifts_the_buttons_above_it() {
        let specs = TouchControls::new()
            .stick("move")
            .right_stick("look")
            .button("jump", "A")
            .specs;
        let spots = place(&specs, vec2(1280.0, 720.0));
        let (look, jump) = (spots[1], spots[2]);
        assert!(look.0.x > 1000.0);
        assert!(jump.0.y + jump.1 <= look.0.y - look.1, "the button is above the stick");
    }

    #[test]
    fn a_control_the_player_moved_keeps_its_distance_from_its_corner_when_the_window_changes() {
        let controls = TouchControls::new().stick("move").button("jump", "A");
        let mut layout = TouchLayout::default();
        // 100 left of and 80 above the bottom right corner, at UI scale 2.
        layout.adjust("jump").place = Some(TouchPlace::nearest_corner(vec2(380.0, 190.0), vec2(480.0, 270.0)));
        let mut zones = zones(&controls);
        place_zones(&controls, &layout, &mut zones, Rect::new(0.0, 0.0, 960.0, 540.0), 2.0);
        assert_eq!(zones[1].center, vec2(760.0, 380.0));
        // The phone turns: the same distance from the same corner.
        place_zones(&controls, &layout, &mut zones, Rect::new(0.0, 0.0, 540.0, 960.0), 2.0);
        assert_eq!(zones[1].center, vec2(340.0, 800.0));
        // A view too small for it: moved in.
        place_zones(&controls, &layout, &mut zones, Rect::new(0.0, 0.0, 200.0, 200.0), 1.0);
        let (c, r) = (zones[1].center, zones[1].radius);
        assert!(
            c.x - r >= 0.0 && c.y - r >= 0.0 && c.x + r <= 200.0 && c.y + r <= 200.0,
            "{c} {r}"
        );
    }

    #[test]
    fn controls_stay_in_the_safe_area_and_their_places_count_from_its_corners() {
        let controls = TouchControls::new()
            .stick("move")
            .button("jump", "A")
            .corner_button("pause", "II");
        let mut layout = TouchLayout::default();
        layout.adjust("jump").place = Some(TouchPlace::new(vec2(1.0, 1.0), vec2(-100.0, -80.0)));
        let mut zones = zones(&controls);
        // A phone held sideways at UI scale 2: a notch 60 pixels wide on
        // the left, rounded corners as deep on the right, a home bar 40 tall.
        let safe = Rect::new(60.0, 0.0, 840.0, 500.0);
        place_zones(&controls, &layout, &mut zones, safe, 2.0);
        for z in &zones {
            let (c, r) = (z.center, z.radius);
            assert!(
                c.x - r >= safe.min.x && c.y - r >= safe.min.y && c.x + r <= safe.max.x && c.y + r <= safe.max.y,
                "{}: {c} {r} outside {safe:?}",
                z.action
            );
        }
        assert_eq!(zones[1].center, vec2(700.0, 340.0), "from the safe area's corner");
        // The stick keeps the margin it keeps from the window's corner from the safe area's.
        let mut whole = super::zones(&controls);
        place_zones(&controls, &layout, &mut whole, Rect::new(0.0, 0.0, 960.0, 540.0), 2.0);
        assert!(
            zones[0].center.x > whole[0].center.x,
            "{} {}",
            zones[0].center,
            whole[0].center
        );
        // Dragged into the notch, a control stops at its edge.
        assert_eq!(drag_to(vec2(0.0, 540.0), 20.0, (safe, 2.0)), vec2(80.0, 480.0));
    }

    #[test]
    fn sizes_multiply_the_styles_and_the_players() {
        let controls = TouchControls::new()
            .button("jump", "A")
            .button("fire", "B")
            .control_style(
                "fire",
                TouchStyle {
                    size: 2.0,
                    ..TouchStyle::default()
                },
            );
        let mut layout = TouchLayout {
            size: 1.5,
            ..TouchLayout::default()
        };
        layout.adjust("fire").size = 0.5;
        let mut zones = zones(&controls);
        place_zones(
            &controls,
            &TouchLayout::default(),
            &mut zones,
            Rect::new(0.0, 0.0, 960.0, 540.0),
            1.0,
        );
        let plain = zones[0].radius;
        place_zones(&controls, &layout, &mut zones, Rect::new(0.0, 0.0, 960.0, 540.0), 1.0);
        assert!((zones[0].radius - plain * 1.5).abs() < 1e-4);
        assert!((zones[1].radius - plain * 2.0 * 1.5 * 0.5).abs() < 1e-4);
        assert!(zones[1].reach >= zones[1].radius);
    }

    #[test]
    fn nonsense_numbers_in_a_layout_file_are_made_usable() {
        let mut layout = TouchLayout {
            size: f32::NAN,
            opacity: 7.0,
            ..TouchLayout::default()
        };
        layout.adjust("jump").size = -3.0;
        layout.adjust("fire").place = Some(TouchPlace::new(vec2(f32::INFINITY, 0.0), Vec2::ZERO));
        let layout = layout.sane();
        assert_eq!((layout.size, layout.opacity), (1.0, 1.0));
        assert_eq!(layout.adjusted("jump").size, 0.1);
        assert_eq!(layout.adjusted("fire").place, None);
    }
}
