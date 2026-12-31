//! What Explorer, the taskbar and the file's Properties show of a Windows
//! program: its icon, name and version, written into the built `.exe` as
//! resources. No resource compiler or linker script is needed, so it works
//! from any machine and for every Windows target.

use std::collections::BTreeMap;

/// The resource types used here (`RT_ICON`, `RT_GROUP_ICON`, `RT_VERSION`).
const ICON: Key = Key::Id(3);
const ICON_GROUP: Key = Key::Id(14);
const VERSION: Key = Key::Id(16);

/// The icon's id: the engine gives this one to the game's window, and
/// Explorer shows the first.
const ICON_ID: Key = Key::Id(1);
/// US English, the language programs without translations use.
const LANGUAGE: u32 = 0x0409;
/// The icon's sizes in the program, up to the source's own.
const ICON_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// What the resources say about the program.
pub struct About<'a> {
    /// The game's name, as players see it.
    pub name: &'a str,
    /// The Cargo version.
    pub version: &'a str,
    /// The program's file name.
    pub file: &'a str,
    /// The icon, a square PNG.
    pub icon: Option<&'a [u8]>,
}

/// Whether Windows opens a console window for the program (no
/// `windows_subsystem = "windows"` in its `main.rs`).
pub fn opens_a_console(exe: &[u8]) -> Result<bool, String> {
    Ok(exe.u16(Headers::read(exe)?.optional + 68)? == 3)
}

/// The files of Microsoft's C and C++ runtime that the program loads
/// (`VCRUNTIME140.dll`): Windows doesn't come with them, and without them the
/// program doesn't start.
pub fn needs_runtime(exe: &[u8]) -> Result<Vec<String>, String> {
    let mut files = Headers::read(exe)?.imports(exe)?;
    files.retain(|file| {
        let file = file.to_ascii_lowercase();
        ["vcruntime", "msvcp", "concrt", "vcomp"]
            .iter()
            .any(|start| file.starts_with(start))
    });
    Ok(files)
}

/// The program with an icon, a name and a version in it. Resources it
/// already has (the game's own build script made them) are kept: an icon or
/// a version among them is not replaced.
pub fn with_resources(exe: &[u8], about: &About) -> Result<Vec<u8>, String> {
    let headers = Headers::read(exe)?;
    let mut tree = headers.resources(exe)?;
    if let Some(png) = about.icon
        && !tree.contains_key(&ICON_GROUP)
    {
        add_icon(&mut tree, png)?;
    }
    if !tree.contains_key(&VERSION) {
        let info = version_info(about);
        tree.entry(VERSION)
            .or_default()
            .insert(Key::Id(1), [(LANGUAGE, info)].into());
    }
    headers.with_section(exe, &tree)
}

// ---- the resource tree -----------------------------------------------------

/// The name of a resource or type. Windows wants names before numbers, each
/// in order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Name(Vec<u16>),
    Id(u32),
}

/// Type, then name, then language.
type Tree = BTreeMap<Key, BTreeMap<Key, BTreeMap<u32, Vec<u8>>>>;

/// The highest bit: a name instead of a number, a folder instead of data.
const HIGH: u32 = 0x8000_0000;

/// One folder of the tree in a program: its entries' keys and offsets.
fn read_folder(section: &[u8], at: usize) -> Result<Vec<(Key, u32)>, String> {
    let count = usize::from(section.u16(at + 12)?) + usize::from(section.u16(at + 14)?);
    (0..count)
        .map(|i| {
            let name = section.u32(at + 16 + i * 8)?;
            let key = if name & HIGH == 0 {
                Key::Id(name)
            } else {
                let at = (name & !HIGH) as usize;
                let len = usize::from(section.u16(at)?);
                Key::Name(
                    (0..len)
                        .map(|c| section.u16(at + 2 + c * 2))
                        .collect::<Result<_, _>>()?,
                )
            };
            Ok((key, section.u32(at + 20 + i * 8)?))
        })
        .collect()
}

