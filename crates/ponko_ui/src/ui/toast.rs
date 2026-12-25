//! Short messages over everything else: "Saved", "Key found".

use std::collections::VecDeque;

use crate::color::Color;
use crate::locale::Arg;
use crate::math::{Vec2, vec2};
use crate::texture::Texture;

use super::{Ui, UiId, UiLayout, UiLive, UiPaint, UiTween, UiWidget};

/// Seconds a message is up, unless [`ToastBuilder::seconds`] says otherwise.
const SECONDS: f32 = 2.5;
/// Seconds it takes to come and to go.
const FADE: f32 = 0.15;
/// Most messages that wait for their turn.
const MOST_WAITING: usize = 16;
/// How far from its place a message comes from, in UI units.
const SLIDE: f32 = 12.0;

/// Where messages ([`Ui::toast`]) stand in the window, inside its safe area.
/// ```
/// use ponko::ui::{ToastPlace, Ui};
/// let mut ui = Ui::default();
/// ui.set_toasts(ToastPlace::TopRight, 5);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub enum ToastPlace {
    /// Top left corner.
    TopLeft,
    /// Middle of the top edge.
    Top,
    /// Top right corner.
    TopRight,
    /// Bottom left corner.
    BottomLeft,
    /// Middle of the bottom edge: the default.
    #[default]
    Bottom,
    /// Bottom right corner.
    BottomRight,
}

impl ToastPlace {
    fn at_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::Top | Self::TopRight)
    }
}

/// What kind of message it is: the color of the bar at its side.
/// ```
/// let mut ui = ponko::ui::Ui::default();
/// ui.toast("Not enough gold").kind(ponko::ui::ToastKind::Warning);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub enum ToastKind {
    /// Anything: the theme's accent color.
    #[default]
    Info,
    /// Something worked: green.
    Success,
    /// Something to mind: amber.
    Warning,
    /// Something went wrong: red. A screen reader says it at once.
    Error,
}

impl ToastKind {
    fn color(self, accent: Color) -> Color {
        match self {
            Self::Info => accent,
            Self::Success => Color::hex(0x3fb950),
            Self::Warning => Color::hex(0xf0a020),
            Self::Error => Color::hex(0xf0524a),
        }
    }
}

/// A message, shown or waiting.
struct Toast {
    text: String,
    key: Option<(String, Vec<(String, Arg)>)>,
    icon: Option<Texture>,
    kind: ToastKind,
    name: Option<String>,
    seconds: f32,
    /// How many times it was said while it was up.
    count: u32,
    /// Seconds it still stays.
    left: f32,
    /// Its look is out of date.
    changed: bool,
    shown: Option<Shown>,
    /// It goes; the seconds until it is gone.
    going: Option<f32>,
}

impl Toast {
    /// Whether both say the same: the same text, or the same key with the
    /// same values.
    fn says(&self, other: &Toast) -> bool {
        self.key == other.key && (self.key.is_some() || self.text == other.text)
    }
}

#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct Shown {
    card: UiId,
    label: UiId,
}

/// The messages of a [`Ui`].
#[derive(Default)]
pub(super) struct Toasts {
    /// The latest last.
    up: Vec<Toast>,
    waiting: VecDeque<Toast>,
    place: ToastPlace,
    most: Option<usize>,
    root: Option<UiId>,
    /// While a rollback runs ticks again: what they say was said.
    pub(super) muted: bool,
}

impl Toasts {
    /// The detached root over every screen, while there are messages.
    pub(super) fn root(&self) -> Option<UiId> {
        self.root
    }

    fn most(&self) -> usize {
        self.most.unwrap_or(3)
    }

    fn all(&self) -> impl Iterator<Item = &Toast> {
        self.up.iter().chain(&self.waiting)
    }

