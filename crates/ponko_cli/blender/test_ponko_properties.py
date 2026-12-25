"""Tests of the Blender add-on's logic, without Blender (`try_in_blender.py`
runs the rest in a real one):

    python3 -m unittest discover -s crates/ponko_cli/blender

`fixtures/ponko-schema.json` is what `ponko schema` writes for a game that
reflects `Health { hp: f32 }` (described) and `Barrel { full: bool }`.
"""

import json
import pathlib
import os
import sys
import tempfile
import types
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from ponko_properties import project  # noqa: E402  (imports without Blender)
from ponko_properties.project import object_problems  # noqa: E402
from ponko_properties.schema import Schema, check, example, suggestions  # noqa: E402

SCHEMA = HERE / "fixtures" / "ponko-schema.json"


class FakeObject(dict):
    """A Blender object as far as the add-on reads it: custom properties."""


class SchemaFile(unittest.TestCase):
    def setUp(self):
        self.schema = Schema.load(SCHEMA)

    def test_the_menu_offers_the_convention_and_the_reflected_components(self):
        keys = self.schema.keys()
        for key in ("ponko:collider", "ponko:body", "ponko:prefab", "ponko:lod", "ponko:Health", "ponko:Barrel"):
            self.assertIn(key, keys)
        self.assertLess(keys.index("ponko:prefab"), keys.index("ponko:Health"), "convention first")
        collider = self.schema.properties["ponko:collider"]
        self.assertEqual(collider.kind, "choice")
        self.assertEqual(collider.choices, ["box", "sphere", "capsule", "cylinder", "hull", "trimesh", "children"])
        self.assertTrue(collider.description)

    def test_new_properties_start_with_values_that_pass(self):
        for key, prop in self.schema.properties.items():
            self.assertIsNone(self.schema.check_property(key, prop.default()), key)

    def test_a_clip_property_starts_as_a_clip_of_its_object(self):
        def action(name):
            return types.SimpleNamespace(action=types.SimpleNamespace(name=name), nla_tracks=())

        door, gate = FakeObject(), FakeObject()
        door.animation_data = action("open")
        gate.children_recursive = [FakeObject(), door]
        track = FakeObject()
        track.animation_data = types.SimpleNamespace(action=None, nla_tracks=[types.SimpleNamespace(name="turn")])
        clips = [project.first_clip(o) for o in (door, gate, track, FakeObject())]
        self.assertEqual(clips, ["open", "open", "turn", None])
        play = self.schema.properties["ponko:play"]
        self.assertEqual([play.default(clip) for clip in clips], ["open", "open", "turn", True])

    def test_a_component_starts_as_json_text_with_its_fields(self):
        health = self.schema.properties["ponko:Health"]
        self.assertEqual(health.kind, "component")
        self.assertEqual(json.loads(health.default()), {"hp": 0})

    def test_misspelt_names_suggest_the_right_one(self):
        self.assertIn('did you mean "ponko:collider"', self.schema.check_property("ponko:colider", "box"))
        self.assertIn('did you mean "ponko:Health"', self.schema.check_property("ponko:Helth", "{}"))
        self.assertIn("reflect it", self.schema.check_property("ponko:Quicksand", "{}"))

    def test_wrong_values_say_what_the_property_takes(self):
        error = self.schema.check_property("ponko:collider", "cube")
        self.assertIn("it takes one of box, sphere, capsule, cylinder, hull, trimesh, children", error)
        self.assertIn("ponko:body", self.schema.check_property("ponko:body", "flying"))
        self.assertIsNotNone(self.schema.check_property("ponko:layers", 40), "layers are 0-31")
        self.assertIsNotNone(self.schema.check_property("ponko:lod", [0.5, 2.0]), "screen heights are 0-1")
        self.assertIsNotNone(self.schema.check_property("ponko:prefab", ""))

    def test_values_blender_writes_pass(self):
        ok = {
            "ponko:collider": "box",
            "ponko:sensor": True,
            "ponko:hidden": 1,  # older Blender versions store booleans as 0 and 1
            "ponko:layers": "[1, 3]",  # JSON in a String property
            "ponko:collision_layer": "default",
            "ponko:spawn": "player",
            "ponko:play": "turn",
            "ponko:play_once": True,
            "ponko:lod": (0.3, 0.08, 0.02),  # a Float Array
            "ponko:Health": '{"hp": 5}',
            "ponko:Barrel": {"full": True},
            "ponko": {"collider": "sphere"},
            "door": "front",  # the game's own: not checked
        }
        self.assertEqual(object_problems(self.schema, FakeObject(ok)), [])

    def test_component_values_are_checked_against_their_fields(self):
        error = self.schema.check_property("ponko:Health", '{"hp": "lots"}')
        self.assertIsNotNone(error)
        self.assertIn('"hp"', error)
        self.assertIsNotNone(self.schema.check_property("ponko:Health", '{"hp": 1, "armor": 2}'))

    def test_the_ponko_group_is_checked_like_prefixed_keys(self):
        error = self.schema.check_property("ponko", '{"colider": "box"}')
        self.assertIn('did you mean "ponko:collider"', error)

    def test_every_problem_of_an_object_is_listed_in_key_order(self):
        obj = FakeObject({"ponko:collider": "cube", "ponko:body": "flying", "ponko:sensor": True})
        problems = object_problems(self.schema, obj)
        self.assertEqual(len(problems), 2)
        self.assertTrue(problems[0].startswith('"ponko:body"'))


    def test_a_property_on_the_mesh_data_is_pointed_out(self):
        obj = FakeObject()
        obj.data = {"ponko:collider": "box"}
        self.assertIn("put it on the object", object_problems(self.schema, obj)[0])


