#!/usr/bin/env python3
"""Compatibility fixtures recorded from every release (STABILITY.md,
"Compatibility checks").

    release-fixtures.py generate vX.Y.Z   # build the tag, record its fixtures
    release-fixtures.py check             # every release has its fixtures, untouched
    release-fixtures.py selftest          # the script's own checks

`generate` checks the tag out in a scratch worktree (`target/release-fixtures/`),
copies `scripts/release-fixtures/generate.rs` into it as an example of the
`ponko` crate, builds that against the tag's own engine and runs it, so every
file is written by the released code and not by the current one. It writes
`tests/fixtures/releases/<tag>/`:

  world.json, world.save   a saved world (JSON, and binary where the release has it)
  prefab.json              a prefab
  assets.pack              `ponko pack` of tests/fixtures/releases/pack-input
                           (releases that have asset packs)
  messages-hello.bin       a message-protocol client's first datagram
  messages-refusal.bin     a message host's refusal of an unknown version
                           (releases that send one)
  lockstep-hello.bin       a lockstep client's first datagram
  ponko.h                  the C header the release shipped
  manifest.json            tag, commit, version, toolchain, date, command and
                           the SHA-256 of every file above

It refuses to overwrite a folder that exists: a release's fixtures are
recorded once. `tests/release_compat.rs`, the protocol tests in `src/net`
and `crates/ponko_ffi/tests/abi_compat.rs` read them.

`check` fails when a `v*` tag has no folder (other than the ones EXEMPT
lists, with the reason), when a folder names no tag, when a manifest is
missing, or when a file differs from the hash its manifest recorded. It
needs the tags (`git fetch origin --tags`); without any it says so and fails.
"""
from __future__ import annotations

import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "tests" / "fixtures" / "releases"
PACK_INPUT = FIXTURES / "pack-input"
GENERATOR = ROOT / "scripts" / "release-fixtures" / "generate.rs"
SCRATCH = ROOT / "target" / "release-fixtures"

# Tags without fixtures, and why. Nothing is added here to skip a release
# that has them; a new release always gets its folder (RELEASING.md).
EXEMPT = {
    "v0.0.1": "published by hand before the compatibility promise; its saves "
    "are the version-1 format that tests/fixtures/saves/world_v1.json "
    "(recorded at that revision) already covers, and it shipped no C library",
}

TAG = re.compile(r"^v\d+\.\d+\.\d+(-rc\.\d+)?$")


def run(cmd: list[str], cwd: Path = ROOT, env: dict | None = None, capture: bool = False) -> str:
    print("+", " ".join(cmd), flush=True)
    out = subprocess.run(
        cmd, cwd=cwd, env=env, check=True, text=True, stdout=subprocess.PIPE if capture else None
    )
    return out.stdout if capture else ""


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def tags() -> list[str]:
    out = subprocess.run(["git", "tag", "--list", "v*"], cwd=ROOT, check=True, text=True, capture_output=True)
    return sorted(t for t in out.stdout.split() if TAG.match(t))


def capabilities(tree: Path) -> dict[str, bool]:
    """What the release has, read from its source: the generator leaves out
    what it lacks, and the script makes a pack only when it has packs."""
    save_format = tree / "src" / "reflect" / "save_format.rs"
    messages = (tree / "src" / "net" / "messages.rs").read_text(encoding="utf-8")
    return {
        "fixture_binary_save": save_format.exists() and "Binary" in save_format.read_text(encoding="utf-8"),
        "fixture_version_refusal": "WRONG_VERSION" in messages,
        "pack": (tree / "src" / "assets" / "pack.rs").exists(),
    }


def crate_version(tree: Path) -> str:
    text = (tree / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'(?m)^\[package\][^\[]*?^version\s*=\s*"([^"]+)"', text)
    if not m:
        sys.exit("can't read the package version of the tag's Cargo.toml")
    return m.group(1)


