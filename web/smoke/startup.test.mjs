// Exercise the shipped page's startup UI even on machines without a browser.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const template = readFileSync(new URL("../index.html", import.meta.url), "utf8");
const script = template.split('<script type="module">')[1].split("</script>")[0];

async function startPage(init = async () => {}) {
  const status = { textContent: "Loading…", remove() { this.removed = true; } };
  const canvas = { focus() { this.focused = true; } };
  const listeners = {};
  let callback;
  await runInNewContext(`(async () => {${script.replace(/^\s*import .*;$/m, "")}})()`, {
    init,
    game: { onPonkoStartup: (handler) => { callback = handler; } },
    document: { getElementById: (id) => ({ status, ponko: canvas })[id] },
    window: { addEventListener: (name, handler) => { listeners[name] = handler; } },
    console: { error() {} },
  });
  // The page fetches the wasm before it subscribes.
  await new Promise(setImmediate);
  const reject = (reason) => listeners.unhandledrejection({ reason });
  return { status, canvas, reject, report: callback };
}

test("wasm initialization leaves the page loading until engine setup succeeds", async () => {
  const page = await startPage(async () => { throw new Error("Using exceptions for control flow"); });
  assert.equal(page.status.textContent, "Loading…");
  assert.equal(page.status.removed, undefined);
  assert.equal(page.canvas.focused, undefined);
  page.report(null);
  assert.equal(page.status.removed, true);
  assert.equal(page.canvas.focused, true);
});

for (const [kind, message] of [
  ["Unsupported", "No usable WebGPU or WebGL2 context"],
  ["Unsupported", "The WebGL2 context was lost during startup"],
  ["NotFound", "crab.png was not fetched"],
]) {
  test(`the template displays the startup error: ${message}`, async () => {
    const page = await startPage();
    page.report({ kind, message });
    assert.equal(page.status.className, "error");
    assert.equal(page.status.textContent, `Could not start the game: ${message}`);
    assert.equal(page.canvas.focused, undefined);
  });
}

// What the browsers say when game.js and game_bg.wasm come from two builds.
for (const error of [
  new TypeError("wasm.wasm_bindgen__closure__destroy__h1f0c is not a function"),
  new TypeError('WebAssembly.instantiate(): Import #0 "./game_bg.js" "__wbg_log_1": function import requires a callable'),
  Object.assign(new Error("import object field '__wbg_log_1' is not a Function"), { name: "LinkError" }),
]) {
  test(`files of two versions are named as the reason: ${error.message}`, async () => {
    const thrown = await startPage(async () => { throw error; });
    const rejected = await startPage();
    rejected.reject(error);
    for (const { status } of [thrown, rejected]) {
      assert.equal(status.className, "error");
      assert.match(status.textContent, /^Could not start the game: its files are from two different versions. Reload the page/);
    }
  });
}

test("a promise that fails while the game loads is shown, until the game starts after all", async () => {
  const page = await startPage();
  page.reject(new Error("no such thing"));
  assert.equal(page.status.textContent, "Could not start the game: no such thing");
  page.report(null);
  assert.equal(page.status.removed, true);
});

test("a promise that fails while the game runs doesn't end it", async () => {
  const page = await startPage();
  page.report(null);
  page.reject(new TypeError("fullscreen refused"));
  assert.notEqual(page.status.className, "error");
});
