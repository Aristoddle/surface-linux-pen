# Facet Gym

A window for trying the pen and for proving a change works: `python3 -I gym/gym.py` (or "Facet Gym" in the app
grid; a top-button double-click opens it too).

- **Canvas**: pressure ink in Click, pan and zoom in Nav, eraser.
- **Side panel**: live pen picture from `/run/facet/live.sock`, pressure bar, top-button link state, and a checklist
  that ticks itself as each gesture is detected.
- **Log**: every run writes `~/.local/state/facet/gym-<time>.jsonl`. `live` lines are what facetd reported;
  `gtk_*` lines are what this window actually received (strokes, erases, every scroll step and whether it arrived
  as zoom). Comparing the two is how the zoom-modifier bug and the stray-ink bug were found. An emitted event is
  not a delivered one.
- `--selftest OUT.png` renders both panes with sample data and exits (no display interaction).

## Hardware checks

They inject input into the real device nodes through the running `facetd`, so run them only while nobody is
using the pen: an injected stroke and a real one collide.

| Script | Checks |
|---|---|
| `hw-side-double.py` | hover side double-click toggles the mode; pen/eraser flicker never reports the eraser |
| `hw-nav.py` | side double-click enters Nav; pan and side-zoom emit wheel steps; aborts before touching if Nav was not entered |

`scripts/e2e.sh` is the third check: it runs a second, test-named `facetd` whose devices are hidden from the
desktop and checks ink passthrough, side-drag scroll and side-tap replay. The real pen is unresponsive for the
~10 s it runs.
