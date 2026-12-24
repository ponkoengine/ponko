//! What an image node shows: a picture, or a part of one.

use crate::camera::Rect;
use crate::texture::Texture;

/// A picture in the UI, or a part of one: a card out of the image that holds
/// all of them. A [`Texture`] turns into the whole of it with `into()`,
/// [`SpriteSheet::image`](crate::sheet::SpriteSheet::image) is one frame.
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::UiImage;
/// # fn f(ui: &mut ponko::ui::Ui, root: ponko::ui::UiId, icons: Texture) {
/// let sword = UiImage::from(icons).region(Rect::new(32.0, 0.0, 16.0, 16.0));
/// ui.image(root, sword);
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiImage {
    /// The whole picture.
    pub texture: Texture,
    /// The part of it that is shown, in its pixels; `None`: all of it. What
    /// is around the part never shows at its edges.
    pub region: Option<Rect>,
}

impl UiImage {
    /// Only this part of the picture, in its pixels.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::UiImage;
    /// let icons = Texture::new(1, 64, 64);
    /// let part = Rect::new(0.0, 0.0, 16.0, 16.0);
    /// assert_eq!(UiImage::from(icons).region(part).region, Some(part));
    /// ```
    #[must_use]
    pub fn region(mut self, part: Rect) -> Self {
        self.region = Some(part);
        self
    }

    /// How large it is, in the image's pixels.
    pub(crate) fn size(&self) -> glam::Vec2 {
        self.region.map_or(self.texture.size(), |part| part.size())
    }
}

impl From<Texture> for UiImage {
    fn from(texture: Texture) -> Self {
        Self { texture, region: None }
    }
}
