#!/usr/bin/env python3
"""Runs every Rust example natively, the way a newcomer would, and checks it.

    examples-native.py [--only a,b] [--batch 3d] [--offscreen] [--no-window] [--keep]
                       [--out target/examples-native] [--list]
    examples-native.py selftest

Each example is built with the features its README line names (its
`required-features` in Cargo.toml), one `cargo build` per feature set, in the
dev profile (which honors `PONKO_CONTROL` without the `control-env` feature).
Then, by what the example is (the table EXAMPLES below):

- ``window`` (the default): a smoke run, ``PONKO_SMOKE=600``: setup and 600
  ticks headless, which must exit 0 and print the engine's "smoke run
  passed". Then, unless ``--no-window``, a run in a window through the
  control endpoint (``PONKO_CONTROL=1``, ``PONKO_INPUT_INJECTION=1``): a
  screenshot after 120 ticks, the example's documented keys pressed through
  an input scenario, a second screenshot a second after them, and its documented
  quit (Escape, else ``game.quit``). Both screenshots must not be blank, one
  flat color or nearly black (the thresholds of web/smoke/gallery-lib.mjs),
  and the process must exit 0. With ``--offscreen`` no window opens
  (``PONKO_OFFSCREEN=1``): the same run, drawn by the GPU into an image.
  That the pictures are right only a person can say: look at them.
- ``cli``: runs to its end with the given arguments (no window, or one it
  closes itself) and must exit 0.
- ``skip``: why it can't run here, printed in the summary.

Every run fails on a panic, a wgpu validation error or a flood of warnings
(more than WARN_FLOOD lines with ``WARN`` or ``warning``) in its output.

Results go to <out>/<example>/ (stderr.log, shot-1.png, shot-2.png) and a
table in <out>/summary.md. Exit code 0 when every example passed, 1 if any
failed, 3 for bad arguments. With ``--keep`` the example binaries stay;
otherwise each batch's binaries, the incremental cache and the engine builds of
earlier batches are deleted once it has run, so the whole run needs about 7 GB
of build output at a time.
"""

import argparse
import json
import os
import shutil
import socket
import struct
import subprocess
import sys
import time
import tomllib
import zlib
from pathlib import Path

# The checkout it runs in: the current folder when it is one (so a copy of the
# script can check another branch), else the one this file is in.
ROOT = Path.cwd() if (Path.cwd() / "examples" / "README.md").is_file() else Path(__file__).resolve().parent.parent
SMOKE_TICKS = 600
SHOT_TICK = 120
WARN_FLOOD = 20
START_TIMEOUT = 180  # seconds to the first frame: a dev build compiles shaders
RUN_TIMEOUT = 240

