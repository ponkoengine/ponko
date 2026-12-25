//! What `src/light2d.rs` in `crates/ponko_render` leaves to the engine.

#[cfg(test)]
use glam::Vec2;
#[cfg(test)]
use ponko_ecs::World;
#[allow(unused_imports)]
pub use ponko_render::light2d::*;

#[cfg(test)]
use crate::camera::Rect;
use crate::color::Color;
#[cfg(test)]
use crate::ecs::Transform2D;
use crate::gfx::Graphics;
use crate::handle::Handle as _;
use crate::texture::Texture;
#[cfg(test)]
use crate::tilemap::TileShape;

mod tile_shadows;
pub use tile_shadows::TileShadows;
pub(crate) use tile_shadows::{around_cells, gather as map_shadows};

/// # 2D lighting
impl Graphics {
    /// Sets the light every place gets before the 2D lights add theirs
    /// (sRGB, alpha ignored), or `None` (the default). A color here turns
    /// 2D lighting on even without lights, which darkens the whole world
    /// layer to it: night, caves, a dim room. Without one everything is
    /// seen as it is drawn and 2D lights only make places brighter, up to
    /// twice as bright; in the dark, they do most.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.set_ambient_light2d(Some(Color::rgb(0.2, 0.2, 0.3)));
    ///     assert_eq!(ctx.gfx.ambient_light2d(), Some(Color::rgb(0.2, 0.2, 0.3)));
    /// });
    /// ```
    pub fn set_ambient_light2d(&mut self, ambient: Option<Color>) {
        self.lights2d.ambient = ambient;
    }

    /// The ambient light set with
    /// [`set_ambient_light2d`](Self::set_ambient_light2d).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.gfx.ambient_light2d(), None, "no ambient color set by default");
    /// });
    /// ```
    #[must_use]
    pub fn ambient_light2d(&self) -> Option<Color> {
        self.lights2d.ambient
    }

    /// Gives every sprite, tile and particle drawn with `texture` a normal
    /// map (`None` takes it away), so 2D lights shade its bumps and edges.
    /// The normal map lines up with `texture` texel for texel (same size,
    /// same atlas layout), tangent-space with green pointing up the image,
    /// as most tools export it. Rotated and flipped sprites shade
    /// correctly. Sprites without one are lit flat, also once the normal map
    /// is [freed](crate::ctx::Ctx::free). [`Texture::NONE`] never has one.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let bricks = ctx.gfx.load_texture("bricks.png");
    /// let bumps = ctx.gfx.load_texture("bricks_normal.png");
    /// ctx.gfx.set_normal_map(bricks, Some(bumps));
    /// # }
    /// ```
    pub fn set_normal_map(&mut self, texture: Texture, normal_map: Option<Texture>) {
        let maps = &mut self.lights2d.normal_maps;
        match normal_map {
            Some(map) if texture != Texture::NONE => maps.insert(texture.id, map),
            _ => maps.remove(&texture.id),
        };
    }

