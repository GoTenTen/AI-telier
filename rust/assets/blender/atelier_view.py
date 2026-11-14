"""Blender without a window, for the Ai-telier's Blender panel.

Started as `blender -b [scene.blend] --python atelier_view.py`. It answers on
127.0.0.1:BLENDER_PORT the way the MCP for Blender add-on does (one JSON
command `{"type", "params"}`, one JSON answer), so Claude's tools work the same
with it, and adds what the panel needs: a picture of the scene from any side,
and a number that grows with each change. The scene is saved to ATELIER_SCENE
after each change. It stops when told to, or when the Ai-telier (ATELIER_PARENT)
is gone.
"""

import contextlib
import io
import json
import math
import os
import socket
import sys
import traceback

import bpy
from mathutils import Vector

PORT = int(os.environ.get("BLENDER_PORT", "9876"))
SCENE = os.environ.get("ATELIER_SCENE", "")
PARENT = int(os.environ.get("ATELIER_PARENT", "0") or 0)
# What has no shape to show.
SHAPELESS = {"CAMERA", "LIGHT", "LIGHT_PROBE", "SPEAKER", "EMPTY", "LATTICE", "ARMATURE"}
EYE = "AtelierEye"

changes = 0


def parent_alive():
    if not PARENT or os.name != "nt":
        return True
    import ctypes
    kernel = ctypes.windll.kernel32
    handle = kernel.OpenProcess(0x00100000, False, PARENT)  # SYNCHRONIZE
    if not handle:
        return False
    try:
        return kernel.WaitForSingleObject(handle, 0) == 0x102  # WAIT_TIMEOUT: still running
    finally:
        kernel.CloseHandle(handle)


def save():
    if SCENE:
        os.makedirs(os.path.dirname(SCENE), exist_ok=True)
        bpy.ops.wm.save_as_mainfile(filepath=SCENE, check_existing=False)


def changed():
    global changes
    changes += 1
    save()


def scene_info(params):
    scene = bpy.context.scene
    objects = [{"name": o.name, "type": o.type,
                "location": [round(float(v), 2) for v in o.location]} for o in list(scene.objects)[:30]]
    return {"name": scene.name, "object_count": len(scene.objects), "objects": objects,
            "materials_count": len(bpy.data.materials)}


def object_info(params):
    obj = bpy.data.objects.get(params.get("name", ""))
    if not obj:
        raise ValueError(f"Object not found: {params.get('name')}")
    info = {"name": obj.name, "type": obj.type, "location": list(obj.location),
            "rotation": list(obj.rotation_euler), "scale": list(obj.scale),
            "visible": obj.visible_get(),
            "materials": [s.material.name for s in obj.material_slots if s.material],
            "modifiers": [m.type for m in obj.modifiers]}
    if obj.type == "MESH" and obj.data:
        corners = [obj.matrix_world @ Vector(c) for c in obj.bound_box]
        info["world_bounding_box"] = [[min(c[i] for c in corners) for i in range(3)],
                                      [max(c[i] for c in corners) for i in range(3)]]
        info["mesh"] = {"vertices": len(obj.data.vertices), "edges": len(obj.data.edges),
                        "polygons": len(obj.data.polygons)}
    return info


def execute_code(params):
    out = io.StringIO()
    try:
        with contextlib.redirect_stdout(out):
            exec(params.get("code", ""), {"bpy": bpy})
    finally:
        changed()  # even half run, a script may have changed things
    return {"executed": True, "result": out.getvalue()}


def bounds():
    """The middle of what has a shape, and how far it reaches from it."""
    points = []
    for obj in bpy.context.scene.objects:
        if obj.type in SHAPELESS or obj.name == EYE or not obj.visible_get():
            continue
        points += [obj.matrix_world @ Vector(c) for c in obj.bound_box]
    if not points:
        return Vector((0, 0, 0)), 2.0
    low = Vector([min(p[i] for p in points) for i in range(3)])
    high = Vector([max(p[i] for p in points) for i in range(3)])
    middle = (low + high) / 2
    return middle, max(max((p - middle).length for p in points), 0.05)


