#!/usr/bin/env python3
"""Build times and download sizes against their budgets.

    python3 scripts/budgets.py            # is the guide's table what budgets.json says?
    python3 scripts/budgets.py measure    # measure all of it on this machine (about ten minutes)
    python3 scripts/budgets.py measure --only rebuild,web
    python3 scripts/budgets.py measure --record "what changed since"

scripts/budgets.json holds the budgets and what was measured before. The game
measured is a new one from the 2D template, built against this checkout in
a folder of its own that is deleted afterwards. `--record` adds the numbers to
the file and writes the table in the guide (book/src/performance.md) again.
A number over its budget needs `--reason "..."` too, which the table shows.

Times depend on the machine: record only on the one the file names. They are
the time on the clock, so build nothing else meanwhile.
"""
from pathlib import Path
import argparse
import datetime
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
FILE = ROOT / "scripts" / "budgets.json"
CHAPTER = ROOT / "book" / "src" / "performance.md"
START, END = "<!-- budgets: written by scripts/budgets.py -->", "<!-- /budgets -->"
SHOWN = 4  # measurements side by side in the guide
MB = 1_000_000


def run(args, cwd, **env):
    done = subprocess.run(
        [str(a) for a in args], cwd=cwd, env={**os.environ, **env}, text=True, capture_output=True, errors="replace"
    )
    if done.returncode:
        sys.exit(f"{' '.join(map(str, args))} failed:\n{done.stdout[-2000:]}\n{done.stderr[-4000:]}")
    return done.stdout


class Game:
    """The game that is measured, made and built once."""

    def __init__(self, folder):
        self.dir = Path(folder) / "budget_game"
        self.env = {
            "CARGO_TARGET_DIR": str(Path(folder) / "target"),
            "CARGO_BUILD_BUILD_DIR": str(Path(folder) / "target"),
            "PONKO_CONFIG_DIR": str(Path(folder) / "config"),
            "PONKO_DATA_DIR": str(Path(folder) / "data"),
        }
        run(["cargo", "build", "-q", "-p", "ponko_cli", "--bin", "ponko"], ROOT)
        target = json.loads(run(["cargo", "metadata", "--no-deps", "--format-version", "1"], ROOT))["target_directory"]
        self.ponko = Path(target) / "debug" / ("ponko.exe" if os.name == "nt" else "ponko")
        run([self.ponko, "new", self.dir, "--path", ROOT], ROOT, **self.env)
        run(["cargo", "fetch", "-q"], self.dir, **self.env)

    def build(self):
        start = time.monotonic()
        run(["cargo", "build", "-q"], self.dir, **self.env)
        return time.monotonic() - start

    def first_build(self):
        return self.build()

    def rebuild(self):
        self.build()
        source = self.dir / "src" / "lib.rs"
        text = source.read_text()
        took = []
        for i in range(6):
            source.write_text(f"{text}\npub const BUDGET_EDIT: u32 = {i};\n")
            took.append(self.build())
        source.write_text(text)
        return statistics.median(took[1:])

    def package(self, name, *args):
        out = self.dir.parent / name
        run([self.ponko, "package", *args, "--no-smoke", "--out", out], self.dir, **self.env)
        return out

    def web(self):
        self.wasm = next(self.package("web", "--web", "--profile", "dist-web").rglob("*_bg.wasm"))
        return self.wasm.stat().st_size / MB

    def web_brotli(self):
        if not hasattr(self, "wasm"):
            self.web()
        packed = subprocess.run(["brotli", "-q", "11", "-c", str(self.wasm)], capture_output=True, check=True).stdout
        return len(packed) / MB

    def desktop(self):
        out = self.package("desktop", "--profile", "dist")
        programs = [f for f in out.rglob("*") if f.name in ("budget_game", "budget_game.exe") and f.is_file()]
        # Beside the program there may be its debug symbols, under its name.
        return min(f.stat().st_size for f in programs if "symbols" not in str(f.relative_to(out))) / MB

    def dependencies(self):
        tree = run(
            ["cargo", "tree", "-e", "normal,build", "--no-default-features", "--prefix", "none", "--format", "{p}"],
            self.dir,
            **self.env,
        )
        crates = {" ".join(line.split()[:2]) for line in tree.splitlines() if line.strip()}
        return len([c for c in crates if not c.startswith(("ponko", "budget_game"))])


def reload_time(_):
    out = run(["cargo", "run", "-q", "--release", "-p", "ponko_bench", "--bin", "reload"], ROOT)
    return float(re.search(r"median (\d+) ms", out)[1]) / 1000


