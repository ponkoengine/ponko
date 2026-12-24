//! Counting the GPU memory the renderer holds, by class, for
//! [`GpuMemory`]: every part of the renderer hands its textures and
//! buffers to a [`MemoryTally`], which counts each one once.
//!
//! A texture or buffer can be held in several places (a shadow map's view
//! in the frame bind group's sources, a render target in the game's
//! texture table and in what a target camera keeps), so the tally keeps the
//! ones it has seen and the first class to hand one in owns it: the parts
//! that own a resource are asked before the ones that only borrow it.
//!
//! Every texture and buffer is handed in with a label naming what it is
//! ("scene color", "sun shadow map"). A tally made with
//! [`MemoryTally::listing`] also keeps one [`GpuAllocation`] per resource
//! (label, size, format, samples, usage, bytes) for `perf.get`'s
//! `gpu_allocations`; the default tally keeps only the sums.
//!
//! Built only when asked for (the control endpoint, a report while
//! profiling, about twice a second), never per frame.

use std::collections::HashSet;

use serde::Serialize;

use super::report::GpuMemory;

/// A class of [`GpuMemory`], named after its field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub enum MemoryClass {
    Textures,
    Meshes,
    GpuBuffers,
    FrameTargets,
    Shadows,
    Atlases,
    Skinning,
    Probes,
    InstanceBatches,
    Other,
}

/// What has been counted so far (see the module docs).
#[derive(Default)]
#[doc(hidden)]
pub struct MemoryTally {
    textures: HashSet<wgpu::Texture>,
    buffers: HashSet<wgpu::Buffer>,
    memory: GpuMemory,
    /// Every allocation counted, when made with [`listing`](Self::listing).
    list: Option<Vec<GpuAllocation>>,
}

#[cfg_attr(not(feature = "3d"), allow(dead_code))]
impl MemoryTally {
    /// A tally that also lists every allocation it counts (see
    /// [`allocations`](Self::allocations)).
    pub fn listing() -> Self {
        Self {
            list: Some(Vec::new()),
            ..Self::default()
        }
    }

    /// Counts `texture`, named `label`, under `class`, unless it was
    /// counted already.
    pub fn texture(&mut self, class: MemoryClass, label: &'static str, texture: &wgpu::Texture) {
        if self.textures.insert(texture.clone()) {
            let bytes = super::gpu::texture_bytes(texture);
            self.add(class, bytes);
            if let Some(list) = &mut self.list {
                list.push(GpuAllocation {
                    class: class.name(),
                    label,
                    kind: AllocationKind::Texture,
                    bytes,
                    size: Some([texture.width(), texture.height(), texture.depth_or_array_layers()]),
                    mips: Some(texture.mip_level_count()),
                    samples: Some(texture.sample_count()),
                    format: Some(format!("{:?}", texture.format())),
                    usage: None,
                });
            }
        }
    }

    /// Counts the texture `view` shows (all of it, not only the view's
    /// layers or levels), named `label`, under `class`, unless it was
    /// counted already.
    pub fn view(&mut self, class: MemoryClass, label: &'static str, view: &wgpu::TextureView) {
        self.texture(class, label, view.texture());
    }

    /// Counts `buffer`, named `label`, under `class`, unless it was counted
    /// already.
    pub fn buffer(&mut self, class: MemoryClass, label: &'static str, buffer: &wgpu::Buffer) {
        if self.buffers.insert(buffer.clone()) {
            let bytes = buffer.size();
            self.add(class, bytes);
            if let Some(list) = &mut self.list {
                list.push(GpuAllocation {
                    class: class.name(),
                    label,
                    kind: AllocationKind::Buffer,
                    bytes,
                    size: None,
                    mips: None,
                    samples: None,
                    format: None,
                    usage: Some(BufferUsage::of(buffer.usage())),
                });
            }
        }
    }

    /// Adds `bytes`, named `label`, to `class`: memory counted some other
    /// way (a shared arena that knows its own size, a query set).
    pub fn bytes(&mut self, class: MemoryClass, label: &'static str, bytes: u64) {
        self.add(class, bytes);
        if let Some(list) = &mut self.list {
            list.push(GpuAllocation {
                class: class.name(),
                label,
                kind: AllocationKind::Other,
                bytes,
                size: None,
                mips: None,
                samples: None,
                format: None,
                usage: None,
            });
        }
    }

