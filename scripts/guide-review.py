#!/usr/bin/env python3
"""Keep the record of which guide chapters were read against which release.

book/src/check-results/guide-review.md holds one table with one row per
chapter of the guide (book/src/SUMMARY.md, in its order):

    | Chapter | Reviewed for | Commit | By | Findings | Fixes |
    |---|---|---|---|---|---|
    | `navigation3d.md` | 0.2.1 | `4479471e` | agent (Claude) | ... | #1020 |
    | `ai.md` | — | | | | |

A review means someone (a person or an agent, named in "By") read the whole
chapter against the code at "Commit": every number, default, limit and
"always"/"never" against the source, every snippet compiled, every command
run, every link followed, the pictures and the maturity level against the
evidence. "Reviewed for" is the release that code becomes. A chapter not
reviewed yet has `—` there and the other cells empty. A newer review replaces
the row; git keeps the history.

    python3 scripts/guide-review.py            # the table matches the book (the `book` check)
    python3 scripts/guide-review.py --stale    # chapters not reviewed for the current minor; exit 1 if any
    python3 scripts/guide-review.py --changed  # reviewed chapters whose text or cited files moved since
    python3 scripts/guide-review.py --sync     # add rows for new chapters, drop rows of removed ones
    python3 scripts/guide-review.py --links [chapter.md ...]  # broken links and anchors (after `mdbook build book`)
    python3 scripts/guide-review.py --names [chapter.md ...]  # C, crate, env and Type::member names the release lacks
    python3 scripts/guide-review.py --selftest # the parsing, with made-up input

`--stale` is a release step for a minor (RELEASING.md): it must pass, which
means every chapter was reviewed for this minor. `--changed` is how the next
review stays cheap: a chapter counts as changed when a commit since its
reviewed commit touched the chapter or a file its maturity line cites (the
tests and sources in backticks), so the reviewer re-reads only those.
"""
from pathlib import Path
import re
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import maturity  # noqa: E402  (same directory; chapters() and parse_chapter())

ROOT = maturity.ROOT
BOOK = maturity.BOOK
RECORD = BOOK / "check-results" / "guide-review.md"
HEADER = "| Chapter | Reviewed for | Commit | By | Findings | Fixes |"
RULE = "|---|---|---|---|---|---|"
NOT_REVIEWED = "—"
VERSION = re.compile(r"^(\d+)\.(\d+)\.(\d+)(?:-[0-9A-Za-z.]+)?$")
COMMIT = re.compile(r"^`?([0-9a-f]{7,40})`?$")
CITED = re.compile(r"`([A-Za-z0-9_./-]+\.[A-Za-z0-9]+)`")


class Problem(Exception):
    pass


def split_row(line):
    """The cells of a Markdown table row, with `\\|` kept inside a cell."""
    inner = line.strip()
    if not (inner.startswith("|") and inner.endswith("|")):
        raise Problem(f"not a table row: {line!r}")
    cells, cell, i = [], "", 1
    while i < len(inner) - 1:
        if inner[i] == "\\" and inner[i + 1] == "|":
            cell += "\\|"
            i += 2
            continue
        if inner[i] == "|":
            cells.append(cell.strip())
            cell = ""
        else:
            cell += inner[i]
        i += 1
    cells.append(cell.strip())
    return cells


def parse_record(text):
    """{chapter: row dict} and the chapter order, from the record's text."""
    lines = text.split("\n")
    try:
        start = lines.index(HEADER)
    except ValueError:
        raise Problem(f"no table header `{HEADER}`")
    if start + 1 >= len(lines) or lines[start + 1].strip() != RULE:
        raise Problem(f"the header must be followed by `{RULE}`")
    rows, order = {}, []
    for n, line in enumerate(lines[start + 2 :], start + 3):
        if not line.strip():
            break
        cells = split_row(line)
        if len(cells) != 6:
            raise Problem(f"line {n}: {len(cells)} cells, want 6")
        chapter, version, commit, by, findings, fixes = cells
        m = re.fullmatch(r"`([^`]+\.md)`", chapter)
        if not m:
            raise Problem(f"line {n}: the chapter cell must be a path in backticks, like `ai.md`")
        chapter = m.group(1)
        if chapter in rows:
            raise Problem(f"line {n}: `{chapter}` has two rows")
        row = {"line": n, "version": version, "commit": "", "by": by, "findings": findings, "fixes": fixes}
        if version == NOT_REVIEWED:
            if commit or by or findings or fixes:
                raise Problem(f"line {n}: `{chapter}` is not reviewed (`{NOT_REVIEWED}`) but has other cells filled")
        else:
            if not VERSION.match(version):
                raise Problem(f"line {n}: `{chapter}`: {version!r} is not a release like 0.2.1 (or `{NOT_REVIEWED}`)")
            cm = COMMIT.match(commit)
            if not cm:
                raise Problem(f"line {n}: `{chapter}`: the commit must be a hash in backticks")
            row["commit"] = cm.group(1)
            if not by:
                raise Problem(f"line {n}: `{chapter}`: say who reviewed it (a person or an agent)")
            if not findings:
                raise Problem(f"line {n}: `{chapter}`: say what was found (`none` when nothing)")
        rows[chapter] = row
        order.append(chapter)
    return rows, order


