//! The little map in the corner: a second camera that shows the whole level.
//! Its dots are parts of the prefabs of the player and the enemies, on a
//! layer that only this camera draws.

use ponko::camera::{RenderLayers, Viewport};
use ponko::prelude::*;

use crate::Screen;

/// The layer of the dots.
const DOTS: u32 = 1;
/// How much of the window's width it takes.
const WIDTH: f32 = 0.18;

pub struct Map;

impl Plugin for Map {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::Late, show)
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.camera.layers = RenderLayers::ALL.without(DOTS);
    }
}

fn show(ctx: &mut Ctx) {
    ctx.views2d.clear();
    let level = ctx.world.get_resource::<LevelLook>().and_then(|look| look.camera_2d.bounds);
    let Some(level) = level.filter(|_| *ctx.state::<Screen>() == Screen::Playing) else {
        return;
    };
    let window = ctx.camera.screen_rect().size();
    let height = WIDTH * level.size().y / level.size().x * window.x / window.y;
    // Below the pause button on a phone, where thumbs need the lower corner.
    let top = if ctx.input.touch_controls_shown() { 0.18 } else { 0.97 - height };
    let mut camera = ctx.camera;
    camera.rect = Viewport::new(0.985 - WIDTH, top, WIDTH, height);
    camera.zoom = camera.viewport().x / level.size().x;
    camera.look_at(level.center());
    camera.layers = RenderLayers::ALL;
    ctx.views2d.push(d2::View::new(camera).with_clear(Color::hex(0x1a1626)));
}
