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
pub(crate) struct LoopPoints {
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
struct OggPackets<'a, R> {
    file: &'a mut R,
    stream: Option<[u8; 4]>,
    /// The page read now: its packets' pieces, the next one first.
    pieces: std::vec::IntoIter<u8>,
}

impl<'a, R: Read + Seek> OggPackets<'a, R> {
    fn new(file: &'a mut R) -> Self {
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

    fn next_packet(&mut self) -> Option<Vec<u8>> {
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
pub(crate) mod tests {
    use super::*;
    use crate::prelude::*;

    /// `wav` with a `smpl` chunk of loops (kind, first sample, last sample).
    pub(crate) fn with_smpl(wav: &[u8], loops: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut out = wav.to_vec();
        out.extend_from_slice(b"smpl");
        out.extend_from_slice(&(36 + 24 * loops.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0; 28]);
        out.extend_from_slice(&(loops.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        for (i, &(kind, first, last)) in loops.iter().enumerate() {
            for field in [i as u32, kind, first, last, 0, 0] {
                out.extend_from_slice(&field.to_le_bytes());
            }
        }
        let size = out.len() as u32 - 8;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        out
    }

    fn comments(tags: &[&str]) -> Vec<u8> {
        let mut out = 5u32.to_le_bytes().to_vec();
        out.extend_from_slice(b"tests");
        out.extend_from_slice(&(tags.len() as u32).to_le_bytes());
        for tag in tags {
            out.extend_from_slice(&(tag.len() as u32).to_le_bytes());
            out.extend_from_slice(tag.as_bytes());
        }
        out
    }

    /// An OGG Vorbis file of the examples with `tags` as its comments.
    fn ogg(tags: &[&str]) -> Vec<u8> {
        let file: &[u8] = include_bytes!("../../assets/ember_hop/music/cave.ogg");
        let page_end = |at: usize| {
            let pieces = usize::from(file[at + 26]);
            let sizes = &file[at + 27..at + 27 + pieces];
            at + 27 + pieces + sizes.iter().map(|&s| usize::from(s)).sum::<usize>()
        };
        // The first page is the identification header; the next two packets,
        // the comments and the codebooks, take one or more pages.
        let first = page_end(0);
        let mut packets = OggPackets::new(&mut std::io::Cursor::new(file)).take_three();
        packets[1] = [b"\x03vorbis", &comments(tags)[..], &[1]].concat();
        let mut rest = first;
        let mut taken = 0;
        while taken < 2 {
            let pieces = usize::from(file[rest + 26]);
            taken += file[rest + 27..rest + 27 + pieces].iter().filter(|&&s| s < 255).count();
            rest = page_end(rest);
        }
        assert_eq!(taken, 2, "sound starts on a page of its own");
        let mut out = file[..first].to_vec();
        let mut sizes = Vec::new();
        for packet in &packets[1..] {
            sizes.extend(std::iter::repeat_n(255u8, packet.len() / 255));
            sizes.push((packet.len() % 255) as u8);
        }
        let page = out.len();
        out.extend_from_slice(b"OggS\0\0");
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&file[14..18]);
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.push(u8::try_from(sizes.len()).expect("one page"));
        out.extend_from_slice(&sizes);
        packets[1..].iter().for_each(|packet| out.extend_from_slice(packet));
        crate::audio::sound_file::tests::seal(&mut out, page);
        out.extend_from_slice(&file[rest..]);
        out
    }

    impl<R: Read + Seek> OggPackets<'_, R> {
        fn take_three(mut self) -> Vec<Vec<u8>> {
            (0..3).map(|_| self.next_packet().unwrap()).collect()
        }
    }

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
        let wav = crate::audio::stream_decoder::tests::wav(8000, &[0; 800]);
        assert_eq!(LoopPoints::of(&wav), None);
        let of = |loops| LoopPoints::of(&with_smpl(&wav, loops));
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
        let wav = with_smpl(&crate::audio::stream_decoder::tests::wav(8000, &[0; 8]), &[(0, 1, 5)]);
        for file in [
            wav,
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

    /// Saves `bytes` as `name` in a folder of the test's own, and returns the
    /// name to load it by.
    fn saved(name: &str, bytes: &[u8]) -> String {
        let dir = std::env::temp_dir().join(format!("ponko-loop-points-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        std::fs::write(&file, bytes).unwrap();
        file.to_str().unwrap().to_string()
    }

    #[test]
    fn a_files_loop_points_are_the_sounds_unless_the_game_sets_its_own() {
        let wav = with_smpl(
            &crate::audio::stream_decoder::tests::wav(8000, &[0; 8000]),
            &[(0, 2000, 5999)],
        );
        let wav = saved("theme.wav", &wav);
        // At the example's 44.1 or 48 kHz.
        let ogg_file = saved("theme.ogg", &ogg(&["LOOPSTART=24000", "LOOPLENGTH=48000"]));
        let rate = u32::from_le_bytes(ogg(&[])[40..44].try_into().unwrap()) as f32;
        Game::new("loop points", 1, 1).run_headless_with(0, |ctx| {
            let audio = &mut ctx.audio;
            for sound in [audio.load_sound(&wav), audio.load_stream(&wav)] {
                assert_eq!(audio.sound_loop(sound), (0.25, Some(0.75)));
                audio.set_loop(sound, 0.5, None);
                assert_eq!(audio.sound_loop(sound), (0.5, None));
            }
            for sound in [audio.load_sound(&ogg_file), audio.load_stream(&ogg_file)] {
                assert_eq!(audio.sound_loop(sound), (24000.0 / rate, Some(72000.0 / rate)));
            }
            let made = audio.create(8000, &[0.0; 80]);
            assert_eq!(audio.sound_loop(made), (0.0, None));
        });
        let _ = std::fs::remove_dir_all(std::path::Path::new(&wav).parent().unwrap());
    }
}
