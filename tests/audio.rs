//! Sounds, checked headless: loading and decoding work, playing is silent.

use ponko::actions::InputEvent;
use ponko::prelude::*;
use ponko::scenario::InputScenario;

fn in_tick(f: impl FnMut(&mut Ctx) + 'static) {
    Game::new("audio", 1, 1).sim_system(f).run_headless(1);
}

// Decoding sound files needs the `audio` feature: without it a sound only
// has to exist, and lasts zero seconds.

/// A mono 16-bit PCM WAV file.
#[cfg(feature = "audio")]
fn wav(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(feature = "audio")]
fn temp_file(name: &str, bytes: &[u8]) -> String {
    let path = std::env::temp_dir().join(format!("ponko-audio-{}-{name}", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn generated_sounds_know_their_length() {
    in_tick(|ctx| {
        let beep = ctx.audio.create(8000, &vec![0.0; 4000]);
        assert!((beep.seconds() - 0.5).abs() < 1e-3, "{}", beep.seconds());
        let playing = ctx.audio.play(beep);
        ctx.audio.stop(playing); // silent headless, but fine to call
    });
}

#[cfg(feature = "audio")]
#[test]
fn wav_files_load() {
    let path = temp_file("tone.wav", &wav(22_050, &vec![1000; 22_050 / 4]));
    in_tick(move |ctx| {
        let tone = ctx.audio.load_sound(&path);
        assert!((tone.seconds() - 0.25).abs() < 0.01, "{}", tone.seconds());
        ctx.audio.play_ex(
            tone,
            SoundParams::default()
                .with_volume(0.5)
                .with_speed(2.0)
                .with_looping(true),
        );
    });
}

/// A mono 16-bit AIFF file (big-endian samples, an 80-bit float rate).
#[cfg(feature = "audio")]
fn aiff(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"FORM");
    out.extend_from_slice(&(4 + 26 + 16 + data_len).to_be_bytes());
    out.extend_from_slice(b"AIFFCOMM");
    out.extend_from_slice(&18u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // mono
    out.extend_from_slice(&(samples.len() as u32).to_be_bytes());
    out.extend_from_slice(&16u16.to_be_bytes());
    let exponent = 31 - sample_rate.leading_zeros();
    out.extend_from_slice(&(16_383 + exponent as u16).to_be_bytes());
    out.extend_from_slice(&(u64::from(sample_rate) << (63 - exponent)).to_be_bytes());
    out.extend_from_slice(b"SSND");
    out.extend_from_slice(&(8 + data_len).to_be_bytes());
    out.extend_from_slice(&[0; 8]); // offset, block size
    for s in samples {
        out.extend_from_slice(&s.to_be_bytes());
    }
    out
}

/// A mono IMA ADPCM WAV file of `blocks` 256-byte blocks (505 samples
/// each), every one starting at `first` and holding still.
#[cfg(feature = "audio")]
fn ima_adpcm(sample_rate: u32, blocks: u32, first: i16) -> Vec<u8> {
    let data_len = blocks * 256;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(4 + 28 + 12 + 8 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&20u32.to_le_bytes());
    out.extend_from_slice(&0x11u16.to_le_bytes()); // IMA ADPCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 256 / 505).to_le_bytes());
    out.extend_from_slice(&256u16.to_le_bytes()); // block align
    out.extend_from_slice(&4u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&505u16.to_le_bytes()); // samples per block
    out.extend_from_slice(b"fact");
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&(blocks * 505).to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for _ in 0..blocks {
        out.extend_from_slice(&first.to_le_bytes());
        out.extend_from_slice(&[0, 0]); // step index, reserved
        out.extend_from_slice(&[0; 252]); // nibbles of 0: no change
    }
    out
}

#[cfg(feature = "audio")]
#[test]
fn aiff_files_load_and_play() {
    let path = temp_file("tone.aiff", &aiff(22_050, &vec![16_384; 22_050 / 4]));
    Game::new("audio", 1, 1).run_headless_with(0, move |ctx| {
        let tone = ctx.audio.load_sound(&path);
        assert!((tone.seconds() - 0.25).abs() < 0.01, "{}", tone.seconds());
        ctx.audio.open_offline(22_050);
        ctx.audio.play(tone);
        let mix = ctx.audio.render_offline(0.1);
        assert!((mix[1000][0] - 0.5).abs() < 0.01, "{:?}", mix[1000]);
    });
}

#[cfg(feature = "audio")]
#[test]
fn ima_adpcm_wav_files_load_and_play() {
    let path = temp_file("tone-adpcm.wav", &ima_adpcm(22_050, 11, 16_384));
    Game::new("audio", 1, 1).run_headless_with(0, move |ctx| {
        let tone = ctx.audio.load_sound(&path);
        assert!((tone.seconds() - 5555.0 / 22_050.0).abs() < 0.01, "{}", tone.seconds());
        ctx.audio.open_offline(22_050);
        ctx.audio.play(tone);
        let mix = ctx.audio.render_offline(0.1);
        assert!(mix[1000][0] > 0.3, "{:?}", mix[1000]);
    });
}

#[cfg(feature = "audio")]
#[test]
#[should_panic(expected = "is not a valid sound: it is a text file, not a sound")]
fn files_that_are_not_sound_say_so() {
    let path = temp_file("bad.ogg", b"this is not audio");
    Game::new("audio", 1, 1).run_headless_with(0, move |ctx| {
        ctx.audio.load_sound(&path);
    });
}

#[test]
#[should_panic(expected = "not found in assets/")]
fn missing_sounds_say_where_they_looked() {
    Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
        ctx.audio.load_sound("no-such-sound.ogg");
    });
}

#[cfg(feature = "audio")]
#[test]
fn loading_a_sound_file_twice_gives_the_same_sound() {
    let path = temp_file("twice.wav", &wav(22_050, &vec![1000; 2205]));
    in_tick(move |ctx| {
        let a = ctx.audio.load_sound(&path);
        let b = ctx.audio.load_sound(&path);
        assert_eq!(a, b);
        assert_ne!(a, ctx.audio.create(8000, &[0.0; 80]));
    });
}

#[test]
fn started_lists_what_was_played_with_its_bus_and_volume_and_each_gets_its_own_handle() {
    in_tick(|ctx| {
        let beep = ctx.audio.create(8000, &[0.0; 800]);
        let music = ctx.audio.bus("music");
        assert!(ctx.audio.started().is_empty());
        let a = ctx.audio.play(beep);
        let b = ctx.audio.play_on(
            beep,
            SoundParams::default()
                .with_volume(0.25)
                .with_speed(2.0)
                .with_looping(true),
            music,
            ponko::audio::AudioEffects::default(),
        );
        assert_ne!(a, b, "headless handles differ too");
        let sfx = ctx.audio.bus("sfx");
        let started = ctx.audio.started();
        assert_eq!(started.len(), 2);
        assert_eq!((started[0].playing, started[0].bus, started[0].volume), (a, sfx, 1.0));
        assert_eq!(
            (
                started[1].playing,
                started[1].bus,
                started[1].volume,
                started[1].speed,
                started[1].looping
            ),
            (b, music, 0.25, 2.0, true)
        );
    });
}

#[test]
fn started_starts_over_each_tick_and_each_frame() {
    #[derive(Default)]
    struct Counts(Vec<(&'static str, u64, usize)>);
    let world = Game::new("audio", 1, 1)
        .setup(|ctx| {
            let beep = ctx.audio.create(8000, &[0.0; 800]);
            ctx.world.insert_resource(beep);
            ctx.world.insert_resource(Counts::default());
        })
        .sim_system(|ctx: &mut Ctx| {
            let beep = *ctx.world.resource::<Sound>();
            ctx.audio.play(beep);
            let entry = ("tick", ctx.time.sim_tick(), ctx.audio.started().len());
            ctx.world.resource_mut::<Counts>().0.push(entry);
        })
        .system(|ctx: &mut Ctx| {
            let entry = ("frame before", ctx.time.frame(), ctx.audio.started().len());
            let beep = *ctx.world.resource::<Sound>();
            ctx.audio.play(beep);
            ctx.audio.play(beep);
            let after = ("frame after", ctx.time.frame(), ctx.audio.started().len());
            ctx.world.resource_mut::<Counts>().0.extend([entry, after]);
        })
        .headless_frames(true)
        .run_headless(3);
    let counts: Vec<usize> = world.resource::<Counts>().0.iter().map(|c| c.2).collect();
    // Each tick sees its own sound only; the frame systems after it start from none.
    assert_eq!(counts, [1, 0, 2, 1, 0, 2, 1, 0, 2]);
}

#[cfg(feature = "3d")]
#[test]
fn a_sound_played_at_a_point_is_listed_with_the_distance_fall_off_applied() {
    in_tick(|ctx| {
        let beep = ctx.audio.create(8000, &[0.0; 800]);
        let settings = ponko::d3::AudioSettings::default();
        ctx.audio.play_at(beep, ctx.scene3d.camera.position, settings);
        ctx.audio
            .play_at(beep, ctx.scene3d.camera.position + Vec3::X * 1000.0, settings);
        let started = ctx.audio.started();
        assert_eq!(started[0].volume, 1.0, "at the listener: full volume");
        assert!(started[1].volume < 0.1, "far away: {}", started[1].volume);
        assert_ne!(started[0].playing, started[1].playing);
    });
}

// ANCHOR: headless_ears
#[derive(Default)]
struct Heard(Vec<(u64, f32)>, bool);

#[test]
fn a_test_hears_what_a_click_played_and_sees_the_game_ask_to_quit() {
    let world = Game::new("t", 800, 600)
        .setup(|ctx| {
            let beep = ctx.audio.create(8000, &[0.0; 800]);
            ctx.world.insert_resource(beep);
            ctx.world.insert_resource(Heard::default());
        })
        // The game: a click plays a beep as loud as the pointer is far right; Q quits.
        .sim_system(|ctx: &mut Ctx| {
            if ctx.input.mouse_pressed(MouseButton::Left) {
                let (beep, volume) = (*ctx.world.resource::<Sound>(), ctx.input.mouse_pos().x / 800.0);
                ctx.audio.play_ex(beep, SoundParams::default().with_volume(volume));
            }
            if ctx.input.key_pressed(Key::Q) {
                ctx.quit();
            }
        })
        // The test's ears.
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let heard: Vec<_> = ctx.audio.started().iter().map(|s| (tick, s.volume)).collect();
            let quit = ctx.quit_requested();
            let log = ctx.world.resource_mut::<Heard>();
            log.0.extend(heard);
            log.1 = quit;
        })
        .input_scenario(
            InputScenario::new()
                .at(1, InputEvent::MouseMove(vec2(600.0, 300.0)))
                .at(2, InputEvent::Mouse(MouseButton::Left, true))
                .at(4, InputEvent::Key(Key::Q, true)),
        )
        .run_headless(60);
    let heard = world.resource::<Heard>();
    assert_eq!(heard.0, [(2, 0.75)]);
    assert!(heard.1, "Q asked to quit");
}
// ANCHOR_END: headless_ears

#[test]
fn every_sound_that_ends_is_told_once_and_whether_it_was_cut_off() {
    use ponko::audio::{SoundEnded, SoundState};
    #[derive(Default)]
    struct Told(Vec<(Playing, bool, u64)>);
    let world = Game::new("audio", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            for over in ctx.events.read::<SoundEnded>() {
                assert_eq!(ctx.audio.state(over.playing), SoundState::Ended);
                let told = (over.playing, over.stopped, tick);
                ctx.world.resource_mut::<Told>().0.push(told);
            }
        })
        .run_headless_with(60, |ctx| {
            ctx.world.insert_resource(Told::default());
            // A tenth of a second each, at 60 ticks a second.
            let beep = ctx.audio.create(1000, &[0.0; 100]);
            let whole = ctx.audio.play(beep);
            let slow = ctx.audio.play_ex(beep, SoundParams::default().with_speed(0.25));
            let cut = ctx.audio.play(beep);
            ctx.audio.stop(cut);
            let faded = ctx.audio.play_ex(beep, SoundParams::default().with_looping(true));
            ctx.audio.fade_out(faded, 0.2);
            let looping = ctx.audio.play_ex(beep, SoundParams::default().with_looping(true));
            assert!(ctx.audio.is_playing(whole) && !ctx.audio.is_playing(cut));
            ctx.world.insert_resource([whole, slow, cut, faded, looping]);
        });
    let [whole, slow, cut, faded, looping] = *world.resource::<[Playing; 5]>();
    let told = &world.resource::<Told>().0;
    let of = |p: Playing| told.iter().filter(|t| t.0 == p).copied().collect::<Vec<_>>();
    assert!(matches!(of(whole)[..], [(_, false, 5..=8)]), "{told:?}");
    assert!(matches!(of(slow)[..], [(_, false, 23..=27)]), "{told:?}");
    assert!(matches!(of(cut)[..], [(_, true, 0..=2)]), "{told:?}");
    assert!(matches!(of(faded)[..], [(_, true, 11..=15)]), "{told:?}");
    assert!(of(looping).is_empty(), "{told:?}");
}