# What each example needs that the default (a window, its keys from its doc
# comment) doesn't give. keys: pressed in order, a few ticks each, while the
# window runs. start: pressed before the first picture, for a game that is
# paused on its title screen or empty until then. in_out: a command-line example that writes files where it
# runs runs in its output folder. pause: a key that pauses the simulation, pressed last (a
# paused game runs no scenario ticks), which must pause it; the endpoint
# then resumes it. peer: arguments for a second copy, started alongside
# without a window (a multiplayer example's other player). keys_at: the tick the keys start (10 by default). It quits with Escape when its code reads Key::Escape, else
# through the control endpoint's game.quit; "quit": "control" for those whose
# Escape pauses or opens a menu.
EXAMPLES = {
    "3d": {"keys": ["U", "U"], "pause": "Space"},
    "accessibility": {"keys": ["O"]},
    "action_map": {"mode": "cli"},
    "ai_guards": {"keys": []},
    "ants": {"keys": ["Num2", "Num1"], "pause": "Space"},
    # Sound only: its window stays empty (its doc comment says so).
    "audio3d": {"keys": [], "picture": False},
    "audio_mixer": {"keys": ["D", "U", "M", "U", "M"]},
    "bake_lighting": {"keys": []},
    "battle": {"keys": ["A", "D", "Tab", "Tab", "R"], "pause": "Space"},
    "boids": {"keys": ["Num2", "Num1"], "pause": "Space"},
    "bunnymark": {"keys": []},
    "bunnymark_ecs": {"keys": []},
    "aseprite": {"keys": ["C", "Space", "S", "Right", "Left"]},
    "builder": {"keys": ["C", "W", "E", "Z"]},
    "coin_dash": {"keys": ["Enter", "Right", "Up", "P", "P", "R"], "quit": "control"},
    "compute": {"keys": []},
    "console": {"keys": ["F8", "F8"]},
    "crowd": {"keys": []},
    "crowd_animals": {"keys": []},
    "ecs": {"keys": ["Num2", "Num1", "Mouse:Left"], "pause": "Space", "picture": False, "must_change": True},
    "inspector": {"keys": []},
    "ember_hop": {"keys": ["Enter", "Right", "Space", "X", "Escape", "Escape"], "quit": "control"},
    "ffi_bench": {"mode": "skip", "why": "a release-only benchmark (it says so and refuses a dev build); cpp/bench.cpp is its pair"},
    "fog": {"keys": ["D", "Up", "M", "M"]},
    "flow": {"keys": ["H", "H"], "pause": "Space"},
    # One crab on a dark floor, under 1% of the window: too little for the
    # picture check, which the window's changed share replaces.
    "gamepad": {"keys": ["Right", "Right", "Up", "Space"], "picture": False, "must_change": True},
    "headless": {"mode": "cli", "env": {"AGENTS": "10000", "TICKS": "60"}},
    "hotpatch": {"keys": []},
    "hdr_display": {"keys": []},
    "joints2d": {"keys": ["D", "D", "A", "R"]},
    "joystick": {"keys": [], "picture": False},  # prints readings to the terminal; its window stays empty
    "large_terrain": {"keys": ["Left", "W", "Q", "E", "S"]},
    "legions": {"keys": ["A", "H", "Num2", "Num1"], "pause": "Space"},
    "mods": {"keys": ["Num1", "Num2", "Num3", "Num3", "Enter"]},
    "level": {"keys": ["Right", "Space", "Left"]},
    "light_shafts": {"keys": ["Num2", "Num3", "Num0", "Num1", "T"]},
    "lights": {"keys": []},
    "lights2d": {"keys": ["L", "N", "N"]},
    # The host waits for its second player: a headless bot joins it.
    "lockstep": {"args": ["host", "17777"], "keys": ["Right", "Up", "Space"],
                 "peer": ["join", "127.0.0.1:17777", "--headless", "100000"]},
    # The server and two clients in one process; they write desync reports.
    "lockstep_server": {"mode": "cli", "args": ["demo"], "in_out": True},
    "meadow": {"keys": ["Num2", "T", "G", "Num1", "W"]},
    "mesh_levels": {"keys": []},
    "move_sprite": {"keys": []},
    "navmesh3d": {"mode": "cli"},
    "navmesh3d_bake": {"mode": "cli", "args": ["{out}/village.nav", "20"]},
    "net_arena": {"args": ["--bot"], "keys": []},
    "net_messages": {"mode": "cli"},
    "net_prediction": {"mode": "cli"},
    "net_replication": {"mode": "cli"},
    "net_webrtc": {"mode": "cli", "timeout": 120},
    "particles": {"keys": []},
    "particles2d": {"keys": []},
    "path_instances": {"keys": ["Num3", "Space", "Space", "Num1"]},
    "phone": {"keys": [], "env": {"PONKO_PHONE_CLIPBOARD": "0"}},
    "physics": {"keys": ["Space", "R"]},
    "physics3d": {"keys": ["W", "D", "Space", "S"], "quit": "control"},
    "planet": {"keys": ["Space"]},
    "post_volumes": {"keys": ["Space", "Space"]},
    "precipitation": {"keys": ["S", "Num3", "W", "V", "R"]},
    "prefabs": {"keys": []},
    "reflection_refresh": {"keys": ["Space", "Space"]},
    "ribbons": {"keys": []},
    "save_slots": {"keys": ["K", "L"]},
    "scene_compute": {"keys": []},
    "scene_viewer": {"mode": "skip", "why": "needs a scene file (SCENE=path under assets/); the repository has none, and without one it exits 2"},
    "shaders": {"keys": ["Left", "Right", "F"]},
    "shard_grove": {"keys": ["Enter", "W", "Q", "Space", "F", "P", "P"], "quit": "control"},
    "skeleton2d": {"keys": ["Left", "Right", "Space"]},
    "skinning": {"keys": []},
    "sky_kit": {"keys": ["Space", "C", "Q", "Space"]},
    "sound_rooms": {"keys": ["E", "C", "W"]},
    "split_screen": {"keys": ["Space", "W", "D", "Space"]},
    "sprite_effects": {"keys": []},
    "looks2d": {"keys": []},
    "sprites": {"keys": ["Right", "Down", "A"]},
    "stencil": {"keys": []},
    "streaming": {"keys": ["Left", "W", "Q", "E", "S"]},
    "strategy": {"keys": ["W", "Q", "Space"]},
    "styles": {"keys": ["Num1", "Num2", "Num3", "Num5", "T", "Num4"]},
    "stylized_sky": {"keys": ["Space", "A", "Space", "A"]},
    "tactics": {"keys": ["Space"]},
    "target_effect": {"keys": []},
    "terrain": {"keys": ["W", "Q", "Left", "U", "U"]},
    "tiles": {"keys": []},
    "tutorial_2d": {"start": "Enter", "keys": ["Right", "Space", "Left"], "quit": "control"},
    "small_adventure": {"keys": ["Enter", "W", "J"]},
    "tutorial_3d": {"keys": ["W", "Q", "Space"]},
    # The host waits for a friend, who joins it.
    "two_crabs": {"keys": ["Right", "Up"], "peer": ["join", "127.0.0.1"], "peer_env": {"PONKO_OFFSCREEN": "1"}},
    "ui": {"keys": []},
    "menus": {"keys": ["Enter", "Right", "Escape", "Down", "Enter"], "quit": "control"},
    "tunnel_walk": {"keys": ["Num1", "Num2", "Num3", "Num4", "Num5", "Num5"]},
    "ui_menu": {"keys": ["Tab", "Down", "Enter", "Escape"]},
    "ui_data": {"keys": ["Down", "B"]},
    "ui_cards": {"keys": ["Right", "Right", "Enter", "Up", "Enter"]},
    "ui_panel": {"keys": []},
    "ui_shop": {"keys": ["Tab", "Right", "Enter", "Escape"]},
    "ui_widgets": {"keys": ["Tab", "Down", "T", "T", "Escape"]},
    "ui_windows": {"keys": ["F6", "Enter", "Right", "Enter", "F2", "Escape", "F4", "F3"]},
    "vehicle": {"keys": ["W", "A", "Space", "R"]},
    # Without `video` (and a file) it shows how to run it: one line of text.
    "video_player": {"keys": [], "picture": False},
    "water": {"keys": ["W", "Q", "Num1", "Num3", "R", "Space"]},
    "web_lifecycle": {"mode": "skip", "why": "a browser fixture (web/smoke/lifecycle.mjs)"},
    "web_pixels": {"keys": []},
    "web_smoke": {"keys": []},
    "web_smoke_3d": {"keys": []},
    "web_spectrum": {"mode": "skip", "why": "a browser benchmark (web/smoke/spectrum.mjs)"},
    "web_threads": {"mode": "skip", "why": "a browser fixture (web/smoke/threads.mjs)"},
    "web_threads_warning": {"mode": "cli"},
    "web_video": {"mode": "skip", "why": "a browser fixture (web/smoke/video.mjs)"},
    "window": {"keys": ["Right", "Space", "W"], "picture": False},
}


