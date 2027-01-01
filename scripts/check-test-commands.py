#!/usr/bin/env python3
"""Every written test command names a test that exists.

`cargo test -p ponko --lib some::module` passes when nothing matches: it runs
no test and says ok. So a test that moves to another crate leaves commands
behind that check nothing. This reads the `cargo test` commands of the
scripts, the guide, the other Markdown files and the code's comments, without
compiling anything, and fails when

- a command names a package or a `--test` file that doesn't exist,
- its filter matches no test of the packages and files it names, or
- the tests it matches need a Cargo feature it doesn't turn on.

The tests' names are read from the source: a file's path, its modules and its
`#[test]` functions. A command with a placeholder (`<file>`, `$NAME`) is
checked as far as it is written out.

    python3 scripts/check-test-commands.py [--list]
"""
import re
import shlex
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Options of cargo and of the test program that take a value.
VALUED = {
    '-p', '--package', '-F', '--features', '--test', '--bin', '--example', '--bench', '--target', '--target-dir',
    '--manifest-path', '--profile', '-j', '--jobs', '--exclude', '--color', '--skip', '--test-threads',
}
COMMAND = re.compile(r'cargo (?:\+\S+ )?(?:miri )?test(?= )[^`\n#;|"\\]*')
# A wrapped command goes on after a backslash, and in a comment after the
# next line's comment marks.
WRAPPED = re.compile(r'[ \t]*\\\n[ \t]*(?://[/!]?|#)?[ \t]*')
# In a comment it also wraps without one, before an option.
COMMENT_WRAPPED = re.compile(r'[ \t]*\n[ \t]*(?://[/!]?|#)[ \t]*(?=-)')
# And anywhere inside the backticks of running text.
CODE_WRAPPED = re.compile(r'(?<!`)`(?!`)[^`\n]*cargo [^`\n]*(?:\n(?![ \t]*\n)[^`\n]*){1,3}`')
CFG = re.compile(r'#!?\[cfg\((.*?)\)\]\s*', re.S)


def needed_features(cfg):
    """The features a `cfg` certainly needs (not those in `any` or `not`)."""
    if re.search(r'\b(any|not)\(', cfg):
        return frozenset()
    return frozenset(re.findall(r'feature\s*=\s*"([^"]+)"', cfg))


def attributes_before(text, at):
    """The `cfg` features of the attributes right above `at`."""
    needed = frozenset()
    while True:
        above = re.search(r'#\[([^\n]*)\]\s*$', text[:at])
        if not above:
            return needed
        cfg = re.match(r'cfg\((.*)\)$', above[1], re.S)
        if cfg:
            needed |= needed_features(cfg[1])
        at = above.start()


class Crate:
    """One package: its features and its tests, as `(path, needed features)`."""

    def __init__(self, folder):
        self.folder = folder
        manifest = tomllib.loads((folder / 'Cargo.toml').read_text(encoding='utf-8'))
        self.name = manifest['package']['name']
        self.features = manifest.get('features', {})
        self.required = {t['name']: set(t.get('required-features', [])) for t in manifest.get('test', []) if 'name' in t}
        self.files = {}

    def turned_on(self, asked, default):
        """Every feature that is on when `asked` are."""
        on, queue = set(), list(asked) + (['default'] if default else [])
        while queue:
            feature = queue.pop()
            if feature not in on:
                on.add(feature)
                queue += [f for f in self.features.get(feature, []) if '/' not in f and ':' not in f]
        return on

    def unit_tests(self):
        """The tests of `src/`, found from `lib.rs` and `main.rs` down."""
        if None not in self.files:
            source = self.folder / 'src'
            gates = {}
            paths = sorted(source.rglob('*.rs'))
            for path in paths:
                text = path.read_text(encoding='utf-8')
                inside = module_path(source, path)
                for child in re.finditer(r'^[ \t]*(?:pub(?:\([^)]*\))? )?mod (\w+);', text, re.M):
                    needed = attributes_before(text, child.start())
                    if needed:
                        gates[(*inside, child[1])] = needed
            found = []
            for path in paths:
                inside = module_path(source, path)
                needed = frozenset().union(*(gates.get(inside[:n], ()) for n in range(1, len(inside) + 1)))
                found += tests_of(path, inside, needed)
            self.files[None] = found
        return self.files[None]

    def test_files(self):
        folder = self.folder / 'tests'
        return sorted({p.stem for p in folder.glob('*.rs')} | {p.parent.name for p in folder.glob('*/main.rs')})

    def integration_tests(self, name):
        """The tests of `tests/<name>.rs`, or None without such a file."""
        if name not in self.files:
            folder = self.folder / 'tests'
            main = next((p for p in (folder / f'{name}.rs', folder / name / 'main.rs') if p.is_file()), None)
            if main is None:
                return None
            head = CFG.search(main.read_text(encoding='utf-8'))
            needed = needed_features(head[1]) if head and head[0].startswith('#![') else frozenset()
            needed |= self.required.get(name, set())
            found = tests_of(main, (), needed)
            for path in sorted((folder / name).rglob('*.rs')):
                if path != main:
                    found += tests_of(path, module_path(folder / name, path), needed)
            self.files[name] = found
        return self.files[name]


