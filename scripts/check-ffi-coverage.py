#!/usr/bin/env python3
"""Fail when a C ABI export has no test and no reasoned allowlist entry.

An export (`extern "C" fn` in crates/ponko_ffi/src) counts as tested when its
name appears, outside comments and string literals
(a name in a message or a path is not a call), in an FFI test
(crates/ponko_ffi/tests/*.rs) or a native suite (examples/cpp/*.c, *.cpp).
Doctests in src/ don't count: most only pass a null pointer.

The functions that cannot be tested on a headless machine (they need a real
window, a GPU frame or a Steam client) are listed with a reason in
scripts/ffi-coverage-allowlist.txt. The check fails when
  - an export is untested and not on the allowlist (the count went up),
  - an allowlist entry is now tested or no longer exists (shrink the list),
  - an allowlist entry has no reason or appears twice.

A call through the C++ wrapper counts: `ponko_x` is tested when a test names a
function of include/ponko.hpp that calls it and has a name of two or more words
(`clear` could be anything's).

It also reads the "Still Rust-only" table of book/src/c-cpp.md: each Rust item
there still exists, its chapter exists and mentions it, and no C function of
its own has appeared for it.

And the other way round: a public method of `Ctx` or `Game` that ponko.h and
ponko.hpp have no function for is a row of that table, or a line with its
reason in scripts/rust-only-methods.txt when C and C++ do it another way or
have no use for it.

    python3 scripts/check-ffi-coverage.py          # check
    python3 scripts/check-ffi-coverage.py --list   # print the untested exports
"""
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent.parent
ALLOWLIST = ROOT / 'scripts' / 'ffi-coverage-allowlist.txt'
RUST_ONLY = ROOT / 'scripts' / 'rust-only-methods.txt'
GUIDE = ROOT / 'book' / 'src' / 'c-cpp.md'
BOOK = ROOT / 'book' / 'src'
HEADER = ROOT / 'include' / 'ponko.h'
WRAPPER = ROOT / 'include' / 'ponko.hpp'
EXPORT = re.compile(r'extern "C" fn ([a-z0-9_]+)')
# What is not code: raw strings (Rust and C++), ordinary strings (Rust and C), character
# literals (so '"' does not start a string), block comments and line comments.
# Strings and characters are blanked, comments dropped, so only calls remain.
NOT_CODE = re.compile(
    r"""(?P<raw>b?r(?P<hashes>\#*)".*?"(?P=hashes))"""
    r"""|(?P<cpp>R"(?P<mark>\w*)\(.*?\)(?P=mark)")"""
    r"""|(?P<char>'(?:\\.|[^'\\\n])')"""
    r"""|(?P<string>b?c?"(?:\\.|[^"\\])*")"""
    r"""|(?P<block>/\*.*?\*/)"""
    r"""|(?P<line>//[^\n]*)""",
    re.DOTALL,
)


def code_only(text):
    def blank(match):
        if match.lastgroup in ('block', 'line'):
            return ' '
        return '""'
    return NOT_CODE.sub(blank, text)


def exports():
    names = set()
    for source in sorted((ROOT / 'crates/ponko_ffi/src').rglob('*.rs')):
        names.update(EXPORT.findall(source.read_text(encoding='utf-8')))
    return names


def test_text():
    files = sorted((ROOT / 'crates/ponko_ffi/tests').glob('*.rs'))
    files += sorted((ROOT / 'examples/cpp').glob('*.c')) + sorted((ROOT / 'examples/cpp').glob('*.cpp'))
    return '\n'.join(code_only(f.read_text(encoding='utf-8')) for f in files)