def examples():
    """Every example: {name: required features (a sorted tuple)}."""
    with open(ROOT / "Cargo.toml", "rb") as f:
        cargo = tomllib.load(f)
    required = {e["name"]: tuple(sorted(e.get("required-features", []))) for e in cargo.get("example", [])}
    found = {}
    for entry in sorted((ROOT / "examples").iterdir()):
        if entry.suffix == ".rs":
            found[entry.stem] = required.get(entry.stem, ())
        elif (entry / "main.rs").is_file():
            found[entry.name] = required.get(entry.name, ())
    return found


def quits_on_escape(name):
    """Whether an example reads Escape (every one that does quits on it)."""
    path = ROOT / "examples" / name
    files = sorted(path.glob("*.rs")) if path.is_dir() else [path.with_suffix(".rs")]
    return any("Key::Escape" in f.read_text() for f in files)


def batches(found, only=None):
    """{features: [examples]}, the order of a run."""
    out = {}
    for name, features in found.items():
        if only and name not in only:
            continue
        out.setdefault(features, []).append(name)
    return dict(sorted(out.items(), key=lambda kv: (len(kv[0]), kv[0])))


# --- pictures ---------------------------------------------------------------


def decode_png(data):
    """(width, height, rows of RGB bytes) of an 8-bit RGB or RGBA PNG."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")
    pos, idat, header = 8, b"", None
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        kind = data[pos + 4 : pos + 8]
        body = data[pos + 8 : pos + 8 + length]
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
        pos += 12 + length
    width, height, depth, color = header[:4]
    if depth != 8 or color not in (2, 6):
        raise ValueError(f"unsupported PNG (depth {depth}, color type {color})")
    bpp = 4 if color == 6 else 3
    raw = zlib.decompress(idat)
    stride = width * bpp
    rows, prev = [], bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        kind = raw[start]
        line = bytearray(raw[start + 1 : start + 1 + stride])
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            b = prev[i]
            c = prev[i - bpp] if i >= bpp else 0
            if kind == 1:
                line[i] = (line[i] + a) & 255
            elif kind == 2:
                line[i] = (line[i] + b) & 255
            elif kind == 3:
                line[i] = (line[i] + (a + b) // 2) & 255
            elif kind == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(line) if bpp == 3 else bytes(v for i, v in enumerate(line) if i % 4 != 3))
        prev = line
    return width, height, rows


def picture_stats(width, height, rows):
    """web/smoke/canvas-lib.mjs's pixelStats: spread, colorful, brightLuma."""
    counts = {}
    for row in rows:
        for i in range(0, len(row), 3):
            key = row[i : i + 3]
            counts[key] = counts.get(key, 0) + 1
    pixels = width * height
    common = max(counts, key=counts.get)
    cr, cg, cb = common
    apart = colorful = 0
    luma = [0] * 256
    for key, count in counts.items():
        r, g, b = key
        if abs(r - cr) + abs(g - cg) + abs(b - cb) > 32:
            apart += count
            if max(r, g, b) - min(r, g, b) > 40:
                colorful += count
        luma[round(0.2126 * r + 0.7152 * g + 0.0722 * b)] += count
    seen, bright = 0, 0
    for y in range(255, -1, -1):
        seen += luma[y]
        if seen >= pixels / 100:
            bright = y
            break
    return {"spread": apart / pixels, "colorful": colorful / pixels, "brightLuma": bright / 255}


