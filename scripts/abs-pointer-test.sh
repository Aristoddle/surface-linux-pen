#!/usr/bin/env bash
# Probe window (7 s, full screen) + a standalone absolute pointer jumping to 3 known points; prints the motion GNOME
# delivered. No stylus involved.
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
L="$HOME/.local/state/surface-tuning/abs-probe.jsonl"
WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0} GDK_BACKEND=wayland /usr/bin/python3 -I "$here/scripts/scroll-probe.py" "$L" 7 2>/dev/null &
probe=$!
sleep 2.5
sudo -n python3 -I "$here/scripts/abs-pointer-probe.py"
wait $probe
python3 -I - "$L" <<'PY'
import json, sys
L = [json.loads(l) for l in open(sys.argv[1])]
t0 = next(l["ready"] for l in L if "ready" in l)
m = [(round(l["t"] - t0, 2), [round(v) for v in l["motion"]], l.get("device")) for l in L if "motion" in l]
print(len(m), "motion events")
for x in m[:12]:
    print("  ", x)
PY