def minor(version):
    m = VERSION.match(version)
    return (int(m.group(1)), int(m.group(2))) if m else None


def current_version():
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'^\[package\][^\[]*?^version = "([^"]+)"', cargo, re.M | re.S)
    if not m:
        raise SystemExit("guide-review.py: no [package] version in Cargo.toml")
    return m.group(1)


def check(rows, order, chapters):
    """Problems where the table disagrees with SUMMARY.md."""
    problems = []
    for c in chapters:
        if c not in rows:
            problems.append(f"`{c}` is in SUMMARY.md but has no row (run --sync)")
    for c in order:
        if c not in chapters:
            problems.append(f"`{c}` has a row but is not in SUMMARY.md (run --sync)")
    listed = [c for c in order if c in chapters]
    wanted = [c for c in chapters if c in rows]
    if listed == wanted and not problems:
        return problems
    if listed != wanted and not problems:
        problems.append("the rows are not in SUMMARY.md's order (run --sync)")
    return problems


def stale(rows, chapters, current):
    """Chapters whose last review is for an older minor than `current`, or none."""
    want = minor(current)
    out = []
    for c in chapters:
        row = rows.get(c)
        if row is None or row["version"] == NOT_REVIEWED:
            out.append((c, "never reviewed"))
        elif minor(row["version"]) < want:
            out.append((c, f"last reviewed for {row['version']}"))
    return out


def cited_files(chapter):
    """The chapter and the existing files its maturity line names in backticks."""
    files = [str((BOOK / chapter).relative_to(ROOT))]
    try:
        _, body = maturity.parse_chapter((BOOK / chapter).read_text(encoding="utf-8"))
    except (maturity.Problem, OSError):
        return files
    for path in CITED.findall(body):
        for base in (ROOT, BOOK):
            p = base / path
            if p.is_file():
                files.append(str(p.relative_to(ROOT)))
                break
    return files


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True)


def changed(rows, chapters):
    """(chapter, commits since review, files touched) for reviewed chapters that moved."""
    out = []
    for c in chapters:
        row = rows.get(c)
        if not row or row["version"] == NOT_REVIEWED:
            continue
        files = cited_files(c)
        log = git("log", "--format=%h", f"{row['commit']}..HEAD", "--", *files)
        if log.returncode != 0:
            out.append((c, None, [f"commit {row['commit']} unknown: {log.stderr.strip()}"]))
            continue
        commits = log.stdout.split()
        if commits:
            names = git("diff", "--name-only", f"{row['commit']}..HEAD", "--", *files).stdout.split()
            out.append((c, len(commits), names))
    return out


LINK = re.compile(r"(?<!\!)\[[^\]]*\]\(([^)\s]+)\)")
ANCHOR_ID = re.compile(r'\bid="([^"]+)"')


def broken_links(chapter, html_dir):
    """Relative links of a chapter whose file or `#anchor` is missing from the built book."""
    src = BOOK / chapter
    text = src.read_text(encoding="utf-8")
    text = re.sub(r"```.*?```", "", text, flags=re.S)
    ids_cache = {}

    def ids(html):
        if html not in ids_cache:
            ids_cache[html] = set(ANCHOR_ID.findall(html.read_text(encoding="utf-8"))) if html.is_file() else None
        return ids_cache[html]

    out = []
    for target in LINK.findall(text):
        if re.match(r"^[a-z]+:", target):
            continue
        path, _, anchor = target.partition("#")
        if path and not path.endswith((".md", ".html")):
            # A file outside the book (a script, an example): it must exist.
            if not (src.parent / path).resolve().exists():
                out.append(f"{target}: no such file")
            continue
        md = (src.parent / path).resolve() if path else src.resolve()
        if path and not md.exists():
            out.append(f"{target}: no such page")
            continue
        if anchor:
            try:
                rel = md.relative_to(BOOK.resolve())
            except ValueError:
                continue
            found = ids(html_dir / rel.with_suffix(".html"))
            if found is None:
                out.append(f"{target}: page not built (run `mdbook build book`)")
            elif anchor not in found:
                out.append(f"{target}: no heading `#{anchor}` there")
    return out


