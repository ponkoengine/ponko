#!/usr/bin/env node
// What happens around a game's page (see README.md, "The page's
// lifecycle"): examples/web_lifecycle.rs in a headless browser, whose page
// is hidden and shown and whose sound the browser pauses.
//
//   node web/smoke/lifecycle.mjs --build
//   node web/smoke/lifecycle.mjs --dir target/web/web_lifecycle --case hidden
//
// - hidden: hiding the page gives the game `WindowEvent::Suspended` in one
//   last frame and stops the frames and the sound;
//   showing it gives `Resumed`, and frames and sound go on from the same
//   place. A page that is left (`pagehide`) counts as hidden: the save of
//   that last frame is there after a reload (not checked in WebKit).
// - hidden-sound: a game that asked for it keeps its sound while hidden.
// - sound-paused: the browser pauses the page's sound; the next click
//   starts it again, and so does showing the page.
//
// Exit codes as smoke.mjs: 0 passed, 1 failed, 2 unsupported (no browser),
// 3 bad arguments or a missing build. report.json goes to --out.

import { spawnSync } from "node:child_process";
import { mkdir, stat, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { browserLog } from "./browser-log.mjs";
import { CALL_TIMEOUT_MS, EXIT, UsageError, launchConfig, launchFailureKind, startWatchdog, withDeadline } from "./lib.mjs";
import { LAUNCHERS, serve } from "./smoke.mjs";

const USAGE =
  "usage: lifecycle.mjs [--dir <site>] [--build] [--browser chromium|firefox|webkit]\n" +
  "                     [--case hidden|hidden-sound|sound-paused] [--out <dir>] [--timeout <s>]";

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const call = (promise, what) => withDeadline(promise, CALL_TIMEOUT_MS, what);

/** How long the runner watches that nothing happens. */
const QUIET_MS = 1000;

/**
 * Runs in the page before the game. A headless browser never hides a page,
 * so `__page.hide()` and `show()` do what one does: `visibilityState`
 * changes, `visibilitychange` fires, and no animation frame runs meanwhile.
 * It also keeps the page's audio contexts and counts the buffers they start.
 */
function instrument() {
  // WebGL2 only: Chromium's headless shell can't present a WebGPU canvas.
  Object.defineProperty(Navigator.prototype, "gpu", { get: () => undefined, configurable: true });

  let hidden = false;
  let held = [];
  Object.defineProperty(Document.prototype, "visibilityState", { get: () => (hidden ? "hidden" : "visible"), configurable: true });
  Object.defineProperty(Document.prototype, "hidden", { get: () => hidden, configurable: true });
  const request = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (callback) =>
    request((time) => {
      if (hidden) held.push(callback);
      else callback(time);
    });

  const contexts = [];
  let buffers = 0;
  window.AudioContext = class extends window.AudioContext {
    constructor(...args) {
      super(...args);
      contexts.push(this);
    }
  };
  const start = AudioBufferSourceNode.prototype.start;
  AudioBufferSourceNode.prototype.start = function (...args) {
    buffers += 1;
    return start.apply(this, args);
  };

  window.__page = {
    hide(event = "visibilitychange") {
      hidden = true;
      if (event === "pagehide") window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true }));
      document.dispatchEvent(new Event("visibilitychange"));
    },
    show(event = "visibilitychange") {
      hidden = false;
      if (event === "pagehide") window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true }));
      document.dispatchEvent(new Event("visibilitychange"));
      const callbacks = held;
      held = [];
      for (const callback of callbacks) window.requestAnimationFrame(callback);
    },
    audio: () => ({
      contexts: contexts.length,
      state: contexts.at(-1)?.state ?? null,
      time: contexts.at(-1)?.currentTime ?? 0,
      buffers,
    }),
    pauseAudio: () => contexts.at(-1).suspend(),
  };
}

/** One page with the game running in it. */
class Play {
  constructor(page, timeoutMs) {
    this.page = page;
    this.timeoutMs = timeoutMs;
    this.problems = [];
  }

  check(holds, message) {
    if (!holds) this.problems.push(message);
    return holds;
  }

  state() {
    return call(this.page.evaluate(() => JSON.parse(document.documentElement.getAttribute("data-smoke") ?? "null")), "reading the state");
  }

  audio() {
    return call(this.page.evaluate(() => window.__page.audio()), "reading the audio contexts");
  }

  /** The page's own message, or null while the game plays. */
  status() {
    return call(this.page.evaluate(() => document.getElementById("status")?.textContent ?? null), "reading the page's message");
  }

  hide(event) {
    return call(this.page.evaluate((e) => window.__page.hide(e), event), "hiding the page");
  }

  show(event) {
    return call(this.page.evaluate((e) => window.__page.show(e), event), "showing the page");
  }

