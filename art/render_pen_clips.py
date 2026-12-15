"""Render the Facet Trainer pen-gesture clips. Headless Blender only:

    taskpolicy -b /Applications/Blender.app/Contents/MacOS/Blender -b -P art/render_pen_clips.py -- --out crates/facet-app/assets/trainer

Everything is built here with bpy: a Surface Pen, a faint screen plane, lights, camera. Nothing is keyframed.
`pose(clip, t)` is a pure function from a clip name and a time in seconds to every animated value; the renderer
calls it once per frame, applies the result to the scene and renders a still. First and last poses of every
clip are equal, so the clips loop. See art/README.md for the arguments.
"""

import argparse
import json
import math
import os
import sys
import time

import bpy
import bmesh
from mathutils import Matrix, Vector

FPS_DEFAULT = 24

# ---------- colours (Midnight Ink + Quiet Sky; sRGB hex, converted to linear for Blender) ----------
CANVAS = "0E1015"
SURFACE = "171A22"
SEPARATOR = "2B3040"
ACCENT = "5AC8FA"
TEXT = "F5F6FA"
SILVER = "C9CED6"
SILVER_DARK = "6E7687"
CAP = "5B6377"
NIB = "15171C"


def lin(hex6, alpha=1.0):
    def c(v):
        v /= 255.0
        return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4

    return (c(int(hex6[0:2], 16)), c(int(hex6[2:4], 16)), c(int(hex6[4:6], 16)), alpha)


# ---------- timing helpers (pure) ----------
def smooth(x):
    x = min(1.0, max(0.0, x))
    return x * x * (3.0 - 2.0 * x)


def track(t, keys):
    """Piecewise value through (time, value) keys with smoothstep easing; holds the ends."""
    if t <= keys[0][0]:
        return keys[0][1]
    for (t0, v0), (t1, v1) in zip(keys, keys[1:]):
        if t <= t1:
            return v0 + (v1 - v0) * smooth((t - t0) / (t1 - t0)) if t1 > t0 else v1
    return keys[-1][1]


def pulse(t, start, end, edge=0.07):
    """0 -> 1 at `start`, back to 0 at `end`, with short eased edges (a button press)."""
    return smooth((t - start) / edge) * (1.0 - smooth((t - end) / edge))


def ripple(t, start, life=0.5):
    """(radius 0..1, alpha 1..0) of a ring that starts expanding at `start`."""
    x = (t - start) / life
    if x < 0.0 or x > 1.0:
        return 0.0, 0.0
    return smooth(x) ** 0.6, (1.0 - x) ** 1.5


# ---------- the clips (pure): every animated value as a function of time ----------
HOVER_H = 0.16  # tip height above the screen while hovering
HOME = (-0.48, -0.05)  # where the tip rests over the screen
DURATION = {}  # seconds, for clips that are not 2.5 s long (none today)
# The names are the Trainer's clip keys (`Step::clip` in crates/facet-app/src/trainer.rs).
CLIPS = [
    "hover",
    "tap",
    "pressure",
    "side-tap",
    "side-double",
    "nav-pan",
    "nav-side-zoom",
    "nav-eraser-zoom",
    "top-double",
    "top-hold",
]
TRAIL_DOTS = 44
SCROLL_KEYS = [(0.6, 0.0), (1.05, 0.38), (1.6, -0.38), (2.0, 0.0)]  # (time, tip y offset) of the scroll drag
INK_DOTS = 18


def duration(clip):
    return DURATION.get(clip, 2.5)


def blank():
    return {
        "x": HOME[0],
        "y": HOME[1],
        "h": HOVER_H,  # height of the end nearest the screen
        "flip": 0.0,  # 0 = tip down, 1 = eraser down
        "side": 0.0,  # side button pressed 0..1
        "top": 0.0,  # top button pressed 0..1
        "contact": 0.0,  # ring on the screen: 0 = none, else pressure 0..1
        "in_range": 1.0,  # hover marker opacity
        "ripples": [],  # (where, radius 0..1, alpha) with where = "screen" or "top"
        "trail": [],  # (x, y, size) accent dots on the screen
        "ink": [],  # (x, y, alpha) pale marks waiting to be erased
        "content_dy": 0.0,  # page lines on the screen move by this (scroll)
        "content_scale": 1.0,  # ...or scale by this (zoom)
        "content": 0.0,  # opacity of those page lines
        "frame_glow": 0.0,  # the screen edge lights up on a mode change
        "top_fill": 0.0,  # 0..1 arc that fills while the top button is held
    }


