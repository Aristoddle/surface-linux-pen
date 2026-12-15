#!/usr/bin/python3 -I
"""Facet Gym: a canvas to try the pen on, with a live pen diagram and a checklist that ticks itself.

Left: an infinite canvas. In Click the pen inks with pressure and the eraser end erases. In Nav the tip pans it
(the canvas moves exactly with the pen) and side + swipe, or the eraser end, zooms around the pen. Right: the pen,
lit up from facetd's live feed (/run/facet/live.sock), plus a checklist of things to try. Every run logs both what
facetd reported and what this window received. `--selftest OUT.png` renders both panes with sample data and exits.
"""
import json, math, os, socket, sys, threading, time

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
import cairo
from gi.repository import Gdk, GLib, Gtk

SOCK = "/run/facet/live.sock"
PANEL_W = 600
PX_PER_DETENT = 31.7  # facetd: 4 mm of pen travel per detent; 201 px per inch => the canvas tracks the pen 1:1


def rgb(h, a=1.0):
    h = h.lstrip("#")
    return (int(h[0:2], 16) / 255, int(h[2:4], 16) / 255, int(h[4:6], 16) / 255, a)


CANVAS, SURFACE, ELEV, SEP = "#0E1015", "#171A22", "#222633", "#2B3040"
ACCENT, GREEN, TEXT, TEXT2, AMBER = "#5AC8FA", "#30D158", "#F5F6FA", "#9BA3B4", "#FFD60A"

CHECKS = [
    ("hover", "Hover the pen over the screen"),
    ("light", "Draw a light line"),
    ("hard", "Draw a line pressing hard"),
    ("erase", "Flip the pen and erase a line"),
    ("side_tap", "Hold the side button and tap: right click"),
    ("to_nav", "Hovering, double-click the side button: Nav"),
    ("pan", "In Nav, drag the tip: the canvas follows, no ink"),
    ("zoom", "In Nav, hold side and swipe up, then down: zoom"),
    ("mid", "In Nav, start a pan, then press side mid-drag"),
    ("eraser_zoom", "In Nav, drag the eraser end: zoom too"),
    ("to_click", "Double-click side again: back to Click"),
]

LOG_DIR = os.path.expanduser("~/.local/state/facet")
LOG = None            # opened when the window is built, so --selftest and a second launch leave no empty file
KEEP_LOGS = 40


def open_log():
    global LOG
    os.makedirs(LOG_DIR, exist_ok=True)
    old = sorted(f for f in os.listdir(LOG_DIR) if f.startswith("gym-") and f.endswith(".jsonl"))
    for f in old[:-KEEP_LOGS]:
        os.remove(os.path.join(LOG_DIR, f))
    LOG = open(os.path.join(LOG_DIR, time.strftime("gym-%Y%m%d-%H%M%S.jsonl")), "w", buffering=1)


def log(kind, **kw):
    """One timeline for what the pen service reported (live) and what this window received (gtk)."""
    kw.update(t_ms=int(time.time() * 1000), k=kind)
    if LOG:
        LOG.write(json.dumps(kw) + "\n")


class S:
    strokes = []          # each: {"pts": [(x, y, p)], "maxp": float}
    cur = None
    off = [0.0, 0.0]
    zoom = 1.0
    ptr = (0.0, 0.0)
    live = {"in_range": False, "touching": False, "eraser": False, "side": False, "pressure": 0.0, "x": 0.5, "y": 0.5,
            "mode": "", "last_top": None, "top_seq": 0}
    service = False
    done = set()
    scrolls = 0
    top_pulse = (0.0, "")     # (time, gesture)
    side_touch = None         # (t0, scrolls at start)
    canvas = None
    panel = None
    erase_moves = 0
    panned_this_contact = False


def tick(key):
    if key not in S.done:
        S.done.add(key)
        if S.panel:
            S.panel.queue_draw()


def rrect(cr, x, y, w, h, r):
    cr.new_sub_path()
    cr.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    cr.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    cr.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    cr.arc(x + r, y + r, r, math.pi, 1.5 * math.pi)
    cr.close_path()


