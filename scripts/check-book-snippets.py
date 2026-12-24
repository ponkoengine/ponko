#!/usr/bin/env python3
"""Compile the guide's inline Rust snippets, so a rename can't silently break them.

Every ```rust block in book/src and in the top-level README.md (the crates.io
page) is extracted into one scratch crate (one module per block, one file per
chapter) and checked with a single `cargo check`.

How a block is compiled (the same idea as rustdoc, kept deliberately small):

- Lines starting with `# ` (or a lone `#`) are mdBook's hidden lines: the book
  hides them, the checker keeps them (minus the `# `). Use them for context the
  reader doesn't need: `# struct Health(f32);`, `# let steer = Vec2::ZERO;`.
  `##` at the start of a line stands for a literal `#`.
- `use ponko::prelude::*;` is in scope, and the body sits in
  `fn snippet(ctx: &mut Ctx, world: &mut World) -> Result<(), Box<dyn Error>>`,
  so snippets can use `ctx`, `world` and `?` without setup. A block that
  defines its own `fn main` is used as it is, without the wrapper.
- `no_run` and `should_panic` blocks are compiled too (nothing is ever run).
- A block that is only an `{{#include ...}}` is skipped: the included file
  is compiled by `cargo build --examples` / `cargo test`.
- `ignore` is the escape hatch (at most MAX_IGNORED blocks, so use it rarely):
  the block must say why in a comment line, `// ignore: <reason>` (put it on
  a hidden line, `# // ignore: needs a GPU`, to keep it out of the book).
- Warnings such as unused variables are allowed; deprecated items are not.
  The checker also rejects the root glob `use ponko::*;` (games start from
  `use ponko::prelude::*;` and module imports), in snippets and in inline
  code in the prose (except the naming chapter, which explains it).

Generated files keep the markdown's line numbers, so a compiler error at
`src/physics.rs:40` is `book/src/physics.md:40`.

Usage: scripts/check-book-snippets.py [--features a,b] [--no-compile] [--keep]
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BOOK = ROOT / "book" / "src"
MAX_IGNORED = 3
# Everything except the mutually exclusive or tooling-only features.
DEFAULT_FEATURES = "3d,physics,physics3d,navmesh,steam,video,lobby,webrtc,mods-wasm,mesh-simplify"

FENCE = re.compile(r"^(\s*)(`{3,}|~{3,})\s*([^`]*)$")
IGNORE_REASON = re.compile(r"//\s*ignore:\s*\S")
LOCAL_ATTRS = ("no_run", "should_panic", "ignore", "compile_fail")


def extract_blocks(path):
    """Yield (open_line, close_line, info_words, code_lines) per fenced block (1-based lines)."""
    lines = path.read_text(encoding='utf-8').split("\n")
    i = 0
    while i < len(lines):
        m = FENCE.match(lines[i])
        if not m:
            i += 1
            continue
        indent, fence, info = m.groups()
        close = re.compile(r"^\s*" + fence[0] + "{" + str(len(fence)) + r",}\s*$")
        j = i + 1
        while j < len(lines) and not close.match(lines[j]):
            j += 1
        if j >= len(lines):
            sys.exit(f"{path}:{i + 1}: unterminated code fence")
        attrs = [a for a in re.split(r"[,\s]+", info.strip()) if a]
        body = [l[len(indent):] if l.startswith(indent) else l.lstrip() for l in lines[i + 1 : j]]
        yield i + 1, j + 1, attrs, body
        i = j + 1


def extract(path):
    """Yield (open_line, close_line, attrs, code_lines) per Rust block (1-based lines)."""
    for start, end, attrs, body in extract_blocks(path):
        if attrs and attrs[0] == "rust":
            yield start, end, attrs[1:], body


def unhide(line):
    """mdBook hidden lines: `# code` -> `code`, `#` -> ``, `## x` -> `# x`."""
    if line == "#":
        return ""
    if line.startswith("# "):
        return line[2:]
    if line.startswith("##"):
        return line[1:]
    return line


NAMING = BOOK / "naming.md"
# The README is the crates.io page: its snippets are checked like a chapter's.
README = ROOT / "README.md"


def chapters():
    """The guide's chapters: book/src/*.md, and the pages of a folder of chapters (the cookbook)."""
    return [*sorted(BOOK.glob("*.md")), *sorted(BOOK.glob("*/*.md"))]


