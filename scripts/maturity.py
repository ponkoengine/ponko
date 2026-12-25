#!/usr/bin/env python3
"""Fail when a guide chapter or a top-level module doesn't say how proven it is.

Every chapter of the guide (book/src/SUMMARY.md) opens, right under its title,
with its maturity level and what the level rests on:

    > **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/x.rs`.
    > Platforms: Linux, macOS and Windows, headless (...). Graphics: not
    > involved. Missing: a reference game that uses it.

The level is proven, tested or experimental (STABILITY.md, "Maturity levels",
defines them). Game, Platforms and Graphics are required for a level, Missing
is optional. The quote may span lines.

A page that describes no feature of its own (the introduction, a tutorial
index, a migration guide) says so and why in an HTML comment in the same
place, so the reader doesn't see a banner that has nothing to rate:

    <!-- Maturity: not a feature. A migration guide for one release. -->

The comment may span lines.

Every public top-level module of the engine (`pub mod` in src/lib.rs, except
the hidden ones and the prelude) says its level in one line of its rustdoc,
with a link to the list:

    //! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

scripts/maturity-modules.txt says which chapter a module takes its level from,
or, for a module that no chapter covers, the level and what it rests on, with
the same fields. This script writes the line and the list from it. A module's
page starts with what it is for and a short example, so the line comes
after the example.

book/src/maturity.md, the list of every chapter and module with its level, is
generated; never edit it by hand.

    python3 scripts/maturity.py            # check chapters, modules and the page
    python3 scripts/maturity.py --write    # rewrite the page and the modules' lines
    python3 scripts/maturity.py --list     # every chapter and module with its level
    python3 scripts/maturity.py --selftest # the parsing, with made-up input
"""
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent.parent
BOOK = ROOT / "book" / "src"
PAGE = "maturity.md"
MODULES = ROOT / "scripts" / "maturity-modules.txt"
LEVELS = ("proven", "tested", "experimental")
NOT_A_FEATURE = "not a feature"
FIELDS = ("Game:", "Platforms:", "Graphics:")
# Top-level modules that are not features of their own: the prelude
# re-exports and the hidden internals.
SKIP_MODULES = {"prelude", "bench_sharing", "__ffi", "__fuzz"}

CHAPTER_START = re.compile(r"^> \*\*Maturity: (?:\[([a-z ]+)\]\([^)]*\)|([a-z ]+))\.\*\*\s*(.*)$")
NOT_A_FEATURE_START = re.compile(r"^<!-- Maturity: not a feature\.\s*(.*)$")
MODULE_LINE = re.compile(r"^(//!|///) Maturity: \[([a-z?]+)\]\([^)]*\)\.$")
MODULE_ENTRY = re.compile(r"^([a-z0-9_]+): (?:([a-z0-9_/-]+\.md)|([a-z]+)\. (.*))$")


class Problem(Exception):
    pass


def parse_chapter(text):
    """(level, rests-on text) from a chapter's opening quote, or raise Problem."""
    lines = text.split("\n")
    in_fence = False
    title = None
    for i, line in enumerate(lines):
        if line.lstrip().startswith(("```", "~~~")):
            in_fence = not in_fence
        elif not in_fence and line.startswith("# "):
            title = i
            break
    if title is None:
        raise Problem("no `# ` title")
    rest = lines[title + 1 :]
    while rest and not rest[0].strip():
        rest.pop(0)
    if not rest:
        raise Problem("nothing under the title")
    comment = NOT_A_FEATURE_START.match(rest[0])
    if comment:
        return NOT_A_FEATURE, not_a_feature_reason(comment.group(1), rest[1:])
    match = CHAPTER_START.match(rest[0])
    if not match:
        raise Problem(
            "the first lines under the title must be `> **Maturity: <level>.** ...`, "
            "or `<!-- Maturity: not a feature. <why> -->` for a page that describes no feature"
        )
    level = match.group(1) or match.group(2)
    if level == NOT_A_FEATURE:
        raise Problem("write `not a feature` as a comment, `<!-- Maturity: not a feature. <why> -->`, not as a banner")
    words = [match.group(3)]
    for line in rest[1:]:
        if not line.startswith(">"):
            break
        words.append(line[1:].strip())
    body = " ".join(w for w in words if w)
    check_level(level, body, allow_not_a_feature=True)
    return level, body


def not_a_feature_reason(first, more):
    """The reason in a `<!-- Maturity: not a feature. ... -->` comment that starts with `first`."""
    words = []
    for line in [first] + more:
        text = line.strip()
        if "-->" in text:
            words.append(text[: text.index("-->")].strip())
            body = " ".join(w for w in words if w)
            if not body:
                raise Problem("`not a feature` needs a reason")
            return body
        words.append(text)
    raise Problem("the `<!-- Maturity: not a feature.` comment never ends with `-->`")


