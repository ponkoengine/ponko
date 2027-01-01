//! The scene's GPU resources: meshes, materials, texture arrays and the
//! game's GPU buffers.
//!
//! [`Resources`] owns them by id, from the call that creates one until the
//! call that frees it; a freed slot stays (drawing nothing, or as the
//! default material) so ids never move. It also owns what binds them: the
//! material bind group layout and sampler, and the storage buffer layouts.
//! It knows nothing about passes or frames: the renderer tells its shadow
//! cache when a change here makes kept shadow maps stale, and the passes
//! read meshes and materials by id while recording.

use crate::render::shader_code::ShaderDevice as _;
use std::ops::Range;

use super::skinning;
use crate::render::Material;
use crate::render::gpu_textures::TextureTable;
use crate::render::gpu3d::material_input_rules::MaterialInputMode;
use crate::render::traffic::{Counted, NewBuffer, Upload};
use crate::three::{GpuMaterialDesc, GpuMaterialInputs, InFront, MaterialTextures, MeshData, linear};
use ponko_base::slots::{INDEX_MASK, write_slot};

/// Reserved by the handle allocator. Draw-state caches use u32::MAX for
/// an unbound material, so this needs its own slot value.
pub(super) const FALLBACK_MATERIAL_SLOT: u32 = INDEX_MASK;

/// Every mesh, material, texture array and GPU buffer the scene draws with.
#[doc(hidden)]
pub struct Resources {
    #[doc(hidden)]
    pub meshes: Vec<GpuMesh>,
    pub(super) mesh_arena: super::mesh_arena::MeshArena,
    #[doc(hidden)]
    pub materials: Vec<GpuMaterial>,
    /// Live materials which need opaque HDR color.
    pub(super) refractors: usize,
    /// Live materials that show through what is before them.
    #[doc(hidden)]
    pub in_front: usize,
    /// Whether some solid material, and whether some transparent one, can
    /// show a screen-space reflection, worked out again after a material or
    /// shader changed (`None`; see `Renderer3D::anything_glossy`).
    #[doc(hidden)]
    pub glossy: Option<[bool; 2]>,
    /// The slots of the materials made or changed since a frame last took
    /// them (see `shaders/ahead.rs`).
    pub(super) noted: Vec<u32>,
    /// Whether a mesh ever drew from a GPU buffer.
    pub(super) buffered_meshes: bool,
    #[doc(hidden)]
    pub material_ids: ponko_base::slots::SlotLiveSet,
    #[doc(hidden)]
    pub material_layout: wgpu::BindGroupLayout,
    pub(super) input_material_layouts: [Option<wgpu::BindGroupLayout>; 2],
    /// Materials that read the terrain height map in `custom_array0`'s
    /// slot: only on a device without the map's frame slot.
    #[doc(hidden)]
    pub height: Option<HeightMaterials>,
    pub(super) globals_buffer: Option<wgpu::Buffer>,
    pub(super) global_values: [[f32; 4]; 16],
    pub(super) globals_dirty: bool,
    pub(super) material_sampler: wgpu::Sampler,
    /// The material sampler's anisotropic filtering: up to this many
    /// samples (1: off). See [`material_sampler`].
    #[doc(hidden)]
    pub anisotropy: u16,
    /// Whether a texture made for sprites can also be read through its
    /// linear (non-sRGB) format: not on WebGL2, which has no view formats.
    pub(super) linear_views: bool,
    /// A 1x1 white texture, for materials without one.
    #[doc(hidden)]
    pub white: u32,
    /// Texture arrays for materials (whole, every layer and mip level).
    #[doc(hidden)]
    pub arrays: Vec<wgpu::TextureView>,
    /// A 1x1 white one-layer array, for materials without one.
    pub(super) white_array: wgpu::TextureView,
    /// The baked lighting (see `three::bake`): its header, bound in the
    /// third array slot (`custom_array2`) of every material that sets no
    /// array there, and its pages, in the second (`custom_array1`).
    #[doc(hidden)]
    pub lightmap: Option<(wgpu::TextureView, Option<wgpu::TextureView>)>,
    /// The game's GPU buffers, by id, and what binds them: read by material
    /// shaders, written by compute passes. `None` where the GPU has no
    /// storage buffers (WebGL2); `storage_dummy` is bound by draws without one.
    #[doc(hidden)]
    pub storage_read: Option<wgpu::BindGroupLayout>,
    pub(super) storage_write: Option<(wgpu::BindGroupLayout, wgpu::PipelineLayout)>,
    pub(super) storage_buffers: Vec<Option<StorageBuffer>>,
    pub(super) storage_dummy: Option<wgpu::BindGroup>,
    /// Copies a buffer's elements over its copy of the last frame's: made
    /// when a buffer first keeps one.
    pub(super) past_copy: Option<wgpu::ComputePipeline>,
    /// The plain material a freed handle draws with. Made at the first free.
    pub(super) freed_material: Option<GpuMaterial>,
}

impl Resources {
    /// Makes GPU buffer `id`: a freed one's slot, or the next new one.
    #[doc(hidden)]
    pub fn create_gpu_buffer(&mut self, device: &wgpu::Device, id: u32, len: u32, data: &[glam::Vec4]) {
        let mut slot = None;
        if self.storage_read.is_some() {
            assert!(
                u64::from(len) * 16 <= device.limits().max_storage_buffer_binding_size,
                "ponko: create_gpu_buffer: {len} elements exceed this GPU's storage buffer limit; split the data into smaller buffers"
            );
            assert!(
                len.div_ceil(64) <= device.limits().max_compute_workgroups_per_dimension,
                "ponko: create_gpu_buffer: {len} elements exceed this GPU's compute dispatch limit; split the data into smaller buffers"
            );
            slot = Some(self.storage(device, len, false, data));
        }
        match self.storage_buffers.get_mut(id as usize) {
            Some(old) => *old = slot,
            None => {
                // Ids are handed out in order: only the next one is new.
                debug_assert_eq!(id as usize, self.storage_buffers.len());
                self.storage_buffers.push(slot);
            }
        }
    }

