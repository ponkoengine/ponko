//! The Direct3D 12 shader cache: pipelines built from bytecode the engine
//! compiled once and kept, instead of wgpu compiling every shader again
//! on every launch.
//!
//! wgpu 30's Direct3D 12 back end turns each pipeline stage into HLSL
//! (naga) and compiles it with DXC when the pipeline is made. It keeps
//! the bytecode only in memory, for at most a couple of hundred shaders,
//! and `wgpu::PipelineCache` is Vulkan's alone, so a game with a thousand
//! pipelines spends minutes of CPU in DXC on every start. wgpu's
//! maintainers point at precompiled (passthrough) shaders for this rather
//! than a cache inside wgpu.
//!
//! So on Direct3D 12 the engine makes the stage's HLSL itself, the same
//! HLSL wgpu would make: the same naga, the module parsed and validated
//! as wgpu-core does, and the binding options wgpu-hal gives the layout's
//! root signature ([`layout`]). It compiles it with the same DXC and
//! arguments ([`dxc`]), keeps the bytecode by the hash of all of that
//! ([`store`]), and builds the pipeline from it with
//! `create_shader_module_passthrough` (feature `PASSTHROUGH_SHADERS`).
//! The root signature is still wgpu's, made from the same layout. The
//! store is saved where the game keeps its pipeline cache
//! (`Graphics::open_pipeline_cache`), so the next launch compiles nothing
//! it already has. wgpu-core skips its shader checks (bindings against
//! the layout, stage inputs and outputs) for bytecode, so the engine makes
//! them first ([`check`]): a pipeline that fails them goes to wgpu, which
//! reports the error as it always did.
//!
//! Anything this can't do takes wgpu's own path, unchanged: no DXC (FXC),
//! a layout derived from the shader (`layout: None`), a layout the engine
//! didn't make through [`crate::render::shader_code`], mesh shaders, a
//! shader naga or DXC refuses (wgpu then reports it as before), or a
//! pipeline the GPU refuses (caught in an error scope; its bytecode is
//! forgotten). `PONKO_DX12_SHADER_CACHE=0` turns it off; `=log` prints
//! what it did when the cache is saved.

mod check;
mod dxc;
#[doc(hidden)]
pub mod layout;
mod store;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use wgpu::naga;
use wgpu::naga::back::hlsl;

use self::layout::LayoutDesc;
use self::store::Store;

/// How many layouts and bind group layouts a device's cache remembers;
/// past that it starts again (the forgotten ones build through wgpu).
const MAX_LAYOUTS: usize = 4096;

/// A device's Direct3D 12 shader cache.
#[doc(hidden)]
pub struct Dx12Shaders {
    device: wgpu::Device,
    /// The address of wgpu-hal's device behind `device`: its identity.
    raw: usize,
    dxc: &'static dxc::Dxc,
    store: Arc<Store>,
    shader_model: hlsl::ShaderModel,
    debug: bool,
    sixteen_bit: bool,
    features: wgpu::Features,
    downlevel: wgpu::DownlevelFlags,
    limits: wgpu::Limits,
    /// The file name for this adapter in a cache folder.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    file_name: String,
    bind_group_layouts: Mutex<HashMap<wgpu::BindGroupLayout, Arc<[wgpu::BindGroupLayoutEntry]>>>,
    layouts: Mutex<HashMap<wgpu::PipelineLayout, Arc<Layout>>>,
    /// The code of the live modules made with `ShaderCode::new`.
    modules: Mutex<HashMap<wgpu::ShaderModule, Weak<ModuleSource>>>,
    passthrough: AtomicU64,
    fallback: AtomicU64,
}

/// A stage ready to compile: its HLSL, entry point in it, profile, the
/// module's label (DXC's file name) and the key of all of it.
struct Prepared {
    key: u128,
    code: String,
    entry: String,
    profile: String,
    name: Option<String>,
}

/// A pipeline layout's parts and its HLSL binding options.
struct Layout {
    options: hlsl::Options,
    /// Its bind groups' entries, for the checks wgpu skips for bytecode.
    groups: Vec<Option<Arc<[wgpu::BindGroupLayoutEntry]>>>,
}

