#!/usr/bin/env python3
"""Check the published crates for semver breaks (the `semver` job of checks.yml).

    semver-checks.py run [--base BRANCH] [--breaking]
    semver-checks.py selftest   # check the decisions with made-up input
    semver-checks.py ffi-growth OUTPUT REV   # classify a saved ponko_ffi run against REV

`cargo semver-checks` compares the public API of each published crate with
the last release on crates.io. What a break means depends on the branch:

  release-*  A patch release must not break anything: every break fails.
  anything   Breaks since the last release pile up on `main` until the next
  else       minor release, so "there is a break" says nothing about this
             change. The crates.io comparison is therefore only the report.
             What gates is the break this change adds, found by comparing
             with the commit it is based on. It passes only with the
             `breaking` label and a changelog fragment that has a
             `### Breaking changes` section (MAINTAINING.md, "Semver checks").
             The other way round, a pull request with the `breaking` label
             must carry such a fragment, whether or not the tool found a
             break: the label promises a migration note, and the tool does
             not see every break (behaviour, defaults).

From 1.0 on (the newest `v*` tag is 1.0.0 or later), a break this change
adds on `main` also needs `main`'s version to be the next major already:
only a major release breaks (STABILITY.md, "After 1.0"). Before 1.0 the
label and the fragment decide alone.

Versioned C descriptors grow by design (STABILITY.md, "Versioned
descriptors"), and `ponko_ffi`'s versions cover its C ABI, not its Rust API:
a `ponko_ffi` struct that starts with `struct_size` and `version` and gains
fields only at its end, and a `#[repr(C)]` enum that gains values only after
its last one, are `C ABI growth`, not a break. Both are checked against the
crate's source in the release the tool compared with (the `v*` tag of the
crates.io release, or the commit the change is based on): every old value
keeps its number, every old field its place and type, and the descriptor's
version table (`impl Versioned`, `len_of`) still reads every version it read
before, the same way, plus a new one. A field or value added anywhere else,
or to any other type, a renumbered value, a dropped version, or a release
whose source can't be read, is still a break.

A change that removes a struct field the last release never had (one added
on `main` since the newest `v*` tag) breaks no release: compared with the
commit it is based on, such removals count as `unreleased items removed`.
A field the tag's struct has, or a struct the tag doesn't have in that
file, is still a break.

More generally, a break this change adds is not a break of any release when
the same crate, compared with the newest `v*` tag, breaks nothing: `main`
stays additive after the tag, so only API that no release has can have
changed (`unreleased API only`). The tag comparison runs only for a crate
this change would otherwise fail, and a tool error is never excused.

Experimental items (scripts/experimental-api.txt) are outside the promise: a
crate whose every `Failed in:` line names a listed item (or a listed cargo
feature) counts as `experimental`, not as a break, and the report says so.
One failure on a covered item makes it a break again, reported with only the
covered failures. A name the tool prints that a covered item shares never
excuses a failure (scripts/experimental-api.py, `short_names`).

Which packages and features are checked comes from Cargo: every package
that can be published (not `publish = false`), with the features it builds on
docs.rs (`[package.metadata.docs.rs]`), so a new crate is covered without
touching this file. Crates the tool can't read (proc-macro crates, binaries)
are listed in the report.

`run` checks the current checkout as a change for the branch BRANCH (default
`main`; a `release-*` branch, or a checkout on one, is release mode): the
change is compared with `git merge-base origin/BRANCH HEAD`, so fetch first.
`--breaking` says the pull request carries (or will carry) the `breaking`
label; without it a break this change adds fails, and with it a
`### Breaking changes` fragment is required. Nothing is read from a server.
"""
from fnmatch import fnmatch
import importlib.util
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
LABEL = 'breaking'
HEADING = 'Breaking changes'
RELEASE_BRANCHES = 'release-*'
LIB_KINDS = {'lib', 'rlib', 'dylib', 'cdylib', 'staticlib'}
# `cargo semver-checks` exits 100 when it found a break; any other failure
# is an error (it couldn't build, the crate isn't published, ...).
BREAK_EXIT = 100


# Decisions: plain functions of their input, checked by `selftest`.

def decide_mode(base_ref, ref_name):
    """'release' on a release-* branch (or a pull request into one), else 'main'."""
    return 'release' if fnmatch(base_ref or ref_name or '', RELEASE_BRANCHES) else 'main'


def feature_args(package):
    """The cargo-semver-checks flags for the features the package builds on docs.rs.

    Not the tool's default (every feature but `unstable*`): that would include
    `hotpatch` and `bench-internals`, which are not part of the API.
    """
    docs = ((package.get('metadata') or {}).get('docs') or {}).get('rs') or {}
    if docs.get('all-features'):
        return ['--all-features']
    args = ['--only-explicit-features' if docs.get('no-default-features') else '--default-features']
    if docs.get('features'):
        args += ['--features', ','.join(docs['features'])]
    return args


def skip_reason(package):
    """Why the tool can't read this package, or None."""
    kinds = {kind for target in package['targets'] for kind in target['kind']}
    if 'proc-macro' in kinds:
        return 'proc-macro crate (the tool reads no API from it)'
    if not kinds & LIB_KINDS:
        return 'no library target (binary only, no API)'
    return None


