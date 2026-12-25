#!/usr/bin/env node
// `ponko run --web` with a game made by `ponko new --kit platformer` (see
// README.md, "Playing while you work"): the page starts the game, a saved
// asset changes in the running game, saved code loads the page again, and code
// that doesn't build is said on the page.
//
//   node web/smoke/run-web.mjs
//   node web/smoke/run-web.mjs --threads --browser webkit --keep
//
// Exit codes as smoke.mjs: 0 passed, 1 failed, 2 unsupported (no browser),
// 3 bad arguments.

import { spawn, spawnSync } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { EXIT, UsageError, launchConfig, launchFailureKind } from "./lib.mjs";
import { LAUNCHERS } from "./smoke.mjs";

const USAGE = "usage: run-web.mjs [--browser chromium|webkit] [--threads] [--game <folder>] [--keep]";
const ROOT = fileURLToPath(new URL("../..", import.meta.url));

export function parseArgs(argv) {
  const options = { browser: "chromium", threads: false, game: null, keep: false };
  for (let i = 0; i < argv.length; i++) {
    const value = () => argv[++i] ?? (() => { throw new UsageError(`${argv[i - 1]} needs a value\n${USAGE}`); })();
    if (argv[i] === "--browser") options.browser = value();
    else if (argv[i] === "--threads") options.threads = true;
    else if (argv[i] === "--game") options.game = resolve(value());
    else if (argv[i] === "--keep") options.keep = true;
    else throw new UsageError(`unknown argument ${argv[i]}\n${USAGE}`);
  }
  if (!["chromium", "webkit"].includes(options.browser)) throw new UsageError(`no browser ${options.browser}\n${USAGE}`);
  return options;
}

/** The address in what the command prints, once it is there. */
export function addressIn(text) {
  return /playing at (http:\/\/localhost:\d+)/.exec(text)?.[1] ?? null;
}

/** Waits until `what()` is true, asking often. */
async function until(what, seconds, why) {
  const end = Date.now() + seconds * 1000;
  while (Date.now() < end) {
    const got = await what();
    if (got) return got;
    await new Promise((done) => setTimeout(done, 50));
  }
  throw new Error(`waited ${seconds} s for ${why()}`);
}

async function check(options, folder) {
  const game = options.game ?? join(folder, "game");
  // The game's own build folder, not the one all of a person's games share.
  const env = { ...process.env, CARGO_BUILD_BUILD_DIR: join(ROOT, "target/run-web") };
  const cargo = (...args) => ["run", "-q", "-p", "ponko_cli", "--", ...args];
  if (!options.game) {
    const made = spawnSync("cargo", cargo("new", game, "--kit", "platformer", "--path", ROOT), { cwd: ROOT, env });
    if (made.status !== 0) throw new Error(`ponko new: ${made.stderr}`);
  }
  const args = cargo("run", game, "--web", "--no-open", "--port", "0", ...(options.threads ? ["--threads"] : []));
  const ponko = spawn("cargo", args, { cwd: ROOT, env, detached: true });
  let printed = "";
  for (const out of [ponko.stdout, ponko.stderr]) out.on("data", (text) => { printed += text; });
  let browser;
  try {
    const address = await until(() => {
      if (ponko.exitCode !== null) throw new Error(`ponko run --web ended:\n${printed}`);
      return addressIn(printed);
    }, 900, () => `the first build:\n${printed}`);

    try {
      // The new headless mode has WebGPU. In the old one a page that is loaded
      // several times is refused graphics.
      const config = launchConfig(options.browser, process.platform, { chromiumMode: "new" });
      browser = await LAUNCHERS[options.browser].launch(config.options);
    } catch (error) {
      if (launchFailureKind(error.message, process.env) === "unsupported") error.exit = EXIT.unsupported;
      throw error;
    }
    const page = await browser.newPage({ viewport: { width: 960, height: 540 } });
    const said = [];
    page.on("console", (message) => said.push(message.text()));
    page.on("pageerror", (error) => said.push(`error: ${error.message}`));
    const all = () => `\npage: ${said.slice(-20).join("\n")}\nponko: ${printed.slice(-3000)}`;
    // The status line leaves the page once the game runs.
    const runs = () => until(
      () => page.evaluate(() => !document.getElementById("status")).catch(() => false),
      120, () => `the game to start${all()}`,
    );
    const marked = () => page.evaluate(() => window.sameLoad === true).catch(() => false);
    const mark = () => page.evaluate(() => { window.sameLoad = true; });
    await page.goto(address);
    await runs();
    if (options.threads && !(await page.evaluate(() => crossOriginIsolated))) throw new Error("the page isn't isolated");
    console.log("ok: the game runs in the browser");
    if (process.env.PONKO_SHOT) await page.screenshot({ path: process.env.PONKO_SHOT });

    await mark();
    const theme = join(game, "assets/ui/title.json");
    await writeFile(theme, `${await readFile(theme, "utf8")}\n`);
    await until(() => said.some((line) => line.includes("reloaded ui/title.json")), 15, () => `the asset${all()}`);
    if (!(await marked())) throw new Error("the page loaded again for an asset");
    console.log("ok: a saved asset changes in the running game");

    const code = join(game, "src/main.rs");
    const was = await readFile(code, "utf8");
    await writeFile(code, `${was}\n// saved`);
    await until(async () => !(await marked()), 300, () => `the page to load again${all()}`);
    await runs();
    console.log("ok: saved code loads the page again");

    await mark();
    await writeFile(code, `${was}\nfn broken( {}`);
    const note = () => page.evaluate(() => document.getElementById("ponko-live")?.textContent ?? "").catch(() => "");
    await until(async () => (await note()).includes("doesn't build"), 300, () => `the page to say it${all()}`);
    if (!(await marked())) throw new Error("the page loaded again for code that doesn't build");
    await writeFile(code, was);
    await until(async () => !(await marked()), 300, () => `the repaired game${all()}`);
    await runs();
    console.log("ok: code that doesn't build is said on the page, and repaired it goes on");
  } finally {
    await browser?.close();
    // The command and the game's build under it.
    if (ponko.exitCode === null) process.kill(-ponko.pid, "SIGTERM");
  }
}

async function main() {
  let options;
  try {
    options = parseArgs(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    return EXIT.usage;
  }
  const folder = await mkdtemp(join(tmpdir(), "ponko-run-web-"));
  try {
    await check(options, folder);
    return EXIT.pass;
  } catch (error) {
    console.error(`FAILED: ${error.message}`);
    return error.exit ?? EXIT.app;
  } finally {
    if (!options.keep) await rm(folder, { recursive: true, force: true });
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exitCode = await main();
