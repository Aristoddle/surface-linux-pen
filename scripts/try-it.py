#!/usr/bin/env python3
"""Guided first try of facetd with GNOME notification cards; advances by watching /run/facet/status.json."""
import json, subprocess, time

STATUS = "/run/facet/status.json"
card_id = None


def card(title, body, final=False):
    global card_id
    args = ["notify-send", "-p", "-a", "Facet", "-i", "input-tablet", "-u", "normal" if final else "critical"]
    if card_id:
        args += ["-r", card_id]
    card_id = subprocess.run(args + [title, body], capture_output=True, text=True).stdout.strip() or card_id


def st():
    try:
        return json.load(open(STATUS))
    except Exception:
        return {}


def wait(pred, timeout=180):
    end = time.time() + timeout
    while time.time() < end:
        if pred(st()):
            return True
        time.sleep(0.2)
    return False


def main():
    res = {}
    s0 = st()
    card("Facet 1/6: ink check", "Draw a few strokes in Rnote or Xournal++. Ink should feel exactly as before.")
    f0 = s0.get("frames", 0)
    res["ink"] = wait(lambda s: s.get("frames", 0) > f0 + 300)
    card("Facet 2/6: drag to scroll", "Open a long web page. Hold the SIDE button, put the tip on the page and drag up and down.")
    w0 = st().get("wheel_steps", 0)
    res["scroll"] = wait(lambda s: s.get("wheel_steps", 0) > w0 + 15)
    card("Facet 3/6: side + tap", "Hold the side button and tap once without moving: a right-click menu should open. (Esc to close it.)")
    time.sleep(12)
    card("Facet 4/6: zoom mode", "DOUBLE-click the top button. You are now in Zoom mode.")
    res["enter_zoom"] = wait(lambda s: s.get("mode") == "zoom")
    card("Facet 5/6: drag to zoom", "Hold the SIDE button and drag up on the page to zoom in, down to zoom out.")
    w1 = st().get("wheel_steps", 0)
    res["zoom"] = wait(lambda s: s.get("mode") == "zoom" and s.get("wheel_steps", 0) > w1 + 5, timeout=60)
    card("Facet 6/6: back to ink", "DOUBLE-click the top button again (holding it also always returns to Ink).")
    res["exit_zoom"] = wait(lambda s: s.get("mode") == "ink", timeout=60)
    ok = sum(res.values())
    card("Facet trial done", f"{ok}/{len(res)} steps seen. Tell Hermes how it felt: scroll speed, direction, anything odd.", final=True)
    json.dump(res, open("/home/joe/.local/state/surface-tuning/facet-try.json", "w"))
    print(json.dumps(res))


if __name__ == "__main__":
    main()