def verdict(mode, breaks, new_breaks, errors, labeled, fragment):
    """(ok, message lines) for the whole run.

    breaks: crates that break against the last release; new_breaks: of those,
    the ones this change breaks (None in release mode, where every break counts).
    """
    lines = []
    if errors:
        return False, [f'`cargo semver-checks` could not check {", ".join(errors)}: '
                       'a label cannot excuse that, fix the error above.']
    if not breaks:
        return True, ['No breaking change against the last release.']
    if mode == 'release':
        return False, [f'Breaking change in {", ".join(breaks)}: a patch release must not '
                       'break the API (STABILITY.md). Fix it on `main` first and carry over a '
                       'change that is compatible, or release it as the next minor.']
    if not new_breaks:
        return True, [f'{", ".join(breaks)} differ from the last release, but not because of '
                      'this change: earlier merged changes announced them. Nothing to do.']
    lines.append(f'This change breaks the API of {", ".join(new_breaks)}.')
    missing = []
    if not labeled:
        missing.append(f'the `{LABEL}` label on the pull request (add it, then run this again '
                       'with --breaking)')
    if not fragment:
        missing.append(f'a changelog fragment with a `### {HEADING}` section naming the replacement')
    if missing:
        return False, lines + ['Missing: ' + ' and '.join(missing) + '.',
                               'Or undo the break: MAINTAINING.md, "Semver checks".']
    return True, lines + [f'Allowed: `{LABEL}` label and a `### {HEADING}` fragment are there.']


def major(version):
    """The major number of `1.2.3`, `v1.2.3` or `1.2.0-rc.1`."""
    return int(version.lstrip('v').split('.')[0])


def major_verdict(version, tag, new_breaks):
    """(ok, message lines) for the rule that holds from 1.0 on: only a major
    release breaks (STABILITY.md, "After 1.0").

    version: the workspace's version on this branch; tag: the newest release
    tag (None without one); new_breaks: the crates this change breaks. Before
    1.0 a minor release may break, and the label and fragment decide alone.
    From 1.0 on, a break this change adds needs `main` to be on the next major
    already (its version's major above the newest release's).
    """
    if not new_breaks or tag is None or major(tag) < 1:
        return True, []
    if major(version) > major(tag):
        return True, [f'Allowed by version: `main` is {version}, the next major after {tag}.']
    return False, [f'This change breaks {", ".join(new_breaks)}, and from 1.0 on only a major release '
                   f'breaks (STABILITY.md, "After 1.0"). `main` is {version} and the newest release '
                   f'{tag}: undo the break (deprecate and add instead), or wait until the maintainers '
                   f'open the next major by setting the version to {major(tag) + 1}.0.0.']


def label_verdict(mode, labeled, fragment):
    """(ok, message lines) for the `breaking` label itself, whatever the tool found.

    The label promises a migration note: a changelog fragment with a
    `### Breaking changes` entry (before/after code, validated by
    `changelog.py --check`). A fragment without the label is only a notice:
    contributors can't add labels, and a reviewer decides.
    """
    if labeled and mode == 'release':
        return False, [f'The `{LABEL}` label is on a pull request into a release branch, '
                       'which must not break the API (STABILITY.md). Target `main` instead.']
    if labeled and not fragment:
        return False, [f'The `{LABEL}` label needs a migration note: add a changelog fragment with a '
                       f'`### {HEADING}` entry (what changed, what to write instead, a before/after '
                       'snippet; changelog.d/README.md), then run this again. Or remove the label '
                       'if nothing breaks.']
    if fragment and not labeled:
        return True, [f'This change has a `### {HEADING}` fragment but no `{LABEL}` label: a '
                      'maintainer should add it.']
    return True, []


def outcome(returncode, output, classify):
    """'ok', 'break', 'experimental' or 'error' for one run of the tool.

    classify(output) returns (covered failures, experimental failures). A
    break with no covered failure, and at least one experimental one, is
    `experimental`: allowed in any release.
    """
    if returncode == 0:
        return 'ok'
    if returncode != BREAK_EXIT:
        return 'error'
    covered, experimental = classify(output)
    return 'experimental' if experimental and not covered else 'break'


# `field PonkoLightingEx.shadow_strength in /path/descriptors.rs:851`
ADDED_FIELD = re.compile(r'^field (\w+)\.(\w+) in (\S+?):\d+$')
GROWS = 'constructible_struct_adds_field'
# `variant PonkoUpscaler:PONKO_UPSCALER_FSR in /path/descriptors_render.rs:201`
ADDED_VALUE = re.compile(r'^variant (\w+):(\w+) in (\S+?):\d+$')
GAINS = 'enum_variant_added'
# `field neutral_band of struct AutoExposure, previously in file
# /repo/target/semver-checks/git-<rev>/<hash>/src/three/post.rs:421`
MISSING_FIELD = re.compile(r'^field (\w+) of struct (\w+), previously in file (\S+?):\d+$')
REMOVES = 'struct_pub_field_missing'
CLONE_PATH = re.compile(r'/target/semver-checks/git-[0-9a-f]+/[0-9a-f]+/(.+)$')


def struct_fields(source, name):
    """The field names of `pub struct name { ... }` in Rust source, in order, or None."""
    fields = struct_layout(source, name)
    return None if fields is None else [field for field, _ in fields]


def struct_layout(source, name):
    """[(field, type)] of `pub struct name { ... }` in Rust source, in order, or None."""
    match = re.search(rf'pub struct {re.escape(name)}\s*\{{(.*?)\n\}}', source, re.S)
    if not match:
        return None
    return [(field, re.sub(r'\s+', '', kind))
            for field, kind in re.findall(r'^\s*pub (\w+)\s*:\s*(.+?),?\s*$', match.group(1), re.M)]


