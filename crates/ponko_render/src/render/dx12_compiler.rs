//! Which compiler turns shaders into Direct3D 12 bytecode.
//!
//! wgpu's default ([`wgpu::Dx12Compiler::Auto`]) loads `dxcompiler.dll`
//! (Microsoft's DXC) through the DLL search order (beside the program, the
//! system folders, the current folder, `PATH`) and otherwise uses FXC, the
//! compiler that comes with Windows. FXC is several times slower: a 3D
//! renderer's shaders take seconds of CPU per device with it.
//!
//! The engine keeps that order and adds one more place before falling back
//! to FXC: the Windows SDK. It comes with the MSVC build tools Rust needs
//! on Windows, so development builds and the tests find a DXC on almost
//! every Windows machine that builds a game. The SDK's DLL is only loaded
//! from where it is installed, never copied: packages carry their own
//! (`ponko package`, `"windows_dxc"`).
//!
//! - `WGPU_DX12_COMPILER` (`fxc`, `dxc`, `static-dxc`) still decides when set.
//! - A `dxcompiler.dll` on the search path is left to wgpu, exactly as before.
//! - Else the newest Windows SDK `dxcompiler.dll` for this CPU whose
//!   version wgpu supports (1.8.2502 or newer) is loaded by its full path.
//! - Else FXC.

#[cfg(windows)]
use std::path::{Path, PathBuf};

/// The backend options of `InstanceDescriptor::*_from_env`, with the
/// Direct3D 12 shader compiler chosen as described in the module docs.
/// The browser's device takes no backend options: unused on the web.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[doc(hidden)]
pub fn backend_options() -> wgpu::BackendOptions {
    #[allow(unused_mut)]
    let mut options = wgpu::BackendOptions::from_env_or_default();
    #[cfg(windows)]
    {
        options.dx12.shader_compiler = chosen().compiler.clone();
    }
    options
}

/// A note for the window's start on Direct3D 12 when shaders will be
/// compiled with FXC, saying how to get DXC; `None` with DXC or when the
/// FXC was asked for.
#[cfg(windows)]
pub(crate) fn fxc_note() -> Option<&'static str> {
    chosen().fxc_note.then_some(
        "Direct3D 12 compiles shaders with FXC, several times slower than DXC: put Microsoft's \
         dxcompiler.dll (DirectXShaderCompiler 1.8.2502 or newer) beside the program or install the \
         Windows SDK",
    )
}

/// The `dxcompiler.dll` wgpu's Direct3D 12 back end loads with the chosen
/// compiler, as `LoadLibrary` takes it (a full path, or the bare name for
/// the search order), and its file version where it can be read. `None`
/// when shaders are compiled with FXC or the statically linked DXC (the
/// engine's Direct3D 12 shader cache then stays off, see `dx12_shaders`).
#[cfg(windows)]
pub(crate) fn dxc_library() -> Option<(PathBuf, Option<[u16; 4]>)> {
    let path = match &chosen().compiler {
        wgpu::Dx12Compiler::DynamicDxc { dxc_path } => PathBuf::from(dxc_path),
        wgpu::Dx12Compiler::Auto if !chosen().fxc_note => PathBuf::from(DLL),
        _ => return None,
    };
    // The file LoadLibrary will find: the path itself, or the first on the search path.
    let file = if path.is_absolute() {
        Some(path.clone())
    } else {
        search_path().map(|dir| dir.join(DLL)).find(|p| p.is_file())
    };
    let version = file
        .and_then(|f| std::fs::File::open(f).ok())
        .and_then(|mut f| dll_version(&mut f, MACHINE));
    Some((path, version))
}

#[cfg(windows)]
struct Chosen {
    compiler: wgpu::Dx12Compiler,
    /// No DXC was found and nobody asked for FXC.
    fxc_note: bool,
}

#[cfg(windows)]
fn chosen() -> &'static Chosen {
    static CHOSEN: std::sync::OnceLock<Chosen> = std::sync::OnceLock::new();
    CHOSEN.get_or_init(|| {
        if let Some(asked) = wgpu::Dx12Compiler::from_env() {
            return Chosen {
                compiler: asked,
                fxc_note: false,
            };
        }
        if search_path().any(|dir| dir.join(DLL).is_file()) {
            return Chosen {
                compiler: wgpu::Dx12Compiler::Auto,
                fxc_note: false,
            };
        }
        match newest_supported(sdk_candidates().into_iter().map(|path| {
            let version = std::fs::File::open(&path)
                .ok()
                .and_then(|mut file| dll_version(&mut file, MACHINE));
            (path, version)
        })) {
            Some(path) => Chosen {
                compiler: wgpu::Dx12Compiler::DynamicDxc {
                    dxc_path: path.to_string_lossy().into_owned(),
                },
                fxc_note: false,
            },
            None => Chosen {
                compiler: wgpu::Dx12Compiler::Auto,
                fxc_note: true,
            },
        }
    })
}

#[cfg(windows)]
const DLL: &str = "dxcompiler.dll";

