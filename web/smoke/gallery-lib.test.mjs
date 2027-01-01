// The gallery check's decisions, without a browser: `node --test web/smoke`.
import assert from "node:assert/strict";
import { join } from "node:path";
import { test } from "node:test";
import {
  MIN_BRIGHT_LUMA,
  MIN_MOVING,
  MIN_PICTURE_COLORFUL,
  MIN_PICTURE_SPREAD,
  checkWebgpuMessage,
  expectedBackend,
  expectedPage,
  motionProblem,
  parseGalleryArgs,
  pictureProblem,
  selectExamples,
  webglErrorOf,
  webgpuErrorOf,
} from "./gallery-lib.mjs";

const withWebgpu = { webgpu: { canvas: true }, webgl2: { renderer: "x" } };
const withoutWebgpu = { webgpu: null, webgl2: { renderer: "x" } };
const needs = { example: "needs_webgpu", webgpu: "required" };
const either = { example: "battle", webgpu: "optional" };

test("a demo that needs WebGPU must show its message where the page has none", () => {
  assert.equal(expectedPage(needs, "webgl2", withWebgpu), "webgpu-message", "WebGPU hidden by --backend webgl2");
  assert.equal(expectedPage(needs, "auto", withoutWebgpu), "webgpu-message", "no adapter in the browser");
  assert.equal(expectedPage(needs, "auto", withWebgpu), "run");
  assert.equal(expectedPage(needs, "webgpu", withWebgpu), "run");
});

test("any other demo must run, on WebGPU where the page has it and WebGL2 otherwise", () => {
  for (const backend of ["auto", "webgpu", "webgl2"]) assert.equal(expectedPage(either, backend, withoutWebgpu), "run");
  assert.equal(expectedBackend("webgl2", withWebgpu), "webgl2");
  assert.equal(expectedBackend("auto", withWebgpu), "webgpu");
  assert.equal(expectedBackend("auto", withoutWebgpu), "webgl2");
});