def c_enum_values(source, name):
    """The variant names of `#[repr(C)] pub enum name { ... }`, in order, or None."""
    values = c_enum_numbers(source, name)
    return None if values is None else [value for value, _ in values]


def c_enum_numbers(source, name):
    """[(variant, number)] of `#[repr(C)] pub enum name { ... }`, in order, or None.

    A variant without `= n` is one more than the one before it (0 for the
    first). The number is None when it isn't an integer literal (or follows
    one that isn't): it can't be compared, so it never counts as unchanged.
    """
    match = re.search(rf'#\[repr\(C\)\][^{{}}]*?pub enum {re.escape(name)}\s*\{{(.*?)\n\}}', source, re.S)
    if not match:
        return None
    values, number = [], -1
    for value, literal in re.findall(r'^\s*(\w+)\s*(?:=\s*([^,]*?))?\s*,', match.group(1), re.M):
        if literal:
            try:
                number = int(literal.replace('_', ''), 0)
            except ValueError:
                number = None
        elif number is not None:
            number += 1
        values.append((value, number))
    return values


def grown_at_end(before, after, added):
    """Whether `after` is `before` with exactly the names `added` appended.

    before, after: [(name, detail)] (a struct's fields and types, an enum's
    values and numbers). Everything `before` has keeps its place and its
    detail, which is what C code built against the old header relies on.
    """
    return (before is not None and after is not None and len(after) > len(before)
            and after[:len(before)] == before and all(d is not None for _, d in before)
            and {name for name, _ in after[len(before):]} == added)


def c_enum_growth(failures, current, baseline):
    """The failures that are C enums gaining values after their last one.

    failures: [(lint, line)]; current, baseline: the crate's Rust source now
    and in the release it is compared with (None when that can't be read).
    An enum counts when it is `#[repr(C)]` in both, every value the baseline
    has is still there with the same number, in the same place, and the
    values the tool reports added are exactly the ones after them: C code
    built against the old header is unchanged.
    """
    added = {}
    for lint, line in failures:
        match = ADDED_VALUE.match(line) if lint == GAINS else None
        if match:
            added.setdefault(match.group(1), set()).add(match.group(2))
    growing = set()
    for enum, values in added.items():
        if baseline is not None and grown_at_end(c_enum_numbers(baseline, enum),
                                                 c_enum_numbers(current, enum), values):
            growing.add(enum)
    return [(lint, line) for lint, line in failures
            if lint == GAINS and (m := ADDED_VALUE.match(line)) and m.group(1) in growing]


def version_lengths(source, name):
    """{version: how many bytes it covers} from `impl Versioned for name`'s `len_of`, or None.

    The lengths are the match arms' text (`Some(end_of!(Self, msaa: u32))`),
    whitespace removed: an arm that still says the same keeps that version
    readable as before. A table a macro writes isn't read: such a descriptor
    gets an `impl Versioned` of its own before it grows.
    """
    match = re.search(rf'impl Versioned for {re.escape(name)}\s*\{{(.*?)\n\}}', source, re.S)
    if not match:
        return None
    body = match.group(1)
    arms = re.findall(r'^\s*(\d+)\s*=>\s*(.+?),?\s*$', body, re.M)
    # A table of one version: `(v == 1).then_some(len)`, the same as `1 => Some(len)`.
    arms += [(version, f'Some({length})') for version, length
             in re.findall(r'^\s*\(\w+\s*==\s*(\d+)\)\.then_some\((.+)\)\s*$', body, re.M)]
    return {int(version): re.sub(r'\s+', '', length) for version, length in arms} or None


def descriptor_growth(failures, current, baseline):
    """The failures that are versioned descriptors growing at their end.

    failures: [(lint, line)]; current, baseline: the crate's Rust source now
    and in the release it is compared with (None when that can't be read).
    A struct counts when its first fields are `struct_size` and `version` (a
    versioned descriptor), every field the baseline has is still there with
    its type, in its place, the fields the tool reports added are exactly the
    ones after them, and its version table (`impl Versioned`) still reads
    every version the baseline read, the same way, plus a newer one:
    STABILITY.md lets a descriptor grow there, with a new version, and an
    older caller's descriptor must keep working.
    """
    added = {}
    for lint, line in failures:
        match = ADDED_FIELD.match(line) if lint == GROWS else None
        if match:
            added.setdefault(match.group(1), set()).add(match.group(2))
    growing = set()
    for struct, fields in added.items():
        if baseline is None:
            continue
        before, after = struct_layout(baseline, struct), struct_layout(current, struct)
        if not (after and [f for f, _ in after[:2]] == ['struct_size', 'version']
                and before and len(before) > 2 and grown_at_end(before, after, fields)):
            continue
        old, new = version_lengths(baseline, struct), version_lengths(current, struct)
        if old and new and all(new.get(v) == length for v, length in old.items()) \
                and max(new) > max(old):
            growing.add(struct)
    return [(lint, line) for lint, line in failures
            if lint == GROWS and (m := ADDED_FIELD.match(line)) and m.group(1) in growing]


def unreleased_removals(failures, released):
    """The failures that remove a struct field the last release never had.

    failures: [(lint, line)]; released(path) returns a repository file's text
    at the last release tag, or None. A removal counts only when the tag's
    file has the struct and the struct lacks the field.
    """
    found = []
    for lint, line in failures:
        match = MISSING_FIELD.match(line) if lint == REMOVES else None
        path = match and CLONE_PATH.search(match.group(3))
        if not path:
            continue
        source = released(path.group(1))
        fields = struct_fields(source, match.group(2)) if source is not None else None
        if fields is not None and match.group(1) not in fields:
            found.append((lint, line))
    return found