/// The oldest DXC wgpu supports (`wgpu::Dx12Compiler::DynamicDxc`).
#[cfg(any(windows, any(test, feature = "test-support")))]
const MIN_VERSION: [u16; 3] = [1, 8, 2502];

/// The PE machine type of this program, which a DLL it loads must match.
#[cfg(all(windows, target_arch = "x86_64"))]
const MACHINE: u16 = 0x8664;
#[cfg(all(windows, target_arch = "aarch64"))]
const MACHINE: u16 = 0xaa64;
#[cfg(all(windows, target_arch = "x86"))]
const MACHINE: u16 = 0x014c;

/// The Windows SDK's folder name for this CPU.
#[cfg(all(windows, target_arch = "x86_64"))]
const SDK_ARCH: &str = "x64";
#[cfg(all(windows, target_arch = "aarch64"))]
const SDK_ARCH: &str = "arm64";
#[cfg(all(windows, target_arch = "x86"))]
const SDK_ARCH: &str = "x86";

/// The folders `LoadLibrary("dxcompiler.dll")` looks in (the standard
/// search order of a desktop program).
#[cfg(windows)]
fn search_path() -> impl Iterator<Item = PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let windows = std::env::var_os("SystemRoot").map(PathBuf::from);
    let system = windows.as_ref().map(|dir| dir.join("System32"));
    let current = std::env::current_dir().ok();
    let path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    beside
        .into_iter()
        .chain(system)
        .chain(windows)
        .chain(current)
        .chain(path)
}

/// Every `dxcompiler.dll` for this CPU in the installed Windows SDKs: the
/// redistributable folder and each SDK version's tools folder.
#[cfg(windows)]
fn sdk_candidates() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for root in [
        std::env::var_os("WindowsSdkDir").map(PathBuf::from),
        std::env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("Windows Kits").join("10")),
        std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("Windows Kits").join("10")),
    ]
    .into_iter()
    .flatten()
    {
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    let mut found = Vec::new();
    for root in roots {
        found.push(root.join("Redist").join("D3D").join(SDK_ARCH).join(DLL));
        if let Ok(versions) = std::fs::read_dir(root.join("bin")) {
            for version in versions.flatten() {
                if version.file_name().to_string_lossy().starts_with("10.") {
                    found.push(version.path().join(SDK_ARCH).join(DLL));
                }
            }
        }
    }
    found.retain(|path| path.is_file());
    found
}

/// The candidate with the highest version that wgpu supports; the first of
/// equal ones.
#[cfg(any(windows, any(test, feature = "test-support")))]
fn newest_supported<P>(candidates: impl IntoIterator<Item = (P, Option<[u16; 4]>)>) -> Option<P> {
    let mut best: Option<(P, [u16; 4])> = None;
    for (path, version) in candidates {
        let Some(version) = version else { continue };
        if version[..3] < MIN_VERSION[..] {
            continue;
        }
        if best.as_ref().is_none_or(|(_, had)| version > *had) {
            best = Some((path, version));
        }
    }
    best.map(|(path, _)| path)
}