def module_path(source, path):
    """`src/a/b.rs` and `src/a/b/mod.rs` are `('a', 'b')`."""
    parts = path.relative_to(source).with_suffix('').parts
    return parts[:-1] if parts[-1] in ('mod', 'lib', 'main') else parts


def tests_of(path, inside, needed):
    text = path.read_text(encoding='utf-8')
    names = re.findall(r'#\[test\]\s*(?:#\[[^\n]*\]\s*|//[^\n]*\n\s*|#\[[^\]]*\]\s*)*(?:pub )?fn (\w+)', text)
    if '#[test]' not in text:
        # Without the standard test harness (Cargo.toml: `harness = false`) a
        # file lists its tests itself.
        names = re.findall(r'\bfn (\w+)\(', text)
    modules = [(), *((m,) for m in re.findall(r'^[ \t]*(?:pub(?:\([^)]*\))? )?mod (\w+) \{', text, re.M))]
    return [('::'.join((*inside, *module, name)), needed) for name in names for module in modules]


def commands(text):
    """The commands of a file, as `(line number, command, folder's crate)`."""
    # The text keeps its length in lines: a joined command is found by where
    # it starts.
    joined = WRAPPED.sub(lambda m: ' \0', text)
    joined = CODE_WRAPPED.sub(lambda m: re.sub(r'[ \t]*\n[ \t]*(?://[/!]?|#)?[ \t]*', ' \0', m[0]), joined)
    joined = COMMENT_WRAPPED.sub(lambda m: ' \0', joined)
    for found in COMMAND.finditer(joined):
        before = joined[: found.start()]
        line = before.count('\n') + before.count('\0') + 1
        # `cd crates/x` a few lines above: the command is for that crate.
        moved = re.findall(r'^\s*cd crates/(\w+)', '\n'.join(before.split('\n')[-8:]), re.M)
        yield line, re.sub(r'\s+', ' ', found[0].replace(', \0', ',').replace('\0', '')).strip(), moved[-1] if moved else None


def split(command):
    """The command's words, up to the end of it."""
    try:
        words = shlex.split(command)
    except ValueError:
        words = command.split()
    words = words[words.index('test') + 1:]
    for n, word in enumerate(words):
        if word in ('&&', '||', '>', '2>&1', '&'):
            return words[:n]
    return words


def is_placeholder(word):
    return re.search(r'[<>${}*…]|\.\.\.', word) is not None