def check_level(level, body, allow_not_a_feature=False):
    if level == NOT_A_FEATURE:
        if not allow_not_a_feature:
            raise Problem("a module can't be `not a feature`; give it a level")
        if not body:
            raise Problem("`not a feature` needs a reason")
        return
    if level not in LEVELS:
        raise Problem(f"unknown level {level!r}; use one of {', '.join(LEVELS)}")
    missing = [f for f in FIELDS if f not in body]
    if missing:
        raise Problem(f"the level needs {', '.join(missing)} (what it rests on)")
    if "[" in body or "](" in body:
        raise Problem("keep links out of what the level rests on")


def chapters():
    """Chapter paths relative to book/src, in SUMMARY.md's order, without the page itself."""
    summary = (BOOK / "SUMMARY.md").read_text(encoding="utf-8")
    seen = []
    for path in re.findall(r"\]\(([^)]+\.md)\)", summary):
        if path != PAGE and path not in seen:
            seen.append(path)
    return seen


def chapter_titles():
    summary = (BOOK / "SUMMARY.md").read_text(encoding="utf-8")
    return {path: title for title, path in re.findall(r"\[([^\]]+)\]\(([^)]+\.md)\)", summary)}


def modules():
    """(name, file, doc prefix) of every top-level public module."""
    lib = (ROOT / "src" / "lib.rs").read_text(encoding="utf-8")
    found = []
    for name, inline in re.findall(r"^\s*pub mod ([a-z0-9_]+)\s*(\{|;)", lib, re.M):
        if name in SKIP_MODULES:
            continue
        if inline == "{":
            found.append((name, ROOT / "src" / "lib.rs", "///"))
            continue
        for candidate in (ROOT / "src" / f"{name}.rs", ROOT / "src" / name / "mod.rs"):
            if candidate.exists():
                found.append((name, candidate, "//!"))
                break
        else:
            raise SystemExit(f"maturity.py: no file for module `{name}`")
    return found


def module_line(level, prefix):
    return f"{prefix} Maturity: [{level}](https://ponko.dev/guide/{PAGE[:-3]}.html#modules)."


def find_module_line(lines, prefix, name):
    """The index of a module's maturity line, or None."""
    if prefix == "///":
        # An inline module in lib.rs: the line is in the doc comment right
        # above `pub mod name {`.
        end = next(i for i, l in enumerate(lines) if re.match(rf"\s*pub mod {name}\s*\{{", l))
        start = end - 1
        while start >= 0 and lines[start].strip().startswith(("///", "#[")):
            start -= 1
        candidates = range(start + 1, end)
    else:
        candidates = range(len(lines))
    for i in candidates:
        match = MODULE_LINE.match(lines[i].strip())
        if match and match.group(1) == prefix:
            return i
    return None


def parse_modules(text):
    """{module: (chapter or None, level or None, what the level rests on)}."""
    entries = {}
    joined = re.sub(r"\n +", " ", text)
    for line in joined.split("\n"):
        if not line.strip() or line.startswith("#"):
            continue
        match = MODULE_ENTRY.match(line)
        if not match:
            raise Problem(f"`{line[:60]}` is neither `module: chapter.md` nor `module: level. Game: ...`")
        name, chapter, level, body = match.groups()
        if name in entries:
            raise Problem(f"`{name}` is there twice")
        if not chapter:
            check_level(level, body)
        entries[name] = (chapter, level, body)
    return entries


def check_modules(levels, write):
    """Problems with the modules' levels and lines; with `write`, fixes the lines."""
    listed = MODULES.relative_to(ROOT).as_posix()
    try:
        entries = parse_modules(MODULES.read_text(encoding="utf-8"))
    except Problem as e:
        return [f"{listed}: {e}"], []
    problems = []
    rows = []
    found = modules()
    for name in sorted(set(entries) - {name for name, _, _ in found}):
        problems.append(f"{listed}: `{name}` is no public module of src/lib.rs")
    for name, path, prefix in found:
        if name not in entries:
            problems.append(f"{listed}: no entry for `{name}`: write `{name}: <chapter>.md`, or its level")
            continue
        chapter, level, body = entries[name]
        if chapter:
            if chapter not in levels:
                problems.append(f"{listed}: `{chapter}` is not a chapter of the guide")
                continue
            level = levels[chapter][0]
            if level == NOT_A_FEATURE:
                problems.append(f"{listed}: `{chapter}` is not a feature; name a feature's chapter")
                continue
        rows.append((name, level, chapter, body))
        where = f"{path.relative_to(ROOT).as_posix()} (module `{name}`)"
        lines = path.read_text(encoding="utf-8").split("\n")
        at = find_module_line(lines, prefix, name)
        wanted = module_line(level, prefix)
        if at is None:
            problems.append(f"{where}: no `{wanted}` in its rustdoc, after its first example")
        elif lines[at].strip() != wanted:
            if write:
                lines[at] = re.match(r"\s*", lines[at]).group(0) + wanted
                path.write_text("\n".join(lines), encoding="utf-8", newline="\n")
            else:
                problems.append(f"{where}: its level is {level}; run `python3 scripts/maturity.py --write`")
    return problems, rows


