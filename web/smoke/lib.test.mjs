// Tests for the browser-free parts of the runner: `node --test web/smoke`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import {
  BrowserHang,
  SimulationProgress,
  UsageError,
  canvasBackendOf,
  checkEngineGpu,
  checkMinimums,
  checkReadback,
  checkMusicBeforeClick,
  launchConfig,
  launchFailureKind,
  logTail,
  musicAfterClick,
  parseArgs,
  parseFixtures,
  readbackFields,
  parseExpect,
  reloadStepsOf,
  checkAfterReload,
  checkExpects,
  checkUntil,
  UNTIL_SECONDS,
  parseClick,
  parseRetryPlace,
  parseMin,
  parsePress,
  softwareGpuReason,
  startWatchdog,
  unsupportedReason,
  withDeadline,
} from "./lib.mjs";

const fixtures = parseFixtures(readFileSync(new URL("./fixtures.json", import.meta.url), "utf8"));
const parse = (...argv) => parseArgs(argv, fixtures);

test("simulation progress keeps the 60-tick target on a slow browser", () => {
  const progress = new SimulationProgress({ ticks: 10, frames: 4 }, 0, false);
  assert.equal(progress.sample({ ticks: 25, frames: 5 }, 1500), "waiting");
  assert.equal(progress.sample({ ticks: 40, frames: 6 }, 3000), "waiting");
  assert.equal(progress.sample({ ticks: 69, frames: 7 }, 5900), "waiting");
  assert.equal(progress.sample({ ticks: 70, frames: 8 }, 6000), "ready");
});

test("drawing does not hide a stalled simulation", () => {
  const progress = new SimulationProgress({ ticks: 1, frames: 1 }, 0, false);
  assert.equal(progress.sample({ ticks: 20, frames: 2 }, 1000), "waiting");
  assert.equal(progress.sample({ ticks: 20, frames: 3 }, 3999), "waiting");
  assert.equal(progress.sample({ ticks: 20, frames: 4 }, 4000), "ticks-stopped");
});

test("the editor needs a rendered frame while a game needs both a frame and ticks", () => {
  const before = { ticks: 1, frames: 1 };
  const editor = new SimulationProgress(before, 0, true);
  assert.equal(editor.sample(before, 2999), "waiting");
  assert.equal(editor.sample({ ticks: 1, frames: 2 }, 3000), "ready");
  const game = new SimulationProgress(before, 0, false);
  assert.equal(game.sample({ ticks: 61, frames: 1 }, 3000), "frames-stopped");
});

test("a fixture supplies its example, features, asset and expectations", () => {
  const args = parse("--fixture", "web_smoke_3d");
  assert.equal(args.example, "web_smoke_3d");
  assert.deepEqual(args.features, ["3d"]);
  assert.equal(args.asset, "models/house.glb");
  assert.equal(args.assetSize, "none", "a model has no decoded size to compare");
  assert.equal(args.assetSource, "none", "only the 2D fixture loads from an in-memory asset source");
  assert.deepEqual(args.mins, [
    { field: "models_drawn", min: 1 },
    { field: "triangles", min: 100 },
  ]);
  assert.equal(args.engineGpu, "required");
  assert.match(args.dir, /target.web.web_smoke_3d$/);
});

test("flags on the command line win over the fixture", () => {
  const args = parse("--fixture", "coin_dash", "--asset", "other.png", "--asset-size", "8x8", "--press", "Space=screen:Playing", "--min", "x=2", "--dir", "site");
  assert.equal(args.asset, "other.png");
  assert.equal(args.assetSize, "8x8");
  assert.deepEqual(args.presses, [{ key: "Space", field: "screen", value: "Playing" }]);
  assert.deepEqual(args.mins, [{ field: "x", min: 2 }]);
  assert.equal(args.dir, "site");
});

