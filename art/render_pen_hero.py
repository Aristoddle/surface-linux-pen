"""Facet hero pen: a Surface Pen modelled from primitives and rendered with Cycles.

    blender -b -P render_pen_hero.py -- --out DIR [--width 2400] [--height 1000] [--samples 256]

Writes base.png (the pen on a transparent background), one white-on-transparent mask per part
(tip, side, eraser, top) with the rest of the pen occluding it, and hero.json with each part's centre in the frame
(0..1, y down). The app tints and fades the masks itself, so the accent colour stays a theme decision.

Units: 1 Blender unit = 1 cm. The pen lies along +X, nib at x = 0; its flat (with the side button) faces +Z.
"""
import bpy, bmesh, json, math, os, sys
from mathutils import Vector, Euler
from bpy_extras.object_utils import world_to_camera_view

argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
def opt(name, default):
    return type(default)(argv[argv.index(name) + 1]) if name in argv else default
OUT = os.path.abspath(opt("--out", "out"))
W, H, SAMPLES = opt("--width", 2400), opt("--height", 1000), opt("--samples", 256)

LENGTH, R, FLAT_Z = 14.6, 0.485, 0.405
CONE0, CONE1 = 0.34, 1.80        # nib ends, barrel starts
SEAM0, SEAM1 = 13.42, 13.46      # hairline between barrel and cap
TOP0 = 14.30                     # the cap's clickable end
BTN = (2.55, 6.15)               # side button along x

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
pen = bpy.data.objects.new("pen", None)
scene.collection.objects.link(pen)


def lathe(name, profile, segs=128):
    """A surface of revolution around X from (x, radius) pairs; closed with caps where the radius is not 0."""
    bm = bmesh.new()
    rings = []
    for x, r in profile:
        rings.append([bm.verts.new((x, r * math.cos(2 * math.pi * i / segs), r * math.sin(2 * math.pi * i / segs))) for i in range(segs)])
    for a, b in zip(rings, rings[1:]):
        for i in range(segs):
            bm.faces.new((a[i], a[(i + 1) % segs], b[(i + 1) % segs], b[i]))
    bm.faces.new(list(reversed(rings[0])))
    bm.faces.new(rings[-1])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    for p in me.polygons:
        p.use_smooth = True
    ob = bpy.data.objects.new(name, me)
    scene.collection.objects.link(ob)
    ob.parent = pen
    return ob


def box(name, lo, hi, bevel=0.0, segs=6):
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    for v in bm.verts:
        v.co = Vector(((lo[i] + hi[i]) / 2 + v.co[i] * (hi[i] - lo[i]) for i in range(3)))
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    ob = bpy.data.objects.new(name, me)
    scene.collection.objects.link(ob)
    ob.parent = pen
    if bevel:
        m = ob.modifiers.new("bevel", "BEVEL")
        m.width, m.segments, m.limit_method = bevel, segs, "ANGLE"
        for p in me.polygons:
            p.use_smooth = True
    return ob


def cut_flat(ob, x0, x1):
    """Plane the +Z side off between x0 and x1: the Surface Pen's flat."""
    cutter = box(ob.name + "-cut", (x0, -1, FLAT_Z), (x1, 1, 2))
    m = ob.modifiers.new("flat", "BOOLEAN")
    m.operation, m.object, m.solver = "DIFFERENCE", cutter, "EXACT"
    cutter.hide_render = True
    cutter.display_type = "WIRE"
    b = ob.modifiers.new("soften", "BEVEL")
    b.width, b.segments, b.limit_method, b.angle_limit = 0.035, 4, "ANGLE", math.radians(20)
    n = ob.modifiers.new("normals", "WEIGHTED_NORMAL")
    n.keep_sharp = False
    return cutter


def material(name, color, metallic, rough, coat=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*color, 1)
    b.inputs["Metallic"].default_value = metallic
    b.inputs["Roughness"].default_value = rough
    if coat:
        b.inputs["Coat Weight"].default_value = coat
        b.inputs["Coat Roughness"].default_value = 0.25
    return m


PLATINUM = (0.80, 0.81, 0.83)
M_BODY = material("anodised", PLATINUM, 1.0, 0.36)
M_CAP = material("cap", (0.70, 0.71, 0.73), 1.0, 0.44)
M_BTN = material("button", (0.74, 0.75, 0.77), 1.0, 0.30)
M_NIB = material("nib", (0.10, 0.105, 0.115), 0.0, 0.5, coat=0.4)
M_SEAM = material("seam", (0.02, 0.02, 0.022), 0.0, 0.8)

