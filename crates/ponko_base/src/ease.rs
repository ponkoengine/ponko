//! How a value goes from where it is to where it's going: the easing curves
//! that tweens, menus and 2D skeletons share.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// How a movement speeds up and slows down on its way: a named curve
/// ([`OUT`](Self::OUT), [`BACK_OUT`](Self::BACK_OUT),
/// [`BOUNCE_OUT`](Self::BOUNCE_OUT), ...) or one of your own from a CSS-style
/// [`bezier`](Self::bezier).
///
/// The names say which end is gentle: `IN` starts slowly (things leaving),
/// `OUT` ends slowly (things arriving, and what most movements want),
/// `IN_OUT` does both.
///
/// ```
/// use ponko_base::ease::Ease;
///
/// assert_eq!((Ease::OUT.at(0.0), Ease::OUT.at(1.0)), (0.0, 1.0));
/// assert!(Ease::OUT.at(0.5) > 0.5, "fast at first");
/// let highest = (0..=100).map(|i| Ease::BACK_OUT.at(i as f32 / 100.0)).fold(0.0, f32::max);
/// assert!(highest > 1.05, "a little too far, then back");
/// ```
///
/// In files it is its name in small letters, or the four numbers of a
/// bezier:
///
/// ```
/// # use ponko_base::ease::Ease;
/// assert_eq!(serde_json::to_string(&Ease::BACK_OUT).unwrap(), r#""back_out""#);
/// let own: Ease = serde_json::from_str("[0.2, 0.0, 0.0, 1.0]").unwrap();
/// assert_eq!(own, Ease::bezier(0.2, 0.0, 0.0, 1.0));
/// ```
///
/// Every curve gives the same numbers on every machine.
#[derive(Clone, Copy, PartialEq)]
pub struct Ease(Shape);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Linear,
    Bezier(Bezier),
    Elastic(End),
    Bounce(End),
}

/// The end at which a curve does what it is named for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Start,
    Finish,
    Both,
}

impl Default for Ease {
    /// [`OUT`](Self::OUT).
    fn default() -> Self {
        Self::OUT
    }
}