def stroke(t, t0, t1, a, b, press, count=TRAIL_DOTS, fade=None):
    """Tip position on a straight stroke a -> b between t0 and t1, and the dots already laid down."""
    u = smooth((t - t0) / (t1 - t0))
    pos = (a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u)
    dots = []
    if t >= t0:
        vis = 1.0 if fade is None else 1.0 - smooth((t - fade[0]) / (fade[1] - fade[0]))
        for i in range(count):
            v = i / (count - 1)
            if v <= u and vis > 0.0:
                dots.append((a[0] + (b[0] - a[0]) * v, a[1] + (b[1] - a[1]) * v, press(v) * vis))
    return pos, dots


def pose(clip, t):
    s = blank()
    T = duration(clip)
    if clip == "hover":
        # Out of range, down to a hover, a small drift, back up.
        s["h"] = track(t, [(0.0, 0.62), (0.7, HOVER_H), (1.8, HOVER_H), (2.5, 0.62)])
        s["in_range"] = track(t, [(0.25, 0.0), (0.6, 1.0), (1.9, 1.0), (2.25, 0.0)])
        drift = track(t, [(0.7, 0.0), (1.25, 1.0), (1.8, 0.0)])
        s["x"] += 0.16 * drift
    elif clip == "tap":
        s["h"] = track(t, [(0.8, HOVER_H), (1.0, 0.0), (1.22, 0.0), (1.45, HOVER_H)])
        s["contact"] = 0.45 * pulse(t, 0.98, 1.22, 0.04)
        s["ripples"].append(("screen",) + ripple(t, 1.0, 0.7))
    elif clip == "pressure":
        a, b = (-0.86, -0.05), (-0.2, -0.05)
        press = lambda v: 0.12 + 0.88 * smooth((v - 0.35) / 0.4)
        (s["x"], s["y"]), s["trail"] = stroke(t, 0.45, 1.85, a, b, press, fade=(2.0, 2.3))
        u = smooth((t - 0.45) / 1.4)
        s["h"] = track(t, [(0.0, HOVER_H), (0.2, HOVER_H), (0.42, 0.0), (1.9, 0.0), (2.1, HOVER_H)])
        s["contact"] = press(u) * pulse(t, 0.42, 1.92, 0.04)
        back = smooth((t - 2.05) / 0.4)
        s["x"] += (a[0] - s["x"]) * back
        if t < 0.45:
            s["x"], s["y"] = a
    elif clip == "side-tap":
        s["side"] = pulse(t, 0.4, 2.0)
        s["h"] = track(t, [(0.95, HOVER_H), (1.12, 0.0), (1.32, 0.0), (1.5, HOVER_H)])
        s["contact"] = 0.45 * pulse(t, 1.1, 1.32, 0.04)
        s["ripples"].append(("screen",) + ripple(t, 1.12, 0.7))
    elif clip == "side-double":
        # Hovering: two quick side clicks, then the screen edge lights up (the mode changed).
        s["side"] = max(pulse(t, 0.55, 0.75, 0.05), pulse(t, 0.95, 1.15, 0.05))
        s["ripples"].append(("side",) + ripple(t, 0.58, 0.5))
        s["ripples"].append(("side",) + ripple(t, 0.98, 0.5))
        s["frame_glow"] = pulse(t, 1.2, 2.2, 0.2)
    elif clip == "nav-pan":
        # Nav (edge lit the whole clip): the bare tip drags up, then down, and the page follows. No button.
        s["frame_glow"] = 1.0
        s["h"] = track(t, [(0.45, HOVER_H), (0.6, 0.0), (2.0, 0.0), (2.15, HOVER_H)])
        dy = track(t, SCROLL_KEYS)
        s["y"] += dy
        s["contact"] = 0.4 * pulse(t, 0.6, 2.0, 0.04)
        s["content"] = 1.0
        s["content_dy"] = dy * 0.5
        s["trail"] = scroll_trail(t)
    elif clip == "nav-side-zoom":
        # Nav: the tip is panning; the side button goes down mid-drag and the same drag zooms.
        s["frame_glow"] = 1.0
        s["h"] = track(t, [(0.3, HOVER_H), (0.45, 0.0), (1.95, 0.0), (2.1, HOVER_H)])
        pan = track(t, [(0.45, 0.0), (0.95, 0.2), (1.95, 0.2), (2.4, 0.0)])
        zoom = track(t, [(1.1, 0.0), (1.75, 1.0), (1.95, 1.0), (2.4, 0.0)])
        s["y"] += pan + 0.24 * track(t, [(1.1, 0.0), (1.75, 1.0), (1.95, 1.0), (2.4, 0.0)])
        s["side"] = pulse(t, 1.0, 1.9)
        s["ripples"].append(("side",) + ripple(t, 1.02, 0.5))
        s["contact"] = 0.4 * pulse(t, 0.45, 1.95, 0.04)
        s["content"] = 1.0
        s["content_dy"] = pan * 0.5
        s["content_scale"] = 1.0 + 0.4 * zoom
    elif clip == "nav-eraser-zoom":
        # Nav: flip the pen, put the eraser end down and swipe up: the page zooms in.
        s["frame_glow"] = 1.0
        s["flip"] = track(t, [(0.0, 0.0), (0.5, 1.0), (1.95, 1.0), (2.45, 0.0)])
        lift = math.sin(math.pi * s["flip"]) ** 2
        down = pulse(t, 0.7, 1.75, 0.1)
        s["h"] = HOVER_H + 0.05 * lift - HOVER_H * down
        swipe = track(t, [(0.8, 0.0), (1.6, 1.0), (1.75, 1.0), (2.3, 0.0)])
        s["y"] += 0.4 * swipe
        s["contact"] = 0.5 * down
        s["content"] = 1.0
        s["content_scale"] = 1.0 + 0.4 * swipe
    elif clip == "top-double":
        s["top"] = max(pulse(t, 0.7, 0.92, 0.05), pulse(t, 1.12, 1.34, 0.05))
        s["ripples"].append(("top",) + ripple(t, 0.74, 0.55))
        s["ripples"].append(("top",) + ripple(t, 1.16, 0.55))
    elif clip == "top-hold":
        s["top"] = pulse(t, 0.5, 1.9)
        s["top_fill"] = track(t, [(0.5, 0.0), (1.7, 1.0)]) * (1.0 - smooth((t - 1.9) / 0.2))
        s["ripples"].append(("top",) + ripple(t, 1.7, 0.6))
    else:
        raise SystemExit(f"unknown clip {clip!r}; known: {', '.join(CLIPS)}")
    assert 0.0 <= t <= T + 1e-6
    return s


