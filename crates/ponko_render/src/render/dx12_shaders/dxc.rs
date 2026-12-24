//! DXC, loaded from the same `dxcompiler.dll` wgpu's Direct3D 12 back end
//! uses, and called with the arguments wgpu-hal 30 gives it
//! (`dx12::shader_compilation::compile_dxc`).

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D::Dxc as api;
use windows::core::{Interface, PCWSTR};

/// The loaded DXC and spare compiler objects (one per compiling thread
/// at a time: taken for a compile and given back).
pub(super) struct Dxc {
    _lib: libloading::Library,
    create: DxcCreateInstanceFn,
    spare: Mutex<Vec<Compiler>>,
    /// `IDxcVersionInfo`'s major and minor version.
    pub version: (u32, u32),
    /// The DLL's file version, where its resources have one.
    pub file_version: Option<[u16; 4]>,
}

type DxcCreateInstanceFn = unsafe extern "system" fn(
    rclsid: *const windows::core::GUID,
    riid: *const windows::core::GUID,
    ppv: *mut *mut core::ffi::c_void,
) -> windows::core::HRESULT;

struct Compiler(api::IDxcCompiler3);

// SAFETY: DXC's objects are free-threaded COM objects (no apartment); wgpu
// shares one across threads. Here each is used by one thread at a time
// (taken from `spare` for a compile).
unsafe impl Send for Compiler {}

/// The process's DXC: loaded once, from what the Direct3D 12 back end
/// loads (`dx12_compiler::dxc_library`). `None` with FXC, the static DXC,
/// or a DLL that doesn't load.
#[doc(hidden)]
pub fn get() -> Option<&'static Dxc> {
    static DXC: OnceLock<Option<Dxc>> = OnceLock::new();
    DXC.get_or_init(|| {
        let (path, file_version) = crate::render::dx12_compiler::dxc_library()?;
        load(path, file_version)
    })
    .as_ref()
}

fn load(path: PathBuf, file_version: Option<[u16; 4]>) -> Option<Dxc> {
    // SAFETY: loads Microsoft's DXC, whose initialisation has no
    // preconditions; wgpu loads the same file the same way.
    let lib = unsafe { libloading::Library::new(&path) }.ok()?;
    // SAFETY: `DxcCreateInstance` has this signature in every DXC release
    // (dxcapi.h); the pointer stays valid while `lib` is held in `Dxc`.
    let create: DxcCreateInstanceFn = unsafe { *lib.get::<DxcCreateInstanceFn>(b"DxcCreateInstance\0").ok()? };
    let mut dxc = Dxc {
        _lib: lib,
        create,
        spare: Mutex::new(Vec::new()),
        version: (1, 0),
        file_version,
    };
    let compiler = dxc.new_compiler()?;
    if let Ok(info) = compiler.0.cast::<api::IDxcVersionInfo>() {
        let (mut major, mut minor) = (0, 0);
        // SAFETY: plain out-parameters on a live object.
        if unsafe { info.GetVersion(&mut major, &mut minor) }.is_ok() {
            dxc.version = (major, minor);
        }
    }
    dxc.give_back(compiler);
    Some(dxc)
}

impl Dxc {
    fn new_compiler(&self) -> Option<Compiler> {
        let mut out: Option<api::IDxcCompiler3> = None;
        // SAFETY: the documented DxcCreateInstance call with a matching
        // class and interface ID; `out` receives an owned reference.
        unsafe {
            (self.create)(
                &api::CLSID_DxcCompiler,
                &api::IDxcCompiler3::IID,
                <*mut _>::cast(&mut out),
            )
        }
        .ok()
        .ok()?;
        out.map(Compiler)
    }

    fn take(&self) -> Option<Compiler> {
        let spare = self.spare.lock().unwrap_or_else(PoisonError::into_inner).pop();
        spare.or_else(|| self.new_compiler())
    }

    fn give_back(&self, compiler: Compiler) {
        self.spare.lock().unwrap_or_else(PoisonError::into_inner).push(compiler);
    }

