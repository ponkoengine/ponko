//! Decodes done a slice at a time, for asset groups where there are no
//! worker threads (a browser build without threads, or a page that doesn't
//! allow them): the group step decodes a few rows of a PNG, or a few
//! packets of a sound, then checks its frame budget, so one large file is
//! spread over several frames instead of taking one whole frame.
//!
//! Each produces exactly what the one-piece decode does (`decode_image`,
//! `decode_sound`), so a texture or sound looks and sounds the same however
//! it was decoded.

use std::io::Cursor;
use std::sync::Arc;

use crate::assets::Image;

/// Output bytes one slice decodes, about: small enough that a slice costs a
/// fraction of a millisecond, large enough that the budget checks between
/// slices cost nothing.
pub(crate) const SLICE_BYTES: usize = 64 * 1024;

/// Whether [`Job`](crate::streaming::Job)s run where they are spawned, on
/// the game thread: a browser build without threads, or one whose page
/// didn't start them. Decodes are then done a slice at a time.
pub(crate) fn jobs_run_here() -> bool {
    #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
    {
        crate::web_threads::frame_threads() == 0
    }
    #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
    {
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        false
    }
}

/// The time one frame's step may spend, checked between pieces of work
/// (a read, a slice of a decode, an upload): the first piece always runs,
/// so every step gets somewhere.
pub(crate) struct WorkClock {
    start: crate::perf::Instant,
    /// Seconds.
    budget: f64,
    pieces: u32,
    /// Tests: each piece counts as this many seconds instead of the time it
    /// took, so how many pieces a step runs follows from the budget alone.
    cost: Option<f64>,
}

impl WorkClock {
    /// A step of `budget` seconds; `cost`: see [`WorkClock::cost`].
    pub fn new(budget: f64, cost: Option<f64>) -> Self {
        Self {
            start: crate::perf::Instant::now(),
            budget,
            pieces: 0,
            cost,
        }
    }

    /// Whether another piece of work may start.
    pub fn may_work(&self) -> bool {
        self.pieces == 0 || self.elapsed() < self.budget
    }

    /// One piece of work starts.
    pub fn piece(&mut self) {
        self.pieces += 1;
    }

    /// Pieces of work so far.
    pub fn pieces(&self) -> u32 {
        self.pieces
    }

    /// Seconds spent so far (counted, in tests that set a cost).
    pub fn elapsed(&self) -> f64 {
        match self.cost {
            Some(cost) => f64::from(self.pieces) * cost,
            None => self.start.elapsed().as_secs_f64(),
        }
    }
}

/// A file's bytes, shared with the caller (which decodes them in one piece
/// if they can't be split).
struct Bytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// A PNG decoded a few rows at a time, into RGBA8 as `decode_image` makes it.
pub(crate) struct PngSlices {
    reader: png::Reader<Cursor<Bytes>>,
    width: u32,
    height: u32,
    /// Rows decoded so far.
    row: u32,
    rows_per_slice: u32,
    /// Channels per pixel of the decoder's rows: 1 to 4.
    channels: usize,
    /// Whether samples are 16-bit (big-endian in the rows).
    wide: bool,
    rgba: Vec<u8>,
}

impl PngSlices {
    /// Starts decoding `bytes`; `None` if they aren't a PNG this can split
    /// (not a PNG, an interlaced one, whose rows come in seven passes, or
    /// one whose header is broken): decode those in one piece, which also
    /// gives the usual message for a broken file.
    pub fn new(bytes: &Arc<Vec<u8>>) -> Option<Self> {
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        // As the `image` crate sets it up: no allocation limit, palettes
        // and small samples expanded, 16-bit samples kept.
        let source = Cursor::new(Bytes(Arc::clone(bytes)));
        let mut decoder = png::Decoder::new_with_limits(source, png::Limits { bytes: usize::MAX });
        decoder.set_transformations(png::Transformations::EXPAND);
        let reader = decoder.read_info().ok()?;
        let info = reader.info();
        if info.interlaced {
            return None;
        }
        let (width, height) = (info.width, info.height);
        // Too large: decoded in one piece, which refuses it with the message.
        crate::assets::check_image_size(width.into(), height.into(), "", "").ok()?;
        let (color, depth) = reader.output_color_type();
        let channels = match color {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            // EXPAND turns palettes into RGB(A); anything else, in one piece.
            png::ColorType::Indexed => return None,
        };
        let wide = match depth {
            png::BitDepth::Eight => false,
            png::BitDepth::Sixteen => true,
            _ => return None,
        };
        let row_bytes = (width as usize * 4).max(1);
        let rows_per_slice = u32::try_from((SLICE_BYTES / row_bytes).max(1)).unwrap_or(u32::MAX);
        Some(Self {
            reader,
            width,
            height,
            row: 0,
            rows_per_slice,
            channels,
            wide,
            rgba: Vec::with_capacity(width as usize * height as usize * 4),
        })
    }

    /// Decodes the next slice of rows; `Ok(true)` once every row is in.
    pub fn step(&mut self) -> Result<bool, String> {
        let end = self.row.saturating_add(self.rows_per_slice).min(self.height);
        while self.row < end {
            let row = self
                .reader
                .next_row()
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("the image data ended after {} of {} rows", self.row, self.height))?;
            push_rgba(&mut self.rgba, row.data(), self.width, self.channels, self.wide);
            self.row += 1;
        }
        Ok(self.row == self.height)
    }

    /// The decoded image, once [`step`](Self::step) said it is done.
    pub fn finish(self) -> Image {
        Image {
            width: self.width,
            height: self.height,
            rgba: self.rgba,
        }
    }
}