    /// A GPU buffer of `len` elements holding `data` (zeros when empty),
    /// with room after them for a copy of the last frame's (`past`), and
    /// what binds it.
    fn storage(&self, device: &wgpu::Device, len: u32, past: bool, data: &[glam::Vec4]) -> StorageBuffer {
        let (read_layout, (write_layout, _)) = (
            self.storage_read.as_ref().unwrap(),
            self.storage_write.as_ref().unwrap(),
        );
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let size = u64::from(len) * 16 * if past { 2 } else { 1 };
        let buffer = if data.is_empty() {
            device.new_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU items"),
                size,
                usage,
                mapped_at_creation: false,
            })
        } else {
            device
                .uploading(Upload::Meshes)
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("GPU items"),
                    contents: bytemuck::cast_slice(&data.iter().map(|v| v.to_array()).collect::<Vec<_>>()),
                    usage,
                })
        };
        // A material shader reads the last frame's elements this far on
        // (`motion_item`, see `vertex_motion.rs`); 0 without them.
        let indices = device
            .uploading(Upload::Meshes)
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("non-batch visibility"),
                contents: bytemuck::bytes_of(&if past { len } else { 0 }),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let live = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &buffer,
            offset: 0,
            size: std::num::NonZeroU64::new(u64::from(len) * 16),
        });
        let read = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: read_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: indices.as_entire_binding(),
                },
            ],
        });
        // Compute passes see the live elements only.
        let write = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: write_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: live,
            }],
        });
        let past = past.then(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("GPU items with the last frame"),
                layout: write_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            })
        });
        StorageBuffer {
            buffer,
            read,
            write,
            past,
            len,
        }
    }

    /// Makes GPU buffer `id` keep a copy of the elements the last frame drew
    /// (`keep`), or stop. Its elements stay as they are; the copy starts as
    /// them, so the next frame has no motion from it.
    #[doc(hidden)]
    pub fn set_gpu_buffer_motion(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: u32, keep: bool) {
        let Some(Some(old)) = self.storage_buffers.get(id as usize) else {
            return;
        };
        if old.keeps_past() == keep {
            return;
        }
        if keep && self.past_copy.is_none() {
            self.past_copy = Some(past_copy_pipeline(device, &self.storage_write.as_ref().unwrap().0));
        }
        let new = self.storage(device, old.len, keep, &[]);
        let bytes = u64::from(old.len) * 16;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("GPU buffer motion"),
        });
        encoder.copy_buffer_to_buffer(&old.buffer, 0, &new.buffer, 0, bytes);
        if keep {
            encoder.copy_buffer_to_buffer(&old.buffer, 0, &new.buffer, bytes, bytes);
        }
        queue.submit([encoder.finish()]);
        self.storage_buffers[id as usize] = Some(new);
    }

    /// Copies the elements of every buffer that keeps its last frame over
    /// that copy: what this frame drew, for the next frame's motion pass.
    /// Recorded after the frame's draws and before the scene compute passes.
    pub(super) fn record_buffer_pasts(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        timestamps: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let Some(pipeline) = &self.past_copy else {
            return;
        };
        if !self.storage_buffers.iter().flatten().any(StorageBuffer::keeps_past) {
            return;
        }
        super::passes::mark("buffer motion copy");
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("GPU buffer motion copy"),
            timestamp_writes: timestamps,
        });
        pass.set_pipeline(pipeline);
        for b in self.storage_buffers.iter().flatten() {
            if let Some(group) = &b.past {
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(b.len.div_ceil(64), 1, 1);
            }
        }
    }

    /// Whether a buffer keeps its last frame: `record_buffer_pasts` has work.
    pub(super) fn keeps_buffer_pasts(&self) -> bool {
        self.past_copy.is_some() && self.storage_buffers.iter().flatten().any(StorageBuffer::keeps_past)
    }

    /// Frees GPU buffer `id`; passes and meshes using it do nothing from now on.
    #[doc(hidden)]
    pub fn free_gpu_buffer(&mut self, id: u32) {
        if let Some(slot) = self.storage_buffers.get_mut(id as usize) {
            *slot = None;
        }
        for mesh in &mut self.meshes {
            // Still buffer-driven but bound to no buffer: it draws nothing
            // (not once as a plain model), and the id's next buffer isn't
            // picked up until the mesh is bound to it again.
            if mesh.gpu_buffer.is_some_and(|(b, _)| b == id) {
                mesh.gpu_buffer = Some((u32::MAX, 0));
            }
        }
    }

    #[doc(hidden)]
    pub fn write_gpu_buffer(&self, queue: &wgpu::Queue, id: u32, offset: u32, data: &[glam::Vec4]) {
        if let Some(Some(b)) = self.storage_buffers.get(id as usize) {
            queue.uploading(Upload::Meshes).write_buffer(
                &b.buffer,
                u64::from(offset) * 16,
                bytemuck::cast_slice(&data.iter().map(|v| v.to_array()).collect::<Vec<_>>()),
            );
        }
    }

    #[doc(hidden)]
    pub fn set_mesh_gpu_buffer(&mut self, mesh: u32, b: u32, count: u32) {
        assert!(
            self.storage_read.is_some(),
            "GPU-buffer instances require vertex storage buffers on this device; use create_instance_batch for the CPU fallback or draw Model entities"
        );
        if let Some(mesh) = self.meshes.get_mut(mesh as usize) {
            mesh.gpu_buffer = Some((b, count));
            self.buffered_meshes = true;
        }
    }

    /// Keeps a texture array in the slot assigned by the game's handle table.
    #[doc(hidden)]
    pub fn add_texture_array_at(&mut self, slot: u32, texture: &wgpu::Texture) {
        write_slot(&mut self.arrays, slot, array_view(texture));
    }

    /// The texture of array `slot`.
    #[doc(hidden)]
    pub fn texture_array(&self, slot: u32) -> Option<&wgpu::Texture> {
        self.arrays.get(slot as usize).map(|view| view.texture())
    }

    pub(super) fn material_texture<'a>(&self, map: Option<u32>, textures: &'a dyn TextureTable) -> &'a wgpu::Texture {
        let texture = map.and_then(|t| textures.texture(t));
        &texture
            .or_else(|| textures.texture(self.white))
            .expect("the white texture is made first")
            .texture
    }

    pub(super) fn material_array(&self, id: Option<u32>) -> &wgpu::TextureView {
        id.and_then(|id| self.arrays.get(id as usize))
            .unwrap_or(&self.white_array)
    }

    /// What a material's array slot `slot` binds for array `id`: the baked
    /// lighting's header in an empty third slot and its pages in an empty
    /// second, while there is one.
    pub(super) fn material_slot_array(&self, slot: usize, id: Option<u32>) -> &wgpu::TextureView {
        match (&self.lightmap, slot, id) {
            (Some((header, _)), 2, None) => header,
            (Some((_, Some(pages))), 1, None) => pages,
            _ => self.material_array(id),
        }
    }

    /// Sets the baked lighting's header and pages (`None`: none) and binds
    /// every material that leaves its second or third array empty again,
    /// so it reads them there.
    pub(super) fn set_lightmap(
        &mut self,
        device: &wgpu::Device,
        lightmap: Option<(wgpu::TextureView, Option<wgpu::TextureView>)>,
        textures: &dyn TextureTable,
    ) {
        self.lightmap = lightmap;
        for i in 0..self.materials.len() {
            let material = &self.materials[i];
            if (material.bindings.array_ids[1].is_some() && material.bindings.array_ids[2].is_some())
                || self
                    .freed_material
                    .as_ref()
                    .is_some_and(|fallback| fallback.buffer == material.buffer)
            {
                continue;
            }
            let (maps, array_ids) = (material.bindings.maps, material.bindings.array_ids);
            let bindings = self.bindings_for(maps, array_ids, material.bindings.layer, textures);
            let groups = self.material_bind_groups(device, &material.buffer, &bindings, material.extra.as_deref());
            let material = &mut self.materials[i];
            material.set_bind_groups(groups);
            material.bindings = bindings;
        }
    }

    /// Reads every material's images with anisotropic filtering of up to
    /// `level` samples (1: off) from now on: a new material sampler, and
    /// every material (freed ones' stand-in too) bound to it again. Their
    /// textures and buffers stay. Nothing happens for the level in use.
    #[doc(hidden)]
    pub fn set_anisotropy(&mut self, device: &wgpu::Device, level: u16) {
        if level == self.anisotropy {
            return;
        }
        self.anisotropy = level;
        self.material_sampler = material_sampler(device, level);
        self.rebind_all_materials(device);
    }

    pub(super) fn material_bindings(&self, desc: &GpuMaterialDesc, textures: &dyn TextureTable) -> MaterialBindings {
        self.bindings_for(desc.textures, desc.arrays, LayerBinding::of(desc), textures)
    }

    pub(super) fn bindings_for(
        &self,
        maps: crate::three::MaterialTextures,
        array_ids: [Option<u32>; 3],
        layer: LayerBinding,
        textures: &dyn TextureTable,
    ) -> MaterialBindings {
        MaterialBindings {
            maps,
            array_ids,
            layer,
            textures: std::array::from_fn(|i| self.material_texture(maps[i], textures).clone()),
            arrays: std::array::from_fn(|i| self.material_slot_array(i, array_ids[i]).clone()),
        }
    }

    /// Binds again the materials that read texture `texture` (whose slot in
    /// `textures` now holds the white stand-in) or texture array `array`
    /// (now the white one). A freed normal, ORM or emissive map is switched
    /// off, so the material looks as it would without one.
    #[doc(hidden)]
    pub fn rebind_materials(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        textures: &dyn TextureTable,
        texture: Option<u32>,
        array: Option<u32>,
    ) {
        for i in 0..self.materials.len() {
            let material = &self.materials[i];
            let maps = material.bindings.maps;
            let mut array_ids = material.bindings.array_ids;
            let mut layer = material.bindings.layer;
            let reads_texture = texture.is_some_and(|t| maps.contains(&Some(t)));
            let reads_extra = material.extra.as_ref().is_some_and(|extra| {
                texture.is_some_and(|t| extra.texture_ids.contains(&Some(t)))
                    || array.is_some_and(|a| extra.array_id == Some(a))
            });
            if !reads_texture && !reads_extra && !array.is_some_and(|a| array_ids.contains(&Some(a))) {
                continue;
            }
            if reads_texture {
                // Slots 1 to 3 (normal, ORM, emissive) have flags in `maps`.
                for (slot, &map) in maps.iter().enumerate().take(4).skip(1) {
                    if map == texture {
                        let offset = std::mem::offset_of!(crate::three::MaterialUniform, maps) + 4 * (slot - 1);
                        queue.write_buffer(&material.buffer, offset as u64, &0u32.to_le_bytes());
                    }
                }
                // Slots 4 and 5 hold a layered material's layer images:
                // the maps read from a freed one are switched off.
                if layer.bound != 0 {
                    for slot in [4, 5] {
                        if maps[slot] == texture {
                            layer.switch_off(slot as u32 - 3);
                        }
                    }
                    let offset = std::mem::offset_of!(crate::three::MaterialUniform, layer_info) + 4;
                    queue.write_buffer(
                        &material.buffer,
                        offset as u64,
                        bytemuck::cast_slice(&[layer.packed, layer.bound]),
                    );
                }
            }
            if let Some(array) = array {
                for id in &mut array_ids {
                    if *id == Some(array) {
                        *id = None;
                    }
                }
            }
            let bindings = self.bindings_for(maps, array_ids, layer, textures);
            let mut extra = material.extra.clone();
            if let Some(extra) = &mut extra
                && reads_extra
            {
                if let Some(texture) = texture {
                    for id in &mut extra.texture_ids {
                        if *id == Some(texture) {
                            *id = None;
                        }
                    }
                }
                if array == extra.array_id {
                    extra.array_id = None;
                }
                self.resolve_extra_images(extra, textures);
            }
            let groups = self.material_bind_groups(device, &material.buffer, &bindings, extra.as_deref());
            let material = &mut self.materials[i];
            material.extra = extra;
            material.set_bind_groups(groups);
            material.bindings = bindings;
        }
    }

    /// Binds the materials that read texture `texture` again, keeping their
    /// maps on: its pixels moved to a new GPU texture (a streamed texture
    /// at another resolution). `rebind_materials` is for freed ones.
    #[doc(hidden)]
    pub fn texture_replaced(&mut self, device: &wgpu::Device, textures: &dyn TextureTable, texture: u32) {
        for i in 0..self.materials.len() {
            let material = &self.materials[i];
            if !material.reads_texture_id(texture) {
                continue;
            }
            let (maps, array_ids) = (material.bindings.maps, material.bindings.array_ids);
            let bindings = self.bindings_for(maps, array_ids, material.bindings.layer, textures);
            let mut extra = material.extra.clone();
            if let Some(extra) = &mut extra {
                self.resolve_extra_images(extra, textures);
            }
            let groups = self.material_bind_groups(device, &material.buffer, &bindings, extra.as_deref());
            let material = &mut self.materials[i];
            material.extra = extra;
            material.set_bind_groups(groups);
            material.bindings = bindings;
        }
    }

    fn resolve_extra_images(&self, extra: &mut ExtraMaterial, textures: &dyn TextureTable) {
        if extra.mode == MaterialInputMode::Textures {
            extra.textures = Some(extra.texture_ids.map(|id| self.material_texture(id, textures).clone()));
            extra.array = Some(self.material_slot_array(3, extra.array_id).clone());
        }
    }

    fn extra_material(
        &mut self,
        device: &wgpu::Device,
        mode: MaterialInputMode,
        inputs: Option<&GpuMaterialInputs>,
        textures: &dyn TextureTable,
    ) -> Option<Box<ExtraMaterial>> {
        mode.index()?;
        if self.globals_buffer.is_none() {
            self.globals_buffer = Some(material_buffer(device, bytemuck::bytes_of(&self.global_values)));
            self.globals_dirty = false;
        }
        let values = inputs.map_or([[0.0; 4]; 12], |inputs| inputs.values);
        let mut extra = Box::new(ExtraMaterial {
            mode,
            buffer: material_buffer(device, bytemuck::bytes_of(&values)),
            texture_ids: inputs.map_or([None; 2], |inputs| inputs.textures),
            array_id: inputs.and_then(|inputs| inputs.array),
            textures: None,
            array: None,
            legacy: None,
            dormant: None,
        });
        self.resolve_extra_images(&mut extra, textures);
        Some(extra)
    }

    /// A material's bind groups: the one its own shader draws with, the
    /// legacy one where that has extra inputs, and the one in the terrain
    /// height map's layout once some shader reads the map in a material
    /// slot (see [`HeightMaterials`]).
    fn material_bind_groups(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
        bindings: &MaterialBindings,
        extra: Option<&ExtraMaterial>,
    ) -> MaterialGroups {
        let legacy = self.material_bind_group(device, buffer, bindings);
        let height = self
            .height
            .as_ref()
            .filter(|height| height.on)
            .and_then(|height| self.height_bind_group(device, buffer, bindings, extra, height));
        match extra {
            Some(extra) => (
                self.build_material_bind_group(device, buffer, bindings, Some(extra)),
                Some(legacy),
                height,
            ),
            None => (legacy, None, height),
        }
    }

    /// The material's bind group in the terrain height map's layout for its
    /// inputs (none where that mode doesn't fit): the map, or its
    /// stand-in, in place of the first texture array.
    fn height_bind_group(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
        bindings: &MaterialBindings,
        extra: Option<&ExtraMaterial>,
        height: &HeightMaterials,
    ) -> Option<wgpu::BindGroup> {
        let mode = extra.map_or(MaterialInputMode::Legacy, |extra| extra.mode);
        let layout = height.layouts[mode.layout_index()].as_ref()?;
        Some(self.build_bind_group_in(device, buffer, bindings, extra, Some((layout, &height.view))))
    }

    /// Makes every material's bind groups again (and the freed materials'
    /// stand-in's): their textures and buffers stay.
    pub(super) fn rebind_all_materials(&mut self, device: &wgpu::Device) {
        for i in 0..self.materials.len() {
            let material = &self.materials[i];
            let groups =
                self.material_bind_groups(device, &material.buffer, &material.bindings, material.extra.as_deref());
            self.materials[i].set_bind_groups(groups);
        }
        if let Some(fallback) = &self.freed_material {
            let bind_group = self.material_bind_group(device, &fallback.buffer, &fallback.bindings);
            if let Some(fallback) = &mut self.freed_material {
                fallback.bind_group = bind_group;
            }
        }
    }

    /// Gives every material a bind group in the terrain height map's layout
    /// from now on: a shader that reads the map in a material slot was
    /// made. Nothing happens on a device with the map's frame slot, or
    /// when they already have one.
    pub(super) fn make_height_groups(&mut self, device: &wgpu::Device) {
        let Some(height) = &mut self.height else {
            return;
        };
        if !height.on {
            height.on = true;
            self.rebind_all_materials(device);
        }
    }

    /// The terrain height map's image (or its stand-in) changed: the
    /// materials' groups that bind it are made again.
    pub(super) fn set_height_view(&mut self, device: &wgpu::Device, view: &wgpu::TextureView) {
        let Some(height) = &mut self.height else {
            return;
        };
        height.view = view.clone();
        if height.on {
            self.rebind_all_materials(device);
        }
    }

    pub(super) fn material_bindings_match(
        &self,
        bindings: &MaterialBindings,
        desc: &GpuMaterialDesc,
        textures: &dyn TextureTable,
    ) -> bool {
        bindings.maps == desc.textures
            && bindings.array_ids == desc.arrays
            && bindings.layer == LayerBinding::of(desc)
            && bindings
                .textures
                .iter()
                .zip(desc.textures)
                .all(|(texture, id)| texture == self.material_texture(id, textures))
            && bindings
                .arrays
                .iter()
                .zip(desc.arrays)
                .enumerate()
                .all(|(slot, (view, id))| view == self.material_slot_array(slot, id))
    }

    #[doc(hidden)]
    pub fn material_bind_group(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
        bindings: &MaterialBindings,
    ) -> wgpu::BindGroup {
        self.build_material_bind_group(device, buffer, bindings, None)
    }

    fn build_material_bind_group(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
        bindings: &MaterialBindings,
        extra: Option<&ExtraMaterial>,
    ) -> wgpu::BindGroup {
        self.build_bind_group_in(device, buffer, bindings, extra, None)
    }

    /// A material bind group in the layout its inputs need, or in
    /// `height`'s layout with its view in place of the first texture array.
    fn build_bind_group_in(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
        bindings: &MaterialBindings,
        extra: Option<&ExtraMaterial>,
        height: Option<(&wgpu::BindGroupLayout, &wgpu::TextureView)>,
    ) -> wgpu::BindGroup {
        // Normal and ORM maps hold data, not colors: read them without sRGB
        // decoding; so do a layered material's layer images of data.
        let [layer0, layer1] = bindings.layer.linear;
        let linear = [false, true, true, false, layer0, layer1];
        let views: Vec<wgpu::TextureView> = bindings
            .textures
            .iter()
            .zip(linear)
            .map(|(texture, linear)| {
                // Images are stored as colors (sRGB), compressed ones too when
                // nothing said they are data. Render targets (HDR) are read as
                // they are.
                let format = texture.format();
                texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(if linear && self.linear_views {
                        format.remove_srgb_suffix()
                    } else {
                        format
                    }),
                    ..Default::default()
                })
            })
            .collect();
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&self.material_sampler),
            },
        ];
        for (i, view) in views.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: 2 + i as u32,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        for (i, view) in bindings.arrays.iter().enumerate() {
            let binding = 8 + i as u32;
            let view = match height {
                Some((_, map)) if binding == super::terrain_height::MATERIAL_SLOT => map,
                _ => view,
            };
            entries.push(wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        let mut layout = &self.material_layout;
        let extra_views;
        if let Some(extra) = extra {
            if let Some(extended) = extra.mode.index().and_then(|i| self.input_material_layouts[i].as_ref()) {
                layout = extended;
            }
            entries.push(wgpu::BindGroupEntry {
                binding: 11,
                resource: extra.buffer.as_entire_binding(),
            });
            if let Some(globals) = &self.globals_buffer {
                entries.push(wgpu::BindGroupEntry {
                    binding: 12,
                    resource: globals.as_entire_binding(),
                });
            }
            if let Some(textures) = &extra.textures {
                extra_views = textures
                    .each_ref()
                    .map(|texture| texture.create_view(&Default::default()));
                for (i, view) in extra_views.iter().enumerate() {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 13 + i as u32,
                        resource: wgpu::BindingResource::TextureView(view),
                    });
                }
            }
            if let Some(array) = &extra.array {
                entries.push(wgpu::BindGroupEntry {
                    binding: 15,
                    resource: wgpu::BindingResource::TextureView(array),
                });
            }
        }
        if let Some((height_layout, _)) = height {
            layout = height_layout;
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3d material"),
            layout,
            entries: &entries,
        })
    }

    /// Makes a material in its assigned slot with the chosen shader and input layout.
    #[doc(hidden)]
    pub fn create_material_at(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        desc: &GpuMaterialDesc,
        textures: &dyn TextureTable,
        shader: (u32, MaterialInputMode),
    ) {
        self.refractors += usize::from(desc.refracts);
        self.in_front += usize::from(desc.in_front != InFront::No);
        self.glossy = None;
        self.noted.push(id & INDEX_MASK);
        let material = self.build_material(device, desc, textures, shader);
        write_slot(&mut self.materials, id & INDEX_MASK, material);
        self.material_ids.insert(id);
    }

    fn build_material(
        &mut self,
        device: &wgpu::Device,
        desc: &GpuMaterialDesc,
        textures: &dyn TextureTable,
        (shader, mode): (u32, MaterialInputMode),
    ) -> GpuMaterial {
        let buffer = desc.with_uniform_bytes(|contents| material_buffer(device, contents));
        let bindings = self.material_bindings(desc, textures);
        let mut extra = self.extra_material(device, mode, desc.inputs.as_ref(), textures);
        let (bind_group, legacy, height_group) =
            self.material_bind_groups(device, &buffer, &bindings, extra.as_deref());
        if let Some(extra) = &mut extra {
            extra.legacy = legacy;
        }
        GpuMaterial {
            buffer,
            bind_group,
            height_group,
            bindings,
            extra,
            shader,
            transparent: desc.transparent,
            refracts: desc.refracts,
            in_front: desc.in_front,
            glossy: desc.glossy(),
            cutout: desc.cutout,
            double_sided: desc.double_sided,
        }
    }

    /// The draw slot of a known handle. A stale generation draws with the
    /// plain material, even when its old slot is live under a new handle.
    pub(super) fn material_slot(&self, id: u32) -> Option<u32> {
        if self.material_ids.contains(id) {
            Some(id & INDEX_MASK)
        } else if self.material_ids.was_made(id) {
            Some(FALLBACK_MATERIAL_SLOT)
        } else {
            None
        }
    }

    /// Material at a resolved draw slot, or the shared fallback for a freed id.
    #[doc(hidden)]
    pub fn material(&self, slot: u32) -> &GpuMaterial {
        match self.materials.get(slot as usize) {
            Some(material) => material,
            None => self.freed_material.as_ref().expect("a freed material has a fallback"),
        }
    }

    /// Changes material `id` in place: every model using it changes.
    #[doc(hidden)]
    pub fn update_material(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: u32,
        desc: &GpuMaterialDesc,
        textures: &dyn TextureTable,
        (shader, mode): (u32, MaterialInputMode),
    ) -> bool {
        if !self.material_ids.contains(id) {
            return false;
        }
        let slot = (id & INDEX_MASK) as usize;
        let old_mode = self.materials[slot]
            .extra
            .as_ref()
            .map_or(MaterialInputMode::Legacy, |extra| extra.mode);
        let new_extra = (old_mode != mode).then(|| self.extra_material(device, mode, desc.inputs.as_ref(), textures));
        let material = &self.materials[slot];
        self.refractors = self.refractors + usize::from(desc.refracts) - usize::from(material.refracts);
        self.in_front =
            self.in_front + usize::from(desc.in_front != InFront::No) - usize::from(material.in_front != InFront::No);
        self.glossy = None;
        self.noted.push(slot as u32);
        let changed_blend = material.transparent != desc.transparent;
        let new_buffer = desc.with_uniform_bytes(|bytes| {
            if material.buffer.size() == bytes.len() as u64 {
                queue
                    .uploading(Upload::Materials)
                    .write_buffer(&material.buffer, 0, bytes);
                None
            } else {
                Some(material_buffer(device, bytes))
            }
        });
        let ids = desc.inputs.as_ref().map_or([None; 2], |inputs| inputs.textures);
        let array = desc.inputs.as_ref().and_then(|inputs| inputs.array);
        let mut images_changed = false;
        if let Some(extra) = &material.extra
            && old_mode == mode
        {
            let values = desc.inputs.as_ref().map_or([[0.0; 4]; 12], |inputs| inputs.values);
            queue
                .uploading(Upload::Materials)
                .write_buffer(&extra.buffer, 0, bytemuck::bytes_of(&values));
            images_changed = extra.texture_ids != ids || extra.array_id != array;
        }
        if new_buffer.is_some()
            || old_mode != mode
            || images_changed
            || !self.material_bindings_match(&material.bindings, desc, textures)
        {
            let bindings = self.material_bindings(desc, textures);
            let mut extra = new_extra.unwrap_or_else(|| material.extra.clone());
            if let Some(extra) = &mut extra
                && images_changed
            {
                extra.texture_ids = ids;
                extra.array_id = array;
                self.resolve_extra_images(extra, textures);
            }
            let groups = self.material_bind_groups(
                device,
                new_buffer.as_ref().unwrap_or(&material.buffer),
                &bindings,
                extra.as_deref(),
            );
            let material = &mut self.materials[slot];
            if let Some(buffer) = new_buffer {
                material.buffer = buffer;
            }
            material.extra = extra;
            material.set_bind_groups(groups);
            material.bindings = bindings;
        }
        let material = &mut self.materials[slot];
        material.shader = shader;
        material.transparent = desc.transparent;
        material.refracts = desc.refracts;
        material.in_front = desc.in_front;
        material.glossy = desc.glossy();
        material.cutout = desc.cutout;
        material.double_sided = desc.double_sided;
        changed_blend
    }

    /// Drops the material's own GPU resources and installs the shared
    /// fallback for any old draws that still name it.
    #[doc(hidden)]
    pub fn free_material(&mut self, device: &wgpu::Device, id: u32, textures: &dyn TextureTable) {
        if !self.material_ids.remove(id) {
            return;
        }
        self.glossy = None;
        let old = &self.materials[(id & INDEX_MASK) as usize];
        self.refractors -= usize::from(old.refracts);
        self.in_front -= usize::from(old.in_front != InFront::No);
        if self.freed_material.is_none() {
            let default = GpuMaterialDesc::new(&crate::three::MaterialDesc::default());
            self.freed_material = Some(self.build_material(device, &default, textures, (0, MaterialInputMode::Legacy)));
        }
        if let Some(fallback) = &self.freed_material {
            self.materials[(id & INDEX_MASK) as usize] = fallback.clone();
        }
    }

    /// Makes mesh `id`: a freed one's slot, or the next new one.
    #[doc(hidden)]
    pub fn create_mesh_at(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        data: &MeshData,
        parts: &[(Range<u32>, Material)],
        skinned: bool,
        skinning: &mut skinning::Skinning,
    ) {
        self.free_mesh(id);
        let vertices = gpu_vertices(data);
        let skin = (skinned && (!data.joints.is_empty() || !data.morph_targets.is_empty())).then(|| {
            let deltas = data
                .morph_targets
                .iter()
                .flat_map(|t| {
                    (0..vertices.len()).map(|i| skinning::Delta {
                        position: t.positions[i].to_array(),
                        normal: t.normals.get(i).map_or([0.0; 3], |n| n.to_array()),
                    })
                })
                .collect();
            skinning.create(device, &vertices, &data.joints, &data.weights, deltas)
        });
        let allocation = if skin.is_none() {
            self.mesh_arena.upload(device, &vertices, &data.indices)
        } else {
            None
        };
        let buffers = if allocation.is_some() {
            None
        } else {
            let usage = if skin.is_some() {
                skinning.rest_usage()
            } else {
                wgpu::BufferUsages::empty()
            };
            Some(dedicated_buffers(device, &vertices, &data.indices, usage))
        };
        let (radius, bounds) = extent(data);
        let mesh = GpuMesh {
            parts: arena_parts(parts, allocation.as_ref()),
            buffers,
            allocation,
            radius: if skin.is_some() { f32::INFINITY } else { radius },
            bounds,
            skin,
            gpu_buffer: None,
        };
        match self.meshes.get_mut(id as usize) {
            Some(slot) => *slot = mesh,
            None => {
                // Ids are handed out in order: only the next one is new.
                debug_assert_eq!(id as usize, self.meshes.len());
                self.meshes.push(mesh);
            }
        }
    }

    /// Puts `data` in place of mesh `id`'s geometry, keeping the rest of it
    /// (a GPU buffer it draws from): in its place in the shared arena when
    /// it fits, else moved (see `MeshArena::replace`), or in buffers of its
    /// own past the arena's limit. A mesh that isn't there, or is skinned
    /// (the engine updates neither), is made anew.
    #[doc(hidden)]
    pub fn update_mesh(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        data: &MeshData,
        parts: &[(Range<u32>, Material)],
        skinning: &mut skinning::Skinning,
    ) {
        let Some(mesh) = self.meshes.get_mut(id as usize).filter(|m| m.skin.is_none()) else {
            self.create_mesh_at(device, id, data, parts, false, skinning);
            return;
        };
        let vertices = gpu_vertices(data);
        let allocation = match mesh.allocation.take() {
            Some(old) => self.mesh_arena.replace(device, old, &vertices, &data.indices),
            None => self.mesh_arena.upload(device, &vertices, &data.indices),
        };
        mesh.buffers = if allocation.is_some() {
            None
        } else {
            Some(dedicated_buffers(
                device,
                &vertices,
                &data.indices,
                wgpu::BufferUsages::empty(),
            ))
        };
        mesh.parts = arena_parts(parts, allocation.as_ref());
        mesh.allocation = allocation;
        (mesh.radius, mesh.bounds) = extent(data);
    }

    /// Meshes with GPU buffers and their bytes, then GPU buffers and
    /// theirs (`Ctx::asset_inventory`).
    #[doc(hidden)]
    pub fn residency(&self) -> (usize, u64, usize, u64) {
        let (mut meshes, mut mesh_bytes) = (0, self.mesh_arena.bytes());
        meshes += self.meshes.iter().filter(|m| m.allocation.is_some()).count();
        for (vertices, indices) in self.meshes.iter().filter_map(|m| m.buffers.as_ref()) {
            meshes += 1;
            mesh_bytes += vertices.size() + indices.size();
        }
        let buffers = self.storage_buffers.iter().flatten();
        (
            meshes,
            mesh_bytes,
            buffers.clone().count(),
            buffers.map(|b| b.buffer.size()).sum(),
        )
    }

    /// Counts meshes (the shared arena and meshes with buffers of their
    /// own), their skinning data, the game's GPU buffers, texture arrays and
    /// material textures, and material uniforms as other memory (see
    /// `memory.rs`).
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        use crate::render::memory::MemoryClass as C;
        t.bytes(C::Meshes, "mesh arena", self.mesh_arena.bytes());
        for mesh in &self.meshes {
            if let Some((vertices, indices)) = &mesh.buffers {
                t.buffer(C::Meshes, "mesh vertices", vertices);
                t.buffer(C::Meshes, "mesh indices", indices);
            }
            if let Some(skin) = &mesh.skin {
                skin.tally_memory(t);
            }
        }
        for buffer in self.storage_buffers.iter().flatten() {
            t.buffer(C::GpuBuffers, "gpu buffer", &buffer.buffer);
        }
        for view in self.arrays.iter().chain([&self.white_array]) {
            t.view(C::Textures, "texture array", view);
        }
        if let Some((header, pages)) = &self.lightmap {
            t.view(C::Textures, "baked lighting", header);
            if let Some(pages) = pages {
                t.view(C::Textures, "lightmaps", pages);
            }
        }
        if let Some(globals) = &self.globals_buffer {
            t.buffer(C::Other, "custom material globals", globals);
        }
        for material in self.materials.iter().chain(&self.freed_material) {
            t.buffer(C::Other, "material uniforms", &material.buffer);
            if let Some(extra) = &material.extra {
                t.buffer(C::Other, "custom material uniforms", &extra.buffer);
                for texture in extra.textures.iter().flatten() {
                    t.texture(C::Textures, "custom material texture", texture);
                }
            }
            for texture in &material.bindings.textures {
                t.texture(C::Textures, "material texture", texture);
            }
        }
    }

    /// Frees mesh `id`'s GPU memory; it draws nothing from now on.
    #[doc(hidden)]
    pub fn free_mesh(&mut self, id: u32) {
        if let Some(mesh) = self.meshes.get_mut(id as usize) {
            if let Some(allocation) = mesh.allocation.take() {
                self.mesh_arena.release(allocation);
            }
            mesh.buffers = None;
            mesh.parts = Vec::new();
            mesh.skin = None;
            mesh.gpu_buffer = None;
        }
    }
}