/// The bytes of a resource section that loads at `rva`.
fn write_tree(tree: &Tree, rva: u32) -> Vec<u8> {
    let folder = |entries: usize| 16 + 8 * entries;
    let types: usize = tree.values().map(|names| folder(names.len())).sum();
    let names = || tree.values().flat_map(BTreeMap::values);
    let languages: usize = names().map(|l| folder(l.len())).sum();
    let mut next_type = folder(tree.len());
    let mut next_name = next_type + types;
    let mut next_entry = next_name + languages;
    let strings_at = next_entry + 16 * names().map(BTreeMap::len).sum::<usize>();
    let mut strings = Vec::new();

    let mut key = |key: &Key| match key {
        Key::Id(id) => *id,
        Key::Name(name) => {
            let at = (strings_at + strings.len()) as u32;
            strings.extend((name.len() as u16).to_le_bytes());
            strings.extend(name.iter().flat_map(|c| c.to_le_bytes()));
            at | HIGH
        }
    };
    let head = |out: &mut Vec<u8>, keys: &mut dyn Iterator<Item = &Key>| {
        let (named, ids): (Vec<_>, Vec<_>) = keys.partition(|k| matches!(k, Key::Name(_)));
        out.extend([0; 12]);
        out.extend((named.len() as u16).to_le_bytes());
        out.extend((ids.len() as u16).to_le_bytes());
    };
    let entry = |out: &mut Vec<u8>, name: u32, to: u32| {
        out.extend(name.to_le_bytes());
        out.extend(to.to_le_bytes());
    };
    let (mut root, mut second, mut third) = (Vec::new(), Vec::new(), Vec::new());
    head(&mut root, &mut tree.keys());
    for (kind, names) in tree {
        entry(&mut root, key(kind), next_type as u32 | HIGH);
        next_type += folder(names.len());
        head(&mut second, &mut names.keys());
        for (name, languages) in names {
            entry(&mut second, key(name), next_name as u32 | HIGH);
            next_name += folder(languages.len());
            head(&mut third, &mut languages.keys().map(|_| &ICON_ID));
            for language in languages.keys() {
                entry(&mut third, *language, next_entry as u32);
                next_entry += 16;
            }
        }
    }
    let mut data = Vec::new();
    let mut entries = Vec::new();
    let data_at = (strings_at + strings.len()).next_multiple_of(8);
    for bytes in names().flat_map(BTreeMap::values) {
        entries.extend((rva + (data_at + data.len()) as u32).to_le_bytes());
        entries.extend((bytes.len() as u32).to_le_bytes());
        entries.extend([0; 8]);
        data.extend(bytes);
        data.resize(data.len().next_multiple_of(8), 0);
    }
    let mut out = [root, second, third, entries, strings].concat();
    out.resize(data_at, 0);
    out.extend(data);
    out
}

// ---- the program -----------------------------------------------------------

/// Little-endian numbers at a place in the file.
trait Read {
    fn u16(&self, at: usize) -> Result<u16, String>;
    fn u32(&self, at: usize) -> Result<u32, String>;
}

impl Read for [u8] {
    fn u16(&self, at: usize) -> Result<u16, String> {
        let bytes = self.get(at..).and_then(|b| b.first_chunk());
        bytes.map(|b| u16::from_le_bytes(*b)).ok_or_else(cut_off)
    }
    fn u32(&self, at: usize) -> Result<u32, String> {
        let bytes = self.get(at..).and_then(|b| b.first_chunk());
        bytes.map(|b| u32::from_le_bytes(*b)).ok_or_else(cut_off)
    }
}

fn cut_off() -> String {
    "not a complete Windows program".into()
}

