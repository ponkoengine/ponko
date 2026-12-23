"""Runs the add-on in a real Blender without a window, on a scene it makes
in a temporary game folder:

    blender --background --factory-startup --python crates/ponko_cli/blender/try_in_blender.py

Exits with 1 and the reason when something isn't as it should be.
"""

import json
import pathlib
import struct
import sys
import tempfile
import traceback
import types

import addon_utils
import bpy

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))


def nodes(path):
    """The nodes of a `.glb`, by name, and the whole JSON."""
    data = path.read_bytes()
    size = struct.unpack_from("<I", data, 12)[0]
    gltf = json.loads(data[20:20 + size])
    return {n["name"]: n for n in gltf["nodes"]}, gltf


def cube(name, collection, at=(0, 0, 0), **props):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata([(0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, 1)], [], [(0, 2, 1), (0, 1, 3), (1, 2, 3), (0, 3, 2)])
    obj = bpy.data.objects.new(name, mesh)
    obj.location = at
    for key, value in props.items():
        obj["ponko:" + key] = value
    collection.objects.link(obj)
    return obj


class Layout:
    """Takes what a panel draws and keeps its texts."""

    def __init__(self, texts):
        self.texts = texts

    def label(self, text="", icon="NONE"):
        assert icon in bpy.types.UILayout.bl_rna.functions["label"].parameters["icon"].enum_items, icon
        self.texts.append(text)

    def prop(self, data, name, text=""):
        if name.startswith("["):
            data.path_resolve(name)
        else:
            getattr(data, name)
        self.texts.append(text)

    def operator(self, name, text="", icon="NONE"):
        assert icon in bpy.types.UILayout.bl_rna.functions["label"].parameters["icon"].enum_items, icon
        self.texts.append(text)
        return types.SimpleNamespace()

    def box(self):
        return self


def drawn(panel):
    """The texts of `panel`, drawn now."""
    texts = []
    stand_in = types.SimpleNamespace(layout=Layout(texts), _draw_last=lambda *a: panel._draw_last(None, *a))
    panel.draw(stand_in, bpy.context)
    return texts


