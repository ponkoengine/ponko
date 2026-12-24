//! [`TextureArray`]: several images of the same size as one texture, for
//! 3D materials that pick between many (terrain layers, foliage variants).

/// What a [`TextureArray`]'s pixels hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
#[non_exhaustive]
pub enum TextureKind {
    /// Colors, stored as sRGB (as images are painted); shaders read them as
    /// linear light.
    #[default]
    Color = 0,
    /// Numbers, read as stored: normal maps, masks, blend weights.
    Data = 1,
}

/// Several images of the same size in one texture, for materials that use
/// many: terrain layers, foliage variants. Made with
/// `Graphics::create_texture_array` or `Graphics::load_texture_array`; a cheap
/// handle. Custom shaders read one through
/// [`MaterialDesc::custom_arrays`](crate::render::MaterialDesc::custom_arrays), and
/// it gets mipmaps.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let ground = ctx.gfx.load_texture_array(&["grass.png", "dirt.png", "rock.png"], ponko::terrain::TextureKind::Color);
/// assert_eq!(ground.layers(), 3);
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(C)] // shared with C/C++ (`PonkoTextureArray`)
pub struct TextureArray {
    #[doc(hidden)]
    pub id: u32,
    #[doc(hidden)]
    pub width: u32,
    #[doc(hidden)]
    pub height: u32,
    #[doc(hidden)]
    pub layers: u32,
}

impl TextureArray {
    /// Width of each image, in pixels.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(a: ponko::terrain::TextureArray) { let _ = a.width(); }
    /// ```
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height of each image, in pixels.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(a: ponko::terrain::TextureArray) { let _ = a.height(); }
    /// ```
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// How many images it holds.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(a: ponko::terrain::TextureArray) { let _ = a.layers(); }
    /// ```
    #[must_use]
    pub fn layers(&self) -> u32 {
        self.layers
    }
}
