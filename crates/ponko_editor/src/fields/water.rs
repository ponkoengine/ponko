//! Water: how high its waves are, how long, how sharp and where they roll
//! to, above the settings those four are worked out from. The rest of its
//! settings stand in groups.

use eframe::egui::Ui;
use ponko::prelude::{Vec2, vec2};
use ponko::water::{WaterDesc, Wave, WaveSpectrum, Waves};
use serde::Deserialize as _;
use serde_json::{Value, json};

use super::{Field, FieldDef, object, show};

inventory::submit! {
    FieldDef {
        priority: 60,
        fits: |field, value| field.component == "Water" && field.path == "desc" && value.is_object(),
        own: true,
        show: desc,
    }
}

/// What the waves are like together.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sea {
    /// From trough to crest, in metres.
    height: f64,
    /// From one crest to the next, of the longest; none for waves from a
    /// spectrum, whose wind says it.
    length: Option<f64>,
    /// Where they roll to: 0 is away, along -Z, and 90 to the right.
    toward: f64,
    /// 0 is round.
    sharp: f64,
    /// In m/s, of a spectrum.
    wind: Option<f64>,
}

fn degrees(way: Vec2) -> f64 {
    let turn = f64::from(way.x).atan2(f64::from(-way.y)).to_degrees();
    turn.rem_euclid(360.0)
}

/// `way`, turned from `from` degrees to `to`.
fn turned(way: Vec2, from: f64, to: f64) -> Vec2 {
    Vec2::from_angle((to - from).to_radians() as f32).rotate(way)
}

impl Sea {
    /// None on flat water.
    fn of(waves: &Waves) -> Option<Self> {
        if let Some(s) = waves.spectrum_settings() {
            return Some(Self {
                height: f64::from(s.height),
                length: None,
                toward: degrees(s.wind),
                sharp: f64::from(s.choppiness),
                wind: Some(f64::from(s.wind.length())),
            });
        }
        let longest = |a: &&Wave, b: &&Wave| a.wavelength.total_cmp(&b.wavelength);
        let main = waves.waves().iter().max_by(longest)?;
        let all: f32 = waves.waves().iter().map(|w| w.amplitude).sum();
        let sharp: f32 = waves.waves().iter().map(|w| w.amplitude * w.steepness).sum();
        Some(Self {
            height: f64::from(2.0 * all),
            length: Some(f64::from(main.wavelength)),
            toward: degrees(main.direction),
            sharp: f64::from(sharp / all.max(1e-9)),
            wind: None,
        })
    }

    /// `waves`, which are as `self` says, as `to` says. Higher ones are as
    /// much longer, or they would only be steeper.
    fn change(&self, waves: &Waves, to: &Self) -> Waves {
        if to.height <= 0.0 {
            return Waves::none();
        }
        if let Some(s) = waves.spectrum_settings() {
            let way = turned(s.wind, self.toward, to.toward).try_normalize();
            return Waves::spectrum(WaveSpectrum {
                height: to.height as f32,
                wind: way.unwrap_or(Vec2::X) * to.wind.unwrap_or_default().max(0.1) as f32,
                choppiness: to.sharp as f32,
                ..s
            });
        }
        let ratio = |to: f64, from: f64| if from > 1e-9 { (to / from) as f32 } else { 1.0 };
        let higher = ratio(to.height, self.height);
        let longer = match (to.length, self.length) {
            (Some(to), Some(from)) if to != from => ratio(to.max(0.05), from),
            _ => higher,
        };
        let sharp = |wave: f32| {
            let all = if self.sharp > 1e-3 {
                wave * ratio(to.sharp, self.sharp)
            } else {
                to.sharp as f32
            };
            if to.sharp == self.sharp {
                wave
            } else {
                all.clamp(0.0, 1.0)
            }
        };
        let change = |wave: &Wave| Wave {
            direction: if to.toward == self.toward {
                wave.direction
            } else {
                turned(wave.direction, self.toward, to.toward)
            },
            wavelength: wave.wavelength * longer,
            amplitude: wave.amplitude * higher,
            steepness: sharp(wave.steepness),
            ..*wave
        };
        Waves::new(&waves.waves().iter().map(change).collect::<Vec<_>>())
    }
}

/// `waves` as a level has them: by way of text, for short numbers.
fn saved(waves: &Waves) -> Option<Value> {
    serde_json::from_str(&serde_json::to_string(waves).ok()?).ok()
}

fn desc(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let mut changed = false;
    // Several with waves of their own have no such numbers in common.
    if field.env.many <= 1
        && let Ok(water) = WaterDesc::deserialize(&*value)
        && let Some(waves) = rows(ui, field, &water)
        && let Some(new) = saved(&waves)
    {
        // The rest of it stays: where a shifted world reads them.
        for name in ["waves", "spectrum"] {
            value["waves"][name] = new[name].clone();
        }
        changed = true;
    }
    changed | object::rows(ui, field, value)
}