/// A WGSL module the engine may build Direct3D 12 pipelines of: its code,
/// parsed on first use.
pub(crate) struct ModuleSource {
    pub label: Option<String>,
    pub wgsl: Cow<'static, str>,
    pub shaders: Arc<Dx12Shaders>,
    parsed: OnceLock<Option<(naga::Module, naga::valid::ModuleInfo)>>,
    interface: OnceLock<Option<wgpu::wgc::validation::Interface>>,
}

impl ModuleSource {
    pub fn new(shaders: Arc<Dx12Shaders>, label: Option<&str>, wgsl: Cow<'static, str>) -> Self {
        Self {
            label: label.map(str::to_owned),
            wgsl,
            shaders,
            parsed: OnceLock::new(),
            interface: OnceLock::new(),
        }
    }

    /// The module as wgpu-core makes it (`Device::create_shader_module`):
    /// parsed with the device's capabilities, validated with every check.
    fn parsed(&self) -> Option<&(naga::Module, naga::valid::ModuleInfo)> {
        self.parsed
            .get_or_init(|| {
                let s = &self.shaders;
                let mut options = naga::front::wgsl::Options::new();
                options.capabilities = wgpu_naga_bridge::features_to_naga_capabilities(s.features, s.downlevel);
                let module = naga::front::wgsl::Frontend::new_with_options(options)
                    .parse(&self.wgsl)
                    .ok()?;
                let info =
                    wgpu_naga_bridge::create_validator(s.features, s.downlevel, naga::valid::ValidationFlags::all())
                        .validate(&module)
                        .ok()?;
                Some((module, info))
            })
            .as_ref()
    }

    /// The stage `entry` of it for [`check`], with wgpu-core's interface
    /// of the module.
    fn checked<'a>(&'a self, entry: &'a str) -> Option<check::Stage<'a>> {
        let (module, info) = self.parsed()?;
        let interface = self
            .interface
            .get_or_init(|| {
                Some(wgpu::wgc::validation::Interface::new(
                    module,
                    info,
                    self.shaders.limits.clone(),
                ))
            })
            .as_ref()?;
        Some(check::Stage {
            module,
            info,
            interface,
            entry,
        })
    }

    /// The entry point `name` of `stage`, or the module's only one.
    fn entry<'a>(&'a self, stage: naga::ShaderStage, name: Option<&'a str>) -> Option<&'a str> {
        if let Some(name) = name {
            return Some(name);
        }
        let (module, _) = self.parsed()?;
        let mut of_stage = module.entry_points.iter().filter(|e| e.stage == stage);
        let only = of_stage.next()?;
        of_stage.next().is_none().then_some(only.name.as_str())
    }
}

/// The live caches, by device; owners keep them alive (see [`Dx12Shaders::open`]).
static REGISTRY: Mutex<Vec<Weak<Dx12Shaders>>> = Mutex::new(Vec::new());
/// How many caches were opened and not yet dropped: lookups skip the lock at 0.
static LIVE: AtomicUsize = AtomicUsize::new(0);