macro_rules! curves {
    ($($(#[$doc:meta])* $name:ident $file:literal = $shape:expr;)*) => {
        impl Ease {
            $($(#[$doc])* pub const $name: Self = Self($shape);)*

            /// The curves that have a name, with the name.
            ///
            /// ```
            /// # use ponko_base::ease::Ease;
            /// assert!(Ease::NAMED.contains(&("bounce_out", Ease::BOUNCE_OUT)));
            /// ```
            pub const NAMED: &'static [(&'static str, Self)] = &[$(($file, Self::$name)),*];
        }
    };
}

const fn css(x1: f32, y1: f32, x2: f32, y2: f32) -> Shape {
    Shape::Bezier(Bezier::new(x1, y1, x2, y2))
}

curves! {
    /// The same speed all the way.
    LINEAR "linear" = Shape::Linear;
    /// CSS's `ease`: a quick start that settles slowly.
    EASE "ease" = css(0.25, 0.1, 0.25, 1.0);
    /// CSS's `ease-in`: starts slowly, ends at full speed.
    IN "in" = css(0.42, 0.0, 1.0, 1.0);
    /// CSS's `ease-out`: starts at full speed, settles slowly. The default.
    OUT "out" = css(0.0, 0.0, 0.58, 1.0);
    /// CSS's `ease-in-out`: slow at both ends.
    IN_OUT "in_out" = css(0.42, 0.0, 0.58, 1.0);
    /// Stronger than [`IN`](Self::IN).
    CUBIC_IN "cubic_in" = css(0.32, 0.0, 0.67, 0.0);
    /// Stronger than [`OUT`](Self::OUT).
    CUBIC_OUT "cubic_out" = css(0.33, 1.0, 0.68, 1.0);
    /// Stronger than [`IN_OUT`](Self::IN_OUT).
    CUBIC_IN_OUT "cubic_in_out" = css(0.65, 0.0, 0.35, 1.0);
    /// Stands almost still, then shoots off.
    EXPO_IN "expo_in" = css(0.7, 0.0, 0.84, 0.0);
    /// Shoots off, then creeps in.
    EXPO_OUT "expo_out" = css(0.16, 1.0, 0.3, 1.0);
    /// Creeps, shoots across the middle, and creeps in.
    EXPO_IN_OUT "expo_in_out" = css(0.87, 0.0, 0.13, 1.0);
    /// Draws back a little before it goes.
    BACK_IN "back_in" = css(0.36, 0.0, 0.66, -0.56);
    /// Goes a little too far, then settles back: a pop.
    BACK_OUT "back_out" = css(0.34, 1.56, 0.64, 1.0);
    /// Draws back before it goes, and goes a little too far.
    BACK_IN_OUT "back_in_out" = css(0.68, -0.6, 0.32, 1.6);
    /// Swings wider and wider, then lets go.
    ELASTIC_IN "elastic_in" = Shape::Elastic(End::Start);
    /// Lands like something on a spring and swings out.
    ELASTIC_OUT "elastic_out" = Shape::Elastic(End::Finish);
    /// A spring at both ends.
    ELASTIC_IN_OUT "elastic_in_out" = Shape::Elastic(End::Both);
    /// Hops higher and higher, then goes.
    BOUNCE_IN "bounce_in" = Shape::Bounce(End::Start);
    /// Lands like a dropped ball, hopping lower and lower.
    BOUNCE_OUT "bounce_out" = Shape::Bounce(End::Finish);
    /// Hops at both ends.
    BOUNCE_IN_OUT "bounce_in_out" = Shape::Bounce(End::Both);
}

impl Ease {
    /// A curve of your own through two handles, as CSS's
    /// `cubic-bezier(x1, y1, x2, y2)` and the tools that draw one give it.
    /// The `x` are fractions of the time (kept to 0..=1), the `y` of the way.
    #[must_use]
    pub const fn bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self(Shape::Bezier(Bezier::new(
            x1.clamp(0.0, 1.0),
            y1,
            x2.clamp(0.0, 1.0),
            y2,
        )))
    }

    /// How much of the way is behind it when `t` of the time is (both 0 to
    /// 1). 0 at the start and 1 at the end; in between it may be outside
    /// that, for a curve that goes too far.
    #[must_use]
    pub fn at(self, t: f32) -> f32 {
        if t.is_nan() || t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        match self.0 {
            Shape::Linear => t,
            Shape::Bezier(b) => b.ease(t),
            Shape::Elastic(end) => end.of(elastic_out, t),
            Shape::Bounce(end) => end.of(bounce_out, t),
        }
    }

    /// The handles of its bezier, if it is one: for drawing the curve, and for
    /// tools that know nothing else.
    #[must_use]
    pub fn handles(self) -> Option<Bezier> {
        match self.0 {
            Shape::Linear => Some(Bezier::LINEAR),
            Shape::Bezier(b) => Some(b),
            Shape::Elastic(_) | Shape::Bounce(_) => None,
        }
    }

    /// The curve called `name` in a file, if there is one.
    ///
    /// ```
    /// # use ponko_base::ease::Ease;
    /// assert_eq!(Ease::named("elastic_out"), Some(Ease::ELASTIC_OUT));
    /// ```
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::NAMED.iter().find(|(n, _)| *n == name).map(|(_, e)| *e)
    }

    /// Its name in a file, if it has one.
    #[must_use]
    pub fn name(self) -> Option<&'static str> {
        Self::NAMED.iter().find(|(_, e)| *e == self).map(|(n, _)| *n)
    }
}

impl From<Bezier> for Ease {
    fn from(b: Bezier) -> Self {
        Self::bezier(b.x1, b.y1, b.x2, b.y2)
    }
}

