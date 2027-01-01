#!/usr/bin/env python3
"""Fail when production code panics without saying why.

A `panic!`, `assert!`, `unreachable!` or `expect` in the engine, its base, net
and ECS crates needs a message: for a caller's mistake what they did and the
fix, for an internal invariant why it holds. `unwrap()`, `todo!()` and an
`assert!` without a message say nothing to whoever meets the panic, so new ones
fail. `debug_assert!`s are not in a player's build and may stay bare.

The files that already had some are in scripts/bare-panics.txt with their
number. It may only shrink: giving a panic a message, or turning it into an
`Error`, lowers the number there.

    python3 scripts/collect-panics.py --check   # check
    python3 scripts/collect-panics.py           # list the bare ones
"""
import collections
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent.parent
LIMITS = ROOT / "scripts" / "bare-panics.txt"
SOURCES = ("src", "crates/ponko_base/src", "crates/ponko_audio/src", "crates/ponko_input/src", "crates/ponko_text/src", "crates/ponko_ui/src", "crates/ponko_world/src", "crates/ponko_nav/src", "crates/ponko_physics/src", "crates/ponko_anim/src", "crates/ponko_net/src", "crates/ponko_reflect/src", "crates/ponko_render/src", "crates/ponko_ecs/src")
TESTS = re.compile(r"(?:_test|_tests|/tests|(?:_|/)conformance|_bench|/fuzz|/scripted|render_test_support|regression_stage)\.rs$")
LITERAL = re.compile(
    r"""//[^\n]*|/\*.*?\*/|r(?P<hash>\#*)".*?"(?P=hash)|'(?:\\.|[^'\\])'|"(?:\\.|[^"\\])*" """.rstrip(),
    re.S,
)
SITE = re.compile(
    r"\b(?P<macro>panic|assert|assert_eq|assert_ne|unreachable|todo|unimplemented)\s*!\s*[({\[]"
    r"|\.\s*(?P<method>unwrap|expect)\s*\("
)
# Arguments before the message.
VALUES = {"assert": 1, "assert_eq": 2, "assert_ne": 2}


def blank(text):
    return "".join("\n" if c == "\n" else " " for c in text)


def code_only(text):
    return LITERAL.sub(lambda m: blank(m.group()), text)


def closing(code, opening):
    depth = 0
    for i in range(opening, len(code)):
        if code[i] in "({[":
            depth += 1
        elif code[i] in ")}]":
            depth -= 1
            if depth == 0:
                return i + 1
    return len(code)


def production(text):
    """`text` without its test items: `#[cfg(test)]`, or the renderer's `test-support`."""
    code = code_only(text)
    for match in reversed(list(re.finditer(r'#\[cfg\((?:test|any\(test, feature = "test-support"\)|all\([^\n]*\btest\b[^\n]*)\)\]', text))):
        start = match.end()
        following = text[start:].lstrip()
        if re.match(r"\w+\s*:", following):
            end = text.find("\n", start + len(text[start:]) - len(following))
        else:
            opening = code.find("{", start)
            semi = code.find(";", start)
            end = semi + 1 if semi >= 0 and (opening < 0 or semi < opening) else closing(code, opening)
        text = text[:match.start()] + blank(text[match.start():end]) + text[end:]
    return text


def arguments(code):
    """How many arguments a call's inside has (`code` without its literals' text)."""
    depth, count, last = 0, 1, 0
    for i, c in enumerate(code):
        if c in "({[":
            depth += 1
        elif c in ")}]":
            depth -= 1
        elif c == "," and depth == 0:
            count, last = count + 1, i + 1
    return count if code[last:].strip() else count - 1


def bare(text):
    """The lines of `text` with a panic that has no message, with its start."""
    text = production(text)
    # A literal counts as an argument, so it is masked, not blanked.
    code = LITERAL.sub(lambda m: blank(m.group()) if m.group()[0] == "/" else re.sub(r"[^\n]", "_", m.group()), text)
    for match in SITE.finditer(code):
        end = closing(code, match.end() - 1)
        inside = code[match.end():end - 1]
        if (kind := match["macro"] or match["method"]) == "expect":
            continue
        if arguments(inside) > VALUES.get(kind, 0):
            continue
        if re.search(r"\bconst _: \(\) =\s*\{?\s*$", code[:match.start()]):
            continue  # checked by the compiler
        yield text.count("\n", 0, match.start()) + 1, " ".join(text[match.start():end].split())


def limits():
    found = {}
    for line in LIMITS.read_text(encoding="utf-8").splitlines():
        if line.strip() and not line.startswith("#"):
            path, count = line.split()
            found[path] = int(count)
    return found


def main():
    found = collections.defaultdict(list)
    for base in SOURCES:
        for path in sorted((ROOT / base).rglob("*.rs")):
            name = path.relative_to(ROOT).as_posix()
            if not TESTS.search(name):
                found[name] += bare(path.read_text(encoding="utf-8"))
    found = {name: sites for name, sites in found.items() if sites}
    if "--check" not in sys.argv:
        for name, sites in found.items():
            print("\n".join(f"{name}:{line}\t{code[:120]}" for line, code in sites))
        return 0
    problems = []
    allowed = limits()
    for name, sites in found.items():
        if len(sites) > allowed.get(name, 0):
            problems.append(f"{name}: {len(sites)} panics without a message, {allowed.get(name, 0)} allowed. "
                            "Give the new one a message (`expect(\"why it holds\")`) or return an `Error`:")
            problems += [f"  {name}:{line}  {code[:100]}" for line, code in sites]
    for name, count in allowed.items():
        if len(found.get(name, ())) < count:
            problems.append(f"{name}: {len(found.get(name, ()))} left; lower its number in scripts/{LIMITS.name}")
    if problems:
        print("\n".join(problems))
        return 1
    print(f"no new panic without a message; {sum(map(len, found.values()))} old ones in {len(found)} files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
