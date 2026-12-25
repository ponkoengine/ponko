//! Where glyphs go in the glyph atlas: square pages, each a texture of its
//! own, that glyphs fill in rows. A page is added when a frame needs more
//! glyphs than the pages hold, so none are lost, and pages go again once
//! nothing uses them.

/// A page's side length in pixels, but for a glyph too big for it.
pub(super) const PAGE: u32 = 1024;
/// Pixels of empty space around each glyph, so linear filtering doesn't
/// bleed neighbors in.
pub(super) const PAD: u32 = 1;
/// The most pixels all pages have: 16 pages of [`PAGE`], 64 MiB on the GPU.
/// That is twice what a 3840 x 2160 screen shows, so only glyphs under each
/// other or off the screen reach it.
const MAX_PIXELS: u64 = 16 * PAGE as u64 * PAGE as u64;
/// Frames after starting over before the atlas may start over again. A
/// screen that needs several pages fills them within a few frames, and keeps
/// them: starting over then would draw the same glyphs again every frame.
/// Pages that fill up over a longer time hold glyphs no longer shown.
const SETTLED: u32 = 120;

/// Rows of glyphs in a square: the next free spot and the current row's
/// height.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shelves {
    pub side: u32,
    cursor: [u32; 2],
    row: u32,
}

impl Shelves {
    pub fn new(side: u32) -> Self {
        Self {
            side,
            cursor: [PAD, PAD],
            row: 0,
        }
    }

    /// Room for `size` pixels; `None` when there is none left.
    pub fn place(&mut self, size: [u32; 2]) -> Option<[u32; 2]> {
        let (mut cursor, mut row) = (self.cursor, self.row);
        if cursor[0] + size[0] + PAD > self.side {
            cursor = [PAD, cursor[1] + row + PAD];
            row = 0;
        }
        if cursor[0] + size[0] + PAD > self.side || cursor[1] + size[1] + PAD > self.side {
            return None;
        }
        self.cursor = [cursor[0] + size[0] + PAD, cursor[1]];
        self.row = row.max(size[1]);
        Some(cursor)
    }

    fn is_empty(&self) -> bool {
        self.cursor == [PAD, PAD]
    }
}

impl Default for Shelves {
    fn default() -> Self {
        Self::new(PAGE)
    }
}

/// The glyph atlas's pages.
#[derive(Debug)]
pub(super) struct Pages {
    pages: Vec<Shelves>,
    /// The page the next glyph goes to.
    open: usize,
    /// The longest side a page can have: the GPU's largest texture.
    pub max_side: u32,
    /// Frames since it started over.
    age: u32,
    /// A page came into use since the last frame.
    grew: bool,
    /// No room for a glyph and no page to add: nothing is placed until it
    /// starts over.
    full: bool,
    warned: bool,
}

impl Default for Pages {
    fn default() -> Self {
        Self {
            pages: vec![Shelves::new(PAGE)],
            open: 0,
            max_side: PAGE,
            age: 0,
            grew: false,
            full: false,
            warned: false,
        }
    }
}

impl Pages {
    /// How many pages there are, each with a texture once it is drawn from.
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    /// The side of page `page` in pixels.
    pub fn side(&self, page: usize) -> u32 {
        self.pages[page].side
    }

    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Whether a glyph of `size` pixels fits in the largest page there can be.
    pub fn can_hold(&self, size: [u32; 2]) -> bool {
        size[0].max(size[1]) + 2 * PAD <= self.max_side.max(PAGE)
    }