impl Drop for Dx12Shaders {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Whether the cache is turned off (`PONKO_DX12_SHADER_CACHE=0`).
fn turned_off() -> bool {
    std::env::var("PONKO_DX12_SHADER_CACHE").is_ok_and(|v| v.trim() == "0")
}

fn logging() -> bool {
    std::env::var("PONKO_DX12_SHADER_CACHE").is_ok_and(|v| v.trim() == "log")
}

/// The stores by setup: shared by the devices of one process with the
/// same compiler, adapter and switches (the render tests open many).
fn store_for(salt: u128) -> Arc<Store> {
    static STORES: Mutex<Vec<Arc<Store>>> = Mutex::new(Vec::new());
    let mut stores = STORES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(store) = stores.iter().find(|s| s.salt == salt) {
        return store.clone();
    }
    let store = Arc::new(Store::new(salt));
    stores.push(store.clone());
    store
}

impl Dx12Shaders {
    /// Opens the cache for `device` (made on `adapter`) and makes it the
    /// one [`Self::of`] finds for it while the returned `Arc` is held: the
    /// device's owner keeps it, beside the device. `None` off Direct3D 12,
    /// without `PASSTHROUGH_SHADERS`, without DXC, or when turned off.
    pub fn open(adapter: &wgpu::Adapter, device: &wgpu::Device) -> Option<Arc<Self>> {
        let info = adapter.get_info();
        if info.backend != wgpu::Backend::Dx12
            || !device.features().contains(wgpu::Features::PASSTHROUGH_SHADERS)
            || turned_off()
        {
            return None;
        }
        let dxc = dxc::get()?;
        let shader_model = shader_model(device, dxc)?;
        let debug = wgpu::InstanceFlags::from_env_or_default().contains(wgpu::InstanceFlags::DEBUG);
        let features = device.features();
        let sixteen_bit = features.intersects(wgpu::Features::SHADER_F16 | wgpu::Features::SHADER_I16);
        let setup = format!(
            "format 1|ponko {}|dxc {:?} {:?}|{}|debug {debug}|16-bit {sixteen_bit}|{:04x}:{:04x}|{}|{}",
            env!("CARGO_PKG_VERSION"),
            dxc.version,
            dxc.file_version,
            shader_model.to_str(),
            info.vendor,
            info.device,
            info.driver,
            info.driver_info,
        );
        let raw = raw_device(device)?;
        let shaders = Arc::new(Self {
            device: device.clone(),
            raw,
            dxc,
            store: store_for(xxhash_rust::xxh3::xxh3_128(setup.as_bytes())),
            shader_model,
            debug,
            sixteen_bit,
            features,
            downlevel: adapter.get_downlevel_capabilities().flags,
            limits: device.limits(),
            file_name: format!("d3d12-shaders-{:04x}-{:04x}.bin", info.vendor, info.device),
            bind_group_layouts: Mutex::default(),
            layouts: Mutex::default(),
            modules: Mutex::default(),
            passthrough: AtomicU64::new(0),
            fallback: AtomicU64::new(0),
        });
        LIVE.fetch_add(1, Ordering::Relaxed);
        let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        registry.retain(|s| s.strong_count() > 0);
        registry.push(Arc::downgrade(&shaders));
        if logging() {
            ponko_base::say!(
                Info,
                "Direct3D 12 shader cache opened for device {raw:#x} (shader model {}, {} shaders held)",
                shader_model.to_str(),
                shaders.store.len()
            );
        }
        Some(shaders)
    }

    /// The cache opened for `device`, if any.
    pub fn of(device: &wgpu::Device) -> Option<Arc<Self>> {
        if LIVE.load(Ordering::Relaxed) == 0 {
            return None;
        }
        let registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        // Not by `wgpu::Device` equality: that compares wgpu-core ids, which
        // repeat across instances (every test opens its own). The Direct3D 12
        // hal device behind it is unique while the cache (holding it) lives.
        let raw = raw_device(device)?;
        registry.iter().filter_map(Weak::upgrade).find(|s| s.raw == raw)
    }

    /// Loads the cache file in `dir` and saves there from now on.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub fn open_dir(&self, dir: &std::path::Path) -> crate::render::PipelineDiskCache {
        match self.store.open(&dir.join(&self.file_name)) {
            Some(bytes) => crate::render::PipelineDiskCache::Loaded(bytes),
            None => crate::render::PipelineDiskCache::Empty,
        }
    }

    /// Writes the cache to the folder given to [`Self::open_dir`].
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub fn save(&self) -> std::io::Result<usize> {
        let written = self.store.save();
        if logging() {
            let s = &self.store.stats;
            ponko_base::say!(
                Info,
                "Direct3D 12 shader cache: {} pipelines from cached bytecode, {} through wgpu; {} shaders compiled in {:.0} ms of CPU, {} from the cache, {} refused; {} held; saved {:?} bytes",
                self.passthrough.load(Ordering::Relaxed),
                self.fallback.load(Ordering::Relaxed),
                s.compiles.load(Ordering::Relaxed),
                s.compile_ns.load(Ordering::Relaxed) as f64 / 1e6,
                s.hits.load(Ordering::Relaxed),
                s.failures.load(Ordering::Relaxed),
                self.store.len(),
                written.as_ref().ok(),
            );
        }
        written
    }

    /// Remembers a module's code while its `ShaderCode` lives.
    pub(crate) fn module_made(&self, module: &wgpu::ShaderModule, source: &Arc<ModuleSource>) {
        self.modules
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(module.clone(), Arc::downgrade(source));
    }

    /// Forgets a module whose `ShaderCode` is gone.
    pub fn module_dropped(&self, module: &wgpu::ShaderModule) {
        self.modules
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(module);
    }

    fn source(&self, module: &wgpu::ShaderModule) -> Option<Arc<ModuleSource>> {
        self.modules
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(module)?
            .upgrade()
    }

