//! Camera-local light textures, grown only when a new high-water mark is reached.

use crate::render::traffic::{Counted, Upload};
use crate::three::Shelter;
use crate::three::lights::{LIST_WIDTH, LightGrid};
use crate::three::projected::{DECAL_TEXELS, DecalGrid};

#[doc(hidden)]
pub struct LightTextures {
    pub records: wgpu::Texture,
    pub indices: wgpu::Texture,
    pub records_view: wgpu::TextureView,
    pub indices_view: wgpu::TextureView,
    /// What the four writes (lights, decals; light lists, decal lists)
    /// last put where, to skip those that would write the same again.
    written: [Written; 4],
    /// Where the roofs' heights are (see [`shelter_rows`]) and what they are.
    roofs: Option<(u32, std::sync::Arc<[f32]>)>,
    roof_words: Vec<f32>,
    /// The roofs as the frame uniform says where they are
    /// (`FrameUniform::weather_shelter`), from the world's zero.
    pub shelter: [[f32; 4]; 2],
    /// The lights and decals measured from a render origin (camera-relative
    /// rendering), kept so a frame allocates nothing once warm.
    moved_lights: Vec<crate::three::lights::GpuLight>,
    moved_decals: Vec<crate::three::projected::GpuDecal>,
}

/// One region of a light texture as last written: its first row and data.
#[derive(Default)]
struct Written {
    row: u32,
    mirror: crate::render::traffic::Mirror,
}
impl LightTextures {
    pub fn new(device: &wgpu::Device) -> Self {
        // Four texels per light, then eight per decal.
        let records = texture(
            device,
            "punctual lights",
            DECAL_TEXELS as u32,
            1,
            wgpu::TextureFormat::Rgba32Float,
        );
        let indices = texture(
            device,
            "light clusters",
            LIST_WIDTH as u32,
            8,
            wgpu::TextureFormat::R32Uint,
        );
        let records_view = records.create_view(&Default::default());
        let indices_view = indices.create_view(&Default::default());
        Self {
            records,
            indices,
            records_view,
            indices_view,
            written: Default::default(),
            roofs: None,
            roof_words: Vec::new(),
            shelter: [[0.0; 4]; 2],
            moved_lights: Vec::new(),
            moved_decals: Vec::new(),
        }
    }
    /// True when bindings must be rebuilt (growth only). Lights come first
    /// in both textures, then the decals' rows, and in the lists the heights
    /// of the roofs that surfaces are dry under. `origin`: camera-relative
    /// rendering's render origin (zero with it off), which the lights'
    /// positions and the decals' boxes are measured from.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (grid, decals, shelter): (&LightGrid, &DecalGrid, Option<&Shelter>),
        origin: glam::Vec3,
    ) -> bool {
        let (lights_data, decal_data): (&[u8], &[u8]) = if origin == glam::Vec3::ZERO {
            (
                bytemuck::cast_slice(&grid.lights),
                bytemuck::cast_slice(&decals.records),
            )
        } else {
            self.moved_lights.clear();
            self.moved_lights.extend(grid.lights.iter().map(|l| {
                let mut l = *l;
                for i in 0..3 {
                    l.position_range[i] -= origin[i];
                }
                l
            }));
            self.moved_decals.clear();
            self.moved_decals.extend(decals.records.iter().map(|d| {
                let mut d = *d;
                // Each row maps a world point to the box: from the origin,
                // its constant takes the row times the origin (in f64).
                for row in &mut d.to_box {
                    let shift = f64::from(row[0]) * f64::from(origin.x)
                        + f64::from(row[1]) * f64::from(origin.y)
                        + f64::from(row[2]) * f64::from(origin.z);
                    row[3] = (f64::from(row[3]) + shift) as f32;
                }
                d
            }));
            (
                bytemuck::cast_slice(&self.moved_lights),
                bytemuck::cast_slice(&self.moved_decals),
            )
        };
        let light_rows = grid.lights.len() as u32;
        let list_rows = (grid.lists.len() / LIST_WIDTH) as u32;
        let lists_end = list_rows + (decals.lists.len() / LIST_WIDTH) as u32;
        let shelter = shelter.and_then(|shelter| {
            let rows = shelter_rows(lists_end, shelter);
            // A grid too large for this GPU keeps nothing dry.
            (rows.end <= device.limits().max_texture_dimension_2d).then_some((shelter, rows))
        });
        let mut changed = false;
        for (target, view, height) in [
            (
                &mut self.records,
                &mut self.records_view,
                (light_rows + decals.records.len() as u32).max(1),
            ),
            (
                &mut self.indices,
                &mut self.indices_view,
                shelter.as_ref().map_or(lists_end, |(_, rows)| rows.end).max(1),
            ),
        ] {
            if height > target.height() {
                let height = height.next_power_of_two();
                super::traffic::reallocated();
                assert!(
                    height <= device.limits().max_texture_dimension_2d,
                    "ponko: more point lights, spot lights and decals in view than this GPU can index; use fewer of them at once"
                );
                *target = texture(device, "grown light data", target.width(), height, target.format());
                *view = target.create_view(&Default::default());
                changed = true;
            }
        }
        if changed {
            // New textures: nothing in them yet.
            for w in &mut self.written {
                w.mirror.forget();
            }
            self.roofs = None;
        }
        let [lights, decal_records, lists, decal_lists] = &mut self.written;
        write(queue, lights, &self.records, 0, 4, lights_data, light_rows, 64);
        write(
            queue,
            decal_records,
            &self.records,
            light_rows,
            DECAL_TEXELS as u32,
            decal_data,
            decals.records.len() as u32,
            DECAL_TEXELS as u32 * 16,
        );
        write(
            queue,
            lists,
            &self.indices,
            0,
            LIST_WIDTH as u32,
            bytemuck::cast_slice(&grid.lists),
            list_rows,
            LIST_WIDTH as u32 * 4,
        );
        write(
            queue,
            decal_lists,
            &self.indices,
            list_rows,
            LIST_WIDTH as u32,
            bytemuck::cast_slice(&decals.lists),
            (decals.lists.len() / LIST_WIDTH) as u32,
            LIST_WIDTH as u32 * 4,
        );
        self.write_shelter(queue, shelter);
        changed
    }

    /// Writes the roofs' heights into their rows of the light lists, unless
    /// they are there, and says where they are.
    fn write_shelter(&mut self, queue: &wgpu::Queue, shelter: Option<(&Shelter, std::ops::Range<u32>)>) {
        /// The engine's own grid ends over this many cells.
        const END: f32 = 8.0;
        let Some((Shelter { cover, by_hand }, rows)) = shelter else {
            self.shelter = [[0.0; 4]; 2];
            return;
        };
        self.shelter = [
            [
                cover.corner.x,
                cover.corner.y,
                1.0 / cover.cell,
                if *by_hand { 0.0 } else { END },
            ],
            [
                cover.columns as f32,
                cover.rows() as f32,
                cover.base,
                (rows.start as usize * LIST_WIDTH) as f32,
            ],
        ];
        let there = |(row, heights): &(u32, std::sync::Arc<[f32]>)| {
            *row == rows.start && std::sync::Arc::ptr_eq(heights, &cover.heights)
        };
        if self.roofs.as_ref().is_some_and(there) {
            return;
        }
        // Endless heights would be up to each GPU's arithmetic.
        let bounded = |h: &f32| if h.is_nan() { -1e9 } else { h.clamp(-1e9, 1e9) };
        self.roof_words.clear();
        self.roof_words.extend(cover.heights.iter().map(bounded));
        self.roof_words.resize(rows.len() * LIST_WIDTH, -1e9);
        queue.uploading(Upload::Lights).write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: 0,
                    y: rows.start,
                    z: 0,
                },
                ..self.indices.as_image_copy()
            },
            bytemuck::cast_slice(&self.roof_words),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(LIST_WIDTH as u32 * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: LIST_WIDTH as u32,
                height: rows.len() as u32,
                depth_or_array_layers: 1,
            },
        );
        self.roofs = Some((rows.start, cover.heights.clone()));
    }
}