def picture_problem(stats):
    """web/smoke/gallery-lib.mjs's pictureProblem, the same thresholds."""
    if stats["spread"] < 0.04 and not stats["colorful"] >= 0.001:
        return f"almost one flat color ({stats['spread']:.1%} differs from the most common color)"
    if stats["brightLuma"] < 0.06:
        return f"nearly black (brightest 1% at luminance {stats['brightLuma']:.3f})"
    return None


def changed_fraction(a, b):
    """The share of pixels that differ by more than a little between two shots."""
    if a[0] != b[0] or a[1] != b[1]:
        return 1.0
    changed = 0
    for ra, rb in zip(a[2], b[2]):
        for i in range(0, len(ra), 3):
            if abs(ra[i] - rb[i]) + abs(ra[i + 1] - rb[i + 1]) + abs(ra[i + 2] - rb[i + 2]) > 24:
                changed += 1
    return changed / (a[0] * a[1])


# --- output -----------------------------------------------------------------


def log_problems(text):
    """A panic, a wgpu validation error or a flood of warnings in a log."""
    problems = []
    lines = text.splitlines()
    for line in lines:
        if "panicked at" in line:
            problems.append("panic: " + line.strip()[:200])
            break
    for line in lines:
        if "Validation Error" in line or "wgpu error" in line:
            problems.append("wgpu: " + line.strip()[:200])
            break
    warnings = [l for l in lines if "WARN" in l or "warning" in l.lower()]
    if len(warnings) > WARN_FLOOD:
        problems.append(f"{len(warnings)} warning lines (first: {warnings[0].strip()[:160]})")
    return problems