C_NAME = re.compile(r"\b(ponko_[a-z0-9_]*[a-z0-9]|PONKO_[A-Z0-9_]*[A-Z0-9]|Ponko[A-Z][A-Za-z0-9]+)\b")
RUST_MEMBER = re.compile(r"\b([A-Z][A-Za-z0-9_]*)::([a-z_][a-z0-9_]*)\b")
GENERICS = re.compile(r"<[^<>]*>")
# Names a chapter may use that no snapshot lists: std, glam and other crates'
# items, and made-up types of the examples.
FOREIGN = {"Default", "Vec", "Duration", "Instant", "Quat", "Vec2", "Vec3", "Vec4", "Mat4", "String", "Box", "Arc", "Option", "Result"}


def known_names():
    """(C names, Rust `Type::member` pairs) the release has, for `--names`."""
    c_names = set()
    for header in (ROOT / "include").rglob("*.h*"):
        c_names.update(C_NAME.findall(header.read_text(encoding="utf-8")))
    c_names.update(p.name for p in (ROOT / "crates").iterdir() if p.is_dir())
    pairs = set()
    for snapshot in (ROOT / "api").rglob("*.txt"):
        for line in snapshot.read_text(encoding="utf-8").split("\n"):
            while GENERICS.search(line):
                line = GENERICS.sub("", line)
            for path in re.findall(r"[A-Za-z_][A-Za-z_0-9]*(?:::[A-Za-z_][A-Za-z_0-9]*)+", line):
                segs = path.split("::")
                pairs.update(zip(segs, segs[1:]))
    return c_names, pairs


def unknown_names(chapter, c_names, pairs):
    """Names in a chapter's inline code that the release doesn't have: C calls,
    environment variables, crates (`ponko_*`, `PONKO_*`, `Ponko*`) missing from
    the headers and the repository, and Rust `Type::member` missing from the
    API snapshots (api/). Code blocks are compiled by other checks."""
    text = re.sub(r"```.*?```", "", (BOOK / chapter).read_text(encoding="utf-8"), flags=re.S)
    out = set()
    for code in re.findall(r"`([^`\n]+)`", text):
        for name in C_NAME.findall(code):
            if name not in c_names and not repo_mentions(name):
                out.add(name)
        for a, b in RUST_MEMBER.findall(code):
            if (a, b) not in pairs and a not in FOREIGN and not source_has(a, b):
                out.add(f"{a}::{b}")
    return sorted(out)


_mentions = {}


def repo_mentions(name):
    """True when a file outside the guide names it (an environment variable, a test helper)."""
    if name not in _mentions:
        r = git("grep", "-l", "-w", "-F", name, "--", ".", ":!book", ":!CHANGELOG.md", ":!changelog.d")
        _mentions[name] = bool(r.stdout.strip())
    return _mentions[name]


def source_has(type_name, member):
    """True when the sources define `member` on a type of that name (a platform-only
    item the snapshots leave out, an example's own type)."""
    key = f"{type_name}::{member}"
    if key not in _mentions:
        r = git("grep", "-l", "-E", rf"(struct|enum|type|trait) {type_name}([^A-Za-z0-9_]|$)", "--", "src", "crates", "examples", "tests")
        files = r.stdout.split()
        hit = False
        if files and member in ("default", "new", "from"):
            hit = True  # derived or trait items the grep below can't see
        elif files:
            m = git("grep", "-l", "-E", rf"(fn|const|pub) {member}([^A-Za-z0-9_]|$)", "--", *files)
            hit = bool(m.stdout.strip())
        _mentions[key] = hit
    return _mentions[key]


def sync(text, rows, order, chapters):
    """The record with a row for every chapter, in SUMMARY.md's order."""
    lines = text.split("\n")
    start = lines.index(HEADER)
    end = start + 2
    while end < len(lines) and lines[end].strip():
        end += 1
    by_chapter = {}
    for line in lines[start + 2 : end]:
        m = re.match(r"\|\s*`([^`]+\.md)`", line)
        if m:
            by_chapter[m.group(1)] = line
    body = [by_chapter.get(c, f"| `{c}` | {NOT_REVIEWED} | | | | |") for c in chapters]
    return "\n".join(lines[: start + 2] + body + lines[end:])


