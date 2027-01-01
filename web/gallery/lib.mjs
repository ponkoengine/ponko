// The parts of the web gallery that need no build and no browser: reading
// examples.json, and writing the index page and one page per example.
// build.mjs builds the examples and calls these; lib.test.mjs tests them
// (`node --test web/gallery`). See README.md.

import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** The project's URL from the text of `PROJECT_URL` (one https URL: host, owner, repository). */
export function parseProjectUrl(text) {
  const url = text.trim();
  if (!/^https:\/\/[^\s/]+(\/[^\s/]+)+$/.test(url)) {
    throw new Error(`PROJECT_URL must be one https URL without a trailing slash, got ${JSON.stringify(url)}`);
  }
  return url;
}

/**
 * The gallery's address from the text of `GALLERY_URL`: one https URL of a
 * site's root, ending in a slash (where `wrangler pages deploy` publishes it,
 * README.md).
 */
export function parseGalleryUrl(text) {
  const url = text.trim();
  if (!/^https:\/\/[^\s/]+\/$/.test(url)) {
    throw new Error(`GALLERY_URL must be one https URL of a site's root, ending in a slash, got ${JSON.stringify(url)}`);
  }
  return url;
}

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

// The project's home, from PROJECT_URL (scripts/project-url.py moves it).
export const REPO = parseProjectUrl(readFileSync(join(ROOT, "PROJECT_URL"), "utf8"));
// Where the release publishes the gallery (Cloudflare Pages, README.md); the
// release notes link here. scripts/release-check.py reads the same file.
export const GALLERY_URL = parseGalleryUrl(readFileSync(join(ROOT, "GALLERY_URL"), "utf8"));
export const KINDS = { "2d": "2D", "3d": "3D" };
export const WEBGPU = ["optional", "required"];

const KEYS = ["example", "title", "kind", "features", "webgpu", "shows", "controls", "moves", "keys"];
// The keys a `keys` list may press: KeyboardEvent.code values the examples read.
export const KEY_CODE = /^(Key[A-Z]|Digit[0-9]|Arrow(Up|Down|Left|Right)|F([1-9]|1[0-2])|Space|Enter|Escape|Tab|Period|ShiftLeft)$/;
const REQUIRED = ["example", "title", "kind", "webgpu", "shows", "controls"];

export class ManifestError extends Error {}

/**
 * Parses examples.json: an array with one object per example, in the order
 * of the index page. Every field but `features`, `moves` and `keys` is required; unknown fields,
 * duplicates and bad values are refused with the example's name.
 */
export function parseManifest(text) {
  let entries;
  try {
    entries = JSON.parse(text);
  } catch (e) {
    throw new ManifestError(`examples.json is not JSON: ${e.message}`);
  }
  if (!Array.isArray(entries)) throw new ManifestError("examples.json must be an array of examples");
  const seen = new Set();
  return entries.map((entry, i) => {
    const name = entry?.example ?? `entry ${i + 1}`;
    const fail = (message) => {
      throw new ManifestError(`examples.json: ${name}: ${message}`);
    };
    if (typeof entry !== "object" || entry === null || Array.isArray(entry)) fail("must be an object");
    for (const key of Object.keys(entry)) {
      if (!KEYS.includes(key)) fail(`unknown field "${key}" (known: ${KEYS.join(", ")})`);
    }
    for (const key of REQUIRED) {
      if (typeof entry[key] !== "string" || !entry[key].trim()) fail(`needs a "${key}" (text)`);
    }
    if (!/^[a-z0-9_]+$/.test(entry.example)) fail("the example name may only hold a-z, 0-9 and _");
    if (seen.has(entry.example)) fail("is listed twice");
    seen.add(entry.example);
    if (!(entry.kind in KINDS)) fail(`"kind" must be one of ${Object.keys(KINDS).join(", ")}`);
    if (!WEBGPU.includes(entry.webgpu)) fail(`"webgpu" must be one of ${WEBGPU.join(", ")}`);
    if (entry.moves !== undefined && (typeof entry.moves !== "string" || !entry.moves.trim())) {
      fail('"moves" must say what moves by itself (text)');
    }
    if (entry.keys !== undefined && (!Array.isArray(entry.keys) || !entry.keys.length || !entry.keys.every((k) => KEY_CODE.test(k)))) {
      fail('"keys" must be a list of key codes such as "Space", "KeyW" or "ArrowLeft"');
    }
    const features = entry.features ?? [];
    if (!Array.isArray(features) || !features.every((f) => typeof f === "string" && /^[\w-]+$/.test(f))) {
      fail('"features" must be a list of Cargo feature names');
    }
    return { ...entry, features };
  });
}

