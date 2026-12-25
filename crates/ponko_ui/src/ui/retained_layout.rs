//! Skipping layout when nothing changed. Taffy keeps a cache per node and
//! marks a node dirty (with its ancestors) when its style or children
//! change; the tree only has to mark the nodes whose *text* measures
//! differently, which Taffy can't see: their text, font, size, wrapping,
//! slant, widget or rich markup changed, or, for every node, the window size,
//! the scale or the fonts did. A root with nothing dirty keeps its layout.
use super::retained::{Node, Ui, UiWidget};
use crate::text::{Font, WrapRoom};
use glam::Vec2;

/// What a node's text was measured from in the last layout.
#[derive(Default)]
#[doc(hidden)]
pub struct Measured {
    /// `None` until its first layout.
    widget: Option<UiWidget>,
    text: String,
    font: Font,
    size: u32,
    wrap: bool,
    italic: bool,
    /// The parsed markup's revision, for a rich node.
    rich: Option<u64>,
}

/// What every node's layout was computed for: when it changes, every
/// node is measured again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct LayoutKey {
    pub viewport: Vec2,
    pub safe_area: Option<crate::rect::Rect>,
    pub picture: Option<crate::rect::Rect>,
    pub scale: f32,
    pub pixels: f32,
    pub external_fonts: bool,
    pub fonts: u64,
    /// The least height of a control and the theme's spacing: what a
    /// control's own size comes from.
    pub control: [f32; 2],
}

/// The layouts so far ([`Ui::layout_passes`]) and what the last one was
/// computed for.
#[derive(Default)]
pub(super) struct LayoutCache {
    pub key: Option<LayoutKey>,
    pub passes: u64,
    /// How many times the nodes were placed.
    pub placed: u64,
    /// The names in rich text that every node was parsed with.
    pub names: u64,
    /// Each node's text as measured, by slot. Kept while what it is
    /// measured from holds, so a label Taffy asks again (its row resized
    /// around it) is not measured again.
    pub sizes: Vec<TextSizes>,
    /// What the window's edges covered, for what bleeds.
    pub edges: [f32; 4],
}

/// How many ranges of widths a wrapped text keeps its height for: a row
/// resized back and forth, or Taffy asking for its smallest and its
/// largest size, finds them kept.
const WIDTHS: usize = 4;

/// A node's text as measured, in layout units: its size unwrapped, its
/// narrowest width, its height wrapped at each of the last few ranges of
/// widths that wrap it the same way.
#[derive(Default, Clone)]
pub(super) struct TextSizes {
    /// Its width and height on unwrapped lines.
    natural: Option<Vec2>,
    /// Wrapped: its widest word or image, as narrow as it can wrap.
    min_content: Option<f32>,
    /// Wrapped: its height for each range of widths that wraps it one
    /// way, the oldest replaced first.
    wrapped: [(WrapRoom, f32); WIDTHS],
    /// How many of `wrapped` are measured.
    len: u8,
    /// The one replaced next once all are.
    next: u8,
}

impl TextSizes {
    /// Its unwrapped size, measured with `measure` the first time.
    pub(super) fn natural(&mut self, measure: impl FnOnce() -> Vec2) -> Vec2 {
        *self.natural.get_or_insert_with(measure)
    }

    /// Its narrowest width, measured with `measure` the first time.
    pub(super) fn min_content(&mut self, measure: impl FnOnce() -> f32) -> f32 {
        *self.min_content.get_or_insert_with(measure)
    }

    /// What it needs in a box `width` physical pixels wide, as far as it was
    /// measured: a text that wraps goes on in the next line.
    pub(super) fn needs(&self, wrap: bool, width: f32) -> Vec2 {
        if !wrap {
            return self.natural.unwrap_or_default();
        }
        let mut known = self.wrapped[..usize::from(self.len)].iter();
        let height = known.find(|(room, _)| room.holds(width)).map_or(0.0, |w| w.1);
        Vec2::new(0.0, height)
    }