    /// A page and a place on it for a glyph of `size` pixels, on a new page
    /// if need be; `None` when the atlas is as big as it gets.
    pub fn place(&mut self, size: [u32; 2]) -> Option<(usize, [u32; 2])> {
        if self.full {
            return None;
        }
        let needed = size[0].max(size[1]) + 2 * PAD;
        if needed <= PAGE
            && let Some(at) = self.pages[self.open].place(size)
        {
            return Some((self.open, at));
        }
        // A glyph bigger than a page gets one of its own.
        let side = if needed <= PAGE {
            PAGE
        } else {
            needed.next_power_of_two().min(self.max_side)
        };
        let free = self.pages.iter().position(|p| p.is_empty() && p.side >= side);
        let page = match free {
            Some(page) => page,
            None => {
                let area = |side: u32| u64::from(side) * u64::from(side);
                let used: u64 = self.pages.iter().map(|p| area(p.side)).sum();
                if used + area(side) > MAX_PIXELS {
                    self.full = true;
                    if !std::mem::replace(&mut self.warned, true) {
                        ponko_base::say!(
                            Warn,
                            "the text on screen needs more than the glyph atlas's {} MiB, so some letters \
                             are not drawn; draw less text at once, or in fewer sizes",
                            (MAX_PIXELS * 4) >> 20
                        );
                    }
                    return None;
                }
                self.pages.push(Shelves::new(side));
                self.pages.len() - 1
            }
        };
        self.grew = true;
        if needed <= PAGE {
            self.open = page;
        }
        Some((page, self.pages[page].place(size)?))
    }

    /// Call once per frame: true when the atlas starts over, for every glyph
    /// to be drawn into it again as it is used.
    pub fn begin_frame(&mut self) -> bool {
        self.age = self.age.saturating_add(1);
        if self.age == SETTLED {
            while self.pages.len() > 1 && self.pages.last().is_some_and(Shelves::is_empty) {
                self.pages.pop();
            }
        }
        let grew = std::mem::take(&mut self.grew);
        if self.age <= SETTLED || !(grew || self.full) {
            return false;
        }
        for page in &mut self.pages {
            *page = Shelves::new(page.side);
        }
        (self.open, self.age, self.full) = (0, 0, false);
        true
    }

    /// As if it had started over long ago.
    #[cfg(any(test, feature = "test-support"))]
    pub fn settle(&mut self) {
        self.age = SETTLED;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Places `n` glyphs of 64 x 64; how many found no room.
    fn fill(pages: &mut Pages, n: usize) -> usize {
        (0..n).filter(|_| pages.place([64, 64]).is_none()).count()
    }

    #[test]
    fn pages_come_as_a_frame_needs_them_and_go_when_unused() {
        let mut pages = Pages::default();
        assert_eq!(fill(&mut pages, 225), 0, "15 rows of 15");
        assert_eq!(pages.len(), 1, "a page's worth takes one page");
        assert_eq!(fill(&mut pages, 400), 0);
        assert_eq!(pages.len(), 3);
        assert!(!pages.begin_frame(), "a young atlas keeps the pages a screen filled");
        // Filled up over a long time: it starts over, and the pages the
        // screen doesn't need again go.
        pages.settle();
        assert_eq!(fill(&mut pages, 100), 0);
        assert!(pages.begin_frame());
        assert_eq!(fill(&mut pages, 100), 0);
        assert!((1..=SETTLED).all(|_| !pages.begin_frame()));
        assert_eq!(pages.len(), 1);
    }

    #[test]
    fn a_full_atlas_places_nothing_until_it_starts_over() {
        let mut pages = Pages::default();
        assert_eq!(fill(&mut pages, 16 * 225 + 3), 3, "16 pages, and no more");
        assert!(pages.is_full() && !pages.begin_frame());
        pages.settle();
        assert!(pages.begin_frame() && !pages.is_full());
        assert_eq!(fill(&mut pages, 1), 0);
    }

    #[test]
    fn a_glyph_bigger_than_a_page_gets_its_own() {
        let mut pages = Pages::default();
        assert!(!pages.can_hold([1500, 40]), "past the largest texture");
        pages.max_side = 4096;
        assert!(pages.can_hold([1500, 40]));
        let (page, _) = pages.place([1500, 40]).unwrap();
        assert_eq!((page, pages.side(page)), (1, 2048));
        assert_eq!(pages.place([64, 64]).unwrap().0, 0, "the others stay on theirs");
    }
}