    /// Remembers a bind group layout's entries.
    pub fn bind_group_layout_made(&self, layout: &wgpu::BindGroupLayout, entries: &[wgpu::BindGroupLayoutEntry]) {
        let mut known = self.bind_group_layouts.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= MAX_LAYOUTS {
            known.clear();
        }
        known.insert(layout.clone(), layout::sorted_entries(entries));
    }

    /// Remembers a pipeline layout made of known bind group layouts.
    pub fn pipeline_layout_made(&self, layout: &wgpu::PipelineLayout, desc: &wgpu::PipelineLayoutDescriptor<'_>) {
        let groups = {
            let known = self.bind_group_layouts.lock().unwrap_or_else(PoisonError::into_inner);
            let groups: Option<Vec<_>> = desc
                .bind_group_layouts
                .iter()
                .map(|g| match g {
                    Some(g) => known.get(*g).cloned().map(Some),
                    None => Some(None),
                })
                .collect();
            match groups {
                Some(groups) => groups,
                None => return,
            }
        };
        let desc = LayoutDesc {
            groups,
            immediate_size: desc.immediate_size,
        };
        let options = layout::options(&desc, self.shader_model, &self.limits);
        let groups = desc.groups;
        let mut known = self.layouts.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= MAX_LAYOUTS {
            known.clear();
        }
        known.insert(layout.clone(), Arc::new(Layout { options, groups }));
    }

    fn layout(&self, layout: Option<&wgpu::PipelineLayout>) -> Option<Arc<Layout>> {
        self.layouts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(layout?)
            .cloned()
    }

    /// One stage's bytecode and its key: from the store, or compiled now.
    #[allow(clippy::too_many_arguments)]
    fn stage(
        &self,
        source: &ModuleSource,
        stage: naga::ShaderStage,
        entry: &str,
        compilation: &wgpu::PipelineCompilationOptions<'_>,
        fragment: Option<(&ModuleSource, &str)>,
        layout: &Layout,
    ) -> Option<(u128, Arc<[u8]>, String)> {
        let prepared = self.prepare(source, stage, entry, compilation, fragment, layout)?;
        let bytes = self.compile(&prepared)?;
        Some((prepared.key, bytes, prepared.code))
    }

    /// One stage's HLSL, DXC arguments and key, before compiling.
    fn prepare(
        &self,
        source: &ModuleSource,
        stage: naga::ShaderStage,
        entry: &str,
        compilation: &wgpu::PipelineCompilationOptions<'_>,
        fragment: Option<(&ModuleSource, &str)>,
        layout: &Layout,
    ) -> Option<Prepared> {
        let (code, entry) = self.hlsl(source, stage, entry, compilation, fragment, layout)?;
        let profile = format!(
            "{}_{}",
            hlsl::shader_stage_to_hlsl_str(stage),
            self.shader_model.to_str()
        );
        let mut prepared = Prepared {
            key: 0,
            code,
            entry,
            profile,
            name: source.label.clone(),
        };
        let mut hasher = xxhash_rust::xxh3::Xxh3::new();
        hasher.update(prepared.code.as_bytes());
        for arg in self.args(&prepared).strings() {
            hasher.update(&[0]);
            hasher.update(arg.as_bytes());
        }
        prepared.key = hasher.digest128();
        Some(prepared)
    }