impl std::fmt::Debug for Ease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.name(), self.0) {
            (Some(name), _) => write!(f, "Ease({name})"),
            (None, Shape::Bezier(b)) => write!(f, "Ease({}, {}, {}, {})", b.x1, b.y1, b.x2, b.y2),
            (None, shape) => write!(f, "Ease({shape:?})"),
        }
    }
}

impl End {
    /// `out`, which does its thing at the end, at this one instead.
    fn of(self, out: fn(f64) -> f64, t: f32) -> f32 {
        let t = f64::from(t);
        let eased = match self {
            Self::Finish => out(t),
            Self::Start => 1.0 - out(1.0 - t),
            Self::Both if t < 0.5 => (1.0 - out(1.0 - 2.0 * t)) / 2.0,
            Self::Both => (1.0 + out(2.0 * t - 1.0)) / 2.0,
        };
        eased as f32
    }
}

/// `1 - 2^(-10 t) cos(2 pi t / 0.3)`, without the standard library's
/// functions: those differ between machines, and simulations use this.
fn elastic_out(t: f64) -> f64 {
    // 2^(-10 t) as (e^(-10 ln 2 t / 64))^64, whose exponent is small enough
    // for a few terms.
    let x = -10.0 * std::f64::consts::LN_2 * t / 64.0;
    let mut fall = 1.0 + x * (1.0 + x / 2.0 * (1.0 + x / 3.0 * (1.0 + x / 4.0 * (1.0 + x / 5.0))));
    for _ in 0..6 {
        fall *= fall;
    }
    // The turn, from -0.5 to 0.5, and its cosine as 1 - 2 sin^2 of the half.
    let turns = t / 0.3;
    let half = (turns - turns.round()) * std::f64::consts::PI;
    let q = half * half;
    let sin = half * (1.0 - q / 6.0 * (1.0 - q / 20.0 * (1.0 - q / 42.0 * (1.0 - q / 72.0 * (1.0 - q / 110.0)))));
    1.0 - fall * (1.0 - 2.0 * sin * sin)
}

/// Four arcs of a dropped ball, each a quarter as high as the one before.
fn bounce_out(t: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    let (middle, floor) = if t < 1.0 / D {
        (0.0, 0.0)
    } else if t < 2.0 / D {
        (1.5 / D, 0.75)
    } else if t < 2.5 / D {
        (2.25 / D, 0.9375)
    } else {
        (2.625 / D, 0.984_375)
    };
    N * (t - middle) * (t - middle) + floor
}

impl Serialize for Ease {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match (self.name(), self.0) {
            (Some(name), _) => serializer.serialize_str(name),
            (None, Shape::Bezier(b)) => [b.x1, b.y1, b.x2, b.y2].serialize(serializer),
            (None, _) => serializer.serialize_str("linear"), // every other shape has a name
        }
    }
}

impl<'de> Deserialize<'de> for Ease {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            untagged,
            expecting = "an easing is a name (\"out\", \"back_out\", ...) or four numbers"
        )]
        enum Written {
            Name(String),
            Bezier([f32; 4]),
        }
        match Written::deserialize(deserializer)? {
            Written::Name(name) => Self::named(&name).ok_or_else(|| {
                let names: Vec<&str> = Self::NAMED.iter().map(|(n, _)| *n).collect();
                serde::de::Error::custom(format!("there is no easing `{name}` (there are: {})", names.join(", ")))
            }),
            Written::Bezier([x1, y1, x2, y2]) => {
                let b = Bezier::new(x1, y1, x2, y2);
                if !b.is_valid() {
                    return Err(serde::de::Error::custom(
                        "an easing's four numbers are x1, y1, x2 and y2, with both x from 0 to 1",
                    ));
                }
                Ok(Self(Shape::Bezier(b)))
            }
        }
    }
}