def chapter_stem(md):
    """A name for the chapter's generated file: `physics`, or `cookbook-physics` for a page in a folder."""
    if BOOK not in md.parents:
        return md.stem  # README.md
    return "-".join(md.relative_to(BOOK).with_suffix("").parts)


def label(md):
    """A markdown file's path as errors name it (`book/src/x.md`, `README.md`)."""
    return md.relative_to(ROOT).as_posix()


ROOT_PATH = re.compile(r"(?<![\w:])(?:::)?ponko::(\w+|\*|\{)")


def root_path_names(code):
    """Top-level names a piece of code reaches through the crate root (`*` for the root glob)."""
    found = []
    for m in ROOT_PATH.finditer(code):
        head = m.group(1)
        if head != "{":
            found.append(head)
            continue
        depth, i, start = 1, m.end(), m.end()
        while i < len(code) and depth:
            depth += {"{": 1, "}": -1}.get(code[i], 0)
            i += 1
        inner, depth, part = code[start : i - 1], 0, ""
        parts = []
        for ch in inner + ",":
            if ch == "," and depth == 0:
                parts.append(part.strip())
                part = ""
                continue
            depth += {"{": 1, "}": -1}.get(ch, 0)
            part += ch
        found.extend(re.match(r"(\w+|\*)", p).group(1) for p in parts if re.match(r"(\w+|\*)", p))
    return found


def old_spellings(code):
    """The root glob, if `code` uses it."""
    return [
        "use ponko::*; (use ponko::prelude::*; and module imports)" for name in root_path_names(code) if name == "*"
    ]


def check_prose(md):
    """Inline code in the prose doesn't use the root glob."""
    problems = []
    in_fence = None
    for n, line in enumerate(md.read_text(encoding='utf-8').split("\n"), 1):
        m = FENCE.match(line)
        if m:
            in_fence = None if in_fence else m.group(2)[0]
            continue
        if in_fence:
            continue
        for span in re.findall(r"`([^`]+)`", line):
            for bad in old_spellings(span):
                problems.append(f"{label(md)}:{n}: `{span}` uses {bad}")
    return problems


RUST_WRAPPER = "#![allow(warnings)] #![deny(deprecated)]"


def rust_module(start, body, out):
    """Append one Rust block to `out` as a module whose code keeps the markdown's line numbers."""
    code = [unhide(l) for l in body]
    has_main = any(re.search(r"\bfn\s+main\s*\(", l) for l in code)
    if has_main:
        header = f"mod b{start} {{ {RUST_WRAPPER} use ponko::prelude::*;"
        footer = "}"
    else:
        header = (
            f"mod b{start} {{ {RUST_WRAPPER} use ponko::prelude::*; "
            "fn snippet(ctx: &mut Ctx, world: &mut World) -> Result<(), Box<dyn std::error::Error>> {"
        )
        footer = ";Ok(()) } }"
    # The header sits on the opening fence's line, the footer on the closing one,
    # so every code line keeps its markdown line number.
    out.extend([""] * (start - 1 - len(out)))
    out.append(header)
    out.extend(code)
    out.append(footer)