def allowing(classify, allowed):
    """classify, with the failures allowed(covered) returns moved out of the covered ones."""
    def run_it(output):
        covered, experimental = classify(output)
        moved = allowed(covered)
        return [f for f in covered if f not in moved], experimental + moved
    return run_it


def ffi_classifier(classify, current, baseline):
    """classify for `ponko_ffi`: C ABI growth moves out of the covered failures.

    current, baseline: the crate's Rust source now and in the release the
    tool compared it with (None when that can't be read: then nothing is
    growth).
    """
    def run_it(output):
        covered, experimental = classify(output)
        growth = descriptor_growth(covered, current, baseline) + c_enum_growth(covered, current, baseline)
        return [f for f in covered if f not in growth], experimental + growth, growth
    return run_it


# Side effects: cargo, git and gh.

def run(cmd, **kw):
    return subprocess.run(cmd, cwd=ROOT, text=True, encoding='utf-8', **kw)


def packages():
    out = run(['cargo', 'metadata', '--no-deps', '--format-version', '1'],
              capture_output=True, check=True).stdout
    # `publish = false` shows up as `publish: []`.
    return sorted((p for p in json.loads(out)['packages'] if p['publish'] != []),
                  key=lambda p: p['name'])


def group(title):
    print(f'--- {title}', flush=True)


