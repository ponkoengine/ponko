//! What the engine and the game have to say while a game is made: warnings,
//! mistakes in files, and that a file was read again.
//!
//! ```
//! # let level = "levels/yard.json";
//! ponko::warn!("no spawn point in {level}");
//! let said = ponko::messages::all();
//! assert_eq!(said.last().unwrap().text, "no spawn point in levels/yard.json");
//! ```
//!
//! See [What the game says is wrong](https://ponko.dev/guide/screen-messages.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! Everything goes to the terminal (the browser's console on the web), and
//! the newest lines stay in memory. A debug build also shows them at the
//! bottom left of its window, where whoever makes the game is looking; the
//! inspector has a page of them, and tools ask for `messages.list`. See
//! [Messages on the screen](https://ponko.dev/guide/screen-messages.html) in the
//! guide.

pub use ponko_base::messages::{Level, Message, all, clear};

#[doc(hidden)]
pub use ponko_base::messages::say_from_game;

pub(crate) mod show;

/// Says that something is probably not as it was meant: in the terminal, and
/// in a debug build at the bottom left of the window for eight seconds. Takes
/// what `println!` does.
///
/// ```
/// # let (level, spawns) = ("levels/yard.json", 0);
/// if spawns == 0 {
///     ponko::warn!("no spawn point in {level}");
/// }
/// ```
#[macro_export]
macro_rules! warn {
    ($($text:tt)+) => {
        $crate::messages::say_from_game(
            $crate::messages::Level::Warn, file!(), line!(), format_args!($($text)+),
        )
    };
}

/// Says that something doesn't work: as [`warn!`](crate::warn), and it stays
/// on the screen until it is clicked.
///
/// ```
/// ponko::error!("the shop has no goods: is data/shop.json empty?");
/// ```
#[macro_export]
macro_rules! error {
    ($($text:tt)+) => {
        $crate::messages::say_from_game(
            $crate::messages::Level::Error, file!(), line!(), format_args!($($text)+),
        )
    };
}

/// The `messages.list` answer: the last `max`, the newest last.
pub(crate) fn list(max: usize) -> serde_json::Value {
    let said = |m: &Message| {
        serde_json::json!({
            "level": m.level,
            "source": m.source,
            "text": m.text,
            "count": m.count,
            "place": m.place(),
            "seconds_ago": m.at.elapsed().as_secs_f32(),
        })
    };
    ponko_base::messages::with_all(|all| {
        let skip = all.len().saturating_sub(max);
        serde_json::json!({ "messages": all.iter().skip(skip).map(said).collect::<Vec<_>>() })
    })
}
