//! Tick-indexed input scenarios: scripted raw input and assertions, run
//! through the real input and action path, for reproducible gameplay tests
//! and for tools that drive a running game.
//!
//! ```
//! use ponko::actions::InputEvent;
//! use ponko::prelude::*;
//! use ponko::scenario::{InputScenario, ScenarioCheck};
//!
//! let jump = InputScenario::new()
//!     .at(2, InputEvent::Key(Key::Space, true))
//!     .expect(2, ScenarioCheck::action("jump").pressed(true))
//!     .at(5, InputEvent::Key(Key::Space, false));
//! Game::new("Crab Quest", 1280, 720).input_scenario(jump).run_headless_with(7, |ctx| {
//!     let mut map = ActionMap::default();
//!     map.button("jump", Key::Space);
//!     ctx.input.set_actions(map);
//! });
//! ```
//!
//! See [Input scenarios](https://ponko.dev/guide/actions.html#input-scenarios) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! A scenario is a list of steps keyed by simulation tick. Input steps feed
//! an [`InputEvent`] before that tick's simulation systems run; check steps
//! look at the game after they ran. A run reports its outcome in a
//! [`ScenarioReport`] kept in the world, with the failing step and tick when
//! a check fails. Scenarios also read from and write to a small versioned
//! JSON format (see [`InputScenario::from_json`]).

use serde_json::{Value, json};

use crate::actions::InputEvent;
use crate::ctx::Ctx;
use crate::reflect::WorldReflect;
use crate::time::Time;
pub use ponko_input::scenario::{
    InputScenario, MAX_SCENARIO_STEPS, MAX_SCENARIO_TICKS, SCENARIO_VERSION, ScenarioCheck, ScenarioError,
    ScenarioFailure, ScenarioReport, ScenarioStatus,
};
use ponko_input::scenario::{Leftover, ScenarioRun, UiStep, held_inputs, ticks_since};
pub(crate) use ponko_input::scenario::{RunOrigin, ScenarioClock};

/// The game's time as scenarios see it.
pub(crate) struct GameClock<'a>(pub(crate) &'a mut Time);

impl ScenarioClock for GameClock<'_> {
    fn next_tick(&self) -> u64 {
        // A system runs inside a tick, so its scenario's tick 0 is the next one.
        if self.0.in_sim() {
            self.0.sim_tick() + 1
        } else {
            self.0.sim_tick()
        }
    }
    fn queue_steps(&mut self, ticks: u64) {
        self.0.queue_steps(ticks);
    }
    fn drop_pending_steps(&mut self, ticks: u64) {
        self.0.drop_pending_steps(ticks);
    }
}

