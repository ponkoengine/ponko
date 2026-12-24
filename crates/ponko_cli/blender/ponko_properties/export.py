"""Exports the scene's files into the game's assets with Blender's own glTF
exporter: one set of settings that fits the engine, each file written under
another name and then put in place, so the game never reads half of one."""

import os
import pathlib
import time

import bpy

from . import project
from . import schema as ponko_schema

# The settings the engine wants; what a Blender version doesn't have is left out.
SETTINGS = {
    "export_format": "GLB",
    "export_extras": True,  # the custom properties
    "export_lights": True,
    "export_cameras": True,
    "export_yup": True,
    "export_apply": True,  # modifiers
    "export_animations": True,
    "export_anim_slide_to_zero": True,  # or clips start with a still frame
    "export_skins": True,
    "export_morph": True,
    "export_influence_nb": 4,
    "export_all_influences": False,
    "use_active_scene": True,
    "use_selection": False,
    "use_visible": False,
    "use_renderable": False,
    "use_active_collection": False,
    "will_save_settings": False,
    "check_existing": False,
}


class Report:
    """What the last export did, for the panel."""

    def __init__(self):
        self.at = time.strftime("%H:%M:%S")
        self.seconds = 0.0
        self.error = None
        self.files = []
        # (kind, name, message): kind is "OBJECT" or "COLLECTION", so the
        # panel can select what a problem is about.
        self.problems = []


last = None
# The objects of the file being written, by name; None outside our exports.
_only = None
_kept = 0
# Whether the exporter asked before each mesh, so that only the objects with
# shape keys go without their modifiers.
_asked = False

_schemas = {}


def game():
    return project.find_game(bpy.data.filepath)


def schema(context):
    """The game's schema, read again when the file changed, and what is
    wrong with it. (None, None) if there is none yet."""
    override = context.scene.ponko_schema_path
    path = pathlib.Path(bpy.path.abspath(override)) if override else None
    if path is None:
        folder = game()
        path = project.find_schema(folder) if folder else None
        if path is None:
            return None, None
    try:
        written = path.stat().st_mtime_ns
        if _schemas.get("key") != (path, written):
            _schemas.update(key=(path, written), loaded=(ponko_schema.Schema.load(path), None))
        return _schemas["loaded"]
    except (OSError, ValueError) as e:
        return None, str(e)


def plain(value):
    """A custom property's value as plain Python (Blender arrays and
    groups to lists and dicts)."""
    if hasattr(value, "to_dict"):
        return value.to_dict()
    if hasattr(value, "to_list"):
        return value.to_list()
    return value


def problems(context):
    """Every problem of the scene's properties."""
    sch, error = schema(context)
    out = [("", "", error)] if error else []
    _, collections = project.files_of(context.scene.collection, "")
    out += [("COLLECTION", name, message) for name, message in collections]
    for o in context.scene.objects:
        out += [("OBJECT", o.name, message) for message in project.object_problems(sch, o, plain)]
        lost = project.modifiers(o) if project.has_shape_keys(o) else []
        if lost:
            out.append(("OBJECT", o.name, f"its modifiers ({', '.join(lost)}) are left out: Blender can't export "
                                          "them together with its shape keys"))
    return out


def _settings(collections, apply):
    try:
        known = bpy.ops.export_scene.gltf.get_rna_type().properties.keys()
    except (AttributeError, KeyError):
        raise RuntimeError("Blender's own \"glTF 2.0 format\" add-on is off: turn it on in the preferences") from None
    settings = dict(SETTINGS, export_apply=apply)
    # A file of one collection has the collection's Instance Offset as its
    # origin, so props can stand side by side in the .blend.
    if len(collections) == 1 and "collection_center_mode" in known:
        settings["collection"] = collections[0]
        settings["collection_center_mode"] = "INSTANCE_OFFSET"
    return {k: v for k, v in settings.items() if k in known}


def _write(out, names, collections):
    """Exports the objects `names` to `out`. Returns the names of the objects
    without shape keys whose modifiers had to be left out all the same."""
    global _only, _kept, _asked
    objects = [bpy.data.objects[n] for n in names if n in bpy.data.objects]
    lost = []
    part = out.with_name(f".{out.stem}.part.glb")
    out.parent.mkdir(parents=True, exist_ok=True)
    _only, _kept, _asked = set(names), None, False
    try:
        bpy.ops.export_scene.gltf(filepath=str(part), **_settings(collections, True))
        if not _asked and any(project.has_shape_keys(o) for o in objects):
            # An older exporter: modifiers for all of them, or shape keys.
            bpy.ops.export_scene.gltf(filepath=str(part), **_settings(collections, False))
            lost = [o.name for o in objects if not project.has_shape_keys(o) and project.modifiers(o)]
        if _kept is None:
            raise RuntimeError("this version of Blender's glTF exporter can't leave objects out")
        if _kept == 0:
            raise RuntimeError("it would be empty (is its collection turned off in the outliner?)")
        if not part.is_file():
            raise RuntimeError("Blender's glTF exporter wrote no file")
        if out.is_file() and out.read_bytes() == part.read_bytes():
            return lost
        os.replace(part, out)
        return lost
    finally:
        _only = None
        part.unlink(missing_ok=True)


