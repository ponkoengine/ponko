// The WebGPU-first runner's checks (webgpu-fallback.mjs), without a browser.
import assert from "node:assert/strict";
import { test } from "node:test";
import { EXIT, UsageError } from "./lib.mjs";
import { FALLBACK_CASES, FALLBACK_LINE, HIDDEN_CHOICE_MS, REFUSAL, TAKEN_ERROR, WEBGPU_LINE, checkCase, checkHidden, expectedReason, median, needsAdapter, parseArgs, runOutcome } from "./webgpu-fallback.mjs";

/** A page that fell back to WebGL2 the way `fallbackCase` should. */
function fellBack(fallbackCase, change = {}) {
  return {
    ticks: 30,
    status: null,
    canvas: "webgl2",
    engineBackend: "gl",
    console: [`warning: ${FALLBACK_LINE}${expectedReason(fallbackCase)}`],
    pageErrors: [],
    pixels: { colors: 40, foreground: 0.3 },
    ...change,
  };
}

const onWebgpu = { ticks: 30, status: null, canvas: "webgpu", engineBackend: "webgpu", console: [`info: ${WEBGPU_LINE}`], pageErrors: [], pixels: { colors: 40, foreground: 0.3 } };

test("every failure case passes when it ends on WebGL2 with its one line", () => {
  for (const fallbackCase of FALLBACK_CASES.filter((c) => !["webgpu", "canvas-taken", "hidden-start"].includes(c))) {
    assert.deepEqual(checkCase(fallbackCase, fellBack(fallbackCase)), [], fallbackCase);
  }
  assert.deepEqual(checkCase("webgpu", onWebgpu), []);
});

test("a blank page, a startup error or no ticks fail a fallback", () => {
  assert.match(checkCase("no-webgpu", fellBack("no-webgpu", { pixels: { colors: 1, foreground: 0 } })).join(), /blank/);
  assert.match(checkCase("no-webgpu", fellBack("no-webgpu", { pixels: null })).join(), /blank/);
  const stopped = checkCase("device-lost", fellBack("device-lost", { ticks: 0, status: "Could not start the game: ..." })).join();
  assert.match(stopped, /never ticked/);
  assert.match(stopped, /the page shows/);
});

test("a fallback must say why, once", () => {
  assert.match(checkCase("device-fails", fellBack("device-fails", { console: [] })).join(), /wanted one/);
  const twice = fellBack("no-adapter");
  twice.console = [...twice.console, ...twice.console];
  assert.match(checkCase("no-adapter", twice).join(), /got 2/);
  // The line for another failure doesn't count.
  assert.match(checkCase("device-lost", fellBack("no-adapter")).join(), /should say/);
  assert.ok(expectedReason("device-fails").includes(REFUSAL));
  // A canvas that never presents names the engine's test frame.
  assert.match(expectedReason("no-present"), /test frame failed/);
  assert.match(checkCase("no-present", fellBack("device-lost")).join(), /should say/);
});

test("WebGPU failing silently or the engine disagreeing with the canvas fails", () => {
  assert.match(checkCase("no-webgpu", fellBack("no-webgpu", { canvas: "webgpu" })).join(), /wanted webgl2/);
  assert.match(checkCase("no-webgpu", fellBack("no-webgpu", { engineBackend: "webgpu" })).join(), /wanted gl/);
  assert.match(checkCase("webgpu", { ...onWebgpu, console: [`warning: ${FALLBACK_LINE}x`] }).join(), /yet the console says/);
  assert.match(checkCase("webgpu", { ...onWebgpu, canvas: "webgl2", engineBackend: "gl" }).join(), /wanted webgpu/);
  assert.match(checkCase("no-webgpu", fellBack("no-webgpu", { console: ["error: panicked at src/x.rs:1:1", `warning: ${FALLBACK_LINE}navigator.gpu is missing`] })).join(), /panic/);
});

test("only the cases that fake on a real adapter need one", () => {
  assert.deepEqual(FALLBACK_CASES.filter(needsAdapter), ["webgpu", "device-fails", "device-lost", "no-present", "device-destroyed", "hidden-start"]);
});

test("arguments and outcomes", () => {
  assert.deepEqual(parseArgs(["--case", "no-adapter", "--repeat", "5"]).cases, ["no-adapter"]);
  assert.equal(parseArgs(["--repeat", "5"]).repeat, 5);
  assert.throws(() => parseArgs(["--case", "nope"]), UsageError);
  assert.throws(() => parseArgs(["--repeat", "0"]), UsageError);
  assert.equal(median([300, null, 100, 200]), 200);
  assert.equal(median([4, 1, 3, 2]), 2);
  assert.equal(median([]), null);
  const runs = { a: {}, b: {} };
  assert.deepEqual(runOutcome({ problems: ["x"], runs, unsupported: [] }, {}), [EXIT.app, "failed"]);
  assert.deepEqual(runOutcome({ problems: [], runs, unsupported: ["a", "b"] }, {}), [EXIT.unsupported, "unsupported"]);
  assert.deepEqual(runOutcome({ problems: [], runs, unsupported: ["a", "b"] }, { allowUnsupported: true }), [EXIT.pass, "unsupported"]);
  assert.deepEqual(runOutcome({ problems: [], runs, unsupported: ["a"] }, {}), [EXIT.pass, "passed, some unsupported"]);
});