def generate(out_src):
    """Write src/<chapter>.rs for every chapter with blocks. Returns (checked, skipped, ignored, problems)."""
    modules = []
    checked = skipped = 0
    ignored = []
    problems = []
    for md in [*chapters(), README]:
        if md != NAMING:
            problems.extend(check_prose(md))
        out = []  # generated lines; len(out) is the line number reached
        for start, end, attrs, body in extract(md):
            rel = f"{label(md)}:{start}"
            if "ignore" in attrs:
                ignored.append(rel)
                if not any(IGNORE_REASON.search(l) for l in body):
                    problems.append(f"{rel}: `ignore` block without a `// ignore: <reason>` comment")
                continue
            if "compile_fail" in attrs:
                problems.append(f"{rel}: `compile_fail` blocks aren't supported; remove the attribute or use `ignore`")
                continue
            if any(l.lstrip().startswith("{{#") for l in body):
                skipped += 1
                continue
            code = [unhide(l) for l in body]
            for bad in sorted(set(old_spellings("\n".join(code)))):
                problems.append(f"{rel}: uses {bad}; see the naming chapter")
            rust_module(start, body, out)
            checked += 1
            modules.append((chapter_stem(md), md.name))
        if out:
            (out_src / f"{chapter_stem(md)}.rs").write_text("\n".join(out) + "\n", encoding='utf-8', newline='\n')
    if len(ignored) > MAX_IGNORED:
        problems.append(f"{len(ignored)} `ignore` blocks ({', '.join(ignored)}); at most {MAX_IGNORED} are allowed")
    stems = sorted({stem for stem, _ in modules})
    lib = ["// Generated by scripts/check-book-snippets.py; do not edit."]
    for stem in stems:
        ident = re.sub(r"\W", "_", stem).lower()
        lib.append(f'#[path = "{stem}.rs"] mod c_{ident};')
    (out_src / "lib.rs").write_text("\n".join(lib) + "\n", encoding='utf-8', newline='\n')
    return checked, skipped, ignored, problems


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--features", default=DEFAULT_FEATURES, help="ponko features to enable (default: %(default)s)")
    ap.add_argument("--no-compile", action="store_true", help="only extract and validate the blocks")
    ap.add_argument("--keep", action="store_true", help="keep the scratch crate's files (always kept under target/)")
    args = ap.parse_args()

    target = Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target")
    crate = target / "book-snippets"
    src = crate / "src"
    src.mkdir(parents=True, exist_ok=True)
    for old in src.glob("*.rs"):
        old.unlink()

    checked, skipped, ignored, problems = generate(src)
    features = ", ".join(f'"{f}"' for f in args.features.split(",") if f)
    generated = "\n".join(p.read_text(encoding='utf-8') for p in src.glob("*.rs"))
    # The other crates of the workspace a block names are added only then.
    extra = "".join(
        f'{name} = {{ path = "{ROOT.as_posix()}/crates/{name}" }}\n'
        for name in ("ponko_ffi", "ponko_image_diff", "ponko_ecs")
        if re.search(rf"\b{name}\b", generated)
    )
    (crate / "build.rs").unlink(missing_ok=True)
    (crate / "Cargo.toml").write_text(
        f"""# Generated by scripts/check-book-snippets.py; do not edit.
[package]
name = "book_snippets"
version = "0.0.0"
edition = "2024"
publish = false

[lib]
path = "src/lib.rs"

[dependencies]
ponko = {{ path = "{ROOT.as_posix()}", features = [{features}] }}
ponko_unity = {{ path = "{ROOT.as_posix()}/crates/ponko_unity" }}
{extra}serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"

[workspace]
""", encoding='utf-8', newline='\n'
    )
    # The same dependency versions as the workspace, so the build cache is shared.
    lock = ROOT / "Cargo.lock"
    if lock.exists():
        (crate / "Cargo.lock").write_text(lock.read_text(encoding='utf-8'), encoding='utf-8', newline='\n')

    print(f"guide snippets: {checked} to compile, {skipped} included from real files, {len(ignored)} ignored")
    for p in problems:
        print(f"error: {p}", file=sys.stderr)
    if problems:
        return 1
    if args.no_compile:
        return 0

    cmd = ["cargo", "check", "--manifest-path", str(crate / "Cargo.toml"), "--target-dir", str(target), "--color", "never"]
    result = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, encoding='utf-8')
    if result.returncode == 0:
        sys.stderr.write(result.stderr.splitlines()[-1] + "\n" if result.stderr else "")
        print("all guide snippets compile")
        return 0
    # Point errors at the markdown: src/physics.rs:40 is book/src/physics.md:40.
    names = {chapter_stem(md): label(md) for md in [*chapters(), README]}
    text = re.sub(r"(--> )(?:\S*book-snippets/)?src/([\w.-]+)\.rs:",
                  lambda m: f"{m.group(1)}{names.get(m.group(2), 'book/src/' + m.group(2) + '.md')}:", result.stderr)
    sys.stderr.write(text)
    print("\nerror: some guide snippets don't compile (the paths above are the markdown files and lines)", file=sys.stderr)
    print("Fix the snippet, or add hidden context lines (`# let x = ...;`); see book/src/contributing.md.", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
