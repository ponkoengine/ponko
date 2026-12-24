//! A handle to an image.

use glam::Vec2;

/// A handle to an image, with its width and height in pixels when the
/// handle was made. Copies refer to the same image, so freeing it
/// invalidates every copy, and two handles are equal when they name the same
/// image.
///
/// An image loaded from a file can change its size while the game runs, with
/// hot reload (`Game::hot_reload`): every copy of the handle draws
/// the new image, and
/// `Graphics::texture_size` is its size
/// now.
///
/// Get one from `Graphics::load_texture` or
/// `Graphics::create_texture`.
///
/// ```
/// # use ponko_base as ponko;
/// # use ponko::prelude::*;
/// # fn f(stripe: Texture) {
/// let shape = stripe.width() as f32 / stripe.height() as f32;
/// # }
/// ```
#[derive(Debug, Clone, Copy)]
#[repr(C)] // shared with C/C++ (`PonkoTexture`)
pub struct Texture {
    #[doc(hidden)]
    pub id: u32,
    width: u32,
    height: u32,
}

impl PartialEq for Texture {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Texture {}

impl std::hash::Hash for Texture {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl Texture {
    #[doc(hidden)]
    #[must_use]
    pub const fn new(id: u32, width: u32, height: u32) -> Self {
        Self { id, width, height }
    }

    /// Width in pixels when the handle was made. An image edited while the
    /// game runs can have another by now:
    /// `Graphics::texture_size`.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// # fn f(tex: Texture) {
    /// let w = tex.width();
    /// # }
    /// ```
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels when the handle was made (see [`width`](Self::width)).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// # fn f(tex: Texture) {
    /// let h = tex.height();
    /// # }
    /// ```
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Size in pixels as a vector, when the handle was made (see
    /// [`width`](Self::width)).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// # fn f(tex: Texture) {
    /// let half = tex.size() / 2.0;
    /// # }
    /// ```
    #[must_use]
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.width as f32, self.height as f32)
    }
}