HOW = {
    "first-build": Game.first_build,
    "rebuild": Game.rebuild,
    "reload": reload_time,
    "web": Game.web,
    "web-brotli": Game.web_brotli,
    "desktop": Game.desktop,
    "dependencies": Game.dependencies,
}


def show(value, unit):
    if value is None:
        return ""
    if not unit:
        return f"{value:g}"
    return f"{value:.0f} {unit}" if value >= 30 else f"{value:.1f} {unit}" if value >= 2 else f"{value:.2f} {unit}"


def over(data, values):
    return [m["id"] for m in data["measures"] if values.get(m["id"]) is not None and values[m["id"]] > m["budget"]]


def table(data):
    last = data["history"][-SHOWN:]
    lines = [
        "| | Budget | " + " | ".join(f"{h['date']} `{h['revision']}`" for h in last) + " |",
        "|---|---|" + "---|" * len(last),
    ]
    for m in data["measures"]:
        cells = []
        for h in last:
            value = h["values"].get(m["id"])
            text = show(value, m["unit"])
            cells.append(f"**{text}**" if value is not None and value > m["budget"] else text)
        lines.append(f"| {m['name']} | {show(m['budget'], m['unit'])} | " + " | ".join(cells) + " |")
    lines.append("")
    for h in last:
        reason = f" Over the budget: {h['reason']}" if h.get("reason") else ""
        lines.append(f"- {h['date']} (`{h['revision']}`): {h['note']}{reason}")
    return "\n".join(lines)


def with_table(data):
    text = CHAPTER.read_text()
    if text.count(START) != 1 or text.count(END) != 1:
        sys.exit(f"{CHAPTER.relative_to(ROOT)} needs one `{START}` and one `{END}`")
    before, rest = text.split(START)
    return f"{before}{START}\n\n{table(data)}\n\n{END}{rest.split(END)[1]}"


def check(data):
    problems = [f"{m['id']}: no way to measure it in HOW" for m in data["measures"] if m["id"] not in HOW]
    for h in data["history"]:
        if over(data, h["values"]) and not h.get("reason"):
            problems.append(f"{h['date']}: {', '.join(over(data, h['values']))} over the budget without a reason")
    if with_table(data) != CHAPTER.read_text():
        problems.append("the guide's table is another than budgets.json gives: python3 scripts/budgets.py --write")
    return problems


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", nargs="?", choices=["check", "measure"], default="check")
    parser.add_argument("--write", action="store_true", help="write the guide's table from budgets.json")
    parser.add_argument("--only", help="ids to measure, with commas")
    parser.add_argument("--record", metavar="NOTE", help="add the numbers to budgets.json")
    parser.add_argument("--reason", help="why a number may be over its budget")
    args = parser.parse_args()
    data = json.loads(FILE.read_text())
    if args.command == "check":
        if args.write:
            CHAPTER.write_text(with_table(data))
        problems = check(data)
        print("\n".join(problems) or f"{len(data['measures'])} budgets, as in the guide")
        sys.exit(bool(problems))

    ids = args.only.split(",") if args.only else [m["id"] for m in data["measures"]]
    if unknown := set(ids) - set(HOW):
        sys.exit(f"no such budget: {', '.join(sorted(unknown))}")
    if "web-brotli" in ids and not shutil.which("brotli"):
        sys.exit("web-brotli needs the `brotli` program")
    values = {}
    with tempfile.TemporaryDirectory(prefix="ponko-budgets-") as folder:
        game = Game(folder)
        for m in data["measures"]:
            if m["id"] not in ids:
                continue
            value = values[m["id"]] = round(HOW[m["id"]](game), 3)
            verdict = "OVER the budget of" if value > m["budget"] else "of"
            print(f"{m['name']}: {show(value, m['unit'])} {verdict} {show(m['budget'], m['unit'])}", flush=True)
    too_much = over(data, values)
    if args.record:
        if too_much and not args.reason:
            sys.exit(f"over the budget: {', '.join(too_much)}. Bring it down, or say why with --reason")
        entry = {
            "date": datetime.date.today().isoformat(),
            "revision": run(["git", "rev-parse", "--short=9", "HEAD"], ROOT).strip(),
            "note": args.record,
            "values": values,
        }
        if args.reason:
            entry["reason"] = args.reason
        data["history"].append(entry)
        FILE.write_text(json.dumps(data, indent=2) + "\n")
        CHAPTER.write_text(with_table(data))
        print(f"recorded in {FILE.relative_to(ROOT)} and the guide")
    sys.exit(bool(too_much and not args.reason))


if __name__ == "__main__":
    main()
