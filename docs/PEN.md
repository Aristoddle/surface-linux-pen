# The pen, as it works today

The Surface Pen on a Surface Laptop 1, as mapped by `facetd`. The mapping lives in
`~/.config/facet/facet.toml` (the built-in default is `DEFAULT_TOML` in `crates/facet-core/src/config.rs`);
the service reloads it about a second after a save.

## Two modes

| | **Click** (default) | **Nav** |
|---|---|---|
| Tip on the screen | clicks, drags, draws with pressure | pans the page; never clicks |
| Side button + tip | right click / right drag | zoom: swipe up = in, down = out |
| Side button pressed during a drag | (part of the right click) | turns the pan into a zoom; release = pan again |
| Side click while hovering | right click under the pen (0.4 s late, or at once if the pen touches down or leaves first) | nothing |
| Eraser end on the screen | erases | zoom: up or right = in, down or left = out |

**Switch modes: double-click the side button while the pen hovers.** Same gesture both ways, no pen flip.
Nav is a full switch, like Photoshop's hand tool: use the touchscreen or trackpad to click while in it.

## Top (eraser) button

Needs the pen's Bluetooth link; everything above does not.

| Gesture | Does (default) |
|---|---|
| Double-click | opens the settings app (`facet`), through `facet-session` |
| Hold | takes a screenshot: presses `Print`, which opens GNOME's screenshot UI |
| Single click | free |

The pen hangs up its Bluetooth link after about two minutes idle. The next click wakes it quickly unless the pen
has been away for about 15 minutes or out of range. The settings app shows the top button as asleep while the link
is down.

## Make the buttons yours

Four gestures can be bound, per mode, in `~/.config/facet/facet.toml`: `side_double`, `top_single`, `top_double`,
`top_hold`. Each takes any mix of four actions, which fire together:

| Action | Example | Done by |
|---|---|---|
| `keys` | `top_hold = { keys = "ctrl+shift+s" }` | facetd, through a virtual keyboard ("Facet Keys") |
| `run` | `top_single = { run = "flatpak run com.github.flxzt.rnote" }` | `facet-session`, as you, never as root |
| `open` | `top_double = { open = "panel" }` (the settings app; `"gym"` opens Facet Gym) | `facet-session` |
| `goto` | `side_double = { goto = "nav" }` | facetd (mode switch) |

Key names (any case): `ctrl shift alt super`, letters, digits, `F1`..`F24`, `Print Esc Tab Enter Space Backspace
Delete Insert Home End PageUp PageDown Up Down Left Right`, `Minus Equal Comma Period Slash`, `VolumeUp VolumeDown
Mute PlayPause Next Previous`. Up to six keys per chord. A name that is not a key is rejected: the settings app
flags it before saving, and the service keeps the previous config and reports which part in `status.json`.

If `top_hold` is unbound in a mode other than the default, it returns to the default mode, so there is always a
way back.

## Why it is this way (measured, so we do not relitigate)

- **One Nav mode, not Scroll + Zoom.** Two modes plus a pen flip to change them was too much to hold in the hand.
- **Side double-click is the mode switch** because swapping between panning and clicking is the frequent move and
  must not need a flip. Cost: a hovering single side click waits 0.4 s to see whether a second follows. Side +
  touching the screen is never delayed.
- **Nav never clicks.** A tap that sometimes clicks makes panning nervous, so Nav is a full switch.
- **The top button is not a modifier.** The pen decides single/double/hold itself and reports once, after release.
  Only the side button can be held while moving.
- **Zoom holds Ctrl for the whole drag.** Pressing Ctrl around each wheel step lost the modifier on most steps
  (13 of 84 arrived as zoom). Held for the drag: 593 of 593.
- **Scroll and zoom are aimed.** Desktops send wheel events to the window under the mouse pointer, not the pen, so
  facetd moves an absolute pointer to where the pen landed first. Without it a pen scroll switched browser tabs.
- **Tip feel.** This pen's lightest contact reads 16% of its range and a firm press about 82%. facetd stretches
  0.16..0.80 to the full range for every app (`pressure_floor`, `pressure_ceiling`, `pressure_gamma`).
- **Pen/eraser flicker.** In hover the digitizer flips the pen/eraser bit about every 45 ms. facetd reports one
  settled tool: a change must hold 80 ms, proximity-out 120 ms, and the tool is frozen during a contact.
- **Hover range is the hardware's.** No iptsd setting for it was found; the 120 ms bridge only steadies the edge.

## Apps that ignore the pen

A Wayland app built without tablet support gets no pen input at all on GNOME. Apps built on winit 0.30 are an
example. Running such an app through XWayland (`env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET <app>`) works: there the
pen is a mouse pointer.

## Pieces

| Piece | Runs as | Does |
|---|---|---|
| `facetd@<user>.service` | root, sandboxed | grabs the stylus, emits "Facet Stylus", "Facet Pointer" and "Facet Keys", writes `/run/facet/status.json` (world-readable: mode and health only) and the live feed `/run/facet/live.sock` (mode 0600, handed to the owner of `~/.config/facet`: pen position and bound commands) |
| `facet-session.service` (user) | you | reads the live feed; carries out `open` and `run` bindings |
| `facet` (settings app) | you | the pen page lit from the live feed, bindings, modes, tuning, the gesture trainer, the service on/off switch |
| `facet-gym` (Facet Gym) | you | test window: canvas, live pen picture, self-ticking checklist; logs what the window received next to what facetd reported, to `~/.local/state/facet/gym-*.jsonl` |
| `/etc/libwacom/facet-surface-*.{tablet,stylus}` | - | tells GNOME the clone is a Surface Pen (pressure, one button, eraser, no tilt) |

Stop `facetd@<user>` and the plain pen is back.

## Not done

- Handwriting to text (a write-in box, as on the early Surfaces). Candidate for top single click.
- Tested on one machine only: a Surface Laptop 1 with GNOME on Wayland.
- The first top click after the pen sleeps: not measured whether it is delivered or only wakes the link.