    fn args<'a>(&self, prepared: &'a Prepared) -> dxc::CompileArgs<'a> {
        dxc::CompileArgs {
            name: prepared.name.as_deref(),
            entry: &prepared.entry,
            profile: &prepared.profile,
            debug: self.debug,
            sixteen_bit: self.sixteen_bit,
        }
    }

    /// A prepared stage's bytecode: from the store, or compiled now.
    fn compile(&self, prepared: &Prepared) -> Option<Arc<[u8]>> {
        self.store.get_or_compile(prepared.key, || {
            self.dxc.compile(&prepared.code, &self.args(prepared)).ok()
        })
    }

    /// The HLSL wgpu-hal makes for this stage (`dx12::Device::load_shader`)
    /// and its entry point's name in it.
    fn hlsl(
        &self,
        source: &ModuleSource,
        stage: naga::ShaderStage,
        entry: &str,
        compilation: &wgpu::PipelineCompilationOptions<'_>,
        fragment: Option<(&ModuleSource, &str)>,
        layout: &Layout,
    ) -> Option<(String, String)> {
        let (module, info) = source.parsed()?;
        let fragment = match fragment {
            Some((fs, name)) => Some(hlsl::FragmentEntryPoint::new(&fs.parsed()?.0, name)?),
            None => None,
        };
        let mut constants = naga::back::PipelineConstants::default();
        for &(name, value) in compilation.constants {
            constants.insert(name.to_owned(), value);
        }
        let (module, info) =
            naga::back::pipeline_constants::process_overrides(module, info, Some((stage, entry)), &constants).ok()?;
        let mut zeroed;
        let options = if compilation.zero_initialize_workgroup_memory {
            &layout.options
        } else {
            zeroed = layout.options.clone();
            zeroed.zero_initialize_workgroup_memory = false;
            &zeroed
        };
        let pipeline_options = hlsl::PipelineOptions {
            entry_point: Some((stage, entry.to_owned())),
        };
        let mut code = String::new();
        let mut writer = hlsl::Writer::new(&mut code, options, &pipeline_options);
        let mut reflection = writer.write(&module, &info, fragment.as_ref()).ok()?;
        drop(writer);
        if reflection.entry_point_names.len() != 1 {
            return None;
        }
        let name = reflection.entry_point_names.pop()?.ok()?;
        Some((code, name))
    }

    /// A shader module of bytecode for one entry point.
    fn module(&self, label: Option<&str>, entry: &str, bytes: &[u8]) -> wgpu::ShaderModule {
        let desc = wgpu::ShaderModuleDescriptorPassthrough {
            label,
            entry_points: Cow::Owned(vec![wgpu::PassthroughShaderEntryPoint {
                name: Cow::Owned(entry.to_owned()),
                workgroup_size: (0, 0, 0),
            }]),
            dxil: Some(Cow::Borrowed(bytes)),
            ..Default::default()
        };
        // SAFETY: the bytecode is DXC's compile of the HLSL wgpu itself would
        // compile for this stage and layout (same naga, options and DXC), so
        // its bindings match the root signature wgpu makes for the layout.
        // Bytecode from the cache file passed its checksum; the GPU checks
        // the bytecode's own hash when the pipeline is made, and a refused
        // pipeline is caught by the caller's error scope.
        unsafe { self.device.create_shader_module_passthrough(desc) }
    }

    /// `desc` built from cached bytecode; `None` to build it through wgpu.
    pub fn render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor<'_>) -> Option<wgpu::RenderPipeline> {
        let made = (|| {
            let vertex = self.source(desc.vertex.module)?;
            let fragment = match &desc.fragment {
                Some(state) => Some(self.source(state.module)?),
                None => None,
            };
            self.try_render_pipeline(desc, &vertex, fragment.as_deref())
        })();
        let counter = if made.is_some() {
            &self.passthrough
        } else {
            &self.fallback
        };
        counter.fetch_add(1, Ordering::Relaxed);
        made
    }

    fn try_render_pipeline(
        &self,
        desc: &wgpu::RenderPipelineDescriptor<'_>,
        vertex: &ModuleSource,
        fragment: Option<&ModuleSource>,
    ) -> Option<wgpu::RenderPipeline> {
        let layout = self.layout(desc.layout)?;
        let vs_entry = vertex.entry(naga::ShaderStage::Vertex, desc.vertex.entry_point)?;
        let fs = match (&desc.fragment, fragment) {
            (Some(state), Some(source)) => Some((
                state,
                source,
                source.entry(naga::ShaderStage::Fragment, state.entry_point)?,
            )),
            (None, _) => None,
            (Some(_), None) => return None,
        };
        let fs_checked = match fs {
            Some((_, source, entry)) => Some(source.checked(entry)?),
            None => None,
        };
        if !check::render(
            desc,
            &vertex.checked(vs_entry)?,
            fs_checked.as_ref(),
            &layout.groups,
            &self.limits,
        ) {
            return None;
        }
        let vs = self.prepare(
            vertex,
            naga::ShaderStage::Vertex,
            vs_entry,
            &desc.vertex.compilation_options,
            fs.map(|(_, source, entry)| (source, entry)),
            &layout,
        )?;
        let fs_prepared = match fs {
            Some((state, source, entry)) => Some(self.prepare(
                source,
                naga::ShaderStage::Fragment,
                entry,
                &state.compilation_options,
                None,
                &layout,
            )?),
            None => None,
        };
        // Both stages to compile (a first launch): at once, on this thread
        // and one more, as each takes DXC up to a second or so.
        let (vs_bytes, fs_bytes) = match &fs_prepared {
            Some(fsp) if !self.store.holds(vs.key) && !self.store.holds(fsp.key) => std::thread::scope(|scope| {
                let fragment = scope.spawn(|| self.compile(fsp));
                let vertex = self.compile(&vs);
                (vertex, fragment.join().ok().flatten())
            }),
            Some(fsp) => (self.compile(&vs), self.compile(fsp)),
            None => (self.compile(&vs), None),
        };
        let vs_code = vs_bytes?;
        let (vs_key, vs_hlsl) = (vs.key, vs.code);
        let fs_code = match fs_prepared {
            Some(p) => Some((p.key, fs_bytes?, p.code)),
            None => None,
        };
        let vs_module = self.module(desc.label, vs_entry, &vs_code);
        let fs_module = fs
            .zip(fs_code.as_ref())
            .map(|((_, _, entry), (_, code, _))| self.module(desc.label, entry, code));
        let fragment_state = match (&desc.fragment, &fs_module, fs) {
            (Some(state), Some(module), Some((_, _, entry))) => Some(wgpu::FragmentState {
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: state.targets,
            }),
            _ => None,
        };
        let passthrough = wgpu::RenderPipelineDescriptor {
            label: desc.label,
            layout: desc.layout,
            vertex: wgpu::VertexState {
                module: &vs_module,
                entry_point: Some(vs_entry),
                compilation_options: Default::default(),
                buffers: desc.vertex.buffers,
            },
            primitive: desc.primitive,
            depth_stencil: desc.depth_stencil.clone(),
            multisample: desc.multisample,
            fragment: fragment_state,
            multiview_mask: desc.multiview_mask,
            cache: desc.cache,
        };
        #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
        verify::compare(
            &[Some(vs_hlsl.as_str()), fs_code.as_ref().map(|(_, _, h)| h.as_str())],
            || drop(self.device.create_render_pipeline(desc)),
        );
        #[cfg(not(all(any(test, feature = "test-support"), feature = "3d")))]
        let _ = vs_hlsl;
        let keys = [Some(vs_key), fs_code.as_ref().map(|(k, _, _)| *k)];
        self.guarded(&keys, || self.device.create_render_pipeline(&passthrough))
    }

    /// `desc` built from cached bytecode; `None` to build it through wgpu.
    pub fn compute_pipeline(&self, desc: &wgpu::ComputePipelineDescriptor<'_>) -> Option<wgpu::ComputePipeline> {
        let made = (|| {
            let source = self.source(desc.module)?;
            let source = &*source;
            let layout = self.layout(desc.layout)?;
            let entry = source.entry(naga::ShaderStage::Compute, desc.entry_point)?;
            if !check::compute(&source.checked(entry)?, &layout.groups, &self.limits) {
                return None;
            }
            let (key, code, hlsl) = self.stage(
                source,
                naga::ShaderStage::Compute,
                entry,
                &desc.compilation_options,
                None,
                &layout,
            )?;
            #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
            verify::compare(&[Some(hlsl.as_str())], || {
                drop(self.device.create_compute_pipeline(desc))
            });
            #[cfg(not(all(any(test, feature = "test-support"), feature = "3d")))]
            let _ = hlsl;
            let module = self.module(desc.label, entry, &code);
            let passthrough = wgpu::ComputePipelineDescriptor {
                label: desc.label,
                layout: desc.layout,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: desc.cache,
            };
            self.guarded(&[Some(key)], || self.device.create_compute_pipeline(&passthrough))
        })();
        let counter = if made.is_some() {
            &self.passthrough
        } else {
            &self.fallback
        };
        counter.fetch_add(1, Ordering::Relaxed);
        made
    }

    /// Runs `make` in its own error scopes: `None` (and the bytecode
    /// forgotten) when the GPU refused what it made.
    fn guarded<T>(&self, keys: &[Option<u128>], make: impl FnOnce() -> T) -> Option<T> {
        let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let internal = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let made = make();
        let internal = pollster::block_on(internal.pop());
        let validation = pollster::block_on(validation.pop());
        if internal.is_none() && validation.is_none() {
            return Some(made);
        }
        if logging() {
            ponko_base::say!(
                Info,
                "Direct3D 12 shader cache: the GPU refused a pipeline of cached bytecode ({}); building it through wgpu",
                validation.or(internal).map(|e| e.to_string()).unwrap_or_default()
            );
        }
        for key in keys.iter().flatten() {
            self.store.forget(*key);
        }
        None
    }
}