test("coin_dash keeps its screens walk-through in the fixture", () => {
  const args = parse("--fixture", "coin_dash");
  assert.deepEqual(args.presses.map((p) => `${p.key}=${p.field}:${p.value}`), [
    "Enter=screen:Playing",
    "Escape=screen:Paused",
    "Q=screen:Title",
    "O=screen:Settings",
    "Escape=screen:Title",
  ]);
  assert.deepEqual(args.features, []);
});

test("without a fixture the defaults are the 2D fixture's", () => {
  const args = parse("--dir", "site");
  assert.equal(args.browser, "chromium");
  assert.equal(args.backend, "auto");
  assert.equal(args.asset, "crab.png");
  assert.equal(args.assetSize, "32x32");
  assert.equal(args.assetSource, "4x2");
  assert.equal(args.engineGpu, "optional");
  assert.equal(args.trace, true);
});

test("the 2D fixture expects its in-memory asset source; a flag can change or drop it", () => {
  assert.equal(parse("--fixture", "web_smoke").assetSource, "4x2");
  assert.equal(parse("--fixture", "coin_dash").assetSource, "none");
  assert.equal(parse("--fixture", "web_smoke", "--asset-source", "none").assetSource, "none");
  assert.throws(() => parse("--fixture", "web_smoke", "--asset-source", "big"), /--asset-source must look like/);
});

test("artifacts go to a folder named by fixture, browser, backend and case", () => {
  const args = parse("--fixture", "web_smoke", "--browser", "firefox", "--backend", "webgl2", "--case", "stall");
  assert.match(args.out, /web_smoke-firefox-webgl2-stall$/);
  const full = parse("--fixture", "web_smoke", "--chromium-mode", "new", "--backend", "webgpu");
  assert.match(full.out, /web_smoke-chromium-new-webgpu-ok$/, "the two Chromium modes don't overwrite each other");
});

test("audio regressions require a fixture with music and get distinct output folders", () => {
  assert.equal(parse("--fixture", "web_smoke").audioOutput, "normal");
  const zero = parse("--fixture", "web_smoke", "--audio-output", "zero-channels");
  assert.match(zero.out, /ok-zero-channels$/);
  assert.equal(zero.audioOutput, "zero-channels");
  const rejected = parse("--fixture", "web_smoke", "--audio-output", "resume-rejected");
  assert.match(rejected.out, /ok-resume-rejected$/);
  assert.throws(() => parse("--fixture", "web_smoke", "--music", "none", "--audio-output", "zero-channels"), /needs .*--music required/);
  assert.throws(() => parse("--fixture", "web_smoke", "--audio-output", "other"), /--audio-output must be/);
});

test("bad arguments are usage errors that name the problem", () => {
  const bad = (message, ...argv) => assert.throws(() => parse(...argv), (e) => e instanceof UsageError && message.test(e.message));
  bad(/--dir or --fixture/);
  bad(/--fixture must be one of/, "--fixture", "nope");
  bad(/--browser must be/, "--dir", "d", "--browser", "ie");
  bad(/--backend must be/, "--dir", "d", "--backend", "vulkan");
  bad(/--case must be/, "--dir", "d", "--case", "boom");
  bad(/--build needs --fixture/, "--dir", "d", "--build");
  bad(/--asset-size/, "--dir", "d", "--asset-size", "big");
  bad(/--press wants/, "--dir", "d", "--press", "Enter");
  bad(/--min wants/, "--dir", "d", "--min", "x");
  bad(/unknown argument/, "--dir", "d", "--frobnicate");
  bad(/needs a value/, "--dir");
});

test("fixtures.json rejects unknown fields and bad presses", () => {
  assert.throws(() => parseFixtures('{"a":{"example":"a","typo":1}}'), /unknown field "typo"/);
  assert.throws(() => parseFixtures('{"a":{}}'), /needs an "example"/);
  assert.throws(() => parseFixtures('{"a":{"example":"a","presses":["Enter"]}}'), /--press wants/);
});

