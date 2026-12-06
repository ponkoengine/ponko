//! Inspect raw controls and try short, low-strength force feedback effects.
//! Run with: cargo run --features gamepad-sdl --example joystick
use ponko::input::{ForceFeedback, ForceFeedbackEffects, ForceRamp, ForceWaveform, MAX_JOYSTICKS, PeriodicForce};
use ponko::prelude::*;

#[derive(Default)]
struct Readings {
    axes: Vec<f32>,
    hats: Vec<glam::IVec2>,
}

fn main() {
    println!("Move controls and press buttons to see their raw values in this terminal.");
    println!("Hold a key to try force feedback on the current joystick:");
    println!("1 spring, 2 constant, 3 damper, 4 friction, 5 sine, 6 square,");
    println!("7 triangle, 8 rising sawtooth, 9 falling sawtooth, 0 ramp, A autocenter.");
    println!("Hold G while playing an effect to reduce gain. Tab selects a device; Esc exits.");

    let mut previous: [Readings; MAX_JOYSTICKS] = std::array::from_fn(|_| Readings::default());
    let mut selected = None;
    Game::new("Joystick monitor — readings in the terminal", 600, 240)
        .sim_system(move |ctx: &mut Ctx| {
            let input = &mut ctx.input;
            let mut connected = [None; MAX_JOYSTICKS];
            for (at, &joystick) in input.joysticks().iter().enumerate() {
                connected[at] = Some(joystick);
            }
            if input.key_pressed(Key::Tab) {
                selected = connected
                    .iter()
                    .position(|&slot| slot == selected)
                    .and_then(|at| connected.get(at + 1).copied().flatten())
                    .or(connected[0]);
                println!("Selected joystick {:?}", selected.map(|j| j.slot()));
            }
            if selected.is_none_or(|j| input.joystick_info(j).is_none()) {
                selected = connected[0];
            }
            for joystick in input.joysticks_disconnected() {
                previous[joystick.slot()] = Readings::default();
                println!("{} disconnected", joystick.slot());
            }
            for joystick in connected.into_iter().flatten() {
                let slot = joystick.slot();
                let Some(info) = input.joystick_info(joystick) else {
                    continue;
                };
                let last = &mut previous[slot];
                if input.joysticks_connected().any(|j| j == joystick) {
                    println!(
                        "{slot} connected: {} {:?}, USB {:?}:{:?}, {} axes, {} buttons, {} hats",
                        info.name, info.kind, info.vendor_id, info.product_id, info.axes, info.buttons, info.hats
                    );
                    println!(
                        "  {:?}, {:?}",
                        info.force_feedback,
                        input.extended_force_feedback_support(joystick)
                    );
                    last.axes = vec![f32::INFINITY; info.axes];
                    last.hats = vec![glam::IVec2::splat(2); info.hats];
                }
                for (i, before) in last.axes.iter_mut().enumerate() {
                    let value = input.joystick_axis(joystick, i);
                    if (value - *before).abs() >= 0.02 {
                        println!("{slot} axis {i}: {value:+.3}");
                        *before = value;
                    }
                }
                for i in 0..info.buttons {
                    if input.joystick_pressed(joystick, i) {
                        println!("{slot} button {i}: down");
                    }
                    if input.joystick_released(joystick, i) {
                        println!("{slot} button {i}: up");
                    }
                }
                for (i, before) in last.hats.iter_mut().enumerate() {
                    let value = input.joystick_hat(joystick, i);
                    if value != *before {
                        println!("{slot} hat {i}: {value}");
                        *before = value;
                    }
                }
                let effects = if selected == Some(joystick) {
                    effects_for_keys(input)
                } else {
                    ForceFeedbackEffects::OFF
                };
                input.set_force_feedback_effects(joystick, effects);
            }
            if input.key_pressed(Key::Escape) {
                ctx.quit();
            }
        })
        .run(|_| {});
}

fn effects_for_keys(input: &ponko::input::Input) -> ForceFeedbackEffects {
    let strength = |key| if input.key_down(key) { 0.15 } else { 0.0 };
    let periodic = [
        (Key::Num5, ForceWaveform::Sine),
        (Key::Num6, ForceWaveform::Square),
        (Key::Num7, ForceWaveform::Triangle),
        (Key::Num8, ForceWaveform::SawtoothUp),
        (Key::Num9, ForceWaveform::SawtoothDown),
    ]
    .into_iter()
    .find(|&(key, _)| input.key_down(key))
    .map(|(_, waveform)| PeriodicForce {
        waveform,
        strength: 0.10,
        hz: 12.0,
    });
    ForceFeedbackEffects {
        base: ForceFeedback {
            spring: strength(Key::Num1),
            spring_center: 0.2,
            constant: strength(Key::Num2),
            damper: strength(Key::Num3),
            friction: strength(Key::Num4),
            autocenter: strength(Key::A),
            ..ForceFeedback::OFF
        },
        periodic,
        ramp: input.key_down(Key::Num0).then_some(ForceRamp {
            start: -0.10,
            end: 0.10,
            duration_ms: 750,
        }),
        gain: input.key_down(Key::G).then_some(0.5),
    }
}
