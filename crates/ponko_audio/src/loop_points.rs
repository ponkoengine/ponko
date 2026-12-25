//! The loop points a sound file carries: where a composer's sound program
//! put the loop, so that music with an intro repeats the right part without
//! a number typed into the game.
//!
//! - WAV: the first forward loop of the `smpl` chunk.
//! - OGG Vorbis and FLAC: the tags `LOOPSTART` and `LOOPLENGTH` or
//!   `LOOPEND`, in any case, as whole samples.
//!
//! Read from the file's bytes and not from the decoder, so every way to play
//! a sound (whole, streamed, in the browser) finds the same points. Nothing
//! here decodes a sample, and a damaged file has no points.

use std::io::{Read, Seek, SeekFrom};

/// The most bytes of tags read: a cover picture fits, a hostile length
/// doesn't.
const MAX_TAGS: u64 = 16 * 1024 * 1024;
/// The most chunks of a WAV or blocks of a FLAC file looked through.
const MAX_PARTS: usize = 4096;

/// A loop in whole samples: from `start` up to (not including) `end`, or to
/// the sound's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopPoints {
    pub start: u64,
    pub end: Option<u64>,
}

impl LoopPoints {
    /// The points in the file's `bytes`, if it has any.
    pub(crate) fn of(bytes: &[u8]) -> Option<Self> {
        Self::read(&mut std::io::Cursor::new(bytes))
    }

    /// The points in `file`, read from its start; only its headers are read.
    pub(crate) fn read(file: &mut (impl Read + Seek)) -> Option<Self> {
        match &array::<4>(file)? {
            b"RIFF" => in_wav(file),
            b"OggS" => {
                file.rewind().ok()?;
                in_ogg(file)
            }
            b"fLaC" => in_flac(file),
            _ => None,
        }
    }

    /// In seconds, at the file's own `rate` in samples a second.
    pub(crate) fn seconds(self, rate: f64) -> (f64, Option<f64>) {
        if rate <= 0.0 {
            return (0.0, None);
        }
        (self.start as f64 / rate, self.end.map(|end| end as f64 / rate))
    }
}

fn array<const N: usize>(from: &mut impl Read) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    from.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn skip(file: &mut impl Seek, bytes: u64) -> Option<()> {
    file.seek(SeekFrom::Current(i64::try_from(bytes).ok()?)).ok()?;
    Some(())
}

/// After `RIFF`: the first forward loop of the `smpl` chunk.
fn in_wav(file: &mut (impl Read + Seek)) -> Option<LoopPoints> {
    let [.., b'W', b'A', b'V', b'E'] = array::<8>(file)? else {
        return None;
    };
    for _ in 0..MAX_PARTS {
        let id = array::<4>(file)?;
        let size = u64::from(u32::from_le_bytes(array(file)?));
        if &id != b"smpl" {
            // Chunks start at even places.
            skip(file, size + size % 2)?;
            continue;
        }
        let head = array::<36>(file)?;
        let field =
            |bytes: &[u8], at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let loops = u64::from(field(&head, 28)).min(size.saturating_sub(36) / 24);
        for _ in 0..loops.min(MAX_PARTS as u64) {
            let one = array::<24>(file)?;
            if field(&one, 4) == 0 {
                let (start, last) = (u64::from(field(&one, 8)), u64::from(field(&one, 12)));
                return Some(LoopPoints {
                    start,
                    // The last sample is played too; a loop of one is none.
                    end: Some(if last > start { last + 1 } else { last }),
                });
            }
        }
        return None;
    }
    None
}

/// After `fLaC`: the tags of the `VORBIS_COMMENT` block.
fn in_flac(file: &mut (impl Read + Seek)) -> Option<LoopPoints> {
    for _ in 0..MAX_PARTS {
        let [kind, a, b, c] = array::<4>(file)?;
        let size = u64::from(u32::from_be_bytes([0, a, b, c]));
        if kind & 0x7f == 4 {
            return in_tags(&mut file.take(size));
        }
        if kind & 0x80 != 0 {
            return None; // the last block
        }
        skip(file, size)?;
    }
    None
}

/// An OGG file: the tags in the second packet of a Vorbis stream, or of a
/// FLAC one.
fn in_ogg(file: &mut (impl Read + Seek)) -> Option<LoopPoints> {
    let mut packets = OggPackets::new(file);
    let first = packets.next_packet()?;
    let tags = packets.next_packet()?;
    let tags = if first.starts_with(b"\x01vorbis") {
        tags.strip_prefix(b"\x03vorbis")?
    } else if first.starts_with(b"\x7fFLAC") {
        tags.get(4..)?
    } else {
        return None;
    };
    in_tags(&mut &*tags)
}

/// The packets of the first stream of an OGG file.
pub(crate) struct OggPackets<'a, R> {
    file: &'a mut R,
    stream: Option<[u8; 4]>,
    /// The page read now: its packets' pieces, the next one first.
    pieces: std::vec::IntoIter<u8>,
}

impl<'a, R: Read + Seek> OggPackets<'a, R> {
    pub(crate) fn new(file: &'a mut R) -> Self {
        Self {
            file,
            stream: None,
            pieces: Vec::new().into_iter(),
        }
    }

