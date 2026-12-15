#!/usr/bin/env bash
# Hardware end-to-end test for facetd, safe to run on a live desktop:
#  - facetd runs in grab mode with virtual devices named "... (test)";
#  - a temporary udev rule (in /run, gone at reboot, removed on exit) sets LIBINPUT_IGNORE_DEVICE on them,
#    so GNOME never receives the synthetic clicks; evtest still reads them.
#  - the real pen is unresponsive for the ~10 s this runs, then released (grab ends with the process).
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
cargo build -q --manifest-path "$here/Cargo.toml" -p facetd   # never test a stale binary
bin="${FACETD_BIN:-$here/target/debug/facetd}"
rule=/run/udev/rules.d/99-facet-test.rules
work="$(mktemp -d)"
cleanup() {
  sudo -n pkill -f "$bin --status-dir $work" 2>/dev/null || true
  sudo -n rm -f "$rule"; sudo -n udevadm control --reload
  rm -rf "$work"
}
trap cleanup EXIT
sudo -n mkdir -p /run/udev/rules.d
echo 'SUBSYSTEM=="input", ATTRS{name}=="Facet * (test)", ENV{LIBINPUT_IGNORE_DEVICE}="1"' | sudo -n tee "$rule" >/dev/null
sudo -n udevadm control --reload
# The scenarios test the engine's generic pieces (ink passthrough, side-drag scroll, side-tap replay), so they
# run on an explicit side-drag-scrolls config, not on whatever the shipped default mapping is today.
cat > "$work/test.toml" <<'TOML'
version = 1
default_mode = "ink"
[modes.ink]
side_drag = "scroll"
TOML
sudo -n env FACET_NAME_SUFFIX=" (test)" "$bin" --status-dir "$work" --config "$work/test.toml" 2>"$work/facetd.log" &
for _ in $(seq 50); do grep -q 'stylus .* grabbed' "$work/facetd.log" 2>/dev/null && break; sleep 0.1; done
sleep 0.5
for n in "Facet Stylus (test)" "Facet Pointer (test)"; do
  sys=$(grep -l "^$n\$" /sys/class/input/input*/name | head -1 | xargs dirname)
  ev=$(ls -d "$sys"/event* | head -1)
  props="$(udevadm info "/dev/input/$(basename "$ev")")"
  if [[ $props != *LIBINPUT_IGNORE_DEVICE=1* ]]; then
    echo "ABORT: $n is visible to the desktop (no LIBINPUT_IGNORE_DEVICE); injecting would click on the live session" >&2
    exit 3
  fi
  printf '%s: %s hidden from desktop\n' "$n" "$(basename "$ev")"
done
rc=0
sudo -n python3 -I "$here/scripts/e2e-inject.py" || rc=$?
echo "--- facetd log"; cat "$work/facetd.log"
exit $rc