/// The file version (major, minor, build, revision) of a Windows DLL built
/// for `machine`, from the `VS_FIXEDFILEINFO` in its resources; `None` for
/// another CPU, a file that isn't a PE image or one without a version.
#[cfg(any(windows, any(test, feature = "test-support")))]
fn dll_version(file: &mut (impl std::io::Read + std::io::Seek), machine: u16) -> Option<[u16; 4]> {
    use std::io::SeekFrom;
    let u16_at = |b: &[u8], at: usize| b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let u32_at = |b: &[u8], at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let mut head = vec![0; 4096];
    let mut len = 0;
    while len < head.len() {
        match file.read(&mut head[len..]) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(_) => return None,
        }
    }
    head.truncate(len);
    if head.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(&head, 0x3c)? as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" || u16_at(&head, pe + 4)? != machine {
        return None;
    }
    let sections = u16_at(&head, pe + 6)? as usize;
    let optional = u16_at(&head, pe + 20)? as usize;
    let table = pe + 24 + optional;
    let rsrc = (0..sections)
        .map(|i| table + i * 40)
        .find(|&at| head.get(at..at + 8) == Some(b".rsrc\0\0\0"))?;
    let size = u32_at(&head, rsrc + 16)? as usize;
    let offset = u32_at(&head, rsrc + 20)?;
    // Resources are kilobytes to a few megabytes (icons); refuse nonsense.
    if size > 64 << 20 {
        return None;
    }
    file.seek(SeekFrom::Start(u64::from(offset))).ok()?;
    let mut data = vec![0; size];
    file.read_exact(&mut data).ok()?;
    // VS_FIXEDFILEINFO: signature, structure version 1.0, then the file
    // version's high and low halves. It is 32-bit aligned in the resource.
    let at = (0..data.len().saturating_sub(15))
        .step_by(4)
        .find(|&at| u32_at(&data, at) == Some(0xfeef_04bd) && u32_at(&data, at + 4) == Some(0x0001_0000))?;
    let high = u32_at(&data, at + 8)?;
    let low = u32_at(&data, at + 12)?;
    Some([(high >> 16) as u16, high as u16, (low >> 16) as u16, low as u16])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A minimal PE image: headers, one `.rsrc` section holding a
    /// `VS_FIXEDFILEINFO` at `at` (from the section's start).
    fn image(machine: u16, version: [u16; 4], at: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x400 + at + 64];
        bytes[..2].copy_from_slice(b"MZ");
        let pe = 0x80usize;
        bytes[0x3c..0x40].copy_from_slice(&(pe as u32).to_le_bytes());
        bytes[pe..pe + 4].copy_from_slice(b"PE\0\0");
        bytes[pe + 4..pe + 6].copy_from_slice(&machine.to_le_bytes());
        bytes[pe + 6..pe + 8].copy_from_slice(&2u16.to_le_bytes());
        let optional = 0xf0u16;
        bytes[pe + 20..pe + 22].copy_from_slice(&optional.to_le_bytes());
        let table = pe + 24 + optional as usize;
        bytes[table..table + 8].copy_from_slice(b".text\0\0\0");
        let rsrc = table + 40;
        bytes[rsrc..rsrc + 8].copy_from_slice(b".rsrc\0\0\0");
        let size = (at + 64) as u32;
        bytes[rsrc + 16..rsrc + 20].copy_from_slice(&size.to_le_bytes());
        bytes[rsrc + 20..rsrc + 24].copy_from_slice(&0x400u32.to_le_bytes());
        let info = 0x400 + at;
        bytes[info..info + 4].copy_from_slice(&0xfeef_04bdu32.to_le_bytes());
        bytes[info + 4..info + 8].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        let high = (u32::from(version[0]) << 16) | u32::from(version[1]);
        let low = (u32::from(version[2]) << 16) | u32::from(version[3]);
        bytes[info + 8..info + 12].copy_from_slice(&high.to_le_bytes());
        bytes[info + 12..info + 16].copy_from_slice(&low.to_le_bytes());
        bytes
    }

    #[test]
    fn a_dll_version_is_read_from_its_resources() {
        let bytes = image(0x8664, [1, 8, 2502, 11], 0x58);
        assert_eq!(dll_version(&mut Cursor::new(bytes), 0x8664), Some([1, 8, 2502, 11]));
    }

    #[test]
    fn a_dll_for_another_cpu_or_without_a_version_has_none() {
        let bytes = image(0xaa64, [1, 8, 2502, 11], 0x58);
        assert_eq!(
            dll_version(&mut Cursor::new(bytes), 0x8664),
            None,
            "an ARM64 DLL in an x64 program"
        );
        let mut unsigned = image(0x8664, [1, 8, 2502, 11], 0x58);
        unsigned[0x458..0x45c].fill(0);
        assert_eq!(
            dll_version(&mut Cursor::new(unsigned), 0x8664),
            None,
            "no VS_FIXEDFILEINFO"
        );
        assert_eq!(dll_version(&mut Cursor::new(b"not a DLL".to_vec()), 0x8664), None);
        assert_eq!(dll_version(&mut Cursor::new(Vec::new()), 0x8664), None);
        let mut truncated = image(0x8664, [1, 8, 2502, 11], 0x58);
        truncated.truncate(0x420);
        assert_eq!(
            dll_version(&mut Cursor::new(truncated), 0x8664),
            None,
            "resources cut short"
        );
    }

    #[test]
    fn the_newest_supported_dxc_is_chosen() {
        let picked = newest_supported([
            ("old", Some([1, 7, 2308, 0])),
            ("unreadable", None),
            ("sdk", Some([1, 8, 2502, 11])),
            ("newer", Some([1, 9, 2609, 0])),
            ("same", Some([1, 9, 2609, 0])),
        ]);
        assert_eq!(picked, Some("newer"));
        assert_eq!(
            newest_supported([("old", Some([1, 8, 2407, 9]))]),
            None,
            "older than wgpu supports"
        );
        assert_eq!(newest_supported([("minimum", Some([1, 8, 2502, 0]))]), Some("minimum"));
        assert_eq!(newest_supported(Vec::<(&str, Option<[u16; 4]>)>::new()), None);
    }

    /// The reader on real Windows DLLs: a system DLL carries the Windows
    /// version, and an installed SDK's DXC is at least the minimum.
    #[cfg(windows)]
    #[test]
    fn installed_dlls_report_their_versions() {
        let root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .expect("SystemRoot is set on Windows");
        let kernel = root.join("System32").join("kernel32.dll");
        let mut file = std::fs::File::open(&kernel).expect("kernel32.dll");
        let version = dll_version(&mut file, MACHINE).expect("kernel32.dll has a version");
        assert_eq!(version[0], 10, "Windows 10 and 11 report 10.0: {version:?}");
        for dll in sdk_candidates() {
            let version = std::fs::File::open(&dll)
                .ok()
                .and_then(|mut file| dll_version(&mut file, MACHINE));
            eprintln!("{}: {version:?}", dll.display());
            assert!(
                version.is_some_and(|v| v[0] == 1),
                "{}: DXC is version 1.x",
                dll.display()
            );
        }
    }
}
