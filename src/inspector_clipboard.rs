//! Copy, Cut and Paste in the panels: the Edit menu's entries and their
//! keys. The work is `editor::clipboard`'s; this keeps what was copied
//! and puts it on the window's clipboard as text.

use egui::Ui;

use super::{DUPLICATE_OFFSET, Panels, keys::Action};
use crate::ctx::Ctx;
use crate::editor::{self, clipboard::Clip};

/// What Copy or Cut took last, and how often it was pasted into the
/// world there is now (each paste beside the originals goes further).
pub(crate) struct Held {
    clip: Clip,
    pastes: u32,
    loads: u64,
}

impl Panels {
    /// Copy, Cut and Paste by key. Returns whether one of them acted.
    pub(crate) fn clipboard_keys(&mut self, ui: &Ui, ctx: &mut Ctx) -> bool {
        let (copy, cut, paste, text) = ui.input(|i| {
            let text = i.events.iter().find_map(|e| match e {
                egui::Event::Paste(text) => Some(text.clone()),
                _ => None,
            });
            (
                self.keys.pressed(i, Action::Copy),
                self.keys.pressed(i, Action::Cut),
                self.keys.pressed(i, Action::Paste),
                text,
            )
        });
        if copy {
            self.copy_selection(ui.ctx(), ctx);
        } else if cut {
            self.cut_selection(ui.ctx(), ctx);
        } else if paste {
            self.paste(ctx, text.as_deref());
        } else {
            return false;
        }
        true
    }

    /// Whether Paste has something to paste.
    #[cfg_attr(not(feature = "editor"), allow(dead_code))]
    pub(crate) fn can_paste(&self) -> bool {
        self.clipboard.is_some()
    }

    /// Copies the selection with what hangs off it: kept here, and on the
    /// window's clipboard as text.
    pub(crate) fn copy_selection(&mut self, egui: &egui::Context, ctx: &Ctx) {
        let clip = Clip::copy(ctx, &self.selection());
        if let Some(clip) = self.report(clip) {
            self.hold(egui, ctx, clip, "Copied");
        }
    }

    /// Copies the selection, then deletes it (one undo step).
    pub(crate) fn cut_selection(&mut self, egui: &egui::Context, ctx: &mut Ctx) {
        let selection = self.selection();
        let clip = ctx.edit(|ed, ctx| ed.cut(ctx, &selection));
        if let Some(clip) = self.report(clip) {
            self.select(None, false);
            self.hold(egui, ctx, clip, "Cut");
        }
    }

    fn hold(&mut self, egui: &egui::Context, ctx: &Ctx, clip: Clip, did: &str) {
        egui.copy_text(clip.to_text());
        self.status = Some(format!("{did} {}", entities(clip.len())));
        self.clipboard = Some(Held {
            clip,
            pastes: 0,
            loads: ctx.scene_loads,
        });
    }

    /// Pastes `text` (the window's clipboard, when the window gave it),
    /// else what was copied here, and selects the copies. Beside the
    /// originals when they are still in this world, else where they were.
    pub(crate) fn paste(&mut self, ctx: &mut Ctx, text: Option<&str>) {
        if let Some(text) = text {
            let Some(clip) = self.report(Clip::from_text(text)) else {
                return;
            };
            if self.clipboard.as_ref().is_none_or(|h| h.clip != clip) {
                self.clipboard = Some(Held {
                    clip,
                    pastes: 0,
                    loads: ctx.scene_loads,
                });
            }
        }
        let Some(held) = self.clipboard.as_mut() else {
            self.error = Some("nothing copied to paste: select entities and copy them first".into());
            return;
        };
        if held.loads != ctx.scene_loads {
            held.loads = ctx.scene_loads;
            held.pastes = 0;
        }
        let steps = held.pastes + u32::from(held.clip.originals_in(ctx));
        let offset = DUPLICATE_OFFSET * steps as f32;
        #[cfg(feature = "3d")]
        let offset3 = editor::Offset3(super::scene::DUPLICATE_OFFSET3 * steps as f32);
        #[cfg(not(feature = "3d"))]
        let offset3 = editor::Offset3::ZERO;
        let clip = held.clip.clone();
        let copies = ctx.edit(|ed, ctx| ed.paste(ctx, &clip, offset, offset3));
        let Some(copies) = self.report(copies) else {
            return;
        };
        if let Some(held) = self.clipboard.as_mut() {
            held.pastes += 1;
        }
        self.status = Some(format!("Pasted {}", entities(clip.len())));
        self.select(None, false);
        for c in copies {
            self.select(Some(c), true);
        }
    }
}

fn entities(n: usize) -> String {
    if n == 1 {
        "1 entity".into()
    } else {
        format!("{n} entities")
    }
}
