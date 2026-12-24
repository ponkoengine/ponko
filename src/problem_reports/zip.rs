//! The report's file: a few named files in a zip.

use std::io::{Read, Write};
use std::path::Path;

use flate2::Crc;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

use crate::error::{Error, ErrorKind};

/// The files a report has; others are not read.
const NAMES: [&str; 5] = ["report.json", "world.json", "input.json", "screen.png", "game.log"];
/// The biggest report that is opened, and the biggest file in one.
const LARGEST: u64 = 256 << 20;
/// 1980-01-01, the earliest date a zip can hold.
const DATE: u16 = (1 << 5) | 1;
const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;

pub(super) fn write(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, bytes) in files {
        let mut packed = DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        let packed = packed.write_all(bytes).and_then(|()| packed.finish());
        // Writing into memory doesn't fail.
        let packed = packed.unwrap_or_default();
        let mut crc = Crc::new();
        crc.update(bytes);
        let mut about = Vec::new();
        // Version 2.0, UTF-8 names, deflated.
        for field in [20u16, 1 << 11, 8, 0, DATE] {
            about.extend(field.to_le_bytes());
        }
        for field in [crc.sum(), packed.len() as u32, bytes.len() as u32] {
            about.extend(field.to_le_bytes());
        }
        about.extend((name.len() as u16).to_le_bytes());
        about.extend(0u16.to_le_bytes());
        central.extend(CENTRAL.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(&about);
        // No comment, first disk, no attributes.
        central.extend([0; 10]);
        central.extend((out.len() as u32).to_le_bytes());
        central.extend(name.as_bytes());
        out.extend(LOCAL.to_le_bytes());
        out.extend(about);
        out.extend(name.as_bytes());
        out.extend(packed);
    }
    let (start, size, count) = (out.len() as u32, central.len() as u32, files.len() as u16);
    out.extend(central);
    out.extend(END.to_le_bytes());
    out.extend([0; 4]);
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

/// The files of the report `path`: only those a report has, and nothing is
/// written to the disk.
pub(super) fn read(path: &Path) -> Result<Vec<(&'static str, Vec<u8>)>, Error> {
    let size = std::fs::metadata(path)?.len();
    if size > LARGEST {
        return Err(Error::new(ErrorKind::Invalid, "the file is too big for a report"));
    }
    files(&std::fs::read(path)?).ok_or_else(|| Error::new(ErrorKind::Invalid, "the file is damaged or no report"))
}

fn files(zip: &[u8]) -> Option<Vec<(&'static str, Vec<u8>)>> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(zip.get(at..at.checked_add(2)?)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(zip.get(at..at.checked_add(4)?)?.try_into().ok()?));
    let last = zip.len().checked_sub(22)?;
    let end = (last.saturating_sub(65_535)..=last)
        .rev()
        .find(|&at| u32_at(at) == Some(END))?;
    let mut at = u32_at(end + 16)? as usize;
    let mut found: Vec<(&'static str, Vec<u8>)> = Vec::new();
    for _ in 0..u16_at(end + 10)? {
        if u32_at(at)? != CENTRAL {
            return None;
        }
        let (method, crc) = (u16_at(at + 10)?, u32_at(at + 16)?);
        let (packed, size) = (u32_at(at + 20)? as usize, u32_at(at + 24)?);
        let (name, extra, comment) = (u16_at(at + 28)? as usize, u16_at(at + 30)?, u16_at(at + 32)?);
        let local = u32_at(at + 42)? as usize;
        let called = zip.get(at + 46..(at + 46).checked_add(name)?)?;
        at += 46 + name + usize::from(extra) + usize::from(comment);
        let Some(name) = NAMES.into_iter().find(|n| n.as_bytes() == called) else {
            continue;
        };
        if u32_at(local)? != LOCAL || found.iter().any(|f| f.0 == name) {
            return None;
        }
        let data = local + 30 + usize::from(u16_at(local + 26)?) + usize::from(u16_at(local + 28)?);
        let packed = zip.get(data..data.checked_add(packed)?)?;
        let mut bytes = Vec::new();
        // Never more than it says, whatever it unpacks to.
        let most = u64::from(size).min(LARGEST);
        match method {
            0 => bytes.extend(packed),
            8 => {
                DeflateDecoder::new(packed)
                    .take(most + 1)
                    .read_to_end(&mut bytes)
                    .ok()?;
            }
            _ => return None,
        }
        let mut sum = Crc::new();
        sum.update(&bytes);
        if bytes.len() as u64 != u64::from(size) || sum.sum() != crc {
            return None;
        }
        found.push((name, bytes));
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_reads_back_and_a_damaged_one_is_refused() {
        let written = vec![
            ("report.json", b"{}".to_vec()),
            ("game.log", "tide\n".repeat(500).into()),
            ("../../evil.sh", b"rm".to_vec()),
        ];
        let zip = write(&written);
        assert_eq!(files(&zip), Some(written[..2].to_vec()));
        for cut in 0..zip.len() {
            assert_eq!(files(&zip[..cut]), None, "cut at {cut}");
        }
        for at in 0..zip.len() {
            let mut damaged = zip.clone();
            damaged[at] ^= 0xff;
            // Whatever it reads, it ends and doesn't panic.
            let _ = files(&damaged);
        }
    }
}