def scroll_trail(t):
    """Dots along the up-then-down scroll drag, fading behind the tip."""
    dots = []
    n = TRAIL_DOTS
    for i in range(n):
        ti = 0.6 + 1.4 * i / (n - 1)
        age = t - ti
        if 0.0 <= age <= 0.45 and t <= 2.05:
            dy = track(ti, SCROLL_KEYS)
            dots.append((HOME[0], HOME[1] + dy, 0.5 * (1.0 - age / 0.45)))
    return dots


# ---------- scene construction ----------
PEN_LEN = 1.5
PEN_R = 0.062
LEAN = math.radians(50.0)
CAM_POS = Vector((-0.25, -4.6, 2.05))
CAM_AIM = Vector((0.05, 0.0, 0.49))
SCREEN_W, SCREEN_D = 2.0, 1.24


def material(name, color_hex, *, metallic=0.0, roughness=0.5, emission=None, strength=0.0, alpha=1.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = lin(color_hex)
    b.inputs["Metallic"].default_value = metallic
    b.inputs["Roughness"].default_value = roughness
    b.inputs["Alpha"].default_value = alpha
    if emission:
        b.inputs["Emission Color"].default_value = lin(emission)
        b.inputs["Emission Strength"].default_value = strength
    if alpha < 1.0 or name.startswith("fx"):
        for attr, value in (("surface_render_method", "BLENDED"), ("blend_method", "BLEND")):
            try:
                setattr(m, attr, value)
            except (AttributeError, TypeError):
                pass
        try:
            m.use_transparency_overlap = True
        except AttributeError:
            pass
    return m


def set_fx(mat, alpha, strength=None):
    b = mat.node_tree.nodes["Principled BSDF"]
    b.inputs["Alpha"].default_value = max(0.0, min(1.0, alpha))
    if strength is not None:
        b.inputs["Emission Strength"].default_value = strength


def add_object(name, mesh_builder, mat, parent=None, smooth_sides=True):
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    mesh_builder(bm)
    bm.normal_update()
    bm.to_mesh(mesh)
    bm.free()
    if smooth_sides:
        for p in mesh.polygons:
            p.use_smooth = abs(p.normal.z) < 0.9
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj.data.materials.append(mat)
    if parent is not None:
        obj.parent = parent
    return obj


def frustum(bm, z0, z1, r0, r1, segments=48):
    """A capped cone section along +Z between z0 and z1."""
    geom = bmesh.ops.create_cone(bm, cap_ends=True, segments=segments, radius1=r0, radius2=r1, depth=z1 - z0)
    bmesh.ops.translate(bm, verts=geom["verts"], vec=(0.0, 0.0, (z0 + z1) / 2.0))


def box(bm, size, center):
    geom = bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, verts=geom["verts"], vec=size)
    bmesh.ops.translate(bm, verts=geom["verts"], vec=center)