/// The shader model wgpu-hal uses on `device`: the highest the device
/// supports, at most what DXC compiles (or `WGPU_DX12_FORCE_SHADER_MODEL`'s).
fn shader_model(device: &wgpu::Device, dxc: &dxc::Dxc) -> Option<hlsl::ShaderModel> {
    use windows::Win32::Graphics::Direct3D12 as d3d12;
    let models = [
        (d3d12::D3D_SHADER_MODEL_6_9, hlsl::ShaderModel::V6_9),
        (d3d12::D3D_SHADER_MODEL_6_8, hlsl::ShaderModel::V6_8),
        (d3d12::D3D_SHADER_MODEL_6_7, hlsl::ShaderModel::V6_7),
        (d3d12::D3D_SHADER_MODEL_6_6, hlsl::ShaderModel::V6_6),
        (d3d12::D3D_SHADER_MODEL_6_5, hlsl::ShaderModel::V6_5),
        (d3d12::D3D_SHADER_MODEL_6_4, hlsl::ShaderModel::V6_4),
        (d3d12::D3D_SHADER_MODEL_6_3, hlsl::ShaderModel::V6_3),
        (d3d12::D3D_SHADER_MODEL_6_2, hlsl::ShaderModel::V6_2),
        (d3d12::D3D_SHADER_MODEL_6_1, hlsl::ShaderModel::V6_1),
        (d3d12::D3D_SHADER_MODEL_6_0, hlsl::ShaderModel::V6_0),
    ];
    // SAFETY: only queries the device behind wgpu's, which `device` keeps alive.
    let device_model = unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Dx12>()?;
        let raw = hal.raw_device();
        let mut found = None;
        for (asked, _) in models {
            let mut data = d3d12::D3D12_FEATURE_DATA_SHADER_MODEL {
                HighestShaderModel: asked,
            };
            if raw
                .CheckFeatureSupport(
                    d3d12::D3D12_FEATURE_SHADER_MODEL,
                    <*mut _>::cast(&mut data),
                    size_of_val(&data) as u32,
                )
                .is_ok()
            {
                found = models
                    .iter()
                    .find(|(m, _)| *m == data.HighestShaderModel)
                    .map(|(_, sm)| *sm);
                break;
            }
        }
        found?
    };
    let compiler_model = crate::render::dx12_compiler::backend_options()
        .dx12
        .force_shader_model
        .get()
        .unwrap_or_else(|| wgpu::DxcShaderModel::from_dxc_version(dxc.version.0, dxc.version.1));
    let compiler_model = match compiler_model {
        wgpu::DxcShaderModel::V6_0 => hlsl::ShaderModel::V6_0,
        wgpu::DxcShaderModel::V6_1 => hlsl::ShaderModel::V6_1,
        wgpu::DxcShaderModel::V6_2 => hlsl::ShaderModel::V6_2,
        wgpu::DxcShaderModel::V6_3 => hlsl::ShaderModel::V6_3,
        wgpu::DxcShaderModel::V6_4 => hlsl::ShaderModel::V6_4,
        wgpu::DxcShaderModel::V6_5 => hlsl::ShaderModel::V6_5,
        wgpu::DxcShaderModel::V6_6 => hlsl::ShaderModel::V6_6,
        wgpu::DxcShaderModel::V6_7 => hlsl::ShaderModel::V6_7,
        wgpu::DxcShaderModel::V6_8 => hlsl::ShaderModel::V6_8,
        wgpu::DxcShaderModel::V6_9 => hlsl::ShaderModel::V6_9,
    };
    Some(if (compiler_model as u32) < (device_model as u32) {
        compiler_model
    } else {
        device_model
    })
}

