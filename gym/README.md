# Facet Gym

A window for trying the pen and for proving a change works. Installed as `facet-gym` ("Facet Gym" in the app
grid); from a checkout, `python3 -I gym/gym.py`. A top double-click opens it only when the settings app is not
installed, or when a gesture is bound to `open = "gym"`. Needs Python 3 with GTK 4 (PyGObject).

- **Canvas**: pressure ink in Click, pan and zoom in Nav, eraser.
- **Side panel**: live pen picture from `/run/facet/live.sock`, pressure bar, top-button link state, and a checklist
  that ticks itself as each gesture is detected.
- **Log**: every run writes `~/.local/state/facet/gym-<time>.jsonl`. `live` lines are what facetd reported;
  `gtk_*` lines are what this window actually received (strokes, erases, every scroll step and whether it arrived
  as zoom). Comparing the two is how the zoom-modifier bug and the stray-ink bug were found. An emitted event is
  not a delivered one.
- `--selftest OUT.png` renders both panes with sample data and exits (no display interaction).

## Hardware checks

**Warning: these scripts inject pen input into the live desktop.** They write synthetic events to the real
stylus device node. Run them only on a test machine, or while nobody is using the pen and no unsaved work is open:
an injected stroke and a real one collide, and if the mapping is not what a script expects, the injected pen can
click or draw. They need passwordless `sudo -n` to write to the device node.

| Script | Needs | Checks |
|---|---|---|
| `hw-side-double.py` | facetd@<user> running, default mapping, in Click | hover side double-click toggles to Nav and back; pen/eraser flicker never reports the eraser. Hover only: nothing touches the screen. |
| `hw-nav.py` | facetd@<user> running, default mapping, in Click | side double-click enters Nav; a tip drag pans and side + swipe zooms (at least 5 wheel steps); back to Click. It touches the screen only after the feed says Nav, and aborts otherwise. |
| `scripts/e2e.sh` | facetd@<user> **stopped**, cargo, evtest | builds facetd, runs a test copy whose virtual devices the desktop ignores, and checks ink passthrough, side-drag scroll and side-tap right click. It aborts if the desktop can see the test devices. The real pen does not respond for the ~10 s it runs. |

Each prints its result and exits 0 on pass and 1 on fail. The two `hw-` scripts exit 2 when they skip (no stylus,
no service, not in Click). `e2e.sh` exits 3 when it aborts before injecting.