# Tip: a dark nib, then a gently convex cone up to the barrel.
nib = lathe("nib", [(0.0, 0.0), (0.02, 0.035), (0.10, 0.060), (CONE0, 0.105), (CONE0, 0.0)])
cone_profile = [(CONE0, 0.0), (CONE0, 0.125)]
for i in range(1, 25):
    t = i / 24
    cone_profile.append((CONE0 + (CONE1 - CONE0) * t, 0.125 + (R - 0.125) * (1 - (1 - t) ** 1.7)))
cone = lathe("cone", cone_profile + [(CONE1, 0.0)])
barrel = lathe("barrel", [(CONE1, 0.0), (CONE1, R), (SEAM0, R), (SEAM0, 0.0)])
seam = lathe("seam", [(SEAM0, 0.0), (SEAM0, R - 0.035), (SEAM1, R - 0.035), (SEAM1, 0.0)])
cap_profile = [(SEAM1, 0.0), (SEAM1, R - 0.012), (SEAM1 + 0.03, R), (TOP0, R)]
cap = lathe("cap", cap_profile + [(TOP0, 0.0)])
top_profile = [(TOP0, 0.0), (TOP0, R)]
for i in range(1, 17):                        # rounded shoulder into a nearly flat end
    a = math.pi / 2 * i / 16
    top_profile.append((LENGTH - 0.10 + 0.10 * math.sin(a), R - 0.10 + 0.10 * math.cos(a)))
top = lathe("top", top_profile + [(LENGTH, 0.0)])
for ob, x0, x1 in ((barrel, CONE1 + 0.55, SEAM0 + 0.01), (cap, SEAM1 - 0.01, TOP0 + 0.01), (top, TOP0 - 0.01, LENGTH + 0.2), (seam, SEAM0 - 0.01, SEAM1 + 0.01)):
    cut_flat(ob, x0, x1)
# The flat fades into the round barrel near the cone on the real pen; a short ramp stands in for it.
button = box("button", (BTN[0], -0.165, FLAT_Z - 0.05), (BTN[1], 0.165, FLAT_Z + 0.016), bevel=0.014)
groove = box("groove", (BTN[0] - 0.014, -0.179, FLAT_Z - 0.03), (BTN[1] + 0.014, 0.179, FLAT_Z + 0.003), bevel=0.006)

for ob, mat in ((nib, M_NIB), (cone, M_BODY), (barrel, M_BODY), (seam, M_SEAM), (cap, M_CAP), (top, M_CAP), (button, M_BTN), (groove, M_SEAM)):
    ob.data.materials.append(mat)

PARTS = {"tip": [nib, cone], "side": [button], "eraser": [cap], "top": [top]}
ANCHOR = {"tip": Vector((0.75, 0, 0.0)), "side": Vector(((BTN[0] + BTN[1]) / 2, 0, FLAT_Z)),
          "eraser": Vector(((SEAM1 + TOP0) / 2, 0, FLAT_Z)), "top": Vector((LENGTH, 0, 0.0))}

# Pose: the flat faces the viewer and a little up, the pen runs from lower left to upper right, tip nearer the camera.
pen.rotation_euler = Euler((math.radians(58), math.radians(-11), math.radians(-20)), "XYZ")
pen.location = (0, 0, 0)

cam_data = bpy.data.cameras.new("cam")
cam_data.lens, cam_data.sensor_width = 200, 36
cam = bpy.data.objects.new("cam", cam_data)
scene.collection.objects.link(cam)
scene.camera = cam
scene.render.resolution_x, scene.render.resolution_y, scene.render.resolution_percentage = W, H, 100
bpy.context.view_layer.update()
centre = pen.matrix_world @ Vector((LENGTH / 2, 0, 0))
cam.rotation_euler = Euler((math.radians(90), 0, 0))


def extent(dist):
    cam.location = centre + Vector((0, -dist, 0))
    bpy.context.view_layer.update()
    pts = [pen.matrix_world @ Vector((x, y, z)) for x in (0, LENGTH) for y in (-R, R) for z in (-R, R)]
    uv = [world_to_camera_view(scene, cam, p) for p in pts]
    return max(max(abs(p.x - 0.5), abs(p.y - 0.5) * 0) for p in uv), uv


lo, hi = 10.0, 400.0                          # pull back until the pen spans 84% of the width
for _ in range(40):
    mid = (lo + hi) / 2
    if extent(mid)[0] > 0.42:
        lo = mid
    else:
        hi = mid
extent(hi)


