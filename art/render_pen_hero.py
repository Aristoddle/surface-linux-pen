"""Render the settings app's hero pen: one product-style still of the Surface Pen, the same still with each
part lit, and the picture coordinates of each part so the app can hang labels on it.

    blender -b -P art/render_pen_hero.py -- --out crates/facet-app/assets/hero

Writes base.webp, tip.webp, side.webp, eraser.webp, top.webp (transparent background, same framing) and
hero.json: {"size": [w, h], "parts": {"tip": [x, y], ...}} with x, y in 0..1 from the top-left of the picture.
The pen itself is the one art/render_pen_clips.py builds, so the Trainer clips and this picture match.
"""

import argparse
import json
import math
import os
import sys

import bpy
from bpy_extras.object_utils import world_to_camera_view
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import render_pen_clips as clips  # noqa: E402

PARTS = ["tip", "side", "eraser", "top"]
R, LEN = clips.PEN_R, clips.PEN_LEN


class Hero(clips.Scene):
    """The clips' scene without the screen and the gesture effects, re-lit and re-framed as a product shot."""

    def build_screen(self):
        pass

    def build_fx(self):
        pass

    def __init__(self, args):
        super().__init__(args)
        sc = self.sc
        # Pen: lying across the frame, tip low on the left, cap high on the right, side button to the camera.
        axis = Vector((math.cos(math.radians(14.0)), 0.0, math.sin(math.radians(14.0)))).normalized()
        y = Vector((0.0, 1.0, 0.0))  # local -Y (the side button) faces the camera, which looks along +Y
        x = y.cross(axis).normalized()
        roll = Matrix.Rotation(math.radians(-22.0), 4, axis)  # a little roll so the clip edge reads
        self.rig.matrix_world = Matrix.Translation(-axis * (LEN / 2.0)) @ roll @ Matrix((x, y, axis)).transposed().to_4x4()

        # The current Surface Pen has no pocket clip; the clips' model keeps one so its roll is readable in motion.
        for name in ("clip", "clip-foot"):
            bpy.data.objects[name].hide_render = True

        cam = sc.camera
        cam.data.type = "PERSP"
        cam.data.lens = 58.0
        cam.location = Vector((0.18, -3.4, 0.62))
        cam.rotation_euler = (Vector((0.0, 0.0, 0.0)) - cam.location).to_track_quat("-Z", "Y").to_euler()

        for ob in [o for o in sc.collection.objects if o.type == "LIGHT"]:
            bpy.data.objects.remove(ob)
        for name, pos, energy, color, size in (
            ("key", (-1.6, -2.6, 3.0), 110.0, "FFFFFF", 4.0),
            ("strip", (0.6, -1.4, 2.4), 55.0, "FFFFFF", 0.5),  # a long highlight down the barrel
            ("fill", (2.6, -2.8, -0.6), 35.0, "DDE6FF", 4.0),
            ("rim", (1.6, 2.4, 1.4), 260.0, clips.ACCENT, 2.5),
        ):
            light = bpy.data.lights.new(name, "AREA")
            light.energy, light.size = energy, size
            if name == "strip":
                light.shape, light.size_y = "RECTANGLE", 4.0
            light.color = clips.lin(color)[:3]
            ob = bpy.data.objects.new(name, light)
            ob.location = pos
            ob.rotation_euler = (Vector((0.0, 0.0, 0.0)) - Vector(pos)).to_track_quat("-Z", "Y").to_euler()
            sc.collection.objects.link(ob)
        sc.world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.55

        # Glow shells for the two parts the clips never light.
        self.tip_glow = clips.material("fx-tip-glow", clips.ACCENT, emission=clips.ACCENT, strength=3.0, alpha=0.0)
        clips.add_object("tip-glow", lambda bm: clips.frustum(bm, -0.02, 0.27, 0.03, R * 1.3), self.tip_glow, parent=self.rig)
        self.top_glow = clips.material("fx-top-glow", clips.ACCENT, emission=clips.ACCENT, strength=6.0, alpha=0.0)
        clips.add_object("top-glow", lambda bm: clips.frustum(bm, LEN - 0.035, LEN + 0.03, R * 1.36, R * 1.36), self.top_glow, parent=self.rig)
        bpy.context.view_layer.update()

    def light(self, part):
        """Light one part (or none). The same four materials every time, so the framing never changes."""
        clips.set_fx(self.tip_glow, 0.42 if part == "tip" else 0.0)
        clips.set_fx(self.side_glow, 0.5 if part == "side" else 0.0)
        clips.set_fx(self.button_mat, 1.0, 2.5 if part == "side" else 0.0)
        clips.set_fx(self.cap_glow, 0.36 if part == "eraser" else 0.0)
        clips.set_fx(self.top_glow, 0.6 if part == "top" else 0.0)
        self.cap_mat.node_tree.nodes["Principled BSDF"].inputs["Emission Strength"].default_value = (
            0.9 if part == "eraser" else 0.35 if part == "top" else 0.0
        )

    def anchors(self):
        """Where each part is in the picture: x, y in 0..1 from the top-left."""
        local = {
            "tip": Vector((0.0, 0.0, 0.05)),
            "side": Vector((0.0, -R, 0.6)),
            "eraser": Vector((0.0, -R, 1.44)),
            "top": Vector((0.0, 0.0, LEN)),
        }
        out = {}
        for name, p in local.items():
            v = world_to_camera_view(self.sc, self.sc.camera, self.rig.matrix_world @ p)
            out[name] = [round(v.x, 4), round(1.0 - v.y, 4)]
        return out


def main():
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    ap = argparse.ArgumentParser(prog="render_pen_hero.py")
    ap.add_argument("--out", required=True)
    ap.add_argument("--size", default="1600x640", help="picture size, WxH")
    ap.add_argument("--quality", type=int, default=88)
    ap.add_argument("--samples", type=int, default=64)
    ap.add_argument("--png", action="store_true")
    ap.add_argument("--fps", type=int, default=24, help=argparse.SUPPRESS)
    args = ap.parse_args(argv)

    scene = Hero(args)
    out = os.path.abspath(args.out)
    os.makedirs(out, exist_ok=True)
    ext = "png" if args.png else "webp"
    for part in [None] + PARTS:
        scene.light(part)
        bpy.context.view_layer.update()
        scene.sc.render.filepath = os.path.join(out, f"{part or 'base'}.{ext}")
        bpy.ops.render.render(write_still=True)
    w, h = (int(v) for v in args.size.lower().split("x"))
    with open(os.path.join(out, "hero.json"), "w") as fh:
        json.dump({"size": [w, h], "parts": scene.anchors()}, fh, indent=2)
        fh.write("\n")
    print("hero:", json.dumps(scene.anchors()), flush=True)


if __name__ == "__main__":
    main()
