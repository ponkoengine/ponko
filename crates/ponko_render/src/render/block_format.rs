//! Block-compressed textures (BC, ETC2, ASTC) as the GPU takes them. Files of
//! them are read in `compressed.rs`.

/// A block-compressed GPU format. Every one has 4 x 4 pixel blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[doc(hidden)]
pub enum BlockFormat {
    /// RGB with 1-bit alpha, 8 bytes a block.
    Bc1,
    /// RGBA with explicit 4-bit alpha.
    Bc2,
    /// RGBA with interpolated alpha.
    Bc3,
    /// One channel (masks), 8 bytes a block.
    Bc4,
    /// Two channels (normal maps).
    Bc5,
    /// High-quality RGBA.
    Bc7,
    /// ETC2 RGB, 8 bytes a block.
    Etc2Rgb8,
    /// ETC2 RGBA.
    Etc2Rgba8,
    /// EAC one channel, 8 bytes a block.
    EacR11,
    /// EAC two channels.
    EacRg11,
    /// ASTC with 4 x 4 blocks.
    Astc4x4,
}

/// The pixel size of every [`BlockFormat`]'s block.
#[doc(hidden)]
pub const BLOCK: u32 = 4;

impl BlockFormat {
    /// Bytes of one 4 x 4 block.
    #[doc(hidden)]
    pub fn block_bytes(self) -> u32 {
        match self {
            BlockFormat::Bc1 | BlockFormat::Bc4 | BlockFormat::Etc2Rgb8 | BlockFormat::EacR11 => 8,
            _ => 16,
        }
    }

    /// Whether a GPU with `gpu` samples it.
    #[doc(hidden)]
    pub fn sampled_by(self, gpu: GpuFormats) -> bool {
        match self {
            BlockFormat::Bc1
            | BlockFormat::Bc2
            | BlockFormat::Bc3
            | BlockFormat::Bc4
            | BlockFormat::Bc5
            | BlockFormat::Bc7 => gpu.bc,
            BlockFormat::Etc2Rgb8 | BlockFormat::Etc2Rgba8 | BlockFormat::EacR11 | BlockFormat::EacRg11 => gpu.etc2,
            BlockFormat::Astc4x4 => gpu.astc,
        }
    }

    /// Whether it holds only red and green (a normal map's X and Y).
    #[doc(hidden)]
    pub fn two_channel(self) -> bool {
        matches!(self, BlockFormat::Bc5 | BlockFormat::EacRg11)
    }

    /// Whether it has an sRGB variant (the one- and two-channel ones don't).
    #[doc(hidden)]
    pub fn has_srgb(self) -> bool {
        !matches!(
            self,
            BlockFormat::Bc4 | BlockFormat::Bc5 | BlockFormat::EacR11 | BlockFormat::EacRg11
        )
    }

    /// Its name in messages, such as `"BC7"`.
    #[doc(hidden)]
    pub fn name(self) -> &'static str {
        match self {
            BlockFormat::Bc1 => "BC1",
            BlockFormat::Bc2 => "BC2",
            BlockFormat::Bc3 => "BC3",
            BlockFormat::Bc4 => "BC4",
            BlockFormat::Bc5 => "BC5",
            BlockFormat::Bc7 => "BC7",
            BlockFormat::Etc2Rgb8 => "ETC2 RGB",
            BlockFormat::Etc2Rgba8 => "ETC2 RGBA",
            BlockFormat::EacR11 => "EAC R11",
            BlockFormat::EacRg11 => "EAC RG11",
            BlockFormat::Astc4x4 => "ASTC 4x4",
        }
    }

    /// Bytes of a `width` x `height` image (blocks at the edges count whole).
    #[doc(hidden)]
    pub fn level_bytes(self, width: u32, height: u32) -> u64 {
        u64::from(width.div_ceil(BLOCK)) * u64::from(height.div_ceil(BLOCK)) * u64::from(self.block_bytes())
    }
}

/// Which block-compressed format families the GPU samples (its wgpu
/// `TEXTURE_COMPRESSION_*` features).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub struct GpuFormats {
    /// BC1-BC7 (desktop GPUs, Apple silicon).
    pub bc: bool,
    /// ETC2 and EAC (mobile GPUs, most WebGL2 on phones).
    pub etc2: bool,
    /// ASTC (mobile GPUs, Apple silicon).
    pub astc: bool,
}

impl GpuFormats {
    /// Every family: headless runs, where nothing is decoded for a GPU.
    #[doc(hidden)]
    pub const ALL: GpuFormats = GpuFormats {
        bc: true,
        etc2: true,
        astc: true,
    };
}

/// A texture in a GPU block format, as the file had it (or as UASTC was
/// transcoded to).
#[derive(Clone, Debug, PartialEq)]
#[doc(hidden)]
pub struct CompressedImage {
    pub width: u32,
    pub height: u32,
    pub format: BlockFormat,
    /// Colors (sampled through sRGB decoding) or data (as stored).
    pub srgb: bool,
    /// Mip levels, largest first: each one's blocks, row by row.
    pub levels: Vec<Vec<u8>>,
}

impl CompressedImage {
    /// The size of mip level `level`.
    #[doc(hidden)]
    pub fn level_size(&self, level: usize) -> (u32, u32) {
        ((self.width >> level).max(1), (self.height >> level).max(1))
    }

    /// Bytes on the GPU: every level.
    #[doc(hidden)]
    pub fn bytes(&self) -> u64 {
        self.levels.iter().map(|l| l.len() as u64).sum()
    }

    /// The first level with no side above `limit` that a GPU texture can
    /// start at, or the smallest there is; `None` for the whole image.
    #[doc(hidden)]
    pub fn first_within(&self, limit: Option<u32>) -> Option<usize> {
        let halvings = halvings(self.width, self.height, limit) as usize;
        let last = halvings.min(self.levels.len().saturating_sub(1));
        (1..=last).rev().find(|&level| {
            let (w, h) = self.level_size(level);
            block_aligned(w, h)
        })
    }

    /// The same texture from mip level `first` down: a smaller resolution
    /// for streaming, with its own mipmaps.
    #[doc(hidden)]
    pub fn starting_at_level(&self, first: usize) -> CompressedImage {
        let (width, height) = self.level_size(first);
        CompressedImage {
            width,
            height,
            format: self.format,
            srgb: self.srgb,
            levels: self.levels[first..].to_vec(),
        }
    }
}

/// Whether a GPU texture can start at a `width` x `height` level of a block
/// format: whole blocks only.
#[doc(hidden)]
pub fn block_aligned(width: u32, height: u32) -> bool {
    width.is_multiple_of(BLOCK) && height.is_multiple_of(BLOCK)
}

/// How many times an image of `width` x `height` is halved to have no side
/// above `limit`.
#[doc(hidden)]
pub fn halvings(width: u32, height: u32, limit: Option<u32>) -> u32 {
    let longest = width.max(height);
    limit.map_or(0, |limit| (0..32).find(|n| longest >> n <= limit).unwrap_or(0))
}