def text(cr, s, x, y, size, color=TEXT, bold=False, alpha=1.0, align="left"):
    cr.select_font_face("Cantarell", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD if bold else cairo.FONT_WEIGHT_NORMAL)
    cr.set_font_size(size)
    ext = cr.text_extents(s)
    if align == "center":
        x -= ext.width / 2
    elif align == "right":
        x -= ext.width
    cr.set_source_rgba(*rgb(color, alpha))
    cr.move_to(x, y)
    cr.show_text(s)
    return ext.width


# ---------------------------------------------------------------- canvas
def draw_canvas(_area, cr, w, h):
    cr.set_source_rgba(*rgb(CANVAS))
    cr.paint()
    ox, oy, z = S.off[0], S.off[1], S.zoom
    # grid (so panning and zooming are visible)
    for step, col, a in ((64, SURFACE, 1.0), (320, ELEV, 1.0)):
        s = step * z
        if s < 14:
            continue
        cr.set_source_rgba(*rgb(col, a))
        cr.set_line_width(1)
        x = ox % s
        while x < w:
            cr.move_to(round(x) + 0.5, 0); cr.line_to(round(x) + 0.5, h); x += s
        y = oy % s
        while y < h:
            cr.move_to(0, round(y) + 0.5); cr.line_to(w, round(y) + 0.5); y += s
        cr.stroke()
    # origin marker
    cr.set_source_rgba(*rgb(ACCENT, 0.5))
    cr.arc(ox, oy, 5, 0, 2 * math.pi)
    cr.fill()
    # ink
    cr.save()
    cr.translate(ox, oy)
    cr.scale(z, z)
    cr.set_line_cap(cairo.LINE_CAP_ROUND)
    cr.set_line_join(cairo.LINE_JOIN_ROUND)
    cr.set_source_rgba(*rgb(TEXT))
    for st in S.strokes + ([S.cur] if S.cur else []):
        pts = st["pts"]
        if len(pts) == 1:
            x, y, p = pts[0]
            cr.arc(x, y, (1.2 + p * 7) / 2, 0, 2 * math.pi)
            cr.fill()
            continue
        for (x0, y0, p0), (x1, y1, p1) in zip(pts, pts[1:]):
            cr.set_line_width(1.2 + (p0 + p1) / 2 * 7)
            cr.move_to(x0, y0)
            cr.line_to(x1, y1)
            cr.stroke()
    cr.restore()
    if not S.strokes and not S.cur:
        text(cr, "Draw here", w / 2, h / 2 - 34, 54, TEXT, bold=True, alpha=0.9, align="center")
        text(cr, "Hovering, double-click the side button for Nav: the tip pans, nothing clicks.", w / 2, h / 2 + 22, 27, TEXT2, align="center")
        text(cr, "In Nav, hold side and swipe to zoom. Double-click side again to come back.", w / 2, h / 2 + 62, 27, TEXT2, align="center")
    # mode + zoom readout
    mode = S.live.get("mode", "")
    zoommode = mode == "nav"
    label = f"{mode.upper() or 'PEN SERVICE OFF'}   {round(z * 100)}%"
    cr.select_font_face("Cantarell", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(24)
    tw = cr.text_extents(label).width
    rrect(cr, 24, h - 72, tw + 44, 48, 24)
    cr.set_source_rgba(*rgb(ACCENT if mode == 'nav' else ELEV, 0.95))
    cr.fill()
    text(cr, label, 46, h - 39, 24, CANVAS if zoommode else TEXT, bold=True)


# ---------------------------------------------------------------- panel
def draw_panel(_area, cr, w, h):
    L = S.live
    now = time.time()
    cr.set_source_rgba(*rgb(SURFACE))
    cr.paint()
    cr.set_source_rgba(*rgb(SEP))
    cr.rectangle(0, 0, 1, h)
    cr.fill()
    text(cr, "FACET · GYM", 40, 62, 21, ACCENT, bold=True)
    if S.service:
        state, col = ("Pen on screen" if L["touching"] else "Pen in range" if L["in_range"] else "Pen away"), (GREEN if L["in_range"] else TEXT2)
    else:
        state, col = "Pen service is off: gestures are disabled", AMBER
    cr.set_source_rgba(*rgb(col))
    cr.arc(48, 100, 7, 0, 2 * math.pi)
    cr.fill()
    text(cr, state, 68, 109, 25, TEXT)
    if S.service:
        up = L.get("top_connected")
        text(cr, "Top button: connected" if up else "Top button: asleep (click it once to wake)", 68, 140, 19, TEXT2 if up else AMBER)

    # --- the pen, tip on the left
    py, x0, x1 = 235, 70, w - 60
    bar_h = 46
    tip_len = 74
    eraser = L["eraser"] and L["in_range"]
    # barrel
    rrect(cr, x0 + tip_len, py - bar_h / 2, x1 - x0 - tip_len, bar_h, 12)
    g = cairo.LinearGradient(0, py - bar_h / 2, 0, py + bar_h / 2)
    g.add_color_stop_rgb(0, 0.86, 0.87, 0.90); g.add_color_stop_rgb(0.5, 0.70, 0.72, 0.76); g.add_color_stop_rgb(1, 0.50, 0.52, 0.57)
    cr.set_source(g)
    cr.fill()
    # tip cone
    tip_on = L["touching"] and not L["eraser"]
    cr.move_to(x0 + tip_len + 2, py - bar_h / 2)
    cr.line_to(x0 + 8, py - 5); cr.line_to(x0, py); cr.line_to(x0 + 8, py + 5)
    cr.line_to(x0 + tip_len + 2, py + bar_h / 2)
    cr.close_path()
    cr.set_source_rgba(*rgb(ACCENT if tip_on else "#3A4052"))
    cr.fill()
    if L["in_range"] and not L["eraser"]:
        r = 10 + (L["pressure"] * 46 if tip_on else 0)
        cr.set_source_rgba(*rgb(ACCENT, 0.28 if tip_on else 0.16))
        cr.arc(x0, py, r, 0, 2 * math.pi)
        cr.fill()
    # side button
    sbx, sbw = x0 + tip_len + 92, 120
    rrect(cr, sbx, py - bar_h / 2 - (0 if L["side"] else 5), sbw, 13, 5)
    cr.set_source_rgba(*rgb(ACCENT if L["side"] else "#4A5066"))
    cr.fill()
    # eraser / top cap
    capw = 44
    rrect(cr, x1 - capw, py - bar_h / 2, capw, bar_h, 12)
    cr.set_source_rgba(*rgb(ACCENT if eraser else "#4A5066"))
    cr.fill()
    age = now - S.top_pulse[0]
    if age < 1.2:
        cr.set_source_rgba(*rgb(AMBER, max(0.0, 1 - age / 1.2)))
        cr.set_line_width(5)
        cr.arc(x1 - capw / 2, py, 30 + age * 46, 0, 2 * math.pi)
        cr.stroke()
        text(cr, S.top_pulse[1], x1 - capw / 2, py - 62, 24, AMBER, bold=True, align="right")
    # labels
    for lx, lab, on in ((x0 + 22, "Tip", tip_on), (sbx + sbw / 2, "Side button", L["side"]), (x1 - 22, "Eraser · Top", eraser or age < 1.2)):
        text(cr, lab, lx, py + 78, 21, TEXT if on else TEXT2, bold=on, align="left" if lab == "Tip" else "right" if lab.startswith("Eraser") else "center")

    # --- pressure
    y = 370
    text(cr, "Pressure", 40, y, 21, TEXT2)
    text(cr, f"{round(L['pressure'] * 100)}%", w - 40, y, 21, TEXT, bold=True, align="right")
    rrect(cr, 40, y + 16, w - 80, 14, 7)
    cr.set_source_rgba(*rgb(ELEV))
    cr.fill()
    if L["pressure"] > 0.005:
        rrect(cr, 40, y + 16, max(14, (w - 80) * min(1.0, L["pressure"])), 14, 7)
        cr.set_source_rgba(*rgb(ACCENT))
        cr.fill()

    # --- checklist
    y = 470
    text(cr, "Try these", 40, y, 21, TEXT2)
    text(cr, f"{len(S.done)} of {len(CHECKS)}", w - 40, y, 21, GREEN if len(S.done) == len(CHECKS) else TEXT2, bold=True, align="right")
    y += 22
    for key, label in CHECKS:
        ok = key in S.done
        rrect(cr, 40, y, w - 80, 58, 12)
        cr.set_source_rgba(*rgb(ELEV, 1.0 if not ok else 0.55))
        cr.fill()
        cr.arc(72, y + 29, 13, 0, 2 * math.pi)
        if ok:
            cr.set_source_rgba(*rgb(GREEN)); cr.fill()
            cr.set_source_rgba(*rgb(CANVAS)); cr.set_line_width(3.2)
            cr.move_to(65, y + 29); cr.line_to(70, y + 35); cr.line_to(79, y + 23); cr.stroke()
        else:
            cr.set_source_rgba(*rgb(TEXT2, 0.7)); cr.set_line_width(2); cr.stroke()
        size = 21
        cr.select_font_face("Cantarell", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(size)
        while cr.text_extents(label).width > w - 80 - 76 and size > 15:
            size -= 1
            cr.set_font_size(size)
        text(cr, label, 100, y + 36, size, TEXT2 if ok else TEXT)
        y += 66


# ---------------------------------------------------------------- input
def world(x, y):
    return ((x - S.off[0]) / S.zoom, (y - S.off[1]) / S.zoom)


def erase_at(x, y):
    wx, wy = world(x, y)
    S.erase_moves = S.erase_moves + 1
    r2 = (20 / S.zoom) ** 2
    before = len(S.strokes)
    S.strokes = [s for s in S.strokes if not any((px - wx) ** 2 + (py - wy) ** 2 < r2 for px, py, _ in s["pts"])]
    if len(S.strokes) != before:
        tick("erase")


def stroke_begin(x, y, p, src="pen"):
    wx, wy = world(x, y)
    S.cur = {"pts": [(wx, wy, p)], "maxp": p}
    log("gtk_stroke_begin", src=src, x=round(x), y=round(y), p=round(p, 3), live_eraser=S.live.get("eraser"), live_side=S.live.get("side"))


def stroke_add(x, y, p):
    if S.cur:
        wx, wy = world(x, y)
        S.cur["pts"].append((wx, wy, p))
        S.cur["maxp"] = max(S.cur["maxp"], p)
        if p > 0.8:
            tick("hard")


def stroke_end():
    if S.cur:
        # Light = the typical pressure of the stroke stays in the bottom third (the landing spike does not count).
        ps = sorted(q for _, _, q in S.cur["pts"])
        if len(ps) > 8 and ps[len(ps) // 2] < 0.33:
            tick("light")
        log("gtk_stroke_end", n=len(S.cur["pts"]), maxp=round(S.cur["maxp"], 3), live_eraser=S.live.get("eraser"))
        S.strokes.append(S.cur)
        S.cur = None


def on_live(msg):
    prev = S.live
    S.live = msg
    if not msg.get("touching"):
        S.panned_this_contact = False
    if any(msg.get(k) != prev.get(k) for k in ("in_range", "touching", "eraser", "side", "mode", "top_seq", "top_connected")):
        log("live", **{k: msg.get(k) for k in ("in_range", "touching", "eraser", "side", "mode", "last_top", "top_seq", "top_connected", "pressure", "x", "y")}, src_t_ms=msg.get("t_ms"))
    if prev.get("mode") and msg.get("mode") != prev.get("mode"):   # not on the first line after connecting
        if msg.get("mode") == "nav":
            tick("to_nav")
        elif prev.get("mode") == "nav":
            tick("to_click")

    if msg["in_range"]:
        tick("hover")
    if msg["top_seq"] != prev.get("top_seq", 0) and msg.get("last_top"):
        g = msg["last_top"]
        S.top_pulse = (time.time(), {"top_single": "click", "top_double": "double-click", "top_hold": "hold"}.get(g, g))
    both, was = msg["side"] and msg["touching"], prev.get("side") and prev.get("touching")
    if both and not was:
        S.side_touch = (time.time(), S.scrolls)
    elif was and not msg["touching"] and S.side_touch:
        t0, n0 = S.side_touch
        if S.scrolls == n0 and time.time() - t0 < 0.8 and msg.get("mode") == "click":   # Nav swallows the tap
            tick("side_tap")
        S.side_touch = None
    for a in (S.canvas, S.panel):
        if a:
            a.queue_draw()
    return False


def live_loop():
    while True:
        try:
            s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            s.connect(SOCK)
            S.service = True
            for line in s.makefile():
                GLib.idle_add(on_live, json.loads(line))
        except (OSError, ValueError):
            pass
        S.service = False
        S.live = dict(S.live, in_range=False, touching=False, mode="")
        time.sleep(2)


def build(app):
    # GApplication is single-instance: a second launch (e.g. another top double-click) re-activates this one.
    if app.get_active_window():
        app.get_active_window().present()
        return
    open_log()
    css = Gtk.CssProvider()
    css.load_from_data(f"""
        window {{ background: {CANVAS}; }}
        .bar {{ background: {SURFACE}; padding: 0 40px 36px 40px; border-left: 1px solid {SEP}; }}
        button.pg {{ font-size: 23px; font-weight: 600; padding: 18px 28px; border-radius: 14px; min-height: 44px;
                    background: {ELEV}; color: {TEXT}; border: 1px solid {SEP}; }}
    """.encode())
    Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
    win = Gtk.ApplicationWindow(application=app, title="Facet Gym")
    root = Gtk.Box()
    S.canvas = Gtk.DrawingArea(hexpand=True, vexpand=True)
    S.canvas.set_draw_func(draw_canvas)
    S.canvas.set_cursor(Gdk.Cursor.new_from_name("crosshair"))
    side = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    S.panel = Gtk.DrawingArea(vexpand=True)
    S.panel.set_size_request(PANEL_W, -1)
    S.panel.set_draw_func(draw_panel)
    bar = Gtk.Box(spacing=16, homogeneous=True)
    bar.add_css_class("bar")
    for label, fn in (("Clear ink", lambda *_: (S.strokes.clear(), S.canvas.queue_draw())),
                      ("Reset view", lambda *_: (S.off.__setitem__(slice(None), [0.0, 0.0]), setattr(S, "zoom", 1.0), S.canvas.queue_draw())),
                      ("Start over", lambda *_: (S.done.clear(), S.panel.queue_draw()))):
        b = Gtk.Button(label=label)
        b.add_css_class("pg")
        b.connect("clicked", fn)
        bar.append(b)
    side.append(S.panel)
    side.append(bar)
    root.append(S.canvas)
    root.append(side)
    win.set_child(root)

    sty = Gtk.GestureStylus.new()

    def tool_is_eraser(g):
        t = g.get_device_tool()
        return bool(t) and t.get_tool_type() == Gdk.DeviceToolType.ERASER

    def pressure(g):
        ok, p = g.get_axis(Gdk.AxisUse.PRESSURE)
        return max(0.02, min(1.0, p)) if ok else 0.5

    def s_down(g, x, y):
        er = tool_is_eraser(g)
        log("gtk_down", tool="eraser" if er else "pen", x=round(x), y=round(y), live_eraser=S.live.get("eraser"), live_touching=S.live.get("touching"))
        erase_at(x, y) if er else stroke_begin(x, y, pressure(g))
        S.canvas.queue_draw()

    def s_motion(g, x, y):
        er = tool_is_eraser(g)
        if er and S.cur:   # the tool changed under an open ink stroke: record it, it is the bug to chase
            log("gtk_tool_changed_mid_stroke", to="eraser", n=len(S.cur["pts"]))
            stroke_end()
        erase_at(x, y) if er else (stroke_add(x, y, pressure(g)) if S.cur else stroke_begin(x, y, pressure(g), src="pen-motion"))
        S.canvas.queue_draw()

    def s_up(g, x, y):
        log("gtk_up", tool="eraser" if tool_is_eraser(g) else "pen", erase_moves=S.erase_moves)
        S.erase_moves = 0
        stroke_end()
        S.canvas.queue_draw()

    sty.connect("down", s_down); sty.connect("motion", s_motion); sty.connect("up", s_up)
    S.canvas.add_controller(sty)

    drag = Gtk.GestureDrag.new()  # mouse / touchpad fallback

    def not_pen(g):
        # The stray line after erasing (18 of 18 eraser contacts on 2026-12-14) came from here: this mouse fallback
        # also fired for the pen and started an ink stroke. An event that carries a pen tool is never a mouse.
        ev = g.get_current_event()
        if ev is not None and ev.get_device_tool() is not None:
            return False
        d = g.get_current_event_device()
        return d is None or d.get_source() not in (Gdk.InputSource.PEN, Gdk.InputSource.TABLET_PAD)

    start = [0.0, 0.0]

    def d_begin(g, x, y):
        if not_pen(g):
            start[:] = [x, y]
            stroke_begin(x, y, 0.4, src="mouse")

    def d_update(g, dx, dy):
        if not_pen(g) and S.cur:
            stroke_add(start[0] + dx, start[1] + dy, 0.4)
            S.canvas.queue_draw()

    def d_end(g, dx, dy):
        if not_pen(g):
            stroke_end()
            S.canvas.queue_draw()

    drag.connect("drag-begin", d_begin); drag.connect("drag-update", d_update); drag.connect("drag-end", d_end)
    S.canvas.add_controller(drag)

    motion = Gtk.EventControllerMotion.new()
    motion.connect("motion", lambda _c, x, y: setattr(S, "ptr", (x, y)))
    S.canvas.add_controller(motion)

    scroll = Gtk.EventControllerScroll.new(Gtk.EventControllerScrollFlags.BOTH_AXES)

    def on_scroll(ctrl, dx, dy):
        S.scrolls += 1
        log("gtk_scroll", dx=round(dx, 2), dy=round(dy, 2), ctrl=bool(ctrl.get_current_event_state() & Gdk.ModifierType.CONTROL_MASK), mode=S.live.get("mode"))
        if ctrl.get_current_event_state() & Gdk.ModifierType.CONTROL_MASK:
            f = math.exp(-dy * 0.18)
            nz = max(0.15, min(8.0, S.zoom * f))
            f = nz / S.zoom
            px, py = S.ptr
            S.off[0] = px - (px - S.off[0]) * f
            S.off[1] = py - (py - S.off[1]) * f
            S.zoom = nz
            if S.live.get("mode") == "nav" and S.live.get("touching"):
                tick("eraser_zoom" if S.live.get("eraser") else "zoom")
                if S.panned_this_contact and not S.live.get("eraser"):
                    tick("mid")
        else:
            S.off[0] -= dx * PX_PER_DETENT
            S.off[1] -= dy * PX_PER_DETENT
            if S.live.get("mode") == "nav" and S.live.get("touching") and not S.live.get("side"):
                tick("pan")
                S.panned_this_contact = True
        S.canvas.queue_draw()
        return True

    scroll.connect("scroll", on_scroll)
    S.canvas.add_controller(scroll)

    GLib.timeout_add(50, lambda: (S.panel.queue_draw(), True)[1])
    threading.Thread(target=live_loop, daemon=True).start()
    win.maximize()
    win.present()


def selftest(out):
    cw, ch = 1656, 1400
    S.service = True
    S.live.update(in_range=True, touching=True, side=True, pressure=0.62, mode="nav", last_top="top_double", top_seq=3, top_connected=True)
    S.top_pulse = (time.time() - 0.3, "double-click")
    S.done.update({"hover", "light", "hard", "pan"})
    S.off[:] = [220.0, 140.0]
    S.zoom = 1.4
    S.strokes.append({"pts": [(60 + i * 6, 240 + 90 * math.sin(i / 9), 0.1 + 0.8 * abs(math.sin(i / 30))) for i in range(150)], "maxp": 0.9})
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, cw + PANEL_W, ch)
    cr = cairo.Context(surf)
    cr.save(); cr.rectangle(0, 0, cw, ch); cr.clip(); draw_canvas(None, cr, cw, ch); cr.restore()
    cr.translate(cw, 0)
    cr.rectangle(0, 0, PANEL_W, ch); cr.clip()
    draw_panel(None, cr, PANEL_W, ch)
    surf.write_to_png(out)
    print("wrote", out)


if __name__ == "__main__":
    if len(sys.argv) > 2 and sys.argv[1] == "--selftest":
        selftest(sys.argv[2])
    else:
        app = Gtk.Application(application_id="dev.facet.Gym")
        app.connect("activate", build)
        app.run([])