/// A cubic bezier from (0, 0) to (1, 1) through two handles, as CSS's
/// `cubic-bezier()`: x is the fraction of the time between two keys
/// (0..=1, so time only goes forward), y the fraction of the change in
/// value (outside 0..1 overshoots).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bezier {
    /// The first handle's time fraction, 0..=1.
    pub x1: f32,
    /// The first handle's value fraction.
    pub y1: f32,
    /// The second handle's time fraction, 0..=1.
    pub x2: f32,
    /// The second handle's value fraction.
    pub y2: f32,
}

impl Bezier {
    /// A straight line, as a bezier.
    pub const LINEAR: Self = Self::new(1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0);

    /// A curve through handles (`x1`, `y1`) and (`x2`, `y2`).
    #[must_use]
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// The value fraction at time fraction `t` (clamped to 0..=1): the
    /// curve's parameter is found where its time is `t`, exactly to float
    /// precision, then its value read there.
    #[must_use]
    pub fn ease(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let s = self.parameter_at(t);
        cubic(self.y1, self.y2, s)
    }

    /// The curve parameter where its time fraction is `t`: Newton's method
    /// from `t`, falling back to bisection (the time is monotonic).
    #[doc(hidden)]
    #[must_use]
    pub fn parameter_at(&self, t: f32) -> f32 {
        let (x1, x2) = (f64::from(self.x1), f64::from(self.x2));
        let t = f64::from(t);
        let x = |s: f64| 3.0 * (1.0 - s) * (1.0 - s) * s * x1 + 3.0 * (1.0 - s) * s * s * x2 + s * s * s;
        let dx = |s: f64| 3.0 * (1.0 - s) * (1.0 - s) * x1 + 6.0 * (1.0 - s) * s * (x2 - x1) + 3.0 * s * s * (1.0 - x2);
        let mut s = t;
        for _ in 0..8 {
            let error = x(s) - t;
            if error.abs() < 1e-12 {
                return s as f32;
            }
            let slope = dx(s);
            if slope.abs() < 1e-9 {
                break;
            }
            s = (s - error / slope).clamp(0.0, 1.0);
        }
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            if x(mid) < t {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (0.5 * (lo + hi)) as f32
    }

    /// Whether time only goes forward on it, and it has no broken number.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        (0.0..=1.0).contains(&self.x1) && (0.0..=1.0).contains(&self.x2) && self.y1.is_finite() && self.y2.is_finite()
    }
}

/// A cubic from 0 to 1 with inner points `a` and `b`, at parameter `s`.
fn cubic(a: f32, b: f32, s: f32) -> f32 {
    let (a, b, s) = (f64::from(a), f64::from(b), f64::from(s));
    (3.0 * (1.0 - s) * (1.0 - s) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_curve_starts_and_ends_where_it_should_and_never_jumps() {
        for &(name, ease) in Ease::NAMED {
            assert_eq!((ease.at(0.0), ease.at(1.0)), (0.0, 1.0), "{name}");
            let mut last = 0.0;
            for i in 1..=2000 {
                let now = ease.at(i as f32 / 2000.0);
                assert!((now - last).abs() < 0.03, "{name} jumps at {i}: {last} to {now}");
                last = now;
            }
            let json = serde_json::to_string(&ease).unwrap();
            assert_eq!(serde_json::from_str::<Ease>(&json).unwrap(), ease, "{name}");
        }
    }

    #[test]
    fn the_spring_is_the_known_formula() {
        for i in 1..100 {
            let t = f64::from(i) / 100.0;
            let known = 1.0 - 2f64.powf(-10.0 * t) * (std::f64::consts::TAU * t / 0.3).cos();
            assert!(
                (elastic_out(t) - known).abs() < 1e-5,
                "{t}: {} not {known}",
                elastic_out(t)
            );
        }
    }

    #[test]
    fn a_wrong_name_or_a_curve_back_in_time_says_what_would_do() {
        let wrong = serde_json::from_str::<Ease>("\"back\"").unwrap_err().to_string();
        assert!(wrong.contains("back_out"), "{wrong}");
        assert!(serde_json::from_str::<Ease>("[2.0, 0.0, 0.5, 1.0]").is_err());
    }
}