/// # Playing a recorded scenario
impl Ctx {
    /// Starts `scenario` on the next simulation tick, which is its tick 0,
    /// replacing (and cancelling) one that is running. Use it from systems and
    /// tests; [`Game::input_scenario`](crate::game::Game::input_scenario) starts one
    /// with the game. The run's [`ScenarioReport`] is kept in `ctx.world`
    /// and its ticks are counted on `ctx.time`.
    /// ```
    /// use ponko::prelude::*;
    /// struct PressedOn(Option<u64>);
    ///
    /// let game = Game::new("t", 1, 1)
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         if ctx.time.sim_tick() == 3 {
    ///             // Started during tick 3, so the scenario's tick 0 is tick 4.
    ///             let scenario = ponko::scenario::InputScenario::new().at(0, ponko::actions::InputEvent::Key(Key::Space, true));
    ///             ctx.start_scenario(scenario);
    ///         }
    ///     })
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         if ctx.input.key_pressed(Key::Space) {
    ///             let tick = ctx.time.sim_tick();
    ///             ctx.world.resource_mut::<PressedOn>().0 = Some(tick);
    ///         }
    ///     });
    /// let world = game.run_headless_with(6, |ctx| ctx.world.insert_resource(PressedOn(None)));
    /// assert_eq!(world.resource::<ponko::scenario::ScenarioReport>().start_tick, 4);
    /// assert_eq!(world.resource::<PressedOn>().0, Some(4), "fed before tick 4's systems");
    /// ```
    pub fn start_scenario(&mut self, scenario: InputScenario) {
        self.input
            .start_scenario(&mut self.world, &mut GameClock(&mut self.time), scenario);
    }

    /// Ends the running scenario, releasing the keys, buttons and axes it
    /// still holds. Returns whether one was running. The report (in
    /// `ctx.world`) says `cancelled`.
    ///
    /// The input state is one shared set of held keys, with no record of
    /// which device holds one, so a key the scenario pressed is released even
    /// if a player is physically holding it too: it reads as up until its
    /// next key event. Only what the scenario itself left held is released.
    /// ```
    /// use ponko::prelude::*;
    /// let mut game = Game::new("t", 1, 1).sim_system(|ctx: &mut Ctx| {
    ///     if ctx.time.sim_tick() == 2 {
    ///         assert!(ctx.cancel_scenario());
    ///         assert!(!ctx.input.key_down(Key::Space)); // released
    ///     }
    /// });
    /// let scenario = ponko::scenario::InputScenario::new().at(0, ponko::actions::InputEvent::Key(Key::Space, true)).duration(10);
    /// let (world, report) = game.run_headless_scenario(scenario);
    /// assert_eq!(report.status, ponko::scenario::ScenarioStatus::Cancelled);
    /// ```
    pub fn cancel_scenario(&mut self) -> bool {
        self.input
            .cancel_scenario(&mut self.world, &mut GameClock(&mut self.time))
    }
}

/// A scenario taken off its input for the end of a tick, and what the
/// tick's checks found.
pub(crate) struct CheckedTick {
    run: ScenarioRun,
    rel: u64,
    passed: usize,
    failure: Option<ScenarioFailure>,
}

impl Ctx {
    /// Before a tick's simulation systems: feeds the input steps due.
    pub(crate) fn scenario_begin_tick(&mut self) {
        self.input.recording_tick_begins(self.time.sim_tick());
        let Some(mut run) = self.input.scenarios.run.take() else {
            // The run (if any) ended: the platform's insets apply again.
            self.window.release_scenario_safe_insets();
            return;
        };
        // Started by a system during an earlier tick: tick 0 is still to come.
        let Some(rel) = ticks_since(run.start, self.time.sim_tick()) else {
            self.input.scenarios.run = Some(run);
            return;
        };
        let mut fed = 0;
        while let Some(&(tick, step, event)) = run.scenario.inputs.get(run.next_input) {
            if tick > rel {
                break;
            }
            match event {
                InputEvent::GamepadConnected(pad) if let Some(info) = run.scenario.pad_info(step) => {
                    self.input.feed_gamepad_connected(pad, info.clone());
                }
                InputEvent::JoystickConnected(joystick) if let Some(info) = run.scenario.joystick_info(step) => {
                    self.input.feed_joystick_connected(joystick, info.clone());
                }
                _ => self.input.feed(event),
            }
            run.next_input += 1;
            fed += 1;
        }
        while let Some((tick, _, event)) = run.scenario.ime.get(run.next_ime) {
            if *tick > rel {
                break;
            }
            self.input.feed_ime(event.clone());
            run.next_ime += 1;
            fed += 1;
        }
        while let Some(&(tick, _, insets)) = run.scenario.safe.get(run.next_safe) {
            if tick > rel {
                break;
            }
            // Held until the run ends: a resize doesn't overwrite it.
            self.window.feed_scenario_safe_insets(insets);
            run.next_safe += 1;
            fed += 1;
        }
        if run.next_safe == 0 {
            // This run fed none (yet): one that ended before it held them.
            self.window.release_scenario_safe_insets();
        }
        // One UI step a frame: the UI takes one click per frame.
        if let Some((tick, step, ui)) = run.scenario.ui.get(run.next_ui)
            && *tick <= rel
            && run.ui_failure.is_none()
        {
            let text = match ui {
                UiStep::Click(_) => None,
                UiStep::Type(_, text) => Some(text.as_str()),
            };
            match self.script_ui_click(ui.node(), text) {
                Ok(()) => fed += 1,
                Err(message) => run.ui_failure = Some((*tick, *step, ui.what(), message)),
            }
            run.next_ui += 1;
        }
        if let Some(report) = self.world.get_resource_mut::<ScenarioReport>() {
            report.status = ScenarioStatus::Running;
            report.inputs_applied += fed;
        }
        self.input.scenarios.run = Some(run);
    }

    /// After the simulation systems of tick `sim_tick` (with headless
    /// frames, after its whole frame): runs the checks due. Hand the result
    /// to [`scenario_end_tick`](Self::scenario_end_tick).
    pub(crate) fn scenario_check_tick(&mut self, sim_tick: u64) -> Option<CheckedTick> {
        let mut run = self.input.scenarios.run.take()?;
        let Some(rel) = ticks_since(run.start, sim_tick) else {
            self.input.scenarios.run = Some(run);
            return None;
        };
        run.ticks_done += 1;
        let mut passed = 0;
        let mut failure = run
            .ui_failure
            .take()
            .map(|(tick, step, check, message)| ScenarioFailure {
                step,
                tick,
                sim_tick,
                check,
                expected: Value::Null,
                actual: Value::Null,
                message,
            });
        while let Some((tick, step, check)) = run.scenario.checks.get(run.next_check)
            && failure.is_none()
        {
            if *tick > rel {
                break;
            }
            let outcome = evaluate(self, check);
            run.next_check += 1;
            match outcome {
                Ok(()) => passed += 1,
                Err(mut f) => {
                    f.step = *step;
                    f.tick = *tick;
                    f.sim_tick = sim_tick;
                    failure = Some(*f);
                    break;
                }
            }
        }
        if failure.is_none()
            && rel + 1 >= run.ticks
            && let Some((tick, step, ui)) = run.scenario.ui.get(run.next_ui)
            && *tick <= rel
        {
            failure = Some(ScenarioFailure {
                step: *step,
                tick: *tick,
                sim_tick,
                check: ui.what(),
                expected: Value::Null,
                actual: Value::Null,
                message: format!(
                    "the scenario's {} ticks were over before this step's turn: the UI does one step a tick, \
                     and earlier ones were still waiting",
                    run.ticks
                ),
            });
        }
        Some(CheckedTick {
            run,
            rel,
            passed,
            failure,
        })
    }

    /// Ends the run on a failure or when its duration is over. The input it
    /// lets go is released after the tick: the next one sees the releases.
    pub(crate) fn scenario_end_tick(&mut self, checked: Option<CheckedTick>) {
        let Some(CheckedTick {
            run,
            rel,
            passed,
            mut failure,
        }) = checked
        else {
            return;
        };
        let done = rel + 1 >= run.ticks;
        let release = failure.is_some() || (done && run.scenario.release_when_done);
        let released = if release { self.input.release_held(&run) } else { 0 };
        // A tool's scenario that finished and kept its input: stays owned.
        let left = if done && !release && run.tool {
            held_inputs(&run.scenario.inputs[..run.next_input])
        } else {
            Vec::new()
        };
        let still_held = left.len();
        if still_held > 0 {
            self.input.scenarios.leftover = Some(Leftover {
                held: left,
                owner: run.owner,
            });
        }
        if let Some(report) = self.world.get_resource_mut::<ScenarioReport>() {
            report.ticks_run = rel + 1;
            report.checks_passed += passed;
            report.released = released;
            report.still_held = still_held;
            if failure.is_some() {
                report.status = ScenarioStatus::Failed;
                report.failure = failure.take();
                // Only the steps this run queued for itself are dropped, not
                // ticks another client asked for.
                self.time.drop_pending_steps(run.remaining_own());
            } else if done {
                report.status = ScenarioStatus::Passed;
            }
        }
        // `failure` was moved into the report when there is one.
        let ended = done || release;
        if !ended {
            self.input.scenarios.run = Some(run);
        }
    }
}

fn failure(check: impl Into<String>, expected: Value, actual: Value, message: String) -> Box<ScenarioFailure> {
    Box::new(ScenarioFailure {
        step: 0,
        tick: 0,
        sim_tick: 0,
        check: check.into(),
        expected,
        actual,
        message,
    })
}

/// Compares JSON, numbers by value (`3` equals `3.0`).
fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y || x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| json_eq(x, y)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

/// `Ok` if `check` holds now. The failure's step and ticks are filled in by the caller.
fn evaluate(ctx: &Ctx, check: &ScenarioCheck) -> Result<(), Box<ScenarioFailure>> {
    match check {
        ScenarioCheck::Action {
            name,
            player,
            pressed,
            down,
            released,
        } => {
            let label = match player {
                Some(player) => format!("action {name} of player {player}"),
                None => format!("action {name}"),
            };
            let id = ctx.input.actions.resolve(name).map_err(|e| {
                failure(
                    &label,
                    Value::Null,
                    Value::Null,
                    format!("no action `{name}` is bound ({e})"),
                )
            })?;
            let actual = match player.map(|p| ctx.input.player(p)) {
                Some(input) => [
                    ("pressed", input.action_pressed(id)),
                    ("down", input.action_down(id)),
                    ("released", input.action_released(id)),
                ],
                None => [
                    ("pressed", ctx.input.action_pressed(id)),
                    ("down", ctx.input.action_down(id)),
                    ("released", ctx.input.action_released(id)),
                ],
            };
            let wanted = [("pressed", pressed), ("down", down), ("released", released)];
            let mut expected = serde_json::Map::new();
            let mut seen = serde_json::Map::new();
            let mut wrong = Vec::new();
            for ((key, want), (_, have)) in wanted.into_iter().zip(actual) {
                if let Some(want) = want {
                    expected.insert(key.into(), json!(want));
                    seen.insert(key.into(), json!(have));
                    if *want != have {
                        wrong.push(format!("{key}: expected {want}, saw {have}"));
                    }
                }
            }
            if wrong.is_empty() {
                return Ok(());
            }
            Err(failure(
                &label,
                Value::Object(expected),
                Value::Object(seen),
                format!("action `{name}` {}", wrong.join("; ")),
            ))
        }
        ScenarioCheck::Resource { name, pointer, equals } => {
            let label = format!("resource {name}{pointer}");
            let whole = ctx
                .world
                .resource_json(name)
                .map_err(|e| failure(&label, equals.clone(), Value::Null, e.to_string()))?;
            let Some(actual) = whole.pointer(pointer) else {
                return Err(failure(
                    &label,
                    equals.clone(),
                    Value::Null,
                    format!("resource `{name}` has nothing at `{pointer}`"),
                ));
            };
            if json_eq(actual, equals) {
                return Ok(());
            }
            Err(failure(
                &label,
                equals.clone(),
                actual.clone(),
                format!("{label}: expected {equals}, saw {actual}"),
            ))
        }
        ScenarioCheck::Count { component, equals } => {
            let label = format!("count {component}");
            if !ctx.world.reflected_components().contains(&component.as_str()) {
                return Err(failure(
                    &label,
                    json!(equals),
                    Value::Null,
                    format!("`{component}` is not a reflected component"),
                ));
            }
            let world = &ctx.world;
            let actual: usize = world
                .raw_ref()
                .archetypes()
                .iter()
                .filter(|a| {
                    a.component_ids()
                        .iter()
                        .any(|&id| crate::reflect::name_of(world, id) == *component)
                })
                .map(|a| a.entities().len())
                .sum();
            if actual == *equals {
                return Ok(());
            }
            Err(failure(
                &label,
                json!(equals),
                json!(actual),
                format!("expected {equals} entities with `{component}`, found {actual}"),
            ))
        }
        ScenarioCheck::Ui {
            node,
            exists,
            shown,
            focused,
            text,
        } => evaluate_ui(&ctx.ui, node, *exists, *shown, *focused, text.as_deref()),
        other => Err(failure(
            format!("{other:?}"),
            Value::Null,
            Value::Null,
            "this check is not one the engine makes".into(),
        )),
    }
}

/// A [`ScenarioCheck::Ui`] against `ui`.
fn evaluate_ui(
    ui: &crate::ui::Ui,
    node: &str,
    exists: Option<bool>,
    shown: Option<bool>,
    focused: Option<bool>,
    text: Option<&str>,
) -> Result<(), Box<ScenarioFailure>> {
    let label = format!("ui {node}");
    let id = ui.find(node);
    let mut expected = serde_json::Map::new();
    let mut seen = serde_json::Map::new();
    let mut wrong = Vec::new();
    let mut compare = |key: &str, want: Value, have: Value| {
        if want != have {
            wrong.push(format!("{key}: expected {want}, saw {have}"));
        }
        expected.insert(key.into(), want);
        seen.insert(key.into(), have);
    };
    if let Some(want) = exists {
        compare("exists", json!(want), json!(id.is_some()));
    }
    let others = shown.is_some() || focused.is_some() || text.is_some();
    match id {
        None if others => {
            return Err(failure(
                &label,
                Value::Null,
                Value::Null,
                format!("no UI node is named `{node}`"),
            ));
        }
        None => {}
        Some(id) => {
            if let Some(want) = shown {
                compare("shown", json!(want), json!(ui.is_shown(id)));
            }
            if let Some(want) = focused {
                compare("focused", json!(want), json!(ui.focus() == Some(id)));
            }
            if let Some(want) = text {
                compare("text", json!(want), json!(ui.text(id).unwrap_or_default()));
            }
        }
    }
    if wrong.is_empty() {
        return Ok(());
    }
    Err(failure(
        &label,
        Value::Object(expected),
        Value::Object(seen),
        format!("UI node `{node}` {}", wrong.join("; ")),
    ))
}
