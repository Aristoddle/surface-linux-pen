#!/usr/bin/env python3
"""Check facetd's live feed: connect to /run/facet/live.sock, inject one hover-in / hover-out (no touch, so nothing
is drawn or clicked) into the stylus node via sudo, and print the PenLive lines received. Exit 0 if both arrive."""
import json, re, socket, subprocess, sys, time

s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect("/run/facet/live.sock")
s.settimeout(0.3)
time.sleep(0.3)
node = None
for b in open("/proc/bus/input/devices").read().split("\n\n"):
    if 'N: Name="IPTSD Virtual Stylus' in b:
        node = "/dev/input/" + re.search(r"event\d+", b).group(0)
inject = r'''
import os, struct, sys, time
fd = os.open(sys.argv[1], os.O_WRONLY)
def f(*evs):
    t = time.time()
    for k, c, v in evs + ((0, 0, 0),):
        os.write(fd, struct.pack("llHHi", int(t), int(t % 1 * 1e6), k, c, v))
    time.sleep(0.05)
f((1, 320, 1), (3, 0, 2400), (3, 1, 5400))
f((1, 320, 0))
'''
subprocess.run(["sudo", "-n", "python3", "-I", "-c", inject, node], check=True)
buf, end = b"", time.time() + 1.5
while time.time() < end:
    try:
        buf += s.recv(65536)
    except socket.timeout:
        pass
lines = [json.loads(l) for l in buf.decode().splitlines() if l.strip()]
for l in lines[:6]:
    print(l)
hover_in = any(l["in_range"] and abs(l["x"] - 0.25) < 0.01 and abs(l["y"] - 0.75) < 0.01 for l in lines)
hover_out = bool(lines) and not lines[-1]["in_range"]
print(f"lines={len(lines)} hover_in_at_0.25,0.75={hover_in} hover_out={hover_out}")
sys.exit(0 if hover_in and hover_out else 1)
