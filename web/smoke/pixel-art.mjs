#!/usr/bin/env node
// Even pixels in a browser (see README.md, "Pixel art"): the `web_pixels`
// example is a chessboard of one-pixel squares under `Game::pixel_art`. The
// runner opens it in windows of several sizes and pixel densities, takes a
// picture and measures the squares: all as large as each other, in two colors
// with nothing between them.
//
//   node web/smoke/pixel-art.mjs --build
//   node web/smoke/pixel-art.mjs --browser webkit
//
// Exit codes as smoke.mjs: 0 passed, 1 failed, 2 unsupported (no browser),
// 3 bad arguments or a missing build.

import { spawnSync } from "node:child_process";
import { stat } from "node:fs/promises";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CALL_TIMEOUT_MS, EXIT, UsageError, launchConfig, launchFailureKind, withDeadline } from "./lib.mjs";
import { LAUNCHERS, serve } from "./smoke.mjs";

const USAGE = "usage: pixel-art.mjs [--dir <site>] [--build] [--browser chromium|webkit] [--timeout <s>]";

/** The art's size, as the example has it. */
const ART = [320, 180];

/**
 * Windows in CSS pixels, and pixels of the screen for each of those. Safari
 * has whole densities only.
 */
export function windows(browser) {
  const densities = browser === "webkit" ? [1, 2] : [1, 1.25, 1.5, 2];
  return [[1280, 720], [1001, 701], [1366, 768]].flatMap(([width, height]) =>
    densities.map((density) => ({ width, height, density })));
}

/**
 * How the browser is started for a window and what its page is given. A
 * density a page is only told of (`deviceScaleFactor`) doesn't reach
 * Chromium's canvases (`devicePixelContentBoxSize` goes on counting the real
 * screen's pixels), so Chromium is started with it.
 */
export function openedAs(browser, { width, height, density }) {
  if (browser === "webkit") return { args: [], context: { viewport: { width, height }, deviceScaleFactor: density } };
  const args = [`--force-device-scale-factor=${density}`, `--window-size=${width},${height}`];
  return { args, context: { viewport: null } };
}

/**
 * What is wrong with a line of pixels (their brightness, 0 to 255) that
 * should be squares of `size` pixels, dark and light in turn; null if nothing
 * is. The first and the last may be cut off, and the outermost pixels don't
 * count: in a window of 1001.25 pixels the page shows through the last.
 */
export function unevenness(whole, size) {
  const line = whole.slice(1, -1);
  const between = line.findIndex((v) => v > 8 && v < 247);
  if (between >= 0) return `pixel ${between + 1} is ${line[between]}: neither dark nor light`;
  const runs = [];
  for (let i = 0; i < line.length; i++) {
    if (i > 0 && line[i] > 127 === line[i - 1] > 127) runs[runs.length - 1]++;
    else runs.push(1);
  }
  if (runs.length < 4) return `only ${runs.length} squares`;
  const bad = runs.slice(1, -1).findIndex((run) => run !== size);
  return bad < 0 ? null : `square ${bad + 1} is ${runs[bad + 1]} pixels large, not ${size}`;
}

/** The middle row and column of a picture, in the page (the browser reads the PNG). */
async function middleLines(base64) {
  const image = new Image();
  image.src = `data:image/png;base64,${base64}`;
  await image.decode();
  const canvas = document.createElement("canvas");
  [canvas.width, canvas.height] = [image.width, image.height];
  const ctx = canvas.getContext("2d");
  ctx.drawImage(image, 0, 0);
  const line = (...at) => Array.from(ctx.getImageData(...at).data).filter((_, i) => i % 4 === 0);
  return {
    size: [image.width, image.height],
    row: line(0, image.height >> 1, image.width, 1),
    column: line(image.width >> 1, 0, 1, image.height),
  };
}

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const call = (promise, what) => withDeadline(promise, CALL_TIMEOUT_MS, what);

