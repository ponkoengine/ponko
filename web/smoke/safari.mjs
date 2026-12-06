#!/usr/bin/env node
// Plays the 3D pages of a built web gallery in real Safari on macOS, each
// with a cold shader cache, and checks each one gets to drawing and keeps
// drawing:
//
//   node web/gallery/build.mjs
//   node web/smoke/safari.mjs
//   node web/smoke/safari.mjs --only 3d,shard_grove --warm
//
// Safari's WebGPU compiles shaders in its GPU process, in order with the
// frames it shows. A frame shown while too much compiling is queued ahead
// of it (about 15 seconds) left the canvas stuck for good, and a buffer
// mapped then came back empty (issue #701). Playwright's WebKit build
// doesn't show this, so this check opens the pages in the Safari app itself
// (`open -a Safari`), with a script first in each page that reports canvas
// frames, picture statistics and errors back to this program. Every shader is nudged by a
// hair per load (nudgeShader in safari-lib.mjs), so each load compiles cold,
// as a player's first visit does; `--warm` leaves them alone.
//
// Safari must be free to come to the front and stay there while it runs (a
// hidden page can't draw, and fails as `hidden`). Each page opens in a new
// tab, which goes blank when its check ends; close them afterwards.
//
// Exit codes: 0 every page passed, 1 a page failed, 2 no Safari here (not
// macOS, or the app is missing), 3 bad arguments or no build. Each page
// leaves report.json (the format summary.mjs reads) and console.log in
// <out>/<example>/.

import { execFile, execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, join, normalize, resolve, sep } from "node:path";
import { EXIT, UsageError, summaryMarkdown, summaryRow } from "./lib.mjs";
import { SAFARI_USAGE, pageScript, pageVerdict, parseSafariArgs, select3dExamples } from "./safari-lib.mjs";

const SAFARI = "/Applications/Safari.app";
const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
  ".wasm": "application/wasm",
  ".json": "application/json",
  ".css": "text/css",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".svg": "image/svg+xml",
  ".woff2": "font/woff2",
  ".ogg": "audio/ogg",
  ".wav": "audio/wav",
  ".glb": "model/gltf-binary",
  ".gltf": "model/gltf+json",
  ".bin": "application/octet-stream",
  ".ktx2": "image/ktx2",
};

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

function usage(message) {
  console.error(`${message}\n${SAFARI_USAGE}`);
  process.exit(EXIT.usage);
}

/** Serves the gallery, with the page script first in each HTML page, and takes the pages' reports. */
async function serve(root, cold, runs) {
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    if (req.method === "POST" && url.pathname === "/__report") {
      let body = "";
      for await (const chunk of req) body += chunk;
      let report;
      try {
        report = JSON.parse(body);
      } catch {
        res.writeHead(400).end();
        return;
      }
      const run = runs.get(report.run);
      run?.take(report);
      res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ leave: !run || run.done }));
      return;
    }
    const path = decodeURIComponent(url.pathname);
    const file = normalize(join(root, path.endsWith("/") ? path + "index.html" : path));
    if (file !== root && !file.startsWith(root + sep)) {
      res.writeHead(403).end();
      return;
    }
    try {
      let body = await readFile(file);
      const type = MIME[extname(file)] ?? "application/octet-stream";
      if (extname(file) === ".html") {
        const run = url.searchParams.get("safari-run") ?? "";
        const script = `<script>${pageScript({ run, cold })}</script>`;
        body = Buffer.from(String(body).replace(/<head>/i, (head) => head + script));
      }
      res.writeHead(200, { "content-type": type, "cache-control": "no-store" }).end(body);
    } catch {
      res.writeHead(404).end("not found");
    }
  });
  await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
  return server;
}

function safariVersion() {
  try {
    return execFileSync("plutil", ["-extract", "CFBundleShortVersionString", "raw", join(SAFARI, "Contents", "Info.plist")], { encoding: "utf8" }).trim();
  } catch {
    return "?";
  }
}

