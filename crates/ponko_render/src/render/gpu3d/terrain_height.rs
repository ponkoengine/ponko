//! The terrain height map: one `R32Float` image of the ground's height under
//! a rectangle of the world, which material shaders read as
//! `ponko_terrain_height(xz)` (see `mesh.wgsl`).
//!
//! It is made when the game asks (`Graphics::create_terrain_height_map`),
//! bound in the frame bind groups (binding 11 of group 0, in the lit passes
//! and the shadow passes alike) and written a block at a time. A game that
//! never asks has no image: the binding holds a stand-in that already exists.
//!
//! **Format.** `R32Float`, one 32-bit float a texel, read with `textureLoad`
//! (the four texels around a point are blended in the shader), so it needs
//! neither the `FLOAT32_FILTERABLE` feature nor a sampler: every backend
//! samples it unfiltered, WebGL2 included. A texel holds its height minus the
//! height outside the map (`outside`): a texture starts zeroed, so a texel
//! nobody wrote reads as `outside` without an upload to fill it. What a
//! texel can tell apart is what an `f32` can tell apart at the height
//! stored: finer than 1 mm below 8 km above or below `outside`.
//!
//! **Slots.** The map is a texture the mesh pipelines sample in the vertex
//! and the fragment stage: the last of the sampled textures a stage reads
//! (`GpuLimits::terrain_height`), bound in the frame group. A device that has
//! no slot left for it there (any with 16 per stage: WebGL2 and a browser's
//! WebGPU) reads it in a material slot instead: a material shader that reads
//! the map has it in place of its first texture array (`custom_array0`,
//! which the engine never reads), in layouts that count as many textures
//! as the usual ones (see `shaders::height_in_material`). Its materials
//! draw with a bind group of their own in that layout
//! (`Resources::height_group`), made again when the map changes. A shader
//! that reads `custom_array0` itself, screen effects, the sky and compute
//! passes read no map there (the height outside, 0).

use super::Renderer3D;
use crate::error::{Error, ErrorKind};
use crate::render::capabilities::GpuLimits;
use crate::render::traffic::{Counted, Upload};
use crate::three::TerrainHeightMapDesc;

/// The made map: its image, and what it covers.
pub(super) struct TerrainHeightGpu {
    #[doc(hidden)]
    pub desc: TerrainHeightMapDesc,
    texture: wgpu::Texture,
}

/// The material binding a material shader reads the map in where the frame
/// group has no slot for it: its first texture array's (`custom_array0`).
pub(super) const MATERIAL_SLOT: u32 = 8;

/// The material layouts' entry for the map in [`MATERIAL_SLOT`]: as the
/// frame group's (`targets::frame_entries`), unfiltered, in the vertex and
/// the fragment stage.
pub(super) fn material_slot_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: MATERIAL_SLOT,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl TerrainHeightGpu {
    /// The image, for the GPU memory report and tests.
    #[doc(hidden)]
    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }
}

impl Renderer3D {
    /// Makes the terrain height map `desc` describes (the previous one is
    /// replaced), reading as `desc.outside` everywhere until written.
    ///
    /// # Errors
    ///
    /// A message naming the limit that makes it impossible on this device:
    /// the image wider than the device's textures go.
    #[doc(hidden)]
    pub fn create_terrain_height_map(
        &mut self,
        device: &wgpu::Device,
        desc: TerrainHeightMapDesc,
    ) -> Result<(), Error> {
        let limits = GpuLimits::of(device);
        let widest = limits.max_texture_dimension_2d;
        if desc.texels.iter().any(|&n| n > widest) {
            return Err(Error::new(
                ErrorKind::Limit,
                format!(
                    "a {} x {} texel height map is wider than this device's textures go \
                     (max_texture_dimension_2d is {widest}); use fewer texels and a larger spacing",
                    desc.texels[0], desc.texels[1]
                ),
            ));
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d terrain height map"),
            size: wgpu::Extent3d {
                width: desc.texels[0],
                height: desc.texels[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.frame_sources.height_view = texture.create_view(&Default::default());
        self.terrain_height = Some(TerrainHeightGpu { desc, texture });
        self.rebind_terrain_height(device);
        Ok(())
    }

    /// Moves the map by `-delta`: its corner, and its heights through the
    /// height outside (each texel holds its height minus that).
    pub(crate) fn shift_terrain_height(&mut self, delta: glam::Vec3) {
        if let Some(map) = &mut self.terrain_height {
            map.desc.shift_origin(delta);
        }
    }

    /// Frees the terrain height map: the shaders read no map again.
    #[doc(hidden)]
    pub fn free_terrain_height_map(&mut self, device: &wgpu::Device) {
        if self.terrain_height.take().is_none() {
            return;
        }
        // The probes' stand-in: nothing is read where there is no map.
        self.frame_sources.height_view = self.no_gi.clone();
        self.rebind_terrain_height(device);
    }

    /// Makes the materials' bind groups in the map's material-slot layouts
    /// from now on (see [`HeightMaterials`](super::resources::HeightMaterials)),
    /// for a set of pipelines that reads the map there.
    pub(super) fn height_slot_used(&mut self, device: &wgpu::Device, height_slot: bool) {
        if height_slot {
            self.resources.make_height_groups(device);
        }
    }

    /// Writes a `size` block of texels at `at` (heights minus `outside`,
    /// row after row): only the block is uploaded.
    #[doc(hidden)]
    pub fn write_terrain_heights(&mut self, queue: &wgpu::Queue, at: [u32; 2], size: [u32; 2], texels: &[f32]) {
        let Some(map) = &self.terrain_height else {
            return;
        };
        // `Graphics` only passes blocks of the map (`TerrainHeightMapDesc::block`); a
        // block that isn't one would be a validation error on the queue.
        let inside = at[0] + size[0] <= map.desc.texels[0] && at[1] + size[1] <= map.desc.texels[1];
        if !inside || texels.len() != size[0] as usize * size[1] as usize {
            return;
        }
        queue.uploading(Upload::Textures).write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &map.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: at[0],
                    y: at[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(texels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size[0]),
                rows_per_image: Some(size[1]),
            },
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
        // A shadow cached from the old ground may be of moved geometry.
        self.shadow_cache.invalidate();
    }

    /// What the frame uniform says of the map (`FrameUniform::terrain_height`):
    /// zeros without one.
    pub(super) fn terrain_height_uniform(&self) -> [[f32; 4]; 2] {
        match &self.terrain_height {
            Some(TerrainHeightGpu { desc, .. }) => {
                let [nx, nz] = desc.texels;
                [
                    [desc.corner.x, desc.corner.y, 1.0 / desc.size.x, 1.0 / desc.size.y],
                    [(nx - 1) as f32, (nz - 1) as f32, desc.outside, 0.0],
                ]
            }
            None => [[0.0; 4]; 2],
        }
    }

    /// Makes the frame bind groups, and the shadow passes', again after the
    /// map's image changed.
    fn rebind_terrain_height(&mut self, device: &wgpu::Device) {
        // Without the frame slot, materials read it in a material slot.
        let view = self.frame_sources.height_view.clone();
        self.resources.set_height_view(device, &view);
        self.rebind_frames(device);
        let view = self.terrain_height.as_ref().map(|_| &self.frame_sources.height_view);
        self.shadows.bind_group = self.shadows.stand_ins.bind_group(device, view);
        // Cached shadow maps were drawn with the old ground.
        self.shadow_cache.invalidate();
    }
}