def check_command(command, crates, here=None, prose=False):
    """What is wrong with one command, or None."""
    packages, files, filters, asked = [], [], [], []
    default, lib, bins, everything, workspace = True, False, False, False, False
    words = iter(split(command))
    for word in words:
        option, equals, value = word.partition('=')
        if option in VALUED:
            value = value if equals else next(words, '')
            value = value.rstrip('.,:)')
            if option in ('-p', '--package'):
                packages.append(value)
            elif option in ('-F', '--features'):
                asked += re.split(r'[, ]', value)
            elif option == '--test':
                files.append(value)
            elif option == '--bin':
                bins = True
            elif option in ('--example', '--bench'):
                everything = True
        elif word == '--lib':
            lib = True
        elif word == '--bins':
            bins = True
        elif word == '--workspace':
            workspace = True
        elif word == '--no-default-features':
            default = False
        elif word == '--all-features':
            asked.append('*')
        elif word in ('--doc', '--examples', '--benches'):
            return None
        elif not word.startswith('-'):
            filters.append(word.rstrip('.,:)'))
    if prose:
        # After a command in running text come the sentence's own words.
        filters = [f for f in filters if re.fullmatch(r'[\w:]+', f) and ('_' in f or '::' in f)]
    if any(is_placeholder(p) for p in packages):
        return None
    if everything and not (files or lib or bins):
        return None
    for package in packages:
        if package not in crates:
            return f'there is no package {package}'
    if workspace:
        chosen = list(crates.values())
    else:
        chosen = [crates[p] for p in packages or [here or 'ponko']]
    plain = [f for f in files if not is_placeholder(f)]
    for name in plain:
        if all(crate.integration_tests(name) is None for crate in chosen):
            return f'there is no test file {name} in {names(chosen)}'
    if len(plain) != len(files):
        return None
    tests = []
    for crate in chosen:
        mine = [f.split('/', 1)[-1] for f in asked if '/' not in f or f.split('/', 1)[0] == crate.name]
        on = crate.turned_on(mine, default)
        found = []
        if lib or bins or not files:
            found += crate.unit_tests()
        for name in plain if files else [] if (lib or bins) else crate.test_files():
            found += crate.integration_tests(name) or []
        tests += [(path, set() if '*' in asked else needed - on) for path, needed in found]
    for wanted in filters or ['']:
        if is_placeholder(wanted):
            continue
        matching = [missing for path, missing in tests if wanted in path]
        if not matching:
            if wanted:
                return f'no test of {names(chosen)} matches "{wanted}"'
            if files:
                return 'it runs no test'
        elif all(matching) and (wanted or files):
            missing = min(matching, key=len)
            return f'{"its tests" if not wanted else wanted} need the feature {", ".join(sorted(missing))}'
    return None


def names(crates):
    return 'the workspace' if len(crates) > 2 else ' and '.join(crate.name for crate in crates)


def workspace(root):
    members = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8'))['workspace']['members']
    crates = [Crate(root / member) for member in members]
    return {crate.name: crate for crate in crates}


def check(root, files, show=None):
    """The problems of the commands in `files`, as lines."""
    crates, problems = workspace(root), []
    for name in files:
        text = (root / name).read_text(encoding='utf-8')
        if 'cargo ' not in text:
            continue
        for line, command, here in commands(text):
            problem = check_command(command, crates, here, prose=not name.endswith('.yml'))
            if show:
                show(f'{name}:{line}: {command}')
            if problem:
                problems.append(f'{name}:{line}: {problem}\n    {command}')
    return problems


def main():
    listed = subprocess.run(
        ['git', 'ls-files', '-z', '*.md', '*.rs', '*.yml', '*.sh', '*.txt', '*.toml'],
        cwd=ROOT, check=True, capture_output=True,
    ).stdout.decode().split('\0')
    # The changelog tells what was run then.
    files = [f for f in listed if f and not f.endswith('CHANGELOG.md') and (ROOT / f).is_file()]
    problems = check(ROOT, files, print if '--list' in sys.argv else None)
    for problem in problems:
        print(problem)
    if problems:
        print(f'\n{len(problems)} written test commands run nothing: name the crate, the file and the features the tests are in now.')
        return 1
    print('every written test command names tests that exist')
    return 0


if __name__ == '__main__':
    sys.exit(main())
