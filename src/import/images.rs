//! What `import.json` says of images, given to their textures.

use glam::Vec2;

use super::{Filter, ImageSettings};
use crate::texture::{Look, Texture, TextureFilter};

impl ImageSettings {
    /// The longest side the image is kept at, if there is one.
    pub(crate) fn limit(&self) -> Option<u32> {
        self.limit
    }

    fn look(&self) -> Look {
        Look {
            scale: self.scale.unwrap_or(1.0),
            pivot: self.pivot.map(Vec2::from),
            corners: self.corners.unwrap_or(0.0),
        }
    }
}

/// How many times an image of `width` x `height` is halved to have no side
/// above `limit`.
pub(crate) fn halvings(width: u32, height: u32, limit: Option<u32>) -> u32 {
    let longest = width.max(height);
    limit.map_or(0, |limit| (0..32).find(|n| longest >> n <= limit).unwrap_or(0))
}

/// # What an image is meant to be
impl crate::gfx::Graphics {
    /// What is said of the image `path`.
    pub(crate) fn image_settings(&self, path: &str) -> Result<ImageSettings, crate::error::Error> {
        self.imports.image(&self.asset_sources, &self.watcher, path)
    }

    /// Has `texture` be what is said of its image. What nothing is said of
    /// stays as the game set it, unless it was said before.
    pub(crate) fn dress_texture(&mut self, texture: Texture, settings: &ImageSettings) {
        let filter = match settings.filter {
            Some(Filter::Nearest) => Some(TextureFilter::Nearest),
            Some(Filter::Linear) => Some(TextureFilter::Linear),
            None => self.filter_said.contains(&texture.id).then_some(self.default_filter),
        };
        if settings.filter.is_some() {
            self.filter_said.insert(texture.id);
        } else {
            self.filter_said.remove(&texture.id);
        }
        self.set_texture_repeat(texture, settings.repeat.unwrap_or(false));
        if let Some(filter) = filter {
            self.set_texture_filter(texture, filter);
        }
        self.resized.set_look(texture.id, settings.look());
    }

    /// A texture of `width` x `height` with `rgba`, kept on the GPU with no
    /// side above `limit`. It counts as large as the image is.
    pub(crate) fn create_limited_texture(
        &mut self,
        (width, height): (u32, u32),
        rgba: &[u8],
        limit: Option<u32>,
    ) -> Texture {
        match halvings(width, height, limit) {
            0 => self.create_texture(width, height, rgba),
            n => {
                let (w, h, rgba) = crate::mip_limit::reduce(width, height, rgba, n);
                let small = self.create_texture(w, h, &rgba);
                self.limited.insert(small.id);
                Texture::new(small.id, width, height)
            }
        }
    }

    /// The same of a block-compressed image.
    #[cfg(feature = "compressed-textures")]
    pub(crate) fn create_limited_blocks(
        &mut self,
        image: &crate::compressed::CompressedImage,
        limit: Option<u32>,
    ) -> Texture {
        let small = image.first_within(limit).map(|level| image.starting_at_level(level));
        let texture = self.make_compressed_texture(small.as_ref().unwrap_or(image));
        self.add_game_texture(texture);
        if small.is_some() {
            self.limited.insert(texture.id);
        }
        Texture::new(texture.id, image.width, image.height)
    }
}
