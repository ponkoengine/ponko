//! The newest messages over the game's picture, bottom left, in debug
//! builds. They take one kind of input: a click on them.

use std::time::Duration;

use glam::Vec2;
use web_time::Instant;

use ponko_base::messages::{KEEP, Level, Message, with_all};
use crate::camera::Rect;
use crate::color::Color;
use crate::gfx::Graphics;
use crate::text::{Font, TextParams};

/// The most lines at once.
const LINES: usize = 5;
const SIZE: f32 = 15.0;
/// Over the game's UI, under the numbers of `PONKO_HUD`.
const Z: f32 = 90.0;
const PAD: f32 = 8.0;

/// What a click on a message gives: its place in a file, for the clipboard.
pub(crate) type Copied = Option<String>;

#[derive(Default)]
pub(crate) struct Shown {
    /// Whether they are shown at all.
    pub(crate) on: bool,
    /// Where each was drawn last, by its id.
    places: Vec<(u64, Rect)>,
    /// The one that is shown in full.
    open: Option<u64>,
    /// Those that were clicked away, with how often they had come by then.
    away: Vec<(u64, u32)>,
}

impl Shown {
    /// As the game wants it, unless `PONKO_MESSAGES` (in a browser, the
    /// page's `?messages`) is `0` or `1`.
    pub(crate) fn new(wanted: bool) -> Self {
        #[cfg(target_arch = "wasm32")]
        let setting = crate::web::query_param("messages");
        #[cfg(not(target_arch = "wasm32"))]
        let setting = std::env::var("PONKO_MESSAGES").ok();
        let on = match setting.as_deref() {
            Some("0") => false,
            Some("1") => true,
            _ => wanted,
        };
        Self {
            on,
            ..Self::default()
        }
    }

    /// Takes a click at `at`: whether it was on a message, and the place in a
    /// file to copy. The first click opens a message in full, the next one
    /// puts it away.
    pub(crate) fn click(&mut self, at: Vec2) -> Option<Copied> {
        let (id, _) = *self.places.iter().find(|(_, rect)| rect.contains(at))?;
        let message = with_all(|all| all.iter().find(|m| m.id == id).cloned())?;
        if self.open == Some(id) {
            self.open = None;
            self.away.retain(|(old, _)| *old != id);
            self.away.push((id, message.count));
            if self.away.len() > KEEP {
                self.away.remove(0);
            }
            return Some(None);
        }
        self.open = Some(id);
        Some(message.place())
    }

    fn is_due(&self, message: &Message, now: Instant) -> bool {
        let away = self
            .away
            .iter()
            .any(|(id, count)| (*id, *count) == (message.id, message.count));
        let open = self.open == Some(message.id);
        let fresh = shown_for(message.level).is_none_or(|long| now.saturating_duration_since(message.at) < long);
        !away && (fresh || open)
    }