    fn add(&mut self, class: MemoryClass, bytes: u64) {
        let m = &mut self.memory;
        let field = match class {
            MemoryClass::Textures => &mut m.textures,
            MemoryClass::Meshes => &mut m.meshes,
            MemoryClass::GpuBuffers => &mut m.gpu_buffers,
            MemoryClass::FrameTargets => &mut m.frame_targets,
            MemoryClass::Shadows => &mut m.shadows,
            MemoryClass::Atlases => &mut m.atlases,
            MemoryClass::Skinning => &mut m.skinning,
            MemoryClass::Probes => &mut m.probes,
            MemoryClass::InstanceBatches => &mut m.instance_batches,
            MemoryClass::Other => &mut m.other,
        };
        *field += bytes;
    }

    /// What the counted textures and buffers take when an allocator places
    /// each one on its own range, in whole pages of `page` bytes (test
    /// hook, for comparing with such an allocator's figure). `placed` gives
    /// a texture's size where the caller can ask the allocator how it lays
    /// one out (drivers tile textures and keep compression data beside
    /// them).
    #[cfg(any(test, feature = "test-support"))]
    pub fn placed_bytes(&self, page: u64, mut placed: impl FnMut(&wgpu::Texture) -> Option<u64>) -> u64 {
        let textures = self
            .textures
            .iter()
            .map(|t| placed(t).unwrap_or_else(|| super::gpu::texture_bytes(t)));
        let buffers = self.buffers.iter().map(wgpu::Buffer::size);
        textures.chain(buffers).map(|b| b.next_multiple_of(page)).sum()
    }

    /// The counts, with their total; the adapter's figure is left for the
    /// caller.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn finish(self) -> GpuMemory {
        self.finish_listed().0
    }

    /// The counts, as [`finish`](Self::finish), and every allocation counted,
    /// largest first (empty unless the tally was made with
    /// [`listing`](Self::listing)).
    pub fn finish_listed(self) -> (GpuMemory, Vec<GpuAllocation>) {
        let mut m = self.memory;
        m.total = m.classes().iter().map(|c| c.1).sum();
        let mut list = self.list.unwrap_or_default();
        list.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.label.cmp(b.label)));
        (m, list)
    }
}

impl MemoryClass {
    /// Its [`GpuMemory`] field's name, as reports print it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Textures => "textures",
            Self::Meshes => "meshes",
            Self::GpuBuffers => "gpu_buffers",
            Self::FrameTargets => "frame_targets",
            Self::Shadows => "shadows",
            Self::Atlases => "atlases",
            Self::Skinning => "skinning",
            Self::Probes => "probes",
            Self::InstanceBatches => "instance_batches",
            Self::Other => "other",
        }
    }
}

/// One texture or buffer the engine holds, from a listing tally: what
/// `perf.get` lists in `render_inspector.gpu_allocations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[doc(hidden)]
pub struct GpuAllocation {
    /// The [`GpuMemory`] class it is counted under (`"frame_targets"`).
    pub class: &'static str,
    /// What it is (`"scene color"`, `"sun shadow map"`), the same for every
    /// allocation of its kind.
    pub label: &'static str,
    pub kind: AllocationKind,
    /// Its bytes at the size asked for (mipmaps, layers and samples
    /// included), without the driver's padding.
    pub bytes: u64,
    /// A texture's width, height and layers (or depth).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[u32; 3]>,
    /// A texture's mip levels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mips: Option<u32>,
    /// A texture's samples per pixel (more than 1: multisampled).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub samples: Option<u32>,
    /// A texture's format, as wgpu names it (`"Rgba16Float"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// What a buffer is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<BufferUsage>,
}

/// What a [`GpuAllocation`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[doc(hidden)]
pub enum AllocationKind {
    Texture,
    Buffer,
    /// Memory counted by its size: a shared arena, a query set.
    Other,
}

