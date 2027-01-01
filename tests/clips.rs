//! Clips of the game (`ponko::clips`): the files are read back with a
//! decoder. They need a GPU to draw the game and pass without one.
#![cfg(all(feature = "clips", feature = "audio"))]

use std::path::{Path, PathBuf};
use std::time::Duration;

use ponko::actions::InputEvent;
use ponko::clips::{Clip, ClipSaved};
use ponko::prelude::*;

/// A white square that moves by a pixel with every tick, below a red panel.
/// It goes back while D is down, and that can be heard.
struct Square {
    texture: Texture,
    beep: Sound,
    x: f32,
}

fn game() -> Game {
    Game::new("Clips", 160, 90)
        .pixel_art(160, 90)
        .hot_reload(false)
        .setup(|ctx: &mut Ctx| {
            let texture = ctx.gfx.create_texture(8, 8, &[255; 8 * 8 * 4]);
            let beep = ctx.audio.create(48_000, &[0.5; 4_800]);
            ctx.world.insert_resource(Square { texture, beep, x: 0.0 });
            let panel = ctx.ui.root().layout(UiLayout::fixed(160.0, 20.0));
            let panel = panel.background(Color::rgb(1.0, 0.0, 0.0)).id();
            ctx.ui.show_hud(panel);
        })
        .sim_system(|ctx: &mut Ctx| {
            if ctx.input.key_pressed(Key::D) {
                let beep = ctx.world.resource::<Square>().beep;
                ctx.audio.play(beep);
            }
            let step = if ctx.input.key_down(Key::D) { -1.0 } else { 1.0 };
            ctx.world.resource_mut::<Square>().x += step;
        })
        .system(|ctx: &mut Ctx| {
            ctx.gfx.clear(Color::BLACK);
            let square = ctx.world.resource::<Square>();
            ctx.gfx.draw(square.texture, vec2(square.x, 50.0));
        })
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ponko-clips-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Whether there is a GPU to draw with: then a screenshot can be taken. Asked
/// once, for all tests.
fn gpu() -> bool {
    static GPU: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let folder = folder("gpu");
        let shot = folder.join("shot.png");
        let to = shot.clone();
        Game::new("Clips", 16, 16)
            .draw_offscreen(true)
            .system(move |ctx: &mut Ctx| {
                if ctx.time.frame() == 1 {
                    ctx.gfx.save_screenshot(&to);
                }
            })
            .run_headless(3);
        let there = shot.exists();
        std::fs::remove_dir_all(folder).unwrap();
        if !there {
            eprintln!("skipped: no GPU");
        }
        there
    });
    *GPU
}

struct Picture {
    size: [usize; 2],
    /// How long it is shown, in hundredths of a second.
    delay: u16,
    rgba: Vec<u8>,
}

impl Picture {
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.size[0] + x) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2]]
    }

    /// Where the square begins, in the game's pixels.
    fn square(&self) -> Option<f32> {
        let zoom = self.size[1] / 90;
        let x = (0..self.size[0]).find(|x| self.at(*x, 50 * zoom)[1] > 128)?;
        Some(x as f32 / zoom as f32)
    }

    fn panel(&self) -> bool {
        let [r, g, _] = self.at(self.size[0] / 2, self.size[1] / 9);
        r > 128 && g < 64
    }
}

fn read_gif(path: &Path) -> Vec<Picture> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut gif = options.read_info(std::fs::File::open(path).unwrap()).unwrap();
    let size = [gif.width(), gif.height()].map(usize::from);
    let mut canvas = vec![0; size[0] * size[1] * 4];
    let mut pictures = Vec::new();
    // Each frame has the pixels that changed.
    while let Some(frame) = gif.read_next_frame().unwrap() {
        let (left, top, width) = (
            usize::from(frame.left),
            usize::from(frame.top),
            usize::from(frame.width),
        );
        for (y, row) in frame.buffer.chunks_exact(width * 4).enumerate() {
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] > 0) {
                let i = ((top + y) * size[0] + left + x) * 4;
                canvas[i..i + 4].copy_from_slice(pixel);
            }
        }
        let (delay, rgba) = (frame.delay, canvas.clone());
        pictures.push(Picture { size, delay, rgba });
    }
    pictures
}

fn read_png(path: &Path) -> Picture {
    let image = image::open(path).unwrap().to_rgba8();
    Picture {
        size: [image.width() as usize, image.height() as usize],
        delay: 0,
        rgba: image.into_raw(),
    }
}