test("presses and minimums parse", () => {
  assert.deepEqual(parsePress("Enter=screen:Playing"), { key: "Enter", field: "screen", value: "Playing" });
  assert.deepEqual(parseMin("triangles=100"), { field: "triangles", min: 100 });
  assert.deepEqual(parseExpect("settings_at_start:Loaded"), { field: "settings_at_start", value: "Loaded" });
  assert.throws(() => parseExpect("Loaded"), /--after-reload wants/);
  assert.throws(() => parseFixtures('{"a":{"example":"a","afterReload":["x"]}}'), /--after-reload wants/);
});

test("reload steps: one from afterReload, several from reloads or --reload, each checked on its own page load", () => {
  const fixtures = parseFixtures(JSON.stringify({
    once: { example: "once", afterReload: ["kept:Loaded", "storage:persistent"] },
    steps: { example: "steps", reloads: [["found:Saved", "reverted:1"], [], ["found:Build"]] },
    none: { example: "none" },
  }));
  const kept = { field: "kept", value: "Loaded" };
  assert.deepEqual(parseArgs(["--fixture", "once"], fixtures).reloads, [[kept, { field: "storage", value: "persistent" }]]);
  assert.deepEqual(parseArgs(["--fixture", "steps"], fixtures).reloads, [
    [{ field: "found", value: "Saved" }, { field: "reverted", value: "1" }],
    [],
    [{ field: "found", value: "Build" }],
  ]);
  assert.deepEqual(parseArgs(["--fixture", "none"], fixtures).reloads, []);
  // On the command line --reload adds a step and --after-reload a field to
  // the last one; flags replace the fixture's steps.
  assert.deepEqual(parseArgs(["--fixture", "steps", "--after-reload", "kept:Loaded", "--reload", "--after-reload", "found:Build"], fixtures).reloads, [
    [kept],
    [{ field: "found", value: "Build" }],
  ]);
  assert.deepEqual(parseArgs(["--dir", "d", "--reload", "--reload"]).reloads, [[], []]);
  assert.deepEqual(parseArgs(["--dir", "d", "--reload", "--after-reload", "kept:Loaded", "--reload"]).reloads, [[kept], []]);
  assert.deepEqual(parseArgs(["--dir", "d", "--after-reload", "kept:Loaded"]).reloads, [[kept]]);

  assert.throws(() => reloadStepsOf({ afterReload: ["a:b"], reloads: [["a:b"]] }), /not both/);
  assert.throws(() => reloadStepsOf({ reloads: ["a:b"] }), /list of steps/);
  assert.throws(() => parseFixtures('{"a":{"example":"a","reloads":[["x"]]}}'), /--after-reload wants/);

  assert.equal(checkAfterReload({ kept: "Loaded", reverted: 1 }, [kept, { field: "reverted", value: "1" }], 1), null);
  assert.equal(checkAfterReload({ kept: "Saved" }, [kept], 2), 'after reload 2, kept is "Saved", not Loaded');
  assert.equal(checkAfterReload(undefined, [kept], 1), "after reload 1, kept is undefined, not Loaded");
  assert.equal(checkAfterReload({}, [], 3), null, "a step without fields only has to run");
});