/// `data`'s corners as the GPU keeps them.
fn gpu_vertices(data: &MeshData) -> Vec<Vertex> {
    let normals = data.normals_or_computed();
    let mut vertices: Vec<Vertex> = (0..data.positions.len())
        .map(|i| Vertex {
            position: data.positions[i].to_array(),
            normal: packed_normal(normals[i]),
            uv: data.uvs.get(i).map_or([0.0; 2], |uv| uv.to_array()),
            color: data.colors.get(i).map_or(HALF_WHITE, |&c| half_color(linear(c))),
            uv1: data.uvs1.get(i).map_or([0; 2], |uv| packed_uv1(uv.to_array())),
        })
        .collect();
    super::tangents::fill(&mut vertices, data);
    vertices
}

/// Vertex and index buffers of a mesh's own (deformable meshes, and past
/// the arena's limit).
fn dedicated_buffers(
    device: &wgpu::Device,
    vertices: &[Vertex],
    indices: &[u32],
    vertex_usage: wgpu::BufferUsages,
) -> (wgpu::Buffer, wgpu::Buffer) {
    let vertices = device
        .uploading(Upload::Meshes)
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("3d vertices"),
            contents: bytemuck::cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX | vertex_usage,
        });
    let indices = device
        .uploading(Upload::Meshes)
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("3d indices"),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
    (vertices, indices)
}