test("a real device destroyed at start, and a WebGL2 refused once, still end on WebGL2", () => {
  // Issue #907: the browser destroys the device the engine is checking.
  assert.equal(expectedReason("device-destroyed"), expectedReason("device-lost"));
  assert.deepEqual(checkCase("device-destroyed", fellBack("device-destroyed")), []);
  // The startup error the container saw fails the case.
  const stopped = fellBack("device-destroyed", {
    ticks: 0,
    canvas: "unknown",
    engineBackend: null,
    pixels: null,
    status: "Could not initialize WebGPU or WebGL2: could not create a GPU surface (...webgl2 not available or canvas already in use)",
  });
  assert.match(checkCase("device-destroyed", stopped).join(), /never ticked/);
  assert.deepEqual(checkCase("webgl2-late", fellBack("webgl2-late")), []);
  assert.match(checkCase("webgl2-late", fellBack("webgl2-late", { ticks: 0, status: "x" })).join(), /never ticked/);
});

test("a canvas the page took stops the game with an error that names it", () => {
  const taken = {
    ticks: 0,
    status:
      "Could not initialize WebGPU or WebGL2: could not create a GPU surface (the browser says: Canvas has an existing context of a different type): " +
      "the game's canvas (<canvas id=\"ponko\">) already has a context of another kind, so it can't draw with WebGL2: " +
      "something on the page called getContext() on it before the game started; leave that canvas to the game",
    canvas: "unknown",
    engineBackend: null,
    console: [`warning: ${FALLBACK_LINE}${expectedReason("canvas-taken")}`],
    pageErrors: [],
    pixels: null,
  };
  assert.deepEqual(checkCase("canvas-taken", taken), []);
  // WebKit gives no words: the error names both causes, and passes too.
  const silent =
    "Could not initialize WebGPU or WebGL2: could not create a GPU surface (the browser gave no WebGL2 context, and no reason): " +
    "WebGL2 is off or unavailable in this browser, or something on the page already called getContext() on the game's canvas " +
    "(<canvas id=\"ponko\">); use a current browser with hardware acceleration turned on, and leave that canvas to the game";
  assert.deepEqual(checkCase("canvas-taken", { ...taken, status: silent }), []);
  for (const words of TAKEN_ERROR) assert.ok(taken.status.includes(words), words);
  // wgpu's guess alone, no error, a tick or a panic fail it.
  const guess = { ...taken, status: "could not create a GPU surface (canvas.getContext() returned null; webgl2 not available or canvas already in use)" };
  assert.match(checkCase("canvas-taken", guess).join(), /should say/);
  assert.match(checkCase("canvas-taken", guess).join(), /wgpu's guess/);
  assert.match(checkCase("canvas-taken", { ...taken, status: null }).join(), /no startup error/);
  assert.match(checkCase("canvas-taken", { ...taken, ticks: 5 }).join(), /ticked/);
  assert.match(checkCase("canvas-taken", { ...taken, console: [...taken.console, "error: panicked at x"] }).join(), /panic/);
  assert.match(checkCase("canvas-taken", { ...taken, console: [] }).join(), /wanted one/);
});

test("a start in a hidden page settles on WebGPU while hidden, without waiting on its timers", () => {
  const hidden = { choseAt: 300, shownAt: 4000, framesWhileHidden: 0 };
  assert.deepEqual(checkCase("hidden-start", { ...onWebgpu, hidden }), []);
  // It must still end on WebGPU and draw, as the webgpu case.
  assert.match(checkCase("hidden-start", { ...onWebgpu, canvas: "webgl2", engineBackend: "gl", hidden }).join(), /wanted webgpu/);
  // A start whose checks polled timers held to one a second took 2.4 s.
  assert.match(checkHidden({ ...hidden, choseAt: 2385 }).join(), /over 1500 ms/);
  assert.ok(HIDDEN_CHOICE_MS < 2385);
  assert.match(checkHidden({ ...hidden, choseAt: 4100 }).join(), /only after the page was shown/);
  assert.match(checkHidden({ ...hidden, choseAt: null }).join(), /never said/);
  assert.match(checkHidden({ ...hidden, shownAt: null }).join(), /never shown/);
  assert.match(checkHidden({ ...hidden, framesWhileHidden: 3 }).join(), /3 frames/);
  assert.match(checkHidden(null).join(), /recorded nothing/);
});
