//! Feature `dlss` (experimental): Rust declarations for the parts of
//! NVIDIA's NGX API the engine calls, generated at build time from the
//! DLSS SDK the developer has (the folder in `PONKO_DLSS_SDK`), into the
//! build output. Nothing of the SDK is in this repository: not its
//! headers, not bindings made from them, not its libraries.
//!
//! This is a deliberately small reader, not a C parser: it takes the
//! prototypes of the functions named in `FUNCTIONS` from the SDK's headers
//! (`NVSDK_NGX_API <return> NVSDK_CONV <name>(<parameters>);`, the C
//! declarations without default arguments), the `#define`d parameter names
//! listed in `STRINGS` and the enumerators in `ENUMS`, and writes them out
//! with a fixed type map. A name it can't find stops the build with the
//! name, so a newer SDK that renames something fails loudly.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The NGX functions the engine calls (Direct3D 12 detection, and the
/// Vulkan path that upscales).
const FUNCTIONS: &[&str] = &[
    "NVSDK_NGX_D3D12_Init",
    "NVSDK_NGX_D3D12_Shutdown1",
    "NVSDK_NGX_D3D12_GetCapabilityParameters",
    "NVSDK_NGX_D3D12_AllocateParameters",
    "NVSDK_NGX_D3D12_DestroyParameters",
    "NVSDK_NGX_D3D12_CreateFeature",
    "NVSDK_NGX_D3D12_ReleaseFeature",
    "NVSDK_NGX_D3D12_EvaluateFeature",
    "NVSDK_NGX_VULKAN_RequiredExtensions",
    "NVSDK_NGX_VULKAN_Init_with_ProjectID",
    "NVSDK_NGX_VULKAN_Shutdown1",
    "NVSDK_NGX_VULKAN_GetCapabilityParameters",
    "NVSDK_NGX_VULKAN_AllocateParameters",
    "NVSDK_NGX_VULKAN_DestroyParameters",
    "NVSDK_NGX_VULKAN_CreateFeature1",
    "NVSDK_NGX_VULKAN_ReleaseFeature",
    "NVSDK_NGX_VULKAN_EvaluateFeature_C",
    "NVSDK_NGX_Parameter_SetVoidPointer",
    "NVSDK_NGX_Parameter_GetVoidPointer",
    "NVSDK_NGX_Parameter_SetI",
    "NVSDK_NGX_Parameter_SetUI",
    "NVSDK_NGX_Parameter_SetF",
    "NVSDK_NGX_Parameter_SetD3d12Resource",
    "NVSDK_NGX_Parameter_GetI",
    "NVSDK_NGX_Parameter_GetUI",
    "NVSDK_NGX_Parameter_GetF",
];

/// Parameter names (`#define NAME "text"`), by their macro names.
const STRINGS: &[&str] = &[
    "NVSDK_NGX_Parameter_SuperSampling_Available",
    "NVSDK_NGX_Parameter_SuperSampling_NeedsUpdatedDriver",
    "NVSDK_NGX_Parameter_SuperSampling_FeatureInitResult",
    "NVSDK_NGX_Parameter_Width",
    "NVSDK_NGX_Parameter_Height",
    "NVSDK_NGX_Parameter_OutWidth",
    "NVSDK_NGX_Parameter_OutHeight",
    "NVSDK_NGX_Parameter_PerfQualityValue",
    "NVSDK_NGX_Parameter_RTXValue",
    "NVSDK_NGX_Parameter_CreationNodeMask",
    "NVSDK_NGX_Parameter_VisibilityNodeMask",
    "NVSDK_NGX_Parameter_DLSS_Feature_Create_Flags",
    "NVSDK_NGX_Parameter_DLSS_Enable_Output_Subrects",
    "NVSDK_NGX_Parameter_Color",
    "NVSDK_NGX_Parameter_Output",
    "NVSDK_NGX_Parameter_Depth",
    "NVSDK_NGX_Parameter_MotionVectors",
    "NVSDK_NGX_Parameter_Jitter_Offset_X",
    "NVSDK_NGX_Parameter_Jitter_Offset_Y",
    "NVSDK_NGX_Parameter_Reset",
    "NVSDK_NGX_Parameter_MV_Scale_X",
    "NVSDK_NGX_Parameter_MV_Scale_Y",
    "NVSDK_NGX_Parameter_DLSS_Input_Bias_Current_Color_Mask",
    "NVSDK_NGX_Parameter_DLSS_Render_Subrect_Dimensions_Width",
    "NVSDK_NGX_Parameter_DLSS_Render_Subrect_Dimensions_Height",
    "NVSDK_NGX_Parameter_DLSS_Pre_Exposure",
    "NVSDK_NGX_Parameter_DLSS_Exposure_Scale",
    "NVSDK_NGX_Parameter_DLSSOptimalSettingsCallback",
    "NVSDK_NGX_Parameter_DLSS_Get_Dynamic_Max_Render_Width",
    "NVSDK_NGX_Parameter_DLSS_Get_Dynamic_Max_Render_Height",
    "NVSDK_NGX_Parameter_DLSS_Get_Dynamic_Min_Render_Width",
    "NVSDK_NGX_Parameter_DLSS_Get_Dynamic_Min_Render_Height",
    "NVSDK_NGX_Parameter_FrameTimeDeltaInMsec",
];

