# surface-linux-pen (Facet)

Wacom-grade behaviour for the Surface Pen on Linux ([linux-surface](https://github.com/linux-surface/linux-surface)
kernel + `iptsd`, GNOME on Wayland). Built and measured on a Surface Laptop 1.

Out of the box the pen draws and right-clicks. Facet adds a **Nav** mode (the tip pans, the side button zooms),
aims scroll and zoom at the pen, lets you bind the pen's buttons to keys, commands or modes, stretches this pen's narrow pressure range to the full range, and settles the
pen/eraser flicker.

**How the pen behaves and why: [`docs/PEN.md`](docs/PEN.md).**

| Part | What it is |
|---|---|
| `crates/facet-core` | the pen pipeline as a pure function (frames in, actions out), the config and feed contracts, and their tests |
| `crates/facetd` | the root service: grabs the stylus, re-emits it through uinput clones, publishes status and a live feed |
| `crates/facet-app` | the settings app (egui); in review as PRs |
| `gym/` | Facet Gym: a test window with a self-ticking checklist and a two-sided event log, plus hardware checks |
| `scripts/facet-session.py` | the user-session agent that opens the pen panel on a gesture |
| `packaging/` | systemd units, polkit rule, libwacom entry, desktop entry |

```bash
cargo test -p facet-core                 # the gesture logic
cargo build --release -p facetd          # the service
python3 -I gym/gym.py --selftest out.png # the gym, headless
```

Stopping `facetd@<user>.service` gives the plain pen back.

Built on linux-surface, iptsd, libwacom, libinput and others: see [`docs/FOUNDATIONS.md`](docs/FOUNDATIONS.md). MIT licensed.