def run(folder):
    # Enabled as the exporter looks for it: among the preferences' add-ons.
    bpy.context.preferences.addons.new().module = "ponko_properties"
    import ponko_properties
    from ponko_properties import export

    ponko_properties.register()
    assert "io_scene_gltf2" in sys.modules or addon_utils.enable("io_scene_gltf2")

    game = folder / "crab"
    (game / "assets" / "levels").mkdir(parents=True)
    (game / "Cargo.toml").write_text("")
    (game / "target").mkdir()
    schema = game / "target" / "ponko-schema.json"
    schema.write_bytes((HERE / "fixtures" / "ponko-schema.json").read_bytes())

    scene = bpy.context.scene
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj)
    ground = cube("Ground", scene.collection, collider="box")
    hidden = cube("Wall", scene.collection, hidden=True)
    hidden.hide_set(True)
    typo = cube("Crate", scene.collection, (2, 0, 0), colider="box")
    for name, at in (("Barrel", (5, 0, 0)), ("Chest", (9, 0, 0))):
        prop = bpy.data.collections.new(name)
        scene.collection.children.link(prop)
        prop["ponko:file"] = f"props/{name.lower()}.glb"
        prop.instance_offset = at
        cube(name, prop, at)
    shown = bpy.data.objects.new("Shown barrel", None)
    shown.instance_type, shown.instance_collection = "COLLECTION", bpy.data.collections["Barrel"]
    scene.collection.objects.link(shown)

    level = game / "assets" / "levels" / "yard.glb"
    scene.ponko_export_path = "levels/yard"
    bpy.context.view_layer.objects.active = ground
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.wm.save_as_mainfile(filepath=str(game / "yard.blend"))
    report = export.last
    assert report and report.error is None, report and report.error
    assert report.files == ["levels/yard.glb", "props/barrel.glb", "props/chest.glb"], report.files
    assert ground.mode == "EDIT", "the mode is as it was"
    bpy.ops.object.mode_set(mode="OBJECT")

    found, _ = nodes(level)
    assert {"Ground", "Wall", "Crate", "Shown barrel", "Barrel"} <= set(found), sorted(found)
    assert "Chest" not in found, "the chest is a file of its own"
    assert found["Ground"]["extras"] == {"ponko:collider": "box"}, found["Ground"]
    barrel, _ = nodes(game / "assets" / "props" / "barrel.glb")
    assert set(barrel) == {"Barrel"}, sorted(barrel)
    if "collection_center_mode" in bpy.ops.export_scene.gltf.get_rna_type().properties:
        assert "translation" not in barrel["Barrel"], barrel
    assert not list((game / "assets").rglob("*.part.glb")), "nothing half written is left"

    # The typing mistake is shown right after saving.
    assert [(p[0], p[1]) for p in report.problems] == [("OBJECT", "Crate")], report.problems
    assert "ponko:collider" in report.problems[0][2]
    texts = drawn(ponko_properties.PONKO_PT_export)
    assert "Crate" in texts and any("did you mean" in t for t in texts), texts
    bpy.ops.ponko.select(kind="OBJECT", name="Crate")
    assert bpy.context.view_layer.objects.active == typo
    assert any("did you mean" in t for t in drawn(ponko_properties.PONKO_PT_properties))
    del typo["ponko:colider"]
    bpy.ops.ponko.add_property(key="ponko:Health")
    assert json.loads(typo["ponko:Health"]) == {"hp": 0}
    bpy.ops.ponko.select(kind="COLLECTION", name="Barrel")
    assert bpy.context.collection.name == "Barrel"
    assert "Barrel" in drawn(ponko_properties.PONKO_PT_export)

    # Only what changed is written again; a copy isn't exported.
    chest = game / "assets" / "props" / "chest.glb"
    before = {p: p.stat().st_mtime_ns for p in (level, chest)}
    ground.location.z = 1
    bpy.ops.wm.save_as_mainfile(filepath=str(game / "copy.blend"), copy=True)
    assert level.stat().st_mtime_ns == before[level], "Save Copy doesn't export"
    bpy.ops.wm.save_mainfile()
    assert export.last.problems == [], export.last.problems
    assert level.stat().st_mtime_ns != before[level], "saving does"
    assert chest.stat().st_mtime_ns == before[chest], "the chest is as it was"

    # A new component is known after the game's next run.
    data = json.loads(schema.read_text())
    data["properties"]["ponko:Lever"] = {"type": "object"}
    schema.write_text(json.dumps(data))
    assert "ponko:Lever" in export.schema(bpy.context)[0].keys()

    # Shape keys on one object leave the modifiers of the others alone, also
    # of one that isn't a mesh.
    def corners(name):
        found, gltf = nodes(level)
        parts = gltf["meshes"][found[name]["mesh"]]["primitives"]
        return sum(gltf["accessors"][p["attributes"]["POSITION"]]["count"] for p in parts), "targets" in parts[0]

    line = bpy.data.curves.new("Rope", "CURVE")
    line.bevel_depth = 0.1
    line.splines.new("POLY").points.add(1)
    line.splines[0].points[1].co = (1, 0, 0, 1)
    rope = bpy.data.objects.new("Rope", line)
    scene.collection.objects.link(rope)
    for obj in (typo, rope):
        obj.modifiers.new("Array", "ARRAY").count = 3
    bpy.ops.wm.save_mainfile()
    arrays = corners("Crate"), corners("Rope")
    plain_ground = corners("Ground")
    ground.shape_key_add(name="Basis")
    ground.shape_key_add(name="Dent").data[0].co.z = 0.5
    bpy.ops.wm.save_mainfile()
    assert corners("Ground") == (plain_ground[0], True), "the shape keys"
    assert (corners("Crate"), corners("Rope")) == arrays, (corners("Crate"), corners("Rope"), arrays)
    typo.modifiers.clear()
    bpy.ops.wm.save_mainfile()
    assert corners("Crate")[0] * 3 == arrays[0][0], "the array was exported"
    assert export.last.problems == [], export.last.problems

    # An object with both loses its modifiers, and the panel says so.
    ground.modifiers.new("Skin", "ARMATURE")
    ground.modifiers.new("Rounded", "BEVEL")
    bpy.ops.wm.save_mainfile()
    assert corners("Ground") == (plain_ground[0], True), "the shape keys, without the bevel"
    [(kind, name, message)] = export.last.problems
    assert (kind, name) == ("OBJECT", "Ground") and "(Rounded)" in message, message
    assert not bpy.data.is_dirty, "an export changes nothing in the .blend"

    # An exporter that doesn't ask before each mesh: the shape keys are kept,
    # and every object that lost its modifiers is named.
    hook = export.ExportHooks.gather_node_mesh_hook
    del export.ExportHooks.gather_node_mesh_hook
    bpy.ops.wm.save_mainfile()
    export.ExportHooks.gather_node_mesh_hook = hook
    assert corners("Ground") == (plain_ground[0], True) and corners("Rope") != arrays[1]
    assert [p[1] for p in export.last.problems] == ["Ground", "Rope"], export.last.problems

    # Each object's action is a clip of its own, which starts at 0 whatever
    # frame it starts on in Blender; ponko:play starts as its name.
    ground.modifiers.clear()
    for obj, action in ((typo, "turn"), (rope, "sway")):
        for frame, z in ((1, 0), (25, 1)):
            obj.rotation_euler.z = z
            obj.keyframe_insert("rotation_euler", frame=frame)
        obj.animation_data.action.name = action
        bpy.context.view_layer.objects.active = obj
        bpy.ops.ponko.add_property(key="ponko:play")
        assert obj["ponko:play"] == action, obj["ponko:play"]
    bpy.ops.wm.save_mainfile()
    assert export.last.problems == [], export.last.problems
    found, gltf = nodes(level)
    clips = {a["name"]: a for a in gltf["animations"]}
    assert set(clips) == {"turn", "sway"}, sorted(clips)
    for name, node in (("turn", "Crate"), ("sway", "Rope")):
        moved = {gltf["nodes"][c["target"]["node"]]["name"] for c in clips[name]["channels"]}
        times = [gltf["accessors"][s["input"]] for s in clips[name]["samplers"]]
        assert moved == {node} and found[node]["extras"]["ponko:play"] == name, (name, moved)
        assert all(t["min"] == [0] for t in times) and max(t["max"][0] for t in times) == 1, times

    # Choosing a target keeps it in the file, and exports there.
    bpy.ops.ponko.choose_target(target="assets/maps/yard")
    assert (game / "assets" / "maps" / "yard.glb").is_file()
    assert not bpy.data.is_dirty and scene.ponko_export_path == "maps/yard.glb"

    # An export that can't be made says why, and the file stays.
    scene.ponko_export_path = "../yard.glb"
    bpy.ops.wm.save_mainfile()
    assert "not a file below assets/" in export.last.error, export.last.error
    assert level.is_file()

    ponko_properties.unregister()


try:
    with tempfile.TemporaryDirectory() as temp:
        run(pathlib.Path(temp).resolve())
except BaseException:
    traceback.print_exc()
    print("try_in_blender: FAILED")
    sys.exit(1)
print("try_in_blender: ok")