/// Enumerators (`NAME = value,`) by name.
const ENUMS: &[&str] = &[
    "NVSDK_NGX_Result_Success",
    "NVSDK_NGX_Feature_SuperSampling",
    "NVSDK_NGX_DLSS_Feature_Flags_IsHDR",
    "NVSDK_NGX_DLSS_Feature_Flags_MVLowRes",
    "NVSDK_NGX_DLSS_Feature_Flags_MVJittered",
    "NVSDK_NGX_DLSS_Feature_Flags_DepthInverted",
    "NVSDK_NGX_ENGINE_TYPE_CUSTOM",
];

/// Enumerations whose members count up from 0 without values written out
/// (`NAME,`), by the enum's name: each member becomes a constant.
const COUNTED_ENUMS: &[&str] = &["NVSDK_NGX_PerfQuality_Value", "NVSDK_NGX_Resource_VK_Type"];

/// A C parameter or return type, in Rust.
fn rust_type(c: &str) -> Option<&'static str> {
    let t: String = c.replace("const ", "").split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.replace(" *", "*").replace("* ", "*");
    Some(match t.as_str() {
        "void" => "()",
        "int" => "i32",
        "unsigned int" => "u32",
        "float" => "f32",
        "unsigned long long" => "u64",
        "NVSDK_NGX_Result" | "NVSDK_NGX_Feature" | "NVSDK_NGX_Version" | "NVSDK_NGX_EngineType" => "u32",
        "wchar_t*" => "*const u16",
        "char*" => "*const std::ffi::c_char",
        "int*" => "*mut i32",
        "unsigned int*" => "*mut u32",
        "float*" => "*mut f32",
        "size_t*" => "*mut usize",
        "ID3D12Device*"
        | "ID3D12GraphicsCommandList*"
        | "ID3D12Resource*"
        | "NVSDK_NGX_Parameter*"
        | "NVSDK_NGX_Handle*" => "*mut std::ffi::c_void",
        "NVSDK_NGX_Parameter**" | "NVSDK_NGX_Handle**" | "ID3D12Resource**" | "void**" => "*mut *mut std::ffi::c_void",
        "void*" => "*mut std::ffi::c_void",
        // Vulkan handles: dispatchable ones are pointers, all 64 bits wide
        // on the 64-bit targets the feature builds for.
        "VkInstance" | "VkPhysicalDevice" | "VkDevice" | "VkCommandBuffer" => "u64",
        // Optional loader entry points: always passed as null.
        "PFN_vkGetInstanceProcAddr" | "PFN_vkGetDeviceProcAddr" => "*const std::ffi::c_void",
        "char***" => "*mut *const *const std::ffi::c_char",
        // The evaluation's progress callback: always passed as null.
        "PFN_NVSDK_NGX_ProgressCallback" | "PFN_NVSDK_NGX_ProgressCallback_C" => "*mut std::ffi::c_void",
        // Optional feature information: always passed as null.
        "NVSDK_NGX_FeatureCommonInfo*" => "*const std::ffi::c_void",
        _ => return None,
    })
}

fn headers(sdk: &Path) -> String {
    let mut all = String::new();
    if let Ok(dir) = std::fs::read_dir(sdk.join("include")) {
        let mut files: Vec<PathBuf> = dir.flatten().map(|e| e.path()).collect();
        files.sort();
        for file in files {
            if file.extension().is_some_and(|e| e == "h") {
                println!("cargo:rerun-if-changed={}", file.display());
                all += &std::fs::read_to_string(&file).unwrap_or_default();
                all.push('\n');
            }
        }
    }
    all
}

