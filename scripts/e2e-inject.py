#!/usr/bin/env python3
# WARNING: this script injects pen input into the LIVE desktop's stylus device node. Run it only through
# scripts/e2e.sh, which starts a test facetd whose output devices the desktop ignores. Run directly while the
# normal facetd@<user> service holds the stylus, its injected strokes reach the desktop as real clicks and ink.
"""End-to-end check of facetd on real hardware without a human: inject synthetic pen events into the IPTSD stylus
evdev node (writes to /dev/input/eventN are delivered to the grabbing reader, i.e. facetd), and record what comes out
of "Facet Stylus" and "Facet Pointer". Run as root while facetd runs in grab mode.

Scenarios: (1) plain ink stroke passes through; (2) side+drag 20 mm down scrolls and inks nothing;
(3) side+tap without movement arrives as BTN_STYLUS+BTN_TOUCH (right click).
"""
import json, os, re, struct, subprocess, sys, time

FMT = "llHHi"
EV_SYN, EV_KEY, EV_ABS = 0, 1, 3
ABS_X, ABS_Y, ABS_PRESSURE = 0, 1, 24
BTN_TOOL_PEN, BTN_TOUCH, BTN_STYLUS = 320, 330, 331


def node(name_prefix):
    for b in open("/proc/bus/input/devices").read().split("\n\n"):
        m = re.search(r'N: Name="([^"]*)"', b)
        if m and m.group(1).startswith(name_prefix):
            return "/dev/input/" + re.search(r"event\d+", b).group(0)
    return None


def frame(fd, *evs):
    t = time.time()
    s, us = int(t), int((t % 1) * 1e6)
    for k, c, v in evs + ((EV_SYN, 0, 0),):
        os.write(fd, struct.pack(FMT, s, us, k, c, v))
    time.sleep(0.008)


def record(dev, seconds):
    return subprocess.Popen(["timeout", str(seconds), "evtest", dev], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)


def parse(text):
    out = []
    for line in text.splitlines():
        m = re.search(r"type \d+ \((\w+)\), code \d+ \((\w+)\), value (-?\d+)", line)
        if m and m.group(1) not in ("EV_SYN", "EV_MSC"):
            out.append((m.group(2), int(m.group(3))))
    return out


def main():
    src, clone, ptr = node("IPTSD Virtual Stylus"), node("Facet Stylus"), node("Facet Pointer")
    if not (src and clone and ptr):
        sys.exit(f"missing device: src={src} clone={clone} ptr={ptr} (is facetd running in grab mode?)")
    results = {}
    fd = os.open(src, os.O_WRONLY)
    x0, y0 = 4800, 2000  # mid-screen; resolution 34/38 units per mm
    scenarios = {
        "ink_stroke": lambda: (
            frame(fd, (EV_KEY, BTN_TOOL_PEN, 1), (EV_ABS, ABS_X, x0), (EV_ABS, ABS_Y, y0)),
            frame(fd, (EV_KEY, BTN_TOUCH, 1), (EV_ABS, ABS_PRESSURE, 1200)),
            [frame(fd, (EV_ABS, ABS_Y, y0 + i * 38)) for i in range(1, 6)],
            frame(fd, (EV_KEY, BTN_TOUCH, 0), (EV_ABS, ABS_PRESSURE, 0)),
            frame(fd, (EV_KEY, BTN_TOOL_PEN, 0)),
        ),
        "side_drag_scroll": lambda: (
            frame(fd, (EV_KEY, BTN_TOOL_PEN, 1), (EV_ABS, ABS_X, x0), (EV_ABS, ABS_Y, y0)),
            frame(fd, (EV_KEY, BTN_STYLUS, 1)),
            frame(fd, (EV_KEY, BTN_TOUCH, 1), (EV_ABS, ABS_PRESSURE, 1200)),
            [frame(fd, (EV_ABS, ABS_Y, y0 + i * 38)) for i in range(1, 21)],  # 20 mm down
            frame(fd, (EV_KEY, BTN_TOUCH, 0), (EV_ABS, ABS_PRESSURE, 0)),
            frame(fd, (EV_KEY, BTN_STYLUS, 0)),
            frame(fd, (EV_KEY, BTN_TOOL_PEN, 0)),
        ),
        "side_tap": lambda: (
            frame(fd, (EV_KEY, BTN_TOOL_PEN, 1), (EV_ABS, ABS_X, x0), (EV_ABS, ABS_Y, y0)),
            frame(fd, (EV_KEY, BTN_STYLUS, 1)),
            frame(fd, (EV_KEY, BTN_TOUCH, 1), (EV_ABS, ABS_PRESSURE, 1200)),
            frame(fd, (EV_KEY, BTN_TOUCH, 0), (EV_ABS, ABS_PRESSURE, 0)),
            frame(fd, (EV_KEY, BTN_STYLUS, 0)),
            frame(fd, (EV_KEY, BTN_TOOL_PEN, 0)),
        ),
    }
    for name, run in scenarios.items():
        rc, rp = record(clone, 2), record(ptr, 2)
        time.sleep(0.4)
        run()
        c, p = parse(rc.communicate()[0]), parse(rp.communicate()[0])
        results[name] = {"clone": c, "pointer": p}
    os.close(fd)

    def keys(evs):
        return [(c, v) for c, v in evs if c.startswith("BTN")]

    def hires(evs):
        return sum(v for c, v in evs if c == "REL_WHEEL_HI_RES")

    checks = {
        "ink_stroke: touch passes through": keys(results["ink_stroke"]["clone"]) == [("BTN_TOOL_PEN", 1), ("BTN_TOUCH", 1), ("BTN_TOUCH", 0), ("BTN_TOOL_PEN", 0)],
        "ink_stroke: no wheel": hires(results["ink_stroke"]["pointer"]) == 0,
        "side_drag: no ink reaches desktop": ("BTN_TOUCH", 1) not in keys(results["side_drag_scroll"]["clone"]),
        "side_drag: no right click": ("BTN_STYLUS", 1) not in keys(results["side_drag_scroll"]["clone"]),
        "side_drag: ~5 detents up (natural)": 480 <= hires(results["side_drag_scroll"]["pointer"]) <= 720,
        "side_tap: right click delivered": keys(results["side_tap"]["clone"]) == [("BTN_TOOL_PEN", 1), ("BTN_STYLUS", 1), ("BTN_TOUCH", 1), ("BTN_TOUCH", 0), ("BTN_STYLUS", 0), ("BTN_TOOL_PEN", 0)],
    }
    print(json.dumps({"checks": checks, "results": {k: {"clone_keys": keys(v["clone"]), "wheel_hi_res": hires(v["pointer"])} for k, v in results.items()}}, indent=1))
    sys.exit(0 if all(checks.values()) else 1)


if __name__ == "__main__":
    main()
