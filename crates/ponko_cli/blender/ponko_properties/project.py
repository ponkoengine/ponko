"""Where things are, without Blender: the game a `.blend` belongs to, the
schema the game wrote, and which objects go to which exported file. Tested
by `test_ponko_properties.py` with plain Python.
"""

import json
import pathlib

from . import schema as ponko_schema

# The custom property of a collection that is exported to a file of its own.
FILE = "ponko:file"
BUILD_FILES = ("Cargo.toml", "CMakeLists.txt")


def find_game(blend):
    """The folder of the game that the file `blend` is in: the closest one
    upwards with an `assets` folder and a `Cargo.toml` or `CMakeLists.txt`.
    None for a file outside a game, or one that was never saved."""
    if not blend:
        return None
    for folder in pathlib.Path(blend).resolve().parents:
        if (folder / "assets").is_dir() and any((folder / f).is_file() for f in BUILD_FILES):
            return folder
    return None


def find_schema(game):
    """The game's `ponko-schema.json`: the one its last run left in
    `target/`, or one `ponko schema` wrote next to it, whichever is newer.
    None if the game hasn't run yet."""
    found = [p for p in (game / "target" / "ponko-schema.json", game / "ponko-schema.json") if p.is_file()]
    return max(found, key=lambda p: p.stat().st_mtime, default=None)


def suggest_target(game, blend):
    """Where `blend` is most likely exported to, below `assets/`: a file of
    the same name that is there already, next to a `.blend` kept in the
    assets, or `levels/<name>.glb`."""
    assets = game / "assets"
    blend = pathlib.Path(blend).resolve()
    name = blend.stem + ".glb"
    there = sorted(assets.rglob(name), key=lambda p: (len(p.parts), str(p)))
    if there:
        return there[0].relative_to(assets).as_posix()
    try:
        return (blend.parent.relative_to(assets.resolve()) / name).as_posix()
    except ValueError:
        return f"levels/{name}"


def target_name(text):
    """The path below `assets/` that `text` names, tidied (`assets/` in
    front dropped, `.glb` added). ValueError says what is wrong with it."""
    if not isinstance(text, str) or not text.strip():
        raise ValueError("no file name")
    name = text.strip().replace("\\", "/")
    if name.startswith("assets/"):
        name = name[len("assets/"):]
    path = pathlib.PurePosixPath(name)
    if path.is_absolute() or ".." in path.parts or ":" in name or name.endswith("/"):
        raise ValueError(f"{json.dumps(text)} is not a file below assets/")
    if path.suffix.lower() == ".gltf":
        raise ValueError(f"{json.dumps(text)}: the export writes .glb files")
    if path.suffix.lower() != ".glb":
        path = path.with_name(path.name + ".glb")
    return path.as_posix()


def files_of(root, main):
    """Which objects go to which file. `root` is the scene's collection
    (anything with `name`, `objects`, `children` and custom properties);
    `main` is the scene's own target, or "" without one.

    A collection with the property `ponko:file` goes to that file with the
    collections in it; the rest goes to `main`. Returns each file's object
    names, and the problems, as (collection name, message)."""
    files = {main: {}} if main else {}  # dicts as sets that keep their order
    problems = []

    def walk(collection, target):
        for key in collection.keys():
            if key.startswith(ponko_schema.PREFIX) and key != FILE:
                problems.append((collection.name, ponko_schema.unknown_key(key, [FILE])))
        if FILE in collection.keys():
            try:
                target = target_name(collection[FILE])
            except ValueError as e:
                problems.append((collection.name, f"\"{FILE}\": {e}"))
                target = ""
        if target:
            objects = files.setdefault(target, {})
            for o in collection.objects:
                objects[o.name] = None
        for child in collection.children:
            walk(child, target)

    walk(root, main)
    return {target: list(objects) for target, objects in files.items()}, problems


def has_shape_keys(obj):
    """Whether `obj` is a mesh with a shape besides its basis. (Blender
    doesn't export those of a curve.)"""
    if getattr(obj, "type", "MESH") != "MESH":
        return False
    keys = getattr(getattr(obj, "data", None), "shape_keys", None)
    return keys is not None and len(keys.key_blocks) > 1


def first_clip(obj):
    """The name of a clip that `obj`, or else something parented to it, is
    exported with; None without one."""
    for o in (obj, *getattr(obj, "children_recursive", ())):
        data = getattr(o, "animation_data", None)
        action = getattr(data, "action", None)
        if action is not None:
            return action.name
        for track in getattr(data, "nla_tracks", ()):
            return track.name
    return None


# Modifiers that are exported in their own way, or that don't change the mesh.
OTHER_MODIFIERS = ("ARMATURE", "COLLISION", "PARTICLE_SYSTEM")


def modifiers(obj):
    """The names of the modifiers that change `obj`'s mesh."""
    return [m.name for m in getattr(obj, "modifiers", ()) if m.show_viewport and m.type not in OTHER_MODIFIERS]


def object_problems(sch, obj, plain=lambda v: v):
    """What is wrong with `obj`'s `ponko:` properties. `plain` turns a
    property's value into plain Python."""
    props = {k: plain(obj[k]) for k in obj.keys() if k.startswith("ponko")}
    out = sch.check_properties(props) if sch is not None else []
    data = getattr(obj, "data", None)
    for key in data.keys() if hasattr(data, "keys") else ():
        if key.startswith(ponko_schema.PREFIX):
            out.append(f"\"{key}\" is on the object's data, where the game doesn't read it: put it on the object")
    return out