# --- the control endpoint ---------------------------------------------------


class Control:
    def __init__(self, registry):
        info = json.loads(registry.read_text())
        self.token = info["token"]
        self.sock = socket.create_connection(("127.0.0.1", info["port"]), timeout=60)
        self.file = self.sock.makefile("rb")
        self.next = 0

    def call(self, method, params=None):
        self.next += 1
        req = {"id": self.next, "token": self.token, "method": method, "params": params or {}}
        self.sock.sendall((json.dumps(req) + "\n").encode())
        line = self.file.readline()
        if not line:
            raise ConnectionError(f"{method}: the game closed the connection")
        reply = json.loads(line)
        if "error" in reply:
            raise RuntimeError(f"{method}: {reply['error']}")
        return reply["result"]

    def wait_tick(self, tick, proc, timeout):
        end = time.time() + timeout
        while time.time() < end:
            if proc.poll() is not None:
                raise RuntimeError(f"exited with {proc.returncode} before tick {tick}")
            now = self.call("info")["tick"]
            if now >= tick:
                return now
            time.sleep(0.1)
        raise TimeoutError(f"tick {tick} not reached in {timeout} s")

    def close(self):
        self.sock.close()


def scenario(keys, start=10, hold=6, gap=20):
    steps = []
    for i, key in enumerate(keys):
        at = start + i * gap
        # "Mouse:Left" holds a mouse button (where the pointer is), as long.
        if key.startswith("Mouse:"):
            press = {"type": "mouse", "button": key.split(":", 1)[1]}
            held = gap if key.endswith("Left") else hold
        else:
            press, held = {"type": "key", "key": key}, hold
        steps.append({"tick": at, **press, "down": True})
        steps.append({"tick": at + held, **press, "down": False})
    return {"version": 1, "id": "documented-keys", "steps": steps}


# --- runs -------------------------------------------------------------------


# Where cargo builds: CARGO_TARGET_DIR when set, as cargo reads it.
TARGET = Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target")


def binary(name):
    return TARGET / "debug" / "examples" / name


def fill(values, out):
    return [v.replace("{out}", str(out)) for v in values]


def environment(spec, out, **more):
    """An example's environment. Its saves go to its output folder, not among
    the player's own, and every run starts without any."""
    return dict(os.environ, PONKO_DATA_DIR=str(out.resolve() / "data"), **more, **spec.get("env", {}))