def rounded_box(bm, size, center, bevel=0.012):
    geom = bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, verts=geom["verts"], vec=size)
    bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=3, affect="EDGES")
    bmesh.ops.translate(bm, verts=bm.verts[:], vec=center)


def annulus(bm, r_in, r_out, segments=64, sweep=1.0):
    """A flat ring in the XY plane (sweep < 1 leaves it open, for the hold arc)."""
    steps = max(2, int(segments * sweep))
    inner, outer = [], []
    for i in range(steps + 1):
        a = 2.0 * math.pi * sweep * i / steps
        inner.append(bm.verts.new((r_in * math.sin(a), r_in * math.cos(a), 0.0)))
        outer.append(bm.verts.new((r_out * math.sin(a), r_out * math.cos(a), 0.0)))
    for i in range(steps):
        bm.faces.new((inner[i], outer[i], outer[i + 1], inner[i + 1]))


def disc(bm, r, segments=24):
    bmesh.ops.create_circle(bm, cap_ends=True, segments=segments, radius=r)


class Scene:
    def __init__(self, args):
        bpy.ops.wm.read_factory_settings(use_empty=True)
        sc = bpy.context.scene
        self.sc = sc
        for engine in ("BLENDER_EEVEE", "BLENDER_EEVEE_NEXT"):
            try:
                sc.render.engine = engine
                break
            except TypeError:
                continue
        try:
            sc.eevee.taa_render_samples = args.samples
        except AttributeError:
            pass
        w, h = (int(v) for v in args.size.lower().split("x"))
        sc.render.resolution_x, sc.render.resolution_y, sc.render.resolution_percentage = w, h, 100
        sc.render.film_transparent = True
        sc.render.fps = args.fps
        sc.view_settings.view_transform = "Standard"  # colours land on their hex values
        try:
            sc.view_settings.look = "None"
        except TypeError:
            pass
        img = sc.render.image_settings
        if args.png:
            img.file_format, img.color_mode = "PNG", "RGBA"
        else:
            img.file_format, img.color_mode, img.quality = "WEBP", "RGBA", args.quality

        world = bpy.data.worlds.new("world")
        world.use_nodes = True
        bg = world.node_tree.nodes["Background"]
        bg.inputs["Color"].default_value = lin("3A4154")
        bg.inputs["Strength"].default_value = 0.9
        sc.world = world

        cam = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
        sc.collection.objects.link(cam)
        cam.location = CAM_POS
        cam.rotation_euler = (CAM_AIM - CAM_POS).to_track_quat("-Z", "Y").to_euler()
        cam.data.lens = 62.0
        sc.camera = cam

        for name, pos, energy, color, size in (
            ("key", (-2.6, -3.0, 4.2), 420.0, "FFFFFF", 3.0),
            ("fill", (3.2, -3.2, 1.6), 120.0, "DDE6FF", 4.0),
            ("rim", (2.2, 2.6, 2.4), 260.0, ACCENT, 2.0),
        ):
            light = bpy.data.lights.new(name, "AREA")
            light.energy, light.size = energy, size
            light.color = lin(color)[:3]
            ob = bpy.data.objects.new(name, light)
            ob.location = pos
            ob.rotation_euler = (Vector((0.2, 0.0, 0.5)) - Vector(pos)).to_track_quat("-Z", "Y").to_euler()
            sc.collection.objects.link(ob)

        self.build_screen()
        self.build_pen()
        self.build_fx()

    # ----- screen -----
    def build_screen(self):
        glass = material("fx-screen", SURFACE, roughness=0.95, emission=SURFACE, strength=0.8, alpha=0.6)
        glass.node_tree.nodes["Principled BSDF"].inputs["Specular IOR Level"].default_value = 0.05
        add_object("screen", lambda bm: box(bm, (SCREEN_W, SCREEN_D, 0.02), (0.0, 0.0, -0.012)), glass, smooth_sides=False)
        self.frame_mat = material("fx-frame", SEPARATOR, emission=ACCENT, strength=0.0, alpha=0.95)
        t = 0.022
        for i, (size, center) in enumerate(
            (
                ((SCREEN_W + t, t, 0.012), (0.0, SCREEN_D / 2, 0.0)),
                ((SCREEN_W + t, t, 0.012), (0.0, -SCREEN_D / 2, 0.0)),
                ((t, SCREEN_D + t, 0.012), (SCREEN_W / 2, 0.0, 0.0)),
                ((t, SCREEN_D + t, 0.012), (-SCREEN_W / 2, 0.0, 0.0)),
            )
        ):
            add_object(f"frame{i}", lambda bm, s=size, c=center: box(bm, s, c), self.frame_mat, smooth_sides=False)
        # Page lines: what scrolls and zooms under the pen.
        self.content_mat = material("fx-content", "3A4154", emission="3A4154", strength=1.0, alpha=0.0)
        self.content = bpy.data.objects.new("content", None)
        self.sc.collection.objects.link(self.content)
        self.content.location = (0.42, 0.0, 0.0)
        for i, width in enumerate((0.7, 0.55, 0.64, 0.42, 0.6)):
            y = 0.3 - 0.15 * i
            add_object(f"line{i}", lambda bm, w=width, y=y: box(bm, (w, 0.045, 0.004), ((w - 0.7) / 2.0, y, 0.004)), self.content_mat, parent=self.content, smooth_sides=False)

    # ----- pen: local +Z runs from the tip (z = 0) to the top button (z = PEN_LEN); the side button faces -Y -----
    def build_pen(self):
        silver = material("silver", SILVER, metallic=0.75, roughness=0.32)
        nib = material("nib", NIB, roughness=0.6)
        cap = material("cap", CAP, metallic=0.2, roughness=0.5)
        self.cap_mat = cap
        self.button_mat = material("button", SILVER_DARK, metallic=0.5, roughness=0.4, emission=ACCENT, strength=0.0)
        self.cap_glow = material("fx-cap-glow", ACCENT, emission=ACCENT, strength=3.0, alpha=0.0)
        self.side_glow = material("fx-side-glow", ACCENT, emission=ACCENT, strength=3.0, alpha=0.0)
        cap.node_tree.nodes["Principled BSDF"].inputs["Emission Color"].default_value = lin(ACCENT)

        self.rig = bpy.data.objects.new("pen", None)
        self.sc.collection.objects.link(self.rig)
        R = PEN_R
        add_object("nib", lambda bm: frustum(bm, 0.0, 0.06, 0.012, 0.026), nib, parent=self.rig)
        add_object("taper", lambda bm: frustum(bm, 0.06, 0.26, 0.028, R), silver, parent=self.rig)
        add_object("barrel", lambda bm: frustum(bm, 0.26, 1.36, R, R), silver, parent=self.rig)
        add_object("band", lambda bm: frustum(bm, 1.36, 1.375, R * 1.02, R * 1.02), nib, parent=self.rig)
        add_object("clip", lambda bm: rounded_box(bm, (0.026, 0.05, 0.36), (-R - 0.02, 0.0, 1.17), 0.008), silver, parent=self.rig, smooth_sides=False)
        add_object("clip-foot", lambda bm: box(bm, (0.05, 0.05, 0.03), (-R, 0.0, 1.335)), silver, parent=self.rig, smooth_sides=False)
        self.cap = add_object("cap", lambda bm: frustum(bm, 1.2, PEN_LEN, R * 0.96, R * 0.96), cap, parent=self.rig)
        self.cap_shell = add_object("cap-glow", lambda bm: frustum(bm, 1.385, PEN_LEN + 0.02, R * 1.32, R * 1.32), self.cap_glow, parent=self.cap)
        self.button = add_object("side-button", lambda bm: rounded_box(bm, (0.058, 0.03, 0.34), (0.0, -R, 0.6), 0.01), self.button_mat, parent=self.rig, smooth_sides=False)
        self.button_shell = add_object("side-glow", lambda bm: rounded_box(bm, (0.1, 0.05, 0.42), (0.0, -R - 0.012, 0.6), 0.02), self.side_glow, parent=self.button, smooth_sides=False)

        # Orientation: lean to the right, side button turned to the camera.
        d = Vector((math.sin(LEAN), -0.12, math.cos(LEAN))).normalized()
        to_cam = (CAM_POS - Vector((0.0, 0.0, 0.6))).normalized()
        n = (to_cam - d * to_cam.dot(d)).normalized()
        y = -n
        x = y.cross(d).normalized()
        self.orient = Matrix((x, y, d)).transposed().to_4x4()

    # ----- effects on the screen and around the buttons -----
    def build_fx(self):
        def fx(name, builder, color=ACCENT, strength=4.0):
            mat = material(f"fx-{name}", color, emission=color, strength=strength, alpha=0.0)
            return add_object(name, builder, mat, smooth_sides=False), mat

        self.contact, self.contact_mat = fx("contact", lambda bm: annulus(bm, 0.72, 1.0))
        self.contact_fill, self.contact_fill_mat = fx("contact-fill", lambda bm: disc(bm, 0.72, 48))
        self.hover, self.hover_mat = fx("hover", lambda bm: annulus(bm, 0.82, 1.0), strength=2.0)
        self.screen_ripples = [fx(f"ripple-screen{i}", lambda bm: annulus(bm, 0.9, 1.0)) for i in range(2)]
        self.top_ripples = [fx(f"ripple-top{i}", lambda bm: annulus(bm, 0.86, 1.0)) for i in range(2)]
        self.side_ripples = [fx(f"ripple-side{i}", lambda bm: annulus(bm, 0.86, 1.0)) for i in range(2)]
        # Rings around a button stand in a plane that faces the camera (the pen's -Y side), or they would be
        # seen edge-on.
        self.top_fx = self.facing_camera("top-fx", PEN_LEN - 0.06)
        self.side_fx = self.facing_camera("side-fx", 0.6)
        for ob, _ in self.top_ripples:
            ob.parent = self.top_fx
        for ob, _ in self.side_ripples:
            ob.parent = self.side_fx
        self.trail_mat = material("fx-trail", ACCENT, emission=ACCENT, strength=3.0, alpha=0.85)
        self.trail = [add_object(f"trail{i}", lambda bm: disc(bm, 1.0), self.trail_mat, smooth_sides=False) for i in range(TRAIL_DOTS)]
        self.ink = [fx(f"ink{i}", lambda bm: disc(bm, 0.05), color=TEXT, strength=1.2) for i in range(INK_DOTS)]
        # The hold arc: one object per step so it can fill without animating geometry.
        self.arc_steps = 24
        self.arc_mat = material("fx-arc", ACCENT, emission=ACCENT, strength=4.0, alpha=0.95)
        self.arc = []
        for i in range(self.arc_steps):
            ob = add_object(f"arc{i}", lambda bm: annulus(bm, 0.17, 0.22, segments=96, sweep=1.0 / self.arc_steps), self.arc_mat, parent=self.top_fx, smooth_sides=False)
            ob.rotation_euler = (0.0, 0.0, -2.0 * math.pi * i / self.arc_steps)
            self.arc.append(ob)

    def facing_camera(self, name, z):
        ob = bpy.data.objects.new(name, None)
        self.sc.collection.objects.link(ob)
        ob.parent = self.rig
        ob.location = (0.0, -PEN_R - 0.04, z)
        ob.rotation_euler = (math.pi / 2.0, 0.0, 0.0)
        return ob

    # ----- one frame -----
    def apply(self, s):
        P = Vector((s["x"], s["y"], s["h"]))
        half = Matrix.Translation((0.0, 0.0, PEN_LEN / 2.0))
        flip = half @ Matrix.Rotation(math.pi * s["flip"], 4, "Y") @ half.inverted()
        self.rig.matrix_world = Matrix.Translation(P) @ self.orient @ flip

        # Buttons: exaggerated travel plus a glow shell around the pressed part.
        self.button.location = (0.0, 0.03 * s["side"], 0.0)
        self.button_mat.node_tree.nodes["Principled BSDF"].inputs["Emission Strength"].default_value = 3.0 * s["side"]
        set_fx(self.side_glow, 0.42 * s["side"])
        self.cap.location = (0.0, 0.0, -0.085 * s["top"])
        self.cap_mat.node_tree.nodes["Principled BSDF"].inputs["Emission Strength"].default_value = 2.5 * s["top"]
        set_fx(self.cap_glow, 0.42 * s["top"])

        # Where the near end meets the screen.
        on_screen = Vector((P.x, P.y, 0.0))
        p = s["contact"]
        touching = p > 0.001
        r = 0.06 + 0.16 * p
        self.contact.location = on_screen + Vector((0.0, 0.0, 0.006))
        self.contact.scale = (r, r, 1.0) if touching else (0.0, 0.0, 0.0)
        set_fx(self.contact_mat, 0.95 if touching else 0.0)
        self.contact_fill.location = on_screen + Vector((0.0, 0.0, 0.005))
        self.contact_fill.scale = self.contact.scale
        set_fx(self.contact_fill_mat, (0.18 + 0.4 * p) if touching else 0.0)
        hover_alpha = 0.0 if touching else 0.55 * s["in_range"] * max(0.0, 1.0 - s["h"] / 0.5)
        hr = 0.05 + 0.25 * s["h"]
        self.hover.location = on_screen + Vector((0.0, 0.0, 0.004))
        self.hover.scale = (hr, hr, 1.0)
        set_fx(self.hover_mat, hover_alpha)

        pools = {"screen": list(self.screen_ripples), "top": list(self.top_ripples), "side": list(self.side_ripples)}
        for where, radius, alpha in s["ripples"]:
            ob, mat = pools[where].pop(0)
            if where == "screen":
                ob.location = on_screen + Vector((0.0, 0.0, 0.007))
                k = 0.1 + 0.42 * radius
                ob.scale = (k, k, 1.0)
            else:
                k = 0.1 + 0.26 * radius
                ob.scale = (k, k, 1.0)
            set_fx(mat, 0.95 * alpha)
        for rest in pools.values():
            for ob, mat in rest:
                set_fx(mat, 0.0)
                ob.scale = (0.0, 0.0, 0.0)

        for i, ob in enumerate(self.trail):
            if i < len(s["trail"]):
                x, y, size = s["trail"][i]
                k = 0.012 + 0.05 * size
                ob.location = (x, y, 0.003)
                ob.scale = (k, k, 1.0)
            else:
                ob.scale = (0.0, 0.0, 0.0)
        for i, (ob, mat) in enumerate(self.ink):
            if i < len(s["ink"]):
                x, y, alpha = s["ink"][i]
                ob.location = (x, y, 0.003)
                ob.scale = (1.0, 1.0, 1.0)
                set_fx(mat, 0.8 * alpha)
            else:
                ob.scale = (0.0, 0.0, 0.0)
                set_fx(mat, 0.0)

        self.content.location = (0.42, s["content_dy"], 0.0)
        self.content.scale = (s["content_scale"], s["content_scale"], 1.0)
        set_fx(self.content_mat, 0.9 * s["content"])
        set_fx(self.frame_mat, 0.95, 5.0 * s["frame_glow"])

        filled = int(round(s["top_fill"] * self.arc_steps))
        for i, ob in enumerate(self.arc):
            ob.scale = (1.0, 1.0, 1.0) if i < filled else (0.0, 0.0, 0.0)
        bpy.context.view_layer.update()