    /// Its height wrapped at `width`, measured with `measure` (given the
    /// room to wrap in, and narrowing it to the widths that wrap the same
    /// way) unless `width` wraps it as one of the last few it was measured
    /// at did. `width` is in the units its wrapping compares widths in.
    pub(super) fn wrapped(&mut self, width: f32, measure: impl FnOnce(&mut WrapRoom) -> f32) -> f32 {
        let len = usize::from(self.len);
        if let Some(&(_, height)) = self.wrapped[..len].iter().find(|(room, _)| room.holds(width)) {
            return height;
        }
        let mut room = WrapRoom::new(width);
        let height = measure(&mut room);
        let at = if len < WIDTHS {
            self.len += 1;
            len
        } else {
            let at = usize::from(self.next);
            self.next = ((at + 1) % WIDTHS) as u8;
            at
        };
        self.wrapped[at] = (room, height);
        height
    }
}

impl Node {
    /// Whether what its text is measured from changed since the last
    /// layout; remembers it. Copies the text only when it changed.
    pub(super) fn measure_changed(&mut self) -> bool {
        let rich = self.rich.as_deref().map(|r| r.parsed);
        let m = &mut self.measured;
        if m.widget == Some(self.widget)
            && m.font == self.paint.font
            && m.size == self.paint.font_size.to_bits()
            && m.wrap == self.paint.wrap
            && m.italic == self.italic
            && m.rich == rich
            && m.text == self.text
        {
            return false;
        }
        m.widget = Some(self.widget);
        m.font = self.paint.font;
        m.size = self.paint.font_size.to_bits();
        m.wrap = self.paint.wrap;
        m.italic = self.italic;
        m.rich = rich;
        m.text.clear();
        m.text.push_str(&self.text);
        true
    }
}

impl Ui {
    /// How many times the tree has been laid out: Taffy run over the
    /// screens and HUDs, their text measured. The engine asks for a layout
    /// before the frame's systems and again before drawing, but one runs
    /// only when something changed since the last: the window size, the
    /// scale, the fonts, a node's layout, text, font or size, a node added,
    /// removed or shown. A frame where nothing changed costs no layout; one
    /// where a label's text changed measures that label again and lays out
    /// the nodes it moves. Scrolling and animations of drawn properties
    /// move what was laid out without a layout.
    ///
    /// For tests and profiling: the count says whether a UI that should be
    /// still is laid out every frame.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiInput};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let score = ui.label(root, "Score: 0").id();
    /// ui.show_hud(root);
    /// ui.frame(vec2(800.0, 600.0), &UiInput::default());
    /// let laid_out = ui.layout_passes();
    /// ui.set_text(score, "Score: 0"); // the same text
    /// ui.frame(vec2(800.0, 600.0), &UiInput::default());
    /// assert_eq!(ui.layout_passes(), laid_out, "nothing changed");
    /// ui.set_text(score, "Score: 10");
    /// ui.frame(vec2(800.0, 600.0), &UiInput::default());
    /// assert_eq!(ui.layout_passes(), laid_out + 1);
    /// ```
    pub fn layout_passes(&self) -> u64 {
        self.layout_cache.passes
    }

    /// What a layout in `viewport` is computed for now.
    pub(super) fn layout_key(&self, viewport: Vec2) -> LayoutKey {
        LayoutKey {
            viewport,
            safe_area: self.safe_area,
            picture: self.picture,
            scale: self.scale,
            pixels: self.pixels,
            external_fonts: self.external_fonts,
            fonts: self.measure.revision(),
            control: [self.control_height(), self.theme.spacing],
        }
    }