/// What a buffer is mainly for, from its wgpu usage flags: the first that
/// applies of staging (mapped for reading or writing), index, vertex,
/// indirect (draw or dispatch arguments), storage, uniform, query (timestamp
/// resolves), and copy (only copied to and from).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[doc(hidden)]
pub enum BufferUsage {
    Staging,
    Index,
    Vertex,
    Indirect,
    Storage,
    Uniform,
    Query,
    Copy,
}

impl BufferUsage {
    /// Every usage, in the order reports print them.
    pub const ALL: [Self; 8] = [
        Self::Uniform,
        Self::Storage,
        Self::Vertex,
        Self::Index,
        Self::Indirect,
        Self::Staging,
        Self::Query,
        Self::Copy,
    ];

    pub fn of(usage: wgpu::BufferUsages) -> Self {
        use wgpu::BufferUsages as U;
        if usage.intersects(U::MAP_READ | U::MAP_WRITE) {
            Self::Staging
        } else if usage.contains(U::INDEX) {
            Self::Index
        } else if usage.contains(U::VERTEX) {
            Self::Vertex
        } else if usage.contains(U::INDIRECT) {
            Self::Indirect
        } else if usage.contains(U::STORAGE) {
            Self::Storage
        } else if usage.contains(U::UNIFORM) {
            Self::Uniform
        } else if usage.contains(U::QUERY_RESOLVE) {
            Self::Query
        } else {
            Self::Copy
        }
    }

    /// Its name, as reports print it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Staging => "staging",
            Self::Index => "index",
            Self::Vertex => "vertex",
            Self::Indirect => "indirect",
            Self::Storage => "storage",
            Self::Uniform => "uniform",
            Self::Query => "query",
            Self::Copy => "copy",
        }
    }
}

/// `perf.get`'s `render_inspector.gpu_allocations` from a listing,
/// largest first: how many there are, the `limit` largest, the bytes of
/// the rest, and the buffers' bytes by [`BufferUsage`] (all of them, listed
/// or not).
#[doc(hidden)]
pub fn allocations_json(list: &[GpuAllocation], limit: usize) -> serde_json::Value {
    let listed = limit.min(list.len());
    let by_usage: serde_json::Map<String, serde_json::Value> = BufferUsage::ALL
        .iter()
        .map(|&u| {
            let bytes: u64 = list.iter().filter(|a| a.usage == Some(u)).map(|a| a.bytes).sum();
            (u.name().into(), serde_json::json!(bytes))
        })
        .collect();
    serde_json::json!({
        "count": list.len(),
        "listed": listed,
        "unlisted_bytes": list[listed..].iter().map(|a| a.bytes).sum::<u64>(),
        "buffer_bytes_by_usage": by_usage,
        "entries": &list[..listed],
    })
}

/// The platform's own figure for the memory `device` holds, or why there
/// is none (see [`GpuMemory::adapter_bytes`]).
#[doc(hidden)]
pub fn adapter_bytes(device: &wgpu::Device) -> (Option<u64>, &'static str) {
    if let Some(report) = device.generate_allocator_report() {
        return (
            Some(report.total_allocated_bytes),
            "the backend's allocator (wgpu's allocation report): the bytes of its live allocations",
        );
    }
    #[cfg(target_vendor = "apple")]
    if let Some(bytes) = metal_allocated_bytes(device) {
        return (
            Some(bytes),
            "Metal: the device's currentAllocatedSize, everything this process allocated on the GPU",
        );
    }
    (
        None,
        "this backend doesn't report its allocations (OpenGL, and WebGPU or WebGL in a browser)",
    )
}

/// What the system says about the GPU's own memory for this process
/// (see [`VideoMemory`](super::report::VideoMemory)): DXGI on Windows, for
/// whichever backend wgpu runs on; Metal's working set on Apple platforms;
/// `VK_EXT_memory_budget` on the Vulkan backend (on Windows when DXGI
/// doesn't know the adapter); else `None`.
#[doc(hidden)]
pub fn video_memory(device: &wgpu::Device, info: &wgpu::AdapterInfo) -> Option<super::report::VideoMemory> {
    let _ = (device, info);
    #[cfg(windows)]
    if let Some(memory) = dxgi_video_memory(info.vendor, info.device) {
        return Some(super::report::VideoMemory {
            shared: shares_system_memory(info.device_type),
            ..memory
        });
    }
    #[cfg(target_vendor = "apple")]
    if info.backend == wgpu::Backend::Metal {
        return metal_video_memory(device);
    }
    #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd"))]
    if info.backend == wgpu::Backend::Vulkan {
        return vulkan_video_memory(device, shares_system_memory(info.device_type));
    }
    None
}