test("a play-through: --until fields and their time come from the fixture or the command line", () => {
  const walk = parse("--fixture", "shard_grove_walkthrough");
  assert.equal(walk.example, "shard_grove", "two fixtures share the game's one build");
  assert.equal(walk.dir, join("target", "web", "shard_grove"));
  assert.equal(walk.query, "?smoke=walkthrough");
  assert.deepEqual(walk.until.map(({ field }) => field), ["walkthrough_over", "finished", "screen"]);
  assert.equal(walk.untilSeconds, 200);
  assert.deepEqual(parse("--fixture", "shard_grove").until, [], "the keys fixture waits for nothing");
  assert.equal(parse("--fixture", "shard_grove").untilSeconds, UNTIL_SECONDS);
  const given = parse("--dir", "d", "--until", "won:1", "--until-timeout", "30");
  assert.deepEqual(given.until, [{ field: "won", value: "1" }]);
  assert.equal(given.untilSeconds, 30);
  assert.throws(() => parse("--dir", "d", "--until", "won"), /--until wants/);
  assert.throws(() => parse("--dir", "d", "--until", "won:1", "--until-timeout", "0"), /--until-timeout must be a positive/);
  assert.throws(() => parse("--dir", "d", "--until", "won:1", "--until-timeout", "400"), /shorter than --run-timeout/);
  assert.throws(() => parseFixtures('{"a":{"example":"a","until":["x"]}}'), /--until wants/);
  assert.throws(() => parseFixtures('{"a":{"example":"a","untilSeconds":-1}}'), /"untilSeconds" is a positive/);

  const until = [{ field: "finished", value: "true" }, { field: "screen", value: "Title" }];
  assert.equal(checkUntil({ finished: true, screen: "Title" }, until), null);
  assert.equal(checkUntil({ finished: false, screen: "Title" }, until), "finished is false, not true");
  assert.equal(checkUntil({ finished: true, screen: "Won" }, until), 'screen is "Won", not Title');
  assert.equal(checkUntil(undefined, until), "finished is undefined, not true");
});

test("clicks and the page's query come from the fixture or the command line", () => {
  assert.deepEqual(parseClick("22,540=linked:1"), { x: 22, y: 540, field: "linked", value: "1" });
  assert.throws(() => parseClick("22=linked:1"), /--click wants/);
  assert.deepEqual(parseClick("@retry=linked:1"), { retry: true, field: "linked", value: "1" });
  assert.throws(() => parseClick("@retry=linked"), /--click wants/);
  const fixtures = parseFixtures(JSON.stringify({
    editor: { example: "editor", query: "?editor=levels/a.json", clicks: ["10,20=retried:1"] },
  }));
  const args = parseArgs(["--fixture", "editor"], fixtures);
  assert.equal(args.editMode, false, "only a fixture that says so");
  assert.equal(parse("--fixture", "web_editor_unloaded").editMode, true, "edit mode pauses time: frames, not ticks, must advance");
  assert.equal(args.query, "?editor=levels/a.json");
  assert.deepEqual(args.clicks, [{ x: 10, y: 20, field: "retried", value: "1" }]);
  assert.deepEqual(parseArgs(["--fixture", "editor", "--click", "1,2=a:b"], fixtures).clicks, [{ x: 1, y: 2, field: "a", value: "b" }]);
  assert.equal(parseArgs(["--dir", "d"]).query, "");
  assert.throws(() => parseArgs(["--dir", "d", "--query", "editor"]), /--query must start with \?/);
  assert.throws(() => parseArgs(["--fixture", "editor", "--case", "panic"], fixtures), /--query and --case/);
  assert.throws(() => parseFixtures('{"a":{"example":"a","clicks":["x"]}}'), /--click wants/);
});

