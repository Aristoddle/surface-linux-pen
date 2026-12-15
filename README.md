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

![The Facet settings app: the pen page, with each part's gestures](docs/img/pen-page.png)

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
- The release is built for x86-64 on glibc 2.44. On an older glibc, build from source.

## Install

One line. It downloads one program, `install_facet`, which carries all of Facet, installs it, and switches it on
for you (it asks sudo for your password):

```bash
curl -fLO https://github.com/Aristoddle/surface-linux-pen/releases/latest/download/install_facet && chmod +x install_facet && ./install_facet
```

Then open the settings app with `facet`, or double-click the pen's top button. Each release lists the
`install_facet.sha256` to check the download against; earlier versions stay on the
[releases page](https://github.com/Aristoddle/surface-linux-pen/releases), so any version can be pinned.

Running the same line again upgrades in place and restarts the service. `./install_facet --help` lists the options.

From source (current stable Rust):

```bash
cargo build --release --locked && ./target/release/install_facet
```

`install_facet` puts the programs (`facetd`, `facet`, `facet-session`, `facet-gym`) in `/usr/local/bin`, the systemd
units under `/usr/local/lib/systemd`, the desktop entries in `/usr/local/share/applications`, and the polkit rule and
libwacom entries under `/etc` (`./install_facet --list` prints every path). `PREFIX`, `SYSCONFDIR` and `DESTDIR`
change those locations; packagers can stage with `PREFIX=/usr DESTDIR=/tmp/pkg ./install_facet --no-enable`.
`scripts/package.sh` builds the release program.

Your settings live in `~/.config/facet/facet.toml`. Without that file the service uses its built-in default
(`facetd --print-default-config` prints it); **Restore defaults** in the settings app goes back to it.

## On, off, and at boot

The settings app's switch turns the pen service on and off, and **Start at boot** sets whether it comes back after a
restart (that one asks for your password, because it changes system startup). From a terminal:

```bash
sudo systemctl stop facetd@$USER       # off now; the kernel releases the pen and the plain pen comes straight back
sudo systemctl disable facetd@$USER    # do not start at boot
```

If the plain pen does not work either, the problem is below Facet: check that `iptsd` is running.
`journalctl -u facetd@$USER` shows what facetd saw.

## Uninstall

```bash
./install_facet --uninstall
```

This switches Facet off and removes every file it installed. Your settings in `~/.config/facet` are kept; delete that
directory yourself if you want them gone.

## Develop

```bash
cargo test --workspace                   # the gesture logic and the app
python3 -I gym/gym.py --selftest out.png # the gym, headless
```

`gym/README.md` lists the hardware checks. They inject input into the live desktop; read it before running them.

Built on linux-surface, iptsd, libwacom, libinput and others: see [`docs/FOUNDATIONS.md`](docs/FOUNDATIONS.md). MIT licensed.