def main():
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    ap = argparse.ArgumentParser(prog="render_pen_clips.py")
    ap.add_argument("--out", required=True, help="directory that gets one sub-directory of frames per clip")
    ap.add_argument("--clips", default="all", help="comma-separated clip names, or 'all'")
    ap.add_argument("--frames", default="", help="comma-separated frame numbers to render (default: every frame)")
    ap.add_argument("--size", default="720x405", help="frame size, WxH")
    ap.add_argument("--fps", type=int, default=FPS_DEFAULT)
    ap.add_argument("--quality", type=int, default=72, help="lossy WebP quality, 1..100")
    ap.add_argument("--samples", type=int, default=24, help="EEVEE samples per frame")
    ap.add_argument("--png", action="store_true", help="write PNG instead of WebP (for looking at stills)")
    args = ap.parse_args(argv)

    clips = CLIPS if args.clips == "all" else [c.strip() for c in args.clips.split(",") if c.strip()]
    scene = Scene(args)
    report = {"blender": bpy.app.version_string, "size": args.size, "fps": args.fps, "quality": args.quality, "samples": args.samples, "clips": {}}
    ext = "png" if args.png else "webp"
    for clip in clips:
        total = int(round(duration(clip) * args.fps))
        wanted = [int(f) for f in args.frames.split(",") if f.strip()] if args.frames else list(range(total))
        out = os.path.join(os.path.abspath(args.out), clip)
        os.makedirs(out, exist_ok=True)
        began = time.time()
        for f in wanted:
            # Frame `total` would equal frame 0, so frames 0..total-1 loop without a repeat.
            scene.apply(pose(clip, f / args.fps))
            scene.sc.render.filepath = os.path.join(out, f"{f:03d}.{ext}")
            bpy.ops.render.render(write_still=True)
        size = sum(os.path.getsize(os.path.join(out, n)) for n in os.listdir(out) if n.endswith("." + ext))
        report["clips"][clip] = {"frames": len(wanted), "of": total, "seconds": round(time.time() - began, 1), "bytes": size}
        print(f"clip {clip}: {len(wanted)} frames in {time.time() - began:.1f} s, {size} bytes", flush=True)
    if not args.frames and not args.png:
        # A render of some clips keeps the numbers of the others, and forgets clips that no longer exist.
        path = os.path.join(os.path.abspath(args.out), "render-report.json")
        try:
            with open(path) as fh:
                earlier = json.load(fh).get("clips", {})
        except (OSError, ValueError):
            earlier = {}
        merged = {c: report["clips"].get(c) or earlier.get(c) for c in CLIPS}
        report["clips"] = {c: v for c, v in merged.items() if v}
        with open(path, "w") as fh:
            json.dump(report, fh, indent=2)
            fh.write("\n")


if __name__ == "__main__":
    main()
