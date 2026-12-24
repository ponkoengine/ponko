//! The memory the pictures lie in: the GPU's own on macOS (`IOSurface`), a
//! file that both processes have in memory elsewhere.

use std::path::{Path, PathBuf};

use memmap2::{MmapMut, MmapOptions};

use super::{Place, SLOTS};

/// The game draws this, and the host reads the same bytes as they are.
pub(crate) const DRAWN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
#[cfg(feature = "embed")]
pub(crate) const READ: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// `PONKO_SHOWN_COPY=1`: through the computer's memory on macOS too, to try
/// that and to measure it.
const COPY: &str = "PONKO_SHOWN_COPY";

fn descriptor(
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("shown game"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    }
}

/// The bytes of a line of a picture in a buffer, as the GPU copies them.
fn row(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// The game's side: what it draws into.
pub(crate) struct Canvas {
    pub size: (u32, u32),
    pub textures: Vec<wgpu::Texture>,
    pub place: Place,
    copy: Option<Copy>,
}

struct Copy {
    file: std::sync::Arc<Shared>,
    buffers: Vec<wgpu::Buffer>,
}

/// A picture on its way through the computer's memory.
pub(crate) struct Copying {
    buffer: wgpu::Buffer,
    file: std::sync::Arc<Shared>,
    slot: usize,
}

impl Canvas {
    pub(crate) fn new(device: &wgpu::Device, size: (u32, u32)) -> std::io::Result<Self> {
        #[cfg(target_os = "macos")]
        if !std::env::var(COPY).is_ok_and(|v| v == "1")
            && let Some((textures, ids)) = mac::canvas(device, size)
        {
            return Ok(Self {
                size,
                textures,
                place: Place::Surfaces(ids),
                copy: None,
            });
        }
        let _ = COPY;
        let row = row(size.0);
        let file = Shared::create(row as usize * size.1 as usize * SLOTS)?;
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let textures = (0..SLOTS).map(|_| device.create_texture(&descriptor(size, DRAWN, usage)));
        let buffer = |_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("shown game"),
                size: u64::from(row) * u64::from(size.1),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        };
        Ok(Self {
            size,
            textures: textures.collect(),
            place: Place::File {
                path: file.path.clone(),
                row,
            },
            copy: Some(Copy {
                file: std::sync::Arc::new(file),
                buffers: (0..SLOTS).map(buffer).collect(),
            }),
        })
    }

    /// Has the picture in `slot` copied, where that is needed. The submission
    /// to wait for, and what to do then.
    pub(crate) fn hand_over(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: usize,
    ) -> Option<(wgpu::SubmissionIndex, Copying)> {
        let copy = self.copy.as_ref()?;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            self.textures[slot].as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &copy.buffers[slot],
                layout: layout(row(self.size.0), self.size.1),
            },
            self.textures[slot].size(),
        );
        let submitted = queue.submit([encoder.finish()]);
        copy.buffers[slot].slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let copying = Copying {
            buffer: copy.buffers[slot].clone(),
            file: copy.file.clone(),
            slot,
        };
        Some((submitted, copying))
    }
}

impl Copying {
    /// Once the GPU is done: into the memory the host sees.
    pub(crate) fn finish(self) {
        if let Ok(bytes) = self.buffer.slice(..).get_mapped_range() {
            self.file.write(self.slot * bytes.len(), &bytes);
        }
        self.buffer.unmap();
    }
}

fn layout(row: u32, height: u32) -> wgpu::TexelCopyBufferLayout {
    wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(row),
        rows_per_image: Some(height),
    }
}

/// The host's side: what it shows.
#[cfg(feature = "embed")]
pub(crate) struct Gallery {
    pub textures: Vec<wgpu::Texture>,
    size: (u32, u32),
    copy: Option<(Shared, u32)>,
}