#[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
impl Dx12Shaders {
    /// Pipelines built from cached bytecode and through wgpu so far.
    #[doc(hidden)]
    pub fn pipeline_counts(&self) -> (u64, u64) {
        (
            self.passthrough.load(Ordering::Relaxed),
            self.fallback.load(Ordering::Relaxed),
        )
    }

    /// The shared store's compiles and hits so far.
    #[doc(hidden)]
    pub fn store_counts(&self) -> (u64, u64) {
        let s = &self.store.stats;
        (s.compiles.load(Ordering::Relaxed), s.hits.load(Ordering::Relaxed))
    }

    /// Damages every bytecode the store holds (one byte in the middle), as
    /// a broken cache would.
    #[doc(hidden)]
    pub fn damage_store(&self) {
        self.store.damage_all();
    }
}

/// The address of wgpu-hal's Direct3D 12 device behind `device` (`None`
/// on another backend): unique while the device lives. (Not the
/// `ID3D12Device`: Direct3D 12 gives every device on one adapter the same.)
fn raw_device(device: &wgpu::Device) -> Option<usize> {
    // SAFETY: only takes the address of the hal device, which `device`
    // keeps alive for the call; nothing is read through it.
    unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Dx12>()?;
        Some(std::ptr::from_ref::<wgpu::hal::dx12::Device>(&*hal) as usize)
    }
}