/// The prototype of `name` without default arguments, as `(return, [params])`.
fn prototype(text: &str, name: &str) -> Option<(String, Vec<String>)> {
    let needle = format!(" {name}(");
    // Prefer the C declaration (no default arguments) of a normal build:
    // the SDK's `NVSDK_NGX_API` forms of some functions are for its
    // snippet builds only and take fewer arguments.
    let line = text
        .lines()
        .filter(|l| l.contains("NVSDK_CONV") && l.contains(&needle) && !l.trim_start().starts_with("//"))
        .min_by_key(|l| (l.contains('='), l.contains("NVSDK_NGX_API")))?;
    let (head, rest) = line.split_once(&needle)?;
    let ret = head
        .replace("NVSDK_NGX_API", "")
        .replace("NVSDK_CONV", "")
        .trim()
        .to_owned();
    let params = rest.rsplit_once(')')?.0;
    let params = params
        .split(',')
        .map(|p| p.split('=').next().unwrap_or(p).trim().to_owned())
        .filter(|p| !p.is_empty() && p != "void")
        .collect();
    Some((ret, params))
}

/// The members of `typedef enum <name> { A, B, ... }` with their values
/// (counting up from 0; an explicit `= n` restarts the count).
fn counted_enum(text: &str, name: &str) -> Vec<(String, u32)> {
    let start = text
        .find(&format!("typedef enum {name}"))
        .unwrap_or_else(|| panic!("the DLSS SDK has no enum {name}"));
    let body = &text[start..];
    let body = &body[body.find('{').unwrap_or(0) + 1..body.find('}').unwrap_or(0)];
    let mut next = 0u32;
    let mut members = Vec::new();
    for line in body.lines() {
        let line = line.split("//").next().unwrap_or("").trim().trim_end_matches(',');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (member, value) = match line.split_once('=') {
            Some((m, v)) => (m.trim(), v.trim().parse().unwrap_or(next)),
            None => (line, next),
        };
        members.push((member.to_owned(), value));
        next = value + 1;
    }
    assert!(!members.is_empty(), "the DLSS SDK's enum {name} has no members");
    members
}

/// The members of `typedef struct <name> { ... } <name>;` as (C type,
/// field name).
fn struct_fields(text: &str, name: &str) -> Vec<(String, String)> {
    let start = text
        .find(&format!("typedef struct {name} {{"))
        .unwrap_or_else(|| panic!("the DLSS SDK has no struct {name}"));
    let body = &text[start..];
    let end = body.find(&format!("}} {name};")).unwrap_or(0);
    let body = &body[body.find('{').map_or(0, |b| b + 1).min(end)..end];
    body.lines()
        .map(|l| {
            l.split("//")
                .next()
                .unwrap_or("")
                .trim()
                .trim_end_matches(';')
                .to_owned()
        })
        .filter(|l| !l.is_empty())
        .map(|l| split_param(&l))
        .collect()
}

/// The Vulkan image view resource NGX reads its inputs and writes its
/// output through, as a `#[repr(C)]` struct of the engine's own. Its
/// members are first checked against the SDK's headers (names, order and
/// C types), so a changed layout stops the build instead of handing NGX
/// garbage.
fn image_view_resource(text: &str) -> String {
    let expect = |name: &str, want: &[(&str, &str)]| {
        let got = struct_fields(text, name);
        let got: Vec<(&str, &str)> = got.iter().map(|(t, f)| (t.as_str(), f.as_str())).collect();
        assert_eq!(
            got, want,
            "the DLSS SDK's {name} changed: the engine's layout of it must be updated"
        );
    };
    expect(
        "NVSDK_NGX_ImageViewInfo_VK",
        &[
            ("VkImageView", "ImageView"),
            ("VkImage", "Image"),
            ("VkImageSubresourceRange", "SubresourceRange"),
            ("VkFormat", "Format"),
            ("unsigned int", "Width"),
            ("unsigned int", "Height"),
        ],
    );
    expect(
        "NVSDK_NGX_BufferInfo_VK",
        &[("VkBuffer", "Buffer"), ("unsigned int", "SizeInBytes")],
    );
    // The resource: a union of the two (the image view's is the larger),
    // the kind of resource, and whether it is written.
    let start = text
        .find("typedef struct NVSDK_NGX_Resource_VK {")
        .unwrap_or_else(|| panic!("the DLSS SDK has no struct NVSDK_NGX_Resource_VK"));
    let body: String = text[start..]
        .split("} NVSDK_NGX_Resource_VK;")
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    assert_eq!(
        body,
        "typedefstructNVSDK_NGX_Resource_VK{union{NVSDK_NGX_ImageViewInfo_VKImageViewInfo;\
         NVSDK_NGX_BufferInfo_VKBufferInfo;}Resource;NVSDK_NGX_Resource_VK_TypeType;boolReadWrite;",
        "the DLSS SDK's NVSDK_NGX_Resource_VK changed: the engine's layout of it must be updated"
    );
    // VkImageSubresourceRange is five 32-bit members; VkFormat a C enum.
    "    #[repr(C)]\n    #[derive(Clone, Copy, Default)]\n    pub struct ImageViewInfo {\n        pub view: u64,\n        \
     pub image: u64,\n        pub aspect: u32,\n        pub base_mip: u32,\n        pub mips: u32,\n        \
     pub base_layer: u32,\n        pub layers: u32,\n        pub format: i32,\n        pub width: u32,\n        \
     pub height: u32,\n    }\n    #[repr(C)]\n    #[derive(Clone, Copy, Default)]\n    pub struct ResourceVk {\n        \
     pub info: ImageViewInfo,\n        pub kind: u32,\n        pub read_write: bool,\n    }\n"
        .to_owned()
}