#[cfg(feature = "embed")]
impl Gallery {
    pub(crate) fn open(device: &wgpu::Device, size: (u32, u32), place: &Place) -> Result<Self, String> {
        match place {
            #[cfg(target_os = "macos")]
            Place::Surfaces(ids) => Ok(Self {
                textures: mac::gallery(device, size, ids).ok_or("the system doesn't give its pictures away")?,
                size,
                copy: None,
            }),
            #[cfg(not(target_os = "macos"))]
            Place::Surfaces(_) => Err("its pictures are made for another system".into()),
            Place::File { path, row: given } => {
                let row = row(size.0);
                let all = row as usize * size.1 as usize * SLOTS;
                let file = Shared::open(path, all).map_err(|e| format!("{}: {e}", path.display()))?;
                if *given != row {
                    return Err("its pictures have another shape than they say".into());
                }
                let usage = wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC;
                let textures = (0..SLOTS).map(|_| device.create_texture(&descriptor(size, READ, usage)));
                Ok(Self {
                    textures: textures.collect(),
                    size,
                    copy: Some((file, row)),
                })
            }
        }
    }

    /// The picture in `slot` is finished: takes it to the GPU, where it isn't
    /// there already.
    pub(crate) fn take(&self, queue: &wgpu::Queue, slot: usize) {
        if let (Some((file, row)), Some(texture)) = (&self.copy, self.textures.get(slot)) {
            let one = *row as usize * self.size.1 as usize;
            let bytes = &file.memory[slot * one..(slot + 1) * one];
            queue.write_texture(
                texture.as_image_copy(),
                bytes,
                layout(*row, self.size.1),
                texture.size(),
            );
        }
    }
}

/// A file in the memory of both processes. It is gone from the disk as soon
/// as both have it, and at the latest with the game.
struct Shared {
    path: PathBuf,
    memory: MmapMut,
}

