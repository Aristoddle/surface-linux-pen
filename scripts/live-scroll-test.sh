#!/usr/bin/env bash
# Live proof that pen scroll/zoom land UNDER THE PEN: a full-screen probe window logs every scroll event GNOME
# delivers; a candidate facetd (grab mode, visible to the desktop) receives an injected side-drag at screen centre.
# Pass: scroll events arrive at the probe near the injected point, right direction; zoom events carry Ctrl.
# Touches the live session for ~15 s: the probe covers the screen and the real pen is held by the test facetd.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
cargo build -q --manifest-path "$here/Cargo.toml" -p facetd
bin="$here/target/debug/facetd"
work="$(mktemp -d)"; log="$work/probe.jsonl"
was_active=0; systemctl is-active -q facetd@joe && was_active=1
cleanup() {
  sudo -n pkill -f "$bin --status-dir $work" 2>/dev/null || true
  [ "$was_active" = 1 ] && sudo -n systemctl start facetd@joe
  cp "$log" /home/joe/.local/state/surface-tuning/probe-last.jsonl 2>/dev/null; cp "$work/marks" /home/joe/.local/state/surface-tuning/probe-marks 2>/dev/null; rm -rf "$work"
}
trap cleanup EXIT
[ "$was_active" = 1 ] && sudo -n systemctl stop facetd@joe
/usr/local/bin/facetd --print-default-config > "$work/test.toml" 2>/dev/null || "$bin" --print-default-config > "$work/test.toml"
sudo -n "$bin" --status-dir "$work" --config "$work/test.toml" 2>"$work/facetd.log" &
for _ in $(seq 50); do grep -q 'stylus .* grabbed' "$work/facetd.log" 2>/dev/null && break; sleep 0.1; done
WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0} GDK_BACKEND=wayland /usr/bin/python3 -I "$here/scripts/scroll-probe.py" "$log" 14 &
probe=$!
for _ in $(seq 50); do grep -q ready "$log" 2>/dev/null && break; sleep 0.1; done
sleep 1.5   # let the full-screen transition settle
python3 - "$work" <<'PY'
import os, re, struct, sys, time
work = sys.argv[1]
def node(prefix):
    for b in open("/proc/bus/input/devices").read().split("\n\n"):
        m = re.search(r'N: Name="([^"]*)"', b)
        if m and m.group(1).startswith(prefix):
            return "/dev/input/" + re.search(r"event\d+", b).group(0)
src = node("IPTSD Virtual Stylus")
open(f"{work}/src", "w").write(src or "")
PY
src="$(cat "$work/src")"
inject() {  # inject <tag> <dy-per-step: stylus units, + = down>
  sudo -n python3 -I - "$src" "$2" <<'PY'
import os, struct, sys, time
fd = os.open(sys.argv[1], os.O_WRONLY); step = int(sys.argv[2])
def f(*evs):
    t = time.time()
    for k, c, v in evs + ((0, 0, 0),):
        os.write(fd, struct.pack("llHHi", int(t), int((t % 1) * 1e6), k, c, v))
    time.sleep(0.012)
x, y = 4800, 3600            # screen centre: 9600x7200 stylus grid -> 1128,752 px on 2256x1504
f((1, 320, 1), (3, 0, x), (3, 1, y))
f((1, 331, 1))
f((1, 330, 1), (3, 24, 1200))
for i in range(1, 21):
    f((3, 1, y + i * step))
f((1, 330, 0), (3, 24, 0)); f((1, 331, 0)); f((1, 320, 0))
os.close(fd)
PY
  echo "mark $1 $(date +%s.%N)" >> "$work/marks"
}
inject scroll 38          # 20 mm down: natural scroll = content down = wheel up
sleep 1
sed -i 's/^side_drag = "scroll".*/side_drag = "zoom"/' "$work/test.toml"
sleep 2                   # facetd polls the config every second
inject zoom -38           # 20 mm up = zoom in
wait $probe || true
python3 -I - "$log" "$work/facetd.log" <<'PY'
import json, sys
evs = [json.loads(l) for l in open(sys.argv[1]) if '"dy"' in l]
print(f"probe received {len(evs)} scroll events")
for e in evs[:3] + evs[-3:]:
    print("  ", {k: (round(v, 1) if isinstance(v, float) else v) for k, v in e.items() if k != "t"})
plain = [e for e in evs if not e["ctrl"]]; zoom = [e for e in evs if e["ctrl"]]
near = all(e["x"] is not None and abs(e["x"] - 1128) < 40 and abs(e["y"] - 752) < 40 for e in evs) if evs else False
checks = {
  "scroll events reached the window under the pen": len(plain) > 0,
  "scroll direction: content follows pen (wheel up, dy < 0)": bool(plain) and sum(e["dy"] for e in plain) < 0,
  "zoom events carry Ctrl": len(zoom) > 0,
  "zoom direction: pen up = zoom in (dy < 0 with Ctrl)": bool(zoom) and sum(e["dy"] for e in zoom) < 0,
  "every event delivered at the pen position (+-40 px of 1128,752)": near,
}
for k, v in checks.items(): print(("PASS " if v else "FAIL ") + k)
print("--- facetd"); print(open(sys.argv[2]).read())
sys.exit(0 if all(checks.values()) else 1)
PY