/// Splits `const char * InName` into its type and name.
fn split_param(p: &str) -> (String, String) {
    let p = p.replace('*', " * ");
    let words: Vec<&str> = p.split_whitespace().collect();
    let name = words.last().copied().unwrap_or("arg").to_owned();
    (words[..words.len().saturating_sub(1)].join(" "), name)
}

pub fn generate() {
    println!("cargo:rerun-if-env-changed=PONKO_DLSS_SDK");
    // The SDK libraries the engine links are Windows ones: elsewhere the
    // engine reports DLSS unavailable and needs nothing from the SDK.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let Some(sdk) = std::env::var_os("PONKO_DLSS_SDK").map(PathBuf::from) else {
        panic!(
            "the `dlss` feature needs NVIDIA's DLSS SDK: set PONKO_DLSS_SDK to its folder \
             (the one with include/ and lib/). The engine doesn't ship or download it."
        );
    };
    let text = headers(&sdk);
    let mut out = String::from(
        "// Generated at build time from the DLSS SDK in PONKO_DLSS_SDK (not part of the engine).\n\
         #[allow(non_snake_case, non_upper_case_globals, dead_code, clippy::all)]\n\
         pub(crate) mod ngx {\n",
    );
    for name in STRINGS {
        let prefix = format!("#define {name} ");
        let value = text
            .lines()
            .find_map(|l| l.trim().strip_prefix(&prefix).map(str::trim))
            .unwrap_or_else(|| panic!("the DLSS SDK has no {name}"));
        let value = value.trim_matches('"');
        writeln!(out, "    pub const {name}: &std::ffi::CStr = c\"{value}\";").unwrap();
    }
    for name in ENUMS {
        let value = text
            .lines()
            .find_map(|l| {
                let l = l.trim();
                let rest = l.strip_prefix(name)?.trim_start();
                let rest = rest.strip_prefix('=')?;
                Some(rest.trim().trim_end_matches(',').split("//").next()?.trim().to_owned())
            })
            .unwrap_or_else(|| panic!("the DLSS SDK has no {name}"));
        let value = value.replace("1 << ", "1u32 << ");
        writeln!(out, "    pub const {name}: u32 = ({value}) as u32;").unwrap();
    }
    for name in COUNTED_ENUMS {
        for (member, value) in counted_enum(&text, name) {
            writeln!(out, "    pub const {member}: u32 = {value};").unwrap();
        }
    }
    out += &image_view_resource(&text);
    let version = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("#define NVSDK_NGX_VERSION_API_MACRO"))
        .and_then(|v| v.split_whitespace().next())
        .unwrap_or_else(|| panic!("the DLSS SDK has no NVSDK_NGX_VERSION_API_MACRO"));
    writeln!(out, "    pub const NVSDK_NGX_Version_API: u32 = {version};").unwrap();
    out += "    unsafe extern \"C\" {\n";
    for name in FUNCTIONS {
        let (ret, params) = prototype(&text, name).unwrap_or_else(|| panic!("the DLSS SDK has no {name}"));
        let ret = rust_type(&ret).unwrap_or_else(|| panic!("{name}: unknown return type {ret}"));
        let args: Vec<String> = params
            .iter()
            .map(|p| {
                let (ty, arg) = split_param(p);
                let rty = rust_type(&ty).unwrap_or_else(|| panic!("{name}: unknown type {ty}"));
                format!("{arg}: {rty}")
            })
            .collect();
        let ret = if ret == "()" {
            String::new()
        } else {
            format!(" -> {ret}")
        };
        writeln!(out, "        pub fn {name}({}){ret};", args.join(", ")).unwrap();
    }
    out += "    }\n}\n";
    let path = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("ngx.rs");
    std::fs::write(&path, out).expect("writing the generated NGX declarations");
    // NGX's import library for the release C runtime (Rust links msvcrt).
    let lib = sdk.join("lib").join("Windows_x86_64").join("x64");
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static=nvsdk_ngx_d");
}
