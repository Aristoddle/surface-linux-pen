# Facet: Surface control + Wacom-grade pen for surface-linux

Owner: hermes-default@joe-surface. Requested by Joe 2026-12-14. Prior work: TP-5187 (iptsd change-event fix `c19b72f`,
low-level tuning as host data `2be78e4`).

## What it is

Three pieces, one config file:

| Piece | Language | Job |
|---|---|---|
| `facetd` | Rust, system service | Pen pipeline: grabs `IPTSD Virtual Stylus` (evdev `EVIOCGRAB`) and the BLE `Surface Pen Keyboard`, runs the gesture state machine, re-emits a processed stylus + scroll/zoom/keys through uinput. Pressure curve, precision mode, per-app maps live here. |
| Facet app | Rust + egui (Koma's stack, Midnight Ink tokens from `lanzone-reader/design/tokens.v1.json`) | Dashboard (pen, touch, power, thermals, memory, battery), pen page (draggable pressure curve, state-machine editor with live preview), tuning page. |
| `facet@surface` GNOME Shell extension | GJS | On-screen parts a Wayland client cannot draw on GNOME: radial menu at the pen tip, mode HUD, write-anywhere handwriting pad, focused-app reporting to `facetd` for per-app maps. |

Config: user prefs `~/.config/facet/facet.toml` (chezmoi-managed); system knobs (power, zram, vm, iptsd) stay in the fleet
`.chezmoidata/surface-tuning.toml` that the app edits and the run_onchange script applies. The app never writes /etc
directly (Joe: host-local tweaks are drift).

## Why this shape (platform constraints, checked 2026-12-14)

- GNOME applies its Wacom-style stylus settings only to tablets in libwacom's database. The IPTS screen (`1b96:0979`) is
  absent, and stock libwacom 2.20.1 rejects the `virt` bus iptsd's virtual device uses (`invalid DeviceMatch`); only
  linux-surface's `libwacom-surface` accepts it. `facetd` owning the pipeline removes that dependency.
- GNOME Wayland clients cannot position windows at the pointer or stay on top, so overlays must be a Shell extension.
- GNOME routes input methods through IBus over D-Bus (Mutter bridges `text-input-v3`); text typed by the handwriting
  pad is committed through an IBus engine, so it lands in the focused field of any app without stealing focus.

## Signals the pen gives (measured on joe-surface 2026-12-14, `~/.local/state/surface-tuning/pen-capture.log`)

| Signal | Source | Verified |
|---|---|---|
| tip contact + pressure (0..~4096) | IPTS `BTN_TOUCH`, `ABS_PRESSURE` | yes (pressure seen to 1444+) |
| hover in/out | `BTN_TOOL_PEN` | yes |
| side (barrel) button | `BTN_STYLUS` | yes, in hover and in contact |
| eraser end | `BTN_TOOL_RUBBER` + `BTN_TOUCH` | yes |
| top button click / double / hold | BLE HID keyboard: Super+F20 / Super+F19 / Super+F18 | yes (guided test 2026-12-14, `pen-guide.json`). The pen classifies the gesture itself and sends one instant press+release chord AFTER the gesture ends: there is no "top button is down" state, so the top button is three discrete triggers, never a modifier. The side button is the only holdable modifier. |
| tilt | Microsoft: not on Surface Laptop 1 | n/a |

## The gesture state machine

> Superseded 2026-12-14 by the mapping Joe converged on in use: **`docs/PEN.md` is the current behaviour and the reasons for it.** The text below is the original proposal, kept for history.


Inputs: `side_down/up`, `top_click`, `top_double`, `top_hold`, `tip_down/up`, `eraser_in/out`, `hover_in/out`,
`motion(dx,dy)`, `timeout`. A mode is a named state; each transition is `(mode, input[, guard]) -> (mode', actions)`.
Actions: `scroll`, `zoom` (Ctrl+wheel), `pan`, `precision` (scaled motion), `key "<combo>"`, `click left|middle|right`,
`radial "<menu>"`, `handwriting`, `hud "<text>"`, `run "<cmd>"`, `noop`. Every mode shows in the HUD so a sticky mode is
never invisible, and `Esc`-equivalent (`top_hold` by default) always returns to `ink`.

Joe's example, as config:

```toml
[modes.ink]                       # default
side_down_drag = "scroll"         # hold side + move = scroll (Wacom "Pan/Scroll")
top_double     = { goto = "zoom", hud = "Zoom" }
top_hold       = { radial = "main" }

[modes.zoom]                      # sticky until double-click again
side_down_drag = "zoom"           # hold side + move up/down = zoom in/out
top_double     = { goto = "ink" }
timeout_s      = 30               # falls back to ink if idle

[radial.main]                     # 8 slices, Wacom Radial Menu style
slices = ["undo", "redo", "screenshot", "handwriting", "precision", "eraser-as-undo", "facet", "ink"]
```

Per-app overrides: `[apps."com.github.flxzt.rnote".modes.ink]` replaces bindings while that app is focused (focus comes
from the Shell extension).

## Handwriting to text (Scribble / Windows Ink style)

Flow: top-button action or a radial slice opens the pad at the pen (Shell extension), strokes are kept as vectors with
timestamps, and words are committed through the IBus engine as you pause, with alternatives on tap.

Recognizer candidates (found 2026-12-14, none benchmarked yet):
1. Grape (github.com/Joost-8/Grape, Apache-2.0): stroke-based, 3.9 M-param BLSTM+CTC int8, 5.7 MB, on-device. Fits this
   CPU (i7-7660U) for word-at-a-time. Labelled work in progress.
2. A vision-language model on the fleet: render strokes to an image and send to joe-m5 oMLX for a correction pass on the
   whole line (math, messy words). Qwen3-VL-8B is reported strongest open model on handwriting benchmarks.
3. Tesseract as an offline floor only.
Google's Digital Ink endpoint (used by handwriting-bar) is cloud and unofficial: excluded by default.
Acceptance: character error rate measured on 50 lines of Joe's own handwriting, before any default is chosen.

## Build order

1. `facetd` v0: grab + passthrough with zero added latency (measure), then side-button scroll. Rollback = stop the unit.
2. State machine + `facet.toml`, CLI `facet status --json` and `facet simulate` (pure, testable transitions).
3. egui app: dashboard + pen page (pressure curve, mode editor) + tuning page writing surface-tuning.toml.
4. Shell extension: HUD, radial menu, focused-app reporting.
5. Handwriting pad + IBus engine; recognizer bake-off on Joe's handwriting.

## Open items

- Top button: retest click/double/hold with the BLE link awake; record exact keys and wake latency.
- Paired BLE pen keeps the Marvell Wi-Fi/BT chip out of power save (linux-surface footnote 15): measure idle drain with
  and without the pairing.
- Upstream: offer the iptsd `ACTION!="remove"` fix to linux-surface/iptsd (awaiting Joe's yes).
- Undervolt: mailbox readable, all planes at 0 mV; writes untested. Opt-in only, with a crash-safe boot reset.