/// The numbers for all waves of `water`; its new ones if one was changed.
fn rows(ui: &mut Ui, field: &mut Field, water: &WaterDesc) -> Option<Waves> {
    let now = Sea::of(&water.waves);
    let mut to = now.unwrap_or(Sea {
        height: 0.0,
        length: None,
        toward: 0.0,
        sharp: 0.0,
        wind: None,
    });
    let mut any = false;
    let mut row = |name: &str, number: &mut f64, schema: Value| {
        let mut part = field.part(&format!("@{name}"), &schema);
        part.label = Some(name.into());
        part.made = true;
        part.base = None;
        let mut value = json!((*number * 1000.0).round() / 1000.0);
        if show(ui, &mut part, &mut value)
            && let Some(new) = value.as_f64()
        {
            *number = new;
            any = true;
        }
    };
    let number = |help: &str, unit: &str, most: f64| {
        json!({
            "type": "number",
            "description": help,
            "minimum": 0.0,
            "x-ponko-range": [0.0, most],
            "x-ponko-unit": unit,
        })
    };
    let help =
        "How high the waves are together, from trough to crest. Higher ones are longer as well. 0 is flat water.";
    row("Wave Height", &mut to.height, number(help, "m", 4.0));
    if now.is_some() {
        if let Some(length) = &mut to.length {
            let help = "How far apart the crests of the longest wave are. The others keep their share of it.";
            row("Wave Length", length, number(help, "m", 60.0));
        }
        if let Some(wind) = &mut to.wind {
            let help = "How fast the wind is. It says how long the biggest waves are: 22 m at 5 m/s, 90 m at 10 m/s.";
            row("Wind Speed", wind, number(help, "m/s", 20.0));
        }
        let help =
            "Where the wind blows the waves to, seen from above: 0° is away along -Z, 90° is to the right along +X.";
        row("Wind Direction", &mut to.toward, number(help, "°", 360.0));
        let help = "How sharp the crests are: 0 is round and calm, 1 is pointed and rough.";
        let mut chop = number(help, "", 1.0);
        chop["maximum"] = json!(if to.wind.is_some() { 1.5 } else { 1.0 });
        row("Choppiness", &mut to.sharp, chop);
    }
    any.then(|| match now {
        Some(now) => now.change(&water.waves, &to),
        None if to.height <= 0.0 => Waves::none(),
        None if water.follow_camera => Waves::sea(vec2(0.8, 0.5), to.height as f32),
        None => Waves::lake(vec2(1.0, 0.3), to.height as f32),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-3 * b.abs().max(1.0)
    }

    fn after(waves: &Waves, change: impl Fn(&mut Sea)) -> (Waves, Sea) {
        let now = Sea::of(waves).unwrap();
        let mut to = now;
        change(&mut to);
        let new = now.change(waves, &to);
        let sea = Sea::of(&new).unwrap_or(Sea { height: 0.0, ..to });
        (new, sea)
    }

    #[test]
    fn each_number_changes_the_waves_and_leaves_the_others() {
        let waves = Waves::sea(vec2(0.0, -1.0), 0.5);
        let now = Sea::of(&waves).unwrap();
        assert!(near(now.height, 0.5) && near(now.length.unwrap(), 7.0), "{now:?}");
        assert!(near(now.toward, 0.0) && near(now.sharp, 0.7), "{now:?}");

        // Twice as high is what the engine makes for that height.
        let (new, _) = after(&waves, |sea| sea.height = 1.0);
        for (a, b) in new.waves().iter().zip(Waves::sea(vec2(0.0, -1.0), 1.0).waves()) {
            assert!((a.amplitude - b.amplitude).abs() < 1e-4 && (a.wavelength - b.wavelength).abs() < 1e-3);
        }
        let (_, sea) = after(&waves, |sea| sea.length = Some(21.0));
        assert!(near(sea.length.unwrap(), 21.0) && near(sea.height, 0.5), "{sea:?}");
        let (new, sea) = after(&waves, |sea| sea.toward = 90.0);
        assert!(near(sea.toward, 90.0) && near(sea.height, 0.5), "{sea:?}");
        assert!(new.waves()[0].direction.abs_diff_eq(Vec2::X, 1e-5));
        let (round, sea) = after(&waves, |sea| sea.sharp = 0.0);
        assert!(near(sea.sharp, 0.0));
        let (_, sea) = after(&round, |sea| sea.sharp = 0.4);
        assert!(near(sea.sharp, 0.4), "and back from none");
        assert!(after(&waves, |sea| sea.height = 0.0).0.is_empty());
    }

    #[test]
    fn waves_from_a_spectrum_stay_that() {
        let waves = Waves::spectrum(WaveSpectrum::new(vec2(10.0, 0.0), 1.5));
        let (new, sea) = after(&waves, |sea| {
            (sea.height, sea.toward, sea.wind) = (2.0, 180.0, Some(5.0))
        });
        assert!(near(sea.height, 2.0) && near(sea.toward, 180.0) && near(sea.wind.unwrap(), 5.0));
        let settings = new.spectrum_settings().unwrap();
        assert!(settings.wind.abs_diff_eq(vec2(0.0, 5.0), 1e-4), "{settings:?}");
        assert_eq!(settings.tile, 256.0);
    }
}