/// Each part's index range where the mesh is drawn from (arena-global for
/// an arena mesh) and its material.
fn arena_parts(
    parts: &[(Range<u32>, Material)],
    allocation: Option<&super::mesh_arena::Allocation>,
) -> Vec<(Range<u32>, u32)> {
    let offset = allocation.map_or(0, |a| a.indices.start);
    parts
        .iter()
        .map(|(r, m)| (r.start + offset..r.end + offset, m.id))
        .collect()
}

/// The farthest corner's distance from the origin, and the box around the
/// corners (lowest, highest).
fn extent(data: &MeshData) -> (f32, (glam::Vec3, glam::Vec3)) {
    let radius = data.positions.iter().map(|p| p.length()).fold(0.0, f32::max);
    let bounds = data.positions.iter().fold(
        (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY)),
        |(low, high), &p| (low.min(p), high.max(p)),
    );
    (radius, bounds)
}

/// One corner of a mesh on the GPU: 36 bytes.
///
/// The normal and the second texture coordinates are compact (as most
/// engines keep them): the normal as four signed bytes (`Snorm8x4`, within
/// about a quarter of a degree), the second coordinates as half floats
/// (exact for small whole numbers, three decimal digits from 0 to 1). The
/// position and the first coordinates, which textures tile with, stay full
/// floats.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct Vertex {
    #[doc(hidden)]
    pub position: [f32; 3],
    /// The unit normal as signed bytes (-127 to 127 for -1 to 1), then
    /// the direction its texture's `u` grows in (see `tangents`).
    #[doc(hidden)]
    pub normal: [i8; 4],
    #[doc(hidden)]
    pub uv: [f32; 2],
    /// Linear RGBA as half floats (`half::f16` bits): red, green and blue
    /// above 1 for brighter than white.
    #[doc(hidden)]
    pub color: [u16; 4],
    /// The second texture coordinate set, as half floats (`half::f16` bits).
    #[doc(hidden)]
    pub uv1: [u16; 2],
}