/**
 * The `required-features` of every `[[example]]` in a Cargo.toml, by name
 * (examples without the key are absent). Enough TOML for the root manifest.
 */
export function requiredFeatures(cargoToml) {
  const found = {};
  for (const block of cargoToml.split(/^\[\[example\]\]\s*$/m).slice(1)) {
    const body = block.split(/^\[/m)[0];
    const name = /^name\s*=\s*"([^"]+)"/m.exec(body)?.[1];
    const features = /^required-features\s*=\s*\[([^\]]*)\]/m.exec(body)?.[1];
    if (name && features !== undefined) {
      found[name] = [...features.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
    }
  }
  return found;
}

/** The version a ref names (`v0.2.0` -> `0.2.0`), or null for a branch or commit. */
export function versionOf(ref) {
  const match = /^v(\d+\.\d+\.\d+(?:-[\w.]+)?)$/.exec(ref);
  return match ? match[1] : null;
}

/** The example's source on GitHub at `ref`: a file (`examples/x.rs`) or a folder (`examples/x/`). */
export function sourceUrl(path, ref, repo = REPO) {
  const folder = path.endsWith("/");
  return `${repo}/${folder ? "tree" : "blob"}/${encodeURIComponent(ref)}/${folder ? path.slice(0, -1) : path}`;
}

/** The command that runs the example on the desktop. */
export function runCommand(entry) {
  const features = entry.features.length ? ` --features ${entry.features.join(",")}` : "";
  return `cargo run --release --example ${entry.example}${features}`;
}

export function escapeHtml(text) {
  return String(text).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
}

/** The badge text for an example's WebGPU needs. */
export function webgpuLabel(entry) {
  return entry.webgpu === "required" ? "Needs WebGPU" : "WebGPU or WebGL2";
}

// The project's site: the brand in the header leads there.
const SITE = "https://ponko.dev/";

const HERE = dirname(fileURLToPath(import.meta.url));

/**
 * A gallery file's name with a stamp of its contents (`gallery.css?v=1a2b3c4d`).
 * Browsers may keep a stylesheet or script for hours; a changed file gets a
 * new address, so a page never meets an old copy of it.
 */
export function stamped(file) {
  return `${file}?v=${createHash("sha256").update(readFileSync(join(HERE, file))).digest("hex").slice(0, 8)}`;
}

/** The start of a page. `base` is the way to the gallery's root: "" or "../". */
function head(title, description, base, attrs = "") {
  return `<!doctype html>
<html lang="en"${attrs}>
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${escapeHtml(title)}</title>
  <meta name="description" content="${escapeHtml(description)}">
  <link rel="icon" href="${base}favicon.svg" type="image/svg+xml">
  <link rel="preload" href="${base}fonts/jost-latin-400-normal.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="stylesheet" href="${base}${stamped("gallery.css")}">
  <script src="${base}${stamped("theme.js")}"></script>
</head>`;
}

/** The bar across the top of every page. */
function topBar(base, site) {
  return `  <header class="top">
    <div class="wrap top-row">
      <a class="brand" href="${SITE}" aria-label="Ponko home"><img src="${base}ponko-face.svg" width="36" height="28" alt=""><span>Ponko</span></a>
      <a class="here" href="${base || "./"}">Examples</a>
      <nav aria-label="Ponko">
        <a href="${SITE}guide/">Guide</a>
        <a href="${escapeHtml(site.repo ?? REPO)}">GitHub</a>
        <button id="theme" type="button" aria-label="Switch between the light and dark theme">
          <svg viewBox="0 0 20 20" width="18" height="18" aria-hidden="true"><circle cx="10" cy="10" r="7" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M10 3a7 7 0 0 1 0 14z" fill="currentColor"/></svg>
        </button>
      </nav>
    </div>
  </header>`;
}

/** The line at the bottom: what the examples were built from, and the ways out. */
function footer(site) {
  const repo = site.repo ?? REPO;
  const tree = `${repo}/tree/${encodeURIComponent(site.ref)}/examples`;
  return `  <footer class="foot">
    <div class="wrap">
      <span>Built from <a class="out" href="${escapeHtml(tree)}">${escapeHtml(site.version ? `Ponko ${site.version}` : site.ref)}</a></span>
      <a href="${SITE}">ponko.dev</a>
      <a href="${SITE}guide/">Guide</a>
      <a href="${SITE}guide/web.html">Your game on the web</a>
      <a href="${escapeHtml(repo)}">GitHub</a>
      <a href="${escapeHtml(repo)}/discussions">Discussions</a>
    </div>
  </footer>`;
}