/// The rows of the light lists the roofs' heights are in, after the lists
/// that end at `lists_end`: a little farther, so a lamp more or less rarely
/// moves them.
fn shelter_rows(lists_end: u32, shelter: &Shelter) -> std::ops::Range<u32> {
    let first = lists_end.next_multiple_of(32);
    first..first.saturating_add(shelter.cover.heights.len().div_ceil(LIST_WIDTH) as u32)
}
fn texture(device: &wgpu::Device, label: &str, width: u32, height: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}
/// Writes `height` rows of `data` from `first_row`, unless `written` says
/// they're already there.
#[allow(clippy::too_many_arguments)]
fn write(
    queue: &wgpu::Queue,
    written: &mut Written,
    texture: &wgpu::Texture,
    first_row: u32,
    width: u32,
    data: &[u8],
    height: u32,
    row: u32,
) {
    if height == 0 {
        return;
    }
    if written.row != first_row {
        written.mirror.forget();
        written.row = first_row;
    }
    let mut changed = false;
    written.mirror.sync(0, data, data.len(), |_, _| changed = true);
    if !changed {
        return;
    }
    queue.uploading(Upload::Lights).write_texture(
        wgpu::TexelCopyTextureInfo {
            origin: wgpu::Origin3d {
                x: 0,
                y: first_row,
                z: 0,
            },
            ..texture.as_image_copy()
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(row),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

impl LightTextures {
    /// Counts the light and decal grids under `class` (see `memory.rs`).
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally, class: crate::render::memory::MemoryClass) {
        t.texture(class, "light grid records", &self.records);
        t.texture(class, "light grid indices", &self.indices);
    }
}