    /// Draws them for this frame into `room` of the window.
    pub(crate) fn draw(&mut self, gfx: &mut Graphics, room: Rect) {
        self.places.clear();
        if !self.on {
            return;
        }
        let now = Instant::now();
        let (lines, more) = with_all(|all| {
            let due = || all.iter().rev().filter(|m| self.is_due(m, now));
            let lines: Vec<Message> = due().take(LINES).cloned().collect();
            (lines, due().count().saturating_sub(LINES))
        });
        if lines.is_empty() {
            return;
        }
        let width = (room.size().x - 2.0 * PAD).clamp(0.0, 900.0);
        let mut bottom = room.max.y - PAD;
        for message in &lines {
            let open = self.open == Some(message.id);
            let mut text = if open {
                message.text.clone()
            } else {
                message.text.lines().next().unwrap_or_default().to_string()
            };
            let mut count = String::new();
            if message.count > 1 && message.level != Level::Done {
                count = format!("  ×{}", message.count);
            }
            let inner = width - 3.0 * PAD - gfx.measure_text(&count, SIZE).x;
            text = if open {
                wrapped(gfx, &text, inner)
            } else {
                cut(gfx, &text, inner)
            };
            if open {
                let hint = match message.place() {
                    Some(place) => format!("{place} copied. Click: away"),
                    None => "Click: away".to_string(),
                };
                text = format!("{text}\n{hint}");
            }
            let size = gfx.measure_text(&text, SIZE);
            let wide = size.x + gfx.measure_text(&count, SIZE).x + 3.0 * PAD;
            let rect = Rect::new(room.min.x + PAD, bottom - size.y - PAD, wide, size.y + PAD);
            self.panel(gfx, rect, message.level);
            let at = rect.min + Vec2::new(2.0 * PAD, PAD * 0.5);
            gfx.draw_text_ex(&text, at, params(Color::WHITE));
            let after = at + Vec2::X * size.x;
            gfx.draw_text_ex(&count, after, params(Color::rgb(0.7, 0.7, 0.72)));
            self.places.push((message.id, rect));
            bottom = rect.min.y - 3.0;
        }
        if more > 0 {
            let text = format!("{more} more: messages.list, or the inspector's page Messages");
            let size = gfx.measure_text(&text, SIZE);
            let rect = Rect::new(
                room.min.x + PAD,
                bottom - size.y - PAD,
                (size.x + 3.0 * PAD).min(width),
                size.y + PAD,
            );
            self.panel(gfx, rect, Level::Info);
            let text = cut(gfx, &text, width - 3.0 * PAD);
            gfx.draw_text_ex(
                &text,
                rect.min + Vec2::new(2.0 * PAD, PAD * 0.5),
                params(Color::rgb(0.7, 0.7, 0.72)),
            );
        }
    }

    fn panel(&self, gfx: &mut Graphics, rect: Rect, level: Level) {
        gfx.ui_fill(rect, Color::rgba(0.05, 0.05, 0.07, 0.86), Z);
        let color = match level {
            Level::Info => Color::rgb(0.5, 0.5, 0.55),
            Level::Done => Color::rgb(0.35, 0.8, 0.45),
            Level::Warn => Color::rgb(1.0, 0.72, 0.2),
            Level::Error => Color::rgb(0.96, 0.33, 0.3),
        };
        let edge = Rect::new(rect.min.x, rect.min.y, 4.0, rect.size().y);
        gfx.ui_fill(edge, color, Z + 0.5);
    }
}

fn params(color: Color) -> TextParams {
    TextParams {
        font: Font::DEFAULT,
        size: SIZE,
        color,
        z: Z + 1.0,
        ..TextParams::default()
    }
}

/// `text` as far as it fits into `width`.
fn cut(gfx: &mut Graphics, text: &str, width: f32) -> String {
    if gfx.measure_text(text, SIZE).x <= width {
        return text.to_string();
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let fits = ends.partition_point(|&end| gfx.measure_text(&format!("{}...", &text[..end]), SIZE).x <= width);
    format!("{}...", &text[..ends[fits.saturating_sub(1)]])
}

/// `text` with a line ended before the word that would go past `width`.
fn wrapped(gfx: &mut Graphics, text: &str, width: f32) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let mut now = String::new();
        for word in line.split(' ') {
            let longer = if now.is_empty() {
                word.to_string()
            } else {
                format!("{now} {word}")
            };
            if !now.is_empty() && gfx.measure_text(&longer, SIZE).x > width {
                out.push_str(&now);
                out.push('\n');
                now = word.to_string();
            } else {
                now = longer;
            }
        }
        out.push_str(&cut(gfx, &now, width));
        out.push('\n');
    }
    out.pop();
    out
}

/// How long a message lies over the game: `None` for as long as it holds.
fn shown_for(level: Level) -> Option<Duration> {
    match level {
        Level::Info => Some(Duration::ZERO),
        Level::Done => Some(Duration::from_secs(2)),
        Level::Warn => Some(Duration::from_secs(8)),
        Level::Error => None,
    }
}
