//! What `src/three/texture_array.rs` in `crates/ponko_render` leaves to the engine.

use crate::assets;
use crate::color::Color;
use crate::error::OrPanic as _;
use crate::gfx::Graphics;
use ponko_base::slots::{INDEX_MASK, write_slot};
#[allow(unused_imports)]
pub use ponko_render::three::texture_array::*;

/// The color of a picture seen from so far that it is one pixel: the mean
/// of its light, from about a thousand of its pixels.
fn from_afar(rgba: &[u8]) -> Color {
    let pixels = rgba.len() / 4;
    // Odd, so that it isn't always the same column.
    let step = (pixels / 1024) | 1;
    let mut sum = [0.0_f64; 3];
    let mut count = 0.0;
    for pixel in rgba.as_chunks::<4>().0.iter().step_by(step) {
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(|c| f32::from(c) / 255.0);
        let light = Color::rgb(r, g, b).to_linear();
        for (sum, light) in sum.iter_mut().zip(light) {
            *sum += light;
        }
        count += 1.0;
    }
    from_linear(sum.map(|c| (c / f64::max(count, 1.0)) as f32))
}

/// The color with these shares of linear light.
pub(crate) fn from_linear(light: [f32; 3]) -> Color {
    let [r, g, b] = light.map(|c| {
        if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
    });
    Color::rgb(r, g, b)
}

/// # Texture arrays and decals
impl Graphics {
    /// Makes a [`TextureArray`] from images of `width` × `height` RGBA
    /// pixels (4 bytes each), one per layer.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let red = [255, 0, 0, 255].repeat(4);
    /// let blue = [0, 0, 255, 255].repeat(4);
    /// let tints = ctx.gfx.create_texture_array(2, 2, &[&red, &blue], ponko::terrain::TextureKind::Color);
    /// assert_eq!(tints.layers(), 2);
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If there are no layers, the size is zero or larger than the GPU
    /// takes, or a layer isn't `width * height * 4` bytes.
    #[track_caller]
    pub fn create_texture_array(
        &mut self,
        width: u32,
        height: u32,
        layers: &[&[u8]],
        kind: TextureKind,
    ) -> TextureArray {
        self.try_create_texture_array(width, height, layers, kind).or_panic()
    }