/// Whether an adapter of this type draws in the computer's own memory:
/// an integrated GPU, or a software renderer running on the CPU (lavapipe,
/// SwiftShader, WARP), whose "video memory" is the system's.
#[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd"))]
fn shares_system_memory(device_type: wgpu::DeviceType) -> bool {
    matches!(device_type, wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu)
}

/// `QueryVideoMemoryInfo` (the local segment: the GPU's own memory) of the
/// DXGI adapter with PCI ids `vendor` and `device`, the one wgpu draws on.
#[cfg(windows)]
fn dxgi_video_memory(vendor: u32, device: u32) -> Option<super::report::VideoMemory> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory1,
    };
    use windows::core::Interface as _;
    // SAFETY: a factory and adapters of our own, released when dropped;
    // each call writes only the description or info struct passed to it,
    // and nothing wgpu keeps track of is touched.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        // Ends with DXGI_ERROR_NOT_FOUND past the last adapter.
        for index in 0.. {
            let adapter = factory.EnumAdapters1(index).ok()?;
            let desc = adapter.GetDesc1().ok()?;
            if desc.VendorId != vendor || desc.DeviceId != device {
                continue;
            }
            let adapter: IDXGIAdapter3 = adapter.cast().ok()?;
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
                .ok()?;
            return Some(super::report::VideoMemory {
                total: desc.DedicatedVideoMemory as u64,
                budget: info.Budget,
                used: info.CurrentUsage,
                // The caller knows from wgpu whether the adapter is integrated.
                shared: false,
            });
        }
        None
    }
}

/// Metal's `currentAllocatedSize` for `device`, on the Metal backend.
#[cfg(target_vendor = "apple")]
fn metal_allocated_bytes(device: &wgpu::Device) -> Option<u64> {
    use objc2_metal::MTLDevice as _;
    // SAFETY: only reads a property of the Metal device behind wgpu's; the
    // guard is dropped before wgpu is used again, and nothing of wgpu's
    // state is touched.
    unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Metal>()?;
        Some(hal.raw_device().currentAllocatedSize() as u64)
    }
}

/// The figures of a Metal device as [`metal_video_memory`] reads them.
#[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MetalFigures {
    /// `recommendedMaxWorkingSetSize`.
    working_set: u64,
    /// `currentAllocatedSize`.
    allocated: u64,
    /// `hasUnifiedMemory`.
    unified: bool,
    /// The computer's memory (`hw.memsize`), where it is known.
    system_memory: Option<u64>,
}

/// [`VideoMemory`](super::report::VideoMemory) from a Metal device's figures.
/// The budget is the recommended working set, beyond which Metal says the
/// device is likely overcommitted, and `used` what the device has allocated.
/// With unified memory there is no card to measure: `total` is the
/// computer's memory (never less than the budget) and `shared` is set.
/// Metal has no call for a discrete card's size, so `total` is then the
/// working set too.
#[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
fn metal_video_memory_from(f: MetalFigures) -> super::report::VideoMemory {
    let total = match (f.unified, f.system_memory) {
        (true, Some(system)) => system.max(f.working_set),
        _ => f.working_set,
    };
    super::report::VideoMemory {
        total,
        budget: f.working_set,
        used: f.allocated,
        shared: f.unified,
    }
}

/// The Metal device's own figures, on the Metal backend: the recommended
/// working set and the allocated size (the same property
/// [`adapter_bytes`] reads), and whether the memory is unified.
#[cfg(target_vendor = "apple")]
fn metal_video_memory(device: &wgpu::Device) -> Option<super::report::VideoMemory> {
    use objc2_metal::MTLDevice as _;
    // SAFETY: only reads properties of the Metal device behind wgpu's; the
    // guard is dropped before wgpu is used again, and nothing of wgpu's
    // state is touched.
    let (working_set, allocated, unified) = unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Metal>()?;
        let raw = hal.raw_device();
        (
            raw.recommendedMaxWorkingSetSize(),
            raw.currentAllocatedSize() as u64,
            raw.hasUnifiedMemory(),
        )
    };
    if working_set == 0 {
        return None;
    }
    Some(metal_video_memory_from(MetalFigures {
        working_set,
        allocated,
        unified,
        system_memory: physical_memory(),
    }))
}