def criteria():
    """The level definitions, from STABILITY.md (they are written once, there)."""
    text = (ROOT / "STABILITY.md").read_text(encoding="utf-8")
    match = re.search(r"<!-- maturity-levels:start -->\n(.*?)<!-- maturity-levels:end -->", text, re.S)
    if not match:
        raise SystemExit("maturity.py: STABILITY.md has no maturity-levels:start/end block")
    return match.group(1).strip()


def cell(text):
    return text.replace("|", "\\|")


def field(body, name):
    """The text of one field (`Game:`, `Missing:`) of what a level rests on."""
    match = re.search(rf"{name}:\s*(.*?)(?:\s+(?:Game|Tests|Platforms|Graphics|Missing):|$)", body)
    return match.group(1).rstrip(".") if match else ""


def page(levels, titles, rows):
    count = {level: sum(1 for l, _ in levels.values() if l == level) for level in LEVELS}
    out = [
        "# Maturity levels",
        "",
        "<!-- Generated by `python3 scripts/maturity.py --write` from the chapters",
        "     and module docs; don't edit by hand. -->",
        "",
        "How proven each part of the engine is, from what the repository records:",
        "the tests in the list of checks (`scripts/checks.yml`), the reference games",
        "that use a feature and the platforms and graphics backends those runs cover.",
        "Every chapter of this guide opens with its level, and so does the API",
        "reference of every top-level module (one line). The levels, and what each promises,",
        "are written in `STABILITY.md`; here they are again:",
        "",
        criteria(),
        "",
        f"Chapters: {count['proven']} proven, {count['tested']} tested, "
        f"{count['experimental']} experimental.",
        "",
        "## Chapters",
        "",
        "| Chapter | Level | Reference game | Gaps it names |",
        "|---|---|---|---|",
    ]
    for path, (level, body) in levels.items():
        if level == NOT_A_FEATURE:
            continue
        out.append(
            f"| [{cell(titles.get(path, path))}]({path}) | **{level}** | "
            f"{cell(field(body, 'Game'))} | {cell(field(body, 'Missing')) or '—'} |"
        )
    out += [
        "",
        "## Modules",
        "",
        "The level of each top-level module of `ponko`, and the chapter it is",
        "from. What the others rest on is below the table.",
        "",
        "| Module | Level | From |",
        "|---|---|---|",
    ]
    for name, level, chapter, _ in sorted(rows):
        source = f"[{cell(titles.get(chapter, chapter))}]({chapter})" if chapter else "below"
        out.append(f"| `ponko::{name}` | **{level}** | {source} |")
    out.append("")
    for name, level, chapter, body in sorted(rows):
        if not chapter:
            out.append(f"- `ponko::{name}` ({level}). {body}")
    out += [
        "",
        "## Pages that are not a feature",
        "",
    ]
    for path, (level, body) in levels.items():
        if level == NOT_A_FEATURE:
            out.append(f"- [{titles.get(path, path)}]({path}): {body}")
    return "\n".join(out) + "\n"


def collect():
    problems = []
    levels = {}
    for path in chapters():
        try:
            levels[path] = parse_chapter((BOOK / path).read_text(encoding="utf-8"))
        except Problem as e:
            problems.append(f"book/src/{path}: {e}")
        except FileNotFoundError:
            problems.append(f"book/src/{path}: listed in SUMMARY.md but missing")
    return problems, levels


