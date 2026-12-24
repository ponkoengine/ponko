//! What the engine and the game have to say while a game is made. The parts
//! of the engine say it with [`say!`](crate::say); `ponko::messages` shows it.

use std::collections::VecDeque;
use std::fmt::Arguments;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use web_time::Instant;

/// How bad it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Good to know; not shown over the game.
    Info,
    /// Something was done that was waited for: a file was read again.
    Done,
    /// Something is probably not as it was meant.
    Warn,
    /// Something doesn't work until it is repaired.
    Error,
}

/// One thing that was said, however often.
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct Message {
    /// How bad it is.
    pub level: Level,
    /// The file it is about, as the game names it: `levels/yard.json`. An
    /// error goes once that file loads again.
    pub source: Option<String>,
    /// What it says, without `ponko:` or `warning:` before it.
    pub text: String,
    /// How often it was said.
    pub count: u32,
    /// When it was said last.
    #[serde(skip)]
    pub at: Instant,
    /// Stays the same while it counts up.
    #[doc(hidden)]
    #[serde(skip)]
    pub id: u64,
}

impl Message {
    /// The file and line the text names (`shaders/water.wgsl:41`), if any.
    ///
    /// ```
    /// use ponko_base::messages::all;
    /// ponko_base::say!(Error, "shaders/water.wgsl:41:9: unknown identifier `tiem`");
    /// let said = all();
    /// assert_eq!(said.last().unwrap().place().as_deref(), Some("shaders/water.wgsl:41"));
    /// ```
    #[must_use]
    pub fn place(&self) -> Option<String> {
        place(&self.text).or_else(|| {
            let (_, after) = self.text.split_once(" at line ")?;
            let line: String = after.chars().take_while(char::is_ascii_digit).collect();
            let source = self.source.as_ref().filter(|_| !line.is_empty())?;
            Some(format!("{source}:{line}"))
        })
    }
}

/// The first `name.ending:12` in `text`.
fn place(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || "\"'`()<>[],".contains(c))
        .find_map(|word| {
            let mut parts = word.split(':');
            let (mut file, mut line) = (parts.next()?.to_string(), parts.next()?);
            // `C:\game\a.rs:3`
            if file.len() == 1 {
                file = format!("{file}:{line}");
                line = parts.next()?;
            }
            let (_, ending) = file.rsplit_once('.')?;
            let is_file = !ending.is_empty() && ending.chars().all(|c| c.is_ascii_alphanumeric());
            let is_line = !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit());
            // Not an address: `127.0.0.1:80`.
            let is_name = file.chars().any(|c| c.is_ascii_alphabetic());
            (is_file && is_line && is_name).then(|| format!("{file}:{line}"))
        })
}

/// How many are kept.
#[doc(hidden)]
pub const KEEP: usize = 200;

struct Kept {
    messages: VecDeque<Message>,
    next: u64,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept {
    messages: VecDeque::new(),
    next: 0,
});

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The last 200 different things that were said, the newest last.
///
/// ```
/// ponko_base::say!(Warn, "the shop is empty");
/// ponko_base::say!(Warn, "the shop is empty");
/// let said = ponko_base::messages::all();
/// assert_eq!(said.last().unwrap().count, 2);
/// ```
#[must_use]
pub fn all() -> Vec<Message> {
    kept().messages.iter().cloned().collect()
}

/// Forgets them all.
///
/// ```
/// ponko_base::say!(Warn, "the shop is empty");
/// ponko_base::messages::clear();
/// assert!(ponko_base::messages::all().is_empty());
/// ```
pub fn clear() {
    kept().messages.clear();
}

/// Lets `look` see them without copying; the newest last. It must not say
/// anything itself.
#[doc(hidden)]
pub fn with_all<R>(look: impl FnOnce(&VecDeque<Message>) -> R) -> R {
    look(&kept().messages)
}

