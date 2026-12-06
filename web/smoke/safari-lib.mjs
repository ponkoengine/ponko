// The parts of the real-Safari check (safari.mjs) that need no browser: its
// arguments, the shader nudge that keeps every load off Safari's compile
// cache, the script it puts in each page, and the verdict on what a page
// reported. safari.test.mjs tests them.
import { join } from "node:path";
import { GAME_CANVAS, pixelStats } from "./canvas-lib.mjs";
import { PICTURE_RETRY_SECONDS, pictureProblem } from "./gallery-lib.mjs";
import { UsageError } from "./lib.mjs";

export const SAFARI_USAGE =
  "usage: safari.mjs [--dir <built gallery>] [--only <example,...>] [--warm] [--timeout <seconds per page>]\n" +
  "                  [--settle <seconds>] [--out <artifacts dir>] [--allow-unsupported]";

// A page runs once it submits RUNNING_FRAMES distinct frames to the game
// canvas within RUNNING_WINDOW seconds. Offscreen compile work doesn't count.
export const RUNNING_FRAMES = 100;
export const RUNNING_WINDOW = 5;
// A page that sends no report for this long has its main thread blocked.
export const BLOCKED_SECONDS = 30;

export function parseSafariArgs(argv) {
  const args = {
    dir: join("target", "web", "gallery"),
    only: null,
    cold: true,
    // A cold 3D page in Safari compiles its pipelines one by one in the GPU
    // process, about a second each: the heaviest gallery pages (about 120
    // pipelines) take close to a minute before their first frame.
    timeout: 150,
    settle: 5,
    out: join("target", "web-smoke", "safari"),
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
      case "--warm": args.cold = false; break;
      case "--timeout": args.timeout = Number(value()); break;
      case "--settle": args.settle = Number(value()); break;
      case "--out": args.out = value(); break;
      case "--allow-unsupported": args.allowUnsupported = true; break;
      default: fail(`unknown argument ${flag}`);
    }
  }
  if (!(args.timeout > 0)) fail("--timeout must be a positive number of seconds");
  if (!(args.settle >= 0)) fail("--settle must be zero or more seconds");
  return args;
}

/** The 3D examples of a built gallery (its gallery.json), or the ones `only` names. */
export function select3dExamples(gallery, only) {
  const examples = gallery.examples ?? [];
  if (!only) return examples.filter((e) => e.kind === "3d");
  const unknown = only.filter((name) => !examples.some((e) => e.example === name));
  if (unknown.length) throw new UsageError(`--only: not in this gallery: ${unknown.join(", ")}`);
  return examples.filter((e) => only.includes(e.example));
}

/**
 * The WGSL source with every `0.5` and `1.0` literal moved by a hair, by
 * `salts` (two whole numbers from 1 to 990): about a million different
 * sources, so a load's pipelines are never in Safari's compile cache from an
 * earlier run, and the page pays the cold compile a player's first visit
 * pays. (A change that leaves the values alone, a comment or an unused
 * constant, is dropped before the cache sees it.) The values stay within a
 * few millionths of the original, so the picture doesn't change.
 */
export function nudgeShader(code, salts) {
  const half = (0.5 + salts[0] * 1.2e-7).toFixed(9);
  const one = (1.0 + salts[1] * 2.4e-7).toFixed(9);
  return code.replace(/(?<![\w.])0\.5(?![\w.])/g, half).replace(/(?<![\w.])1\.0(?![\w.])/g, one);
}

/**
 * The script safari.mjs puts first in each page: it counts frames, tracks
 * submissions to the game canvas, samples its pixels, and posts diagnostics
 * to /__report every second. The server's answer can send the page away.
 */
