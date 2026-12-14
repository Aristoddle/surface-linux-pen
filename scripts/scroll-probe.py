#!/usr/bin/python3 -I
"""Full-screen GTK4 window that logs every scroll event it receives (pointer position, deltas, Ctrl) as JSON lines.
Proves where the desktop actually delivers facetd's wheel events. Usage: scroll-probe.py OUT.jsonl SECONDS"""
import json, sys, time

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gdk, GLib, Gtk

out_path, seconds = sys.argv[1], float(sys.argv[2])
out = open(out_path, "w", buffering=1)


def on_activate(app):
    win = Gtk.ApplicationWindow(application=app, title="Facet scroll probe")
    label = Gtk.Label(label="Facet scroll probe: testing pen scrolling, closes by itself")
    win.set_child(label)
    last = {"x": None, "y": None, "dev": None}
    mc = Gtk.EventControllerMotion.new()

    def on_motion(ctrl, x, y):
        ev = ctrl.get_current_event()
        last.update(x=x, y=y, dev=ev.get_device().get_name() if ev and ev.get_device() else None)
        out.write(json.dumps({"t": time.time(), "motion": [x, y], "device": last["dev"]}) + "\n")

    mc.connect("motion", on_motion)
    win.add_controller(mc)
    sc = Gtk.EventControllerScroll.new(Gtk.EventControllerScrollFlags.BOTH_AXES)

    def on_scroll(ctrl, dx, dy):
        ev = ctrl.get_current_event()
        x, y = last["x"], last["y"]  # GTK4 scroll events carry no position: use the pointer's last motion
        mods = ctrl.get_current_event_state()
        out.write(json.dumps({"t": time.time(), "dx": dx, "dy": dy, "x": x, "y": y,
                              "ctrl": bool(mods & Gdk.ModifierType.CONTROL_MASK),
                              "device": ev.get_device().get_name() if ev and ev.get_device() else None}) + "\n")
        return True

    sc.connect("scroll", on_scroll)
    win.add_controller(sc)
    win.fullscreen()
    win.present()
    out.write(json.dumps({"ready": time.time()}) + "\n")
    GLib.timeout_add(int(seconds * 1000), app.quit)


app = Gtk.Application(application_id="dev.facet.ScrollProbe")
app.connect("activate", on_activate)
app.run([])
