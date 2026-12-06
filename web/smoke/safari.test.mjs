import assert from "node:assert/strict";
import { test } from "node:test";
import { UsageError } from "./lib.mjs";
import { BLOCKED_SECONDS, nudgeShader, pageScript, pageVerdict, parseSafariArgs, runningSince, select3dExamples } from "./safari-lib.mjs";

const opts = { timeout: 150, settle: 5 };
// One report a second: `fps` frames and submissions a second from `from` (seconds) on.
function reports(seconds, { fps = 60, from = 0, gallery = "running", visible = true } = {}) {
  const out = [];
  for (let at = 1; at <= seconds; at++) {
    const n = Math.max(0, at - from) * fps;
    out.push({ at, counts: { frames: n + 2, submits: n + 1, pipelines: 48 }, gallery, visible });
  }
  return out;
}

test("the defaults check every 3D page cold", () => {
  const args = parseSafariArgs([]);
  assert.equal(args.cold, true);
  assert.equal(args.timeout, 150);
  assert.deepEqual(parseSafariArgs(["--warm", "--only", "3d,water", "--timeout", "60"]).only, ["3d", "water"]);
  assert.throws(() => parseSafariArgs(["--timeout", "0"]), UsageError);
  assert.throws(() => parseSafariArgs(["--browser", "webkit"]), UsageError);
});

test("only the 3d examples are picked unless named", () => {
  const gallery = { examples: [{ example: "3d", kind: "3d" }, { example: "battle", kind: "2d" }, { example: "water", kind: "3d" }] };
  assert.deepEqual(select3dExamples(gallery, null).map((e) => e.example), ["3d", "water"]);
  assert.deepEqual(select3dExamples(gallery, ["battle"]).map((e) => e.example), ["battle"]);
  assert.throws(() => select3dExamples(gallery, ["nope"]), /not in this gallery: nope/);
});

test("the nudge moves every half and one literal by a hair, and nothing else", () => {
  const code = "let a = 0.5 * x; let b = vec3(1.0, 10.5, 0.55); let c = 1.05 + 21.0 + v.0.5;";
  const out = nudgeShader(code, [10, 20]);
  assert.equal(out, "let a = 0.500001200 * x; let b = vec3(1.000004800, 10.5, 0.55); let c = 1.05 + 21.0 + v.0.5;");
  assert.notEqual(nudgeShader(code, [10, 21]), out);
  assert.equal(nudgeShader("fn f() -> f32 { return 2.0; }", [5, 5]), "fn f() -> f32 { return 2.0; }");
});

test("the page script embeds a working nudge and its run id", () => {
  const script = pageScript({ run: "3d-1", cold: true });
  assert.match(script, /const run = "3d-1"/);
  assert.match(script, /if \(true\)/);
  assert.match(pageScript({ run: "x", cold: false }), /if \(false\)/);
  // The embedded function is the tested one, and the script parses.
  const nudge = new Function(`return ${nudgeShader.toString()}`)();
  assert.equal(nudge("0.5", [1, 1]), nudgeShader("0.5", [1, 1]));
  assert.doesNotThrow(() => new Function(script));
});

test("a page that draws after a long compile passes once it kept drawing", () => {
  const samples = reports(70, { from: 55 });
  assert.equal(runningSince(samples), 57);
  const verdict = pageVerdict(samples, [], 70, opts);
  assert.equal(verdict.status, "pass");
  assert.equal(verdict.runningAt, 57);
  assert.equal(pageVerdict(reports(60, { from: 55 }), [], 60, opts).status, "wait");
});

test("a page whose canvas froze after its first frames fails when the time is up", () => {
  // Issue #701 on Safari: three frames, then nothing, while the page goes on reporting.
  const samples = reports(150, { fps: 0 }).map((s) => ({ ...s, counts: { frames: 3, submits: 6, pipelines: 48 } }));
  assert.equal(pageVerdict(samples, [], 100, opts).status, "wait");
  const verdict = pageVerdict(samples, [], 151, opts);
  assert.equal(verdict.status, "fail");
  assert.equal(verdict.kind, "not-drawing");
  assert.match(verdict.message, /3 frames, 6 submissions, 48 pipelines/);
});

test("a page that drew and then stopped fails", () => {
  const samples = reports(10).concat(reports(10).map((s) => ({ ...s, at: s.at + 10, counts: { frames: 602, submits: 601, pipelines: 48 } })));
  const verdict = pageVerdict(samples, [], 20, opts);
  assert.equal(verdict.kind, "stopped");
});

test("errors, device loss and an empty mapping fail at once", () => {
  const samples = reports(5);
  assert.equal(pageVerdict(samples, [{ kind: "devicelost", text: "unknown: Unable to make command encoder" }], 5, opts).kind, "device-lost");
  assert.equal(pageVerdict(samples, [{ kind: "gpuerror", text: "Invalid CommandBuffer" }], 5, opts).kind, "gpu-error");
  const mapping = pageVerdict(samples, [{ kind: "error", text: "RangeError: Length out of range of buffer\n at getMappedRange" }], 5, opts);
  assert.deepEqual([mapping.kind, mapping.message], ["page-error", "RangeError: Length out of range of buffer"]);
  assert.equal(pageVerdict(reports(10), [{ kind: "warn", text: "a warning" }], 10, opts).status, "pass");
  const said = pageVerdict(reports(5, { gallery: "error" }), [{ kind: "error", text: "failed to start" }], 5, opts);
  assert.match(said.message, /reported an error: failed to start/);
});

test("a page that stops reporting is blocked, and a hidden one can't pass", () => {
  const samples = reports(10, { fps: 0 });
  const verdict = pageVerdict(samples, [], 11 + BLOCKED_SECONDS, opts);
  assert.equal(verdict.kind, "blocked");
  assert.equal(pageVerdict([], [], BLOCKED_SECONDS + 1, opts).kind, "blocked");
  assert.equal(pageVerdict(reports(10, { visible: false }), [], 10, opts).kind, "hidden");
});