def run_cli(name, spec, out):
    env = environment(spec, out)
    args = fill(spec.get("args", []), out)
    log = out / "stderr.log"
    try:
        done = subprocess.run([binary(name), *args], cwd=out if spec.get("in_out") else ROOT, env=env,
                              capture_output=True, text=True, timeout=spec.get("timeout", RUN_TIMEOUT))
    except subprocess.TimeoutExpired:
        return [f"still running after {spec.get('timeout', RUN_TIMEOUT)} s"]
    log.write_text(done.stdout + "\n--- stderr ---\n" + done.stderr)
    problems = log_problems(done.stdout + done.stderr)
    if done.returncode != 0:
        problems.insert(0, f"exit code {done.returncode}: {done.stderr.strip().splitlines()[-1:] }")
    return problems


def run_smoke(name, spec, out):
    env = environment(spec, out, PONKO_SMOKE=str(SMOKE_TICKS))
    args = fill(spec.get("args", []), out)
    try:
        done = subprocess.run([binary(name), *args], cwd=ROOT, env=env, capture_output=True, text=True,
                              timeout=RUN_TIMEOUT)
    except subprocess.TimeoutExpired:
        return [f"smoke run still going after {RUN_TIMEOUT} s"]
    (out / "smoke.log").write_text(done.stdout + "\n--- stderr ---\n" + done.stderr)
    problems = [f"smoke: {p}" for p in log_problems(done.stdout + done.stderr)]
    if done.returncode != 0:
        problems.insert(0, f"smoke: exit code {done.returncode}: {done.stderr.strip().splitlines()[-1:]}")
    elif "smoke run passed" not in done.stderr:
        problems.append("smoke: no 'smoke run passed' (does it call Game::run?)")
    return problems


def take_shot(control, out, label):
    result = control.call("screenshot", {"max_size": 640})
    target = out / f"{label}.png"
    shutil.move(result["path"], target)
    return decode_png(target.read_bytes())


