#!/usr/bin/env python3
"""facet-session: the part of Facet that runs as YOU, inside the desktop session.

facetd is a sandboxed root service: it turns pen input into pen output and reports what happened on
/run/facet/live.sock. It never starts programs. This agent reads that feed and does the session-side effects:
a top-button gesture bound to `open = "panel"` in ~/.config/facet/facet.toml opens the pen panel.

Run by the user unit packaging/facet-session.service. Read-only on the socket; safe to restart any time."""
import json, os, socket, subprocess, sys, time, tomllib

SOCK = "/run/facet/live.sock"
CONFIG = os.environ.get("FACET_CONFIG", os.path.expanduser("~/.config/facet/facet.toml"))
HERE = os.path.dirname(os.path.abspath(__file__))
# What each `open = "..."` name starts. "panel" is the Gym until the Facet app's pen page is merged.
OPENERS = {"panel": ["/usr/bin/python3", "-I", os.path.join(os.path.dirname(HERE), "gym", "gym.py")]}


def bound_open(mode, gesture):
    """The `open` target for this gesture in this mode, read fresh so config edits apply at once."""
    try:
        cfg = tomllib.load(open(CONFIG, "rb"))
    except (OSError, tomllib.TOMLDecodeError) as e:
        print(f"facet-session: cannot read {CONFIG}: {e}", flush=True)
        return None
    m = cfg.get("modes", {}).get(mode) or cfg.get("modes", {}).get(cfg.get("default_mode", ""), {})
    return (m.get(gesture) or {}).get("open")


def handle(line, last_seq):
    msg = json.loads(line)
    seq = msg.get("top_seq", 0)
    if last_seq is None or seq <= last_seq:      # first line after connecting only sets the baseline
        return seq
    target = bound_open(msg.get("mode", ""), msg.get("last_top") or "")
    cmd = OPENERS.get(target or "")
    if cmd:
        print(f"facet-session: {msg.get('last_top')} in {msg.get('mode')} -> open {target}", flush=True)
        subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    elif target:
        print(f"facet-session: nothing registered for open = {target!r}", flush=True)
    return seq


def main():
    while True:
        try:
            s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            s.connect(SOCK)
            last = None
            for line in s.makefile():
                if line.strip():
                    last = handle(line, last)
        except (OSError, ValueError) as e:
            print(f"facet-session: feed unavailable ({e}); retrying", flush=True)
        time.sleep(2)


if __name__ == "__main__":
    sys.exit(main())
