#!/usr/bin/env python3
"""Moves C and C++ sources that call ponko.h from C ABI 2 to C ABI 3.

    python3 scripts/migrate-abi3.py src/            # say what would change
    python3 scripts/migrate-abi3.py --write src/    # change the files

It does the search and replace part of the guide's "The 1.0 C ABI": every
removed function and renamed constant gets its new name. The names come from that chapter's tables,
so the two can't disagree. For the calls whose struct changed too, it then lists each
place with the struct to use, because the descriptor's header and its
`..._defaults` call are yours to write (the chapter shows one). Until that is
done the compiler complains at those calls: build with
-Werror=incompatible-pointer-types to see all of them.

Programs that only use ponko.hpp call no C function, so nothing changes.
"""

import argparse
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CHAPTER = ROOT / "book/src/c-abi-1.0.md"
SUFFIXES = {".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hh", ".m", ".mm"}
NAME = re.compile(r"\b(?:ponko|PONKO)_\w+")


def tables(chapter):
    """old name -> (new name, what else changes) from the chapter's tables."""
    found, inside = {}, False
    for line in chapter.splitlines():
        if line.startswith(("| Removed in ABI 3", "| Renamed constant")):
            inside = True
        elif not line.startswith("|"):
            inside = False
        elif inside and not line.startswith("|---"):
            old, new, *what = [c.strip() for c in line.strip("|").split("|")]
            found[NAME.search(old)[0]] = (NAME.search(new)[0], what[0].replace("`", "") if what else "")
    return found


def migrate(text, names):
    """The new text, and (line, old, new, what) for each call it renamed."""
    seen = []

    def rename(match):
        if match[0] not in names:
            return match[0]
        new, what = names[match[0]]
        seen.append((text.count("\n", 0, match.start()) + 1, match[0], new, what))
        return new

    return NAME.sub(rename, text), seen


def selftest():
    names = tables(CHAPTER.read_text())
    assert len(names) >= 59, f"only {len(names)} names in {CHAPTER}"
    old = "ponko_ctx_lighting(ctx, &l);\nponko_ctx_lighting_ex(ctx, &x); my_ponko_ctx_lighting();\nponko_get_collider_ex(w, e, &c);\n"
    new, seen = migrate(old, names)
    assert new == (
        "ponko_ctx_lighting_ex(ctx, &l);\nponko_ctx_lighting_ex(ctx, &x); my_ponko_ctx_lighting();\n"
        "ponko_collider_ex(w, e, &c);\n"
    ), new
    assert [(line, name) for line, name, _, _ in seen] == [(1, "ponko_ctx_lighting"), (3, "ponko_get_collider_ex")]
    assert migrate(new, names) == (new, []), "a second run changes nothing"
    print(f"migrate-abi3: {len(names)} names, ok")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("paths", nargs="*", type=pathlib.Path, help="files, or folders to search for C and C++ files")
    parser.add_argument("--write", action="store_true", help="change the files (the default only lists the changes)")
    parser.add_argument("--selftest", action="store_true", help="check the script and the chapter's tables")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    if not args.paths:
        parser.error("give the files or folders to move")
    names = tables(CHAPTER.read_text())
    files = []
    for path in args.paths:
        if not path.exists():
            parser.error(f"{path} doesn't exist")
        files += sorted(p for p in path.rglob("*") if p.suffix in SUFFIXES) if path.is_dir() else [path]
    total = 0
    for path in files:
        text = path.read_bytes().decode("utf-8", "surrogateescape")
        new, seen = migrate(text, names)
        total += len(seen)
        if args.write and seen:
            path.write_bytes(new.encode("utf-8", "surrogateescape"))
        for line, old, name, what in seen:
            print(f"{path}:{line}: {old} -> {name}" + (f": {what}" if what else ""))
    print(f"{total} names in {len(files)} files" + ("" if args.write or not total else "; --write changes them"))


if __name__ == "__main__":
    sys.exit(main())