#[test]
fn a_sound_that_fades_out_ends_whatever_is_asked_of_it_meanwhile() {
    // A game that sets its engine's volume every frame, and one that asks
    // for the fade as long as the player is out of the car.
    let ended = |offline: bool, each: fn(&mut Ctx, Playing)| {
        let world = Game::new("audio", 1, 1)
            .sim_system(move |ctx: &mut Ctx| {
                let engine = *ctx.world.resource::<Playing>();
                let _ = ctx.audio.render_offline(1.0 / 60.0);
                if ctx.audio.is_playing(engine) {
                    each(ctx, engine);
                    *ctx.world.resource_mut::<u64>() = ctx.time.sim_tick();
                }
            })
            .run_headless_with(60, move |ctx| {
                if offline {
                    ctx.audio.open_offline(48_000);
                }
                let hum = ctx.audio.create(1000, &[0.1; 100]);
                let engine = ctx.audio.play_ex(hum, SoundParams::default().with_looping(true));
                ctx.audio.fade_out(engine, 0.2);
                ctx.world.insert_resource(engine);
                ctx.world.insert_resource(0u64);
            });
        *world.resource::<u64>()
    };
    for offline in [false, true] {
        let volume = ended(offline, |ctx, engine| ctx.audio.set_volume(engine, 0.8, 0.0));
        assert!(
            (9..=20).contains(&volume),
            "offline {offline}: heard until tick {volume}"
        );
        let again = ended(offline, |ctx, engine| ctx.audio.fade_out(engine, 0.2));
        assert!((9..=20).contains(&again), "offline {offline}: heard until tick {again}");
        let sooner = ended(offline, |ctx, engine| ctx.audio.fade_out(engine, 0.05));
        assert!(sooner <= 8, "offline {offline}: heard until tick {sooner}");
    }
}

