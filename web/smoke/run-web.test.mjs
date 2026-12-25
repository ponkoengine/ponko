// Tests for the browser-free parts of run-web.mjs: `node --test web/smoke`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { addressIn, parseArgs } from "./run-web.mjs";

test("the options say the browser, the threads and the game", () => {
  assert.equal(parseArgs([]).browser, "chromium");
  const options = parseArgs(["--browser", "webkit", "--threads", "--game", "/games/one"]);
  assert.deepEqual(
    [options.browser, options.threads, options.game, options.keep],
    ["webkit", true, "/games/one", false],
  );
  assert.throws(() => parseArgs(["--browser", "lynx"]), /no browser lynx/);
  assert.throws(() => parseArgs(["--browser"]), /needs a value/);
  assert.throws(() => parseArgs(["--fast"]), /unknown argument --fast/);
});

test("the address is found once the command says it", () => {
  assert.equal(addressIn("ponko: building"), null);
  assert.equal(addressIn("ponko: playing at http://localhost:8003 (Ctrl+C ends it)"), "http://localhost:8003");
});
