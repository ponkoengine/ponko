//! Sound files for tests, of this crate and of the engine.

use crate::loop_points::OggPackets;
use std::sync::Arc;

/// A mono 16-bit PCM WAV of `samples` at `rate` Hz.
pub fn wav(rate: u32, samples: &[i16]) -> Arc<[u8]> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::from(&b"RIFF"[..]);
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.into()
}

/// The known hostile header: 60 000 channels of 16 bits overflow the
/// block size the RIFF reader works out (a panic in builds with
/// overflow checks).
pub fn hostile_wav() -> Vec<u8> {
    let mut out = Vec::from(&b"RIFF"[..]);
    out.extend_from_slice(&u32::MAX.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&60_000u16.to_le_bytes());
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&8000u32.wrapping_mul(120_000).to_le_bytes());
    out.extend_from_slice(&60_000u16.wrapping_mul(2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&240u32.to_le_bytes());
    out.extend_from_slice(&[0; 240]);
    out
}

/// Writes the checksum of the Ogg page starting at `at` into it.
pub fn seal(file: &mut [u8], at: usize) {
    let segments = usize::from(file[at + 26]);
    let lacing = &file[at + 27..at + 27 + segments];
    let size = 27 + segments + lacing.iter().map(|&n| usize::from(n)).sum::<usize>();
    file[at + 22..at + 26].fill(0);
    let mut crc = 0u32;
    for &byte in &file[at..(at + size).min(file.len())] {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
        }
    }
    file[at + 22..at + 26].copy_from_slice(&crc.to_le_bytes());
}

/// `wav` with a `smpl` chunk of loops (kind, first sample, last sample).
pub fn with_smpl(wav: &[u8], loops: &[(u32, u32, u32)]) -> Vec<u8> {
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

/// Vorbis comments: `tags` as `NAME=value`.
pub fn comments(tags: &[&str]) -> Vec<u8> {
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
pub fn ogg(tags: &[&str]) -> Vec<u8> {
    let file: &[u8] = include_bytes!("../../../assets/ember_hop/music/cave.ogg");
    let page_end = |at: usize| {
        let pieces = usize::from(file[at + 26]);
        let sizes = &file[at + 27..at + 27 + pieces];
        at + 27 + pieces + sizes.iter().map(|&s| usize::from(s)).sum::<usize>()
    };
    // The first page is the identification header; the next two packets,
    // the comments and the codebooks, take one or more pages.
    let first = page_end(0);
    let mut source = std::io::Cursor::new(file);
    let mut packets = OggPackets::new(&mut source);
    let mut packets: Vec<Vec<u8>> = (0..3)
        .map(|_| packets.next_packet().expect("the file has three headers"))
        .collect();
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
    seal(&mut out, page);
    out.extend_from_slice(&file[rest..]);
    out
}
