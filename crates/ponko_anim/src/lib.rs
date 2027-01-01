#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

pub mod graph;
pub mod path;
pub mod skeleton2d;

/// What the engine reads and draws skeletons with. Not part of the API.
#[doc(hidden)]
pub mod internal {
    pub use crate::skeleton2d::{data::Named, json::is_spine};
}

/// What the examples in this crate's documentation name: they are written as
/// a game has it, `ponko::skeleton2d::...`.
#[doc(hidden)]
pub mod ponko {
    pub use crate::{graph as anim, path, skeleton2d};
    pub use ponko_base::{d2, ease as tween, error, texture};
    pub mod prelude {
        pub use crate::path::Path;
        pub use ponko_base::prelude::*;
        pub use ponko_ecs::World;

        /// As much of the engine's as the examples use, so they read as in a
        /// game.
        pub struct Ctx {
            pub world: World,
            pub gfx: Graphics,
        }
        pub struct Graphics;
        impl Graphics {
            pub fn load_texture(&mut self, _path: &str) -> Texture {
                Texture::new(0, 1, 1)
            }
        }
        impl Ctx {
            #[allow(clippy::missing_errors_doc)]
            pub fn load_skeleton2d(
                &mut self,
                _path: &str,
            ) -> Result<std::sync::Arc<crate::skeleton2d::SkeletonData>, Error> {
                Ok(std::sync::Arc::default())
            }
        }
    }
}
