#!/usr/bin/env python3
"""Hardware check of Nav on the running facetd. Needs the pen's Bluetooth link up (click the top button first).
Injects: top double (Super+F19) -> nav; a 20 mm tip drag; side + swipe up; top double -> click. Reads the live feed
and facetd's wheel counter. In Nav the tip never reaches the desktop, so nothing is clicked or drawn."""
import json, re, socket, subprocess, sys, time

def node(name):
    for b in open("/proc/bus/input/devices").read().split("\n\n"):
        if f'N: Name="{name}' in b:
            return "/dev/input/" + re.search(r"event\d+", b).group(0)

sty, kbd = node("IPTSD Virtual Stylus"), node("Surface Pen Keyboard")
if not kbd:
    print("SKIP: pen Bluetooth link is asleep; click the top button and re-run"); sys.exit(2)
INJECT = r"""
import os, struct, sys, time
sty, kbd = (os.open(p, os.O_WRONLY) for p in sys.argv[1:3])
def f(fd, dt, *evs):
    t = time.time()
    for k, c, v in evs + ((0, 0, 0),):
        os.write(fd, struct.pack("llHHi", int(t), int(t % 1 * 1e6), k, c, v))
    time.sleep(dt)
def top_double():
    f(kbd, 0.02, (1, 125, 1)); f(kbd, 0.02, (1, 189, 1)); f(kbd, 0.02, (1, 189, 0)); f(kbd, 0.3, (1, 125, 0))
top_double()
f(sty, 0.1, (1, 320, 1), (3, 0, 4800), (3, 1, 3000))
f(sty, 0.05, (1, 330, 1), (3, 24, 1500))
for i in range(1, 21):
    f(sty, 0.01, (3, 1, 3000 + i * 38))          # 20 mm down
f(sty, 0.2, (1, 330, 0), (3, 24, 0))
f(sty, 0.05, (1, 331, 1))
f(sty, 0.05, (1, 330, 1), (3, 24, 1500))
for i in range(1, 17):
    f(sty, 0.01, (3, 1, 3760 - i * 38))          # 16 mm up with side held
f(sty, 0.05, (1, 330, 0), (3, 24, 0))
f(sty, 0.3, (1, 331, 0))
top_double()
f(sty, 0.1, (1, 320, 0))
"""
st = lambda: json.load(open("/run/facet/status.json"))
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); s.connect("/run/facet/live.sock"); s.settimeout(0.2)
w0, m0 = st()["wheel_steps"], st()["mode"]
p = subprocess.Popen(["sudo", "-n", "python3", "-I", "-c", INJECT, sty, kbd])
buf, end = b"", time.time() + 4.0
while time.time() < end:
    try: buf += s.recv(65536)
    except socket.timeout: pass
p.wait(); time.sleep(5.2)
modes = [m0] + [json.loads(l)["mode"] for l in buf.decode().splitlines() if l.strip()]
seq = [m for i, m in enumerate(modes) if i == 0 or m != modes[i - 1]]
dw = st()["wheel_steps"] - w0
print("mode sequence:", seq, "| wheel steps emitted:", dw)
sys.exit(0 if seq == ["click", "nav", "click"] and dw >= 5 else 1)