fn keep(level: Level, source: Option<&str>, text: &str) {
    let mut kept = kept();
    let same = |m: &Message| m.level == level && m.text == text && m.source.as_deref() == source;
    let old = kept.messages.iter().rposition(same);
    let (count, id) = match old.and_then(|i| kept.messages.remove(i)) {
        Some(old) => (old.count.saturating_add(1), old.id),
        None => {
            kept.next += 1;
            (1, kept.next)
        }
    };
    if kept.messages.len() == KEEP {
        kept.messages.pop_front();
    }
    kept.messages.push_back(Message {
        level,
        source: source.map(str::to_string),
        text: text.to_string(),
        count,
        at: Instant::now(),
        id,
    });
}

/// Says something of the engine's: on standard error with `ponko: ` before
/// it, and keeps it. `source` is the asset it is about. With
/// [`say!`](crate::say), as `println!` takes it.
#[doc(hidden)]
pub fn say(level: Level, source: Option<&str>, text: Arguments<'_>) {
    say_plain(level, source, &format!("ponko: {text}"));
}

/// [`say`] for a text that is printed as it stands, with its own `ponko: ` or
/// none.
#[doc(hidden)]
pub fn say_plain(level: Level, source: Option<&str>, line: &str) {
    let text = line.strip_prefix("ponko: ").unwrap_or(line);
    // Some name their level themselves, for terminals.
    let bare = text.strip_prefix("warning: ").or_else(|| text.strip_prefix("error: "));
    match level {
        Level::Warn if levels_wanted() && bare.is_none() => print(level, &format!("ponko: warning: {text}")),
        Level::Error if levels_wanted() && bare.is_none() => print(level, &format!("ponko: error: {text}")),
        _ => print(level, line),
    }
    keep(level, source, bare.unwrap_or(text));
}

/// [`say`]s something the way `println!` takes it, with its [`Level`] and the
/// asset it is about, if any:
/// `say!(Error in &name, "could not reload {name}: {e}")`.
#[doc(hidden)]
#[macro_export]
macro_rules! say {
    ($level:ident in $source:expr, $($text:tt)+) => {
        $crate::messages::say(
            $crate::messages::Level::$level, Some($source), format_args!($($text)+),
        )
    };
    ($level:ident, $($text:tt)+) => {
        $crate::messages::say($crate::messages::Level::$level, None, format_args!($($text)+))
    };
}

/// The asset `source` was read again without a mistake: its errors and
/// warnings go, but for those said since `began`, when it was read.
#[doc(hidden)]
pub fn repaired(source: &str, began: Instant) {
    let old = |m: &Message| m.level >= Level::Warn && m.at < began && m.source.as_deref() == Some(source);
    kept().messages.retain(|m| !old(m));
}

/// What was said about `source` still holds, although it isn't said again.
#[doc(hidden)]
pub fn still_so(source: &str) {
    let now = Instant::now();
    for m in &mut kept().messages {
        if m.level >= Level::Warn && m.source.as_deref() == Some(source) {
            m.at = now;
        }
    }
}

/// What `ponko::warn!` and `ponko::error!` call.
#[doc(hidden)]
pub fn say_from_game(level: Level, file: &str, line: u32, text: Arguments<'_>) {
    let text = text.to_string();
    let word = match level {
        Level::Error => "error: ",
        Level::Warn => "warning: ",
        Level::Info | Level::Done => "",
    };
    print(level, &format!("{word}{text} ({file}:{line})"));
    keep(level, None, &text);
}

/// Whether the editor reads what is printed, and wants every line to say how
/// bad it is.
fn levels_wanted() -> bool {
    static WANTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("PONKO_MESSAGE_LEVELS").is_ok_and(|v| v == "1"))
}

fn print(level: Level, line: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        let line = &line.into();
        match level {
            Level::Error => web_sys::console::error_1(line),
            Level::Warn => web_sys::console::warn_1(line),
            Level::Info | Level::Done => web_sys::console::log_1(line),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = level;
        eprintln!("{line}");
    }
}