    /// Goes to the next page of the stream.
    fn next_page(&mut self) -> Option<()> {
        for _ in 0..MAX_PARTS {
            let head = array::<27>(self.file)?;
            if !head.starts_with(b"OggS") {
                return None;
            }
            let mut sizes = vec![0; usize::from(head[26])];
            self.file.read_exact(&mut sizes).ok()?;
            let stream = [head[14], head[15], head[16], head[17]];
            if *self.stream.get_or_insert(stream) == stream {
                self.pieces = sizes.into_iter();
                return Some(());
            }
            skip(self.file, sizes.iter().map(|&s| u64::from(s)).sum())?;
        }
        None
    }

    pub(crate) fn next_packet(&mut self) -> Option<Vec<u8>> {
        let mut packet = Vec::new();
        loop {
            let Some(size) = self.pieces.next() else {
                self.next_page()?;
                continue;
            };
            if packet.len() as u64 > MAX_TAGS {
                return None;
            }
            let from = packet.len();
            packet.resize(from + usize::from(size), 0);
            self.file.read_exact(&mut packet[from..]).ok()?;
            // A piece under 255 bytes is a packet's last.
            if size < 255 {
                return Some(packet);
            }
        }
    }
}

/// The points in Vorbis comments: a length and text each, after the name of
/// the program that wrote them.
fn in_tags(tags: &mut impl Read) -> Option<LoopPoints> {
    let mut tags = tags.take(MAX_TAGS);
    comment(&mut tags)?;
    let count = u32::from_le_bytes(array(&mut tags)?);
    let (mut start, mut length, mut end) = (None, None, None);
    for _ in 0..count {
        let Some(tag) = comment(&mut tags) else { break };
        let Some((name, value)) = std::str::from_utf8(&tag).ok().and_then(|t| t.split_once('=')) else {
            continue;
        };
        let into = match name.trim().to_ascii_uppercase().as_str() {
            "LOOPSTART" => &mut start,
            "LOOPLENGTH" => &mut length,
            "LOOPEND" => &mut end,
            _ => continue,
        };
        *into = value.trim().parse::<u64>().ok();
    }
    let start = start?;
    Some(LoopPoints {
        start,
        end: length.map(|length| start.saturating_add(length)).or(end),
    })
}

fn comment(tags: &mut impl Read) -> Option<Vec<u8>> {
    let size = u64::from(u32::from_le_bytes(array(tags)?));
    let mut text = Vec::new();
    tags.take(size).read_to_end(&mut text).ok()?;
    (text.len() as u64 == size).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_files::{comments, ogg, wav, with_smpl};

    fn flac(tags: &[&str]) -> Vec<u8> {
        let mut out = b"fLaC\0\0\0\x22".to_vec();
        out.extend_from_slice(&[0; 34]);
        let comments = comments(tags);
        out.push(0x84);
        out.extend_from_slice(&(comments.len() as u32).to_be_bytes()[1..]);
        out.extend_from_slice(&comments);
        out
    }

    const fn points(start: u64, end: Option<u64>) -> Option<LoopPoints> {
        Some(LoopPoints { start, end })
    }

    #[test]
    fn a_wavs_first_forward_loop_counts_and_its_last_sample_is_part_of_it() {
        let file = wav(8000, &[0; 800]);
        assert_eq!(LoopPoints::of(&file), None);
        let of = |loops| LoopPoints::of(&with_smpl(&file, loops));
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[(1, 5, 9), (2, 5, 9)]), None, "back and forth, and backwards");
        assert_eq!(of(&[(1, 5, 9), (0, 100, 799), (0, 1, 2)]), points(100, Some(800)));
        assert_eq!(of(&[(0, 0, 0)]), points(0, Some(0)), "one sample is no loop");
    }

    #[test]
    fn tags_in_any_case_are_whole_samples() {
        for file in [ogg as fn(&[&str]) -> Vec<u8>, flac] {
            let of = |tags: &[&str]| LoopPoints::of(&file(tags));
            assert_eq!(of(&["TITLE=Cave"]), None);
            assert_eq!(
                of(&["TITLE=Cave", "LoopStart=480", "looplength=960"]),
                points(480, Some(1440))
            );
            assert_eq!(of(&["LOOPEND=1440", "LOOPSTART=480"]), points(480, Some(1440)));
            assert_eq!(of(&["LOOPSTART=480"]), points(480, None));
            assert_eq!(of(&["LOOPLENGTH=480"]), None);
            assert_eq!(of(&["LOOPSTART=1.5", "LOOPEND=3"]), None, "not in seconds");
        }
    }

    /// Any part of a file, and lengths that lie, give no points or some, and
    /// never a crash.
    #[test]
    fn damaged_files_have_no_loop_points() {
        let looped = with_smpl(&wav(8000, &[0; 8]), &[(0, 1, 5)]);
        for file in [
            looped,
            flac(&["LOOPSTART=1", "LOOPEND=5"]),
            ogg(&["LOOPSTART=1"])[..400].to_vec(),
        ] {
            for end in 0..file.len() {
                let _ = LoopPoints::of(&file[..end]);
            }
            for at in 4..file.len() {
                let mut bad = file.clone();
                bad[at] = 0xff;
                let _ = LoopPoints::of(&bad);
            }
        }
    }
}
