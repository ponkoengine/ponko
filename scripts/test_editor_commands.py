"""The commands that the editor's code and its README ask for by name are there."""

import re
import unittest
from pathlib import Path

EDITOR = Path(__file__).resolve().parent.parent / "crates" / "ponko_editor"
MADE = re.compile(r'Command::new\(\s*"([^"]+)"')
ASKED = [
    re.compile(r'Request::Command\(\s*"([^"]+)"'),
    re.compile(r'commands::find\(\s*"([^"]+)"'),
    re.compile(r'editor\.run\(\s*"([^"]+)"'),
]
IN_README = re.compile(r"run:([a-z_]+\.[a-z_]+)")


def wrong(sources, readme):
    """`(file, name)` of each name that no command has."""
    made = {name for text in sources.values() for name in MADE.findall(text)}
    asked = [(file, name) for file, text in sources.items() for ask in ASKED for name in ask.findall(text)]
    asked += [("README.md", name) for name in IN_README.findall(readme)]
    return [(file, name) for file, name in asked if name not in made], len(asked)


class EditorCommands(unittest.TestCase):
    def test_every_name_is_a_command(self):
        files = sorted((EDITOR / "src").rglob("*.rs"))
        sources = {str(f.relative_to(EDITOR)): f.read_text(encoding="utf-8") for f in files}
        missing, asked = wrong(sources, (EDITOR / "README.md").read_text(encoding="utf-8"))
        self.assertGreater(asked, 30, "the patterns still find the names")
        self.assertEqual(missing, [], "no command has this name: see crates/ponko_editor/src/commands")

    def test_a_misspelled_name_is_found(self):
        sources = {"a.rs": 'Command::new("view.frame", ..) Request::Command("entity.frame")'}
        self.assertEqual(wrong(sources, "run:view.frame")[0], [("a.rs", "entity.frame")])


if __name__ == "__main__":
    unittest.main()