def wrappers():
    """{C function: names of the ponko.hpp functions that call it}."""
    keywords = {'if', 'for', 'while', 'switch', 'catch', 'return', 'sizeof', 'decltype', 'noexcept', 'requires'}
    found, blocks, start, inside = {}, [], 0, 0
    text = re.sub(r'(?m)^\s*#(?:.*\\\n)*.*$', '', code_only(WRAPPER.read_text(encoding='utf-8')))
    # A block belongs to the first name before a parenthesis in its head, or
    # to the block around it (an `if`, a lambda, an initializer).
    for token in re.finditer(r'[(){};]|\bponko_[a-z0-9_]+', text):
        if token[0] in '()':
            inside += 1 if token[0] == '(' else -1
            continue
        if inside and token[0] in '{};':
            continue
        if token[0] == '{':
            head = re.sub(r'^\s*(?:template\s*<[^{]*?>\s*\n|(?:public|private|protected)\s*:)', '', text[start:token.start()])
            of_type = re.match(r'\s*(?:class|struct|union|enum|namespace)\b', head)
            names = [] if of_type else [n for n in re.findall(r'(\w+)\s*\(', head) if n not in keywords]
            outer = blocks[-1] if blocks else None
            blocks.append(outer or (names[0] if names else None))
        elif token[0] == '}':
            if blocks:
                blocks.pop()
        elif token[0] != ';':
            found.setdefault(token[0], set()).add(blocks[-1] if blocks else None)
            continue
        start = token.end()
    return found


def untested(names, text):
    words = set(re.findall(r'\w+', text))
    # Only wrappers whose name has two or more words: a call of `clear` or
    # `draw` may be of anything.
    called = {name for name in re.findall(r'\b(\w+)\s*(?:<[^<>;]*>)?\(', text) if '_' in name}
    through = wrappers()
    return {name for name in names if name not in words and not through.get(name, set()) & called}


def reasons(file):
    """({name: reason}, problems) of a list of `name  # reason` lines."""
    entries, problems = {}, []
    for number, line in enumerate(file.read_text(encoding='utf-8').splitlines(), 1):
        if not line.strip() or line.lstrip().startswith('#'):
            continue
        name, _, reason = line.partition('#')
        name = name.strip()
        if not reason.strip():
            problems.append(f'{file.name}:{number}: {name} has no reason after "#"')
        if name in entries:
            problems.append(f'{file.name}:{number}: {name} is listed twice')
        entries[name] = reason.strip()
    return entries, problems


def rust_only_table():
    """{name: chapter file} for the first table after "## Still Rust-only"."""
    lines = GUIDE.read_text(encoding='utf-8').split('## Still Rust-only', 1)[1].splitlines()
    rows, started = {}, False
    for line in lines:
        if line.startswith('|'):
            started = True
            cells = [c.strip() for c in line.strip().strip('|').split('|')]
            if len(cells) < 3 or cells[0].startswith(('Rust feature', '---')):
                continue
            link = re.search(r'\(([a-z0-9/-]+\.md)(?:#[^)]*)?\)', cells[1])
            for name in re.findall(r'`([^`]+)`', cells[0]):
                rows[name] = link.group(1) if link else None
        elif started:
            break
    return rows


def snake(name):
    return re.sub(r'(?<=[a-z0-9])(?=[A-Z])', '_', name).lower()


def rust_sources():
    folders = ('src', 'crates/ponko_base/src', 'crates/ponko_audio/src', 'crates/ponko_input/src', 'crates/ponko_text/src', 'crates/ponko_ui/src', 'crates/ponko_world/src', 'crates/ponko_nav/src', 'crates/ponko_physics/src', 'crates/ponko_anim/src', 'crates/ponko_net/src', 'crates/ponko_reflect/src', 'crates/ponko_render/src', 'crates/ponko_ecs/src')
    files = [f for folder in folders for f in (ROOT / folder).rglob('*.rs')]
    return '\n'.join(f.read_text(encoding='utf-8') for f in files)


def c_function_for(name, header):
    """The C function of ponko.h named for Rust item `name`, or None.

    Only names of two or more words count (`font` or `get` would match
    unrelated functions). A method, `Type::method`, counts only a function of
    its type's C family (one whose name holds the type's words, as
    `ponko_ctx_skeleton2d_look_at` does for `Skeleton::look_at`) when the
    header has such a family: other types' functions of the same name are
    not its binding (`ponko_ctx_two_bone_ik` is the 3D skeleton's).
    """
    *owner, last = name.split('::')
    words = snake(last)
    if '_' not in words:
        return None
    functions = re.findall(rf'\bponko_(?:\w*_)?{words}(?:_\w*)?\b', header, re.IGNORECASE)
    if owner:
        family = snake(owner[-1])
        own = [f for f in functions if family in f.lower()]
        if own or re.search(rf'\bponko_\w*{family}\w*\s*\(', header, re.IGNORECASE):
            functions = own
    return functions[0] if functions else None