fn put(out: &mut [u8], at: usize, value: u32) {
    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// Where things are in the program's file.
struct Headers {
    /// The COFF header, after `PE\0\0`.
    coff: usize,
    /// The optional header.
    optional: usize,
    /// The list of data directories in it.
    directories: usize,
    /// The section headers, 40 bytes each.
    sections: usize,
    count: usize,
}

impl Headers {
    fn read(exe: &[u8]) -> Result<Headers, String> {
        let pe = exe.u32(0x3c)? as usize;
        if !exe.starts_with(b"MZ") || exe.get(pe..pe + 4) != Some(b"PE\0\0") {
            return Err("not a Windows program".into());
        }
        let coff = pe + 4;
        let optional = coff + 20;
        // 32-bit programs have shorter addresses before the directories.
        let directories = optional
            + match exe.u16(optional)? {
                0x10b => 96,
                0x20b => 112,
                other => return Err(format!("not a Windows program (header {other:#x})")),
            };
        let headers = Headers {
            coff,
            optional,
            directories,
            sections: optional + usize::from(exe.u16(coff + 16)?),
            count: exe.u16(coff + 2)?.into(),
        };
        // The resources' and the signature's directories are used here.
        if exe.u32(directories - 4)? < 5 || headers.sections < directories + 5 * 8 {
            return Err("a Windows program without a resource directory".into());
        }
        exe.get(..headers.sections + headers.count * 40).ok_or_else(cut_off)?;
        Ok(headers)
    }

    /// The resources the program has.
    fn resources(&self, exe: &[u8]) -> Result<Tree, String> {
        let mut tree = Tree::new();
        let rva = exe.u32(self.directories + 2 * 8)?;
        if rva == 0 {
            return Ok(tree);
        }
        let from = self.file_offset(exe, rva)?;
        let section = exe.get(from..).ok_or_else(cut_off)?;
        for (kind, at) in read_folder(section, 0)? {
            let names = tree.entry(kind).or_default();
            for (name, at) in read_folder(section, (at & !HIGH) as usize)? {
                let languages: &mut BTreeMap<_, _> = names.entry(name).or_default();
                for (language, at) in read_folder(section, (at & !HIGH) as usize)? {
                    let Key::Id(language) = language else { continue };
                    let from = self.file_offset(exe, section.u32(at as usize)?)?;
                    let len = section.u32(at as usize + 4)? as usize;
                    let bytes = exe.get(from..from + len).ok_or_else(cut_off)?;
                    languages.insert(language, bytes.to_vec());
                }
            }
        }
        Ok(tree)
    }

    /// The DLLs that the program can't start without.
    fn imports(&self, exe: &[u8]) -> Result<Vec<String>, String> {
        let mut files = Vec::new();
        let rva = exe.u32(self.directories + 8)?;
        if rva == 0 {
            return Ok(files);
        }
        let mut at = self.file_offset(exe, rva)?;
        // 20 bytes each, their names' address in them; one of zeros ends them.
        loop {
            let name = exe.u32(at + 12)?;
            if name == 0 {
                return Ok(files);
            }
            let name = exe.get(self.file_offset(exe, name)?..).ok_or_else(cut_off)?;
            let len = name.iter().position(|b| *b == 0).ok_or_else(cut_off)?;
            files.push(String::from_utf8_lossy(&name[..len]).into_owned());
            at += 20;
        }
    }

    /// The place in the file of an address in the loaded program.
    fn file_offset(&self, exe: &[u8], rva: u32) -> Result<usize, String> {
        for i in 0..self.count {
            let header = self.sections + i * 40;
            let (start, len, at) = (exe.u32(header + 12)?, exe.u32(header + 16)?, exe.u32(header + 20)?);
            if let Some(offset) = rva.checked_sub(start).filter(|o| *o < len) {
                return Ok(at as usize + offset as usize);
            }
        }
        Err("a Windows program with a resource outside its sections".into())
    }

    /// The program with `tree` in a new last section, in place of the
    /// resources it had (their bytes stay, unused).
    fn with_section(&self, exe: &[u8], tree: &Tree) -> Result<Vec<u8>, String> {
        if exe.u32(self.directories + 4 * 8)? != 0 {
            return Err("the program is signed already".into());
        }
        let header = self.sections + self.count * 40;
        let headers_end = exe.u32(self.optional + 60)? as usize;
        if header + 40 > headers_end || exe.get(header..header + 40).is_none_or(|b| b.iter().any(|b| *b != 0)) {
            return Err("the program's header has no room for another section".into());
        }
        let align = |at: u32, to: u32| at.checked_next_multiple_of(to.max(1)).ok_or("the program is too big");
        let (section_align, file_align) = (exe.u32(self.optional + 32)?, exe.u32(self.optional + 36)?);
        let mut end = 0;
        for i in 0..self.count {
            let header = self.sections + i * 40;
            let len = exe.u32(header + 8)?.max(exe.u32(header + 16)?);
            end = end.max(exe.u32(header + 12)?.saturating_add(len));
        }
        let rva = align(end, section_align)?;
        let section = write_tree(tree, rva);
        let len = section.len() as u32;
        let at = align(
            u32::try_from(exe.len()).map_err(|_| "the program is too big")?,
            file_align,
        )?;
        let raw_len = align(len, file_align)?;

        let mut out = exe.to_vec();
        out.resize(at as usize, 0);
        out.extend(&section);
        out.resize(at as usize + raw_len as usize, 0);
        out[header..header + 8].copy_from_slice(b".rsrc\0\0\0");
        put(&mut out, header + 8, len);
        put(&mut out, header + 12, rva);
        put(&mut out, header + 16, raw_len);
        put(&mut out, header + 20, at);
        // Initialized data, readable.
        put(&mut out, header + 36, 0x4000_0040);
        out[self.coff + 2..self.coff + 4].copy_from_slice(&(self.count as u16 + 1).to_le_bytes());
        put(
            &mut out,
            self.optional + 8,
            exe.u32(self.optional + 8)?.wrapping_add(raw_len),
        );
        put(&mut out, self.optional + 56, align(rva + len, section_align)?);
        // The checksum: none. Windows checks it for drivers only.
        put(&mut out, self.optional + 64, 0);
        put(&mut out, self.directories + 2 * 8, rva);
        put(&mut out, self.directories + 2 * 8 + 4, len);
        Ok(out)
    }
}

// ---- the icon --------------------------------------------------------------

/// Adds the icon at every size, and the group that lists them.
fn add_icon(tree: &mut Tree, png: &[u8]) -> Result<(), String> {
    let size = super::archive::check_icon(png)?;
    let source = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|e| format!("can't read the icon: {e}"))?
        .to_rgba8();
    let sizes: Vec<u32> = ICON_SIZES.into_iter().filter(|s| *s <= size).collect();
    let mut group = Vec::new();
    for word in [0u16, 1, sizes.len() as u16] {
        group.extend(word.to_le_bytes());
    }
    let icons = tree.entry(ICON).or_default();
    let first = icons.keys().fold(1, |next, key| match key {
        Key::Id(id) => next.max(id + 1),
        Key::Name(_) => next,
    });
    for (id, size) in (first..).zip(sizes) {
        let scaled = image::imageops::resize(&source, size, size, image::imageops::FilterType::Lanczos3);
        // Windows reads the big one as a PNG; the small ones are bitmaps,
        // which everything that shows icons reads.
        let bytes = if size == 256 {
            let mut bytes = Vec::new();
            scaled
                .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
                .map_err(|e| format!("can't write the {size}-pixel icon: {e}"))?;
            bytes
        } else {
            icon_bitmap(&scaled)
        };
        // Width and height (0 is 256), colours and a reserved byte.
        group.extend([size as u8, size as u8, 0, 0]);
        // Planes, bits per pixel.
        group.extend([1, 0, 32, 0]);
        group.extend((bytes.len() as u32).to_le_bytes());
        group.extend((id as u16).to_le_bytes());
        icons.insert(Key::Id(id), [(LANGUAGE, bytes)].into());
    }
    tree.entry(ICON_GROUP)
        .or_default()
        .insert(ICON_ID, [(LANGUAGE, group)].into());
    Ok(())
}

