// The checks of the C++ multiplayer runner, without a browser.
import assert from "node:assert/strict";
import { test } from "node:test";
import { check, parseArgs, report } from "./cpp-multiplayer.mjs";

const desktop = { player: 0, players: 2, sum: "17", others: 200, desync: false };
const page = { ...desktop, player: 1, udpError: "a browser can't: join with join_web" };

test("a game both saw alike passes, and what differs is named", () => {
  assert.deepEqual(check("lockstep", desktop, page), []);
  assert.match(check("lockstep", desktop, { ...page, sum: "18" })[0], /different inputs/);
  assert.match(check("lockstep", desktop, { ...page, udpError: "" })[0], /name the call/);
  assert.match(check("lockstep", null, page)[0], /desktop reported nothing/);
});

test("the server's crab and the page's event are both needed", () => {
  assert.deepEqual(check("replicate", { heard: true }, { steps: 60, x: 30 }), []);
  assert.match(check("replicate", { heard: true }, { steps: 60, x: 3 })[0], /server's crab/);
});

test("lobby members must hear and know each other", () => {
  const ends = [{ said: "hello from the page", member: 2 }, { said: "hello from the desktop", member: 1 }];
  assert.deepEqual(check("lobby", ...ends), []);
  assert.equal(check("lobby", ends[0], { ...ends[1], member: 0 }).length, 1);
});

test("a page that throws says what", () => {
  assert.deepEqual(check("throw", null, { status: "The game stopped: no such crab" }), []);
  assert.equal(check("throw", null, { status: "Loading" }).length, 1);
});

test("the last JSON line is the report", () => {
  assert.deepEqual(report(["hosting ws://x", '{"a":1}', '{"a":2}', "bye"]), { a: 2 });
  assert.equal(report(["nothing"]), null);
});

test("arguments", () => {
  assert.equal(parseArgs(["--only", "lobby"]).only, "lobby");
  assert.throws(() => parseArgs(["--only", "steam"]), /takes lockstep/);
  assert.throws(() => parseArgs(["--dir"]), /needs a value/);
});
