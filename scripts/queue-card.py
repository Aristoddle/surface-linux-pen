#!/usr/bin/python3 -I
"""A big queue card for GNOME: full-screen dim backdrop, one centred card with a title, body, bullet list and up to two
large buttons. Prints the chosen button's id ("primary", "secondary", or "timeout") and exits.

  queue-card.py --kicker "FACET · PEN" --title "…" --body "…" --bullet "…" --bullet "…" \
                --primary "Start the test" --secondary "Not now" [--timeout 600] [--tone ok|warn|fail]
"""
import argparse, sys

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gdk, GLib, Gtk

p = argparse.ArgumentParser()
p.add_argument("--kicker", default="")
p.add_argument("--title", required=True)
p.add_argument("--body", default="")
p.add_argument("--bullet", action="append", default=[])
p.add_argument("--primary", default="OK")
p.add_argument("--secondary", default="")
p.add_argument("--timeout", type=int, default=600)
p.add_argument("--tone", default="ok", choices=["ok", "warn", "fail"])
a = p.parse_args()

ACCENT = {"ok": "#5AC8FA", "warn": "#FFD60A", "fail": "#FF6961"}[a.tone]
CSS = f"""
window {{ background: rgba(8, 9, 12, 0.94); }}
.card {{ background: #171A22; border: 1px solid #2B3040; border-radius: 28px; padding: 56px 64px; }}
.kicker {{ color: {ACCENT}; font-size: 22px; font-weight: 700; letter-spacing: 3px; }}
.title {{ color: #F5F6FA; font-size: 46px; font-weight: 700; }}
.body {{ color: #C9CEDA; font-size: 27px; }}
.bullet {{ color: #F5F6FA; font-size: 27px; }}
.dot {{ color: {ACCENT}; font-size: 27px; }}
button {{ font-size: 27px; font-weight: 600; padding: 22px 44px; border-radius: 16px; min-height: 44px; }}
button.primary {{ background: {ACCENT}; color: #0E1015; border: none; }}
button.secondary {{ background: #222633; color: #F5F6FA; border: 1px solid #2B3040; }}
"""
choice = {"v": "timeout"}


def label(text, cls, wrap=True):
    l = Gtk.Label(label=text, xalign=0, wrap=wrap)
    l.add_css_class(cls)
    l.set_max_width_chars(46)
    return l


def on_activate(app):
    prov = Gtk.CssProvider()
    prov.load_from_data(CSS.encode())
    Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), prov, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
    win = Gtk.ApplicationWindow(application=app, title="Facet")
    card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=22, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
    card.add_css_class("card")
    card.set_size_request(1100, -1)
    if a.kicker:
        card.append(label(a.kicker, "kicker"))
    card.append(label(a.title, "title"))
    if a.body:
        card.append(label(a.body, "body"))
    for b in a.bullet:
        row = Gtk.Box(spacing=18)
        row.append(label("●", "dot", wrap=False))
        row.append(label(b, "bullet"))
        card.append(row)
    buttons = Gtk.Box(spacing=20, halign=Gtk.Align.END, margin_top=26)

    def pick(_btn, v):
        choice["v"] = v
        app.quit()

    if a.secondary:
        s = Gtk.Button(label=a.secondary)
        s.add_css_class("secondary")
        s.connect("clicked", pick, "secondary")
        buttons.append(s)
    pb = Gtk.Button(label=a.primary)
    pb.add_css_class("primary")
    pb.connect("clicked", pick, "primary")
    buttons.append(pb)
    card.append(buttons)
    win.set_child(card)
    keys = Gtk.EventControllerKey.new()
    keys.connect("key-pressed", lambda _c, kv, *_: (pick(None, "secondary" if a.secondary else "primary"), True)[1] if kv == Gdk.KEY_Escape else False)
    win.add_controller(keys)
    win.fullscreen()
    win.present()
    GLib.timeout_add_seconds(a.timeout, app.quit)


app = Gtk.Application(application_id="dev.facet.QueueCard")
app.connect("activate", on_activate)
app.run([])
print(choice["v"])