def run_window(name, spec, out, offscreen=False):
    instances = out / "instances"
    shutil.rmtree(instances, ignore_errors=True)
    instances.mkdir(parents=True)
    env = environment(spec, out, PONKO_CONTROL="1", PONKO_INPUT_INJECTION="1", PONKO_INSTANCES_DIR=str(instances))
    if offscreen:
        env["PONKO_OFFSCREEN"] = "1"
    args = fill(spec.get("args", []), out)
    log = open(out / "stderr.log", "w")
    proc = subprocess.Popen([binary(name), *args], cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT)
    peer = None
    if spec.get("peer"):
        time.sleep(1)
        peer_log = open(out / "peer.log", "w")
        peer = subprocess.Popen([binary(name), *spec["peer"]], cwd=ROOT,
                                env=dict(env, PONKO_CONTROL="0", **spec.get("peer_env", {})), stdout=peer_log, stderr=subprocess.STDOUT)
    problems, notes, control = [], [], None
    try:
        end = time.time() + START_TIMEOUT
        while not any(instances.glob("*.json")):
            if proc.poll() is not None:
                raise RuntimeError(f"exited with {proc.returncode} before opening its control endpoint")
            if time.time() > end:
                raise TimeoutError(f"no control endpoint in {START_TIMEOUT} s")
            time.sleep(0.2)
        time.sleep(0.2)
        control = Control(next(instances.glob("*.json")))
        if spec.get("start"):
            # Steps run the scenario in a paused game too.
            control.call("input.scenario.load", {"scenario": scenario([spec["start"]], start=5)})
            control.call("sim.step", {"ticks": 40})
            control.call("sim.resume")
        control.wait_tick(SHOT_TICK, proc, START_TIMEOUT)
        first = take_shot(control, out, "shot-1")
        keys = spec.get("keys", [])
        if keys:
            # keys_at: a later start, for an example whose input makes
            # something that doesn't last until the second screenshot.
            control.call("input.scenario.load", {"scenario": scenario(keys, start=spec.get("keys_at", 10))})
        # The smoke run has already run 600 ticks headless; in the window the
        # second shot waits until a second after the keys (a loaded machine
        # draws a dev build's 3D scenes at a few frames a second).
        # Counted from here: without a window a light game runs many times
        # faster than the clock, also while the first picture was read.
        now = control.call("info")["tick"]
        control.wait_tick(now + max(120, spec.get("keys_at", 10) + 20 * len(keys) + 60), proc, RUN_TIMEOUT)
        if keys:
            status = control.call("input.scenario.status")
            if status and status.get("status") not in ("passed", "finished"):
                problems.append(f"input scenario: {status.get('status')}")
        second = take_shot(control, out, "shot-2")
        if spec.get("pause"):
            control.call("input.scenario.load", {"scenario": scenario([spec["pause"]], start=1)})
            end = time.time() + 15
            while not control.call("info")["paused"] and time.time() < end:
                time.sleep(0.1)
            if control.call("info")["paused"]:
                control.call("sim.resume")
            else:
                problems.append(f"{spec['pause']} didn't pause the simulation")
        if spec.get("picture", True):
            for label, shot in (("shot-1", first), ("shot-2", second)):
                problem = picture_problem(picture_stats(*shot))
                if problem:
                    problems.append(f"{label}: {problem}")
        changed = changed_fraction(first, second)
        notes.append(f"changed {changed:.1%} between the shots")
        if spec.get("must_change") and changed == 0.0:
            problems.append("its keys changed nothing on screen")
        if spec.get("quit", "escape" if quits_on_escape(name) else "control") == "escape":
            control.call("input.scenario.load", {"scenario": scenario(["Escape"], start=1)})
        else:
            control.call("game.quit")
    except Exception as e:  # noqa: BLE001 - every failure is a finding
        problems.append(f"{type(e).__name__}: {e}")
        if control and proc.poll() is None:
            try:
                control.call("game.quit")
            except Exception:  # noqa: BLE001 - it is killed below if it stays
                pass
    finally:
        if control:
            try:
                control.close()
            except OSError:
                pass
        try:
            code = proc.wait(timeout=60)
            if code != 0:
                problems.append(f"exit code {code}")
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
            problems.append("didn't exit within 60 s of its quit")
        log.close()
        if peer:
            peer.kill()
            peer.wait()
    problems += log_problems((out / "stderr.log").read_text(errors="replace"))
    return problems, notes