    /// Takes in a new message, complete with its values: it replaces the one
    /// with its name, counts on the one that says the same, or waits. The
    /// oldest goes if too many wait.
    fn say(&mut self, new: Toast) {
        let there = |t: &&mut Toast| t.going.is_none();
        let mut all: Vec<&mut Toast> = self.up.iter_mut().chain(&mut self.waiting).filter(there).collect();
        let named = |t: &&mut Toast| new.name.is_some() && t.name == new.name;
        let at = all
            .iter()
            .position(named)
            .or_else(|| all.iter().position(|t| t.says(&new)));
        if let Some(at) = at {
            let old = &mut *all[at];
            let again = old.says(&new);
            let (text, name) = (std::mem::take(&mut old.text), old.name.take());
            *old = Toast {
                shown: old.shown,
                count: if again { old.count + 1 } else { 1 },
                // A text by key is looked up already.
                text: if again { text } else { new.text },
                name: new.name.or(name),
                ..new
            };
            return;
        }
        self.waiting.push_back(new);
        if self.waiting.len() > MOST_WAITING {
            self.waiting.pop_front();
        }
    }
}

/// The message [`Ui::toast`] says, to say more about it. It is said when
/// this goes: at the end of the statement.
pub struct ToastBuilder<'a> {
    toasts: &'a mut Toasts,
    /// `None` while messages are muted.
    toast: Option<Toast>,
}

impl Drop for ToastBuilder<'_> {
    fn drop(&mut self) {
        if let Some(toast) = self.toast.take() {
            self.toasts.say(toast);
        }
    }
}

impl ToastBuilder<'_> {
    fn with(mut self, change: impl FnOnce(&mut Toast)) -> Self {
        if let Some(t) = &mut self.toast {
            change(t);
        }
        self
    }

    /// A picture before the text.
    pub fn icon(self, icon: Texture) -> Self {
        self.with(|t| t.icon = Some(icon))
    }

    /// Stays up this long; 2.5 seconds without it.
    pub fn seconds(self, seconds: f32) -> Self {
        let seconds = if seconds.is_finite() { seconds.max(0.0) } else { SECONDS };
        self.with(|t| (t.seconds, t.left) = (seconds, seconds))
    }

    /// Says what kind of message it is, with a color at its side.
    pub fn kind(self, kind: ToastKind) -> Self {
        self.with(|t| t.kind = kind)
    }

    /// Takes the place of the message with the same `name`, if it is still
    /// there: a score that goes up shows its last value, not a column of
    /// them.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// ui.toast("Wood: 4").replacing("wood");
    /// ui.toast("Wood: 5").replacing("wood");
    /// assert_eq!(ui.toasts().collect::<Vec<_>>(), ["Wood: 5"]);
    /// ```
    pub fn replacing(self, name: &str) -> Self {
        self.with(|t| t.name = Some(name.to_string()))
    }

    /// Fills in `{name}` of a text given by key ([`Ui::toast_key`]).
    pub fn arg(self, name: &str, value: impl Into<Arg>) -> Self {
        let value = value.into();
        self.with(|t| {
            if let Some((_, args)) = &mut t.key {
                args.push((name.to_string(), value));
            }
        })
    }
}