function label(site) {
  return site.version ? `Ponko ${site.version}` : `Ponko (${site.ref})`;
}

/** "23.2 MB" for a file's size in bytes. */
export function megabytes(bytes) {
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/**
 * One example's page: its name, the demo in a window (the game draws into
 * `<canvas id="ponko">`), what it shows, its controls, the command that runs
 * it on the desktop and its source at `site.ref`. `play.js` checks for WebGPU
 * and starts the game. `entry.picture` puts the example's picture
 * (`thumbs/<example>.jpg`) behind the loading bar, `entry.bytes` (the size
 * of its `game_bg.wasm`) lets the bar measure the download, and `near.prev`
 * and `near.next` are the examples the foot of the page leads to.
 */
export function renderPage(entry, site, near = {}) {
  const source = sourceUrl(entry.source, site.ref, site.repo);
  let attrs = ` data-example="${escapeHtml(entry.example)}" data-webgpu="${entry.webgpu}"`;
  if (entry.bytes) attrs += ` data-bytes="${Number(entry.bytes)}"`;
  const poster = entry.picture ? ` style="--poster: url(../thumbs/${entry.example}.jpg)"` : "";
  const step = (to, word, rel) =>
    to ? `<a href="../${to.example}/" rel="${rel}">${word}<b>${escapeHtml(to.title)}</b></a>` : "";
  const pager =
    near.prev || near.next
      ? `\n    <nav class="pager" aria-label="More examples">${step(near.prev, "Previous", "prev")}${step(near.next, "Next", "next")}</nav>`
      : "";
  return `${head(`${entry.title} · ${label(site)} examples`, entry.shows, "../", attrs)}
<body class="example">
${topBar("../", site)}
  <main class="wrap">
    <a class="back" href="../">← All examples</a>
    <div class="title">
      <h1>${escapeHtml(entry.title)}</h1>
      <span class="tag">${KINDS[entry.kind]}</span>
      <span class="tag webgpu-${entry.webgpu}">${webgpuLabel(entry)}</span>
    </div>
    <div class="window">
      <div class="bar">
        <span>${escapeHtml(entry.example)}</span>
        <button id="fill" type="button" title="Give the game the whole browser window (again to go back)">Fill window</button>
      </div>
      <div class="stage">
        <canvas id="ponko" tabindex="0"></canvas>
        <div id="status" role="status"${poster}><span>Loading</span><span class="meter busy"><i></i></span><small></small></div>
      </div>
    </div>
    <p id="backend-note" class="note" hidden></p>
    <div class="about">
      <div>
        <p class="shows">${escapeHtml(entry.shows)}</p>
        <h2>Controls</h2>
        <p class="controls">${escapeHtml(entry.controls)}</p>
      </div>
      <div>
        <h2>Run it on your computer</h2>
        <pre class="cmd"><code>${escapeHtml(runCommand(entry))}</code></pre>
        <a class="source out" href="${escapeHtml(source)}">Source on GitHub</a>
      </div>
    </div>${pager}
  </main>
${footer(site)}
  <script type="module" src="../${stamped("play.js")}"></script>
</body>
</html>
`;
}

/**
 * The gallery's front page: every example, grouped by kind, in manifest
 * order, with its picture (`entry.picture`) or, without one, its name on a
 * dark tile.
 */
export function renderIndex(entries, site) {
  const groups = Object.entries(KINDS)
    .map(([kind, name]) => {
      const group = entries.filter((e) => e.kind === kind);
      const cards = group
        .map((e) => {
          const shot = e.picture
            ? `<img class="shot" src="thumbs/${e.example}.jpg" alt="" width="640" height="400" loading="lazy" decoding="async">`
            : `<span class="shot">${escapeHtml(e.example)}</span>`;
          const needs = e.webgpu === "required" ? '<span class="tag">needs WebGPU</span>' : "";
          return `      <li><a class="play" href="${e.example}/" title="${escapeHtml(e.shows)}">
        ${shot}
        <b><span>${escapeHtml(e.title)}</span>${needs}</b>
      </a></li>`;
        })
        .join("\n");
      const count = `${group.length} example${group.length === 1 ? "" : "s"}`;
      return cards ? `    <h2>${name} <span class="tag">${count}</span></h2>\n    <ul class="plays">\n${cards}\n    </ul>` : "";
    })
    .filter(Boolean)
    .join("\n");
  const lead = "The engine's examples, running in your browser.";
  return `${head(`${label(site)} examples in the browser`, lead, "")}
<body class="index">
${topBar("", site)}
  <main class="wrap">
    <h1>Examples</h1>
    <p class="lead">${lead}</p>
${groups}
  </main>
${footer(site)}
</body>
</html>
`;
}