test("a --persist run adds the fields of its answer to each page load", () => {
  const fixtures = parseFixtures(JSON.stringify({
    saves: {
      example: "saves",
      reloads: [["kept:Loaded"]],
      persist: {
        granted: [["persistent:Granted", "persist_asks:1"], ["persist_asks:0"]],
        refused: [["persistent:Refused"], ["persistent:Refused", "persist_asks:0"]],
      },
    },
  }));
  const granted = parseArgs(["--fixture", "saves", "--persist", "granted"], fixtures);
  assert.deepEqual(granted.firstLoad, [{ field: "persistent", value: "Granted" }, { field: "persist_asks", value: "1" }]);
  assert.deepEqual(granted.reloads, [[{ field: "kept", value: "Loaded" }, { field: "persist_asks", value: "0" }]]);
  assert.match(granted.out, /persist-granted$/);
  const plain = parseArgs(["--fixture", "saves"], fixtures);
  assert.equal(plain.persist, null);
  assert.deepEqual(plain.firstLoad, [], "without --persist the page answers by itself: nothing checked");
  assert.throws(() => parseArgs(["--fixture", "saves", "--persist", "maybe"], fixtures), /--persist must be one of/);
  assert.throws(() => parseArgs(["--dir", "d", "--persist", "granted"]), /no "persist" fields/);
  assert.throws(() => parseFixtures('{"a":{"example":"a","persist":{"granted":[["x:1"],["x:1"]]}}}'), /each of the 0 reloads/);
  assert.throws(() => parseFixtures('{"a":{"example":"a","persist":{"maybe":[[]]}}}'), /modes are/);

  assert.equal(checkExpects({ persist_asks: 1 }, [{ field: "persist_asks", value: "1" }], 0), null);
  assert.equal(
    checkExpects({ persist_asks: 2 }, [{ field: "persist_asks", value: "1" }], 0),
    "on the first page load, persist_asks is 2, not 1",
  );
  assert.equal(checkExpects({}, [{ field: "a", value: "b" }], 2), "after reload 2, a is undefined, not b");
});

test("the engine's backend names map to the canvas's context", () => {
  assert.equal(canvasBackendOf("gl"), "webgl2");
  assert.equal(canvasBackendOf("webgpu"), "webgpu");
  assert.equal(canvasBackendOf("vulkan"), null);
});

const gpu = (backend) => ({ adapter: { backend } });

test("the engine's adapter must agree with the canvas", () => {
  assert.equal(checkEngineGpu(gpu("gl"), "webgl2", true), null);
  assert.equal(checkEngineGpu(gpu("webgpu"), "webgpu", true), null);
  assert.match(checkEngineGpu(gpu("gl"), "webgpu", true), /engine says gl .*webgpu context/);
  assert.match(checkEngineGpu(gpu("metal"), "webgl2", true), /not a browser backend/);
  assert.equal(checkEngineGpu(gpu("gl"), "unknown", true), null, "an unknown canvas can't contradict it");
});

test("a missing engine report fails only where the fixture promised one", () => {
  assert.match(checkEngineGpu(null, "webgl2", true), /published no GPU report/);
  assert.equal(checkEngineGpu(null, "webgl2", false), null);
});

test("minimum fields must be numbers at or above the bound", () => {
  const mins = [{ field: "models_drawn", min: 1 }];
  assert.equal(checkMinimums({ models_drawn: 8 }, mins), null);
  assert.match(checkMinimums({ models_drawn: 0 }, mins), /models_drawn is 0, below the required 1/);
  assert.match(checkMinimums({}, mins), /models_drawn is undefined/);
  assert.match(checkMinimums({ models_drawn: "8" }, mins), /below the required/);
});

test("a read-back outcome is ok, pending, a logged skip when unsupported, or wrong", () => {
  const field = "half_float_readback";
  assert.deepEqual(checkReadback({ [field]: "ok" }, field), { status: "ok", detail: "" });
  assert.equal(checkReadback({}, field).status, "pending");
  assert.equal(checkReadback({ [field]: "pending" }, field).status, "pending");
  assert.deepEqual(checkReadback({ [field]: "unsupported: no half floats here" }, field), {
    status: "skipped",
    detail: "no half floats here",
  });
  // Values that differ from the ones written are a failure, never a skip.
  const wrong = checkReadback({ [field]: "wrong: texel 3 is [0,0,0,0]" }, field);
  assert.equal(wrong.status, "wrong");
  assert.match(wrong.detail, /wrong: texel 3/);
  assert.equal(checkReadback({ [field]: "okay-ish" }, field).status, "wrong");
});

test("the 3D fixture asks for the half-float and terrain height read-back checks", () => {
  assert.deepEqual(parse("--fixture", "web_smoke_3d").readback, ["half_float_readback", "terrain_height_readback"]);
  assert.deepEqual(parse("--fixture", "web_smoke").readback, []);
});