    /// Marks for Taffy the nodes whose text measures differently now, and
    /// every node when `key` differs from the last layout's. True if a
    /// shown root has something to lay out.
    pub(super) fn mark_layout_changes(&mut self, key: LayoutKey) -> bool {
        let all = self.layout_cache.key != Some(key);
        let sizes = &mut self.layout_cache.sizes;
        sizes.resize(self.nodes.len(), TextSizes::default());
        // Only a node that was lent out can have another text or size.
        let looked_at = if all { self.nodes.len() } else { self.nodes.lent().len() };
        for i in 0..looked_at {
            let slot = if all { i } else { self.nodes.lent()[i] };
            if let Some(n) = self.nodes.quiet(slot)
                && n.measure_changed() | all
            {
                let _ = self.tree.mark_dirty(n.layout);
                sizes[slot] = TextSizes::default();
            }
        }
        self.nodes.forget_lent();
        self.layout_cache.key = Some(key);
        let over = self.toasts.root();
        let roots = self
            .huds
            .iter()
            .chain(self.screens.iter().map(|s| &s.root))
            .chain(over.iter());
        let mut stale = false;
        for root in roots {
            if let Some(n) = self.node(*root) {
                stale |= self.tree.dirty(n.layout).unwrap_or(true);
            }
        }
        stale
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::{Ui, UiInput, UiLayout};
    use glam::{Vec2, vec2};

    const VIEW: Vec2 = Vec2::new(800.0, 600.0);

    /// How far a 300 x 100 scroll area scrolls when it holds a 64 tall panel
    /// at y 150 with a 170 x 16 label at y 44 in it (font 12) showing `text`.
    fn furthest_scroll(text: &str, rich: bool, wrap: bool) -> f32 {
        use crate::ui::{UiPaint, UiWidget};
        let mut ui = Ui::default();
        let root = ui.root().layout(UiLayout::fill()).id();
        let scroll = ui.add_child(root, UiWidget::Scroll, UiLayout::fixed(300.0, 100.0));
        let panel = ui.add_child(
            scroll,
            UiWidget::Panel,
            UiLayout::fixed(300.0, 64.0).left(0.0).top(150.0),
        );
        let label = ui.add_child(panel, UiWidget::Label, UiLayout::fixed(170.0, 16.0).left(0.0).top(44.0));
        ui.set_paint(
            label,
            UiPaint {
                font_size: 12.0,
                wrap,
                ..Default::default()
            },
        );
        ui.set_rich(label, rich);
        ui.set_text(label, text);
        ui.push_modeless(root);
        ui.frame(VIEW, &UiInput::default());
        ui.set_scroll(scroll, Vec2::splat(10_000.0));
        ui.frame(VIEW, &UiInput::default());
        ui.scroll(scroll).unwrap().y
    }

    #[test]
    fn a_fixed_size_label_adds_its_box_to_a_scroll_extent_whatever_its_text() {
        let plain = furthest_scroll("Sold out today", false, true);
        assert_eq!(plain, 114.0, "the panel's bottom");
        assert_eq!(furthest_scroll("", false, true), plain);
        for text in [
            "[b]Sold out today[/b]",
            "[i]Sold out today[/i]",
            "[i][/i]",
            "Sold [b]out[/b] today",
        ] {
            assert_eq!(furthest_scroll(text, true, true), plain, "{text}");
            assert_eq!(furthest_scroll(text, true, false), plain, "{text}, unwrapped");
        }
    }

    /// A menu with a HUD; one frame laid out.
    fn menu() -> (Ui, crate::ui::UiId, crate::ui::UiId) {
        let mut ui = Ui::default();
        let hud = ui.root().layout(UiLayout::fill().padding(8.0)).id();
        let score = ui.label(hud, "Score: 0").id();
        ui.show_hud(hud);
        let menu = ui.root().layout(UiLayout::centered(300.0, 200.0).gap(8.0)).id();
        let play = ui.button(menu, "Play").layout(UiLayout::row(40.0)).id();
        ui.button(menu, "Quit").layout(UiLayout::row(40.0));
        ui.push_modeless(menu);
        ui.frame(VIEW, &UiInput::default());
        (ui, score, play)
    }

    fn passes_over(ui: &mut Ui, frames: usize, input: &UiInput) -> u64 {
        let before = ui.layout_passes();
        for _ in 0..frames {
            ui.frame(VIEW, input);
        }
        ui.layout_passes() - before
    }

    #[test]
    fn first_frame_lays_out_once() {
        let (ui, ..) = menu();
        assert_eq!(ui.layout_passes(), 1);
    }

    #[test]
    fn still_frames_cost_no_layout() {
        let (mut ui, score, _) = menu();
        assert_eq!(passes_over(&mut ui, 10, &UiInput::default()), 0);
        // The pointer resting on a button, frame after frame.
        let still = UiInput {
            pointer: vec2(400.0, 280.0),
            dt: 1.0 / 60.0,
            ..Default::default()
        };
        ui.frame(VIEW, &still);
        assert_eq!(passes_over(&mut ui, 10, &still), 0);
        // A HUD system writing the text the label already shows.
        let before = ui.layout_passes();
        for _ in 0..10 {
            ui.set_text(score, "Score: 0");
            ui.frame(VIEW, &still);
        }
        assert_eq!(ui.layout_passes(), before);
    }

    #[test]
    fn changed_text_is_laid_out_again() {
        let (mut ui, _, _) = menu();
        // In a row a label is as wide as its text.
        let bar = ui.root().layout(UiLayout::row(30.0)).id();
        let score = ui.label(bar, "Score: 0").id();
        ui.show_hud(bar);
        ui.frame(VIEW, &UiInput::default());
        let narrow = ui.rect(score).unwrap();
        ui.set_text(score, "Score: 1,000,000");
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 1);
        assert!(ui.rect(score).unwrap().size().x > narrow.size().x, "measured again");
        assert_eq!(passes_over(&mut ui, 5, &UiInput::default()), 0);
    }

