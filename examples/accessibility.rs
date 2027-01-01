//! What players need to be able to play at all, in one small scene: keys to
//! change, text size, captions that point at their sound, less movement, run
//! by holding or by pressing once, and a volume for each kind of sound.
//!
//! The engine has all of it. What a game does itself is little: it says what
//! a sound says (`ctx.caption`), names its actions, asks
//! `ctx.ui.reduced_motion()` before it moves something only for the looks, and
//! opens the options page.
//!
//! Run with: `cargo run --release --example accessibility`

use ponko::audio::AudioEffects;
use ponko::captions::Caption;
use ponko::options::OptionsPage;
use ponko::prelude::*;

/// Someone who says something now and then.
struct Speaker {
    name: &'static str,
    color: Color,
    at: Vec2,
    voice: Sound,
    lines: &'static [&'static str],
}

struct Scene {
    speakers: Vec<Speaker>,
    bell: Sound,
    player: Vec2,
    /// Seconds until the next sound, and how many there were.
    next: f32,
    count: usize,
}

const BELL: Vec2 = vec2(1150.0, 150.0);

fn main() {
    Game::new("Accessibility", 1280, 720)
        .with_bars(Color::BLACK) // the whole picture, whatever the window's shape
        .player_settings::<()>()
        .setup(setup)
        .system(menus)
        .system(talk)
        .system(walk)
        .system(draw)
        .run();
}

fn setup(ctx: &mut Ctx) {
    let mut keys = ActionMap::default();
    keys.move2d("move");
    keys.button("run", (Key::LeftShift, GamepadButton::West));
    keys.button("options", (Key::O, GamepadButton::Start));
    ctx.input.set_actions(keys);
    // Each bus is a volume on the options page.
    ctx.audio.bus("sfx");
    ctx.audio.bus("voices");
    let speakers = vec![
        Speaker {
            name: "Mira",
            color: Color::hex(0x7fd1ff),
            at: vec2(160.0, 420.0),
            voice: voice(ctx, 330.0),
            lines: &[
                "Good evening! Mind the wet stones.",
                "The ferry leaves when the bell rings twice.",
            ],
        },
        Speaker {
            name: "Old Tom",
            color: Color::hex(0xffc26b),
            at: vec2(700.0, 500.0),
            voice: voice(ctx, 130.0),
            lines: &[
                "Did you hear that bell?",
                "I have walked here for forty years, and slowly.",
            ],
        },
    ];
    let bell = ctx
        .audio
        .create(22_050, &tone(1.6, |t| (-3.0 * t).exp() * (t * 660.0 * TAU).sin()));
    ctx.world.insert_resource(Scene {
        speakers,
        bell,
        player: vec2(440.0, 560.0),
        next: 1.0,
        count: 0,
    });
    ctx.gfx.clear(Color::hex(0x18222f));
    // Before the first sound, so that nobody misses it.
    options(ctx);
}

const TAU: f32 = std::f32::consts::TAU;

/// `seconds` of a sound that has `wave` at each time.
fn tone(seconds: f32, wave: impl Fn(f32) -> f32) -> Vec<f32> {
    let count = (seconds * 22_050.0) as usize;
    (0..count).map(|i| 0.3 * wave(i as f32 / 22_050.0)).collect()
}

/// Murmuring in syllables, about as long as a sentence.
fn voice(ctx: &mut Ctx, pitch: f32) -> Sound {
    let murmur = |t: f32| {
        let syllable = (t * 4.0 * std::f32::consts::PI).sin().abs();
        let melody = pitch * (1.0 + 0.08 * (t * 5.0).sin());
        syllable * (t * melody * TAU).sin()
    };
    ctx.audio.create(22_050, &tone(2.8, murmur))
}

/// The engine's page. "Run" can be held or pressed once: only the game knows
/// which of its actions are held.
fn options(ctx: &mut Ctx) {
    ctx.open_options(OptionsPage::default().captions().hold_or_press("run"));
}

fn menus(ctx: &mut Ctx) {
    if !ctx.ui.wants_keyboard() && ctx.input.action_pressed("options") {
        options(ctx);
    }
}

fn talk(ctx: &mut Ctx) {
    if ctx.options_open() {
        return;
    }
    let dt = ctx.time.dt();
    let scene = ctx.world.resource_mut::<Scene>();
    scene.next -= dt;
    if scene.next > 0.0 {
        return;
    }
    scene.next = 4.0;
    let count = scene.count;
    scene.count += 1;
    if count % 3 == 2 {
        let bell = scene.bell;
        let playing = ctx.audio.play(bell);
        ctx.caption(playing, Caption::new("[A bell rings]").at(BELL));
        return;
    }
    let speaker = &scene.speakers[count % 3];
    let caption = Caption::new(speaker.lines[(count / 3) % speaker.lines.len()])
        .speaker(speaker.name)
        .color(speaker.color)
        .at(speaker.at);
    let voice = speaker.voice;
    let bus = ctx.audio.bus("voices");
    let playing = ctx
        .audio
        .play_on(voice, SoundParams::default(), bus, AudioEffects::default());
    ctx.caption(playing, caption);
}

fn walk(ctx: &mut Ctx) {
    if ctx.ui.wants_keyboard() {
        return;
    }
    let speed = if ctx.input.action_down("run") { 420.0 } else { 160.0 };
    let step = ctx.input.action_axis2("move") * speed * ctx.time.dt();
    let scene = ctx.world.resource_mut::<Scene>();
    scene.player = (scene.player + step).clamp(vec2(30.0, 330.0), vec2(1250.0, 690.0));
}

fn draw(ctx: &mut Ctx) {
    // Water that rocks is only for the looks: it rests for those who asked.
    let time = if ctx.ui.reduced_motion() {
        0.0
    } else {
        ctx.time.elapsed() as f32
    };
    for i in 0..9 {
        let y = 190.0 + i as f32 * 12.0 + (time * 1.5 + i as f32).sin() * 5.0;
        ctx.gfx.draw_rect(Rect::new(0.0, y, 1280.0, 5.0), Color::hex(0x2c4a66));
    }
    ctx.gfx
        .draw_rect(Rect::new(0.0, 310.0, 1280.0, 410.0), Color::hex(0x34383f));
    ctx.gfx.draw_circle(BELL, 26.0, Color::hex(0xd9a441));
    let running = ctx.input.action_down("run");
    let scene = ctx.world.resource::<Scene>();
    for speaker in &scene.speakers {
        ctx.gfx.draw_circle(speaker.at, 24.0, speaker.color);
    }
    ctx.gfx.draw_circle(scene.player, 20.0, Color::WHITE);
    if running {
        ctx.gfx.draw_circle(scene.player, 8.0, Color::hex(0xe05252));
    }
    let key = ctx.input.action_glyphs("options").to_string();
    let text = format!("{key}: options");
    ctx.gfx
        .draw_text(&text, vec2(20.0, 20.0), 24.0 * ctx.settings.text_size(), Color::WHITE);
}