    /// Compiles `source`'s `entry` for `profile` (`vs_6_6`, ...): the
    /// bytecode, or DXC's error text.
    #[doc(hidden)]
    pub fn compile(&self, source: &str, args: &CompileArgs<'_>) -> Result<Vec<u8>, String> {
        let compiler = self.take().ok_or("DxcCreateInstance failed")?;
        let result = compile_with(&compiler.0, source, args);
        self.give_back(compiler);
        result
    }
}

/// What wgpu-hal passes to DXC besides the source.
pub(super) struct CompileArgs<'a> {
    /// The module's label, which DXC takes as the source file's name.
    pub name: Option<&'a str>,
    pub entry: &'a str,
    pub profile: &'a str,
    /// `-Zi -Od`: wgpu's `InstanceFlags::DEBUG`.
    pub debug: bool,
    /// `-enable-16bit-types`: `SHADER_F16` or `SHADER_I16` on the device.
    pub sixteen_bit: bool,
}

impl CompileArgs<'_> {
    /// The arguments in wgpu-hal's order (for the cache key too).
    #[doc(hidden)]
    pub fn strings(&self) -> Vec<String> {
        let mut args = Vec::with_capacity(12);
        if let Some(name) = self.name {
            args.push(name.to_owned());
        }
        for a in [
            "-E",
            self.entry,
            "-T",
            self.profile,
            "-HV",
            "2018",
            "-no-warnings",
            "-Ges",
        ] {
            args.push(a.to_owned());
        }
        if self.debug {
            args.push("-Zi".to_owned());
            args.push("-Od".to_owned());
        }
        if self.sixteen_bit {
            args.push("-enable-16bit-types".to_owned());
        }
        args
    }
}

fn compile_with(compiler: &api::IDxcCompiler3, source: &str, args: &CompileArgs<'_>) -> Result<Vec<u8>, String> {
    let wide: Vec<Vec<u16>> = args
        .strings()
        .iter()
        .map(|a| a.encode_utf16().chain(std::iter::once(0)).collect())
        .collect();
    let pointers: Vec<PCWSTR> = wide.iter().map(|w| PCWSTR(w.as_ptr())).collect();
    let buffer = api::DxcBuffer {
        Ptr: source.as_ptr().cast(),
        Size: source.len(),
        Encoding: api::DXC_CP_UTF8.0,
    };
    // SAFETY: `buffer` points at `source` and `pointers` at `wide`, both
    // alive for the call; DXC copies what it keeps.
    let result: api::IDxcResult =
        unsafe { compiler.Compile(&buffer, Some(&pointers), None) }.map_err(|e| format!("DXC Compile: {e}"))?;
    // SAFETY: GetOutput fills an owned reference of the asked interface.
    let errors: Option<api::IDxcBlobUtf8> = unsafe {
        let mut out: Option<api::IDxcBlobUtf8> = None;
        result
            .GetOutput::<api::IDxcBlobUtf8>(api::DXC_OUT_ERRORS, &mut None, <*mut _>::cast(&mut out))
            .ok()
            .and(out)
    };
    if let Some(errors) = errors {
        // SAFETY: the blob's string pointer and length describe its own buffer.
        let text = unsafe {
            let len = errors.GetStringLength();
            if len == 0 {
                String::new()
            } else {
                String::from_utf8_lossy(std::slice::from_raw_parts(errors.GetStringPointer().0, len)).into_owned()
            }
        };
        if !text.is_empty() {
            return Err(text);
        }
    }
    // SAFETY: as above, for the compiled object.
    let object: api::IDxcBlob = unsafe {
        let mut out: Option<api::IDxcBlob> = None;
        result
            .GetOutput::<api::IDxcBlob>(api::DXC_OUT_OBJECT, &mut None, <*mut _>::cast(&mut out))
            .map_err(|e| format!("DXC output: {e}"))?;
        out.ok_or("DXC gave no object")?
    };
    // SAFETY: the blob's pointer and size describe its own buffer, copied out here.
    let bytes = unsafe { std::slice::from_raw_parts(object.GetBufferPointer().cast::<u8>(), object.GetBufferSize()) };
    if bytes.is_empty() {
        return Err("DXC gave empty bytecode".to_owned());
    }
    Ok(bytes.to_vec())
}