    /// The normal map given to `texture` with
    /// [`set_normal_map`](Self::set_normal_map).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let bricks = ctx.gfx.create_texture(2, 2, &[255; 16]);
    ///     let bumps = ctx.gfx.create_texture(2, 2, &[128; 16]);
    ///     assert_eq!(ctx.gfx.normal_map(bricks), None);
    ///     ctx.gfx.set_normal_map(bricks, Some(bumps));
    ///     assert_eq!(ctx.gfx.normal_map(bricks), Some(bumps));
    /// });
    /// ```
    #[must_use]
    pub fn normal_map(&self, texture: Texture) -> Option<Texture> {
        self.lights2d.normal_maps.get(&texture.id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freeing_textures_forgets_their_normal_maps() {
        let mut ctx = crate::ctx::Ctx::new(0.02, Vec2::new(200.0, 100.0));
        ctx.gfx.headless = true;
        let make = |ctx: &mut crate::ctx::Ctx| ctx.gfx.create_texture(1, 1, &[128; 4]);
        for _ in 0..50 {
            let (bricks, bumps) = (make(&mut ctx), make(&mut ctx));
            ctx.gfx.set_normal_map(bricks, Some(bumps));
            ctx.free(bricks);
            assert!(ctx.gfx.lights2d.normal_maps.is_empty());
            ctx.free(bumps);
        }
        // Without its normal map a texture is lit flat.
        let (bricks, bumps) = (make(&mut ctx), make(&mut ctx));
        ctx.gfx.set_normal_map(bricks, Some(bumps));
        assert_eq!(ctx.gfx.normal_map(bricks), Some(bumps));
        ctx.free(bumps);
        assert_eq!(ctx.gfx.normal_map(bricks), None);
        ctx.gfx.set_normal_map(Texture::NONE, Some(bricks));
        assert_eq!(ctx.gfx.normal_map(Texture::NONE), None);
    }

    fn view() -> Rect {
        Rect {
            min: Vec2::ZERO,
            max: Vec2::new(400.0, 300.0),
        }
    }

    /// Whether `p` lies inside any triangle of `tris`.
    fn shadowed(tris: &[[f32; 2]], p: Vec2) -> bool {
        tris.as_chunks::<3>().0.iter().any(|t| {
            let [a, b, c] = t.map(Vec2::from);
            let s = |u: Vec2, v: Vec2| (v - u).perp_dot(p - u);
            let (d1, d2, d3) = (s(a, b), s(b, c), s(c, a));
            let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
            let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
            !(neg && pos)
        })
    }

    fn frame(world: &mut World, ambient: Option<Color>) -> LightFrame2D {
        let mut f = LightFrame2D::default();
        f.collect(world, [view()], ambient, 1.0, tile_shadows::gather);
        f
    }

    #[test]
    fn a_world_without_lights_or_ambient_stays_unlit() {
        let mut world = World::new();
        world.spawn((Transform2D::at(Vec2::new(10.0, 10.0)), Occluder2D::rect(Vec2::ONE)));
        let f = frame(&mut world, None);
        assert!(!f.on);
        assert!(f.lights.is_empty() && f.vertices.is_empty());
        // An ambient light alone turns lighting on, with no lights to draw.
        let f = frame(&mut world, Some(Color::WHITE));
        assert!(f.on && f.lights.is_empty());
        assert_eq!(f.ambient, [0.5, 0.5, 0.5, 1.0]);
    }

    #[test]
    fn lights_out_of_view_or_switched_off_are_left_out_but_keep_lighting_on() {
        let mut world = World::new();
        let far = PointLight2D {
            range: 50.0,
            ..Default::default()
        };
        world.spawn((Transform2D::at(Vec2::new(-100.0, 100.0)), far));
        let dark = PointLight2D {
            intensity: 0.0,
            ..Default::default()
        };
        world.spawn((Transform2D::at(Vec2::new(100.0, 100.0)), dark));
        let f = frame(&mut world, None);
        assert!(f.on, "lights exist, so there is a light map");
        assert!(f.lights.is_empty());
        assert_eq!(
            f.ambient,
            [0.5, 0.5, 0.5, 1.0],
            "and the world stays as bright as it was"
        );
    }

    #[test]
    fn lamps_for_the_night_are_off_by_day() {
        let mut world = World::new();
        let lamp = PointLight2D {
            only_at_night: true,
            ..Default::default()
        };
        let torch = SpotLight2D {
            only_at_night: true,
            ..Default::default()
        };
        world.spawn((Transform2D::at(Vec2::new(100.0, 100.0)), lamp));
        world.spawn((Transform2D::at(Vec2::new(100.0, 100.0)), torch));
        let mut at = |dark: f32| {
            let mut f = LightFrame2D::default();
            f.collect(&mut world, [view()], None, dark, tile_shadows::gather);
            f.lights.iter().map(|l| l.color[0]).collect::<Vec<_>>()
        };
        assert!(at(0.0).is_empty());
        let (dusk, night) = (at(0.5), at(1.0));
        assert_eq!((dusk.len(), night.len()), (2, 2));
        assert!(dusk[0] < night[0]);
    }

    #[test]
    fn a_box_shadows_the_far_side_from_a_point_light_and_stays_lit_itself() {
        let mut world = World::new();
        world.spawn((
            Transform2D::at(Vec2::new(100.0, 150.0)),
            PointLight2D {
                range: 250.0,
                shadows: true,
                ..Default::default()
            },
        ));
        world.spawn((
            Transform2D::at(Vec2::new(200.0, 150.0)),
            Occluder2D::rect(Vec2::new(20.0, 40.0)),
        ));
        let f = frame(&mut world, None);
        assert_eq!((f.lights.len(), f.free, f.shadows.len()), (1, 0, 1));
        let tris = &f.vertices[f.shadows[0].start as usize..f.shadows[0].end as usize];
        assert!(shadowed(tris, Vec2::new(260.0, 150.0)), "behind the box");
        assert!(
            !shadowed(tris, Vec2::new(150.0, 150.0)),
            "between the light and the box"
        );
        assert!(!shadowed(tris, Vec2::new(195.0, 150.0)), "inside the box: lit");
        assert!(!shadowed(tris, Vec2::new(260.0, 60.0)), "beside the shadow");
        // The control: without `shadows`, the same light casts nothing.
        world.query::<&mut PointLight2D>().for_each(|l| l.shadows = false);
        let f = frame(&mut world, None);
        assert_eq!((f.lights.len(), f.free), (1, 1));
        assert!(f.vertices.is_empty());
    }

    #[test]
    fn rotated_and_mirrored_occluders_cast_from_their_far_side() {
        for scale in [Vec2::ONE, Vec2::new(-1.0, 1.0), Vec2::new(2.0, -0.5)] {
            let mut world = World::new();
            world.spawn((
                Transform2D::at(Vec2::new(100.0, 150.0)),
                PointLight2D {
                    range: 300.0,
                    shadows: true,
                    ..Default::default()
                },
            ));
            let mut t = Transform2D::at(Vec2::new(200.0, 150.0));
            t.rotation = 0.7;
            t.scale = scale;
            world.spawn((
                t,
                Occluder2D::polygon(&[Vec2::new(-10.0, -10.0), Vec2::new(10.0, -10.0), Vec2::new(0.0, 12.0)]),
            ));
            let f = frame(&mut world, None);
            assert!(shadowed(&f.vertices, Vec2::new(280.0, 150.0)), "{scale}");
            assert!(
                !shadowed(&f.vertices, Vec2::new(200.0, 150.0)),
                "{scale}: the occluder stays lit"
            );
            assert!(!shadowed(&f.vertices, Vec2::new(150.0, 150.0)), "{scale}");
        }
    }

    #[test]
    fn a_light_with_no_occluder_in_reach_draws_without_a_shadow_pass() {
        let mut world = World::new();
        world.spawn((
            Transform2D::at(Vec2::new(50.0, 50.0)),
            PointLight2D {
                range: 40.0,
                shadows: true,
                ..Default::default()
            },
        ));
        world.spawn((Transform2D::at(Vec2::new(300.0, 250.0)), Occluder2D::circle(10.0)));
        let f = frame(&mut world, None);
        assert_eq!((f.lights.len(), f.free, f.shadows.len()), (1, 1, 0));
    }

    #[test]
    fn directional_shadows_run_endlessly_along_the_light() {
        let mut world = World::new();
        world.spawn((DirectionalLight2D {
            direction: Vec2::new(1.0, 0.0),
            shadows: true,
            ..Default::default()
        },));
        world.spawn((
            Transform2D::at(Vec2::new(100.0, 150.0)),
            Occluder2D::rect(Vec2::new(10.0, 10.0)),
        ));
        let f = frame(&mut world, None);
        assert_eq!(f.shadows.len(), 1);
        assert!(shadowed(&f.vertices, Vec2::new(390.0, 150.0)));
        assert!(!shadowed(&f.vertices, Vec2::new(50.0, 150.0)), "before the box");
        assert!(!shadowed(&f.vertices, Vec2::new(390.0, 170.0)), "beside the strip");
        let toward = f.lights[0].toward;
        assert!(
            toward[0] < 0.0 && toward[2] > 0.0,
            "{toward:?}: back toward the light, up"
        );
    }

    #[test]
    fn spot_lights_carry_their_cone_and_turn_with_their_transform() {
        let mut world = World::new();
        let mut t = Transform2D::at(Vec2::new(100.0, 100.0));
        t.rotation = std::f32::consts::FRAC_PI_2;
        world.spawn((
            t,
            SpotLight2D {
                outer_angle: 0.5,
                softness: 0.0,
                ..Default::default()
            },
        ));
        let f = frame(&mut world, None);
        let cone = f.lights[0].cone;
        assert!(
            cone[0].abs() < 1e-6 && (cone[1] - 1.0).abs() < 1e-6,
            "{cone:?}: points down"
        );
        assert!((cone[2] - 0.5f32.cos()).abs() < 1e-6 && cone[3] > cone[2]);
    }

    #[test]
    fn a_tile_room_outlines_its_walls_once_facing_out() {
        // A 2 x 1 block at (1, 1) of 4 x 3 cells: one block of walls.
        let (size, cell) = (glam::uvec2(4, 3), Vec2::splat(16.0));
        let o = around_cells(TileShape::Square, size, cell, |i| i == 5 || i == 6);
        assert_eq!(o.edges().len(), 4, "{:?}", o.edges());
        // Every edge's outward normal points away from the block's center.
        let center = Vec2::new(32.0, 24.0);
        for &[a, b] in o.edges() {
            let d = b - a;
            assert!(Vec2::new(d.y, -d.x).dot((a + b) * 0.5 - center) > 0.0, "{a} {b}");
        }
        let perimeter: f32 = o.edges().iter().map(|[a, b]| a.distance(*b)).sum();
        assert_eq!(perimeter, 2.0 * (32.0 + 16.0));
        assert!(
            around_cells(TileShape::Square, size, cell, |_| false)
                .edges()
                .is_empty()
        );
    }

    #[test]
    fn tiles_of_other_shapes_have_no_edges_between_them() {
        let (size, cell) = (glam::uvec2(3, 4), Vec2::new(32.0, 16.0));
        for shape in [
            TileShape::Isometric,
            TileShape::staggered(),
            TileShape::hexagon(true),
            TileShape::hexagon(false),
        ] {
            let length = |o: &Occluder2D| o.edges().iter().map(|[a, b]| a.distance(*b)).sum::<f32>();
            let one = around_cells(shape, size, cell, |i| i == 4);
            let middle = shape.center(glam::ivec2(1, 1), cell);
            for &[a, b] in one.edges() {
                let d = b - a;
                assert!(
                    Vec2::new(d.y, -d.x).dot((a + b) * 0.5 - middle) > 0.0,
                    "{shape:?}: faces out"
                );
            }
            let corners: Vec<Vec2> = shape.outline(cell).collect();
            let sides = |i: usize| corners[i].distance(corners[(i + 1) % corners.len()]);
            assert!((length(&one) - (0..corners.len()).map(sides).sum::<f32>()).abs() < 0.01);
            // With one next to it, the side between them is gone, twice.
            let next = shape.neighbours(glam::ivec2(1, 1)).next().unwrap().as_uvec2();
            let two = around_cells(shape, size, cell, |i| i == 4 || i == (next.y * 3 + next.x) as usize);
            let both = length(&two) / length(&one);
            assert!(both < 1.8 && both > 1.4, "{shape:?}: {both}");
        }
    }

    #[test]
    fn steady_frames_reuse_their_buffers() {
        let mut world = World::new();
        for i in 0..8 {
            world.spawn((
                Transform2D::at(Vec2::new(40.0 * i as f32, 100.0)),
                PointLight2D {
                    shadows: true,
                    ..Default::default()
                },
            ));
            world.spawn((
                Transform2D::at(Vec2::new(40.0 * i as f32 + 20.0, 120.0)),
                Occluder2D::circle(5.0),
            ));
        }
        let mut f = LightFrame2D::default();
        f.collect(&mut world, [view()], None, 1.0, tile_shadows::gather);
        let caps = (f.lights.capacity(), f.vertices.capacity(), f.edges.capacity());
        f.collect(&mut world, [view()], None, 1.0, tile_shadows::gather);
        assert_eq!(caps, (f.lights.capacity(), f.vertices.capacity(), f.edges.capacity()));
    }
}