def experimental_api():
    spec = importlib.util.spec_from_file_location('experimental_api', ROOT / 'scripts' / 'experimental-api.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def experimental_classifier():
    """classify(output) for the listed experimental items, from the list and api/."""
    experimental = experimental_api()
    sections = experimental.load_list()
    files = experimental.snapshot_files()
    unstable = [l for sets in files.values() for l in sets.get('experimental', [])]
    covered = [l for sets in files.values() for name, lines in sets.items()
               if name != 'experimental' for l in lines]
    names = experimental.short_names(experimental.item_paths(sections), unstable, covered)
    feature_names = experimental.features(sections)
    return lambda output: experimental.classify(output, names, feature_names)


CLASSIFY = None


def check(package, release_type, baseline, label, released=None):
    """Run the tool on one package: 'ok', 'break', 'experimental', 'unpublished' or 'error'.

    released(path): a file's text at the last release tag, given when the
    baseline is the commit the change is based on (see unreleased_removals).
    """
    global CLASSIFY
    if CLASSIFY is None:
        CLASSIFY = experimental_classifier()
    cmd = ['cargo', 'semver-checks', 'check-release', '-p', package['name'],
           *feature_args(package), '--release-type', release_type, *baseline]
    group(f'{label}: {package["name"]} ({" ".join(cmd[5:])})')
    done = run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    print(done.stdout, end='')
    package['output'] = done.stdout
    classify, growth = CLASSIFY, []
    if package['name'] == 'ponko_ffi':
        src = Path(package['manifest_path']).resolve().parent.relative_to(ROOT) / 'src'
        rev = baseline[baseline.index('--baseline-rev') + 1] if '--baseline-rev' in baseline \
            else registry_tag(done.stdout)
        ffi = ffi_classifier(CLASSIFY, crate_source(src), rev and crate_source(src, rev))
        growth = ffi(done.stdout)[2]
        classify = lambda output: ffi(output)[:2]
    removals = []
    if released is not None:
        removals = unreleased_removals(classify(done.stdout)[0], released)
        classify = allowing(classify, lambda covered: unreleased_removals(covered, released))
    result = outcome(done.returncode, done.stdout, classify)
    kinds = []
    if result == 'experimental' and growth:
        grown = sorted({re.split(r'[.:]', line.split()[1])[0] for _, line in growth})
        print(f'{package["name"]}: C descriptors and enums grew at their end ({", ".join(grown)}), '
              'as STABILITY.md allows: not a break.')
        kinds.append('C ABI growth')
    if result == 'experimental' and removals:
        gone = sorted({'.'.join(MISSING_FIELD.match(line).group(2, 1)) for _, line in removals})
        print(f'{package["name"]}: removes fields the last release never had ({", ".join(gone)}): '
              'not a break of any release.')
        kinds.append('unreleased items removed')
    if kinds:
        return ' + '.join(kinds)
    if result == 'experimental':
        print(f'{package["name"]}: every failure is an experimental item (scripts/experimental-api.txt): '
              'not a break.')
    if result == 'error' and 'not found in registry' in done.stdout:
        print(f'{package["name"]} is not on crates.io yet: nothing to compare with.')
        return 'unpublished'
    return result


# `Checking ponko_ffi v0.2.0-rc.1 -> v0.2.0-rc.2 (minor change)`: baseline first.
CHECKING = re.compile(r'^\s*Checking \S+ v(\S+) -> v\S+', re.M)


def registry_tag(output):
    """The `v*` tag of the crates.io release the tool compared with, or None."""
    match = CHECKING.search(output)
    tag = match and f'v{match.group(1)}'
    if tag and run(['git', 'rev-parse', '--verify', '--quiet', f'{tag}^{{commit}}'],
                   capture_output=True).returncode == 0:
        return tag
    return None


def crate_source(src, rev=None):
    """Every `.rs` file under `src` (relative to the repository), joined: now, or at `rev`.

    None when `rev` has no such directory: then no C ABI growth can be shown.
    """
    if rev is None:
        files = sorted((ROOT / src).rglob('*.rs'))
        return '\n'.join(f.read_text(encoding='utf-8') for f in files)
    names = run(['git', 'ls-tree', '-r', '--name-only', rev, '--', str(src)],
                capture_output=True).stdout.split()
    texts = [run(['git', 'show', f'{rev}:{name}'], capture_output=True).stdout
             for name in sorted(names) if name.endswith('.rs')]
    return '\n'.join(texts) if texts else None


def ffi_growth(output_file, rev):
    """Classify a saved `cargo semver-checks -p ponko_ffi` run against the tag or commit `rev`."""
    output = Path(output_file).read_text(encoding='utf-8')
    src = Path('crates/ponko_ffi/src')
    ffi = ffi_classifier(experimental_classifier(), crate_source(src), crate_source(src, rev))
    covered, _, growth = ffi(output)
    for lint, line in growth:
        print(f'C ABI growth: {lint}: {line}')
    for lint, line in covered:
        print(f'break: {lint}: {line}')
    returncode = BREAK_EXIT if 'Failed in:' in output else 0
    result = outcome(returncode, output, lambda o: ffi(o)[:2])
    print(f'outcome: {result}')
    sys.exit(0 if result in ('ok', 'experimental') else 1)


def current_branch():
    return run(['git', 'branch', '--show-current'], capture_output=True, check=True).stdout.strip()


def newest_tag(base):
    """The newest `v*` tag reachable from `base`, or None without one."""
    tag = run(['git', 'describe', '--tags', '--abbrev=0', '--match', 'v[0-9]*', base],
              capture_output=True)
    return tag.stdout.strip() if tag.returncode == 0 else None


def breaks_no_release(result):
    """Whether a check against the newest tag shows this crate breaks nothing a release had.

    `check` returns 'break' for a break, 'error' when the tool could not run
    (never excused), and 'ok', 'experimental' or a kind of growth otherwise.
    """
    return result not in ('break', 'error')


def release_reader(base, tag=None):
    """released(path) for the newest `v*` tag reachable from `base`, or None without one."""
    tag = tag or newest_tag(base)
    if tag is None:
        return None
    print(f'Fields added since {tag} may be removed: no release has them.')

    def released(path):
        shown = run(['git', 'show', f'{tag}:{path}'], capture_output=True)
        return shown.stdout if shown.returncode == 0 else None
    return released


def base_commit(target):
    """The commit the change is compared with: the one it is based on."""
    return run(['git', 'merge-base', f'origin/{target}', 'HEAD'],
               capture_output=True, check=True).stdout.strip()


def breaking_fragment(base):
    """Whether the change adds or edits a fragment with a Breaking changes section."""
    changed = run(['git', 'diff', '--name-only', '--diff-filter=AM', base, 'HEAD', '--', 'changelog.d'],
                  capture_output=True, check=True).stdout.split()
    if not changed:
        return False
    found = run([sys.executable, 'scripts/changelog.py', '--breaking', *changed],
                capture_output=True, check=True).stdout.split()
    return bool(found)


def failures(package):
    """The lint sections of a failed run, for the report."""
    if CLASSIFY is not None:
        covered, _ = CLASSIFY(package.get('output', ''))
        if covered:
            return '\n'.join(f'{lint}: {line}' for lint, line in covered)
    match = re.search(r'--- failure.*?(?=\n\s*Summary)', package.get('output', ''), re.S)
    return match.group(0).strip() if match else package.get('output', '').strip()[-2000:]


def summary(mode, checked, skipped, results, lines):
    out = [f'## Semver checks ({mode} mode)', '', *lines, '',
           '| Crate | Against the last release | Added by this change |', '|---|---|---|']
    for p in checked:
        name = p['name']
        out.append(f'| `{name}` | {results[name].get("registry", "-")} | {results[name].get("new", "-")} |')
    for p in skipped:
        out.append(f'| `{p["name"]}` | not checked: {skip_reason(p)} | - |')
    for p in checked:
        for key in ('new', 'registry'):
            if results[p['name']].get(key) == 'break':
                out += ['', f'### `{p["name"]}`', '```', failures(p), '```']
                break
    print('\n'.join(out))


def main_run(args):
    branch = current_branch()
    target = branch if fnmatch(branch, RELEASE_BRANCHES) else 'main'
    if '--base' in args:
        index = args.index('--base')
        if index + 1 >= len(args):
            sys.exit('--base needs a branch name')
        target = args[index + 1]
    is_labeled = '--breaking' in args
    mode = decide_mode(target, branch)
    pkgs = packages()
    checked = [p for p in pkgs if not skip_reason(p)]
    skipped = [p for p in pkgs if skip_reason(p)]
    for p in skipped:
        print(f'{p["name"]}: not checked, {skip_reason(p)}')
    results = {p['name']: {} for p in checked}

    # `minor` is what 0.1.0 -> 0.1.x is for a 0.x crate (cargo's rule, which
    # the tool follows): additions pass, breaks fail. `patch` would also fail
    # additions, which STABILITY.md allows in a patch release. A main that
    # still says 0.1.0 is compared as the same.
    for p in checked:
        results[p['name']]['registry'] = check(p, 'minor', [], 'last release')
    breaks = [n for n, r in results.items() if r['registry'] == 'break']
    errors = [n for n, r in results.items() if r['registry'] == 'error']

    base = base_commit(target)
    new_breaks = None
    if mode == 'main' and breaks and not errors:
        print(f'Breaks since the last release: {", ".join(breaks)}. Comparing with {base[:10]} '
              'to see which this change adds.')
        tag = newest_tag(base)
        released = release_reader(base, tag)
        for p in checked:
            if p['name'] in breaks:
                results[p['name']]['new'] = check(p, 'minor', ['--baseline-rev', base], 'before this change',
                                                  released)
                if results[p['name']]['new'] == 'break' and tag:
                    # `main` stays additive after the tag, so a crate with no break against the
                    # tag has none against any release, whatever this change did to what only
                    # `main` has (a type added since the tag and made growable before the
                    # next release, say).
                    against_tag = check(p, 'minor', ['--baseline-rev', tag], f'against {tag}')
                    if breaks_no_release(against_tag):
                        print(f'{p["name"]}: differs from {base[:10]}, but nothing {tag} had is broken: '
                              'only API that no release has changed. Not a break.')
                        results[p['name']]['new'] = 'unreleased API only'
        errors += [n for n, r in results.items() if r.get('new') == 'error']
        new_breaks = [n for n, r in results.items() if r.get('new') == 'break']
    has_fragment = breaking_fragment(base)

    ok, lines = verdict(mode, breaks, new_breaks, errors, is_labeled, has_fragment)
    label_ok, label_lines = label_verdict(mode, is_labeled, has_fragment)
    ok, lines = ok and label_ok, lines + label_lines
    if mode == 'main' and new_breaks:
        version = next(p['version'] for p in pkgs if p['name'] == 'ponko')
        major_ok, major_lines = major_verdict(version, newest_tag(base), new_breaks)
        ok, lines = ok and major_ok, lines + major_lines
    print()
    summary(mode, checked, skipped, results, lines)
    sys.exit(0 if ok else 1)


def selftest():
    assert decide_mode('release-0.1', 'merge') == 'release'
    assert decide_mode(None, 'release-0.2') == 'release'
    assert decide_mode('main', 'merge') == 'main'
    assert decide_mode(None, 'feature/release-notes') == 'main'

    assert feature_args({}) == ['--default-features']
    assert feature_args({'metadata': {'docs': {'rs': {'all-features': True}}}}) == ['--all-features']
    docs = {'metadata': {'docs': {'rs': {'features': ['a', 'b']}}}}
    assert feature_args(docs) == ['--default-features', '--features', 'a,b']
    bare = {'metadata': {'docs': {'rs': {'no-default-features': True}}}}
    assert feature_args(bare) == ['--only-explicit-features']

    assert skip_reason({'targets': [{'kind': ['lib']}]}) is None
    assert skip_reason({'targets': [{'kind': ['rlib', 'staticlib', 'cdylib']}]}) is None
    assert 'proc-macro' in skip_reason({'targets': [{'kind': ['proc-macro']}]})
    assert 'binary' in skip_reason({'targets': [{'kind': ['bin']}]})

    ok = lambda *a: verdict(*a)[0]
    # No break: always fine. A tool error is never excused.
    assert ok('main', [], None, [], False, False)
    assert ok('release', [], None, [], False, False)
    # A break this change adds is excused only when the newest tag shows none.
    assert breaks_no_release('ok') and breaks_no_release('experimental')
    assert breaks_no_release('C ABI growth') and breaks_no_release('C ABI growth + unreleased items removed')
    assert not breaks_no_release('break') and not breaks_no_release('error')
    assert not ok('main', [], None, ['ponko'], True, True)
    # A release branch fails on any break, label and fragment or not.
    assert not ok('release', ['ponko'], None, [], True, True)
    # Main: breaks that earlier changes made are not this change's problem.
    assert ok('main', ['ponko'], [], [], False, False)
    # This change's break needs the label AND the fragment.
    assert not ok('main', ['ponko'], ['ponko'], [], False, False)
    assert not ok('main', ['ponko'], ['ponko'], [], True, False)
    assert not ok('main', ['ponko'], ['ponko'], [], False, True)
    assert ok('main', ['ponko'], ['ponko'], [], True, True)
    assert 'label' in ' '.join(verdict('main', ['ponko'], ['ponko'], [], False, True)[1])
    assert 'fragment' in ' '.join(verdict('main', ['ponko'], ['ponko'], [], True, False)[1])
    # The label without a migration note fails, with or without a break found.
    assert not label_verdict('main', True, False)[0]
    assert 'migration note' in ' '.join(label_verdict('main', True, False)[1])
    assert label_verdict('main', True, True) == (True, [])
    assert label_verdict('main', False, False) == (True, [])
    assert label_verdict('main', False, True)[0] and 'label' in ' '.join(label_verdict('main', False, True)[1])
    assert not label_verdict('release', True, True)[0], 'no break goes into a patch release'
    assert label_verdict('release', False, False) == (True, [])

    # From 1.0 on only a major breaks: main must be on the next major already.
    assert major('v0.2.0-rc.1') == 0 and major('1.4.2') == 1
    assert major_verdict('0.3.0', 'v0.2.0', ['ponko']) == (True, []), 'before 1.0 a minor may break'
    assert major_verdict('1.1.0', 'v1.0.0', []) == (True, []), 'no break, nothing to decide'
    assert not major_verdict('1.1.0', 'v1.0.0', ['ponko'])[0]
    assert 'only a major release' in ' '.join(major_verdict('1.0.1', 'v1.0.0', ['ponko'])[1])
    assert major_verdict('2.0.0', 'v1.3.0', ['ponko'])[0]
    assert major_verdict('2.0.0-rc.1', 'v1.3.0', ['ponko'])[0]
    assert major_verdict('1.0.0', None, ['ponko']) == (True, [])

    # Experimental items: a break of listed items only is not a break.
    only_experimental = lambda output: ([], [('x', 'HdrOutput')])
    mixed = lambda output: ([('y', 'Game::new')], [('x', 'HdrOutput')])
    assert outcome(0, '', mixed) == 'ok'
    assert outcome(BREAK_EXIT, '', only_experimental) == 'experimental'
    assert outcome(BREAK_EXIT, '', mixed) == 'break'
    assert outcome(BREAK_EXIT, '', lambda output: ([], [])) == 'break', 'nothing parsed: still a break'
    assert outcome(1, '', only_experimental) == 'error'
    # The classifier reads the real list and api/.
    classify = experimental_classifier()
    sample = 'Failed in:\n  struct ponko::render::HdrOutput, previously in file src/x.rs:1\n'
    assert classify(sample)[1] and not classify(sample)[0], 'HdrOutput is on the list'
    assert classify(sample.replace('HdrOutput', 'Camera'))[0], 'a covered type is a break'
    # Versioned descriptors may grow at their end, keeping every older
    # version readable as before; nothing else may.
    def thing(fields, arms):
        body = ''.join(f'    pub {name}: {kind},\n' for name, kind in fields)
        table = ''.join(f'            {v} => Some(end_of!(Self, {f})),\n' for v, f in arms)
        return (f'pub struct PonkoThingEx {{\n    pub struct_size: u32,\n    pub version: u32,\n{body}}}\n'
                'impl Versioned for PonkoThingEx {\n    const NAME: &\'static str = "PonkoThingEx";\n'
                '    fn len_of(version: u32) -> Option<usize> {\n        match version {\n'
                f'{table}            _ => None,\n        }}\n    }}\n}}\n')
    plain = 'pub struct PonkoPlain {\n    pub a: f32,\n    pub b: f32,\n}\n'
    base = thing([('a', 'f32')], [(1, 'a: f32')]) + plain.replace('    pub b: f32,\n', '')
    now = thing([('a', 'f32'), ('b', 'bool'), ('c', 'f32')],
                [(1, 'a: f32'), (2, 'c: f32')]) + plain
    at_end = [(GROWS, 'field PonkoThingEx.b in d.rs:6'), (GROWS, 'field PonkoThingEx.c in d.rs:7')]
    assert descriptor_growth(at_end, now, base) == at_end
    assert not descriptor_growth(at_end, now, None), 'no baseline source: no evidence'
    assert not descriptor_growth(at_end[1:], now, base), 'b is new too: the report must name it'
    assert not descriptor_growth([(GROWS, 'field PonkoPlain.b in d.rs:10')], now, base), 'no header'
    assert not descriptor_growth([(REMOVES, 'field PonkoThingEx.c in d.rs:7')], now, base)
    everything = [(GROWS, f'field PonkoThingEx.{f} in d.rs:1') for f in 'abc']
    assert not descriptor_growth(everything, now, base), 'a field the baseline has is not added'
    inserted = thing([('b', 'bool'), ('a', 'f32'), ('c', 'f32')], [(1, 'a: f32'), (2, 'c: f32')])
    assert not descriptor_growth(at_end[:1] + [(GROWS, 'field PonkoThingEx.c in d.rs:7')], inserted, base), \
        'an old field moved'
    retyped = thing([('a', 'f64'), ('b', 'bool'), ('c', 'f32')], [(1, 'a: f64'), (2, 'c: f32')])
    assert not descriptor_growth(at_end, retyped, base), 'an old field changed type'
    dropped = thing([('a', 'f32'), ('b', 'bool'), ('c', 'f32')], [(2, 'c: f32')])
    assert not descriptor_growth(at_end, dropped, base), 'version 1 no longer read'
    moved = thing([('a', 'f32'), ('b', 'bool'), ('c', 'f32')], [(1, 'b: bool'), (2, 'c: f32')])
    assert not descriptor_growth(at_end, moved, base), 'version 1 now reads more than its caller wrote'
    one = base.replace('            1 => Some(end_of!(Self, a: f32)),\n            _ => None,\n',
                       '            (version == 1).then_some(end_of!(Self, a: f32))\n')
    assert version_lengths(one, 'PonkoThingEx') == version_lengths(base, 'PonkoThingEx')
    assert descriptor_growth(at_end, now, one), 'a one-version table written with then_some'
    unversioned = thing([('a', 'f32'), ('b', 'bool'), ('c', 'f32')], [(1, 'a: f32')])
    assert not descriptor_growth(at_end, unversioned, base), 'new fields without a new version'
    ffi = ffi_classifier(lambda output: (at_end + [('enum_missing', 'enum PonkoGone')], []), now, base)
    covered, allowed, growth = ffi('')
    assert covered == [('enum_missing', 'enum PonkoGone')] and growth == at_end and allowed == at_end
    assert outcome(BREAK_EXIT, '', lambda o: ffi(o)[:2]) == 'break', 'growth beside a real break'
    only_growth = ffi_classifier(lambda output: (at_end, []), now, base)
    assert outcome(BREAK_EXIT, '', lambda o: only_growth(o)[:2]) == 'experimental'
    # A C enum may gain values after its last one, old ones keeping their
    # numbers; nothing else may.
    kind = ('/// Doc.\n#[repr(C)]\n#[derive(Clone, Copy)]\npub enum PonkoKind {\n    /// A.\n'
            '    PONKO_KIND_A = 0,\n    PONKO_KIND_B = 1,\n    PONKO_KIND_C = 2,\n}\n'
            'pub enum RustKind {\n    A,\n    B,\n}\n')
    kind_base = kind.replace('    PONKO_KIND_B = 1,\n    PONKO_KIND_C = 2,\n', '')
    assert c_enum_values(kind, 'PonkoKind') == ['PONKO_KIND_A', 'PONKO_KIND_B', 'PONKO_KIND_C']
    assert c_enum_numbers('#[repr(C)]\npub enum E {\n    A,\n    B = 0x10,\n    C,\n}\n', 'E') == \
        [('A', 0), ('B', 16), ('C', 17)]
    last_two = [(GAINS, 'variant PonkoKind:PONKO_KIND_B in e.rs:7'), (GAINS, 'variant PonkoKind:PONKO_KIND_C in e.rs:8')]
    assert c_enum_growth(last_two, kind, kind_base) == last_two
    assert not c_enum_growth(last_two, kind, None), 'no baseline source: no evidence'
    assert not c_enum_growth(last_two[:1], kind, kind_base), 'C is new too: the report must name it'
    assert not c_enum_growth([(GAINS, 'variant RustKind:B in e.rs:12')], kind, kind + 'pub enum RustKind {\n    A,\n}\n'), \
        'not repr(C)'
    assert ffi_classifier(lambda output: (last_two, []), kind, kind_base)('')[0] == []
    # The two cases of issue #838, as cargo-semver-checks 0.51.0 reports them
    # (fixtures compared with --baseline-root): an old value renumbered, and an
    # old descriptor version no longer accepted. Both break existing C callers.
    renumber_before = '#[repr(C)]\npub enum PonkoFixture {\n    A = 0,\n    B = 1,\n}\n'
    renumber_after = '#[repr(C)]\npub enum PonkoFixture {\n    A = 1,\n    B = 0,\n    C = 2,\n}\n'
    renumbered = [(GAINS, 'variant PonkoFixture:C in /tmp/fx/after/src/lib.rs:5')]
    assert not c_enum_growth(renumbered, renumber_after, renumber_before), 'old values renumbered'
    assert c_enum_growth(renumbered, renumber_before.replace('}', '    C = 2,\n}'), renumber_before), \
        'the same append without renumbering is growth'
    accepts = ('pub fn accepts(d: &PonkoFixtureEx) -> bool {\n    d.version == 1 && d.struct_size >= 12\n}\n')
    descriptor_before = ('#[repr(C)]\npub struct PonkoFixtureEx {\n    pub struct_size: u32,\n'
                         '    pub version: u32,\n    pub x: u32,\n}\n\n' + accepts)
    descriptor_after = (descriptor_before.replace('    pub x: u32,', '    pub x: u32,\n    pub y: u32,')
                        .replace('d.version == 1 && d.struct_size >= 12', 'd.version == 2 && d.struct_size >= 16'))
    grew = [(GROWS, 'field PonkoFixtureEx.y in /tmp/fx/after/src/lib.rs:12')]
    assert not descriptor_growth(grew, descriptor_after, descriptor_before), 'version 1 dropped'
    for before, after, failures in [(renumber_before, renumber_after, renumbered),
                                    (descriptor_before, descriptor_after, grew)]:
        ffi = ffi_classifier(lambda output, f=failures: (f, []), after, before)
        assert outcome(BREAK_EXIT, '', lambda o: ffi(o)[:2]) == 'break'
    # The crates.io release the tool compared with is the first version it names.
    assert CHECKING.search('    Checking ponko_ffi v0.2.0-rc.1 -> v0.2.1 (minor change)\n').group(1) == '0.2.0-rc.1'
    # Removing a field no release had is not a break; removing a released one is.
    tag = {'src/p.rs': 'pub struct Auto {\n    pub on: bool,\n    pub speed: f32,\n}\n'}
    released = lambda path: tag.get(path)
    gone = lambda field, struct='Auto', path='src/p.rs': (
        REMOVES, f'field {field} of struct {struct}, previously in file '
                 f'/repo/target/semver-checks/git-ab12/cd34/{path}:3')
    assert unreleased_removals([gone('band'), gone('correction')], released) == [gone('band'), gone('correction')]
    assert not unreleased_removals([gone('speed')], released), 'the release has it'
    assert not unreleased_removals([gone('band', 'Other')], released), 'no such struct at the tag'
    assert not unreleased_removals([gone('band', path='src/q.rs')], released), 'no such file at the tag'
    assert not unreleased_removals([(REMOVES, 'field band of struct Auto, previously in file /x/p.rs:3')], released)
    mixed = allowing(lambda output: ([gone('band'), gone('speed')], []),
                     lambda covered: unreleased_removals(covered, released))
    assert mixed('') == ([gone('speed')], [gone('band')])
    assert outcome(BREAK_EXIT, '', mixed) == 'break'
    print('semver-checks.py: self-test passed')


if __name__ == '__main__':
    command = sys.argv[1] if len(sys.argv) > 1 else ''
    if command == 'run':
        main_run(sys.argv[2:])
    elif command == 'selftest':
        selftest()
    elif command == 'ffi-growth' and len(sys.argv) == 4:
        ffi_growth(sys.argv[2], sys.argv[3])
    else:
        sys.exit(__doc__)
