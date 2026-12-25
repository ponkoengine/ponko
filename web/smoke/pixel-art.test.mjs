// Tests for the browser-free parts of pixel-art.mjs: `node --test web/smoke`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { openedAs, unevenness, windows } from "./pixel-art.mjs";

/** Squares of these sizes, light and dark in turn. */
const line = (...sizes) => sizes.flatMap((size, i) => Array(size).fill(i % 2 ? 0 : 255));

test("squares of one size are even, whatever is cut off at the edges", () => {
  assert.equal(unevenness(line(3, 4, 4, 4, 2), 4), null);
  assert.equal(unevenness([20, ...line(3, 4, 4, 4, 2), 90], 4), null);
});

test("a larger square, a wrong size and a mixed color are found", () => {
  assert.match(unevenness(line(3, 4, 5, 4, 2), 4), /5 pixels large, not 4/);
  assert.match(unevenness(line(4, 4, 4, 4, 4), 3), /4 pixels large, not 3/);
  assert.match(unevenness([...line(4, 4), 127, ...line(4, 4)], 4), /neither dark nor light/);
  assert.match(unevenness(line(40, 40), 4), /only 2 squares/);
});

test("Chromium really has the density, and Safari only whole ones", () => {
  const window = { width: 1001, height: 701, density: 1.5 };
  assert.ok(openedAs("chromium", window).args.includes("--force-device-scale-factor=1.5"));
  assert.ok(windows("webkit").every(({ density }) => Number.isInteger(density)));
  assert.ok(windows("chromium").some(({ density }) => density === 1.25));
});
