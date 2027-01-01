//! Near names for messages: the name a typo was probably meant to be.

/// The names in `known` closest to `name` (ignoring case), at most three,
/// when they are close enough to be what was meant.
#[doc(hidden)]
pub fn suggestions<'a>(name: &str, known: &[&'a str]) -> Vec<&'a str> {
    let lower = name.to_lowercase();
    let mut scored: Vec<(usize, &str)> = known
        .iter()
        .map(|k| (edit_distance(&lower, &k.to_lowercase()), *k))
        .filter(|(d, k)| *d <= (k.chars().count().max(name.chars().count()) / 3).max(1) + 1)
        .collect();
    scored.sort();
    scored.dedup_by(|a, b| a.1 == b.1);
    scored.into_iter().take(3).map(|(_, k)| k).collect()
}

/// ` (did you mean "jump"?)`, or nothing when no name in `known` is close.
#[doc(hidden)]
pub fn did_you_mean(name: &str, known: &[&str]) -> String {
    match suggestions(name, known).first() {
        Some(near) => format!(" (did you mean {near:?}?)"),
        None => String::new(),
    }
}

/// Names that were asked for although nothing is called that. Many come a
/// little later (a level loads, a player binds a key), so each is looked at
/// once, when it was still asked for and still missing after
/// [`FRAMES`](Self::FRAMES) frames.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Missing<T> {
    names: Vec<Asked<T>>,
}

#[derive(Clone, Debug)]
struct Asked<T> {
    name: Box<str>,
    of: T,
    now: bool,
    frames: u8,
}

impl<T> Default for Missing<T> {
    fn default() -> Self {
        Self { names: Vec::new() }
    }
}

impl<T> Missing<T> {
    /// In how many frames a name is asked for before it counts as wrong.
    pub const FRAMES: u8 = 30;
    /// A game that makes up names doesn't fill the memory.
    const MOST: usize = 64;

    /// `name`, which isn't there, was asked `of` something in this frame.
    /// Only a name that is new allocates.
    pub fn ask(&mut self, name: &str, of: T) {
        if let Some(asked) = self.names.iter_mut().find(|a| &*a.name == name) {
            asked.now = true;
            asked.of = of;
        } else if self.names.len() < Self::MOST {
            self.names.push(Asked {
                name: name.into(),
                of,
                now: true,
                frames: 0,
            });
        }
    }

    /// A frame is over: `look` gets each name that is due, once.
    pub fn end_frame(&mut self, mut look: impl FnMut(&str, &T)) {
        for asked in &mut self.names {
            if std::mem::take(&mut asked.now) && asked.frames < Self::FRAMES {
                asked.frames += 1;
                if asked.frames == Self::FRAMES {
                    look(&asked.name, &asked.of);
                }
            }
        }
    }
}

/// Edits (insert, delete, change, swap two neighbours) between `a` and `b`.
fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = d;
        }
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_find_typos_and_case_slips_but_not_strangers() {
        let known = ["collider", "collision_layer", "Health", "prefab"];
        assert_eq!(suggestions("colider", &known), ["collider"]);
        assert_eq!(suggestions("health", &known), ["Health"]);
        assert_eq!(suggestions("perfab", &known), ["prefab"]);
        assert!(suggestions("velocity", &known).is_empty());
        assert_eq!(did_you_mean("perfab", &known), " (did you mean \"prefab\"?)");
        assert_eq!(did_you_mean("velocity", &known), "");
    }

    #[test]
    fn a_missing_name_is_looked_at_once_after_a_while() {
        let (mut missing, mut seen) = (Missing::default(), Vec::new());
        for frame in 0..100 {
            missing.ask("jupm", ());
            missing.ask("jupm", ());
            // One that is asked for only now and then takes longer.
            if frame % 2 == 0 {
                missing.ask("fier", ());
            }
            missing.end_frame(|name, ()| seen.push((name.to_string(), frame)));
        }
        assert_eq!(seen, [("jupm".to_string(), 29), ("fier".to_string(), 58)]);
    }
}