test("a fixture's read-back is one state field or a list of them", () => {
  assert.deepEqual(readbackFields(undefined), []);
  assert.deepEqual(readbackFields("half_float_readback"), ["half_float_readback"]);
  assert.deepEqual(readbackFields(["a", "b"]), ["a", "b"]);
  const fixture = (readback) => JSON.stringify({ f: { example: "f", readback } });
  assert.deepEqual(parseFixtures(fixture(["a_b", "c"])).f.readback, ["a_b", "c"]);
  assert.throws(() => parseFixtures(fixture(["a", "not a field"])), /a list of them/);
  assert.throws(() => parseFixtures(fixture("a-b")), /state field/);
});

test("a browser without WebGPU is unsupported, with the reason, never a pass", () => {
  const noGpu = { webgpu: null, webgl2: { vendor: "v", renderer: "r" }, hasNavigatorGpu: false };
  assert.match(unsupportedReason(noGpu, "webgpu", "webkit"), /headless webkit has no WebGPU \(navigator\.gpu is missing\)/);
  const noAdapter = { webgpu: null, webgl2: {}, hasNavigatorGpu: true };
  assert.match(unsupportedReason(noAdapter, "webgpu"), /no WebGPU adapter/);
  const threw = { webgpu: null, webgpuError: "TypeError: boom", webgl2: {}, hasNavigatorGpu: true };
  assert.match(unsupportedReason(threw, "webgpu"), /threw while asking for a WebGPU adapter: TypeError: boom/);
  const noCanvas = { webgpu: { canvas: false, canvasProblem: "read back rgb(0, 0, 0)" }, webgl2: {}, hasNavigatorGpu: true };
  assert.match(unsupportedReason(noCanvas, "webgpu"), /can't show a WebGPU canvas here: read back rgb\(0, 0, 0\)/);
  const works = { webgpu: { canvas: true }, webgl2: {}, hasNavigatorGpu: true };
  assert.equal(unsupportedReason(works, "webgpu"), null);
});

test("WebGL2 and auto need what they need", () => {
  const none = { webgpu: null, webgl2: null, hasNavigatorGpu: false };
  assert.match(unsupportedReason(none, "webgl2"), /no WebGL2/);
  assert.match(unsupportedReason(none, "auto"), /neither WebGPU nor WebGL2/);
  assert.equal(unsupportedReason({ ...none, webgl2: {} }, "auto"), null);
});

test("launch options per browser", () => {
  const chromium = launchConfig("chromium", "linux", { browserArgs: ["--x"], chromiumMode: "shell" }).options;
  assert.deepEqual(chromium.args, ["--enable-unsafe-swiftshader", "--enable-unsafe-webgpu", "--enable-features=Vulkan", "--x"]);
  assert.equal(chromium.channel, undefined);
  const mac = launchConfig("chromium", "darwin", { chromiumMode: "new" }).options;
  assert.equal(mac.channel, "chromium", "the new headless mode is the full browser");
  assert.ok(!mac.args.includes("--enable-features=Vulkan"));
  assert.equal(launchConfig("firefox", "linux").options.firefoxUserPrefs["dom.webgpu.enabled"], true);
  assert.equal(launchConfig("webkit", "linux").options.headless, true);
});

test("a real GPU leaves out the software fallbacks", () => {
  const real = launchConfig("chromium", "darwin", { chromiumMode: "new", requireGpu: true }).options;
  assert.ok(!real.args.includes("--enable-unsafe-swiftshader"));
  assert.ok(real.args.includes("--enable-unsafe-webgpu"));
});

test("--require-gpu goes with a Chromium run that may not be unsupported", () => {
  assert.equal(parse("--fixture", "web_smoke_3d", "--backend", "webgpu", "--require-gpu").requireGpu, true);
  assert.equal(parse("--fixture", "web_smoke_3d").requireGpu, false);
  assert.throws(() => parse("--fixture", "web_smoke", "--require-gpu", "--allow-unsupported"), UsageError);
  assert.throws(() => parse("--fixture", "web_smoke", "--require-gpu", "--browser", "webkit"), UsageError);
  assert.throws(() => parse("--fixture", "web_smoke", "--require-gpu", "--case", "panic"), UsageError);
});

test("a real GPU: hardware adapters pass, software renderers and fallback adapters don't", () => {
  // As probed in headless Chromium on an Apple GPU, and with SwiftShader.
  const metal = {
    webgpu: { vendor: "apple", architecture: "metal-3", description: "", fallback: false, canvas: true },
    webgl2: { vendor: "Google Inc. (Apple)", renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4 Max, Unspecified Version)" },
  };
  const swiftshader = {
    webgpu: { vendor: "google", architecture: "swiftshader", description: "", fallback: true, canvas: false },
    webgl2: { vendor: "Google Inc. (Google)", renderer: "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (LLVM 10.0.0) (0x0000C0DE)), SwiftShader driver)" },
  };
  const engine = (backend, deviceType = "other", name = "") => ({ adapter: { backend, device_type: deviceType, name, driver: "", driver_info: "" } });
  assert.equal(softwareGpuReason(metal, "webgpu", engine("webgpu")), null);
  assert.equal(softwareGpuReason(metal, "webgl2", engine("gl", "other", "Apple M4 Max")), null);
  assert.match(softwareGpuReason(swiftshader, "webgpu", engine("webgpu")), /fallback/);
  assert.match(softwareGpuReason({ webgpu: { ...swiftshader.webgpu, fallback: false } }, "webgpu", engine("webgpu")), /software renderer \(google swiftshader\)/);
  assert.match(softwareGpuReason(swiftshader, "webgl2", engine("gl")), /WebGL2 renderer is a software renderer/);
  assert.match(softwareGpuReason(metal, "webgpu", engine("webgpu", "cpu")), /CPU one/);
  assert.match(softwareGpuReason(metal, "webgl2", engine("gl", "other", "llvmpipe (LLVM 17)")), /engine's adapter is a software renderer/);
  assert.match(softwareGpuReason(metal, "webgpu", null), /no GPU report/);
  assert.match(softwareGpuReason({ webgpu: null }, "webgpu", engine("webgpu")), /no WebGPU adapter/);
  assert.match(softwareGpuReason(metal, "unknown", engine("webgpu")), /no GPU backend/);
});

test("a browser that isn't installed is unsupported on a laptop and a failure in CI", () => {
  const missing = "browserType.launch: Executable doesn't exist at /x/webkit-1/pw_run.sh";
  assert.equal(launchFailureKind(missing, {}), "unsupported");
  assert.equal(launchFailureKind(missing, { CI: "" }), "unsupported");
  assert.equal(launchFailureKind(missing, { CI: "false" }), "unsupported");
  assert.equal(launchFailureKind(missing, { CI: "true" }), "launch", "the CI job installs its browsers: missing is broken");
  assert.equal(launchFailureKind("Failed to launch the browser process", {}), "launch");
  assert.equal(launchFailureKind("Failed to launch the browser process", { CI: "true" }), "launch");
});

test("the 2D fixture checks its music; others and a flag can leave it out", () => {
  assert.equal(parse("--fixture", "web_smoke").music, "required");
  assert.equal(parse("--fixture", "web_smoke_3d").music, "none");
  assert.equal(parse("--fixture", "web_smoke", "--music", "none").music, "none");
  assert.equal(parse("--dir", "site").music, "none");
  assert.throws(() => parse("--fixture", "web_smoke", "--music", "loud"), /--music must be required or none/);
});

test("music must wait for the first click without opening an AudioContext", () => {
  const quiet = { contexts: [], audible: 0 };
  assert.equal(checkMusicBeforeClick({ audio_unlocked: false }, quiet), null);
  assert.match(checkMusicBeforeClick({ audio_unlocked: true }, quiet), /audio_unlocked true/);
  assert.match(checkMusicBeforeClick({}, quiet), /audio_unlocked undefined/);
  assert.match(checkMusicBeforeClick({ audio_unlocked: false }, { contexts: ["suspended"], audible: 0 }), /before the first click/);
});

test("after the click the music is heard in a running AudioContext", () => {
  const unlocked = { audio_unlocked: true };
  assert.equal(musicAfterClick(unlocked, { contexts: ["running"], audible: 3 }), null);
  assert.match(musicAfterClick({ audio_unlocked: false }, { contexts: ["running"], audible: 3 }), /audio_unlocked false/);
  assert.match(musicAfterClick(unlocked, { contexts: ["suspended"], audible: 3 }), /no running AudioContext/);
  assert.match(musicAfterClick(unlocked, { contexts: ["running"], audible: 0 }), /no buffer with sound/);
  assert.match(
    musicAfterClick(unlocked, { contexts: ["running"], clocks: [0], sampleRates: [48000], maxChannels: [2], audible: 0, started: 2, ended: 0 }),
    /no buffer with sound in it was played \(2 buffers started, 0 ended; context clock \[0\] s at \[48000\] Hz, \[2\] output channels\)/,
  );
});

test("a browser call that never returns fails as browser-hang within its deadline", async () => {
  const never = new Promise(() => {});
  const started = Date.now();
  await assert.rejects(withDeadline(never, 200, "clicking the canvas"), (e) => {
    assert.ok(e instanceof BrowserHang);
    assert.equal(e.kind, "browser-hang");
    assert.match(e.message, /clicking the canvas did not return within 0.2s/);
    return true;
  });
  const waited = Date.now() - started;
  assert.ok(waited >= 150 && waited < 2000, `failed after ${waited} ms, not at the 200 ms deadline`);
});

test("a browser call within its deadline keeps its value and its own error", async () => {
  assert.equal(await withDeadline(Promise.resolve(7), 1000, "x"), 7);
  await assert.rejects(withDeadline(Promise.reject(new Error("page closed")), 1000, "x"), /page closed/);
});

test("the run's watchdog fires once at its deadline, and not after it is stopped", async () => {
  let fired = 0;
  startWatchdog(100, () => fired++);
  const stop = startWatchdog(100, () => fired++);
  stop();
  await new Promise((ok) => setTimeout(ok, 300));
  assert.equal(fired, 1);
});

test("a run's deadline is an argument, positive, and covers more than startup", () => {
  assert.equal(parse("--fixture", "web_smoke").runTimeout, 300);
  assert.ok(parse("--fixture", "web_smoke").runTimeout > parse("--fixture", "web_smoke").timeout * 2);
  assert.equal(parse("--fixture", "web_smoke", "--run-timeout", "120").runTimeout, 120);
  assert.throws(() => parse("--fixture", "web_smoke", "--run-timeout", "0"), UsageError);
});

test("a hang's message ends with the browser's last lines", () => {
  const lines = Array.from({ length: 50 }, (_, i) => `line ${i}`);
  const tail = logTail(lines, 3).split("\n");
  assert.deepEqual(tail, ["  | line 47", "  | line 48", "  | line 49"]);
});

test("the editor's Retry button is found by the place the page reports, not a fixed point", () => {
  assert.deepEqual(parseRetryPlace("[[0.25,0.5],[0.25,0.6]]"), [0.25, 0.5]);
  assert.deepEqual(parseRetryPlace('[[2,0.5],[0.1,0.9]]'), [0.1, 0.9], "a pair outside the window is skipped");
  for (const bad of [null, undefined, "", "[]", "not json", '{"x":1}', "[[0.1]]", '[["a","b"]]']) {
    assert.equal(parseRetryPlace(bad), null, String(bad));
  }
});