def rust_only_problems():
    problems = []
    words = set(re.findall(r'\w+', rust_sources()))
    header = HEADER.read_text(encoding='utf-8')
    for name, chapter in sorted(rust_only_table().items()):
        last = name.split('::')[-1]
        where = f'{name} ("Still Rust-only" in book/src/c-cpp.md)'
        if last not in words:
            problems.append(f'{where}: nothing called {last} in the Rust source any more; remove it from the table.')
        if chapter is None:
            problems.append(f'{where}: the row has no link to its chapter.')
        elif not (BOOK / chapter).exists():
            problems.append(f'{where}: {chapter} does not exist.')
        elif not re.search(rf'\b{last}\b', (BOOK / chapter).read_text(encoding='utf-8')):
            problems.append(f'{where}: {chapter} never mentions {last}.')
        if bound := c_function_for(name, header):
            problems.append(f'{where}: ponko.h has a function named for it now ({bound}). Bind it in C++ too, then '
                            f'remove it from the table.')
    return problems


def methods():
    """`Ctx::x` and `Game::x`: the public methods the docs show."""
    found = set()
    for source in sorted((ROOT / 'src').rglob('*.rs')):
        owner, hidden = None, False
        for line in source.read_text(encoding='utf-8').splitlines():
            if block := re.match(r'impl(?:<[^>{]*>)?\s+(?:crate::(?:\w+::)*)?(Ctx|Game)\s*\{', line):
                owner = block[1]
            elif line.startswith('}'):
                owner = None
            elif not owner:
                continue
            elif 'doc(hidden)' in line:
                hidden = True
            elif method := re.match(r'    (pub )?(?:const |unsafe )?fn (\w+)', line):
                if method[1] and not hidden and not method[2].startswith('bench_'):
                    found.add(f'{owner}::{method[2]}')
                hidden = False
    return found


def unbound_problems():
    """Methods of `Ctx` and `Game` that C and C++ lack and nothing says so."""
    functions = re.findall(r'\bponko_\w+(?=\()', HEADER.read_text(encoding='utf-8'))
    wrapped = set(re.findall(r'\b(\w+)\s*(?:<[^<>;]*>)?\(', code_only(WRAPPER.read_text(encoding='utf-8'))))
    table = {name.split('::')[-1] for name in rust_only_table()}
    listed, problems = reasons(RUST_ONLY)
    found = methods()
    missing = set()
    for name in found:
        last = name.split('::')[1]
        # `try_x` is `x` in C: every function returns a status.
        base = last.removeprefix('try_')
        if base not in wrapped and last not in table \
                and not any(re.search(rf'_{base}(?:_|$)', f) for f in functions):
            missing.add(name)
    for name in sorted(missing - listed.keys()):
        problems.append(f'{name}: C and C++ have no function for it. Bind it, or add it to the "Still Rust-only" '
                        f'table of book/src/c-cpp.md; if they do it another way, to scripts/{RUST_ONLY.name}.')
    for name in sorted(listed.keys() - missing):
        why = 'is bound or in the table now' if name in found else 'no longer exists'
        problems.append(f'{name}: on scripts/{RUST_ONLY.name}, but it {why}; remove the entry.')
    return problems


def main():
    names = exports()
    missing = untested(names, test_text())
    if '--list' in sys.argv:
        print('\n'.join(sorted(missing)))
        print(f'{len(missing)} of {len(names)} exports have no test', file=sys.stderr)
        return 0
    allowed, problems = reasons(ALLOWLIST)
    for name in sorted(missing - allowed.keys()):
        problems.append(f'{name}: no test calls it and it is not on the allowlist. Test it '
                        f'(crates/ponko_ffi/tests/) or, if it needs a window or Steam, add it to '
                        f'scripts/{ALLOWLIST.name} with the reason.')
    for name in sorted(allowed.keys() - names):
        problems.append(f'{name}: on the allowlist but not exported any more; remove the entry.')
    for name in sorted((allowed.keys() & names) - missing):
        problems.append(f'{name}: has a test now; remove it from the allowlist.')
    problems += rust_only_problems() + unbound_problems()
    if problems:
        print('\n'.join(problems))
        return 1
    print(f'{len(names) - len(missing)} of {len(names)} C exports are tested; '
          f'{len(missing)} are on the allowlist.')
    return 0


if __name__ == '__main__':
    sys.exit(main())
