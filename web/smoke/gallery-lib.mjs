// The parts of the gallery check (gallery.mjs) that need no browser: its
// arguments and what each page must do. gallery-lib.test.mjs tests them.
import { join } from "node:path";
import { BACKENDS, BROWSERS, UsageError } from "./lib.mjs";

export const GALLERY_USAGE =
  "usage: gallery.mjs [--dir <built gallery>] [--only <example,...>] [--browser chromium|firefox|webkit]\n" +
  "                   [--backend auto|webgpu|webgl2] [--chromium-mode shell|new] [--browser-arg <flag>]...\n" +
  "                   [--timeout <startup seconds>] [--out <artifacts dir>] [--allow-unsupported]";

// Draw calls (WebGL2) or queue submissions (WebGPU) the page must make after
// its first frame, within PROGRESS_SECONDS: a coarse bound that only a page
// that stopped drawing misses (a game draws at least once per frame), with
// time for a heavy scene to compile its pipelines in its first frames.
export const MIN_PROGRESS_DRAWS = 10;
export const PROGRESS_SECONDS = 15;

// What a page's picture must hold, from canvasStats() in smoke.mjs: a
// frame that is one flat color with grey text on it (a 3D view that didn't
// draw, a 2D scene off-screen, an empty scene) fails even though the page
// keeps drawing, and so does a nearly black one. Flat: less than
// MIN_PICTURE_SPREAD of the canvas clearly differs from its most common
// color, and less than MIN_PICTURE_COLORFUL of it is colored (not grey),
// so a sparse scene (a few sprites, a burst of particles, a title in
// color) passes. Nearly black: its brightest 1% is below MIN_BRIGHT_LUMA
// (0 to 1). A page that misses is looked at again for
// PICTURE_RETRY_SECONDS before it fails, so a fade-in doesn't fail it.
export const MIN_PICTURE_SPREAD = 0.04;
export const MIN_PICTURE_COLORFUL = 0.001;
export const MIN_BRIGHT_LUMA = 0.06;
export const PICTURE_RETRY_SECONDS = 6;

/**
 * Why the canvas's picture (canvasStats() of it) can't be the game's, or
 * null when it can: too flat or too dark. Stats without `spread` (an older
 * runner) are not judged.
 */
export function pictureProblem(stats) {
  if (!stats || typeof stats.spread !== "number") return null;
  const percent = (x) => `${(x * 100).toFixed(1)}%`;
  if (stats.spread < MIN_PICTURE_SPREAD && !(stats.colorful >= MIN_PICTURE_COLORFUL)) {
    return (
      `the canvas is almost one flat color: ${percent(stats.spread)} of it differs from its most common color ` +
      `and ${percent(stats.colorful ?? 0)} is colored (at least ${percent(MIN_PICTURE_SPREAD)} or ${percent(MIN_PICTURE_COLORFUL)} must)`
    );
  }
  if (stats.brightLuma < MIN_BRIGHT_LUMA) {
    return `the canvas is nearly black: its brightest 1% has luminance ${stats.brightLuma.toFixed(3)} (at least ${MIN_BRIGHT_LUMA} must)`;
  }
  return null;
}

// A demo whose manifest entry says what `moves` by itself (examples.json)
// must change its picture over MOVING_SECONDS with no input: at least
// MIN_MOVING of the canvas's pixels differ by more than a little
// (changedFraction() in gallery.mjs). The `compute` demo's ripples move
// only while its compute pass simulates, so a page that draws but doesn't
// simulate (no compute pass on WebGL2) fails.
export const MIN_MOVING = 0.005;
export const MOVING_SECONDS = 2;

/**
 * Why a demo that should move by itself (`moves`, what moves) didn't, from
 * the fraction of its pixels that changed; null when it moved.
 */
export function motionProblem(changed, moves) {
  if (changed >= MIN_MOVING) return null;
  const percent = (x) => `${(x * 100).toFixed(2)}%`;
  return `the picture didn't move by itself in ${MOVING_SECONDS}s: ${percent(changed)} of it changed, at least ${percent(MIN_MOVING)} must (${moves})`;
}