/** What is wrong in one window: a list of sentences, none if all is well. */
async function measure(server, window, args) {
  const opened = openedAs(args.browser, window);
  const { options } = launchConfig(args.browser, process.platform, args);
  const browser = await LAUNCHERS[args.browser].launch({ ...options, args: [...options.args, ...opened.args] });
  try {
    const context = await browser.newContext(opened.context);
    // WebGL2 only: Chromium's headless shell can't present a WebGPU canvas.
    await context.addInitScript(() =>
      Object.defineProperty(Navigator.prototype, "gpu", { get: () => undefined, configurable: true }));
    const page = await context.newPage();
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await call(page.goto(`http://127.0.0.1:${server.address().port}/`), "opening the page");
    const deadline = Date.now() + args.timeout * 1000;
    const frames = () => call(page.evaluate(() =>
      JSON.parse(document.documentElement.getAttribute("data-smoke") ?? "{}").frames ?? 0), "reading the state");
    while (!errors.length && (await frames()) < 5) {
      if (Date.now() > deadline) return ["the game never ran"];
      await sleep(50);
    }
    if (errors.length) return errors;
    const density = await call(page.evaluate(() => devicePixelRatio), "reading the density");
    if (density !== window.density) return [`the page has a density of ${density}`];
    const png = await call(page.screenshot(), "taking the picture");
    const seen = await call(page.evaluate(middleLines, png.toString("base64")), "reading the picture");
    const size = Math.max(1, Math.floor(Math.min(seen.size[0] / ART[0], seen.size[1] / ART[1])));
    return ["row", "column"].flatMap((way) => {
      const wrong = unevenness(seen[way], size);
      return wrong ? [`${way} of ${seen.size.join(" x ")}: ${wrong}`] : [];
    });
  } finally {
    await call(browser.close(), "closing the browser").catch(() => {});
  }
}

function parseArgs(argv) {
  const args = { dir: "target/web/web_pixels", build: false, browser: "chromium", timeout: 30, chromiumMode: "shell", browserArgs: [] };
  for (let i = 0; i < argv.length; i++) {
    const value = () => {
      if (i + 1 >= argv.length) throw new UsageError(`${argv[i]} needs a value`);
      return argv[++i];
    };
    switch (argv[i]) {
      case "--dir": args.dir = value(); break;
      case "--build": args.build = true; break;
      case "--browser":
        args.browser = value();
        if (!["chromium", "webkit"].includes(args.browser)) throw new UsageError(`unknown browser ${args.browser}`);
        break;
      case "--timeout": args.timeout = Number(value()); break;
      default: throw new UsageError(`unknown argument ${argv[i]}`);
    }
  }
  return args;
}

async function main() {
  let args;
  try {
    args = parseArgs(process.argv.slice(2));
  } catch (e) {
    if (!(e instanceof UsageError)) throw e;
    console.error(`${e.message}\n${USAGE}`);
    process.exit(EXIT.usage);
  }
  if (args.build && spawnSync("bash", ["web/build.sh", "web_pixels"], { stdio: "inherit" }).status !== 0) {
    process.exit(EXIT.usage);
  }
  const root = resolve(args.dir);
  if (!(await stat(join(root, "index.html")).catch(() => null))) {
    console.error(`${join(root, "index.html")} is missing: pass --build, or build it with web/build.sh web_pixels`);
    process.exit(EXIT.usage);
  }
  const server = await serve(root);
  const all = windows(args.browser);
  let failed = 0;
  for (const window of all) {
    let wrong;
    try {
      wrong = await measure(server, window, args);
    } catch (e) {
      if (launchFailureKind(e.message, process.env) === "unsupported") {
        console.error(`the browser didn't start: ${e.message.split("\n")[0]}`);
        process.exit(EXIT.unsupported);
      }
      wrong = [e.message];
    }
    failed += wrong.length ? 1 : 0;
    console.log(`${window.width} x ${window.height} at ${window.density}: ${wrong.length ? `FAIL: ${wrong.join("; ")}` : "ok"}`);
  }
  server.close();
  console.log(failed ? `${failed} of ${all.length} windows FAILED` : "PASS");
  process.exit(failed ? EXIT.app : EXIT.pass);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