  /** Waits until `read()` gives something `accepts` likes; the last value either way. */
  async until(read, accepts, timeoutMs = 5000) {
    const deadline = Date.now() + timeoutMs;
    let value = await read();
    while (!accepts(value) && Date.now() < deadline) {
      await sleep(50);
      value = await read();
    }
    return value;
  }

  async started() {
    const state = await this.until(() => this.state(), (s) => s?.ticks > 5, this.timeoutMs);
    if (!(state?.ticks > 5)) throw new Error(`the game never started; the page shows ${JSON.stringify(await this.status())}`);
    return state;
  }

  press(key) {
    return call(this.page.keyboard.press(key, { delay: 60 }), `pressing ${key}`);
  }

  click() {
    return call(this.page.mouse.click(400, 300, { delay: 60 }), "clicking");
  }

  /** The first click: the loop plays from then on. */
  async startSound() {
    await this.click();
    const audio = await this.until(() => this.audio(), (a) => a.state === "running" && a.buffers > 4);
    if (!(audio.state === "running" && audio.buffers > 4)) throw new Error(`the sound never started: ${JSON.stringify(audio)}`);
  }

  /** What a second of watching the audio shows. */
  async watchAudio() {
    const before = await this.audio();
    await sleep(QUIET_MS);
    const after = await this.audio();
    return { before, after, started: after.buffers - before.buffers };
  }

  reload() {
    return call(this.page.reload(), "reloading the page").then(() => this.started());
  }
}

const RUNS = {
  async hidden(play, browserName) {
    await play.startSound();
    for (const [round, event] of ["visibilitychange", "pagehide"].entries()) {
      const before = await play.audio();
      await play.hide(event);
      const hidden = await play.until(() => play.state(), (s) => s.suspended === round + 1);
      play.check(hidden.suspended === round + 1, `${event}: the hidden game got ${hidden.suspended} Suspended events, wanted ${round + 1}`);
      const paused = await play.until(() => play.audio(), (a) => a.state === "suspended", 2000);
      play.check(paused.state === "suspended", `${event}: the hidden page's sound is ${paused.state}, wanted suspended`);
      const { after, started } = await play.watchAudio();
      play.check(started === 0, `${event}: the hidden page started ${started} more buffers`);
      play.check((await play.state()).frames === hidden.frames, `${event}: the hidden game ran frames after its last one`);
      await play.show(event);
      const shown = await play.until(() => play.state(), (s) => s.resumed === round + 1 && s.ticks > hidden.ticks + 10);
      play.check(shown.resumed === round + 1, `${event}: the shown game got ${shown.resumed} Resumed events, wanted ${round + 1}`);
      play.check(shown.ticks > hidden.ticks + 10, `${event}: the shown game doesn't run on`);
      const on = await play.until(() => play.audio(), (a) => a.state === "running" && a.buffers > after.buffers + 4);
      play.check(on.state === "running" && on.buffers > after.buffers + 4, `${event}: the shown page's sound doesn't go on: ${JSON.stringify(on)}`);
      play.check(on.contexts === before.contexts, `${event}: the sound started again in a new audio context instead of going on`);
    }
    // Leaving a visible page is the browser's own `pagehide`, and the last
    // the game hears: what it saves then is there the next time. (WebKit
    // drops storage requests of a page it closes.)
    const state = await play.reload();
    if (browserName === "webkit") return;
    play.check(state.suspended_at_start === "suspended 3", `the save the game made as the page was left reads ${JSON.stringify(state.suspended_at_start)}, wanted "suspended 3"`);
  },

  async "hidden-sound"(play) {
    await play.startSound();
    await play.press("p");
    await play.hide();
    const hidden = await play.until(() => play.state(), (s) => s.suspended === 1);
    play.check(hidden.suspended === 1, "the hidden game got no Suspended event");
    const { after, started } = await play.watchAudio();
    play.check(after.state === "running" && started > 5, `the sound stopped though the game keeps it while hidden: ${JSON.stringify(after)}, ${started} buffers in a second`);
    await play.show();
  },

  async "sound-paused"(play) {
    await play.startSound();
    const wakes = {
      "a click": () => play.click(),
      "a key": () => play.press("ArrowUp"),
      "showing the page": () => play.hide().then(() => play.show()),
    };
    for (const [what, wake] of Object.entries(wakes)) {
      await call(play.page.evaluate(() => window.__page.pauseAudio()), "pausing the audio");
      const paused = await play.until(() => play.state(), (s) => s.audio_unlocked === false);
      play.check(paused.audio_unlocked === false, "audio.unlocked() is true though the browser paused the sound");
      const { after } = await play.watchAudio();
      play.check(after.state === "suspended", `the browser's pause ended by itself: ${after.state}`);
      await wake();
      const on = await play.until(() => play.audio(), (a) => a.state === "running" && a.buffers > after.buffers + 4);
      play.check(on.state === "running" && on.buffers > after.buffers + 4, `${what} doesn't bring the sound back: ${JSON.stringify(on)}`);
    }
  },
};

