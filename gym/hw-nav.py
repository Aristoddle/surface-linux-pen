#!/usr/bin/env python3
# WARNING: this script injects pen input into the LIVE desktop. It writes synthetic events to the real stylus
# device node through the running facetd. Run it only on a test machine or while nobody is using the pen, with no
# unsaved work open: if the mapping differs from what it expects, the injected pen can click or draw. It needs
# passwordless `sudo -n` and facetd@<user>.service running with the built-in default mapping (Click and Nav).
"""Hardware check of Nav on the running facetd. Injects into the stylus node: hover side double-click -> nav; a
20 mm tip drag (pan); side + swipe up (zoom); hover side double-click -> click. Reads the live feed and facetd's
wheel counter. The injector touches the screen only after the feed says the mode is Nav, where the tip never
reaches the desktop, so nothing is clicked or drawn. Run it only while nobody is using the pen."""
import json, re, socket, subprocess, sys, time

sty = None
for b in open("/proc/bus/input/devices").read().split("\n\n"):
    if 'N: Name="IPTSD Virtual Stylus' in b:
        sty = "/dev/input/" + re.search(r"event\d+", b).group(0)
        break
if not sty:
    print("SKIP: no IPTSD stylus device"); sys.exit(2)
INJECT = r"""
import json, os, socket, struct, sys, time
sty = os.open(sys.argv[1], os.O_WRONLY)
feed = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); feed.connect("/run/facet/live.sock"); feed.settimeout(0.1)
def f(dt, *evs):
    t = time.time()
    for k, c, v in evs + ((0, 0, 0),):
        os.write(sty, struct.pack("llHHi", int(t), int(t % 1 * 1e6), k, c, v))
    time.sleep(dt)
def side_double():
    for _ in range(2):
        f(0.09, (1, 331, 1)); f(0.12, (1, 331, 0))
def mode(wait):
    buf, end, m = b"", time.time() + wait, None
    while time.time() < end:
        try: buf += feed.recv(65536)
        except socket.timeout: pass
    for l in buf.decode().splitlines():
        if l.strip(): m = json.loads(l)["mode"]
    return m
f(0.2, (1, 320, 1), (3, 0, 4800), (3, 1, 3000))
side_double()
if mode(0.8) != "nav":
    f(0.1, (1, 320, 0)); print("ABORT: not in Nav after a side double-click; nothing touched"); sys.exit(3)
f(0.05, (1, 330, 1), (3, 24, 1500))
for i in range(1, 21):
    f(0.01, (3, 1, 3000 + i * 38))          # 20 mm down: pan
f(0.2, (1, 330, 0), (3, 24, 0))
f(0.05, (1, 331, 1))
f(0.05, (1, 330, 1), (3, 24, 1500))
for i in range(1, 17):
    f(0.01, (3, 1, 3760 - i * 38))          # 16 mm up with side held: zoom
f(0.05, (1, 330, 0), (3, 24, 0))
f(0.6, (1, 331, 0))
side_double(); time.sleep(0.6)
f(0.1, (1, 320, 0))
"""
st = lambda: json.load(open("/run/facet/status.json"))
try:
    status0 = st()
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); s.connect("/run/facet/live.sock"); s.settimeout(0.2)
except (OSError, ValueError) as e:
    print(f"SKIP: facetd is not running or its feed is not readable by this user ({e})"); sys.exit(2)
if status0.get("mode") != "click":
    print(f"SKIP: facetd is in mode {status0.get('mode')!r}; this check starts from Click"); sys.exit(2)
w0 = status0["wheel_steps"]
p = subprocess.Popen(["sudo", "-n", "python3", "-I", "-c", INJECT, sty])
buf = b""
while p.poll() is None:
    try: buf += s.recv(65536)
    except socket.timeout: pass
time.sleep(0.5)
try: buf += s.recv(65536)
except socket.timeout: pass
modes = [json.loads(l)["mode"] for l in buf.decode().splitlines() if l.strip()]
seq = [m for i, m in enumerate(modes) if i == 0 or m != modes[i - 1]]
dw = st()["wheel_steps"] - w0
print("mode sequence:", seq, "| wheel steps emitted:", dw)
sys.exit(0 if p.returncode == 0 and seq == ["click", "nav", "click"] and dw >= 5 else 1)