impl Ui {
    /// Shows a short message over everything, in the theme's look:
    /// "Saved", "Key found". It slides in, stays 2.5 seconds and goes by
    /// itself. A game needs no UI of its own for it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, key: Texture) {
    /// ctx.ui.toast("Saved");
    /// ctx.ui.toast("Key found").icon(key).seconds(4.0);
    /// # }
    /// ```
    ///
    /// At most three are up at once, the newest nearest the edge; others
    /// wait, sixteen at most. The same text said again while it is up
    /// starts its time anew and counts: "Coin ×3". Where they stand and how
    /// many there are is [`set_toasts`](Self::set_toasts)'s.
    ///
    /// They take no clicks and no focus, screen readers read each one once,
    /// and they run on the UI's clock: "Saved" also goes while the game is
    /// paused. They stay when the game's state changes;
    /// [`clear_toasts`](Self::clear_toasts) takes them away. Ticks a
    /// rollback runs again don't say theirs twice.
    pub fn toast(&mut self, text: impl Into<String>) -> ToastBuilder<'_> {
        self.say(text.into(), None)
    }

    /// [`toast`](Self::toast) with a text from the string tables
    /// ([`Strings`](crate::locale::Strings)). It follows the language, and
    /// [`ToastBuilder::arg`] fills in its values. The same key with the same
    /// values counts, as the same text does.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// ui.toast_key("shop.no_money").arg("price", 40).kind(ponko::ui::ToastKind::Warning);
    /// ```
    pub fn toast_key(&mut self, key: &str) -> ToastBuilder<'_> {
        self.say(key.to_string(), Some((key.to_string(), Vec::new())))
    }

    fn say(&mut self, text: String, key: Option<(String, Vec<(String, Arg)>)>) -> ToastBuilder<'_> {
        let toast = Toast {
            text,
            key,
            icon: None,
            kind: ToastKind::Info,
            name: None,
            seconds: SECONDS,
            count: 1,
            left: SECONDS,
            changed: true,
            shown: None,
            going: None,
        };
        ToastBuilder {
            toast: (!self.toasts.muted).then_some(toast),
            toasts: &mut self.toasts,
        }
    }

    /// Where messages stand, and how many are up at once (at least one).
    /// ```
    /// use ponko::ui::{ToastPlace, Ui};
    /// let mut ui = Ui::default();
    /// ui.set_toasts(ToastPlace::TopRight, 3);
    /// ```
    pub fn set_toasts(&mut self, place: ToastPlace, at_once: usize) {
        self.toasts.most = Some(at_once.max(1));
        if self.toasts.place != place {
            self.toasts.place = place;
            // They are made anew at the new edge.
            self.remove_toast_nodes();
        }
    }

    /// The messages that are up or wait, the oldest first: for a test, or a
    /// log of your own.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// ui.toast("Saved");
    /// assert!(ui.toasts().any(|text| text == "Saved"));
    /// ```
    pub fn toasts(&self) -> impl Iterator<Item = &str> {
        self.toasts.all().filter(|t| t.going.is_none()).map(|t| t.text.as_str())
    }

    /// Takes all messages away at once.
    pub fn clear_toasts(&mut self) {
        self.toasts.up.clear();
        self.toasts.waiting.clear();
        self.remove_toast_nodes();
    }

    /// While a rollback runs ticks again, what they say was said already.
    #[doc(hidden)]
    pub fn mute_toasts(&mut self, on: bool) {
        self.toasts.muted = on;
    }

    fn remove_toast_nodes(&mut self) {
        if let Some(root) = self.toasts.root.take() {
            self.remove(root);
        }
        for t in &mut self.toasts.up {
            t.shown = None;
            t.changed = true;
        }
    }

    /// The start of a frame, `dt` seconds after the last one, before the
    /// layout: shows what waits, and takes away what had its time.
    pub(super) fn frame_toasts(&mut self, dt: f32) {
        if self.toasts.up.is_empty() && self.toasts.waiting.is_empty() {
            if self.toasts.root.is_some() {
                self.remove_toast_nodes();
            }
            return;
        }
        let mut toasts = std::mem::take(&mut self.toasts);
        let fade = if self.reduced_motion() { 0.0 } else { FADE };
        // Which way they come and go: from the edge they stand at.
        let slide = vec2(0.0, if toasts.place.at_top() { -SLIDE } else { SLIDE });

        for t in &mut toasts.up {
            if let Some(left) = &mut t.going {
                *left -= dt;
            } else {
                t.left -= dt;
                if t.left <= 0.0 {
                    t.going = Some(fade);
                    if let Some(shown) = t.shown.filter(|_| fade > 0.0) {
                        self.animate(shown.card, UiTween::opacity(0.0).seconds(fade));
                        self.animate(shown.card, UiTween::offset(slide).seconds(fade));
                    }
                }
            }
        }
        let mut i = 0;
        while i < toasts.up.len() {
            if toasts.up[i].going.is_some_and(|left| left <= 0.0) {
                if let Some(shown) = toasts.up.remove(i).shown {
                    self.remove(shown.card);
                }
            } else {
                i += 1;
            }
        }
        while toasts.up.len() < toasts.most()
            && let Some(next) = toasts.waiting.pop_front()
        {
            toasts.up.push(next);
        }

        // The game may have cleared the whole tree.
        let root = match toasts.root.filter(|r| self.node_layout(*r).is_some()) {
            Some(root) => root,
            None => {
                toasts.up.iter_mut().for_each(|t| t.shown = None);
                let root = self.toast_root(toasts.place);
                toasts.root = Some(root);
                root
            }
        };
        for t in &mut toasts.up {
            let new = t.shown.is_none();
            if t.changed || new {
                let shown = self.toast_card(root, t);
                t.shown = Some(shown);
                t.changed = false;
                if new && fade > 0.0 {
                    self.animate(shown.card, UiTween::opacity(1.0).from(0.0).seconds(fade));
                    self.animate(shown.card, UiTween::offset(Vec2::ZERO).from(slide).seconds(fade));
                }
            }
        }
        // A text by key has what the tables say now.
        for t in toasts.up.iter_mut().filter(|t| t.key.is_some()) {
            if let Some(text) = t.shown.and_then(|s| self.text(s.label))
                && text != t.text
            {
                t.text = text.to_string();
            }
        }
        self.toasts = toasts;
    }

    /// The column at `place` that holds the messages.
    fn toast_root(&mut self, place: ToastPlace) -> UiId {
        use taffy::style::{AlignItems, FlexDirection, JustifyContent};
        let mut layout = UiLayout::fill().vertical().padding(24.0).gap(self.theme().spacing);
        let style = layout.unstable_style_mut();
        // The newest nearest the edge.
        style.justify_content = JustifyContent::FLEX_END;
        if place.at_top() {
            style.flex_direction = FlexDirection::ColumnReverse;
        }
        style.align_items = match place {
            ToastPlace::TopLeft | ToastPlace::BottomLeft => AlignItems::FLEX_START,
            ToastPlace::Top | ToastPlace::Bottom => AlignItems::CENTER,
            ToastPlace::TopRight | ToastPlace::BottomRight => AlignItems::FLEX_END,
        };
        let root = self.root().layout(layout).inside_safe_area().id();
        self.set_paint(
            root,
            UiPaint {
                background: Color::rgba(0.0, 0.0, 0.0, 0.0),
                border_width: 0.0,
                ..self.theme().paint(UiWidget::Panel)
            },
        );
        root
    }

    /// The card of `t`, made or filled anew.
    fn toast_card(&mut self, root: UiId, t: &Toast) -> Shown {
        use taffy::style::{AlignItems, LengthPercentageAuto};
        let theme = *self.theme();
        let card = match t.shown {
            Some(shown) => {
                while let Some(part) = self.node(shown.card).and_then(|n| n.children.last().copied()) {
                    self.remove(part);
                }
                shown.card
            }
            None => {
                let mut layout = UiLayout::auto()
                    .horizontal()
                    .gap(theme.spacing)
                    .padding(theme.spacing * 1.25);
                let style = layout.unstable_style_mut();
                style.align_items = AlignItems::CENTER;
                style.max_size.width = LengthPercentageAuto::percent(0.4);
                style.flex_shrink = 0.0;
                let mut paint = theme.paint(UiWidget::Panel);
                paint.background.a = paint.background.a.max(0.95);
                self.panel(root).layout(layout).paint(paint).id()
            }
        };
        let rigid = |mut layout: UiLayout| {
            layout.unstable_style_mut().flex_shrink = 0.0;
            layout
        };
        let color = t.kind.color(theme.accent);
        let bar = UiPaint {
            background: color,
            border_width: 0.0,
            ..theme.paint(UiWidget::Panel)
        };
        let bar = self.panel(card).paint(bar).id();
        // Without the room that the theme's own panels leave round their edge.
        self.fit_layout(bar, rigid(UiLayout::fixed(3.0, theme.text_size)));
        if let Some(icon) = t.icon {
            let side = theme.text_size * 1.5;
            self.image(card, icon).layout(rigid(UiLayout::fixed(side, side)));
        }
        // Said once: when it comes, not when it counts on.
        let live = match t.kind {
            _ if t.shown.is_some() && t.count > 1 => UiLive::Off,
            ToastKind::Error => UiLive::Assertive,
            _ => UiLive::Polite,
        };
        let label = self
            .label(card, &t.text)
            .layout(UiLayout::auto())
            .wrap()
            .live_region(live)
            .id();
        if let Some((key, args)) = &t.key {
            let args: Vec<(&str, Arg)> = args.iter().map(|(n, a)| (n.as_str(), a.clone())).collect();
            self.set_text_key(label, key, &args);
        }
        if t.count > 1 {
            self.label(card, format!("×{}", t.count))
                .layout(rigid(UiLayout::auto()))
                .color(color);
        }
        Shown { card, label }
    }
}
