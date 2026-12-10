#!/usr/bin/env python3
"""Build every published crate's API reference as docs.rs builds it, with
rustdoc warnings denied, so a broken intra-doc link or a bad code block
fails here before it reaches docs.rs.

For each workspace package that is published (no `publish = false`), the
script reads its `[package.metadata.docs.rs]` table and runs

    cargo doc -p <crate> --no-deps <features>

with `RUSTDOCFLAGS="-D warnings"`. `<features>` is what the table asks for:
`features = [...]`, `all-features = true` and `no-default-features = true`.
A package without the table is built with its default features, as docs.rs
does. `targets` is ignored: the build is for the host, which is what a
broken link depends on.

docs.rs builds with a nightly toolchain and passes the table's
`rustdoc-args` (here `--cfg docsrs`, which turns on `feature(doc_cfg)`).
With `--toolchain nightly` the script does the same. With the default,
stable, it leaves `rustdoc-args` out, since `feature(doc_cfg)` doesn't
build on stable; everything else is the same.

    python3 scripts/check-docsrs.py                      # every crate, stable
    python3 scripts/check-docsrs.py --toolchain nightly  # with rustdoc-args, as docs.rs
    python3 scripts/check-docsrs.py ponko_ecs ponko_ffi  # only these crates
    python3 scripts/check-docsrs.py --list               # print the commands, run nothing
    python3 scripts/check-docsrs.py --clean-between      # delete target/doc after each crate
    python3 scripts/check-docsrs.py --selftest           # the table parsing, with made-up input
"""
from pathlib import Path
import json
import os
import shlex
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent


def docsrs_args(metadata, toolchain):
    """(cargo arguments, extra rustdoc flags) for a package's
    `package.metadata.docs.rs` table (`metadata` is the package's
    `metadata` object from `cargo metadata`, or None)."""
    table = ((metadata or {}).get("docs.rs") or (metadata or {}).get("docs", {}).get("rs")) or {}
    cargo = []
    if table.get("all-features"):
        cargo.append("--all-features")
    else:
        if table.get("no-default-features"):
            cargo.append("--no-default-features")
        features = table.get("features") or []
        if features:
            cargo += ["--features", ",".join(features)]
    rustdoc = list(table.get("rustdoc-args") or []) if toolchain != "stable" else []
    return cargo, rustdoc


def published_packages():
    """[(name, metadata)] of the workspace members that are published."""
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    data = json.loads(out)
    members = set(data["workspace_members"])
    return sorted(
        (p["name"], p.get("metadata"))
        for p in data["packages"]
        if p["id"] in members and p.get("publish") != []
    )


def command(name, metadata, toolchain):
    cargo, rustdoc = docsrs_args(metadata, toolchain)
    flags = " ".join(["-D warnings"] + rustdoc)
    argv = ["cargo"] + ([f"+{toolchain}"] if toolchain != "stable" else []) + ["doc", "-p", name, "--no-deps"] + cargo
    return argv, flags


def main(argv):
    if "--selftest" in argv:
        return selftest()
    toolchain = "stable"
    if "--toolchain" in argv:
        toolchain = argv[argv.index("--toolchain") + 1]
    only = [a for i, a in enumerate(argv) if not a.startswith("--") and (i == 0 or argv[i - 1] != "--toolchain")]
    packages = published_packages()
    unknown = set(only) - {name for name, _ in packages}
    if unknown:
        print(f"check-docsrs: not a published workspace crate: {', '.join(sorted(unknown))}", file=sys.stderr)
        return 2
    failed = []
    for name, metadata in packages:
        if only and name not in only:
            continue
        cmd, flags = command(name, metadata, toolchain)
        shown = f"RUSTDOCFLAGS={shlex.quote(flags)} {shlex.join(cmd)}"
        if "--list" in argv:
            print(shown)
            continue
        print(f"check-docsrs: {shown}", flush=True)
        env = dict(os.environ, RUSTDOCFLAGS=flags)
        if subprocess.run(cmd, cwd=ROOT, env=env).returncode != 0:
            failed.append(name)
        if "--clean-between" in argv:
            shutil.rmtree(ROOT / "target" / "doc", ignore_errors=True)
    if failed:
        print(f"check-docsrs: rustdoc failed for {', '.join(failed)}", file=sys.stderr)
        return 1
    return 0


def selftest():
    cases = [
        (None, "stable", ([], [])),
        ({"docs.rs": {"all-features": True, "rustdoc-args": ["--cfg", "docsrs"]}}, "stable", (["--all-features"], [])),
        ({"docs.rs": {"all-features": True, "rustdoc-args": ["--cfg", "docsrs"]}}, "nightly", (["--all-features"], ["--cfg", "docsrs"])),
        ({"docs.rs": {"features": ["a", "b"], "targets": ["x"]}}, "stable", (["--features", "a,b"], [])),
        ({"docs.rs": {"no-default-features": True, "features": ["a"]}}, "stable", (["--no-default-features", "--features", "a"], [])),
        ({"docs": {"rs": {"features": ["a"]}}}, "stable", (["--features", "a"], [])),
    ]
    for metadata, toolchain, want in cases:
        got = docsrs_args(metadata, toolchain)
        if got != want:
            print(f"selftest: {metadata} on {toolchain}: got {got}, want {want}", file=sys.stderr)
            return 1
    cmd, flags = command("x", {"docs.rs": {"features": ["f"], "rustdoc-args": ["--cfg", "docsrs"]}}, "nightly")
    if cmd != ["cargo", "+nightly", "doc", "-p", "x", "--no-deps", "--features", "f"] or flags != "-D warnings --cfg docsrs":
        print(f"selftest: command: {cmd} {flags!r}", file=sys.stderr)
        return 1
    print("check-docsrs: selftest passed")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