def _collections_of(root, target):
    """The names of the collections that are the file `target`."""
    out = []
    for c in root.children_recursive:
        if project.FILE in c.keys():
            try:
                if project.target_name(c[project.FILE]) == target:
                    out.append(c.name)
            except ValueError:
                pass
    return out


def export(context):
    """Exports every file of the scene; returns the `Report`, which is also
    `last`."""
    report = Report()
    lost = {}
    start = time.perf_counter()
    scene = context.scene
    active = context.view_layer.objects.active
    mode = active.mode if active else "OBJECT"
    try:
        folder = game()
        if folder is None:
            raise RuntimeError("this .blend is not in the folder of a game (one with assets/ and a Cargo.toml or CMakeLists.txt)")
        main = project.target_name(scene.ponko_export_path) if scene.ponko_export_path.strip() else ""
        files, _ = project.files_of(scene.collection, main)
        for target, names in files.items():
            if target == main and not names and len(files) > 1:
                continue  # everything is in files of its own
            try:
                collections = [] if target == main else _collections_of(scene.collection, target)
                lost.update(dict.fromkeys(_write(folder / "assets" / target, names, collections)))
                report.files.append(target)
            except (OSError, RuntimeError) as e:
                report.error = f"{target}: {str(e).strip().removeprefix('Error: ')}"
    except (OSError, RuntimeError, ValueError) as e:
        report.error = str(e).strip()
    finally:
        # The exporter leaves the edit mode.
        if active and active.mode != mode:
            bpy.ops.object.mode_set(mode=mode)
    report.problems = problems(context)
    report.problems += [("OBJECT", name, "its modifiers are left out: this version of Blender can't export them in one "
                                         "file with another object's shape keys; put that object in a collection with "
                                         "a file of its own") for name in lost]
    report.seconds = time.perf_counter() - start
    show(report)
    return report


def show(report):
    """Makes `report` the panel's, and prints it to the console."""
    global last
    last = report
    for target in report.files:
        print(f"ponko: exported {target}")
    if report.error:
        print(f"ponko: {report.error}")
    for _, name, message in report.problems:
        print(f"ponko: {name}: {message}" if name else f"ponko: {message}")
    for window in bpy.context.window_manager.windows if bpy.context.window_manager else ():
        for area in window.screen.areas:
            area.tag_redraw()


class ExportHooks:
    """What Blender's glTF exporter calls while it runs."""

    def gather_tree_filter_tag_hook(self, tree, export_settings):
        """Leaves out the objects of the other files."""
        global _kept
        if _only is None:
            return
        _kept = 0

        def tag(uuid, instance_kept):
            global _kept
            node = tree.nodes[uuid]
            if instance_kept is None:
                kept = node.blender_object is None or node.blender_object.name in _only
            else:
                kept = instance_kept  # what an instance shows goes with the instance
            if not kept:
                node.keep_tag = False
            elif node.keep_tag:
                _kept += 1
            instancer = node.blender_type == type(node).INST_COLLECTION or getattr(node, "is_instancer", False)
            inside = getattr(node, "children_type", {})
            shown = getattr(type(node), "CHILDREN_IS_IN_COLLECTION", None)
            for child in node.children:
                in_instance = instancer and inside.get(child, shown) == shown
                tag(child, kept if in_instance else instance_kept)

        for root in tree.roots:
            tag(root, None)

    def gather_node_mesh_hook(self, export_mesh, blender_object, export_settings):
        """Asked before each object's mesh is read. Blender's exporter can't
        apply an object's modifiers and keep its shape keys, so those with
        shape keys go without modifiers, and only those."""
        global _asked
        if _only is not None and "gltf_apply" in export_settings:
            _asked = True
            export_settings["gltf_apply"] = blender_object is None or not project.has_shape_keys(blender_object)

    def gather_node_hook(self, gltf2_object, blender_object, export_settings):
        """An export by hand: the problems of what it exports are shown too."""
        if _only is not None or blender_object is None:
            return
        report = getattr(self, "report", None)
        if report is None:
            report = self.report = Report()
        sch, _ = schema(bpy.context)
        for message in project.object_problems(sch, blender_object, plain):
            report.problems.append(("OBJECT", blender_object.name, message))
        show_later(report)


def show_later(report):
    global last
    if last is not report:
        last = report
        if not bpy.app.background:
            bpy.app.timers.register(lambda: show(report), first_interval=0.1)


@bpy.app.handlers.persistent
def after_save(filepath, *_):
    """`save_post`: exports, or asks once where to."""
    # "Save Copy" and the startup file don't count as saving.
    if isinstance(filepath, str) and (not filepath or not _same_file(filepath, bpy.data.filepath)):
        return
    context = bpy.context
    scene = context.scene
    if scene is None or game() is None:
        return
    files, _ = project.files_of(scene.collection, scene.ponko_export_path.strip())
    if files:
        if scene.ponko_export_on_save:
            export(context)
    elif scene.ponko_ask and not bpy.app.background:
        bpy.app.timers.register(ask, first_interval=0.0)


def ask():
    window = bpy.context.window or bpy.context.window_manager.windows[0]
    with bpy.context.temp_override(window=window):
        bpy.ops.ponko.choose_target("INVOKE_DEFAULT")


def _same_file(a, b):
    return os.path.realpath(a) == os.path.realpath(b)
