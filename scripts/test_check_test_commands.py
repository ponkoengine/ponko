#!/usr/bin/env python3
"""Tests for check-test-commands.py.

    python3 scripts/test_check_test_commands.py
"""
from pathlib import Path
import importlib.util
import tempfile
import unittest

PATH = Path(__file__).resolve().parent / 'check-test-commands.py'
SPEC = importlib.util.spec_from_file_location('check_test_commands', PATH)
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)

FILES = {
    'Cargo.toml': '[package]\nname = "ponko"\n[workspace]\nmembers = [".", "crates/net"]\n'
    '[features]\ndefault = ["window"]\nwindow = []\n3d = []\ngpu-tests = ["3d"]\n'
    '[[test]]\nname = "world"\nrequired-features = ["3d"]\n',
    'src/lib.rs': 'mod render;\nmod time;\n',
    'src/time.rs': '#[cfg(test)]\nmod tests {\n    #[test]\n    fn a_clock_ticks() {}\n}\n',
    'src/render/mod.rs': '#[cfg(all(test, feature = "gpu-tests"))]\nmod frame_bench;\n',
    'src/render/frame_bench.rs': '#[test]\n#[ignore = "a benchmark; run it by name"]\nfn frame_benchmark() {}\n',
    'tests/world.rs': '#[test]\nfn worlds_start_empty() {}\n',
    'tests/window.rs': '#![cfg(feature = "gpu-tests")]\n#[test]\nfn opens() {}\n',
    'crates/net/Cargo.toml': '[package]\nname = "ponko_net"\n',
    'crates/net/src/lib.rs': 'mod stun;\n',
    'crates/net/src/stun.rs': '#[test]\nfn stun_answers() {}\n',
}


class TestCommands(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        for name, text in FILES.items():
            self.write(name, text)

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding='utf-8', newline='\n')

    def problems(self, text, name='guide.md'):
        self.write(name, text)
        return [p.split('\n')[0] for p in CHECK.check(self.root, [name])]

    def test_commands_that_run_something_pass(self):
        for command in (
            'cargo test',
            'cargo test --workspace --no-fail-fast',
            'cargo test --lib time::tests',
            'cargo test -p ponko_net --lib stun -- --nocapture',
            'cargo test --features 3d --test world worlds_start_empty',
            'cargo test --release --features gpu-tests --lib frame_benchmark -- --ignored',
            'cargo test -p <crate> --test <file>',
            'cargo test --test $NAME',
            'cargo test --all-features --test window',
        ):
            self.assertEqual(self.problems(f'```sh\n{command}\n```\n'), [], command)

    def test_a_test_that_moved_to_another_crate_is_found(self):
        self.assertEqual(
            self.problems('One\n`cargo test -p ponko --lib net::stun` runs them.\n'),
            ['guide.md:2: no test of ponko matches "net::stun"'],
        )

    def test_a_missing_package_or_file_is_found(self):
        self.assertEqual(self.problems('`cargo test -p ponko_sound`'), ['guide.md:1: there is no package ponko_sound'])
        self.assertEqual(self.problems('`cargo test --test worlds`'), ['guide.md:1: there is no test file worlds in ponko'])

    def test_a_missing_feature_is_found(self):
        self.assertEqual(
            self.problems('`cargo test --features 3d --lib frame_benchmark -- --ignored`'),
            ['guide.md:1: frame_benchmark need the feature gpu-tests'],
        )
        self.assertEqual(self.problems('`cargo test --test world`'), ['guide.md:1: its tests need the feature 3d'])
        self.assertEqual(self.problems('`cargo test --test window`'), ['guide.md:1: its tests need the feature gpu-tests'])

    def test_wrapped_commands_are_read_whole(self):
        for text in (
            'Run `cargo test --features gpu-tests --lib\nmoved_away` by hand.\n',
            'Run `cargo test --features gpu-tests\n--lib moved_away` by hand.\n',
            '```sh\ncargo test --features gpu-tests \\\n  --lib moved_away\n```\n',
        ):
            self.assertEqual(self.problems(text), ['guide.md:%d: no test of ponko matches "moved_away"' % (2 if '```' in text else 1)], text)
        self.assertEqual(
            self.problems('/// Run\n/// `cargo test --features gpu-tests\n/// --lib moved_away`.\n', 'src/time.rs'),
            ['src/time.rs:2: no test of ponko matches "moved_away"'],
        )

    def test_a_command_after_cd_is_for_that_crate(self):
        text = '```sh\ncd crates/ponko_net\ncargo test --lib stun_answers\n```\n'
        self.assertEqual(self.problems(text), [])


if __name__ == '__main__':
    unittest.main()