/// The computer's memory in bytes (`hw.memsize`).
#[cfg(target_vendor = "apple")]
fn physical_memory() -> Option<u64> {
    let mut bytes = 0u64;
    let mut len = std::mem::size_of::<u64>();
    // SAFETY: the name is a NUL-terminated string; `bytes` and `len` are
    // live and `len` is the size of `bytes`, which is all the call writes.
    let status = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&mut bytes as *mut u64).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && len == std::mem::size_of::<u64>() && bytes > 0).then_some(bytes)
}

/// One of a Vulkan device's memory heaps with the figures of
/// `VK_EXT_memory_budget`.
#[cfg_attr(
    not(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd", test)),
    allow(dead_code)
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VulkanHeap {
    size: u64,
    budget: u64,
    usage: u64,
    device_local: bool,
}

/// [`VideoMemory`](super::report::VideoMemory) from a Vulkan device's heaps:
/// the largest device-local one (a driver may list a small second
/// device-local heap that is a window onto the same memory, so adding them
/// would count that twice). `None` when there is none, or when the budget
/// is zero, which is what a driver that doesn't fill the struct in leaves.
/// The budget never exceeds the heap's size.
#[cfg_attr(
    not(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd", test)),
    allow(dead_code)
)]
fn vulkan_video_memory_from(heaps: &[VulkanHeap], shared: bool) -> Option<super::report::VideoMemory> {
    let heap = heaps.iter().filter(|h| h.device_local).max_by_key(|h| h.size)?;
    if heap.size == 0 || heap.budget == 0 {
        return None;
    }
    Some(super::report::VideoMemory {
        total: heap.size,
        budget: heap.budget.min(heap.size),
        used: heap.usage,
        shared,
    })
}