def build(features, names):
    cmd = ["cargo", "build", "-p", "ponko"]
    for name in names:
        cmd += ["--example", name]
    if features:
        cmd += ["--features", ",".join(features)]
    print("$", " ".join(cmd), flush=True)
    done = subprocess.run(cmd, cwd=ROOT)
    return done.returncode == 0, " ".join(cmd)


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--only", help="comma-separated examples")
    parser.add_argument("--batch", help="only the batch with these features (comma-separated; '-' for none)")
    parser.add_argument("--no-window", action="store_true", help="smoke and command-line runs only")
    parser.add_argument("--offscreen", action="store_true", help="draw the window runs without opening windows")
    parser.add_argument("--no-build", action="store_true", help="use the binaries already built")
    parser.add_argument("--keep", action="store_true", help="keep the example binaries after each batch")
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--out", default=str(TARGET / "examples-native"))
    if argv[:1] == ["selftest"]:
        return selftest()
    args = parser.parse_args(argv)
    found = examples()
    unknown = sorted(set(found) - set(EXAMPLES))
    if unknown:
        print(f"examples-native: no entry in EXAMPLES for {', '.join(unknown)}; add one", file=sys.stderr)
        return 3
    only = set(args.only.split(",")) if args.only else None
    if only and only - set(found):
        print(f"examples-native: no example {', '.join(sorted(only - set(found)))}", file=sys.stderr)
        return 3
    groups = batches(found, only)
    if args.batch:
        want = () if args.batch == "-" else tuple(sorted(args.batch.split(",")))
        groups = {k: v for k, v in groups.items() if k == want}
    if args.list:
        for features, names in groups.items():
            print(f"{','.join(features) or '-'}: " + " ".join(f"{n}({EXAMPLES[n].get('mode', 'window')})" for n in names))
        return 0
    out_root = Path(args.out)
    out_root.mkdir(parents=True, exist_ok=True)
    rows, failed = [], 0
    for features, names in groups.items():
        batch_started = time.time()
        runnable = [n for n in names if EXAMPLES[n].get("mode") != "skip"]
        built, command = (True, "") if args.no_build or not runnable else build(features, runnable)
        for name in names:
            spec = EXAMPLES[name]
            mode = spec.get("mode", "window")
            out = out_root / name
            shutil.rmtree(out, ignore_errors=True)
            out.mkdir(parents=True)
            notes = []
            if mode == "skip":
                rows.append((name, features, "skip", spec["why"]))
                continue
            if not built:
                problems = [f"build failed: {command}"]
            elif mode == "cli":
                problems = run_cli(name, spec, out)
            else:
                problems = run_smoke(name, spec, out)
                if not args.no_window:
                    more, notes = run_window(name, spec, out, args.offscreen)
                    problems += more
            verdict = "FAIL" if problems else "pass"
            failed += bool(problems)
            detail = "; ".join(problems + notes)
            rows.append((name, features, verdict, detail))
            print(f"{verdict} {name}: {detail}", flush=True)
        if not args.keep:
            # Each feature set rebuilds the engine: its incremental cache is
            # gigabytes no later batch uses.
            shutil.rmtree(TARGET / "debug" / "incremental", ignore_errors=True)
            # The engine built with an earlier batch's features (cargo's
            # build-dir layout, one folder per build of the crate).
            for old in (TARGET / "debug" / "build" / "ponko").glob("*"):
                if old.is_dir() and old.stat().st_mtime < batch_started:
                    shutil.rmtree(old, ignore_errors=True)
            for name in names:
                for path in (TARGET / "debug" / "examples").glob(f"{name}*"):
                    if path.is_file():
                        path.unlink()
                    elif path.is_dir():
                        shutil.rmtree(path, ignore_errors=True)
    lines = ["| Example | Features | Result | Notes |", "|---|---|---|---|"]
    lines += [f"| {n} | {','.join(f) or '–'} | {v} | {d} |" for n, f, v, d in rows]
    (out_root / "summary.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))
    return 1 if failed else 0


def selftest():
    # A 2x1 RGB PNG, red and blue, with a Sub filter on its row.
    raw = b"\x01" + bytes([255, 0, 0, (0 - 255) & 255, 0, 255])
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 1, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
    w, h, rows = decode_png(png)
    assert (w, h, rows) == (2, 1, [bytes([255, 0, 0, 0, 0, 255])]), rows
    flat = (4, 4, [bytes([10, 10, 10] * 4)] * 4)
    assert picture_problem(picture_stats(*flat)), "a flat picture must fail"
    lit = (2, 1, rows)
    assert picture_problem(picture_stats(*lit)) is None, picture_stats(*lit)
    assert changed_fraction(lit, lit) == 0.0
    assert log_problems("thread 'main' panicked at src/x.rs:1:1:\nboom")[0].startswith("panic:")
    assert log_problems("ok\n" * 3) == []
    assert len(log_problems("WARN x\n" * (WARN_FLOOD + 1))) == 1
    steps = scenario(["Space", "A"])["steps"]
    assert [s["tick"] for s in steps] == [10, 16, 30, 36] and steps[1]["down"] is False
    click = scenario(["Mouse:Left"])["steps"]
    assert click[0] == {"tick": 10, "type": "mouse", "button": "Left", "down": True}, click
    missing = sorted(set(examples()) - set(EXAMPLES))
    assert not missing, f"examples without an entry: {missing}"
    stale = sorted(set(EXAMPLES) - set(examples()))
    assert not stale, f"entries without an example: {stale}"
    print("examples-native selftest: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
