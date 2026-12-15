#!/usr/bin/env bash
# Ask Joe (queue card) for a hands-off moment, run the live scroll test, show the result as a second card.
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
export WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}" GDK_BACKEND=wayland
out="$HOME/.local/state/surface-tuning/ask-and-test.log"
card() { /usr/bin/python3 -I "$here/scripts/queue-card.py" "$@" 2>>"$out.err" | tail -1; }

choice="$(card --kicker "FACET · PEN" --title "Ready for a 20-second pen test?" \
  --body "This checks that pen scrolling lands under the pen, not under the mouse cursor." \
  --bullet "A test screen covers the display, then closes by itself." \
  --bullet "Hands off the touchpad, pen and keyboard until the result card appears." \
  --bullet "Your pen stays plain afterwards. Nothing is switched on." \
  --primary "Start the test" --secondary "Not now" --timeout 900)"
echo "$(date -Is) choice=$choice" >> "$out"
[ "$choice" = primary ] || { echo "choice=$choice"; exit 0; }
sleep 1.5   # let the hand leave the touchpad
bash "$here/scripts/live-scroll-test.sh" > "$out.run" 2>&1; rc=$?
pass=$(grep -c '^PASS' "$out.run"); fail=$(grep -c '^FAIL' "$out.run")
echo "$(date -Is) rc=$rc pass=$pass fail=$fail" >> "$out"
if [ "$rc" = 0 ]; then
  card --kicker "FACET · PEN" --title "Scroll lands under the pen" --tone ok \
    --body "All $pass checks passed. Hermes has the details and will tell you what happens next." --primary "Done" --timeout 120 >/dev/null
else
  mapfile -t fails < <(grep '^FAIL' "$out.run" | sed 's/^FAIL //' | head -4)
  args=(); for f in "${fails[@]}"; do args+=(--bullet "$f"); done
  card --kicker "FACET · PEN" --title "Not fixed yet: $fail of $((pass + fail)) checks failed" --tone warn \
    --body "You can use the machine again. Your pen is plain. Hermes has the full log." "${args[@]}" --primary "OK" --timeout 120 >/dev/null
fi
echo "rc=$rc pass=$pass fail=$fail"; grep -E '^(PASS|FAIL)' "$out.run"
