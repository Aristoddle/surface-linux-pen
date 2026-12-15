# How Facet works

This describes the code as it is. For what the pen does and why, see [`docs/PEN.md`](docs/PEN.md).

## The pipeline

```
iptsd: "IPTSD Virtual Stylus"  ──grab──┐
BLE:   "Surface Pen Keyboard"  ──grab──┤
                                       ▼
                       facetd (root, one per user)
                       ├─ facet-core Engine (pure: frames in, actions out)
                       ├─ uinput "Facet Stylus"   ink, pressure, hover, eraser, right click
                       ├─ uinput "Facet Pointer"  absolute pointer + wheel + Ctrl: aimed scroll and zoom
                       ├─ uinput "Facet Keys"     key bindings (keys = "...")
                       ├─ /run/facet/status.json  mode and health, world-readable
                       └─ /run/facet/live.sock    live feed, owner-only
                                       │
                                       ▼
                 facet-session (you)   opens the settings app, runs bound commands
                 facet (you)           settings app: reads status and feed, edits facet.toml
```

1. **Grab.** `facetd` finds the stylus that iptsd creates and the pen's Bluetooth top button by device name, and
   takes an exclusive evdev grab on both. It follows them across suspend, resume and Bluetooth sleep. If facetd
   stops or crashes, the kernel drops the grab and the desktop gets the plain pen back.
2. **Pure engine.** `crates/facet-core/src/engine.rs` takes raw frames and top-button gestures and returns output
   actions. It settles the pen/eraser flicker, recognises side-button drags, taps and the hover double-click, and
   tracks the mode. It does no I/O, so every behaviour has a unit test in `crates/facet-core/src/tests.rs`.
3. **uinput clones.** facetd writes the result to three virtual devices. "Facet Stylus" copies the real stylus's
   axes, ranges and properties and carries everything that is not a gesture. "Facet Pointer" is an absolute
   pointer on the stylus's grid plus a wheel: desktops send wheel events to the window under the pointer, so
   facetd moves the pointer to the pen before it scrolls or zooms. "Facet Keys" is a keyboard for `keys = "..."`
   bindings. `packaging/libwacom/` tells GNOME that the clone is a Surface Pen.
4. **Config.** `~/.config/facet/facet.toml` (or the built-in `DEFAULT_TOML` in `crates/facet-core/src/config.rs`
   when the file is absent). facetd checks it once a second and reloads it when it changes. A config that does not
   parse is refused, the previous one stays in force, and the error is reported in `status.json`.
5. **Status and live feed.** `/run/facet/status.json` holds the mode, device state, config path and last error. It
   is rewritten on every change and at least every 5 seconds; the settings app treats it as stale after 15 seconds.
   `/run/facet/live.sock` streams JSON lines (position, pressure, buttons, mode, top-button link, and the `open` /
   `run` requests from bound gestures): one on every button or mode change, and up to about 60 a second while the
   pen moves. The socket is mode 0600 and is handed to the owner of the config directory when facetd starts,
   because it carries pen position and command lines. If `~/.config/facet` does not exist then, only root can read
   it.
6. **Session agent.** facetd runs as root in a systemd sandbox with no network and never starts programs.
   `facet-session` (`scripts/facet-session.py`, a user service) reads the live feed and carries out `open` and
   `run` requests as you. `open = "panel"` starts the settings app (`facet`), or Facet Gym if the app is not
   installed.
7. **Settings app.** `crates/facet-app` (egui) shows the pen with its parts lit from the live feed, edits bindings,
   modes and tuning, and writes `facet.toml`. It turns the service on and off through `systemctl`; the polkit rule
   in `packaging/49-facet.rules` lets a user start, stop and restart their own `facetd@<user>.service` without a
   password.

## Why facetd owns the pipeline

- GNOME applies its tablet settings only to devices listed in libwacom. Stock libwacom rejects the `virt` bus that
  iptsd's virtual stylus uses, so GNOME's own pen settings cannot be relied on. Re-emitting the pen through
  uinput clones, with a libwacom entry for the clone, removes that dependency.
- The pen's top button is not a button to the computer. The pen classifies click, double-click and hold itself and
  sends one key chord (Super+F20, Super+F19, Super+F18) after the gesture ends. There is no "held" state, so the
  top button can only trigger actions. The side button is the only button that can be held while moving.

## Not built

- Handwriting to text.
- On-screen overlays (a mode indicator at the pen, a radial menu). GNOME on Wayland does not let an ordinary app
  draw these; it would need a GNOME Shell extension.
- Per-app mappings.
- Tilt: the Surface Laptop 1 digitizer does not report it.
