#!/usr/bin/env node
// A C++ game in the browser that plays with others (the web guide's "C and
// C++", README.md "C and C++"): examples/cpp/multiplayer.cpp as a desktop
// host and as a page, built with web/build-cpp.sh, three ways:
//
//   lockstep    the page joins the host over WebSocket: both saw the same
//               inputs, tick for tick, and nobody a desync
//   replicate   the page is a client of the desktop's world: it sees the crab
//               the server moves, and its event reaches the server
//   lobby       page and desktop meet in a room of the lobby server and talk
//               peer to peer over WebRTC
//   throw       a system of the page throws: the page must say what
//
//   node web/smoke/cpp-multiplayer.mjs --build    # needs the WASI SDK, as cpp.mjs
//   node web/smoke/cpp-multiplayer.mjs [--dir <site>] [--native <program>] [--lobby <ponko-lobby>]
//        [--only <way>] [--out <dir>] [--timeout <s>]
//
// Exit codes as smoke.mjs: 0 passed, 1 failed, 2 unsupported (no browser), 3
// bad arguments or no build. report.json in --out has every line the
// programs and the pages said.

import { spawn, spawnSync } from "node:child_process";
import { mkdir, stat, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { EXIT, UsageError, launchConfig, launchFailureKind } from "./lib.mjs";
import { LAUNCHERS, serve } from "./smoke.mjs";

const repo = resolve(fileURLToPath(new URL(".", import.meta.url)), "../..");
export const WAYS = ["lockstep", "replicate", "lobby", "throw"];

export function parseArgs(argv, target = join(repo, "target")) {
  const args = {
    build: false,
    dir: join(target, "web/multiplayer"),
    native: join(target, "web-cpp-native/multiplayer"),
    lobby: join(target, "debug/ponko-lobby"),
    only: null,
    out: join(target, "web-smoke/cpp-multiplayer"),
    timeout: 60,
  };
  for (let i = 0; i < argv.length; i++) {
    const value = () => {
      if (argv[i + 1] === undefined) throw new UsageError(`${argv[i]} needs a value`);
      return argv[++i];
    };
    switch (argv[i]) {
      case "--build": args.build = true; break;
      case "--dir": args.dir = resolve(value()); break;
      case "--native": args.native = resolve(value()); break;
      case "--lobby": args.lobby = resolve(value()); break;
      case "--only": args.only = value(); break;
      case "--out": args.out = resolve(value()); break;
      case "--timeout": args.timeout = Number(value()); break;
      default: throw new UsageError(`unknown argument ${argv[i]}`);
    }
  }
  if (args.only && !WAYS.includes(args.only)) throw new UsageError(`--only takes ${WAYS.join(", ")}`);
  if (!(args.timeout > 0)) throw new UsageError("--timeout must be positive");
  return args;
}

/** The last line that is JSON: what a side saw. */
export function report(lines) {
  for (const line of [...lines].reverse()) {
    if (!line.startsWith("{")) continue;
    try {
      return JSON.parse(line);
    } catch {
      return null;
    }
  }
  return null;
}

/** What is wrong with what both sides of `way` saw; empty means they played together. */
export function check(way, desktop, page) {
  const problems = [];
  const want = (holds, what) => holds || problems.push(`${way}: ${what} (desktop ${JSON.stringify(desktop)}, page ${JSON.stringify(page)})`);
  if (way === "throw") {
    want(/no such crab/.test(page?.status ?? ""), "the page doesn't show what was thrown");
  } else if (!desktop || !page) {
    want(false, `the ${desktop ? "page" : "desktop"} reported nothing`);
  } else if (way === "lockstep") {
    want(desktop.player === 0 && page.player === 1 && page.players === 2, "each should have its own number");
    want(desktop.sum === page.sum, "they saw different inputs");
    want(desktop.others > 0 && page.others > 0, "one never got the other's input");
    want(!desktop.desync && !page.desync, "a desync");
    want(/join_web/.test(page.udpError ?? ""), "joining over UDP in a page should name the call to use");
  } else if (way === "replicate") {
    want(page.steps >= 60 && page.x === page.steps / 2, "the page doesn't have the server's crab");
    want(desktop.heard === true, "the page's event never reached the server");
  } else {
    want(desktop.said === "hello from the page" && page.said === "hello from the desktop", "a message is missing");
    want(desktop.member > 0 && page.member > 0 && desktop.member !== page.member, "they don't know each other's lobby id");
  }
  return problems;
}

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

/** A program and the lines it said, stdout and stderr. */
function start(binary, args, env = {}) {
  const child = spawn(binary, args, { stdio: ["ignore", "pipe", "pipe"], env: { ...process.env, ...env } });
  const program = { child, lines: [], exit: null };
  for (const stream of [child.stdout, child.stderr]) {
    let partial = "";
    stream.on("data", (d) => {
      const parts = (partial + d).split("\n");
      partial = parts.pop();
      program.lines.push(...parts);
    });
  }
  child.on("exit", (code, signal) => (program.exit = code ?? signal));
  return program;
}

/** Waits until `find()` gives something, or throws saying `what` didn't come. */
async function until(find, seconds, what) {
  for (const end = Date.now() + seconds * 1000; ; await sleep(50)) {
    const found = find();
    if (found) return found;
    if (Date.now() > end) throw new Error(`${what} did not come within ${seconds} s`);
  }
}

/** A TCP port that is free now. */
const freePort = () =>
  new Promise((ok, fail) => {
    const s = createServer();
    s.on("error", fail);
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => ok(port));
    });
  });