impl Shared {
    fn create(length: usize) -> std::io::Result<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // A folder that is never written to a disk, where there is one.
        let memory = Path::new("/dev/shm");
        let folder = if memory.is_dir() {
            memory.to_path_buf()
        } else {
            std::env::temp_dir()
        };
        let path = folder.join(format!("ponko-shown-{}-{number}", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        // Kept in memory as long as there is room.
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::attributes(&mut options, 0x100);
        let _ = std::fs::remove_file(&path);
        let file = options.open(&path)?;
        file.set_len(length as u64)?;
        Self::map(path, &file, length)
    }

    #[cfg(feature = "embed")]
    fn open(path: &Path, length: usize) -> std::io::Result<Self> {
        let file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
        if file.metadata()?.len() < length as u64 {
            return Err(std::io::Error::other("it is too short"));
        }
        let shared = Self::map(path.to_path_buf(), &file, length)?;
        // Both have it now. Windows keeps the name while they do.
        let _ = std::fs::remove_file(path);
        Ok(shared)
    }

    fn map(path: PathBuf, file: &std::fs::File, length: usize) -> std::io::Result<Self> {
        // SAFETY: the file is at least `length` long and nobody makes it
        // shorter: it is this module's own, under a name with the process's
        // number, and open to this user alone. The other process writes a
        // slot only while this one doesn't read it (`shown.rs`).
        let memory = unsafe { MmapOptions::new().len(length).map_mut(file)? };
        Ok(Self { path, memory })
    }

    /// Only the thread that finishes pictures writes, one slot at a time.
    fn write(&self, at: usize, bytes: &[u8]) {
        if at.checked_add(bytes.len()).is_none_or(|end| end > self.memory.len()) {
            return;
        }
        // SAFETY: inside the mapping (above), which is writable. The slot is
        // this process's until the host hears that it is finished, and no
        // reference into the mapping exists on this side.
        unsafe {
            let to = self.memory.as_ptr().cast_mut().add(at);
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2_06::rc::Retained;
    use objc2_06::runtime::ProtocolObject;
    use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
    use objc2_io_surface::{
        IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfaceWidth,
    };
    use objc2_metal::{MTLDevice, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage};

    #[cfg(feature = "embed")]
    use super::READ;
    use super::{DRAWN, SLOTS, descriptor};

    type Metal = wgpu::hal::api::Metal;

    /// Pictures to draw into, and what another process finds them by.
    pub(super) fn canvas(device: &wgpu::Device, size: (u32, u32)) -> Option<(Vec<wgpu::Texture>, Vec<u32>)> {
        let mut textures = Vec::with_capacity(SLOTS);
        let mut ids = Vec::with_capacity(SLOTS);
        for _ in 0..SLOTS {
            let surface = surface(size)?;
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
            textures.push(texture(device, &surface, size, DRAWN, usage)?);
            ids.push(surface.id());
        }
        Some((textures, ids))
    }

    /// The same pictures in the process that shows them.
    #[cfg(feature = "embed")]
    pub(super) fn gallery(device: &wgpu::Device, size: (u32, u32), ids: &[u32]) -> Option<Vec<wgpu::Texture>> {
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let one = |&id: &u32| {
            let surface = IOSurfaceRef::lookup(id)?;
            let fits = surface.width() == size.0 as usize && surface.height() == size.1 as usize;
            texture(device, fits.then_some(&*surface)?, size, READ, usage)
        };
        ids.iter().map(one).collect()
    }

    fn surface(size: (u32, u32)) -> Option<CFRetained<IOSurfaceRef>> {
        let number = |n: u32| CFNumber::new_i64(i64::from(n));
        let (width, height, bytes) = (number(size.0), number(size.1), number(4));
        let format = number(u32::from_be_bytes(*b"RGBA"));
        // Found by its id from another process. Apple would rather have it
        // sent through a Mach port; where this is refused one day, the
        // pictures go through the computer's memory instead.
        let global = CFString::from_static_str("IOSurfaceIsGlobal");
        // SAFETY: constants of the system's library.
        let keys: [&CFString; 5] = unsafe {
            [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfacePixelFormat,
                &global,
            ]
        };
        let values: [&CFType; 5] = [&width, &height, &bytes, &format, CFBoolean::new(true)];
        let properties = CFDictionary::from_slices(&keys, &values);
        // SAFETY: each key has the kind of value the system documents for it.
        let surface = unsafe { IOSurfaceRef::new(properties.as_opaque()) }?;
        // Another process has to find it, or it is of no use.
        IOSurfaceRef::lookup(surface.id()).map(|_| surface)
    }

    fn texture(
        device: &wgpu::Device,
        surface: &IOSurfaceRef,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> Option<wgpu::Texture> {
        let raw_format = if format == DRAWN {
            objc2_metal::MTLPixelFormat::RGBA8Unorm_sRGB
        } else {
            objc2_metal::MTLPixelFormat::RGBA8Unorm
        };
        // SAFETY: the descriptor has the surface's size and bytes per pixel.
        // The guard of the device ends before wgpu is called again.
        let raw: Retained<ProtocolObject<dyn MTLTexture>> = unsafe {
            let hal = device.as_hal::<Metal>()?;
            let about = MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                raw_format,
                size.0 as usize,
                size.1 as usize,
                false,
            );
            about.setUsage(if usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT) {
                MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead
            } else {
                MTLTextureUsage::ShaderRead
            });
            hal.raw_device()
                .newTextureWithDescriptor_iosurface_plane(&about, surface, 0)?
        };
        // SAFETY: `raw` was made on this device with this format and size,
        // and holds on to its surface as long as it lives.
        unsafe {
            let hal = wgpu::hal::metal::Device::texture_from_raw(
                raw,
                format,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width: size.0,
                    height: size.1,
                    depth: 1,
                },
                None,
            );
            let state = if usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT) {
                wgpu::TextureUses::COLOR_TARGET
            } else {
                wgpu::TextureUses::RESOURCE
            };
            Some(device.create_texture_from_hal::<Metal>(hal, &descriptor(size, format, usage), state))
        }
    }
}