    #[test]
    fn changed_paint_size_is_laid_out_again() {
        let (mut ui, score, _) = menu();
        let small = ui.rect(score).unwrap();
        let mut paint = ui.paint(score).unwrap();
        paint.font_size *= 2.0;
        ui.set_paint(score, paint);
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 1);
        assert!(ui.rect(score).unwrap().size().y > small.size().y);
    }

    #[test]
    fn changed_layout_is_laid_out_again() {
        let (mut ui, _, play) = menu();
        ui.set_layout(play, UiLayout::row(60.0));
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 1);
        assert_eq!(ui.rect(play).unwrap().size().y, 60.0);
        // The same layout again changes nothing.
        ui.set_layout(play, UiLayout::row(60.0));
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 0);
    }

    #[test]
    fn window_size_and_scale_lay_out_again() {
        let (mut ui, _, play) = menu();
        let before = ui.layout_passes();
        ui.frame(vec2(1024.0, 768.0), &UiInput::default());
        assert_eq!(ui.layout_passes(), before + 1);
        let at = ui.rect(play).unwrap();
        ui.set_scale(2.0);
        ui.frame(vec2(1024.0, 768.0), &UiInput::default());
        assert_eq!(ui.layout_passes(), before + 2);
        assert_eq!(ui.rect(play).unwrap().size().x, at.size().x * 2.0);
    }

    #[test]
    fn added_removed_and_pushed_nodes_lay_out_again() {
        let (mut ui, score, _) = menu();
        let hud = ui.parent(score).unwrap();
        let coins = ui.label(hud, "Coins: 3").id();
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 1);
        assert!(ui.rect(coins).unwrap().size().y > 0.0);
        ui.remove(coins);
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 1);
        // A screen built while another was up, pushed later.
        let dialog = ui.root().layout(UiLayout::centered(200.0, 100.0)).id();
        let ok = ui.button(dialog, "OK").layout(UiLayout::fill()).id();
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 0, "not shown yet");
        ui.push_modal(dialog);
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 1);
        assert_eq!(ui.rect(ok).unwrap().size(), vec2(200.0, 100.0));
        // Popped and pushed again: its layout still holds.
        ui.pop_screen();
        ui.push_modal(dialog);
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 0);
        assert_eq!(ui.rect(ok).unwrap().size(), vec2(200.0, 100.0));
    }

    #[test]
    fn typing_lays_out_the_frame_it_types() {
        let mut ui = Ui::default();
        let root = ui.root().layout(UiLayout::fill()).id();
        let name = ui.text_input(root).layout(UiLayout::auto()).focused().id();
        ui.push_modeless(root);
        ui.frame(VIEW, &UiInput::default());
        let typed = UiInput {
            text: "Ada".into(),
            ..Default::default()
        };
        assert_eq!(passes_over(&mut ui, 1, &typed), 1);
        assert_eq!(ui.text(name), Some("Ada"));
        assert_eq!(passes_over(&mut ui, 3, &UiInput::default()), 0);
    }

    /// A row of a panel `width` wide and a plain and a rich wrapped label
    /// sharing what is left; laid out once. Returns the UI, the panel and
    /// the labels.
    fn wrapped_row(width: f32) -> (Ui, crate::ui::UiId, [crate::ui::UiId; 2]) {
        let mut ui = Ui::default();
        let root = ui.root().layout(UiLayout::centered(400.0, 300.0)).id();
        let row = ui.panel(root).layout(UiLayout::row(200.0).gap(4.0)).id();
        let panel = ui.panel(row).layout(UiLayout::fixed(width, 20.0)).id();
        let plain = ui
            .label(
                row,
                "A paragraph long enough to wrap onto a few lines next to the panel.",
            )
            .wrap()
            .layout(UiLayout::auto().grow(1.0))
            .id();
        let rich = ui
            .label(
                row,
                "[color=#ff0]Gold[/color] and [b]a few more words[/b] to wrap as well.",
            )
            .rich()
            .wrap()
            .layout(UiLayout::auto().grow(1.0))
            .id();
        ui.push_modeless(root);
        ui.frame(VIEW, &UiInput::default());
        (ui, panel, [plain, rich])
    }

    #[test]
    fn wrapped_text_is_measured_once_per_width_it_is_offered() {
        let widths = [60.0, 140.0];
        let (mut ui, panel, labels) = wrapped_row(widths[0]);
        let sizes = |ui: &Ui| labels.map(|l| ui.rect(l).unwrap().size());
        let first = sizes(&ui);
        // The panel resized back and forth: each width is measured once.
        ui.set_layout(panel, UiLayout::fixed(widths[1], 20.0));
        ui.frame(VIEW, &UiInput::default());
        let second = sizes(&ui);
        assert_ne!(first, second, "the labels wrap differently");
        for round in 0..6 {
            let width = widths[round % 2];
            ui.set_layout(panel, UiLayout::fixed(width, 20.0));
            let (passes, measured) = (ui.layout_passes(), ui.measure.layouts());
            ui.frame(VIEW, &UiInput::default());
            assert_eq!(ui.layout_passes(), passes + 1, "laid out");
            assert_eq!(ui.measure.layouts(), measured, "{width} wide again: no text measured");
            assert_eq!(sizes(&ui), [first, second][round % 2], "{width} wide: the same sizes");
        }
        // What is kept is what a fresh layout gives.
        for width in widths {
            ui.set_layout(panel, UiLayout::fixed(width, 20.0));
            ui.frame(VIEW, &UiInput::default());
            let (fresh, _, fresh_labels) = wrapped_row(width);
            assert_eq!(
                sizes(&ui),
                fresh_labels.map(|l| fresh.rect(l).unwrap().size()),
                "{width} wide"
            );
        }
        // The controls: a new width is measured, and the kept widths are
        // bounded: after four others, the first is measured again.
        ui.set_layout(panel, UiLayout::fixed(100.0, 20.0));
        let measured = ui.measure.layouts();
        ui.frame(VIEW, &UiInput::default());
        assert!(ui.measure.layouts() > measured, "a new width is measured");
        for width in [70.0, 80.0, 90.0, 110.0] {
            ui.set_layout(panel, UiLayout::fixed(width, 20.0));
            ui.frame(VIEW, &UiInput::default());
        }
        ui.set_layout(panel, UiLayout::fixed(widths[0], 20.0));
        let measured = ui.measure.layouts();
        ui.frame(VIEW, &UiInput::default());
        assert!(
            ui.measure.layouts() > measured,
            "a width long forgotten is measured again"
        );
        assert_eq!(sizes(&ui), first);
        // New text is measured again at a width it had.
        ui.set_text(
            labels[0],
            "Another paragraph, long enough to wrap onto a few lines too.",
        );
        let measured = ui.measure.layouts();
        ui.frame(VIEW, &UiInput::default());
        assert!(ui.measure.layouts() > measured, "new text is measured");
    }

    #[test]
    fn scrolling_moves_nodes_without_a_layout() {
        let mut ui = Ui::default();
        let root = ui.root().layout(UiLayout::fill()).id();
        let scroll = ui.scroll_area(root).layout(UiLayout::fixed(200.0, 100.0)).id();
        let first = ui.label(scroll, "First").layout(UiLayout::row(40.0)).id();
        for i in 0..10 {
            ui.label(scroll, format!("Row {i}")).layout(UiLayout::row(40.0));
        }
        ui.push_modeless(root);
        ui.frame(VIEW, &UiInput::default());
        let top = ui.rect(first).unwrap().min.y;
        ui.set_scroll(scroll, vec2(0.0, 30.0));
        assert_eq!(passes_over(&mut ui, 1, &UiInput::default()), 0);
        assert_eq!(ui.rect(first).unwrap().min.y, top - 30.0, "placed where it scrolled");
    }
}
