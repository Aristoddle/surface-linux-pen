#!/usr/bin/env python3
# WARNING: this script injects pen input into the LIVE desktop. It writes synthetic events to the real stylus
# device node through the running facetd. Run it only on a test machine or while nobody is using the pen, with no
# unsaved work open: if the mapping differs from what it expects, the injected pen can click or draw. It needs
# passwordless `sudo -n` and facetd@<user>.service running with the built-in default mapping (Click and Nav).
"""Hardware check of the side double-click on the running facetd: inject hover + two quick side clicks (twice) into
the stylus node and read the mode from the live feed. Hover only: nothing touches, and the clicks are swallowed, so
the desktop sees nothing. Also injects pen/eraser flicker and checks the feed never reports the eraser."""
import json, re, socket, subprocess, sys, time

node = None
for b in open("/proc/bus/input/devices").read().split("\n\n"):
    if 'N: Name="IPTSD Virtual Stylus' in b:
        node = "/dev/input/" + re.search(r"event\d+", b).group(0)
if not node:
    print("SKIP: no IPTSD stylus device"); sys.exit(2)
try:
    start_mode = json.load(open("/run/facet/status.json"))["mode"]
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.connect("/run/facet/live.sock")
except (OSError, ValueError, KeyError) as e:
    print(f"SKIP: facetd is not running or its feed is not readable by this user ({e})"); sys.exit(2)
if start_mode != "click":
    print(f"SKIP: facetd is in mode {start_mode!r}; this check starts from Click"); sys.exit(2)
s.settimeout(0.2)
INJECT = r'''
import os, struct, sys, time
fd = os.open(sys.argv[1], os.O_WRONLY)
def f(dt, *evs):
    t = time.time()
    for k, c, v in evs + ((0, 0, 0),):
        os.write(fd, struct.pack("llHHi", int(t), int(t % 1 * 1e6), k, c, v))
    time.sleep(dt)
def dbl():
    for _ in range(2):
        f(0.09, (1, 331, 1)); f(0.12, (1, 331, 0))
f(0.2, (1, 320, 1), (3, 0, 4800), (3, 1, 3600))
dbl(); time.sleep(0.8)
for i in range(8):                      # tool flicker, 45 ms apart, as measured
    f(0.045, (1, 320, i % 2), (1, 321, 1 - i % 2))
f(0.3, (1, 321, 0), (1, 320, 1))
dbl(); time.sleep(0.8)
f(0.1, (1, 320, 0))
'''


def read(seconds):
    buf, end = b"", time.time() + seconds
    while time.time() < end:
        try:
            buf += s.recv(65536)
        except socket.timeout:
            pass
    return [json.loads(l) for l in buf.decode().splitlines() if l.strip()]


p = subprocess.Popen(["sudo", "-n", "python3", "-I", "-c", INJECT, node])
lines = read(5.8)
p.wait()
modes = [l["mode"] for l in lines]
seq = [m for i, m in enumerate(modes) if i == 0 or m != modes[i - 1]]
eraser_seen = any(l["eraser"] for l in lines)
print("mode sequence:", seq, "| lines:", len(lines), "| eraser reported during flicker:", eraser_seen)
ok = seq == ["click", "nav", "click"] and not eraser_seen
sys.exit(0 if ok else 1)