impl Vertex {
    /// The normal as the shaders read it.
    #[doc(hidden)]
    pub fn normal(&self) -> glam::Vec3 {
        let [x, y, z, _] = self.normal;
        glam::Vec3::new(snorm8(x), snorm8(y), snorm8(z))
    }

    /// The second texture coordinates as the shaders read them (tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn uv1(&self) -> [f32; 2] {
        self.uv1.map(|h| half::f16::from_bits(h).to_f32())
    }
}

/// A signed byte as `Snorm8` reads it: -127 and -128 are both -1.
fn snorm8(v: i8) -> f32 {
    (f32::from(v) / 127.0).max(-1.0)
}

/// A normal as a vertex holds it (`Snorm8x4`): each part rounded to the
/// nearest 127th, like the shaders' `pack4x8snorm`; not a number is 0.
pub(super) fn packed_normal(n: glam::Vec3) -> [i8; 4] {
    let part = |v: f32| {
        if v.is_nan() {
            0
        } else {
            (v.clamp(-1.0, 1.0) * 127.0).round() as i8
        }
    };
    [part(n.x), part(n.y), part(n.z), 0]
}

/// Second texture coordinates as a vertex holds them (half floats).
pub(super) fn packed_uv1([u, v]: [f32; 2]) -> [u16; 2] {
    [half::f16::from_f32(u).to_bits(), half::f16::from_f32(v).to_bits()]
}

