#!/usr/bin/env python3
"""Runs the examples in the docs of `ponko_render`, `ponko_reflect`, `ponko_audio`,
`ponko_input`, `ponko_text`, `ponko_ui`, `ponko_world`, `ponko_nav`
and `ponko_physics`.

They are written for whoever makes a game (`use ponko::prelude::*;`,
`ctx.gfx.create_mesh(..)`), but those are crates below the engine and can't
use it, so `cargo test --doc -p ponko_render` has nothing to run them with.
This script copies every Rust example into one scratch crate that depends on
`ponko`, and runs `cargo test --doc` there. A failure names the file and line
the example starts at: `ponko_render_three_crowd_rs_line_38` is
`crates/ponko_render/src/three/crowd.rs:38`.

Usage: scripts/check-render-docs.py [--features a,b] [filter]
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCES = [ROOT / "crates" / name / "src" for name in ("ponko_render", "ponko_reflect", "ponko_audio", "ponko_input", "ponko_text", "ponko_ui", "ponko_world", "ponko_nav", "ponko_physics")]
FEATURES = "3d,physics,physics3d,navmesh,video,compressed-textures,mesh-simplify"
DOC = re.compile(r"^\s*//[/!] ?(.*)$")
FENCE = re.compile(r"^\s*```(.*)$")
RUST = {"", "rust", "no_run", "should_panic", "compile_fail", "ignore"}


def examples(path):
    """Yields (line, info, code lines) of every Rust example in `path`."""
    start = info = None
    code = []
    for number, line in enumerate(path.read_text(encoding="utf-8").split("\n"), 1):
        doc = DOC.match(line)
        if doc is None:
            start = None
            continue
        fence = FENCE.match(doc.group(1))
        if fence is None:
            code.append(doc.group(1))
        elif start is None:
            start, info, code = number, fence.group(1).strip(), []
        else:
            if set(re.split(r"[,\s]+", info)) <= RUST:
                yield start, info, code
            start = None


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--features", default=FEATURES, help="features of ponko")
    parser.add_argument("filter", nargs="?", default="", help="run only the examples whose name has this")
    args = parser.parse_args()

    out = []
    count = 0
    for path in (path for source in SOURCES for path in sorted(source.rglob("*.rs"))):
        name = re.sub(r"\W", "_", path.relative_to(ROOT / "crates").as_posix().replace("/src/", "/", 1))
        for line, info, code in examples(path):
            docs = "".join(f"/// {text}\n" for text in [f"```{info}", *code, "```"])
            out.append(f"{docs}pub fn {name}_line_{line}() {{}}\n")
            count += 1
    crate = ROOT / "target" / "render-docs"
    (crate / "src").mkdir(parents=True, exist_ok=True)
    (crate / "src" / "lib.rs").write_text("\n".join(out), encoding="utf-8")
    features = ", ".join(f'"{f}"' for f in args.features.split(","))
    (crate / "Cargo.toml").write_text(
        "[package]\n"
        'name = "ponko_render_docs"\n'
        'version = "0.0.0"\n'
        'edition = "2024"\n\n'
        "[dependencies]\n"
        f'ponko = {{ path = "../..", features = [{features}] }}\n'
        'serde = { version = "1", features = ["derive"] }\n'
        'serde_json = "1"\n\n'
        "[workspace]\n\n"
        "[profile.dev]\n"
        'opt-level = 1\nlto = "off"\ndebug = "line-tables-only"\n',
        encoding="utf-8",
    )
    (crate / "Cargo.lock").write_bytes((ROOT / "Cargo.lock").read_bytes())
    print(f"{count} examples", flush=True)
    run = ["cargo", "test", "--doc", "--target-dir", str(ROOT / "target"), "--", "--test-threads=4"]
    if args.filter:
        run.append(args.filter)
    return subprocess.run(run, cwd=crate, check=False).returncode


if __name__ == "__main__":
    sys.exit(main())