#[test]
fn a_recording_is_evenly_timed_on_a_slow_machine() {
    if !gpu() {
        return;
    }
    let folder = folder("even");
    let (gif, clean) = (folder.join("a.gif"), folder.join("b.gif"));
    let [first, second] = [gif.clone(), clean.clone()];
    let mut saved = Vec::new();
    game()
        .draw_offscreen(true)
        .system(move |ctx: &mut Ctx| {
            match ctx.time.sim_tick() {
                6 if !ctx.clips.is_recording() => ctx.clips.start(Clip::new(&first).fps(20)),
                66 if ctx.clips.is_recording() => {
                    ctx.clips.start(Clip::new(&second).fps(20).without_ui());
                }
                _ => {}
            }
            // Some frames take long.
            if ctx.time.frame().is_multiple_of(7) {
                std::thread::sleep(Duration::from_millis(30));
            }
            saved.extend(ctx.events.read::<ClipSaved>().iter().map(|s| s.error.clone()));
            assert!(saved.iter().all(Option::is_none), "{saved:?}");
        })
        .run_headless(100);
    let pictures = read_gif(&gif);
    assert!(pictures.len() >= 19, "{}", pictures.len());
    assert!(
        pictures.iter().all(|p| p.delay == 5),
        "each lasts a twentieth of a second"
    );
    let steps: Vec<f32> = pictures
        .windows(2)
        .map(|pair| pair[1].square().unwrap() - pair[0].square().unwrap())
        .collect();
    assert!(
        steps.iter().all(|step| *step == 3.0),
        "3 ticks from each to the next: {steps:?}"
    );
    assert!(pictures.iter().all(Picture::panel));
    let clean = read_gif(&clean);
    assert!(
        clean.iter().all(|p| p.square().is_some() && !p.panel()),
        "without the UI"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_last_seconds_are_kept_until_asked_for() {
    if !gpu() {
        return;
    }
    let folder = folder("last");
    let gif = folder.join("last.gif");
    let to = gif.clone();
    game()
        .draw_offscreen(true)
        .system(move |ctx: &mut Ctx| {
            match ctx.time.frame() {
                1 => ctx.clips.keep_last(1.0),
                120 => ctx.clips.save_last(&to),
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(4));
        })
        .run_headless(125);
    let pictures = read_gif(&gif);
    let long: u32 = pictures.iter().map(|p| u32::from(p.delay)).sum();
    assert!((60..=115).contains(&long), "about a second: {long}");
    let at = [&pictures[0], pictures.last().unwrap()].map(|p| p.square().unwrap());
    assert!(at[0] >= 50.0 && at[1] >= 110.0, "the last one, not the first: {at:?}");
    std::fs::remove_dir_all(folder).unwrap();
}

/// Plays the game of `test` in another process, because the environment says
/// what to do with it.
fn play(test: &str, envs: &[(&str, &Path)]) {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", test, "--nocapture"]);
    let output = command
        .envs(envs.iter().copied())
        .env("CLIPS_PLAY", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn a_recorded_input_becomes_a_clip_with_sound() {
    if std::env::var_os("CLIPS_PLAY").is_some() {
        if std::env::var_os("PONKO_CLIP").is_some() {
            return game().run();
        }
        // Goes right for 40 ticks and left for 20.
        return drop(
            game()
                .sim_system(|ctx: &mut Ctx| {
                    if ctx.time.sim_tick() == 40 {
                        ctx.input.feed(InputEvent::Key(Key::D, true));
                    }
                })
                .run_headless(60),
        );
    }
    if !gpu() {
        return;
    }
    let folder = folder("input");
    let (input, clip) = (folder.join("input.json"), folder.join("clip"));
    let test = "a_recorded_input_becomes_a_clip_with_sound";
    play(test, &[("PONKO_RECORD_INPUT", &input)]);
    play(
        test,
        &[
            ("PONKO_CLIP", &clip),
            ("PONKO_CLIP_INPUT", &input),
            ("PONKO_CLIP_SIZE", Path::new("640x360")),
        ],
    );
    let frame = |n: usize| read_png(&clip.join(format!("{n:05}.png")));
    assert!(clip.join("00060.png").exists() && !clip.join("00061.png").exists());
    assert_eq!(frame(1).size, [640, 360]);
    let at: Vec<f32> = (1..=60).map(|n| frame(n).square().unwrap()).collect();
    let furthest = at
        .iter()
        .position(|x| *x == at.iter().copied().fold(0.0, f32::max))
        .unwrap();
    assert!((38..=42).contains(&furthest), "it turns when D goes down: {at:?}");
    assert!(at[59] <= at[furthest] - 17.0, "{at:?}");

    let sound = std::fs::read(clip.join("sound.wav")).unwrap();
    let samples: Vec<i16> = sound[44..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes([s[0], s[1]]))
        .collect();
    assert_eq!(samples.len(), 48_000, "as long as the pictures");
    let begins = samples.iter().position(|s| s.unsigned_abs() > 1_000).unwrap();
    assert!((30_000..36_000).contains(&begins), "heard when D goes down: {begins}");
    std::fs::remove_dir_all(folder).unwrap();
}

/// A game that keeps its player's settings starts with the window they had.
/// Its clip has the window asked for, or the picture is squeezed into it.
#[test]
fn a_clip_of_another_shape_is_drawn_for_a_window_of_that_shape() {
    if std::env::var_os("CLIPS_PLAY").is_some() {
        return Game::new("shape", 320, 180)
            .player_settings::<()>()
            .system(|ctx: &mut Ctx| assert_eq!(ctx.window_size(), vec2(180.0, 180.0)))
            .run();
    }
    if !gpu() {
        return;
    }
    let folder = folder("shape");
    play(
        "a_clip_of_another_shape_is_drawn_for_a_window_of_that_shape",
        &[
            ("PONKO_CLIP", &folder.join("clip")),
            ("PONKO_CLIP_SIZE", Path::new("360x360")),
            ("PONKO_CLIP_SECONDS", Path::new("0.1")),
            ("PONKO_DATA_DIR", &folder.join("data")),
        ],
    );
    assert_eq!(read_png(&folder.join("clip/00001.png")).size, [360, 360]);
    std::fs::remove_dir_all(folder).unwrap();
}