/// White, opaque: a corner of a mesh without colours.
const HALF_WHITE: [u16; 4] = [0x3C00; 4];

/// A linear colour as a vertex holds it: red, green and blue from 0 to the
/// largest half float (65504), alpha from 0 to 1; not a number is 0.
fn half_color([r, g, b, a]: [f32; 4]) -> [u16; 4] {
    let half = |v: f32, top: f32| half::f16::from_f32(if v.is_nan() { 0.0 } else { v.clamp(0.0, top) }).to_bits();
    [half(r, 65504.0), half(g, 65504.0), half(b, 65504.0), half(a, 1.0)]
}

pub(super) const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 5] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Float32x2, 8 => Float16x4, 9 => Float16x2];

pub(super) const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, // model matrix
    7 => Float32x4, // tint
];

/// An instance's custom value, in a vertex buffer of its own (see
/// `Instancing::Custom`).
pub(super) const CUSTOM_ATTRIBUTES: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![15 => Float32x4];

/// The custom values' buffer: one `vec4<f32>` an instance.
pub(super) const CUSTOM_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: 16,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &CUSTOM_ATTRIBUTES,
};

/// A moved model for the motion pass: the instance, then last frame's model
/// matrix.
pub(super) const MOVED_ATTRIBUTES: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
    3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, // model matrix
    7 => Float32x4, // tint
    10 => Float32x4, 11 => Float32x4, 12 => Float32x4, 13 => Float32x4, // last frame's matrix
];