def area(name, loc, size, power, color=(1, 1, 1), size_y=None):
    d = bpy.data.lights.new(name, "AREA")
    d.energy, d.color, d.size = power, color, size
    if size_y:
        d.shape, d.size_y = "RECTANGLE", size_y
    ob = bpy.data.objects.new(name, d)
    scene.collection.objects.link(ob)
    ob.location = centre + Vector(loc)
    ob.rotation_euler = (centre - ob.location).to_track_quat("-Z", "Y").to_euler()
    return ob


# A long strip above for the highlight that runs the length of the barrel, a soft key, and a cool rim from behind.
area("strip", (0, -6, 14), 34, 800, size_y=2.2)
area("key", (-14, -16, 6), 12, 700, color=(1.0, 0.97, 0.93))
area("rim", (9, 12, -7), 14, 800, color=(0.35, 0.78, 1.0))
area("fill", (12, -14, -6), 16, 160, color=(0.75, 0.82, 1.0))
world = bpy.data.worlds.new("w")
world.use_nodes = True
wt = world.node_tree
bgn = wt.nodes["Background"]
geo, sep, ramp = wt.nodes.new("ShaderNodeNewGeometry"), wt.nodes.new("ShaderNodeSeparateXYZ"), wt.nodes.new("ShaderNodeValToRGB")
mapr = wt.nodes.new("ShaderNodeMapRange")                 # studio sweep: dark floor, bright ceiling
mapr.inputs["From Min"].default_value, mapr.inputs["From Max"].default_value = -1.0, 1.0
wt.links.new(geo.outputs["Incoming"], sep.inputs[0])
wt.links.new(sep.outputs["Z"], mapr.inputs["Value"])
wt.links.new(mapr.outputs[0], ramp.inputs["Fac"])
els = ramp.color_ramp.elements
els[0].position, els[0].color = 0.0, (1.1, 1.1, 1.2, 1)       # Incoming points at the camera, so low Fac = overhead
els[1].position, els[1].color = 1.0, (0.02, 0.025, 0.04, 1)
mid = els.new(0.42)
mid.color = (0.10, 0.11, 0.14, 1)
wt.links.new(ramp.outputs[0], bgn.inputs["Color"])
bgn.inputs["Strength"].default_value = 1.0
scene.world = world

scene.render.engine = "CYCLES"
scene.cycles.samples = SAMPLES
scene.cycles.use_denoising = True
prefs = bpy.context.preferences.addons["cycles"].preferences
for kind in ("OPTIX", "CUDA", "METAL", "NONE"):
    try:
        prefs.compute_device_type = kind
        prefs.get_devices()
        if kind == "NONE" or any(d.type == kind for d in prefs.devices):
            for d in prefs.devices:
                d.use = d.type == kind
            break
    except TypeError:
        continue
scene.cycles.device = "CPU" if prefs.compute_device_type == "NONE" else "GPU"
scene.render.film_transparent = True
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_mode = "RGBA"
scene.view_settings.view_transform = "AgX"
scene.view_settings.look = "AgX - Medium High Contrast"
os.makedirs(OUT, exist_ok=True)


def render(name):
    scene.render.filepath = os.path.join(OUT, name)
    bpy.ops.render.render(write_still=True)


render("base.png")

# Masks: the part glows white, everything else is a holdout, so the rest of the pen still hides what it covers.
white = bpy.data.materials.new("white")
white.use_nodes = True
nt = white.node_tree
nt.nodes.clear()
em, out = nt.nodes.new("ShaderNodeEmission"), nt.nodes.new("ShaderNodeOutputMaterial")
em.inputs["Strength"].default_value = 1.0
nt.links.new(em.outputs[0], out.inputs[0])
hold = bpy.data.materials.new("hold")
hold.use_nodes = True
nt = hold.node_tree
nt.nodes.clear()
ho, out = nt.nodes.new("ShaderNodeHoldout"), nt.nodes.new("ShaderNodeOutputMaterial")
nt.links.new(ho.outputs[0], out.inputs[0])
scene.cycles.samples = 32
scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
for l in [o for o in scene.objects if o.type == "LIGHT"]:
    l.hide_render = True
solid = [o for o in scene.objects if o.type == "MESH" and not o.hide_render]
for part, obs in PARTS.items():
    for o in solid:
        o.data.materials.clear()
        o.data.materials.append(white if o in obs else hold)
    render(part + ".png")

info = {"size": [W, H], "parts": {}}
for part, p in ANCHOR.items():
    uv = world_to_camera_view(scene, cam, pen.matrix_world @ p)
    info["parts"][part] = [round(uv.x, 4), round(1 - uv.y, 4)]
with open(os.path.join(OUT, "hero.json"), "w") as f:
    json.dump(info, f, indent=1)
print("HERO", json.dumps(info))