function build(args) {
  const native = join(args.native, "..");
  const steps = [
    ["bash", ["web/build-cpp.sh", "-o", args.dir, "--features", "webrtc", "examples/cpp/multiplayer.cpp"]],
    ["cargo", ["build", "-p", "ponko_ffi", "--features", "webrtc"]],
    ["cargo", ["build", "-p", "ponko_lobby"]],
    ["mkdir", ["-p", native]],
    [process.env.CXX ?? "c++", ["-std=c++17", "-Iinclude", "examples/cpp/multiplayer.cpp", "-Ltarget/debug", "-lponko_ffi", `-Wl,-rpath,${join(repo, "target/debug")}`, "-o", args.native]],
  ];
  for (const [command, given] of steps) {
    if (spawnSync(command, given, { cwd: repo, stdio: "inherit" }).status !== 0) throw new UsageError(`${command} ${given.join(" ")} failed`);
  }
}

/** Plays `way`: the problems, and what everybody said. */
async function play(way, args, site, context) {
  const programs = [];
  const page = await context.newPage();
  const lines = [];
  const errors = [];
  page.on("console", (m) => lines.push(...m.text().split("\n")));
  page.on("pageerror", (e) => errors.push(String(e.message ?? e)));
  let desktop;
  try {
    if (way === "throw") {
      await page.goto(`${site}?play=throw`);
      const status = page.locator("#status", { hasText: "no such crab" });
      await status.waitFor({ timeout: args.timeout * 1000 }).catch(() => {});
      const said = await page.locator("#status").textContent();
      return { problems: check(way, null, { status: said }), page: lines };
    }
    let query;
    if (way === "lobby") {
      const [udp, web] = [await freePort(), await freePort()];
      programs.push(start(args.lobby, [], { LOBBY_UDP: `127.0.0.1:${udp}`, LOBBY_WEB: `127.0.0.1:${web}` }));
      desktop = start(args.native, ["play=lobby", `lobby=127.0.0.1:${udp}`]);
      programs.push(desktop);
      const room = await until(() => desktop.lines.find((l) => l.startsWith("room ")), args.timeout, "the host's room");
      query = `lobby=ws://127.0.0.1:${web}&room=${room.slice(5)}`;
    } else {
      desktop = start(args.native, [`play=${way}`]);
      programs.push(desktop);
      const hosting = await until(() => desktop.lines.find((l) => l.startsWith("hosting ")), args.timeout, "the host");
      query = `server=${encodeURIComponent(hosting.slice(8))}`;
    }
    await page.goto(`${site}?play=${way}&${query}`);
    await until(() => errors.length || (report(lines) && report(desktop.lines)), args.timeout, "both sides' reports").catch(() => {});
    const problems = [...errors.map((e) => `${way}: the page failed: ${e.split("\n")[0]}`), ...check(way, report(desktop.lines), report(lines))];
    return { problems, desktop: desktop.lines, page: lines };
  } catch (e) {
    return { problems: [`${way}: ${e.message}`], desktop: desktop?.lines, page: lines };
  } finally {
    await page.close();
    for (const p of programs) if (p.exit === null) p.child.kill();
  }
}

async function main() {
  let args;
  try {
    args = parseArgs(process.argv.slice(2));
    if (args.build) build(args);
    for (const path of [join(args.dir, "game_bg.wasm"), args.native, args.lobby]) {
      await stat(path).catch(() => {
        throw new UsageError(`${path} is missing: run with --build`);
      });
    }
  } catch (e) {
    console.error(e.message);
    process.exit(EXIT.usage);
  }
  await mkdir(args.out, { recursive: true });
  const server = await serve(args.dir);
  let browser;
  try {
    browser = await LAUNCHERS.chromium.launch(launchConfig("chromium", process.platform).options);
  } catch (e) {
    server.close();
    console.error(`could not start Chromium: ${e.message.split("\n")[0]}`);
    process.exit(launchFailureKind(String(e.message), process.env) === "unsupported" ? EXIT.unsupported : EXIT.app);
  }
  const context = await browser.newContext({ viewport: { width: 640, height: 360 } });
  // WebGL2 everywhere: the test is about the network, not the GPU.
  await context.addInitScript(() => {
    Object.defineProperty(Navigator.prototype, "gpu", { get: () => undefined, configurable: true });
  });
  const result = { browser: `chromium ${browser.version()}`, ways: {} };
  for (const way of args.only ? [args.only] : WAYS) {
    const began = Date.now();
    result.ways[way] = await play(way, args, `http://127.0.0.1:${server.address().port}/`, context);
    const { problems } = result.ways[way];
    console.log(`${problems.length ? "FAIL" : "PASS"}: ${way}, ${((Date.now() - began) / 1000).toFixed(1)} s`);
    for (const p of problems) console.log(`  ${p}`);
  }
  await writeFile(join(args.out, "report.json"), JSON.stringify(result, null, 2) + "\n");
  await browser.close();
  server.close();
  process.exit(Object.values(result.ways).some((w) => w.problems.length) ? EXIT.app : EXIT.pass);
}

// Run as a program; cpp-multiplayer.test.mjs imports the checks above.
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