/// A 32-bit bitmap as icons hold it: no file header, twice the height, the
/// rows from the bottom up, then one bit per pixel for "nothing here".
fn icon_bitmap(image: &image::RgbaImage) -> Vec<u8> {
    let (w, h) = image.dimensions();
    let mut out = Vec::new();
    for word in [40, w, h * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        out.extend(word.to_le_bytes());
    }
    for row in image.rows().rev() {
        out.extend(row.flat_map(|p| [p[2], p[1], p[0], p[3]]));
    }
    for row in image.rows().rev() {
        let mut mask = vec![0u8; w.div_ceil(32) as usize * 4];
        for (x, pixel) in row.enumerate() {
            if pixel[3] == 0 {
                mask[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend(mask);
    }
    out
}

// ---- the version -----------------------------------------------------------

/// What the file's Properties show, under Details.
fn version_info(about: &About) -> Vec<u8> {
    let numbers = super::layout::bundle_version(about.version);
    let mut parts = numbers.split('.').map(|n| n.parse::<u32>().unwrap_or(0).min(0xffff));
    let [major, minor, patch] = std::array::from_fn(|_| parts.next().unwrap_or(0));
    let (high, low) = (major << 16 | minor, patch << 16);
    let prerelease = u32::from(about.version.contains('-')) * 2;
    let fixed: Vec<u8> = [
        0xfeef_04bd,
        0x0001_0000,
        high,
        low,
        high,
        low,
        0x3f,
        prerelease,
        // Windows NT, a program.
        0x0004_0004,
        1,
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let strings: Vec<Vec<u8>> = [
        ("FileDescription", about.name),
        ("FileVersion", about.version),
        ("InternalName", about.file.trim_end_matches(".exe")),
        ("OriginalFilename", about.file),
        ("ProductName", about.name),
        ("ProductVersion", about.version),
    ]
    .into_iter()
    .map(|(key, value)| {
        let value = utf16(value);
        block(key, true, value.len() / 2, &value, &[])
    })
    .collect();
    // US English, in Unicode (code page 1200).
    let table = block("040904b0", true, 0, &[], &strings);
    let translation = block("Translation", false, 4, &[0x09, 0x04, 0xb0, 0x04], &[]);
    block(
        "VS_VERSION_INFO",
        false,
        fixed.len(),
        &fixed,
        &[
            block("StringFileInfo", true, 0, &[], &[table]),
            block("VarFileInfo", true, 0, &[], &[translation]),
        ],
    )
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// One block of the version: its length, its value's, whether that is text,
/// its key, its value and the blocks inside it, each starting on 4 bytes.
fn block(key: &str, text: bool, value_len: usize, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0, 0];
    out.extend((value_len as u16).to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(utf16(key));
    for part in std::iter::once(value).chain(inside.iter().map(Vec::as_slice)) {
        if !part.is_empty() {
            out.resize(out.len().next_multiple_of(4), 0);
            out.extend(part);
        }
    }
    let len = out.len() as u16;
    out[..2].copy_from_slice(&len.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The smallest 64-bit console program with one section, all headers.
    fn program() -> Vec<u8> {
        let mut exe = vec![0; 0x400];
        exe[..2].copy_from_slice(b"MZ");
        put(&mut exe, 0x3c, 0x80);
        exe[0x80..0x84].copy_from_slice(b"PE\0\0");
        exe[0x84..0x88].copy_from_slice(&[0x64, 0x86, 1, 0]);
        exe[0x94] = 240;
        let optional = 0x98;
        exe[optional..optional + 2].copy_from_slice(&[0x0b, 0x02]);
        put(&mut exe, optional + 32, 0x1000);
        put(&mut exe, optional + 36, 0x200);
        put(&mut exe, optional + 56, 0x2000);
        put(&mut exe, optional + 60, 0x200);
        put(&mut exe, optional + 68, 3);
        put(&mut exe, optional + 108, 16);
        let section = optional + 240;
        exe[section..section + 5].copy_from_slice(b".text");
        for (at, value) in [(8, 0x10), (12, 0x1000), (16, 0x200), (20, 0x200)] {
            put(&mut exe, section + at, value);
        }
        exe
    }

    #[test]
    fn a_program_says_which_c_runtime_it_needs() {
        let mut exe = program();
        assert_eq!(needs_runtime(&exe).unwrap(), Vec::<String>::new(), "no imports");
        // The section loads at 0x1000 and is at 0x200 in the file.
        put(&mut exe, 0x98 + 112 + 8, 0x1000);
        for (i, name) in ["KERNEL32.dll", "VCRUNTIME140.dll", "VCRUNTIME140_1.dll"]
            .iter()
            .enumerate()
        {
            let at = 0x80 + i * 0x20;
            put(&mut exe, 0x200 + i * 20 + 12, 0x1000 + at as u32);
            exe[0x200 + at..0x200 + at + name.len()].copy_from_slice(name.as_bytes());
        }
        assert_eq!(needs_runtime(&exe).unwrap(), ["VCRUNTIME140.dll", "VCRUNTIME140_1.dll"]);
        exe.truncate(0x210);
        assert!(needs_runtime(&exe).is_err(), "cut off");
    }

    #[test]
    fn the_icon_name_and_version_are_in_the_program_and_its_own_are_kept() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 100, 50, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let about = |name| About {
            name,
            version: "1.20.3-rc.1",
            file: "coin_dash.exe",
            icon: Some(&png),
        };
        let exe = with_resources(&program(), &about("Coin Dash é")).unwrap();
        assert!(opens_a_console(&exe).unwrap());
        assert_eq!(exe.len() % 0x200, 0);
        let tree = Headers::read(&exe).unwrap().resources(&exe).unwrap();
        // 16, 24, 32, 48 and 64 pixels, listed in the group.
        assert_eq!(tree[&ICON].len(), 5);
        let group = &tree[&ICON_GROUP][&ICON_ID][&LANGUAGE];
        assert_eq!((group[4], group[6], group.len()), (5, 16, 6 + 5 * 14));
        let small = &tree[&ICON][&Key::Id(1)][&LANGUAGE];
        assert_eq!(small.len(), 40 + 16 * 16 * 4 + 16 * 4);
        assert_eq!(small[40..44], [50, 100, 200, 255], "blue first");
        let version = &tree[&VERSION][&Key::Id(1)][&LANGUAGE];
        assert_eq!(usize::from(version.u16(0).unwrap()), version.len());
        assert_eq!(version.u32(40 + 8).unwrap(), 1 << 16 | 20);
        for text in ["Coin Dash é", "1.20.3-rc.1", "coin_dash.exe"] {
            let text = utf16(text);
            assert!(version.windows(text.len()).any(|w| w == text));
        }

        // A program that has them (from its build script) keeps its own.
        let mut again = with_resources(&exe, &about("Other")).unwrap();
        assert_eq!(Headers::read(&again).unwrap().resources(&again).unwrap(), tree);
        // A signature would no longer fit the file.
        put(&mut again, 0x98 + 112 + 4 * 8, 1);
        assert!(with_resources(&again, &about("Other")).unwrap_err().contains("signed"));
        assert!(with_resources(b"\x7fELF", &about("Other")).is_err());
    }
}