def run(write=False, listing=False):
    problems, levels = collect()
    if problems:
        print("maturity.py: chapters without a level:")
        for p in problems:
            print(f"  {p}")
        print("Every chapter opens with `> **Maturity: <level>.** Game: ... Platforms: ... Graphics: ...`;")
        print("STABILITY.md, \"Maturity levels\", says how to pick the level.")
        return 1
    module_problems, rows = check_modules(levels, write)
    if listing:
        for path, (level, _) in levels.items():
            print(f"{level:14} {path}")
        for name, level, chapter, _ in sorted(rows):
            print(f"{level:14} ponko::{name}" + (f" ({chapter})" if chapter else ""))
    if "maturity.md" not in (BOOK / "SUMMARY.md").read_text(encoding="utf-8"):
        module_problems.append("book/src/SUMMARY.md: doesn't list maturity.md")
    generated = page(levels, chapter_titles(), rows)
    target = BOOK / PAGE
    current = target.read_text(encoding="utf-8") if target.exists() else None
    if current != generated:
        if write:
            target.write_text(generated, encoding="utf-8", newline="\n")
            print(f"maturity.py: wrote book/src/{PAGE}")
        else:
            module_problems.append(f"book/src/{PAGE} is out of date; run `python3 scripts/maturity.py --write`")
    if module_problems:
        print("maturity.py:")
        for p in module_problems:
            print(f"  {p}")
        return 1
    if not listing:
        print(f"maturity.py: {len(levels)} chapters and {len(rows)} modules have a level")
    return 0


def selftest():
    good = "# Title\n\n> **Maturity: [tested](maturity.md).** Game: none. Tests: x.\n> Platforms: Linux. Graphics: not involved.\n\nText\n"
    assert parse_chapter(good) == ("tested", "Game: none. Tests: x. Platforms: Linux. Graphics: not involved.")
    plain = "```sh\n# not a title\n```\n# Real\n> **Maturity: proven.** Game: a. Platforms: b. Graphics: c.\n"
    assert parse_chapter(plain)[0] == "proven"
    assert parse_chapter("# T\n\n<!-- Maturity: not a feature. An index. -->\n") == (NOT_A_FEATURE, "An index.")
    assert parse_chapter("# T\n\n<!-- Maturity: not a feature. An\n     index. -->\n\nText\n") == (NOT_A_FEATURE, "An index.")
    for bad, message in [
        ("# T\n\nText first.\n", "must be"),
        ("# T\n\n> **Maturity: solid.** Game: a. Platforms: b. Graphics: c.\n", "unknown level"),
        ("# T\n\n> **Maturity: tested.** Game: a. Platforms: b.\n", "Graphics:"),
        ("# T\n\n<!-- Maturity: not a feature. -->\n", "needs a reason"),
        ("# T\n\n<!-- Maturity: not a feature. An index.\n\nText\n", "never ends"),
        ("# T\n\n> **Maturity: not a feature.** An index.\n", "as a comment"),
        ("# T\n\n> **Maturity: tested.** Game: [a](b.md). Platforms: b. Graphics: c.\n", "links"),
        ("no title\n", "title"),
    ]:
        try:
            parse_chapter(bad)
        except Problem as e:
            assert message in str(e), (bad, e)
        else:
            raise AssertionError(f"accepted: {bad!r}")
    lines = ["//! Summary.", "//!", "//! Maturity: [tested](https://x/maturity.html).", "//!", "//! More."]
    assert find_module_line(lines, "//!", "m") == 2
    inline = ["/// Maturity: [tested](x).", "pub mod a;", "/// The crate.", "/// Maturity: [proven](x).", "#[doc(inline)]", "pub mod b {"]
    assert find_module_line(inline, "///", "b") == 3
    assert find_module_line(["/// Maturity: [proven](x).", "pub mod a;", "pub mod b {"], "///", "b") is None
    entries = parse_modules("# note\n\nui: ui.md\ntimers: tested. Game: a.\n    Platforms: b. Graphics: c.\n")
    assert entries == {"ui": ("ui.md", None, None), "timers": (None, "tested", "Game: a. Platforms: b. Graphics: c.")}
    for bad in ["ui\n", "ui: ui.md\nui: ui.md\n", "ui: tested. Game: a.\n", "ui: solid. Game: a. Platforms: b. Graphics: c.\n"]:
        try:
            parse_modules(bad)
        except Problem:
            pass
        else:
            raise AssertionError(f"accepted: {bad!r}")
    assert field("Game: a b. Tests: c. Missing: d.", "Game") == "a b"
    assert field("Game: a. Graphics: c. Missing: d e.", "Missing") == "d e"
    print("maturity.py selftest: ok")
    return 0


if __name__ == "__main__":
    args = sys.argv[1:]
    if args == ["--selftest"]:
        raise SystemExit(selftest())
    if args not in ([], ["--write"], ["--list"]):
        print(__doc__)
        raise SystemExit(2)
    raise SystemExit(run(write=args == ["--write"], listing=args == ["--list"]))