#[cfg(feature = "audio")]
#[test]
fn a_sound_file_in_memory_plays_and_shows_its_samples() {
    use ponko::audio::SoundSamples;
    let bytes = wav(1000, &[0, i16::MAX, 0, i16::MIN]);
    let samples = SoundSamples::decode(bytes.clone()).unwrap();
    assert_eq!((samples.rate, samples.frames.len()), (1000, 4));
    assert!(samples.frames[1][0] > 0.99 && samples.frames[3][1] < -0.99);
    assert!(SoundSamples::decode(b"<html>".to_vec()).is_err());
    in_tick(move |ctx| {
        let sound = ctx.audio.load_sound_bytes(bytes.clone()).unwrap();
        assert!((sound.seconds() - 0.004).abs() < 1e-6);
        assert!(ctx.audio.load_sound_bytes(b"<html>".to_vec()).is_err());
    });
}

#[cfg(feature = "3d")]
#[test]
fn a_sound_with_a_place_is_saved_by_its_file() {
    use ponko::d3::{AudioSettings, AudioSource};
    use serde_json::json;
    in_tick(|ctx| {
        let wind = json!({ "sound": "coin_dash/sounds/win.ogg", "looping": true, "rolloff": "linear" });
        let e = ctx.world.spawn((ponko::d3::Transform::default(),));
        let error = ctx.world.set_json(e, "AudioSource3D", wind.clone()).unwrap_err();
        assert!(error.to_string().contains("isn't loaded"), "{error}");
        ctx.load_scene_assets(&json!({ "AudioSource3D": wind.clone() }))
            .unwrap();
        ctx.world.set_json(e, "AudioSource3D", wind).unwrap();
        let saved = ctx.world.get_json(e, "AudioSource3D").unwrap();
        assert_eq!(saved["sound"], "coin_dash/sounds/win.ogg");
        assert_eq!((&saved["looping"], &saved["volume"]), (&json!(true), &json!(1.0)));
        // One made in code has no name to save it by.
        let beep = ctx.audio.create(1000, &[0.0; 100]);
        ctx.world.insert(e, AudioSource::new(beep, AudioSettings::default()));
        assert!(ctx.world.get_json(e, "AudioSource3D").is_err());
    });
}