export function pageScript({ run, cold }) {
  return `(() => {
  const nudgeShader = ${nudgeShader.toString()};
  const pixelStats = ${pixelStats.toString()};
  const canvasSelector = ${JSON.stringify(GAME_CANVAS)};
  const run = ${JSON.stringify(run)};
  const t0 = performance.now();
  const counts = { frames: 0, submits: 0, canvasFrames: 0, pipelines: 0 };
  const events = [];
  const note = (kind, text) => events.push({ t: Math.round(performance.now() - t0), kind, text: String(text).slice(0, 2000) });
  for (const level of ["error", "warn", "info", "log"]) {
    const original = console[level].bind(console);
    console[level] = (...args) => {
      try { note(level, args.map(described).join(" ")); } catch {}
      original(...args);
    };
  }
  // Safari's stack has no message line: the message first, then the stack.
  function described(a) {
    return a instanceof Error ? a.name + ": " + a.message + (a.stack ? "\\n" + a.stack : "") : String(a);
  }
  addEventListener("error", (e) => note("pageerror", e.error ? described(e.error) : e.message));
  addEventListener("unhandledrejection", (e) => note("pageerror", described(e.reason)));
  const raf = requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (cb) => raf((ts) => { counts.frames++; cb(ts); });
  if (window.GPUAdapter) {
    const requestDevice = GPUAdapter.prototype.requestDevice;
    GPUAdapter.prototype.requestDevice = async function (...a) {
      const device = await requestDevice.apply(this, a);
      device.lost.then((info) => note("devicelost", info.reason + ": " + info.message));
      device.addEventListener("uncapturederror", (e) => note("gpuerror", e.error && e.error.message));
      return device;
    };
    for (const name of ["createRenderPipeline", "createComputePipeline", "createRenderPipelineAsync", "createComputePipelineAsync"]) {
      const f = GPUDevice.prototype[name];
      if (f) GPUDevice.prototype[name] = function (...a) { counts.pipelines++; return f.apply(this, a); };
    }
    if (${Boolean(cold)}) {
      const salts = [1 + Math.floor(Math.random() * 990), 1 + Math.floor(Math.random() * 990)];
      const createShaderModule = GPUDevice.prototype.createShaderModule;
      GPUDevice.prototype.createShaderModule = function (desc) {
        return createShaderModule.call(this, { ...desc, code: nudgeShader(desc.code, salts) });
      };
    }
  }
  // WebGPU presents canvas textures automatically. Count each texture once,
  // after a submitted pass stores into its view (or resolves into it).
  // Acquiring a texture, submitting an empty buffer, and offscreen passes
  // during the engine's compile hold do not establish canvas progress.
  const canvasTextures = new WeakMap();
  const canvasViews = new WeakMap();
  const canvasPasses = new WeakMap();
  const canvasCommands = new WeakMap();
  if (window.GPUCanvasContext) {
    const getCurrentTexture = GPUCanvasContext.prototype.getCurrentTexture;
    GPUCanvasContext.prototype.getCurrentTexture = function (...a) {
      const texture = getCurrentTexture.apply(this, a);
      if (this.canvas.isConnected && this.canvas.matches(canvasSelector) && !canvasTextures.has(texture)) {
        canvasTextures.set(texture, false);
      }
      return texture;
    };
    const createView = GPUTexture.prototype.createView;
    GPUTexture.prototype.createView = function (...a) {
      const view = createView.apply(this, a);
      if (canvasTextures.has(this)) canvasViews.set(view, this);
      return view;
    };
    const beginRenderPass = GPUCommandEncoder.prototype.beginRenderPass;
    GPUCommandEncoder.prototype.beginRenderPass = function (desc) {
      const pass = beginRenderPass.call(this, desc);
      for (const color of desc.colorAttachments) {
        const texture = canvasViews.get(color?.resolveTarget) ??
          (color?.storeOp === "store" ? canvasViews.get(color.view) : undefined);
        if (texture) canvasPasses.set(this, texture);
      }
      return pass;
    };
    const finish = GPUCommandEncoder.prototype.finish;
    GPUCommandEncoder.prototype.finish = function (...a) {
      const commands = finish.apply(this, a);
      const texture = canvasPasses.get(this);
      if (texture) canvasCommands.set(commands, texture);
      return commands;
    };
  }
  if (window.GPUQueue) {
    const submit = GPUQueue.prototype.submit;
    GPUQueue.prototype.submit = function (commands) {
      const buffers = Array.from(commands);
      submit.call(this, buffers);
      counts.submits++;
      for (const buffer of buffers) {
        const texture = canvasCommands.get(buffer);
        if (texture && canvasTextures.get(texture) === false) {
          canvasTextures.set(texture, true);
          counts.canvasFrames++;
        }
      }
    };
  }
  let lastCanvasFrames = 0;
  let copy;
  function readPicture(canvas) {
    if (!canvas?.width || !canvas.height) return null;
    // Sample between animation frames, after Safari has had a chance to
    // display the submitted texture. Limit the CPU-side pixel readback.
    const scale = Math.min(1, 256 / Math.max(canvas.width, canvas.height));
    const width = Math.max(1, Math.round(canvas.width * scale));
    const height = Math.max(1, Math.round(canvas.height * scale));
    try {
      copy ??= document.createElement("canvas").getContext("2d", { willReadFrequently: true });
      copy.canvas.width = width;
      copy.canvas.height = height;
      copy.drawImage(canvas, 0, 0, width, height);
      return pixelStats(copy.getImageData(0, 0, width, height).data, width, height);
    } catch (error) {
      note("picture-readback", described(error));
      return null;
    }
  }
  const flush = async () => {
    const canvas = document.querySelector(canvasSelector);
    const picture = counts.canvasFrames >= ${RUNNING_FRAMES} && counts.canvasFrames > lastCanvasFrames
      ? readPicture(canvas) : null;
    lastCanvasFrames = counts.canvasFrames;
    const body = JSON.stringify({ run, t: Math.round(performance.now() - t0), counts, events: events.splice(0),
      gallery: document.documentElement.dataset.gallery, backend: document.documentElement.dataset.backend,
      canvas: Boolean(canvas), picture, visible: document.visibilityState === "visible", ua: navigator.userAgent });
    try {
      const answer = await (await fetch("/__report", { method: "POST", body })).json();
      if (answer.leave) location.replace("about:blank");
    } catch {}
  };
  setInterval(flush, 1000);
})();`;
}