def render(filepath, width, height, yaw=-45.0, pitch=22.0, zoom=1.0):
    """The scene seen from around its middle, on a clear background, in a png."""
    scene = bpy.context.scene
    middle, reach = bounds()
    data = bpy.data.cameras.new(EYE)
    data.angle = math.radians(40)
    eye = bpy.data.objects.new(EYE, data)
    scene.collection.objects.link(eye)
    side = min(width, height) / max(width, height)
    distance = reach / math.sin(data.angle * side / 2) * 1.3 / max(zoom, 0.05)
    y, p = math.radians(yaw), math.radians(max(-89.0, min(89.0, pitch)))
    eye.location = middle + Vector((math.cos(p) * math.cos(y), math.cos(p) * math.sin(y), math.sin(p))) * distance
    eye.rotation_euler = (middle - eye.location).to_track_quat("-Z", "Y").to_euler()
    data.clip_start = max(distance - reach * 2, distance * 0.001)
    data.clip_end = distance + reach * 4
    r, shading, view = scene.render, scene.display.shading, scene.view_settings
    kept = (scene.camera, r.engine, r.resolution_x, r.resolution_y, r.resolution_percentage, r.filepath,
            r.film_transparent, r.image_settings.file_format, r.image_settings.color_mode,
            shading.light, shading.color_type, shading.show_cavity, view.view_transform, view.look)
    try:
        scene.camera = eye
        r.engine = "BLENDER_WORKBENCH"
        r.resolution_x, r.resolution_y, r.resolution_percentage = int(width), int(height), 100
        r.filepath = filepath
        r.film_transparent = True
        r.image_settings.file_format = "PNG"
        r.image_settings.color_mode = "RGBA"
        shading.light = "STUDIO"
        shading.color_type = "MATERIAL"
        shading.show_cavity = True
        view.view_transform = "Standard"
        view.look = "None"
        with contextlib.redirect_stdout(io.StringIO()):
            bpy.ops.render.render(write_still=True)
    finally:
        (scene.camera, r.engine, r.resolution_x, r.resolution_y, r.resolution_percentage, r.filepath,
         r.film_transparent, r.image_settings.file_format, r.image_settings.color_mode,
         shading.light, shading.color_type, shading.show_cavity, view.view_transform, view.look) = kept
        bpy.data.objects.remove(eye)
        bpy.data.cameras.remove(data)
    return {"width": int(width), "height": int(height), "filepath": filepath, "changes": changes}


def screenshot(params):
    """What the add-on calls the 3D view's picture: here, the scene from its usual side."""
    if not params.get("filepath"):
        raise ValueError("No filepath provided")
    size = int(params.get("max_size", 800))
    return render(params["filepath"], size, round(size * 2 / 3))


def view(params):
    return render(params["filepath"], int(params.get("width", 800)), int(params.get("height", 600)),
                  float(params.get("yaw", -45)), float(params.get("pitch", 22)), float(params.get("zoom", 1)))


def new_scene(params):
    bpy.ops.wm.read_homefile(use_empty=False)
    changed()
    return {"changes": changes}


def open_model(params):
    """A saved model in place of the scene: the scene becomes a copy of it."""
    path = params.get("filepath", "")
    if not os.path.isfile(path):
        raise ValueError(f"No such file: {path}")
    bpy.ops.wm.open_mainfile(filepath=path)
    changed()
    return {"changes": changes, "filepath": bpy.data.filepath}


def hand_over(params):
    save()
    return {"filepath": bpy.data.filepath}


COMMANDS = {
    "get_scene_info": scene_info,
    "get_object_info": object_info,
    "execute_code": execute_code,
    "get_viewport_screenshot": screenshot,
    "atelier_view": view,
    "atelier_changes": lambda params: {"changes": changes},
    "atelier_new": new_scene,
    "atelier_hand_over": hand_over,
    "atelier_open": open_model,
}


def answer(command):
    kind = command.get("type", "")
    if kind not in COMMANDS:
        return {"status": "error", "message": f"Unknown command type: {kind}"}
    try:
        return {"status": "success", "result": COMMANDS[kind](command.get("params") or {})}
    except Exception as error:
        return {"status": "error", "message": f"{type(error).__name__}: {error}\n{traceback.format_exc(limit=4)}"}


def serve():
    listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    try:
        listener.bind(("127.0.0.1", PORT))
    except OSError:
        print("ATELIER-VIEW-BUSY", flush=True)
        sys.exit(3)
    listener.listen(4)
    listener.settimeout(1.0)
    print("ATELIER-VIEW-READY", flush=True)
    while True:
        try:
            conn, _ = listener.accept()
        except socket.timeout:
            if not parent_alive():
                return
            continue
        with conn:
            conn.settimeout(10)
            said = b""
            command = None
            try:
                while command is None:
                    chunk = conn.recv(65536)
                    if not chunk:
                        break  # a knock, to see if it listens
                    said += chunk
                    try:
                        command = json.loads(said.decode("utf-8"))
                    except ValueError:
                        pass
            except OSError:
                continue
            if command is None:
                continue
            if command.get("type") == "quit":
                conn.sendall(b'{"status": "success", "result": {}}')
                return
            try:
                conn.sendall(json.dumps(answer(command)).encode("utf-8"))
            except OSError:
                pass
            if command.get("type") == "atelier_hand_over":
                return


serve()