/// `VK_EXT_memory_budget`'s heap budgets and usage of the Vulkan device
/// wgpu opened, as [`VulkanHeap`]s. `None` when the extension isn't
/// enabled on the device (wgpu enables it where the driver has it, except
/// where it keeps it off), because the figures are only valid then.
#[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd"))]
fn vulkan_video_memory(device: &wgpu::Device, shared: bool) -> Option<super::report::VideoMemory> {
    use ash::{ext, khr, vk};
    // SAFETY: only reads the memory properties of the physical device behind
    // wgpu's, through its instance's loaded entry points (the core call on
    // Vulkan 1.1 and later, else the `VK_KHR_get_physical_device_properties2`
    // one, when the instance has that extension); the guard is dropped
    // before wgpu is used again, and nothing of wgpu's state is touched.
    let heaps = unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Vulkan>()?;
        if !hal.enabled_device_extensions().contains(&ext::memory_budget::NAME) {
            return None;
        }
        let shared_instance = hal.shared_instance();
        let instance = shared_instance.raw_instance();
        let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
        let mut props = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
        if shared_instance.instance_api_version() >= vk::API_VERSION_1_1 {
            instance.get_physical_device_memory_properties2(hal.raw_physical_device(), &mut props);
        } else if shared_instance
            .extensions()
            .contains(&khr::get_physical_device_properties2::NAME)
        {
            khr::get_physical_device_properties2::Instance::new(shared_instance.entry(), instance)
                .get_physical_device_memory_properties2(hal.raw_physical_device(), &mut props);
        } else {
            return None;
        }
        let memory = props.memory_properties;
        (0..memory.memory_heap_count as usize)
            .map(|i| VulkanHeap {
                size: memory.memory_heaps[i].size,
                budget: budget.heap_budget[i],
                usage: budget.heap_usage[i],
                device_local: memory.memory_heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL),
            })
            .collect::<Vec<_>>()
    };
    vulkan_video_memory_from(&heaps, shared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn dxgi_reports_the_video_memory_of_a_real_adapter() {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
        // The first adapter DXGI lists (on a machine without a GPU, its
        // software rasterizer), found by its ids as wgpu's would be.
        // SAFETY: a factory of our own; GetDesc1 fills the struct it returns.
        let desc = unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().expect("DXGI");
            factory
                .EnumAdapters1(0)
                .expect("an adapter")
                .GetDesc1()
                .expect("its description")
        };
        let memory = dxgi_video_memory(desc.VendorId, desc.DeviceId).expect("its memory");
        assert_eq!(memory.total, desc.DedicatedVideoMemory as u64);
        assert!(memory.budget > 0, "{memory:?}");
        // No adapter has these ids.
        assert_eq!(dxgi_video_memory(0xFFFF, 0xFFFF), None);
    }

    fn heap(size: u64, budget: u64, usage: u64, device_local: bool) -> VulkanHeap {
        VulkanHeap {
            size,
            budget,
            usage,
            device_local,
        }
    }

    #[test]
    fn a_discrete_cards_budget_comes_from_its_device_local_heap_not_from_system_memory() {
        let heaps = [
            heap(8 << 30, 7 << 30, 2 << 30, true),
            heap(32 << 30, 30 << 30, 1 << 30, false),
        ];
        let m = vulkan_video_memory_from(&heaps, false).unwrap();
        assert_eq!(
            (m.total, m.budget, m.used, m.shared),
            (8 << 30, 7 << 30, 2 << 30, false)
        );
    }

    #[test]
    fn a_second_small_device_local_heap_is_not_counted_twice() {
        // Some drivers list a window onto the same memory (the part the CPU
        // can map) as a second device-local heap.
        let heaps = [
            heap(256 << 20, 200 << 20, 10 << 20, true),
            heap(8 << 30, 7 << 30, 2 << 30, true),
            heap(32 << 30, 30 << 30, 1 << 30, false),
        ];
        let m = vulkan_video_memory_from(&heaps, false).unwrap();
        assert_eq!((m.total, m.budget, m.used), (8 << 30, 7 << 30, 2 << 30));
    }

    #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd"))]
    #[test]
    fn integrated_and_software_adapters_share_the_computers_memory_and_discrete_ones_dont() {
        use super::shares_system_memory;
        assert!(shares_system_memory(wgpu::DeviceType::IntegratedGpu));
        assert!(shares_system_memory(wgpu::DeviceType::Cpu));
        assert!(!shares_system_memory(wgpu::DeviceType::DiscreteGpu));
        assert!(!shares_system_memory(wgpu::DeviceType::VirtualGpu));
        assert!(!shares_system_memory(wgpu::DeviceType::Other));
    }

    #[test]
    fn an_integrated_gpu_is_marked_shared_and_its_budget_never_exceeds_the_heap() {
        // A driver may report a budget past the heap's size.
        let m = vulkan_video_memory_from(&[heap(16 << 30, 20 << 30, 1 << 30, true)], true).unwrap();
        assert!(m.shared);
        assert_eq!((m.total, m.budget), (16 << 30, 16 << 30));
    }

    #[test]
    fn vulkan_gives_nothing_without_a_device_local_heap_or_a_budget() {
        assert_eq!(vulkan_video_memory_from(&[], false), None);
        assert_eq!(
            vulkan_video_memory_from(&[heap(1 << 30, 1 << 30, 0, false)], false),
            None
        );
        // Zeroes are what a driver that ignores the struct leaves.
        assert_eq!(vulkan_video_memory_from(&[heap(1 << 30, 0, 0, true)], false), None);
        assert_eq!(vulkan_video_memory_from(&[heap(0, 0, 0, true)], false), None);
    }

    #[test]
    fn metal_unified_memory_is_the_computers_memory_with_the_working_set_as_budget() {
        let figures = MetalFigures {
            working_set: 18 << 30,
            allocated: 3 << 30,
            unified: true,
            system_memory: Some(24 << 30),
        };
        let m = metal_video_memory_from(figures);
        assert_eq!(
            (m.total, m.budget, m.used, m.shared),
            (24 << 30, 18 << 30, 3 << 30, true)
        );
        // Without the computer's memory, or with less than the working set
        // (it can't be), the total never falls below the budget.
        let m = metal_video_memory_from(MetalFigures {
            system_memory: None,
            ..figures
        });
        assert_eq!((m.total, m.budget), (18 << 30, 18 << 30));
        let m = metal_video_memory_from(MetalFigures {
            system_memory: Some(1 << 30),
            ..figures
        });
        assert_eq!(m.total, 18 << 30);
    }

    #[test]
    fn metal_discrete_memory_has_the_working_set_for_its_size_and_is_not_shared() {
        let m = metal_video_memory_from(MetalFigures {
            working_set: 4 << 30,
            allocated: 1 << 30,
            unified: false,
            system_memory: Some(32 << 30),
        });
        assert_eq!(
            (m.total, m.budget, m.used, m.shared),
            (4 << 30, 4 << 30, 1 << 30, false)
        );
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn the_computers_memory_is_read_from_the_system() {
        let bytes = physical_memory().expect("hw.memsize");
        // No Apple computer that runs this has less than 1 GiB.
        assert!(bytes >= 1 << 30, "{bytes}");
        assert_eq!(bytes % (1 << 20), 0, "a whole number of MiB: {bytes}");
    }

    #[test]
    fn classes_add_up_to_the_total() {
        let mut t = MemoryTally::default();
        t.bytes(MemoryClass::Shadows, "a", 100);
        t.bytes(MemoryClass::FrameTargets, "b", 20);
        t.bytes(MemoryClass::Shadows, "c", 1);
        let m = t.finish();
        assert_eq!((m.shadows, m.frame_targets, m.total), (101, 20, 121));
    }

    #[test]
    fn a_listing_tally_lists_each_allocation_largest_first_and_the_default_none() {
        let mut t = MemoryTally::listing();
        t.bytes(MemoryClass::Meshes, "mesh arena", 20);
        t.bytes(MemoryClass::Shadows, "sun shadow map", 100);
        let (m, list) = t.finish_listed();
        assert_eq!(m.total, 120);
        let labels: Vec<_> = list.iter().map(|a| (a.class, a.label, a.bytes)).collect();
        assert_eq!(
            labels,
            [("shadows", "sun shadow map", 100), ("meshes", "mesh arena", 20)]
        );
        let mut t = MemoryTally::default();
        t.bytes(MemoryClass::Shadows, "sun shadow map", 100);
        assert!(t.finish_listed().1.is_empty());
    }

    #[test]
    fn the_json_lists_the_largest_and_sums_the_rest() {
        let mut t = MemoryTally::listing();
        for (label, bytes) in [("a", 5), ("b", 30), ("c", 10)] {
            t.bytes(MemoryClass::Other, label, bytes);
        }
        let v = allocations_json(&t.finish_listed().1, 2);
        assert_eq!((v["count"].as_u64(), v["listed"].as_u64()), (Some(3), Some(2)));
        assert_eq!(v["unlisted_bytes"], 5);
        assert_eq!(v["entries"][0]["label"], "b");
        assert_eq!(v["entries"][0]["kind"], "other");
        assert_eq!(v["entries"][1]["bytes"], 10);
        assert_eq!(v["buffer_bytes_by_usage"]["uniform"], 0);
        assert!(v["entries"][0].get("format").is_none(), "no texture fields: {v}");
    }

    #[test]
    fn buffers_are_named_by_their_main_usage() {
        use wgpu::BufferUsages as U;
        for (usage, want) in [
            (U::UNIFORM | U::COPY_DST, BufferUsage::Uniform),
            (U::STORAGE | U::INDIRECT, BufferUsage::Indirect),
            (U::STORAGE | U::COPY_SRC, BufferUsage::Storage),
            (U::VERTEX | U::STORAGE, BufferUsage::Vertex),
            (U::INDEX | U::COPY_DST, BufferUsage::Index),
            (U::MAP_READ | U::COPY_DST, BufferUsage::Staging),
            (U::QUERY_RESOLVE | U::COPY_SRC, BufferUsage::Query),
            (U::COPY_SRC | U::COPY_DST, BufferUsage::Copy),
        ] {
            assert_eq!(BufferUsage::of(usage), want, "{usage:?}");
        }
    }
}