export function parseGalleryArgs(argv) {
  const args = {
    dir: join("target", "web", "gallery"),
    only: null,
    browser: "chromium",
    backend: "auto",
    chromiumMode: "shell",
    browserArgs: [],
    timeout: 90,
    out: null,
    allowUnsupported: false,
  };
  const fail = (message) => {
    throw new UsageError(message);
  };
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const value = () => argv[++i] ?? fail(`${flag} needs a value`);
    switch (flag) {
      case "--dir": args.dir = value(); break;
      case "--only": args.only = value().split(",").filter(Boolean); break;
      case "--browser": args.browser = value(); break;
      case "--backend": args.backend = value(); break;
      case "--chromium-mode": args.chromiumMode = value(); break;
      case "--browser-arg": args.browserArgs.push(value()); break;
      case "--timeout": args.timeout = Number(value()); break;
      case "--out": args.out = value(); break;
      case "--allow-unsupported": args.allowUnsupported = true; break;
      default: fail(`unknown argument ${flag}`);
    }
  }
  if (!BACKENDS.includes(args.backend)) fail(`--backend must be one of ${BACKENDS.join(", ")}`);
  if (!BROWSERS.includes(args.browser)) fail(`--browser must be one of ${BROWSERS.join(", ")}`);
  if (!["shell", "new"].includes(args.chromiumMode)) fail("--chromium-mode must be shell or new");
  if (!(args.timeout > 0)) fail("--timeout must be a positive number of seconds");
  const browserLabel = args.browser === "chromium" && args.chromiumMode === "new" ? "chromium-new" : args.browser;
  args.out ??= join("target", "web-smoke", `gallery-${browserLabel}-${args.backend}`);
  return args;
}

/**
 * What a demo's page must do in this run: "run" the game, or show its
 * "webgpu-message" (a demo that needs WebGPU, where the page has none: WebGPU
 * hidden by `--backend webgl2`, or no adapter in the browser). `caps` is the
 * runner's probe of the browser (probe() in smoke.mjs).
 */
export function expectedPage(entry, backend, caps) {
  if (entry.webgpu !== "required") return "run";
  if (backend === "webgl2" || !caps.webgpu) return "webgpu-message";
  return "run";
}

/** The backend the page's own check picks: WebGPU when the browser offers an adapter, else WebGL2. */
export function expectedBackend(backend, caps) {
  if (backend === "webgl2") return "webgl2";
  return caps.webgpu ? "webgpu" : "webgl2";
}

/**
 * Checks the message a page shows instead of a demo that needs WebGPU: it
 * must say WebGPU is needed. An error message, or null when it's right.
 */
export function checkWebgpuMessage(text) {
  if (!text) return "the page showed no message";
  if (!/needs WebGPU/.test(text)) return `the message doesn't say the demo needs WebGPU: "${text}"`;
  return null;
}

/** The examples of a built gallery (its gallery.json) to check, in order; `only` must name some of them. */
export function selectExamples(gallery, only) {
  const examples = gallery.examples ?? [];
  if (!only) return examples;
  const unknown = only.filter((name) => !examples.some((e) => e.example === name));
  if (unknown.length) throw new UsageError(`--only: not in this gallery: ${unknown.join(", ")}`);
  return examples.filter((e) => only.includes(e.example));
}

/**
 * A WebGL error the browser logged for the page (`GL_INVALID_OPERATION`,
 * `GL_INVALID_ENUM`, ..., `GL_OUT_OF_MEMORY`): the call was refused, so a
 * draw that logs one drew nothing, even when the canvas isn't quite blank.
 * The message without the context's address, or null for any other line
 * (the driver's performance notes, "GPU stall due to ReadPixels", are not errors).
 */
export function webglErrorOf(text) {
  const match = /\b(GL_(?:INVALID_[A-Z_]+|OUT_OF_MEMORY)\b.*)$/m.exec(text ?? "");
  return match ? match[1].trim() : null;
}

/**
 * A WebGPU error the browser logged for the page: a shader it doesn't accept
 * (naga, which checks the engine's shaders natively, lets some through), or
 * a call on an object that is invalid because of one. What the call was for
 * isn't drawn, even when the rest of the canvas is. The message on one line,
 * or null for any other line.
 */
export function webgpuErrorOf(text) {
  const match = /Error while parsing WGSL:[^]*|^\[Invalid [A-Z]\w*[^]*/.exec(text ?? "");
  if (!match) return null;
  return match[0].split("\n").map((line) => line.trim()).filter((line) => /\w/.test(line)).slice(0, 2).join(" | ");
}
