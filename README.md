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
| `crates/facet-app` | the settings app (egui): pen page with button bindings, modes, tuning, gesture trainer |
| `gym/` | Facet Gym: a test window with a self-ticking checklist and a two-sided event log, plus hardware checks |
| `scripts/facet-session.py` | the user-session agent: opens the settings app or runs your command on a pen gesture |
| `packaging/` | systemd units, polkit rule, libwacom entry, desktop entry |

## Install

From a release archive (compiled for x86-64 Linux, glibc 2.44 or newer):

```bash
tar xf facet-*-x86_64-linux.tar.gz && cd facet-*-x86_64-linux
sudo ./install.sh
sudo systemctl enable --now facetd@$USER
systemctl --user enable --now facet-session
facet
```

From source (current stable Rust; the Gym needs Python 3 with GTK 4):

```bash
cargo build --release --locked
sudo ./install.sh
```

`sudo ./install.sh --uninstall` removes it and keeps your settings. `scripts/package.sh` builds the release archive.

## Develop

```bash
cargo test --workspace                   # the gesture logic and the app
python3 -I gym/gym.py --selftest out.png # the gym, headless
```

Stopping `facetd@<user>.service` gives the plain pen back.

Built on linux-surface, iptsd, libwacom, libinput and others: see [`docs/FOUNDATIONS.md`](docs/FOUNDATIONS.md). MIT licensed.