def generate(tag: str) -> None:
    if not TAG.match(tag):
        sys.exit(f"{tag}: not a release tag (vX.Y.Z or vX.Y.Z-rc.N)")
    if tag not in tags():
        sys.exit(f"{tag}: no such tag here (git fetch origin --tags)")
    out = FIXTURES / tag
    if out.exists():
        sys.exit(f"{out.relative_to(ROOT)} exists; a release's fixtures are recorded once")

    SCRATCH.mkdir(parents=True, exist_ok=True)
    tree = SCRATCH / f"src-{tag}"
    if tree.exists():
        run(["git", "worktree", "remove", "--force", str(tree)])
    run(["git", "worktree", "add", "--detach", str(tree), tag])
    try:
        commit = run(["git", "rev-parse", "HEAD"], cwd=tree, capture=True).strip()
        caps = capabilities(tree)
        shutil.copy(GENERATOR, tree / "examples" / "release_fixtures.rs")
        env = dict(os.environ, CARGO_TARGET_DIR=str(SCRATCH / "target"))
        # Old releases are built with today's Rust: their warnings must not fail.
        env["RUSTFLAGS"] = ""
        cfgs = [a for name in ("fixture_binary_save", "fixture_version_refusal") if caps[name] for a in ("--cfg", name)]
        run(
            ["cargo", "rustc", "-p", "ponko", "--no-default-features", "--example", "release_fixtures", "--", *cfgs],
            cwd=tree,
            env=env,
        )
        binary = SCRATCH / "target" / "debug" / "examples" / "release_fixtures"
        staging = Path(tempfile.mkdtemp(prefix=f"fixtures-{tag}-", dir=SCRATCH))
        home = Path(tempfile.mkdtemp(prefix=f"assets-{tag}-", dir=SCRATCH))
        (home / "assets").mkdir()
        run([str(binary), str(staging)], cwd=home, env=dict(env, CARGO_MANIFEST_DIR=str(home)))
        if caps["pack"]:
            run(
                ["cargo", "run", "-p", "ponko_cli", "--", "pack", str(PACK_INPUT), "--out", str(staging / "assets.pack")],
                cwd=tree,
                env=env,
            )
        shutil.copy(tree / "include" / "ponko.h", staging / "ponko.h")
        rustc = run(["rustc", "--version"], cwd=tree, capture=True).strip()
        files = {p.name: sha256(p) for p in sorted(staging.iterdir())}
        manifest = {
            "tag": tag,
            "engine_revision": commit,
            "engine_version": crate_version(tree),
            "toolchain": rustc,
            "generated_by": f"python3 scripts/release-fixtures.py generate {tag}",
            "date": datetime.date.today().isoformat(),
            "files": files,
        }
        (staging / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        shutil.move(str(staging), str(out))
        shutil.rmtree(home, ignore_errors=True)
        print(f"recorded {out.relative_to(ROOT)}: {', '.join(files)}")
    finally:
        run(["git", "worktree", "remove", "--force", str(tree)])


def problems(tag_list: list[str], folders: dict[str, Path]) -> list[str]:
    """What `check` reports, from the tags and the folders it found."""
    found = []
    for tag in tag_list:
        if tag not in folders and tag not in EXEMPT:
            found.append(f"{tag}: no fixtures; run `python3 scripts/release-fixtures.py generate {tag}` (RELEASING.md)")
    for name, folder in sorted(folders.items()):
        if name not in tag_list:
            found.append(f"{name}: a fixture folder without a tag of that name")
        if name in EXEMPT:
            found.append(f"{name}: has fixtures and is on EXEMPT too; take it off EXEMPT")
        manifest = folder / "manifest.json"
        if not manifest.exists():
            found.append(f"{name}: no manifest.json")
            continue
        data = json.loads(manifest.read_text(encoding="utf-8"))
        if data.get("tag") != name:
            found.append(f"{name}: manifest.json names tag {data.get('tag')!r}")
        recorded = data.get("files", {})
        for required in ("world.json", "prefab.json", "messages-hello.bin", "lockstep-hello.bin", "ponko.h"):
            if required not in recorded:
                found.append(f"{name}: the manifest lists no {required}")
        present = {p.name for p in folder.iterdir() if p.name != "manifest.json"}
        for extra in sorted(present - set(recorded)):
            found.append(f"{name}/{extra}: not in the manifest (fixtures are written by `generate` only)")
        for file, digest in sorted(recorded.items()):
            path = folder / file
            if not path.exists():
                found.append(f"{name}/{file}: missing")
            elif sha256(path) != digest:
                found.append(f"{name}/{file}: changed since it was recorded; never edit a release's fixtures")
    return found


def check() -> int:
    tag_list = tags()
    if not tag_list:
        print("no v* tags in this checkout: run `git fetch origin --tags` first", file=sys.stderr)
        return 1
    folders = {p.name: p for p in FIXTURES.iterdir() if p.is_dir() and p.name.startswith("v")}
    found = problems(tag_list, folders)
    for line in found:
        print(line, file=sys.stderr)
    if found:
        return 1
    print(f"release fixtures: {len(folders)} releases recorded, {len(EXEMPT)} exempt ({', '.join(EXEMPT)})")
    return 0


def selftest() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        good = root / "v1.0.0"
        good.mkdir()
        names = ("world.json", "prefab.json", "messages-hello.bin", "lockstep-hello.bin", "ponko.h")
        for n in names:
            (good / n).write_text(n)
        manifest = {"tag": "v1.0.0", "files": {n: sha256(good / n) for n in names}}
        (good / "manifest.json").write_text(json.dumps(manifest))
        assert problems(["v1.0.0"], {"v1.0.0": good}) == []
        missing = problems(["v1.0.0", "v1.1.0", "v0.0.1"], {"v1.0.0": good})
        assert missing == [
            "v1.1.0: no fixtures; run `python3 scripts/release-fixtures.py generate v1.1.0` (RELEASING.md)"
        ], missing
        (good / "world.json").write_text("edited")
        assert any("changed since it was recorded" in p for p in problems(["v1.0.0"], {"v1.0.0": good}))
        (good / "stray.bin").write_text("x")
        assert any("stray.bin: not in the manifest" in p for p in problems(["v1.0.0"], {"v1.0.0": good}))
        assert any("without a tag" in p for p in problems([], {"v1.0.0": good}))
    assert TAG.match("v0.2.0-rc.1") and TAG.match("v1.0.0") and not TAG.match("v1.0") and not TAG.match("v1.0.0-beta.1")
    print("release-fixtures.py selftest: ok")
    return 0


def main() -> int:
    args = sys.argv[1:]
    if args[:1] == ["generate"] and len(args) == 2:
        generate(args[1])
        return 0
    if args == ["check"]:
        return check()
    if args == ["selftest"]:
        return selftest()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