    /// [`create_texture_array`](Self::create_texture_array) with errors as
    /// values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) for no layers,
    /// a zero size or a layer of the wrong length,
    /// [`Limit`](crate::error::ErrorKind::Limit) for one larger than the GPU
    /// takes.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_create_texture_array(2, 2, &[&[0; 3]], ponko::terrain::TextureKind::Color).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_create_texture_array(
        &mut self,
        width: u32,
        height: u32,
        layers: &[&[u8]],
        kind: TextureKind,
    ) -> Result<TextureArray, crate::error::Error> {
        let invalid = |message: String| crate::error::Error::new(crate::error::ErrorKind::Invalid, message);
        if layers.is_empty() {
            return Err(invalid("a texture array needs at least one layer".into()));
        }
        if width == 0 || height == 0 {
            return Err(invalid(format!(
                "texture size must not be zero (got {width} x {height})"
            )));
        }
        let expected = width as usize * height as usize * 4;
        if let Some((i, layer)) = layers.iter().enumerate().find(|(_, l)| l.len() != expected) {
            return Err(invalid(format!(
                "layer {i} of a {width} x {height} texture array needs {expected} bytes of RGBA, got {}",
                layer.len()
            )));
        }
        let id = self.assets3d.array_ids.next("texture array");
        let slot = id & INDEX_MASK;
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            let (max, max_layers) = renderer.max_texture_array_size();
            if width > max || height > max || layers.len() as u32 > max_layers {
                return Err(crate::error::Error::new(
                    crate::error::ErrorKind::Limit,
                    format!(
                        "a {width} x {height} texture array of {} layers is larger than this GPU takes \
                         ({max} x {max}, {max_layers} layers)",
                        layers.len()
                    ),
                ));
            }
            renderer.create_texture_array(slot, width, height, layers, kind == TextureKind::Data);
        }
        let id = self.assets3d.array_ids.make("texture array");
        let array = TextureArray {
            id,
            width,
            height,
            layers: layers.len() as u32,
        };
        write_slot(&mut self.assets3d.arrays, slot, array);
        write_slot(&mut self.assets3d.array_data, slot, kind == TextureKind::Data);
        self.assets3d.arrays_live.insert(id);
        self.asset_ledger.made(crate::inventory::AssetClass::TextureArray, id);
        Ok(array)
    }

    /// Replaces a block of `size` pixels whose top left corner is at `at`
    /// in every layer of `array` with `layers`, one block of RGBA pixels
    /// each, and makes the mipmaps again.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, weights: ponko::terrain::TextureArray) -> Result<(), ponko::error::Error> {
    /// // Two pixels of the only layer.
    /// ctx.gfx.try_update_texture_array(weights, [4, 7], [2, 1], &[&[255; 8]])
    /// # }
    /// ```
    ///
    /// # Errors
    /// [`Invalid`](crate::error::ErrorKind::Invalid) for a block that is
    /// empty or reaches past the array, or pixels that don't fit it, and
    /// [`BadHandle`](crate::error::ErrorKind::BadHandle) for an array that
    /// was freed or isn't from this game. Nothing changes then.
    pub fn try_update_texture_array(
        &mut self,
        array: TextureArray,
        at: [u32; 2],
        size: [u32; 2],
        layers: &[&[u8]],
    ) -> Result<(), crate::error::Error> {
        use crate::error::{Error, ErrorKind};
        if !self.has_texture_array(array) {
            return Err(Error::new(
                ErrorKind::BadHandle,
                "update_texture_array: that array was freed or isn't from this game",
            ));
        }
        let fits = |k: usize, side: u32| size[k] > 0 && at[k].checked_add(size[k]).is_some_and(|end| end <= side);
        let bytes = size[0] as usize * size[1] as usize * 4;
        if !fits(0, array.width) || !fits(1, array.height) {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!(
                    "a {} x {} block at ({}, {}) isn't inside the {} x {} texture array",
                    size[0], size[1], at[0], at[1], array.width, array.height
                ),
            ));
        }
        if layers.len() != array.layers as usize || layers.iter().any(|l| l.len() != bytes) {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!(
                    "a {} x {} block needs {} layers of {bytes} bytes of RGBA each",
                    size[0], size[1], array.layers
                ),
            ));
        }
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.update_texture_array(array.id & INDEX_MASK, at, size, layers);
        }
        Ok(())
    }

    /// Loads images (PNG, JPEG, ...) from the [added asset
    /// sources](crate::assets::Assets::add_source) or `assets/` into a
    /// [`TextureArray`], one layer each, in order. Smaller ones are scaled up
    /// to the size of the largest. Each call makes a new array.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let normals = ctx.gfx.load_texture_array(&["grass_n.png", "rock_n.png"], ponko::terrain::TextureKind::Data);
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// With a clear message if a file is missing or not an image.
    #[track_caller]
    pub fn load_texture_array(&mut self, paths: &[&str], kind: TextureKind) -> TextureArray {
        self.try_load_texture_array(paths, kind).or_panic()
    }

    /// [`load_texture_array`](Self::load_texture_array) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if a file is
    /// missing, [`Io`](crate::error::ErrorKind::Io) if one can't be read,
    /// [`Decode`](crate::error::ErrorKind::Decode) if one isn't an image (each
    /// with that file as its path), and
    /// [`Invalid`](crate::error::ErrorKind::Invalid) for no files.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_texture_array(&["no/such.png"], ponko::terrain::TextureKind::Color).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    ///     assert_eq!(err.path(), Some("no/such.png"));
    /// });
    /// ```
    pub fn try_load_texture_array(
        &mut self,
        paths: &[&str],
        kind: TextureKind,
    ) -> Result<TextureArray, crate::error::Error> {
        let paths: Vec<Option<&str>> = paths.iter().copied().map(Some).collect();
        Ok(self.load_array_or_flat(&paths, kind)?.0)
    }

    /// [`try_load_texture_array`](Self::try_load_texture_array) with the
    /// normal map of a flat surface for each path left out, and the color
    /// each picture has from far away.
    pub(crate) fn load_array_or_flat(
        &mut self,
        paths: &[Option<&str>],
        kind: TextureKind,
    ) -> Result<(TextureArray, Vec<Color>), crate::error::Error> {
        let mut images = Vec::with_capacity(paths.len());
        #[cfg(feature = "compressed-textures")]
        let mut blocks = Vec::new();
        let limits = self.asset_sources.image_limits();
        for path in paths {
            let Some(path) = path else {
                images.push(assets::Image {
                    width: 1,
                    height: 1,
                    rgba: vec![128, 128, 255, 255],
                });
                continue;
            };
            let found = self.asset_sources.find(path)?;
            let origin = found.origin.clone();
            let bytes = found.into_bytes().map_err(|e| e.with_path(*path))?;
            let what = origin.describe(path);
            #[cfg(feature = "compressed-textures")]
            let compressed = limits.scope(&origin, || {
                crate::compressed::decode(&bytes, path, &what, self.compressed_formats())
            });
            #[cfg(feature = "compressed-textures")]
            if let Some(decoded) = compressed {
                match decoded? {
                    crate::compressed::Decoded::Rgba(image) => images.push(image),
                    crate::compressed::Decoded::Blocks(image) => blocks.push((images.len(), image)),
                }
                continue;
            }
            images.push(limits.scope(&origin, || assets::decode_image(&bytes, path, &what))?);
        }
        #[cfg(feature = "compressed-textures")]
        if !blocks.is_empty() {
            if images.is_empty()
                && let Some(array) = self.compressed_array(&mut blocks, kind)?
            {
                let smallest = |image: &crate::compressed::CompressedImage| {
                    let level = image.levels.len() - 1;
                    let side = |full: u32| (full >> level).max(1);
                    let (w, h) = (side(image.width), side(image.height));
                    crate::compressed::decode_blocks(image.format, w, h, &image.levels[level])
                };
                let colors = blocks
                    .iter()
                    .map(|(_, image)| smallest(image).map_or(Color::WHITE, |level| from_afar(&level.rgba)));
                return Ok((array, colors.collect()));
            }
            // Mixed with image files (or of different formats): every
            // layer as RGBA8.
            for (at, image) in blocks {
                let level = crate::compressed::decode_blocks(image.format, image.width, image.height, &image.levels[0])
                    .map_err(|e| crate::error::Error::decode(paths[at].unwrap_or_default(), e))?;
                images.insert(at, level);
            }
        }
        let Some(first) = images.first() else {
            return Err(crate::error::Error::new(
                crate::error::ErrorKind::Invalid,
                "load_texture_array: no files given",
            ));
        };
        // One size for all, the largest: a set of pictures from here and there
        // seldom has one, and a grass of 512 pixels beside a rock of 1024 is
        // no less a grass.
        let larger = |(w, h): (u32, u32), image: &assets::Image| (image.width.max(w), image.height.max(h));
        let (width, height) = images.iter().fold((first.width, first.height), larger);
        for image in &mut images {
            if (image.width, image.height) != (width, height) {
                enlarge(image, width, height);
            }
        }
        // The texture mip limit: image files drop their largest levels.
        // Arrays made from pixels in code (`create_texture_array`) keep
        // their size: they are often lookup data read by texel.
        let drop = crate::mip_limit::levels_to_drop(width, height, self.texture_mip_limit);
        if drop > 0 {
            for image in &mut images {
                let (w, h, rgba) = crate::mip_limit::reduce(image.width, image.height, &image.rgba, drop);
                (image.width, image.height, image.rgba) = (w, h, rgba);
            }
        }
        let (width, height) = images.first().map_or((width, height), |im| (im.width, im.height));
        let layers: Vec<&[u8]> = images.iter().map(|im| im.rgba.as_slice()).collect();
        let array = self.try_create_texture_array(width, height, &layers, kind)?;
        Ok((array, layers.iter().map(|rgba| from_afar(rgba)).collect()))
    }

    /// A texture array of block-compressed layers, if they share one
    /// size, format and color space; `None` to load them as RGBA8 instead.
    /// The array's `kind` decides sRGB decoding, as for RGBA8 arrays.
    #[cfg(feature = "compressed-textures")]
    fn compressed_array(
        &mut self,
        layers: &mut [(usize, crate::compressed::CompressedImage)],
        kind: TextureKind,
    ) -> Result<Option<TextureArray>, crate::error::Error> {
        let (_, first) = &layers[0];
        let (width, height, format) = (first.width, first.height, first.format);
        // Blocks can't be scaled.
        let differs = |layer: &crate::compressed::CompressedImage| {
            layer.format != format || (layer.width, layer.height) != (width, height)
        };
        if layers.iter().any(|(_, layer)| differs(layer)) {
            return Ok(None);
        }
        let srgb = kind == TextureKind::Color && format.has_srgb();
        // Every layer keeps the mip levels they all have.
        let levels = layers.iter().map(|(_, l)| l.levels.len()).min().unwrap_or(1);
        for (_, layer) in layers.iter_mut() {
            layer.srgb = srgb;
            layer.levels.truncate(levels);
        }
        // The texture mip limit: every layer from the same smaller level.
        let drop = self.compressed_levels_to_drop(&layers[0].1);
        if drop > 0 {
            for (_, layer) in layers.iter_mut() {
                *layer = layer.starting_at_level(drop);
            }
        }
        let (width, height) = (layers[0].1.width, layers[0].1.height);
        let id = self.assets3d.array_ids.next("texture array");
        let slot = id & INDEX_MASK;
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            let (max, max_layers) = renderer.max_texture_array_size();
            if width > max || height > max || layers.len() as u32 > max_layers {
                return Err(crate::error::Error::new(
                    crate::error::ErrorKind::Limit,
                    format!(
                        "a {width} x {height} texture array of {} layers is larger than this GPU takes \
                         ({max} x {max}, {max_layers} layers)",
                        layers.len()
                    ),
                ));
            }
            let refs: Vec<&crate::compressed::CompressedImage> = layers.iter().map(|(_, l)| l).collect();
            renderer.create_compressed_texture_array(slot, &refs);
        }
        let id = self.assets3d.array_ids.make("texture array");
        let array = TextureArray {
            id,
            width,
            height,
            layers: layers.len() as u32,
        };
        write_slot(&mut self.assets3d.arrays, slot, array);
        write_slot(&mut self.assets3d.array_data, slot, kind == TextureKind::Data);
        self.assets3d.arrays_live.insert(id);
        self.asset_ledger.made(crate::inventory::AssetClass::TextureArray, id);
        Ok(Some(array))
    }

    #[doc(hidden)]
    #[must_use]
    pub fn has_texture_array(&self, array: TextureArray) -> bool {
        self.assets3d.arrays_live.contains(array.id) && self.assets3d.knows_array(array)
    }

    /// Frees texture array `id` (see [`Ctx::free`](crate::ctx::Ctx::free)): materials reading it
    /// see a white one, and decals lose their images if it was theirs.
    pub(crate) fn free_texture_array_id(&mut self, id: u32) {
        if !self.assets3d.arrays_live.remove(id) {
            return;
        }
        self.assets3d.array_ids.release(id);
        self.asset_ledger.freed(crate::inventory::AssetClass::TextureArray, id);
        if self.assets3d.decal_array.is_some_and(|a| a.id == id) {
            self.assets3d.decal_array = None;
        }
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.free_texture_array(id & INDEX_MASK);
        }
    }

    /// Sets the texture array [`Decal3D`](crate::d3::Decal)s take their images
    /// from (`None`: flat-colored decals). Every decal shares it, so a
    /// whole game's decals are drawn with fixed bindings: put the images in
    /// its layers (or in parts of layers, with `uv_min`/`uv_max`), color
    /// images and normal maps together.
    ///
    /// Make the array with [`TextureKind::Data`]: color images are decoded
    /// from sRGB when a decal draws them, and normal maps are read as
    /// stored, which one array can only do with its pixels left as they are.
    /// Leave a few pixels of padding around atlas entries, as mipmaps blend
    /// them.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let images = ctx.gfx.load_texture_array(&["blood.png", "tyre.png", "tyre_n.png"], ponko::terrain::TextureKind::Data);
    /// ctx.gfx.set_decal_textures(Some(images));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the array wasn't made by this context or isn't `TextureKind::Data`.
    #[track_caller]
    pub fn set_decal_textures(&mut self, array: Option<TextureArray>) {
        self.try_set_decal_textures(array).or_panic()
    }

    /// [`set_decal_textures`](Self::set_decal_textures) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BadHandle`](crate::error::ErrorKind::BadHandle) for an
    /// array this game didn't make (or freed),
    /// [`Invalid`](crate::error::ErrorKind::Invalid) for one not made with
    /// [`TextureKind::Data`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::TextureKind;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let pixel: &[u8] = &[255; 4];
    ///     let color = ctx.gfx.create_texture_array(1, 1, &[pixel], TextureKind::Color);
    ///     let err = ctx.gfx.try_set_decal_textures(Some(color)).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Invalid, "decal images are data, not color");
    ///     let data = ctx.gfx.create_texture_array(1, 1, &[pixel], TextureKind::Data);
    ///     assert!(ctx.gfx.try_set_decal_textures(Some(data)).is_ok());
    ///     assert!(ctx.gfx.try_set_decal_textures(None).is_ok(), "None clears them");
    /// });
    /// ```
    pub fn try_set_decal_textures(&mut self, array: Option<TextureArray>) -> Result<(), crate::error::Error> {
        if let Some(a) = array {
            if !self.has_texture_array(a) {
                return Err(crate::error::Error::new(
                    crate::error::ErrorKind::BadHandle,
                    "decal textures: that texture array wasn't made by this game; create or load it in this game",
                ));
            }
            if !self
                .assets3d
                .array_data
                .get((a.id & INDEX_MASK) as usize)
                .copied()
                .unwrap_or(false)
            {
                return Err(crate::error::Error::new(
                    crate::error::ErrorKind::Invalid,
                    "decal textures: make the array with TextureKind::Data (decals decode colors themselves)",
                ));
            }
        }
        self.assets3d.decal_array = array;
        Ok(())
    }

    /// The texture array decals draw their images from, if one is set.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) { assert!(ctx.gfx.decal_textures().is_none()); }
    /// ```
    #[must_use]
    pub fn decal_textures(&self) -> Option<TextureArray> {
        self.assets3d.decal_array
    }

    /// Whether this GPU draws projected decals: it needs one more sampled
    /// texture in the mesh shader than WebGL2 (and GPUs at the default
    /// limit) have. Where it's false, [`Decal3D`](crate::d3::Decal)s are
    /// skipped and everything else draws as usual. False in headless runs.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) { let _ = ctx.gfx.supports_decals(); }
    /// ```
    #[must_use]
    pub fn supports_decals(&self) -> bool {
        self.renderer.as_ref().is_some_and(|r| r.supports_decals())
    }
}

/// Scales `image` to `width` × `height`.
fn enlarge(image: &mut assets::Image, width: u32, height: u32) {
    let pixels = std::mem::take(&mut image.rgba);
    let Some(pixels) = image::RgbaImage::from_raw(image.width, image.height, pixels) else {
        return;
    };
    let smooth = image::imageops::FilterType::Triangle;
    image.rgba = image::imageops::resize(&pixels, width, height, smooth).into_raw();
    (image.width, image.height) = (width, height);
}