test("the WebGPU message must say the demo needs WebGPU", () => {
  assert.equal(checkWebgpuMessage("This demo needs WebGPU, and this browser has no WebGPU."), null);
  assert.match(checkWebgpuMessage("Loading…"), /doesn't say/);
  assert.match(checkWebgpuMessage(null), /no message/);
});

test("arguments: defaults, an output folder per browser and backend, and bad values refused", () => {
  const args = parseGalleryArgs([]);
  assert.equal(args.dir, join("target", "web", "gallery"));
  assert.equal(args.backend, "auto");
  assert.equal(args.out, join("target", "web-smoke", "gallery-chromium-auto"));
  const custom = parseGalleryArgs(["--only", "battle,3d", "--backend", "webgl2", "--chromium-mode", "new", "--browser-arg", "--x"]);
  assert.deepEqual(custom.only, ["battle", "3d"]);
  assert.equal(custom.out, join("target", "web-smoke", "gallery-chromium-new-webgl2"));
  assert.deepEqual(custom.browserArgs, ["--x"]);
  assert.throws(() => parseGalleryArgs(["--backend", "vulkan"]), /--backend must be one of/);
  assert.throws(() => parseGalleryArgs(["--timeout", "0"]), /--timeout must be a positive/);
  assert.throws(() => parseGalleryArgs(["--fixture", "x"]), /unknown argument --fixture/);
  assert.throws(() => parseGalleryArgs(["--dir"]), /--dir needs a value/);
});

test("--only picks examples of the built gallery, in its order, and refuses others", () => {
  const gallery = { examples: [{ example: "a" }, { example: "b" }, { example: "c" }] };
  assert.deepEqual(selectExamples(gallery, null).map((e) => e.example), ["a", "b", "c"]);
  assert.deepEqual(selectExamples(gallery, ["c", "a"]).map((e) => e.example), ["a", "c"]);
  assert.throws(() => selectExamples(gallery, ["d"]), /not in this gallery: d/);
});

test("a WebGL error the browser logs fails the page; its performance notes don't", () => {
  assert.equal(
    webglErrorOf("[.WebGL-0x10400adc800] GL_INVALID_OPERATION: glDrawElementsInstanced: Mismatch between texture format and sampler type (signed/unsigned/float/shadow)."),
    "GL_INVALID_OPERATION: glDrawElementsInstanced: Mismatch between texture format and sampler type (signed/unsigned/float/shadow).",
  );
  assert.equal(webglErrorOf("[.WebGL-0x1] GL_OUT_OF_MEMORY: glTexStorage2D: out of memory"), "GL_OUT_OF_MEMORY: glTexStorage2D: out of memory");
  assert.equal(webglErrorOf("[.WebGL-0x1]GL Driver Message (OpenGL, Performance, GL_CLOSE_PATH_NV, High): GPU stall due to ReadPixels"), null);
  assert.equal(webglErrorOf("ponko: falling back to WebGL2: this browser has no WebGPU"), null);
  assert.equal(webglErrorOf(undefined), null);
});

test("webgpuErrorOf finds a refused shader and what came of it", () => {
  assert.equal(
    webgpuErrorOf("Error while parsing WGSL: :2:9 error: mixing '*' and '^' requires parenthesis\n    var h = a * b ^ c;\n            ^^^^^\n\n - While calling [Device]"),
    "Error while parsing WGSL: :2:9 error: mixing '*' and '^' requires parenthesis | var h = a * b ^ c;",
  );
  assert.equal(webgpuErrorOf('[Invalid RenderPipeline "3d shadow"] is invalid due to a previous error.'), '[Invalid RenderPipeline "3d shadow"] is invalid due to a previous error.');
  assert.match(webgpuErrorOf("ponko: water: error: the GPU rejected its pipelines: Error while parsing WGSL: :1:1 error: x"), /^Error while parsing WGSL/);
  assert.equal(webgpuErrorOf("ponko: drawing with WebGPU"), null);
  assert.equal(webgpuErrorOf(undefined), null);
});

test("a picture that is one flat color with grey text on it fails", () => {
  // A 3D view that didn't draw: the clear color and the HUD's white text.
  assert.match(pictureProblem({ spread: 0.001, colorful: 0, brightLuma: 0.14 }), /almost one flat color/);
  // A 2D scene off-screen: a grey wall's edge, the text and a thin red line.
  assert.match(pictureProblem({ spread: 0.028, colorful: 0.00003, brightLuma: 0.33 }), /flat color/);
  // An empty scene.
  assert.match(pictureProblem({ spread: 0, colorful: 0, brightLuma: 0.11 }), /flat color/);
});

test("a sparse scene in color passes: a few sprites, a burst of particles, a title", () => {
  assert.equal(pictureProblem({ spread: 0.003, colorful: 0.0027, brightLuma: 0.5 }), null, "particles");
  assert.equal(pictureProblem({ spread: 0.014, colorful: 0.0064, brightLuma: 0.9 }), null, "a title screen");
  assert.equal(pictureProblem({ spread: 0.078, colorful: 0.013, brightLuma: 0.6 }), null, "2D bodies in a box");
  assert.equal(pictureProblem({ spread: 0.08, colorful: 0, brightLuma: 0.3 }), null, "a grey UI");
});

test("a nearly black picture fails, a dark one with bright details doesn't", () => {
  assert.match(pictureProblem({ spread: 0.6, colorful: 0.1, brightLuma: 0.03 }), /nearly black/);
  // Night with stars.
  assert.equal(pictureProblem({ spread: 0.58, colorful: 0.2, brightLuma: 0.106 }), null);
});

test("a picture of the game passes, and stats from an older runner aren't judged", () => {
  assert.equal(pictureProblem({ spread: 0.48, colorful: 0.3, brightLuma: 0.8 }), null);
  const bounds = { spread: 0, colorful: MIN_PICTURE_COLORFUL, brightLuma: MIN_BRIGHT_LUMA };
  assert.equal(pictureProblem(bounds), null, "the bounds pass");
  assert.equal(pictureProblem({ ...bounds, colorful: 0, spread: MIN_PICTURE_SPREAD }), null);
  assert.equal(pictureProblem({ colors: 40, foreground: 0.5 }), null);
  assert.equal(pictureProblem(null), null);
});

test("a demo that moves by itself must change its picture", () => {
  assert.equal(motionProblem(0.3, "the simulated ripples"), null);
  assert.equal(motionProblem(MIN_MOVING, "the simulated ripples"), null);
  const still = motionProblem(0, "the simulated ripples");
  assert.match(still, /didn't move by itself/);
  assert.match(still, /the simulated ripples/);
  assert.notEqual(motionProblem(MIN_MOVING / 2, "x"), null);
});