/// Appends one decoded row as RGBA8, converting as `image`'s `into_rgba8`
/// does: grey to all three colours, opaque without alpha, 16-bit samples
/// rounded to 8 bits.
fn push_rgba(out: &mut Vec<u8>, row: &[u8], width: u32, channels: usize, wide: bool) {
    let width = width as usize;
    // The usual layouts, without a per-sample branch.
    match (channels, wide) {
        (4, false) => return out.extend_from_slice(&row[..width * 4]),
        (3, false) => {
            for p in row[..width * 3].as_chunks::<3>().0 {
                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
            return;
        }
        _ => {}
    }
    let sample = |i: usize| -> u8 {
        if wide {
            let wide = u16::from_be_bytes([row[2 * i], row[2 * i + 1]]);
            ((u32::from(wide) + 128) / 257) as u8
        } else {
            row[i]
        }
    };
    for px in 0..width {
        let at = px * channels;
        let pixel = match channels {
            1 => {
                let g = sample(at);
                [g, g, g, 255]
            }
            2 => {
                let g = sample(at);
                [g, g, g, sample(at + 1)]
            }
            3 => [sample(at), sample(at + 1), sample(at + 2), 255],
            _ => [sample(at), sample(at + 1), sample(at + 2), sample(at + 3)],
        };
        out.extend_from_slice(&pixel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG written by the `png` encoder: `width` x `height` of `color`
    /// at `depth`, its samples a pattern, with an optional palette and
    /// transparency chunk.
    fn png_file(
        (width, height): (u32, u32),
        color: png::ColorType,
        depth: png::BitDepth,
        palette: Option<(&[u8], &[u8])>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(color);
            encoder.set_depth(depth);
            if let Some((palette, trns)) = palette {
                encoder.set_palette(palette.to_vec());
                encoder.set_trns(trns.to_vec());
            }
            let mut writer = encoder.write_header().unwrap();
            let bits = color.samples() * depth as usize;
            let row = (width as usize * bits).div_ceil(8);
            let mut data = vec![0u8; row * height as usize];
            let mut s = 0x9E37_79B9u32;
            for b in &mut data {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                *b = if palette.is_some() {
                    // Four 2-bit indices into a three-colour palette.
                    (0..4).fold(0, |byte, k| (byte << 2) | ((s >> (8 * k)) % 3) as u8)
                } else {
                    s as u8
                };
            }
            writer.write_image_data(&data).unwrap();
        }
        out
    }

    fn sliced(bytes: Vec<u8>) -> Image {
        let mut png = PngSlices::new(&Arc::new(bytes)).expect("a PNG it can split");
        let mut slices = 1;
        while !png.step().unwrap() {
            slices += 1;
        }
        assert!(slices >= 1);
        png.finish()
    }

    #[test]
    fn sliced_pngs_decode_to_exactly_what_the_one_piece_decode_makes() {
        use png::{BitDepth::*, ColorType::*};
        let size = (37, 300);
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("rgba8", png_file(size, Rgba, Eight, None)),
            ("rgb8", png_file(size, Rgb, Eight, None)),
            ("grey8", png_file(size, Grayscale, Eight, None)),
            ("grey-alpha8", png_file(size, GrayscaleAlpha, Eight, None)),
            ("grey2", png_file(size, Grayscale, Two, None)),
            ("rgba16", png_file(size, Rgba, Sixteen, None)),
            ("rgb16", png_file(size, Rgb, Sixteen, None)),
            ("grey16", png_file(size, Grayscale, Sixteen, None)),
            (
                "palette2-trns",
                png_file(
                    size,
                    Indexed,
                    Two,
                    Some((&[255, 0, 0, 0, 255, 0, 0, 0, 255], &[0, 128])),
                ),
            ),
        ];
        for (name, bytes) in cases {
            let whole = crate::assets::decode_image(&bytes, name, name).unwrap();
            let parts = sliced(bytes);
            assert_eq!((parts.width, parts.height), (whole.width, whole.height), "{name}");
            assert!(parts.rgba == whole.rgba, "{name}: the slices made other pixels");
        }
    }

    #[test]
    fn a_tall_png_takes_one_slice_per_few_rows() {
        let bytes = png_file((1024, 64), png::ColorType::Rgba, png::BitDepth::Eight, None);
        let mut png = PngSlices::new(&Arc::new(bytes)).unwrap();
        let mut slices = 1;
        while !png.step().unwrap() {
            slices += 1;
        }
        // 64 KiB of RGBA a slice: 16 rows of 1024 pixels.
        assert_eq!(slices, 4);
    }

    #[test]
    fn files_that_are_not_plain_pngs_are_left_to_the_one_piece_decode() {
        assert!(PngSlices::new(&Arc::new(b"GIF89a....".to_vec())).is_none());
        let mut broken = png_file((4, 4), png::ColorType::Rgba, png::BitDepth::Eight, None);
        broken.truncate(20); // the header is cut short
        assert!(PngSlices::new(&Arc::new(broken)).is_none());
    }

    #[test]
    fn a_png_cut_short_fails_in_a_slice_with_a_message() {
        let mut bytes = png_file((512, 512), png::ColorType::Rgba, png::BitDepth::Eight, None);
        bytes.truncate(bytes.len() / 2);
        let mut png = PngSlices::new(&Arc::new(bytes)).expect("its header is whole");
        let error = loop {
            match png.step() {
                Ok(false) => {}
                Ok(true) => panic!("half a file decoded"),
                Err(e) => break e,
            }
        };
        assert!(!error.is_empty());
    }
}
