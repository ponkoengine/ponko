"""Ponko: a Blender add-on that exports a game's levels and models when you
save, offers the `ponko:` custom properties the game reads, and shows what
is wrong with them. See the guide's "From Blender to the game".

Install it with `ponko blender install`. It adds a "Ponko" tab to the 3D
viewport's sidebar (N) and a "Ponko" panel to Object Properties.

`schema.py` (the properties) and `project.py` (files and folders) need no
Blender; `export.py` does the exporting.
"""

bl_info = {
    "name": "Ponko",
    "description": "Exports to a Ponko game when you save, and offers and checks the ponko: properties it reads",
    "author": "Ponko contributors",
    "version": (0, 2, 0),
    "blender": (3, 6, 0),
    "location": "3D Viewport > Sidebar > Ponko",
    "category": "Import-Export",
}

try:
    import bpy
    from bpy.props import BoolProperty, EnumProperty, StringProperty
except ImportError:  # Imported outside Blender (the tests).
    bpy = None

from . import project
from . import schema as ponko_schema

if bpy is not None:
    from . import export

    # Over this many seconds, exporting at every save gets in the way.
    SLOW = 3.0

    _items = []  # Blender needs the menu's strings kept alive.

    def _key_items(self, context):
        sch, _ = export.schema(context)
        keys = sch.keys() if sch else []
        _items[:] = [(k, k, sch.properties[k].description[:200]) for k in keys] or [("", "(no schema)", "")]
        return _items

    class PONKO_OT_add_property(bpy.types.Operator):
        """Add a ponko: property the game reads to the active object"""

        bl_idname = "ponko.add_property"
        bl_label = "Add Ponko property"
        bl_property = "key"
        bl_options = {"REGISTER", "UNDO"}

        key: EnumProperty(name="Property", items=_key_items)

        def invoke(self, context, event):
            context.window_manager.invoke_search_popup(self)
            return {"FINISHED"}

        def execute(self, context):
            sch, error = export.schema(context)
            obj = context.object
            if sch is None or obj is None or not self.key:
                self.report({"ERROR"}, error or "select an object")
                return {"CANCELLED"}
            prop = sch.properties[self.key]
            if self.key not in obj.keys():
                obj[self.key] = prop.default(project.first_clip(obj))
                obj.id_properties_ui(self.key).update(description=prop.description[:200])
            return {"FINISHED"}

    class PONKO_OT_export(bpy.types.Operator):
        """Export this scene's files into the game's assets now"""

        bl_idname = "ponko.export"
        bl_label = "Export"

        def execute(self, context):
            report = export.export(context)
            if report.error:
                self.report({"ERROR"}, report.error)
                return {"CANCELLED"}
            self.report({"INFO"}, "exported " + ", ".join(report.files))
            return {"FINISHED"}

    class PONKO_OT_choose_target(bpy.types.Operator):
        """Choose the file below the game's assets this scene is exported to"""

        bl_idname = "ponko.choose_target"
        bl_label = "Export this scene to the game when saving"

        target: StringProperty(name="assets/", description="The .glb file, below the game's assets folder")

        def invoke(self, context, event):
            self.target = project.suggest_target(export.game(), bpy.data.filepath)
            return context.window_manager.invoke_props_dialog(self, width=420)

        def draw(self, context):
            self.layout.prop(self, "target")
            try:
                name = project.target_name(self.target)
            except ValueError as e:
                self.layout.label(text=str(e), icon="ERROR")
                return
            if (export.game() / "assets" / name).is_file():
                self.layout.label(text="Replaces the file that is there", icon="INFO")

        def execute(self, context):
            try:
                context.scene.ponko_export_path = project.target_name(self.target)
            except ValueError as e:
                self.report({"ERROR"}, str(e))
                return {"CANCELLED"}
            # Keeps the answer in the .blend, and exports.
            context.scene.ponko_export_on_save = True
            bpy.ops.wm.save_mainfile()
            return {"FINISHED"}

        def cancel(self, context):
            context.scene.ponko_ask = False

    class PONKO_OT_own_file(bpy.types.Operator):
        """Export the active collection to a file of its own"""

        bl_idname = "ponko.own_file"
        bl_label = "Collection to its own file"
        bl_options = {"REGISTER", "UNDO"}

        def execute(self, context):
            collection = context.collection
            collection[project.FILE] = f"props/{collection.name.lower().replace(' ', '_')}.glb"
            return {"FINISHED"}

    class PONKO_OT_select(bpy.types.Operator):
        """Select what this is about"""

        bl_idname = "ponko.select"
        bl_label = "Select"
        bl_options = {"REGISTER", "UNDO"}

        kind: StringProperty()
        name: StringProperty()

        def execute(self, context):
            if self.kind == "COLLECTION":
                layer = _layer_collection(context.view_layer.layer_collection, self.name)
                if layer is not None:
                    context.view_layer.active_layer_collection = layer
                return {"FINISHED"}
            obj = context.view_layer.objects.get(self.name)
            if obj is None:
                self.report({"WARNING"}, f"{self.name} is not in this view layer")
                return {"CANCELLED"}
            if context.mode != "OBJECT":
                bpy.ops.object.mode_set(mode="OBJECT")
            for other in context.selected_objects:
                other.select_set(False)
            obj.hide_set(False)
            obj.select_set(True)
            context.view_layer.objects.active = obj
            return {"FINISHED"}

    def _layer_collection(layer, name):
        if layer.collection.name == name:
            return layer
        for child in layer.children:
            found = _layer_collection(child, name)
            if found is not None:
                return found
        return None

    def _draw_object(layout, context):
        """The active object's ponko: properties."""
        sch, error = export.schema(context)
        if sch is None:
            if error:
                layout.label(text=error, icon="ERROR")
            elif export.game() is None:
                layout.label(text="Save the .blend in a game's folder", icon="INFO")
                layout.prop(context.scene, "ponko_schema_path", text="Schema")
            else:
                layout.label(text="Run the game once: it lists its properties", icon="INFO")
            return
        obj = context.object
        if obj is None:
            return
        layout.operator(PONKO_OT_add_property.bl_idname, icon="ADD")
        for key in sorted(k for k in obj.keys() if k.startswith("ponko")):
            layout.prop(obj, f'["{key}"]', text=key)
        for problem in project.object_problems(sch, obj, export.plain):
            layout.label(text=problem, icon="ERROR")

    class PONKO_PT_object(bpy.types.Panel):
        bl_label = "Ponko"
        bl_space_type = "PROPERTIES"
        bl_region_type = "WINDOW"
        bl_context = "object"

        def draw(self, context):
            _draw_object(self.layout, context)

    class _Sidebar:
        bl_space_type = "VIEW_3D"
        bl_region_type = "UI"
        bl_category = "Ponko"

    class PONKO_PT_export(_Sidebar, bpy.types.Panel):
        bl_label = "Export"

        def draw(self, context):
            layout = self.layout
            scene = context.scene
            game = export.game()
            if game is None:
                layout.label(text="Not in a game's folder", icon="INFO")
                layout.label(text="Save the .blend below a folder with")
                layout.label(text="assets/ and a Cargo.toml or CMakeLists.txt")
                return
            layout.label(text=f"Game: {game.name}", icon="FILE_FOLDER")
            layout.prop(scene, "ponko_export_path", text="assets/")
            layout.prop(scene, "ponko_export_on_save")
            collection = context.collection
            if collection is not None and collection != scene.collection:
                if project.FILE in collection.keys():
                    layout.prop(collection, f'["{project.FILE}"]', text=collection.name)
                else:
                    layout.operator(PONKO_OT_own_file.bl_idname, text=f"{collection.name}: a file of its own", icon="ADD")
            layout.operator(PONKO_OT_export.bl_idname, icon="EXPORT")
            self._draw_last(layout, scene)

        def _draw_last(self, layout, scene):
            last = export.last
            if last is None:
                return
            count = len(last.problems)
            found = "no problems" if not count else "1 problem" if count == 1 else f"{count} problems"
            if last.error:
                layout.label(text=last.error, icon="ERROR")
            layout.label(text=f"Last: {last.at}, {last.seconds:.1f} s, {found}")
            if last.seconds > SLOW and scene.ponko_export_on_save:
                layout.label(text="Slow: turn off \"when saving\" and use Export", icon="TIME")
            for kind, name, message in last.problems[:20]:
                box = layout.box()
                if name:
                    op = box.operator(PONKO_OT_select.bl_idname, text=name, icon="RESTRICT_SELECT_OFF")
                    op.kind, op.name = kind, name
                box.label(text=message, icon="ERROR")
            if count > 20:
                layout.label(text=f"and {count - 20} more, in the system console")

    class PONKO_PT_properties(_Sidebar, bpy.types.Panel):
        bl_label = "Properties"

        def draw(self, context):
            _draw_object(self.layout, context)

    class glTF2ExportUserExtension(export.ExportHooks):
        """Picked up by Blender's glTF exporter."""

    _classes = (
        PONKO_OT_add_property,
        PONKO_OT_export,
        PONKO_OT_choose_target,
        PONKO_OT_own_file,
        PONKO_OT_select,
        PONKO_PT_object,
        PONKO_PT_export,
        PONKO_PT_properties,
    )

    def register():
        scene = bpy.types.Scene
        scene.ponko_export_path = StringProperty(
            name="Export to",
            description="The .glb file this scene is exported to, below the game's assets folder",
        )
        scene.ponko_export_on_save = BoolProperty(
            name="Export when saving",
            description="Export this scene into the game's assets whenever the .blend is saved",
            default=True,
        )
        scene.ponko_ask = BoolProperty(default=True, options={"HIDDEN"})
        scene.ponko_schema_path = StringProperty(
            name="Ponko schema",
            description="A ponko-schema.json to use instead of the game's own (`ponko schema` writes one)",
            subtype="FILE_PATH",
        )
        for c in _classes:
            bpy.utils.register_class(c)
        bpy.app.handlers.save_post.append(export.after_save)

    def unregister():
        bpy.app.handlers.save_post.remove(export.after_save)
        for c in reversed(_classes):
            bpy.utils.unregister_class(c)
        scene = bpy.types.Scene
        del scene.ponko_export_path, scene.ponko_export_on_save, scene.ponko_ask, scene.ponko_schema_path