/// Test mode: every pipeline built from cached bytecode is also built
/// through wgpu, and the HLSL wgpu-hal logs for it (`log::debug!` in
/// `dx12::Device::load_shader`) is compared with the engine's.
#[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
#[doc(hidden)]
pub mod verify {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Mutex, PoisonError};
    use std::thread::ThreadId;

    static ON: AtomicBool = AtomicBool::new(false);
    #[doc(hidden)]
    pub static COMPARED: AtomicU64 = AtomicU64::new(0);
    #[doc(hidden)]
    pub static DIFFERENT: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static SEEN: Mutex<Vec<(ThreadId, String)>> = Mutex::new(Vec::new());

    struct Capture;

    impl log::Log for Capture {
        fn enabled(&self, meta: &log::Metadata<'_>) -> bool {
            meta.target().starts_with("wgpu_hal")
        }
        fn log(&self, record: &log::Record<'_>) {
            if !ON.load(Ordering::Relaxed) || !record.target().starts_with("wgpu_hal") {
                return;
            }
            let text = record.args().to_string();
            if let Some(rest) = text.strip_prefix("Naga generated shader for ")
                && let Some((_, source)) = rest.split_once(":\n")
            {
                SEEN.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((std::thread::current().id(), source.to_owned()));
            }
        }
        fn flush(&self) {}
    }

    /// Turns the comparison on (for the rest of the process) or off.
    #[doc(hidden)]
    pub fn set(on: bool) {
        static LOGGER: Capture = Capture;
        let _ = log::set_logger(&LOGGER);
        log::set_max_level(if on {
            log::LevelFilter::Debug
        } else {
            log::LevelFilter::Off
        });
        ON.store(on, Ordering::Relaxed);
    }

    /// Builds the pipeline through wgpu (`make`) and compares the HLSL it
    /// logs on this thread with the engine's, stage by stage.
    #[doc(hidden)]
    pub fn compare(engine: &[Option<&str>], make: impl FnOnce()) {
        if !ON.load(Ordering::Relaxed) {
            return;
        }
        let me = std::thread::current().id();
        SEEN.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(t, _)| *t != me);
        make();
        let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
        let wgpu: Vec<String> = seen.iter().filter(|(t, _)| *t == me).map(|(_, s)| s.clone()).collect();
        seen.retain(|(t, _)| *t != me);
        drop(seen);
        // wgpu-hal loads the fragment stage before the vertex stage: compare
        // the stages as sets.
        let mut engine: Vec<&str> = engine.iter().flatten().copied().collect();
        engine.sort_unstable();
        let mut wgpu = wgpu;
        wgpu.sort_unstable();
        COMPARED.fetch_add(1, Ordering::Relaxed);
        if wgpu.len() != engine.len() || wgpu.iter().zip(&engine).any(|(w, e)| w != e) {
            let first = wgpu
                .iter()
                .zip(&engine)
                .find(|(w, e)| w != e)
                .map(|(w, e)| {
                    let line = w.lines().zip(e.lines()).position(|(a, b)| a != b).unwrap_or(0);
                    format!(
                        "line {line}: wgpu `{}` / engine `{}`",
                        w.lines().nth(line).unwrap_or(""),
                        e.lines().nth(line).unwrap_or("")
                    )
                })
                .unwrap_or_else(|| format!("{} stages from wgpu, {} from the engine", wgpu.len(), engine.len()));
            DIFFERENT.lock().unwrap_or_else(PoisonError::into_inner).push(first);
        }
    }
}