/**
 * The verdict on one page from what it reported. `samples` are the reports
 * in order ({ at: seconds since the page was opened, counts, gallery,
 * canvas, picture, visible }), `events` its errors and console lines, `now` the seconds since
 * it was opened. Returns { status: "pass" | "fail" | "wait", kind, message }
 * and, once it runs, `runningAt` (seconds).
 */
export function pageVerdict(samples, events, now, { timeout, settle }) {
  const error = events.find((e) => ["pageerror", "devicelost", "gpuerror"].includes(e.kind) || (e.kind === "error" && /panicked|RuntimeError|RangeError/.test(e.text)));
  if (error) {
    const kind = error.kind === "devicelost" ? "device-lost" : error.kind === "gpuerror" ? "gpu-error" : "page-error";
    return { status: "fail", kind, message: firstLine(error.text) };
  }
  const last = samples.at(-1);
  if (last?.gallery === "error") {
    const said = events.filter((e) => e.kind === "error").at(-1);
    return { status: "fail", kind: "page-error", message: `the page reported an error${said ? `: ${firstLine(said.text)}` : ""}` };
  }
  if (last && last.visible === false) return { status: "fail", kind: "hidden", message: "the page was hidden (Safari behind another window, or minimized), so it can't draw" };
  if (!last ? now > BLOCKED_SECONDS : now - last.at > BLOCKED_SECONDS) return blocked(samples, now);
  if (last && !last.canvas) {
    if (now > timeout) return { status: "fail", kind: "no-canvas", message: `no ${GAME_CANVAS} after ${timeout} s` };
    return { status: "wait" };
  }
  const runningAt = runningSince(samples);
  if (runningAt !== null) {
    // Running: it must keep drawing for `settle` seconds more.
    if (last.at < runningAt + settle) return { status: "wait", runningAt };
    const first = samples.find((s) => s.at >= runningAt);
    if (last.counts.canvasFrames <= samples.at(-2).counts.canvasFrames ||
        (settle > 0 && last.counts.canvasFrames <= first.counts.canvasFrames)) {
      return { status: "fail", kind: "stopped", message: `drew after ${runningAt.toFixed(1)} s, then stopped`, runningAt };
    }
    const picture = last.picture;
    const problem = [picture?.spread, picture?.colorful, picture?.brightLuma].every(Number.isFinite)
      ? pictureProblem(picture) : "could not read fresh pixels from the game canvas";
    if (problem) {
      return now >= runningAt + settle + PICTURE_RETRY_SECONDS
        ? { status: "fail", kind: "picture", message: problem, runningAt }
        : { status: "wait", runningAt };
    }
    return { status: "pass", kind: "ok", message: `drawing after ${runningAt.toFixed(1)} s (${last.counts.canvasFrames} canvas frames, ${last.counts.pipelines} pipelines)`, runningAt };
  }
  if (last && now > timeout) {
    const c = last.counts;
    return { status: "fail", kind: "not-drawing", message: `not drawing after ${timeout} s: ${c.canvasFrames} canvas frames, ${c.frames} callbacks, ${c.submits} submissions, ${c.pipelines} pipelines` };
  }
  return { status: "wait" };
}

function blocked(samples, now) {
  const last = samples.at(-1);
  return last
    ? { status: "fail", kind: "blocked", message: `the page stopped reporting at ${last.at.toFixed(1)} s (its main thread is blocked): ${last.counts.canvasFrames} canvas frames, ${last.counts.submits} submissions` }
    : { status: "fail", kind: "blocked", message: `the page never reported in ${now.toFixed(0)} s` };
}

/** The first sustained canvas progress after the last new pipelines, or null. */
export function runningSince(samples) {
  let start = 0;
  for (let i = 1; i < samples.length; i++) {
    if (samples[i].counts.pipelines !== samples[i - 1].counts.pipelines) start = i;
  }
  for (let end = start + 1; end < samples.length; end++) {
    while (samples[end].at - samples[start].at > RUNNING_WINDOW) start++;
    const a = samples[start].counts;
    const b = samples[end].counts;
    if (b.canvasFrames - a.canvasFrames >= RUNNING_FRAMES) return samples[end].at;
  }
  return null;
}

function firstLine(text) {
  return String(text).split("\n")[0].slice(0, 300);
}
