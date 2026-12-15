# surface-linux-pen (Facet)

Button modes and bindings for the Surface Pen on Linux ([linux-surface](https://github.com/linux-surface/linux-surface)
kernel + `iptsd`, GNOME on Wayland). Built and measured on a Surface Laptop 1; other Surface models are untested.

Without Facet the pen draws and right-clicks. Facet adds:

- a **Nav** mode, toggled by double-clicking the side button while the pen hovers: the tip pans, the side button
  or the eraser end zooms, and nothing clicks;
- scroll and zoom aimed at the pen, not at wherever the mouse pointer was;
- bindings for the side double-click and the top button's click, double-click and hold: keys, a command, opening
  the settings app, or a mode switch. By default a top double-click opens the settings app and a top hold presses
  `Print`;
- a pressure curve that stretches this pen's narrow range to the full range;
- a fix for the pen/eraser flicker in hover.

**How the pen behaves and why: [`docs/PEN.md`](docs/PEN.md).** How the pieces fit: [`DESIGN.md`](DESIGN.md).

| Part | What it is |
|---|---|
| `crates/facet-core` | the pen pipeline as a pure function (frames in, actions out), the config and feed contracts, and their tests |
| `crates/facetd` | the root service: grabs the stylus, re-emits it through uinput clones, publishes status and a live feed |
| `crates/facet-app` | the settings app `facet` (egui): pen page with button bindings, modes, tuning, gesture trainer |
| `gym/` | Facet Gym: a test window with a self-ticking checklist and a two-sided event log, plus hardware checks |
| `scripts/facet-session.py` | the user-session agent: opens the settings app or runs your command on a pen gesture |
| `packaging/` | systemd units, polkit rule, libwacom entries, desktop entries |

## Requirements

- A Surface with the linux-surface kernel and `iptsd` running (the plain pen must already work).
- systemd, Python 3 (for `facet-session`), and Python 3 with GTK 4 / PyGObject for Facet Gym.
- The release archive is built for x86-64 on glibc 2.44. On an older glibc, build from source.

## Install

From a release archive:

```bash
tar xf facet-*-x86_64-linux.tar.gz && cd facet-*-x86_64-linux
sudo ./install.sh
mkdir -p ~/.config/facet                         # facetd hands its live feed to the owner of this directory
sudo systemctl enable --now facetd@$USER         # the pen service
systemctl --user enable --now facet-session      # lets pen buttons open the settings app and run commands
facet                                            # the settings app
```

From source (current stable Rust):

```bash
cargo build --release --locked
sudo ./install.sh
```

then the same `mkdir` and `systemctl` lines. If only `facetd` was built, `install.sh` skips the settings app.

`install.sh` puts the programs (`facetd`, `facet`, `facet-session`, `facet-gym`) in `/usr/local/bin`, the systemd
units under `/usr/local/lib/systemd`, the desktop entries in `/usr/local/share/applications`, and the polkit rule
and libwacom entries under `/etc`. `PREFIX`, `SYSCONFDIR` and `DESTDIR` change those locations; packagers can stage
with `PREFIX=/usr DESTDIR=/tmp/pkg ./install.sh`. `scripts/package.sh` builds the release archive.

Your settings live in `~/.config/facet/facet.toml`. Without that file the service uses its built-in default
(`facetd --print-default-config` prints it).

## If the pen stops working

Stop the service. The kernel releases the pen and the plain pen comes straight back:

```bash
sudo systemctl stop facetd@$USER        # or turn the service off in the settings app
```

Use `disable --now` instead of `stop` to keep it off after a reboot. If the plain pen does not work either, the
problem is below Facet: check that `iptsd` is running. `journalctl -u facetd@$USER` shows what facetd saw.

## Uninstall

```bash
sudo systemctl disable --now facetd@$USER
systemctl --user disable --now facet-session
sudo ./install.sh --uninstall           # same PREFIX and SYSCONFDIR as the install
```

This removes every file `install.sh` installed. Your settings in `~/.config/facet` are kept; delete that directory
yourself if you want them gone.

## Develop

```bash
cargo test --workspace                   # the gesture logic and the app
python3 -I gym/gym.py --selftest out.png # the gym, headless
```

`gym/README.md` lists the hardware checks. They inject input into the live desktop; read it before running them.

Built on linux-surface, iptsd, libwacom, libinput and others: see [`docs/FOUNDATIONS.md`](docs/FOUNDATIONS.md). MIT licensed.