class FakeCollection(FakeObject):
    def __init__(self, name, objects=(), children=(), **props):
        super().__init__({k.replace("_", ":"): v for k, v in props.items()})
        self.name = name
        self.objects = [FakeNamed(o) for o in objects]
        self.children = children


class FakeNamed(FakeObject):
    def __init__(self, name):
        super().__init__()
        self.name = name


class Project(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.game = pathlib.Path(temp.name).resolve() / "crab"
        (self.game / "assets" / "levels").mkdir(parents=True)
        (self.game / "art").mkdir()
        (self.game / "Cargo.toml").write_text("")

    def test_the_game_is_the_folder_with_assets_and_a_build_file(self):
        self.assertEqual(project.find_game(self.game / "art" / "yard.blend"), self.game)
        self.assertEqual(project.find_game(self.game / "assets" / "levels" / "yard.blend"), self.game)
        self.assertIsNone(project.find_game(self.game.parent / "yard.blend"))
        self.assertIsNone(project.find_game(""), "a file that was never saved")
        (self.game / "Cargo.toml").rename(self.game / "CMakeLists.txt")
        self.assertEqual(project.find_game(self.game / "yard.blend"), self.game, "C++ games too")

    def test_the_newest_schema_counts(self):
        self.assertIsNone(project.find_schema(self.game))
        by_hand = self.game / "ponko-schema.json"
        by_hand.write_text("{}")
        self.assertEqual(project.find_schema(self.game), by_hand)
        (self.game / "target").mkdir()
        by_run = self.game / "target" / "ponko-schema.json"
        by_run.write_text("{}")
        os.utime(by_hand, (1, 1))
        self.assertEqual(project.find_schema(self.game), by_run)

    def test_the_suggested_target_is_the_file_already_there(self):
        self.assertEqual(project.suggest_target(self.game, self.game / "art" / "yard.blend"), "levels/yard.glb")
        beside = self.game / "assets" / "props" / "yard.blend"
        self.assertEqual(project.suggest_target(self.game, beside), "props/yard.glb")
        (self.game / "assets" / "maps").mkdir()
        (self.game / "assets" / "maps" / "yard.glb").write_text("")
        self.assertEqual(project.suggest_target(self.game, self.game / "art" / "yard.blend"), "maps/yard.glb")

    def test_targets_stay_below_the_assets(self):
        self.assertEqual(project.target_name("props\\barrel"), "props/barrel.glb")
        self.assertEqual(project.target_name(" assets/a.b.glb "), "a.b.glb")
        for bad in ("", "../x.glb", "/x.glb", "C:/x.glb", "props/", "x.gltf", None):
            with self.assertRaises(ValueError):
                project.target_name(bad)

    def test_a_collection_with_a_file_goes_there_and_the_rest_to_the_level(self):
        lid = FakeCollection("Lid", ["Lid"])
        crate = FakeCollection("Crate", ["Crate"], ponko_file="props/crate")
        barrel = FakeCollection("Barrel", ["Barrel"], [lid, crate], ponko_file="props/barrel.glb")
        root = FakeCollection("Scene", ["Ground"], [FakeCollection("Trees", ["Oak"]), barrel])
        files, problems = project.files_of(root, "levels/yard.glb")
        self.assertEqual(problems, [])
        self.assertEqual(files, {
            "levels/yard.glb": ["Ground", "Oak"],
            "props/barrel.glb": ["Barrel", "Lid"],
            "props/crate.glb": ["Crate"],
        })
        self.assertNotIn("", project.files_of(root, "")[0], "no level: only the files of their own")

    def test_modifiers_that_change_the_mesh_are_told_from_the_others(self):
        def modifier(name, kind, shown=True):
            return types.SimpleNamespace(name=name, type=kind, show_viewport=shown)

        flag = FakeObject()
        flag.modifiers = [
            modifier("Rig", "ARMATURE"),
            modifier("Round", "BEVEL"),
            modifier("Off", "ARRAY", False),
        ]
        self.assertEqual(project.modifiers(flag), ["Round"])
        self.assertFalse(project.has_shape_keys(flag))
        keys = types.SimpleNamespace(key_blocks=["Basis"])
        flag.data = types.SimpleNamespace(shape_keys=keys)
        self.assertFalse(project.has_shape_keys(flag), "a basis alone is no other shape")
        keys.key_blocks.append("Wave")
        self.assertTrue(project.has_shape_keys(flag))

    def test_a_wrong_property_of_a_collection_is_a_problem(self):
        root = FakeCollection("Scene", [], [
            FakeCollection("Barrel", ["Barrel"], ponko_fil="props/barrel.glb"),
            FakeCollection("Crate", ["Crate"], ponko_file="../crate.glb"),
        ])
        files, problems = project.files_of(root, "yard.glb")
        self.assertEqual(files["yard.glb"], ["Barrel"], "a crate with a wrong file goes nowhere")
        self.assertEqual([name for name, _ in problems], ["Barrel", "Crate"])
        self.assertIn('did you mean "ponko:file"', problems[0][1])


class Logic(unittest.TestCase):
    def test_suggestions_find_typos_and_case_slips_but_not_strangers(self):
        known = ["collider", "collision_layer", "Health", "prefab"]
        self.assertEqual(suggestions("colider", known), ["collider"])
        self.assertEqual(suggestions("health", known), ["Health"])
        self.assertEqual(suggestions("perfab", known), ["prefab"])
        self.assertEqual(suggestions("velocity", known), [])

    def test_the_schema_subset_checks_types_ranges_and_lists(self):
        vec3 = {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}
        self.assertIsNone(check(vec3, [1, 2.5, 3]))
        self.assertIsNotNone(check(vec3, [1, 2]))
        self.assertIsNotNone(check({"type": "integer", "minimum": 0}, -1))
        self.assertIsNotNone(check({"type": "integer"}, True), "a bool is no integer")
        self.assertIsNone(check({"type": "integer"}, 2.0))
        self.assertIsNone(check({"anyOf": [{"type": "string"}, {"const": True}]}, True))
        self.assertIsNone(check({"not": {"pattern": "^ponko:"}}, "door"))
        self.assertIsNotNone(check({"not": {"pattern": "^ponko:"}}, "ponko:door"))

    def test_examples_fit_their_schemas(self):
        schema = {
            "type": "object",
            "properties": {"pos": {"type": "array", "prefixItems": [{"type": "number"}] * 2, "minItems": 2}},
            "required": ["pos"],
        }
        self.assertEqual(example(schema), {"pos": [0, 0]})
        self.assertIsNone(check(schema, example(schema)))

    def test_a_file_that_is_not_a_schema_is_refused(self):
        with self.assertRaises(ValueError):
            Schema({"type": "object"})
        with self.assertRaisesRegex(ValueError, "3d"):
            Schema({"format": "ponko-schema", "version": 1, "components": []})


if __name__ == "__main__":
    unittest.main()