def selftest():
    good = "\n".join(
        [
            "intro",
            "",
            HEADER,
            RULE,
            "| `a.md` | 0.2.1 | `abcdef12` | agent | none | |",
            "| `b.md` | — | | | | |",
            "| `c.md` | 0.1.0 | `1234567` | a person | a default was wrong \\| fixed | #1 |",
            "",
            "after",
        ]
    )
    rows, order = parse_record(good)
    assert order == ["a.md", "b.md", "c.md"], order
    assert rows["c.md"]["findings"] == "a default was wrong \\| fixed"
    assert rows["a.md"]["commit"] == "abcdef12"
    assert check(rows, order, ["a.md", "b.md", "c.md"]) == []
    assert any("no row" in p for p in check(rows, order, ["a.md", "b.md", "c.md", "d.md"]))
    assert any("not in SUMMARY" in p for p in check(rows, order, ["a.md", "b.md"]))
    assert any("order" in p for p in check(rows, order, ["b.md", "a.md", "c.md"]))
    assert stale(rows, ["a.md", "b.md", "c.md"], "0.2.0") == [
        ("b.md", "never reviewed"),
        ("c.md", "last reviewed for 0.1.0"),
    ]
    assert stale(rows, ["a.md"], "0.3.0") == [("a.md", "last reviewed for 0.2.1")]
    synced = sync(good, rows, order, ["d.md", "a.md", "c.md"])
    r2, o2 = parse_record(synced)
    assert o2 == ["d.md", "a.md", "c.md"] and r2["d.md"]["version"] == NOT_REVIEWED
    assert synced.endswith("after")
    for bad, why in [
        ("| `a.md` | 0.2 | `abcdef1` | x | none | |", "not a release"),
        ("| `a.md` | 0.2.1 | abc | x | none | |", "hash"),
        ("| `a.md` | 0.2.1 | `abcdef1` | | none | |", "who reviewed"),
        ("| `a.md` | 0.2.1 | `abcdef1` | x | | |", "what was found"),
        ("| `a.md` | — | `abcdef1` | | | |", "other cells"),
        ("| a.md | — | | | | |", "backticks"),
        ("| `a.md` | — | | | |", "cells"),
    ]:
        try:
            parse_record("\n".join([HEADER, RULE, bad]))
        except Problem as e:
            assert why in str(e), (bad, str(e))
        else:
            raise AssertionError(f"accepted {bad!r}")
    print("guide-review.py: selftest passed")


def main():
    args = sys.argv[1:]
    if args == ["--selftest"]:
        selftest()
        return 0
    if args[:1] == ["--links"]:
        html_dir = ROOT / "book" / "book"
        targets = args[1:] or maturity.chapters()
        bad = 0
        for c in targets:
            for problem in broken_links(c, html_dir):
                print(f"{c}: {problem}")
                bad += 1
        print(f"guide-review.py: {bad} broken link(s) in {len(targets)} chapter(s)")
        return 1 if bad else 0
    if args[:1] == ["--names"]:
        c_names, pairs = known_names()
        # Migration pages and the Bevy comparison name APIs this release doesn't have on purpose.
        targets = args[1:] or [c for c in maturity.chapters() if not re.match(r"(migrating-to-|from-bevy)", c)]
        bad = 0
        for c in targets:
            for name in unknown_names(c, c_names, pairs):
                print(f"{c}: `{name}` is not in the headers, the API snapshots or the sources")
                bad += 1
        print(f"guide-review.py: {bad} unknown name(s) in {len(targets)} chapter(s)")
        return 1 if bad else 0
    if args not in ([], ["--stale"], ["--changed"], ["--sync"]):
        print(__doc__)
        return 2
    chapters = maturity.chapters()
    text = RECORD.read_text(encoding="utf-8")
    try:
        rows, order = parse_record(text)
    except Problem as e:
        print(f"{RECORD.relative_to(ROOT)}: {e}")
        return 1
    if args == ["--sync"]:
        RECORD.write_text(sync(text, rows, order, chapters), encoding="utf-8")
        print(f"guide-review.py: wrote {RECORD.relative_to(ROOT)}")
        return 0
    problems = check(rows, order, chapters)
    for c in order:
        row = rows[c]
        if row["commit"] and git("cat-file", "-e", f"{row['commit']}^{{commit}}").returncode != 0:
            problems.append(f"`{c}`: commit {row['commit']} is not in this repository")
    if problems:
        for p in problems:
            print(f"{RECORD.relative_to(ROOT)}: {p}")
        return 1
    if args == ["--stale"]:
        current = current_version()
        out = stale(rows, chapters, current)
        for c, why in out:
            print(f"{c}: {why}")
        print(f"guide-review.py: {len(out)} of {len(chapters)} chapters not reviewed for {'.'.join(map(str, minor(current)))}")
        return 1 if out else 0
    if args == ["--changed"]:
        out = changed(rows, chapters)
        for c, n, files in out:
            if n is None:
                print(f"{c}: {files[0]}")
            else:
                print(f"{c}: {n} commit(s) since review; {', '.join(files)}")
        print(f"guide-review.py: {len(out)} reviewed chapter(s) changed since their review")
        return 0
    reviewed = sum(1 for c in chapters if rows[c]["version"] != NOT_REVIEWED)
    print(f"guide-review.py: {len(chapters)} chapters, {reviewed} with a review on record")
    return 0


if __name__ == "__main__":
    sys.exit(main())