/// For the motion pass, in a third vertex buffer: where each corner was in
/// the last frame, before the model matrix (a posed model's last pose; any
/// other mesh's own positions, read from its vertex buffer again).
pub(super) const PREVIOUS_POSITION_ATTRIBUTES: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![14 => Float32x3];

#[doc(hidden)]
pub struct GpuMesh {
    /// Dedicated buffers for deformable meshes and arena-limit fallback.
    #[doc(hidden)]
    pub buffers: Option<(wgpu::Buffer, wgpu::Buffer)>,
    pub(super) allocation: Option<super::mesh_arena::Allocation>,
    /// Index range and material of each part (arena-global for shared meshes).
    #[doc(hidden)]
    pub parts: Vec<(Range<u32>, u32)>,
    /// What skinning it needs, if it's skinned.
    #[doc(hidden)]
    pub skin: Option<skinning::GpuSkin>,
    pub(super) gpu_buffer: Option<(u32, u32)>,
    /// How far its farthest vertex is from its origin, in its own space
    /// (infinite when skinned: a pose moves its vertices). Where a
    /// see-through model can cover the screen (see `draw_order.rs`).
    #[doc(hidden)]
    pub radius: f32,
    /// The box around its vertices in its own space (lowest, highest
    /// corner; inverted with none): with the model's matrix, an oriented
    /// box on screen that is often tighter than `radius`'s sphere.
    #[doc(hidden)]
    pub bounds: (glam::Vec3, glam::Vec3),
}

pub(super) struct StorageBuffer {
    /// The `len` live elements, then (when it keeps them) the last frame's.
    #[doc(hidden)]
    pub buffer: wgpu::Buffer,
    #[doc(hidden)]
    pub read: wgpu::BindGroup,
    /// The live elements, for compute passes.
    #[doc(hidden)]
    pub write: wgpu::BindGroup,
    /// The whole buffer, for the copy of the last frame's elements; `None`
    /// when it keeps none (see `Graphics::set_gpu_buffer_motion`).
    #[doc(hidden)]
    pub past: Option<wgpu::BindGroup>,
    #[doc(hidden)]
    pub len: u32,
}

impl StorageBuffer {
    /// Whether it keeps the last frame's elements for the motion pass.
    pub(super) fn keeps_past(&self) -> bool {
        self.past.is_some()
    }
}

/// Copies a buffer's live elements (its first half) over its second.
const PAST_COPY: &str = "@group(0) @binding(0) var<storage, read_write> items: array<vec4<f32>>;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = arrayLength(&items) / 2u;
    if id.x < n {
        items[n + id.x] = items[id.x];
    }
}";

fn past_copy_pipeline(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> wgpu::ComputePipeline {
    let module = crate::render::shader_code::ShaderCode::new(device, Some("GPU buffer motion copy"), PAST_COPY);
    let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("GPU buffer motion copy"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("GPU buffer motion copy"),
        layout: Some(&layout),
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    })
}

#[derive(Clone)]
#[doc(hidden)]
pub struct GpuMaterial {
    #[doc(hidden)]
    pub buffer: wgpu::Buffer,
    #[doc(hidden)]
    pub bind_group: wgpu::BindGroup,
    /// Its bind group for shaders that read the terrain height map in a
    /// material slot ([`HeightMaterials`]): made once some shader does.
    height_group: Option<wgpu::BindGroup>,
    #[doc(hidden)]
    pub bindings: MaterialBindings,
    extra: Option<Box<ExtraMaterial>>,
    #[doc(hidden)]
    pub shader: u32,
    #[doc(hidden)]
    pub transparent: bool,
    pub(super) refracts: bool,
    #[doc(hidden)]
    pub in_front: InFront,
    /// Whether its own values can make it smooth enough to show what is on
    /// screen in it (its shader may too: `ShaderPipelines::sets_roughness`).
    #[doc(hidden)]
    pub glossy: bool,
    /// Whether its depth passes cut out pixels by alpha ([`Blend::Cutout`]).
    #[doc(hidden)]
    pub cutout: bool,
    #[doc(hidden)]
    pub double_sided: bool,
}

