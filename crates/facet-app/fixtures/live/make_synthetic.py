#!/usr/bin/env python3
"""Write the synthetic PenLive recordings in this directory. Nothing here came from a pen: the lines are
computed, shaped like facetd's live feed (one JSON object per line, a line every 16 ms while the pen moves).

    python3 crates/facet-app/fixtures/live/make_synthetic.py

One file per Trainer step (`synthetic-<step>.jsonl`) and `synthetic-full-run.jsonl`, which does every step
in order with pauses long enough for the Trainer's tick. Play one with FACET_LIVE_REPLAY=<file>.
Recordings made with a real pen are named after a step without the `synthetic-` prefix.
"""
import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))
STEP_MS = 16
T0 = 100_000  # facetd's t_ms is not a wall clock; any start will do
SEGMENT_MS = 2500  # full run: one gesture per segment, the rest of it out of range
# The two modes of the built-in default config (../facet-sample.toml): the default one and the one a side
# double-click switches to.
HOME_MODE = "click"
OTHER_MODE = "nav"


class Pen:
    """The pen's state; `emit` appends a line at the current time."""

    def __init__(self, t=T0, top_seq=0, last_top=None, mode=HOME_MODE):
        self.t = t
        self.lines = []
        self.s = dict(
            in_range=False, touching=False, eraser=False, side=False, pressure=0.0, x=0.5, y=0.5, mode=mode,
            last_top=last_top, top_seq=top_seq, top_connected=True, session_seq=0,
        )

    def emit(self, **change):
        self.s.update(change)
        line = dict(t_ms=self.t, **self.s)
        line["pressure"] = round(line["pressure"], 3)
        line["x"] = round(line["x"], 4)
        line["y"] = round(line["y"], 4)
        self.lines.append(line)

    def wait(self, ms):
        self.t += ms

    def move(self, ms, x=None, y=None, pressure=None):
        """Glide to x/y/pressure over `ms`, a line every 16 ms."""
        x0, y0, p0 = self.s["x"], self.s["y"], self.s["pressure"]
        steps = max(1, ms // STEP_MS)
        for i in range(1, steps + 1):
            k = i / steps
            self.t += STEP_MS
            self.emit(
                x=x0 + ((x if x is not None else x0) - x0) * k,
                y=y0 + ((y if y is not None else y0) - y0) * k,
                pressure=p0 + ((pressure if pressure is not None else p0) - p0) * k,
            )

    def top(self, gesture, session_open=None):
        """A top-button gesture; `session_open` is the window it is bound to open, if any."""
        change = dict(last_top=gesture, top_seq=self.s["top_seq"] + 1)
        if session_open:
            change.update(session_seq=self.s["session_seq"] + 1, session_open=session_open)
        self.emit(**change)


def approach(p, eraser=False):
    p.emit(in_range=True, eraser=eraser, x=0.5, y=0.5)
    p.move(96, x=0.502)


def leave(p):
    p.wait(STEP_MS)
    p.emit(in_range=False, touching=False, side=False, eraser=False, pressure=0.0)


def hover(p):
    approach(p)
    p.move(640, x=0.52, y=0.51)
    leave(p)


def tap(p):
    approach(p)
    p.wait(120)
    p.emit(touching=True, pressure=0.35)
    p.move(96, x=0.503, pressure=0.5)
    p.wait(STEP_MS)
    p.emit(touching=False, pressure=0.0)
    p.move(96)
    leave(p)


def pressure(p):
    approach(p)
    p.emit(x=0.3)
    p.wait(STEP_MS)
    p.emit(touching=True, pressure=0.12)
    p.move(320, x=0.4, pressure=0.2)
    p.move(480, x=0.6, pressure=0.9)
    p.move(96, x=0.62, pressure=0.6)
    p.wait(STEP_MS)
    p.emit(touching=False, pressure=0.0)
    leave(p)


def side_tap(p):
    approach(p)
    p.wait(100)
    p.emit(side=True)
    p.move(160)
    p.emit(touching=True, pressure=0.4)
    p.move(128, x=0.504)
    p.wait(STEP_MS)
    p.emit(touching=False, pressure=0.0)
    p.move(160)
    p.emit(side=False)
    leave(p)


def side_double(to):
    """Two quick side clicks in hover; the service then reports the mode `to`."""

    def run(p):
        approach(p)
        p.wait(150)
        for _ in range(2):
            p.emit(side=True)
            p.wait(110)
            p.emit(side=False)
            p.wait(140)
        p.emit(mode=to)
        p.move(200, x=0.51)
        leave(p)

    return run


def nav_pan(p):
    approach(p)
    p.wait(60)
    p.emit(touching=True, pressure=0.4, y=0.5)
    p.move(400, y=0.3)
    p.move(480, y=0.62)
    p.wait(STEP_MS)
    p.emit(touching=False, pressure=0.0)
    leave(p)


def nav_side_zoom(p):
    approach(p)
    p.wait(60)
    p.emit(touching=True, pressure=0.4, y=0.5)
    p.move(240, y=0.42)  # panning...
    p.emit(side=True)  # ...the side button goes down mid-drag and the same drag zooms
    p.move(400, y=0.22)
    p.wait(STEP_MS)
    p.emit(side=False)
    p.move(96, y=0.24)
    p.wait(STEP_MS)
    p.emit(touching=False, pressure=0.0)
    leave(p)


def nav_eraser_zoom(p):
    approach(p, eraser=True)
    p.wait(60)
    p.emit(touching=True, pressure=0.4, y=0.55)
    p.move(480, y=0.3)
    p.wait(STEP_MS)
    p.emit(touching=False, pressure=0.0)
    leave(p)


def top_gesture(gesture, after_ms, session_open=None):
    def run(p):
        # The top button works away from the screen: the pen is out of range the whole time.
        p.wait(after_ms)
        p.top(gesture, session_open)

    return run


# (step key, the mode the step starts in, the gesture). The keys are `Step::key` in src/trainer.rs.
STEPS = [
    ("hover", HOME_MODE, hover),
    ("tap", HOME_MODE, tap),
    ("pressure", HOME_MODE, pressure),
    ("side-tap", HOME_MODE, side_tap),
    ("side-double", HOME_MODE, side_double(OTHER_MODE)),
    ("nav-pan", OTHER_MODE, nav_pan),
    ("nav-side-zoom", OTHER_MODE, nav_side_zoom),
    ("nav-eraser-zoom", OTHER_MODE, nav_eraser_zoom),
    ("side-double-back", OTHER_MODE, side_double(HOME_MODE)),
    ("top-double", HOME_MODE, top_gesture("top_double", 500, session_open="panel")),
    ("top-hold", HOME_MODE, top_gesture("top_hold", 1100)),
]


def write(name, lines):
    with open(os.path.join(HERE, name), "w") as fh:
        for line in lines:
            fh.write(json.dumps(line, separators=(",", ":")) + "\n")
    print(f"{name}: {len(lines)} lines, {lines[-1]['t_ms'] - lines[0]['t_ms']} ms")


def main():
    for key, mode, gesture in STEPS:
        # Each recording opens with the pen out of range and an older top-button gesture already in the feed.
        p = Pen(top_seq=7, last_top="top_single", mode=mode)
        p.emit()
        p.wait(200)
        gesture(p)
        p.wait(STEP_MS)
        p.emit()
        write(f"synthetic-{key}.jsonl", p.lines)

    p = Pen(top_seq=7, last_top="top_single")
    p.emit()
    for i, (key, mode, gesture) in enumerate(STEPS):
        p.t = T0 + 300 + i * SEGMENT_MS
        assert p.s["mode"] == mode, f"{key} starts in {mode}, the run is in {p.s['mode']}"
        gesture(p)
        assert p.t < T0 + 300 + i * SEGMENT_MS + 2300, key
    p.wait(1500)
    p.emit()
    write("synthetic-full-run.jsonl", p.lines)


if __name__ == "__main__":
    main()