export const LIFECYCLE_CASES = Object.keys(RUNS);

export function parseArgs(argv) {
  const args = {
    dir: "target/web/web_lifecycle",
    build: false,
    browser: "chromium",
    cases: LIFECYCLE_CASES,
    out: "target/web-smoke/lifecycle",
    timeout: 60,
  };
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const value = () => {
      if (i + 1 >= argv.length) throw new UsageError(`${flag} needs a value`);
      return argv[++i];
    };
    switch (flag) {
      case "--dir": args.dir = value(); break;
      case "--build": args.build = true; break;
      case "--browser":
        args.browser = value();
        if (!LAUNCHERS[args.browser]) throw new UsageError(`unknown browser ${args.browser}`);
        break;
      case "--case": {
        const one = value();
        if (!RUNS[one]) throw new UsageError(`unknown case ${one} (${LIFECYCLE_CASES.join(", ")})`);
        args.cases = [one];
        break;
      }
      case "--out": args.out = value(); break;
      case "--timeout":
        args.timeout = Number(value());
        if (!(args.timeout > 0)) throw new UsageError("--timeout wants seconds");
        break;
      default: throw new UsageError(`unknown argument ${flag}`);
    }
  }
  return args;
}

async function runCase(browser, server, name, args) {
  const context = await browser.newContext({ viewport: { width: 800, height: 600 } });
  const lines = [];
  try {
    await context.addInitScript(instrument);
    const page = await context.newPage();
    page.on("console", (m) => lines.push(`${m.type()}: ${m.text()}`));
    page.on("pageerror", (e) => lines.push(`pageerror: ${e.message}`));
    const play = new Play(page, args.timeout * 1000);
    try {
      await call(page.goto(`http://127.0.0.1:${server.address().port}`), "opening the page");
      await play.started();
      await RUNS[name](play, args.browser);
    } catch (e) {
      play.problems.push(e.message);
    }
    return { problems: play.problems, lines };
  } finally {
    await call(context.close(), "closing the page").catch(() => {});
  }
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
  if (args.build && spawnSync("bash", ["web/build.sh", "web_lifecycle"], { stdio: "inherit" }).status !== 0) {
    process.exit(EXIT.usage);
  }
  const root = resolve(args.dir);
  if (!(await stat(join(root, "index.html")).catch(() => null))) {
    console.error(`${join(root, "index.html")} is missing: pass --build, or build it with web/build.sh web_lifecycle`);
    process.exit(EXIT.usage);
  }
  await mkdir(args.out, { recursive: true });
  const report = { fixture: "web_lifecycle", browser: args.browser, runs: {}, problems: [] };
  const finish = async (code, outcome) => {
    report.outcome = outcome;
    report.browserLog = browserLog.slice(-200);
    await writeFile(join(args.out, "report.json"), JSON.stringify(report, null, 2) + "\n");
    process.exit(code);
  };
  const server = await serve(root);
  const stopWatchdog = startWatchdog((args.timeout * 2 * args.cases.length + 60) * 1000, () => {
    console.error("FAIL: the run passed its deadline: the browser stopped answering");
    report.problems.push("the run passed its deadline: the browser stopped answering");
    finish(EXIT.app, "browser-hang");
  });
  let browser;
  try {
    browser = await LAUNCHERS[args.browser].launch(launchConfig(args.browser, process.platform, args).options);
  } catch (e) {
    const kind = launchFailureKind(e.message, process.env);
    console.error(`${kind}: ${e.message}`);
    report.problems.push(e.message);
    stopWatchdog();
    server.close();
    await finish(kind === "unsupported" ? EXIT.unsupported : EXIT.app, kind);
  }
  try {
    for (const name of args.cases) {
      const run = await runCase(browser, server, name, args);
      report.runs[name] = run;
      report.problems.push(...run.problems.map((p) => `${name}: ${p}`));
      console.log(`${name}: ${run.problems.length ? "FAIL" : "ok"}`);
    }
  } catch (e) {
    report.problems.push(e.message);
  } finally {
    await call(browser.close(), "closing the browser").catch(() => {});
    server.close();
    stopWatchdog();
  }
  for (const p of report.problems) console.error(`FAIL: ${p}`);
  if (!report.problems.length) console.log("PASS");
  await finish(report.problems.length ? EXIT.app : EXIT.pass, report.problems.length ? "failed" : "passed");
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