/// A material's bind groups (see `Resources::material_bind_groups`).
type MaterialGroups = (wgpu::BindGroup, Option<wgpu::BindGroup>, Option<wgpu::BindGroup>);

/// The materials' side of reading the terrain height map in a material slot
/// (`custom_array0`'s, see `shaders::height_in_material`), on a device
/// without the map's frame slot.
#[doc(hidden)]
pub struct HeightMaterials {
    /// The material layouts with the map in that slot, by
    /// `MaterialInputMode::layout_index` (none for a mode that doesn't fit).
    #[doc(hidden)]
    pub layouts: [Option<wgpu::BindGroupLayout>; 3],
    /// The map's image, or a stand-in without one.
    #[doc(hidden)]
    pub view: wgpu::TextureView,
    /// Whether every material has a bind group in those layouts: from the
    /// first shader that reads the map there.
    #[doc(hidden)]
    pub on: bool,
}

#[derive(Clone)]
struct ExtraMaterial {
    mode: MaterialInputMode,
    buffer: wgpu::Buffer,
    texture_ids: [Option<u32>; 2],
    array_id: Option<u32>,
    textures: Option<[wgpu::Texture; 2]>,
    array: Option<wgpu::TextureView>,
    /// Screen effects, compute passes and the built-in shader use the
    /// original group even when a material draws with the extended one.
    legacy: Option<wgpu::BindGroup>,
    /// An extended group temporarily replaced by the legacy group after a
    /// rejected shader. Restored if a hot reload subsequently succeeds.
    dormant: Option<wgpu::BindGroup>,
}

impl GpuMaterial {
    fn set_bind_groups(&mut self, (active, legacy, height): MaterialGroups) {
        self.bind_group = active;
        self.height_group = height;
        if let Some(extra) = &mut self.extra {
            extra.legacy = legacy;
            if extra.dormant.take().is_some() {
                self.use_legacy_inputs();
            }
        }
    }

    /// The bind group it draws with in pipelines of a set that reads the
    /// terrain height map in a material slot (`height_slot`) or not.
    pub(super) fn bind_group_for(&self, height_slot: bool) -> &wgpu::BindGroup {
        match &self.height_group {
            Some(group) if height_slot => group,
            _ => &self.bind_group,
        }
    }

    pub(super) fn base_bind_group(&self) -> &wgpu::BindGroup {
        self.extra
            .as_ref()
            .and_then(|extra| extra.legacy.as_ref())
            .unwrap_or(&self.bind_group)
    }

    pub(super) fn use_legacy_inputs(&mut self) {
        if let Some(extra) = &mut self.extra
            && extra.dormant.is_none()
            && let Some(base) = &extra.legacy
        {
            extra.dormant = Some(std::mem::replace(&mut self.bind_group, base.clone()));
        }
    }

    pub(super) fn restore_extra_inputs(&mut self) {
        if let Some(active) = self.extra.as_mut().and_then(|extra| extra.dormant.take()) {
            self.bind_group = active;
        }
    }

    pub(super) fn drop_extra_inputs(&mut self) {
        if let Some(extra) = self.extra.take()
            && let Some(legacy) = extra.legacy
        {
            self.bind_group = legacy;
        }
    }

    pub(super) fn texture_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.bindings
            .maps
            .iter()
            .chain(self.extra.iter().flat_map(|extra| extra.texture_ids.iter()))
            .filter_map(|id| *id)
    }

    pub(super) fn reads_texture_id(&self, id: u32) -> bool {
        self.texture_ids().any(|bound| bound == id)
    }
}

// Keep the resource identities as well as the requested handles: mip generation
// and reloads can replace a texture in place. Comparing these fixed arrays does
// not allocate or create views on uniform-only updates.
#[derive(Clone)]
#[doc(hidden)]
pub struct MaterialBindings {
    #[doc(hidden)]
    pub maps: MaterialTextures,
    #[doc(hidden)]
    pub array_ids: [Option<u32>; 3],
    #[doc(hidden)]
    pub layer: LayerBinding,
    #[doc(hidden)]
    pub textures: [wgpu::Texture; 6],
    #[doc(hidden)]
    pub arrays: [wgpu::TextureView; 3],
}

/// The sampler every material reads its images through: repeating,
/// trilinear, and anisotropic up to `anisotropy` samples (1, 2, 4, 8 or 16;
/// 1 is plain trilinear filtering). A software driver filters plainly at any
/// level: Mesa's reads black from an anisotropic sampler where the
/// coordinates don't change over the pixels (a mesh without any), and the
/// samples would cost it the most.
pub(super) fn material_sampler(device: &wgpu::Device, anisotropy: u16) -> wgpu::Sampler {
    let software = device.adapter_info().device_type == wgpu::DeviceType::Cpu;
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("3d material sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: if software { 1 } else { anisotropy.max(1) },
        ..Default::default()
    })
}

fn material_buffer(device: &wgpu::Device, contents: &[u8]) -> wgpu::Buffer {
    device
        .uploading(Upload::Materials)
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("3d material"),
            contents,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        })
}

/// How a layered material reads its two layer images (custom texture
/// slots 4 and 5, see `MaterialLayers`): each as data or as color, and
/// which maps read which (as its uniform's `layer_info` has them).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[doc(hidden)]
pub struct LayerBinding {
    #[doc(hidden)]
    pub linear: [bool; 2],
    /// Each map's slot (0 none, 1 or 2), two bits per map.
    #[doc(hidden)]
    pub packed: u32,
    /// Which of the two slots are read (bits 0 and 1).
    #[doc(hidden)]
    pub bound: u32,
}

impl LayerBinding {
    #[doc(hidden)]
    pub fn of(desc: &GpuMaterialDesc) -> Self {
        Self {
            linear: desc.linear_custom,
            packed: desc.uniform.layer_info[1],
            bound: desc.uniform.layer_info[2],
        }
    }

    /// The maps read from layer slot `slot` (1 or 2) are switched off.
    #[doc(hidden)]
    pub fn switch_off(&mut self, slot: u32) {
        for kind in 0..16 {
            if (self.packed >> (2 * kind)) & 3 == slot {
                self.packed &= !(3 << (2 * kind));
            }
        }
        self.bound &= !(1 << (slot - 1));
    }
}

/// A view of a whole texture array, as materials read it.
pub(super) fn array_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("3d texture array"),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

impl GpuMesh {
    #[doc(hidden)]
    pub fn buffers<'a>(
        &'a self,
        arena: &'a super::mesh_arena::MeshArena,
    ) -> Option<(&'a wgpu::Buffer, &'a wgpu::Buffer)> {
        if self.allocation.is_some() {
            arena.buffers()
        } else {
            self.buffers.as_ref().map(|(v, i)| (v, i))
        }
    }
}
