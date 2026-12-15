#!/usr/bin/env python3
"""facet-session: the part of Facet that runs as YOU, inside the desktop session.

facetd is a sandboxed root service: it turns pen input into pen output and reports what happened on
/run/facet/live.sock. It never starts programs. When a gesture is bound to `open = "..."` or `run = "..."` in
~/.config/facet/facet.toml, facetd puts the request on the feed (session_seq / session_open / session_run) and
this agent carries it out with your privileges.

Installed as `facet-session` and run by the user unit facet-session.service. Read-only on the socket; safe to restart any time."""
import json, os, shlex, socket, subprocess, sys, time

SOCK = "/run/facet/live.sock"
HERE = os.path.dirname(os.path.abspath(__file__))


def _sibling(name, dev):
    """An installed program next to this one, else the copy in a source checkout, else None."""
    for path in (os.path.join(HERE, name), os.path.join(os.path.dirname(HERE), *dev)):
        if os.path.isfile(path):
            return path
    return None


def openers():
    """What each `open = "..."` name starts: "panel" is the settings app (the Gym when it is not built), "gym" the Gym."""
    gym = _sibling("facet-gym", ("gym", "gym.py"))
    app = _sibling("facet", ("target", "release", "facet"))
    gym = ["/usr/bin/python3", "-I", gym] if gym else None
    return {k: v for k, v in {"panel": [app] if app else gym, "gym": gym}.items() if v}


OPENERS = openers()


def start(argv):
    subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)


def requests(msg):
    """The command lines one feed line asks for (pure: no side effects)."""
    out = []
    target = msg.get("session_open")
    if target in OPENERS:
        out.append(OPENERS[target])
    elif target:
        print(f"facet-session: nothing registered for open = {target!r}", flush=True)
    if msg.get("session_run"):
        try:
            out.append(shlex.split(msg["session_run"]))
        except ValueError as e:
            print(f"facet-session: cannot parse run = {msg['session_run']!r}: {e}", flush=True)
    return [a for a in out if a]


def handle(line, last_seq):
    msg = json.loads(line)
    seq = msg.get("session_seq", 0)
    if last_seq is None or seq <= last_seq:      # the first line after connecting only sets the baseline
        return seq
    for argv in requests(msg):
        print(f"facet-session: starting {argv[0]}", flush=True)
        try:
            start(argv)
        except OSError as e:
            print(f"facet-session: could not start {argv[0]}: {e}", flush=True)
    return seq


def main():
    up, wait = None, 2
    while True:
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
                s.connect(SOCK)
                if up is not True:
                    print("facet-session: connected to the pen service", flush=True)
                up, wait, last = True, 2, None
                for line in s.makefile():
                    if line.strip():
                        last = handle(line, last)
        except (OSError, ValueError) as e:
            if up is not False:                 # say it once, not every retry
                print(f"facet-session: pen service feed unavailable ({e}); waiting for it", flush=True)
            up = False
        time.sleep(wait)
        wait = min(wait * 2, 30)


if __name__ == "__main__":
    sys.exit(main())