async function checkPage(entry, base, runs, args) {
  const id = `${entry.example}-${Date.now()}`;
  const samples = [];
  const events = [];
  const opened = Date.now();
  const seconds = () => (Date.now() - opened) / 1000;
  const run = {
    done: false,
    backend: null,
    ua: null,
    take(report) {
      // The final poll sends the page away. Keep the report's counts and
      // picture tied to the sample the verdict used.
      if (run.done) return;
      samples.push({
        at: seconds(), counts: report.counts, gallery: report.gallery, visible: report.visible,
        canvas: report.canvas, picture: report.picture,
      });
      events.push(...(report.events ?? []));
      run.backend = report.backend ?? run.backend;
      run.ua = report.ua ?? run.ua;
    },
  };
  runs.set(id, run);
  execFile("open", ["-a", SAFARI, `${base}${entry.example}/?safari-run=${encodeURIComponent(id)}`]);
  let verdict;
  for (;;) {
    await sleep(1000);
    verdict = pageVerdict(samples, events, seconds(), args);
    if (verdict.status !== "wait") break;
  }
  run.done = true;
  // Let the page take its answer and go blank before the next one opens.
  await sleep(2500);
  runs.delete(id);
  return { verdict, samples, events, run };
}

async function main() {
  let args;
  let examples;
  let gallery;
  try {
    args = parseSafariArgs(process.argv.slice(2));
    try {
      gallery = JSON.parse(await readFile(join(args.dir, "gallery.json"), "utf8"));
    } catch {
      usage(`${resolve(args.dir)}/gallery.json not found: build the gallery first (node web/gallery/build.mjs)`);
    }
    examples = select3dExamples(gallery, args.only);
  } catch (e) {
    if (e instanceof UsageError) usage(e.message);
    throw e;
  }
  if (process.platform !== "darwin" || !existsSync(SAFARI)) {
    console.log(`UNSUPPORTED: real Safari runs only on macOS (${SAFARI} not found on ${process.platform})`);
    process.exitCode = args.allowUnsupported ? EXIT.pass : EXIT.unsupported;
    return;
  }
  if (examples.length === 0) usage(`no 3D example in ${resolve(args.dir)}/gallery.json`);
  await mkdir(args.out, { recursive: true });
  const runs = new Map();
  const server = await serve(resolve(args.dir), args.cold, runs);
  const base = `http://localhost:${server.address().port}/`;
  const browser = `Safari ${safariVersion()}`;
  console.log(`${browser}, ${process.platform}-${process.arch}; ${examples.length} page(s), ${args.cold ? "cold shader cache (nudged per load)" : "warm"}`);
  const rows = [];
  let worst = EXIT.pass;
  try {
    for (const entry of examples) {
      const dir = join(args.out, entry.example);
      await mkdir(dir, { recursive: true });
      for (const file of ["report.json", "console.log"]) await rm(join(dir, file), { force: true });
      const { verdict, samples, events, run } = await checkPage(entry, base, runs, args);
      const status = verdict.status === "pass" ? EXIT.pass : EXIT.app;
      const last = samples.at(-1);
      const report = {
        fixture: `safari/${entry.example}`,
        case: args.cold ? "ok" : "warm",
        browser,
        requestedBrowser: "safari",
        requestedBackend: "auto",
        backend: run.backend ?? undefined,
        platform: `${process.platform}-${process.arch}`,
        userAgent: run.ua,
        ref: gallery.ref,
        cold: args.cold,
        runningAtSeconds: verdict.runningAt ?? null,
        counts: last?.counts ?? null,
        canvas: last?.canvas ?? false,
        picture: last?.picture ?? null,
        outcome: { status, kind: verdict.kind, message: verdict.message },
        events,
      };
      await writeFile(join(dir, "report.json"), JSON.stringify(report, null, 2) + "\n");
      await writeFile(join(dir, "console.log"), events.map((e) => `[${(e.t / 1000).toFixed(1)}s ${e.kind}] ${e.text}`).join("\n") + "\n");
      console.log(`${status === EXIT.pass ? "PASS" : "FAIL"} ${entry.example} (${verdict.kind}): ${verdict.message}`);
      if (status !== EXIT.pass) worst = EXIT.app;
      rows.push(summaryRow(report));
    }
    console.log(`\n${summaryMarkdown(rows)}`);
    process.exitCode = worst;
  } finally {
    server.close();
  }
}

main();
